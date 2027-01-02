use actionc::compiler::{
    CompileMode, CompileOptions, CompiledProgram, OptimizationGoal, Runtime, compile_file,
};
use actionc_vm::{CompilerVm, ExecutionProfile, RunRequest, StopReason, VmRunner};
use std::path::Path;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/variant_values.rs"]
mod variants;

const GOALS: [OptimizationGoal; 2] = [OptimizationGoal::Balanced, OptimizationGoal::Size];

fn build(path: &Path, goal: OptimizationGoal) -> CompiledProgram {
    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone)
        .with_optimization_goal(goal);
    compile_file(path, &options).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()))
}

fn execute(program: &CompiledProgram, input: u8, len: u16) -> (Vec<u8>, u64) {
    let mut vm = CompilerVm::default();
    vm.load_bundled_altirra_os().unwrap();
    vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, program.object_bytes())
        .unwrap();
    vm.bus_mut().ram_mut().write(0x6ff, input);
    let run = VmRunner::new(vm).run(RunRequest {
        stop_after_pc: Some(0x7f0),
        max_steps: 200_000,
        ..Default::default()
    });
    assert_eq!(run.stop_reason(), StopReason::PcReached { pc: 0x7f0 });
    (
        (0x600..0x600 + len).map(|p| run.memory().read(p)).collect(),
        run.vm.cpu().cycles(),
    )
}

fn check_fixture(name: &str, expected: &[u8]) {
    let root = Path::new("../../fixtures/runtime/option-result");
    for goal in GOALS {
        let program = build(&root.join(name), goal);
        let (actual, _) = execute(&program, 0, expected.len() as u16);
        assert_eq!(actual, expected, "{name} {goal:?}");
    }
}

#[atari_test::case]
fn option_values_callbacks_and_eager_defaults() {
    // The final four bytes count Map, Filter, Half (including nested Map), and fallback calls.
    check_fixture(
        "option-checks.act",
        &[1, 1, 1, 1, 1, 1, 1, 1, 1, 3, 1, 0, 99, 1, 1, 1, 2, 3, 2],
    );
}

#[atari_test::case]
fn transparent_aliases_share_the_same_own_storage() {
    let source = support::Source::new(
        "MODULE COUNTS
        TYPE Stack<T,CONST BYTE N>=[T ARRAY items(N)]
        TYPE ByteStack<CONST BYTE N>=Stack<BYTE,N>
        TYPE Small=ByteStack<16>
        BYTE a=$600,b=$601,c=$602,d=$603
        PROC Done=$7F0()
        BYTE FUNC Next<T>()
          OWN BYTE count=[0]
          count==+1
        RETURN(count)
        PROC Main()
          a=Next::<Small>()
          b=Next::<Stack<BYTE,16>>()
          c=Next::<ByteStack<8>>()
          d=Next::<ByteStack<16>>()
          Done()
        RETURN
        ENDMODULE",
    );
    for goal in GOALS {
        let program = build(&source.0, goal);
        assert_eq!(execute(&program, 0, 4).0, [1, 2, 1, 3], "{goal:?}");
    }
}

#[atari_test::case]
fn shared_map_preserves_each_callback_and_its_effects() {
    let source = support::Source::new(
        "MODULE SHARED
        USE OPTIONS AS O
        BYTE x=$600,y=$601,z=$602,left=$603,right=$604,seed=$6FF
        PROC Done=$7F0()
        BYTE FUNC Plus(BYTE n)
          left==+1
        RETURN(n+1)
        BYTE FUNC Twice(BYTE n)
          right==+1
        RETURN(n+n)
        PROC Main()
          left=0 right=0
          LET item=O.Option<BYTE>.SOME(seed)
          x=O.UnwrapOr(O.Map(item,@Plus),0)
          y=O.UnwrapOr(O.Map(item,@Twice),0)
          z=O.UnwrapOr(O.Map(item,@Plus),0)
          Done()
        RETURN
        ENDMODULE",
    );
    for goal in GOALS {
        let program = build(&source.0, goal);
        assert_eq!(execute(&program, 7, 5).0, [8, 14, 8, 2, 1], "{goal:?}");
    }
}

