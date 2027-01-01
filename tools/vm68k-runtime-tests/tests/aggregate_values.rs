mod common;
use actionc::{
    compiler::native::{NativeCompileOptions, compile_file},
    mir68k::image::NativeImage,
    runtime_fault::RuntimeFault,
};
use actionc_vm68k_tests::{Machine, Outcome};

fn both_modes(source: &str, check: impl Fn(&NativeImage)) {
    let source = common::Source::new(source);
    for optimize in [false, true] {
        let options = NativeCompileOptions {
            optimize,
            ..Default::default()
        };
        let program = compile_file(&source.0, &options).unwrap();
        check(&program.image);
    }
}

fn scalars(vm: &Machine, image: &NativeImage, expected: &[(&str, u32)]) {
    for &(name, value) in expected {
        assert_eq!(
            vm.read_scalar(image.symbol(name).unwrap()).unwrap(),
            value,
            "{name}"
        );
    }
}

#[test]
fn record_arguments_copy_inline_fields_but_share_the_pointee() {
    both_modes(
        r#"
TYPE Packet=[CARD serial BYTE ARRAY data(2) BYTE POINTER shared]
Packet original
BYTE counter,oldByte,firstByte,lastByte,guard
CARD oldSerial,firstSerial,lastSerial
Packet FUNC POINTER callback(Packet input BYTE n)
Packet FUNC Change(Packet input BYTE n)
  BYTE POINTER p
  input.serial==+n
  input.data(1)==+n
  p=input.shared
  p^==+1
RETURN(input)
PROC Main()
  original.serial=$12FF
  original.data(0)=41 original.data(1)=7
  original.shared=@counter
  callback=@Change
  LET first=Change(original,3)
  LET last=callback(first,4)
  oldSerial=original.serial firstSerial=first.serial lastSerial=last.serial
  oldByte=original.data(1) firstByte=first.data(1) lastByte=last.data(1)
  guard=last.data(0)
RETURN
"#,
        |image| {
            let mut vm = Machine::from_image(image).unwrap();
            vm.run(20_000).assert_completed();
            scalars(
                &vm,
                image,
                &[
                    ("oldSerial", 0x12ff),
                    ("firstSerial", 0x1302),
                    ("lastSerial", 0x1306),
                    ("oldByte", 7),
                    ("firstByte", 10),
                    ("lastByte", 14),
                    ("guard", 41),
                    ("counter", 2),
                ],
            );
        },
    );
}

#[test]
fn union_calls_preserve_independent_big_endian_views() {
    both_modes(
        r#"
TYPE View=UNION [CARD word BYTE ARRAY bytes(3)]
View original
View FUNC POINTER callback(View input BYTE n)
CARD savedWord,firstWord,lastWord
BYTE third
View FUNC SetHigh(View input BYTE n)
  input.bytes(0)=n
RETURN(input)
PROC Main()
  original.word=$1234 original.bytes(2)=$A5
  LET saved=original
  original.word=0 original.bytes(2)=0
  callback=@SetHigh
  LET first=SetHigh(saved,$78)
  LET last=callback(first,$FE)
  savedWord=saved.word firstWord=first.word lastWord=last.word third=last.bytes(2)
RETURN
"#,
        |image| {
            let mut vm = Machine::from_image(image).unwrap();
            vm.run(20_000).assert_completed();
            scalars(
                &vm,
                image,
                &[
                    ("savedWord", 0x1234),
                    ("firstWord", 0x7834),
                    ("lastWord", 0xfe34),
                    ("third", 0xa5),
                ],
            );
        },
    );
}

