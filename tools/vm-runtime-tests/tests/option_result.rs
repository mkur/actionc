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
        .with_module_path("../../samples/option-result")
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
