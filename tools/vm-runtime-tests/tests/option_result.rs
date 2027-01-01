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
    let source = support::Source::new(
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
    for goal in GOALS {
        let program = build(&source.0, goal);
        assert_eq!(
            variants::execute(program.object_bytes(), Runtime::Standalone, Some(105))[0],
            41
        );
    }
}