#[test]
fn nested_match_retains_selector_across_rejecting_guard_and_indirect_return() {
    both_modes(
        r#"
TYPE Inner=VARIANT [NONE SOME [BYTE value]]
TYPE Outer=VARIANT [EMPTY WRAP [Inner item]]
Outer current
BYTE mode,reads,guards,result
Outer FUNC POINTER callback(Outer input)
Outer FUNC Echo(Outer input) RETURN(input)
Outer FUNC Read()
  reads==+1
RETURN(callback(current))
BYTE FUNC Reject()
  guards==+1 current=Outer.EMPTY
RETURN(0)
PROC Main()
  callback=@Echo
  IF mode=0 THEN current=Outer.EMPTY
  ELSEIF mode=1 THEN current=Outer.WRAP(Inner.NONE)
  ELSE current=Outer.WRAP(Inner.SOME(37)) FI
  CASE Read() OF
  WHEN Outer.WRAP(Inner.SOME(n)) IF Reject() THEN result=99
  WHEN Outer.WRAP(Inner.SOME(n)) THEN result=n
  WHEN Outer.WRAP(Inner.NONE) THEN result=2
  WHEN Outer.EMPTY THEN result=1
  ESAC
RETURN
"#,
        |image| {
            for (mode, result, guards) in [(0, 1, 0), (1, 2, 0), (2, 37, 1)] {
                let mut vm = Machine::from_image(image).unwrap();
                vm.write_scalar(image.symbol("mode").unwrap(), mode)
                    .unwrap();
                vm.run(20_000).assert_completed();
                scalars(
                    &vm,
                    image,
                    &[("result", result), ("reads", 1), ("guards", guards)],
                );
            }
        },
    );
}

#[test]
fn only_active_variant_tags_can_fault_and_failure_precedes_publication() {
    both_modes(
        r#"
TYPE Inner=VARIANT [NONE SOME [BYTE value]]
TYPE Outer=VARIANT [EMPTY WRAP [Inner item]]
Outer input,output
BYTE before,after
PROC Main()
  output=Outer.EMPTY
  before=7
  output=input
  after=9
RETURN
"#,
        |image| {
            let input = image.symbol("input").unwrap();
            let output = image.symbol("output").unwrap().address().unwrap();
            // Poison every possible payload byte. Only WRAP exposes a nested tag.
            for (tag, poison, fault) in [
                (1, 255, false),
                (2, 0, true),
                (2, 255, true),
                (0, 255, true),
            ] {
                let mut vm = Machine::from_image(image).unwrap();
                let mut bytes = vec![poison; input.size as usize];
                bytes[0] = tag;
                vm.cpu.mem.write(input.address().unwrap(), &bytes).unwrap();
                let run = vm.run(20_000);
                if fault {
                    assert!(
                        matches!(
                            run.outcome,
                            Outcome::RuntimeFault(RuntimeFault::InvalidVariantTag)
                        ),
                        "{run:?}"
                    );
                    let retry = vm.run(100);
                    assert_eq!(retry.steps, 0);
                    assert!(matches!(
                        retry.outcome,
                        Outcome::RuntimeFault(RuntimeFault::InvalidVariantTag)
                    ));
                } else {
                    run.assert_completed();
                }
                scalars(
                    &vm,
                    image,
                    &[("before", 7), ("after", if fault { 0 } else { 9 })],
                );
                assert_eq!(vm.cpu.mem.bytes(output, 1).unwrap(), [1]);
            }
        },
    );
}

#[test]
fn recursive_record_results_preserve_every_invocations_live_values() {
    both_modes(
        r#"
TYPE Pair=[CARD value,weight]
Pair initial
BYTE depth
CARD result,weight,unchanged
Pair FUNC Sum(Pair input BYTE n)
  IF n=0 THEN RETURN(input) FI
  input.value==+n
  LET child=Sum(input,n-1)
  input.value==+child.value
  input.weight==+child.weight
RETURN(input)
PROC Main()
  initial.value=10 initial.weight=3
  LET answer=Sum(initial,depth)
  result=answer.value weight=answer.weight unchanged=initial.value
RETURN
"#,
        |image| {
            // At depth 3 the four frames contribute 13, 15, 16 and 16.
            for (depth, total) in [(0, 10), (1, 22), (3, 60)] {
                let mut vm = Machine::from_image(image).unwrap();
                vm.write_scalar(image.symbol("depth").unwrap(), depth)
                    .unwrap();
                vm.run(30_000).assert_completed();
                scalars(
                    &vm,
                    image,
                    &[
                        ("result", total),
                        ("weight", 3 * (depth + 1)),
                        ("unchanged", 10),
                    ],
                );
            }
        },
    );
}
