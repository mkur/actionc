//! Checked results use ordinary returns. Only corrupt data or machine faults
//! should take the terminal path through the platform's fault adapter.
mod common;
use actionc::{
    compiler::native::{NativeCompileOptions, amiga, compile_file},
    lexer::tokenize,
    mir68k::image::NativeImage,
    parser::parse,
    runtime_fault::RuntimeFault,
    semantic::{self, SemanticOptions},
    target::TargetId,
};
use actionc_vm68k_tests::{Machine, Outcome, amiga::Os, hunk::File};
use std::path::Path;

fn both_modes(source: &str, check: impl Fn(&NativeImage)) {
    let source = common::Source::new(source);
    for optimize in [false, true] {
        let options = NativeCompileOptions {
            optimize,
            ..Default::default()
        };
        check(&compile_file(&source.0, &options).unwrap().image);
    }
}

// Use the same input bytes and observations for absolute and relocated symbols.
fn both_runtimes<T: Copy>(
    path: &Path,
    cases: &[(T, Option<RuntimeFault>)],
    setup: impl Fn(T, &mut Machine, &dyn Fn(&str) -> u32),
    check: impl Fn(T, &Machine, &dyn Fn(&str) -> u32),
) {
    for optimize in [false, true] {
        let options = NativeCompileOptions {
            optimize,
            ..Default::default()
        };
        let image = compile_file(path, &options).unwrap().image;
        let address = |name: &str| image.symbol(name).unwrap().address().unwrap();
        for &(case, fault) in cases {
            let mut vm = Machine::from_image(&image).unwrap();
            setup(case, &mut vm, &address);
            let run = vm.run(50_000);
            if let Some(reason) = fault {
                assert!(
                    matches!(run.outcome, Outcome::RuntimeFault(f) if f == reason),
                    "{run:?}"
                );
                let retry = vm.run(100);
                assert_eq!(retry.steps, 0);
                assert!(matches!(retry.outcome, Outcome::RuntimeFault(f) if f == reason));
            } else {
                run.assert_completed();
            }
            check(case, &vm, &address);
        }

        let exe = amiga::compile_file(path, &(&options).into())
            .unwrap()
            .executable;
        let file = File::parse(&exe.bytes).unwrap();
        for bases in [[0x10000, 0x40000, 0x60000], [0x70000, 0x50000, 0x20000]] {
            let address = |name: &str| {
                exe.object
                    .symbols
                    .iter()
                    .find(|s| s.name == name)
                    .unwrap()
                    .location
                    .resolve(&bases)
                    .unwrap()
            };
            for &(case, fault) in cases {
                let mut vm = file.load(&bases).unwrap();
                let mut os = Os::default();
                os.install(&mut vm).unwrap();
                setup(case, &mut vm, &address);
                let run = os.run(&mut vm, 50_000);
                run.assert_completed();
                assert_eq!(run.registers[0], if fault.is_some() { 20 } else { 0 });
                assert_eq!((os.open_count, os.close_count), (1, 1));
                let message = match fault {
                    None => "",
                    Some(RuntimeFault::InvalidVariantTag) => "Action! InvalidVariantTag\n",
                    Some(RuntimeFault::DivisionByZero) => "Action! DivisionByZero\n",
                    _ => unreachable!(),
                };
                assert_eq!(os.output, message.as_bytes());
                check(case, &vm, &address);
            }
        }
    }
}