#[atari_test::case]
fn removing_a_middle_callback_keeps_argument_order_and_word_value() {
    let source = support::Source::new(
        "MODULE PACKED
        CARD answer=$600
        BYTE sequence=$602
        PROC Done=$7F0()
        BYTE FUNC Mark(BYTE n)
          sequence==*10
          sequence==+n
        RETURN(n)
        BYTE FUNC AddOne(BYTE n)
          Mark(4)
        RETURN(n+1)
        CARD FUNC Apply(BYTE first BYTE FUNC POINTER cb(BYTE n) CARD last)
        RETURN(CARD(cb(first))+last)
        PROC Main()
          sequence=0
          answer=Apply(Mark(2),@AddOne,CARD(Mark(3))+$100)
          Done()
        RETURN
        ENDMODULE",
    );
    for goal in GOALS {
        let program = build(&source.0, goal);
        assert_eq!(execute(&program, 0, 3).0, [6, 1, 234], "{goal:?}");
        assert!(!cost::uses_sargs(&program), "{goal:?}");
    }
}

#[atari_test::case]
fn invalid_option_faults_before_calling_map() {
    check_invalid_tag(
        "MODULE INVALID
        USE OPTIONS AS O
        O.Option<BYTE> item
        BYTE marker=$600
        BYTE FUNC Observe(BYTE x) marker=77 RETURN(x)
        PROC Main()
          marker=41
          LET raw=BYTE POINTER(@item)
          raw(0)=255
          LET v=O.Map(item,@Observe)
          marker=O.IsSome(v)
          DO OD
        RETURN
        ENDMODULE",
    );
}

#[atari_test::case]
fn callback_result_corrupted_by_an_opaque_call_faults_before_use() {
    check_invalid_tag(
        "MODULE CORRUPT
        USE RESULTS AS R
        BYTE marker=$600
        PROC POINTER change(BYTE POINTER p)
        PROC Damage(BYTE POINTER p) p(0)=0 RETURN
        R.Result<CARD,BYTE> FUNC Next(BYTE n)
          R.Result<CARD,BYTE> answer
          answer=R.Result<CARD,BYTE>.OK(CARD(n))
          change(BYTE POINTER(@answer))
        RETURN(answer)
        BYTE FUNC Observe(CARD n) marker=77 RETURN(BYTE(n))
        PROC Main()
          change=@Damage marker=41
          LET item=R.Result<BYTE,BYTE>.OK(7)
          LET v=R.Map(R.AndThen(item,@Next),@Observe)
          marker=R.IsOk(v)
          DO OD
        RETURN
        ENDMODULE",
    );
}

#[atari_test::case]
fn invalid_nested_reason_faults_before_conversion() {
    check_invalid_tag(
        "MODULE INVALID
        USE RESULTS AS R
        TYPE Reason=VARIANT [EMPTY OTHER]
        R.Result<BYTE,Reason> item
        BYTE marker=$600
        BYTE FUNC Convert(Reason reason) marker=77 RETURN(9)
        PROC Main()
          marker=41
          item=R.Result<BYTE,Reason>.ERROR(Reason.EMPTY)
          LET raw=BYTE POINTER(@item)
          raw(1)=0
          LET v=R.MapError(item,@Convert)
          marker=R.IsError(v)
          DO OD
        RETURN
        ENDMODULE",
    );
}

fn check_invalid_tag(text: &str) {
    let source = support::Source::new(text);
    for goal in GOALS {
        let program = build(&source.0, goal);
        assert_eq!(
            variants::execute(program.object_bytes(), Runtime::Standalone, Some(105))[0],
            41
        );
    }
}

#[atari_test::case]
fn result_values_errors_and_eager_defaults() {
    // Includes both error sites, a nested reason and four call counters.
    check_fixture(
        "result-checks.act",
        &[1, 1, 1, 10, 0, 0, 99, 9, 8, 2, 8, 1, 1, 1, 2, 1, 2],
    );
}

#[atari_test::case]
fn map_identity_and_three_step_composition() {
    for goal in GOALS {
        let program = build(
            Path::new("../../fixtures/runtime/option-result/composition.act"),
            goal,
        );
        for (seed, expected) in [
            (0, [99, 99, 99, 40, 40, 40]),
            (1, [1, 99, 99, 1, 41, 41]),
            (2, [2, 99, 99, 2, 42, 42]),
            (3, [3, 13, 13, 3, 13, 13]),
        ] {
            assert_eq!(execute(&program, seed, 6).0, expected, "{goal:?} {seed}");
        }
    }
}