#[test]
fn forwarding_matches_explicit_case_and_preserves_completed_stores() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/native/typed_error_propagation.act");
    let explicit = common::Source::new(
        r#"
TYPE ByteRead=VARIANT [OK [BYTE data] FAILED [BYTE status]]
TYPE WordRead=VARIANT [FAILED [BYTE error] OK [CARD number]]
TYPE Status=VARIANT [FAILED [BYTE error] OK]
BYTE failAt,reads,handled,progress
CARD output
ByteRead FUNC Next()
  reads==+1
  IF reads=failAt THEN RETURN(ByteRead.FAILED($88)) FI
  IF reads=1 THEN RETURN(ByteRead.OK($88)) FI
RETURN(ByteRead.OK($55))
WordRead FUNC ReadWord()
  BYTE high
  CASE Next() OF
  WHEN ByteRead.FAILED(e) THEN RETURN(WordRead.FAILED(e))
  WHEN ByteRead.OK(n) THEN high=n
  ESAC
  CASE Next() OF
  WHEN ByteRead.FAILED(e) THEN RETURN(WordRead.FAILED(e))
  WHEN ByteRead.OK(n) THEN RETURN(WordRead.OK((CARD(high) LSH 8)%n))
  ESAC
Status FUNC Finish()
  IF failAt=3 THEN RETURN(Status.FAILED(7)) FI
RETURN(Status.OK)
PROC Main()
  CASE ReadWord() OF
  WHEN WordRead.FAILED(e) THEN handled=e RETURN
  WHEN WordRead.OK(n) THEN output=n
  ESAC
  CASE Finish() OF
  WHEN Status.FAILED(e) THEN handled=e RETURN
  WHEN Status.OK THEN progress=$A5
  ESAC
RETURN
"#,
    );
    for source in [&path, &explicit.0] {
        both_runtimes(
            source,
            &[
                ((0, 2, 0x8855u16, 0, 0xa5), None),
                ((1, 1, 0xbeef, 0x88, 0), None),
                ((2, 2, 0xbeef, 0x88, 0), None),
                ((3, 2, 0x8855, 7, 0), None),
            ],
            |(fail, ..), vm, addr| {
                vm.cpu.mem.write(addr("failAt"), &[fail]).unwrap();
                vm.cpu
                    .mem
                    .write(addr("output"), &0xbeefu16.to_be_bytes())
                    .unwrap();
            },
            |(fail, reads, word, handled, progress), vm, addr| {
                for (name, value) in [
                    ("reads", reads),
                    ("handled", handled),
                    ("progress", progress),
                ] {
                    assert_eq!(
                        vm.cpu.mem.bytes(addr(name), 1).unwrap(),
                        [value],
                        "{name}/fail={fail}"
                    );
                }
                assert_eq!(
                    vm.cpu.mem.bytes(addr("output"), 2).unwrap(),
                    word.to_be_bytes(),
                    "fail={fail}"
                );
            },
        );
    }
}

#[test]
fn validate_active_payloads_before_handling_or_publishing() {
    let source = r#"
TYPE V=VARIANT [A B]
TYPE Status=VARIANT [FAILED [V err] OK]
TYPE Result=VARIANT [OK [V value] FAILED [V err]]
Status item
Result input
V saved
BYTE useValue,before,handled,after
PROC Main()
  ON V(err)
  BEGIN
    handled=99 RETURN
  END
  saved=V.B
  before=7
  IF useValue THEN saved=input? ELSE item? FI
  after=9
RETURN
"#;
    let file = common::Source::new(source);
    let ast = parse(&tokenize(source).unwrap()).unwrap();
    let model = semantic::analyze_with_options(
        &ast,
        SemanticOptions::modern().with_target(TargetId::Motorola68000),
    )
    .unwrap();
    let payload =
        |ty| model.variants.types[&model.layout.record_for_name(ty).unwrap().owner].payload_offset;
    let invalid = Some(RuntimeFault::InvalidVariantTag);
    // Outer tag, nested tag, then expected handler, continuation and saved tag.
    both_runtimes(
        &file.0,
        &[
            (("item", 0, 1, 0, 0, 2), invalid),
            (("item", 1, 0, 0, 0, 2), invalid),
            (("item", 1, 255, 0, 0, 2), invalid),
            (("item", 1, 1, 99, 0, 2), None),
            (("item", 2, 255, 0, 9, 2), None),
            (("input", 1, 255, 0, 0, 2), invalid),
            (("input", 1, 1, 0, 9, 1), None),
        ],
        |(name, outer, inner, ..), vm, addr| {
            let value = name == "input";
            vm.cpu
                .mem
                .write(addr("useValue"), &[u8::from(value)])
                .unwrap();
            vm.cpu.mem.write(addr(name), &[outer]).unwrap();
            vm.cpu
                .mem
                .write(
                    addr(name) + payload(if value { "Result" } else { "Status" }),
                    &[inner],
                )
                .unwrap();
        },
        |(name, outer, inner, handled, after, saved), vm, addr| {
            for (symbol, expected) in [
                ("before", 7),
                ("handled", handled),
                ("after", after),
                ("saved", saved),
            ] {
                assert_eq!(
                    vm.cpu.mem.bytes(addr(symbol), 1).unwrap(),
                    [expected],
                    "{name}/{outer}/{inner}/{symbol}"
                );
            }
        },
    );
}

#[test]
fn division_by_zero_in_checked_call_bypasses_the_handler() {
    let source = common::Source::new(
        r#"
TYPE R=VARIANT [OK [CARD n] FAILED [BYTE e]]
CARD divisor,result
BYTE handled,before
R FUNC Divide()
  before=7
RETURN(R.OK(42/divisor))
PROC Main()
  ON BYTE(e)
  BEGIN
    handled=99 RETURN
  END
  result=41
  result=Divide()?
RETURN
"#,
    );
    both_runtimes(
        &source.0,
        &[(0, Some(RuntimeFault::DivisionByZero)), (2, None)],
        |n, vm, addr| vm.cpu.mem.write(addr("divisor"), &[0, n]).unwrap(),
        |n, vm, addr| {
            assert_eq!(vm.cpu.mem.bytes(addr("before"), 1).unwrap(), [7]);
            assert_eq!(vm.cpu.mem.bytes(addr("handled"), 1).unwrap(), [0]);
            assert_eq!(
                vm.cpu.mem.bytes(addr("result"), 2).unwrap(),
                [0, if n == 0 { 41 } else { 21 }]
            );
        },
    );
}

fn observe<const N: usize>(vm: &Machine, image: &NativeImage, names: [&str; N]) -> [u32; N] {
    names.map(|name| vm.read_scalar(image.symbol(name).unwrap()).unwrap())
}

#[test]
fn failure_skips_later_arguments_call_and_indexed_store() {
    both_modes(
        r#"
TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE status]]
BYTE failAt,reads,handled
CARD sequence
BYTE ARRAY slot(3)
BYTE FUNC Index()
  sequence=sequence*10+1
RETURN(1)
R FUNC Next()
  reads==+1
  sequence=sequence*10+reads+1
  IF reads=failAt THEN RETURN(R.FAILED(40+reads)) FI
RETURN(R.OK(reads))
BYTE FUNC Tail()
  sequence=sequence*10+4
RETURN(8)
BYTE FUNC Pack(BYTE a,b,c)
  sequence=sequence*10+5
RETURN(a+b+c)
PROC Main()
  ON BYTE(e)
  BEGIN
    handled=e RETURN
  END
  slot(0)=71 slot(1)=77 slot(2)=73
  slot(Index())=Pack(Next()?,Next()?,Tail())
RETURN
"#,
        |image| {
            let slot = image
                .symbol("slot")
                .unwrap()
                .array
                .as_ref()
                .unwrap()
                .backing_address
                .unwrap();
            for (fail, sequence, reads, error, stored) in [
                (0, 12345, 2, 0, 11),
                (1, 12, 1, 41, 77),
                (2, 123, 2, 42, 77),
            ] {
                let mut vm = Machine::from_image(image).unwrap();
                vm.write_scalar(image.symbol("failAt").unwrap(), fail)
                    .unwrap();
                vm.run(50_000).assert_completed();
                assert_eq!(
                    observe(&vm, image, ["sequence", "reads", "handled"]),
                    [sequence, reads, error]
                );
                assert_eq!(vm.cpu.mem.bytes(slot, 3).unwrap(), [71, stored, 73]);
            }
        },
    );
}

#[test]
fn checks_follow_selected_paths_guards_loop_tests_and_eager_operators() {
    both_modes(
        r#"
TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]]
BYTE failAt,reads,selected,iterations,answer
R FUNC Next()
  reads==+1
  IF reads=failAt THEN RETURN(R.FAILED(40+reads)) FI
RETURN(R.OK(reads))
BYTE FUNC Check()
  ON BYTE(e) RETURN(e)
  LET n=IF reads=0 THEN 1 ELSE Next()? FI
  IF (reads#0) AND (Next()?#0) THEN RETURN(77) FI
  CASE R.OK(n) OF
  WHEN R.OK(v) IF Next()?=v THEN selected=v
  ELSE selected=99 RETURN(78)
  ESAC
  WHILE Next()?<4 DO iterations==+1 OD
RETURN(0&Next()?)
PROC Main()
  answer=Check()
RETURN
"#,
        |image| {
            for (fail, expected) in [
                (0, [5, 1, 2, 0]),
                (1, [1, 0, 0, 41]),
                (3, [3, 1, 1, 43]),
                (5, [5, 1, 2, 45]),
            ] {
                let mut vm = Machine::from_image(image).unwrap();
                vm.write_scalar(image.symbol("failAt").unwrap(), fail)
                    .unwrap();
                vm.run(50_000).assert_completed();
                assert_eq!(
                    observe(&vm, image, ["reads", "selected", "iterations", "answer"]),
                    expected
                );
            }
        },
    );
}