fn load_sample(program: &CompiledProgram) -> CompilerVm {
    let mut vm = CompilerVm::default();
    vm.load_bundled_altirra_os().unwrap();
    let entry = vm
        .load_atari_object_for_execution(ExecutionProfile::StandaloneObject, program.object_bytes())
        .unwrap()
        .run_address
        .unwrap();
    let [lo, hi] = entry.to_le_bytes();
    vm.bus_mut()
        .ram_mut()
        .map(0x600, &[0x20, lo, hi, 0xea])
        .unwrap();
    vm.set_pc(0x600);
    vm
}

fn check_sample(name: &str, expected: &[u8]) {
    let path = Path::new("../../samples/option-result").join(name);
    for goal in GOALS {
        let program = build(&path, goal);
        let run = VmRunner::new(load_sample(&program)).run(RunRequest {
            stop_after_pc: Some(0x603),
            max_steps: 100_000,
            ..Default::default()
        });
        assert_eq!(run.stop_reason(), StopReason::PcReached { pc: 0x603 });
        assert_eq!(
            run.vm.bus().cio_channel0_output(),
            expected,
            "{name} {goal:?}"
        );
    }
}

#[atari_test::case]
fn sample_stack_counts_zero_as_an_item() {
    check_sample("stack.act", b"700\x9b0\x9bEmpty stack\x9b");
}

#[atari_test::case]
fn sample_score_distinguishes_zero_absence_and_error() {
    check_sample("score.act", b"700\x9b0\x9bNo digit\x9b42\x9b");
}

#[atari_test::case]
fn sample_reader_preserves_the_first_failure_and_closes_once() {
    use actionc_vm::{
        CIO_COMMAND_CLOSE as CLOSE, CIO_COMMAND_GETCHR as READ, CIO_COMMAND_OPEN as OPEN,
    };
    let text = include_str!("../../../samples/option-result/main.act").replace("\r\n", "\n");
    let header = "Option<BYTE> FUNC Digit(CHAR ch)";
    assert_eq!(text.matches(header).count(), 1);
    // Observe conversion without depending on whether Digit was inlined.
    let instrumented = text.replace(
        header,
        &format!("BYTE conversions=$620\n{header}\n  conversions==+1"),
    );
    for (goal, newline) in [
        (OptimizationGoal::Balanced, "\n"),
        (OptimizationGoal::Size, "\r\n"),
    ] {
        let sample = support::Source::new(&instrumented.replace('\n', newline));
        let program = build(&sample.0, goal);
        for (input, read_error, close_error, expected, conversions) in [
            (Some(b"0".as_slice()), 0, 0, "0", 1),
            (Some(b"7"), 0, 0, "7", 1),
            (Some(b"A"), 0, 0, "No digit", 1),
            (Some(&[0x00]), 0, 0, "No digit", 1),
            (Some(&[0x88]), 0, 0, "No digit", 1),
            (Some(&[0x9b]), 0, 0, "No digit", 1),
            (Some(&[0xff]), 0, 0, "No digit", 1),
            (Some(b""), 0, 0, "Empty file", 0),
            (Some(b"7"), 139, 0, "CIO error 139", 0),
            (Some(b"7"), 139, 144, "CIO error 139", 0),
            (Some(b"7"), 0, 144, "CIO error 144", 1),
            (None, 0, 0, "CIO error 130", 0),
        ] {
            let mut vm = load_sample(&program);
            if let Some(data) = input {
                vm.add_host_file_bytes("D:DIGIT.TXT", data);
            }
            vm.bus_mut().ram_mut().write(0x0360, 0xff);
            vm.bus_mut().ram_mut().write(0x620, 0);
            let mut seen = 0;
            let mut ops = Vec::new();
            for _ in 0..100_000 {
                if vm.cpu().registers().pc == 0x603 {
                    break;
                }
                vm.step_cpu().unwrap();
                let calls = vm.bus().cio_observations();
                if seen == calls.len() {
                    continue;
                }
                seen = calls.len();
                let call = calls.back().unwrap();
                if call.channel != Some(2) {
                    continue;
                }
                if call.command == READ {
                    assert_eq!(call.length, 0, "GetD should transfer one character in A");
                }
                ops.push(call.command);
                let status = match call.command {
                    READ => read_error,
                    CLOSE => close_error,
                    _ => 0,
                };
                if status != 0 {
                    // The VM has completed CIOV. Change Y before the driver observes it.
                    let resume = call.return_pc;
                    assert_eq!(vm.cpu().registers().pc, resume);
                    vm.bus_mut().ram_mut().map(0xb80, &[0xa0, status]).unwrap();
                    vm.set_pc(0xb80);
                    vm.step_cpu().unwrap();
                    vm.set_pc(resume);
                }
            }
            assert_eq!(vm.cpu().registers().pc, 0x603);
            assert_eq!(
                ops,
                if input.is_some() {
                    vec![OPEN, READ, CLOSE]
                } else {
                    vec![OPEN]
                },
                "{goal:?} {expected} output={:?}, ops={:?}",
                vm.bus().cio_channel0_output(),
                vm.bus().cio_observations()
            );
            assert_eq!(
                vm.bus().ram().read(0x620),
                conversions,
                "{goal:?} {expected}"
            );
            let mut output = expected.as_bytes().to_vec();
            output.push(0x9b);
            assert_eq!(
                vm.bus().cio_channel0_output(),
                output,
                "{goal:?} {expected}"
            );
        }
    }
}