#[test]
fn volatile_reads_are_single_and_path_specific() {
    both_modes(
        r#"
TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]]
VOLATILE BYTE first,port,last,handler
BYTE output
R FUNC Next()
  LET value=port
  IF value=0 THEN RETURN(R.FAILED(41)) FI
RETURN(R.OK(value))
BYTE FUNC Read()
  ON BYTE(e) RETURN(e+handler)
RETURN(first+Next()?+last)
PROC Main() output=Read() RETURN
"#,
        |image| {
            let ports = ["first", "port", "last", "handler"]
                .map(|s| image.symbol(s).unwrap().address().unwrap());
            for (input, expected, final_read) in [(2, 6, 2), (0, 42, 3)] {
                let mut vm = Machine::from_image(image).unwrap();
                for (addr, value) in ports.into_iter().zip([1, input, 3, 1]) {
                    vm.cpu.mem.write(addr, &[value]).unwrap();
                }
                vm.cpu
                    .mem
                    .trace_range(*ports.iter().min().unwrap()..*ports.iter().max().unwrap() + 1);
                vm.run(50_000).assert_completed();
                let trace = vm.cpu.mem.take_trace();
                assert_eq!(
                    trace,
                    [
                        (ports[0], false),
                        (ports[1], false),
                        (ports[final_read], false)
                    ]
                );
                assert_eq!(observe(&vm, image, ["output"]), [expected]);
            }
        },
    );
}

#[test]
fn matching_handler_precedes_forwarding_and_recursive_frames_keep_their_own_values() {
    both_modes(
        r#"
TYPE Problem=[CARD code]
TYPE Packet=[CARD total BYTE POINTER data]
TYPE R<T>=VARIANT [OK [T item] FAILED [Problem err]]
R<Packet> FUNC POINTER callback(BYTE n)
Packet original
Problem issue
BYTE fail,depth,storage,handled,escaped,calls
CARD value
BYTE POINTER address
R<Packet> FUNC Build(BYTE n)
  CARD saved
  Packet p
  ON BYTE(unrelated) RETURN(R<Packet>.OK(original))
  calls==+1
  IF n=0 THEN
    IF fail THEN RETURN(R<Packet>.FAILED(issue)) FI
    RETURN(R<Packet>.OK(original))
  FI
  saved=n
  LET child=callback(n-1)?
  p.total=child.total+saved
  p.data=child.data
RETURN(R<Packet>.OK(p))
R<Packet> FUNC Resolve()
  Packet recovery
  ON Problem(e)
  BEGIN
    handled==+1
    issue.code=0
    recovery.total=e.code
    RETURN(R<Packet>.OK(recovery))
  END
  recovery=original
  LET answer=Build(depth)?
  original.total=0
  original.data=NULL
RETURN(R<Packet>.OK(answer))
PROC Main()
  ON Problem(e)
  BEGIN
    escaped=1 RETURN
  END
  original.total=10 original.data=@storage
  issue.code=$8001
  callback=@Build
  LET result=Resolve()?
  value=result.total
  address=result.data
RETURN
"#,
        |image| {
            let storage = image.symbol("storage").unwrap().address().unwrap();
            assert!(storage > 0xffff);
            for (depth, fail, value) in [(0, 0, 10), (3, 0, 16), (3, 1, 0x8001)] {
                let mut vm = Machine::from_image(image).unwrap();
                vm.write_scalar(image.symbol("depth").unwrap(), depth)
                    .unwrap();
                vm.write_scalar(image.symbol("fail").unwrap(), fail)
                    .unwrap();
                vm.run(50_000).assert_completed();
                assert_eq!(
                    observe(
                        &vm,
                        image,
                        ["calls", "value", "address", "handled", "escaped"]
                    ),
                    [depth + 1, value, storage, fail, 0]
                );
            }
        },
    );
}