#[path = "support/cio_device.rs"]
mod cio_device;
#[path = "support/option_result_cost.rs"]
mod cost;

#[atari_test::case]
fn pipelines_preserve_effect_order_and_early_returns() {
    let source = support::Source::new(
        "MODULE PIPES
USE RESULTS AS R
BYTE seed=$6FF,answer=$600,order=$601,early=$602
PROC Done=$7F0()
BYTE FUNC Mark(BYTE n)
  order==*10 order==+n
RETURN(n)
R.Result<BYTE,BYTE> FUNC Read()
  LET n=Mark(1)
  IF seed=0 THEN RETURN(R.Result<BYTE,BYTE>.ERROR(42)) FI
RETURN(R.Result<BYTE,BYTE>.OK(n))
R.Result<BYTE,BYTE> FUNC Next(BYTE n)
RETURN(R.Result<BYTE,BYTE>.OK(n+Mark(2)))
CARD FUNC Points(BYTE n)
RETURN(CARD(n)+Mark(3))
BYTE FUNC Add(BYTE a,b)
RETURN(a+b)
BYTE FUNC EarlyCheck()
  ON BYTE(reason) RETURN(reason)
RETURN(Read()? |> Add(Mark(2)))
PROC Main()
  order=0
  early=EarlyCheck()
  order=0
  answer=BYTE(Read() |> R.AndThen(Next) |> R.Map(Points) |> R.UnwrapOr(CARD(Mark(4))))
  Done()
RETURN ENDMODULE",
    );
    for goal in GOALS {
        let program = build(&source.0, goal);
        assert_eq!(execute(&program, 0, 3).0, [4, 14, 42]);
        assert_eq!(execute(&program, 1, 3).0, [6, 210, 3]); // 1234 modulo 256
    }
}

#[atari_test::case]
fn option_absence_uses_the_callee_result_tag_and_skips_later_effects() {
    let source = support::Source::new(
        "MODULE ABSENCE
TYPE Input=VARIANT [none some [BYTE value]]
TYPE Score=VARIANT [SOME [CARD points] NONE]
BYTE seed=$6FF,reads=$600,effects=$601,kind=$602
CARD amount=$603
PROC Done=$7F0()
Input FUNC Read()
  reads==+1
  IF seed=255 THEN RETURN(.NONE) FI
RETURN(.SOME(seed))
BYTE FUNC Scale()
  effects==+1
RETURN(100)
Score FUNC Convert()
RETURN(.SOME(CARD(Read()?)*Scale()))
PROC Main()
  reads=0 effects=0 amount=0
  CASE Convert() OF
    WHEN .NONE THEN kind=1
    WHEN .SOME(n) THEN kind=2 amount=n
  ESAC
  Done()
RETURN ENDMODULE",
    );
    for goal in GOALS {
        let program = build(&source.0, goal);
        assert_eq!(execute(&program, 255, 5).0, [1, 0, 1, 0, 0]);
        assert_eq!(execute(&program, 0, 5).0, [1, 1, 2, 0, 0]);
        assert_eq!(execute(&program, 7, 5).0, [1, 1, 2, 188, 2]);
    }
    check_invalid_tag(
        "MODULE BAD
        TYPE Item=VARIANT [NONE SOME [BYTE n]]
        Item itemValue
        BYTE marker=$600
        Item FUNC Read()
          LET n=itemValue?
          marker=99
        RETURN(.SOME(n))
        PROC Main()
          marker=41
          LET answer=Read()
          DO OD
        RETURN ENDMODULE",
    );
}
