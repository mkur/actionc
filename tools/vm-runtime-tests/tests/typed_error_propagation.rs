use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{CompilerVm, ExecutionProfile, RunRequest, StopReason, VmRunner};
use std::path::Path;

fn image(source: &Path, goal: OptimizationGoal) -> Vec<u8> {
    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone)
        .with_optimization_goal(goal);
    compile_file(source, &options)
        .unwrap()
        .object_bytes()
        .to_vec()
}

fn run(image: &[u8], input: u8, len: u16) -> Vec<u8> {
    let mut vm = CompilerVm::default();
    vm.load_bundled_altirra_os().unwrap();
    vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, image)
        .unwrap();
    vm.bus_mut().ram_mut().write(0x600, input);
    let result = VmRunner::new(vm).run(RunRequest {
        stop_after_pc: Some(0x07f0),
        max_steps: 100_000,
        ..Default::default()
    });
    assert_eq!(result.stop_reason(), StopReason::PcReached { pc: 0x07f0 });
    (0x601..0x601 + len)
        .map(|p| result.vm.bus().ram().read(p))
        .collect()
}

#[test]
fn mir6502_standalone_two_reads() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let reference = image(Path::new("fixtures/typed-error-reference.act"), goal);
        let checked = image(
            Path::new("../../fixtures/nir/typed_error_propagation.act"),
            goal,
        );
        for (fail, expected) in [
            (0, [2, 2, 0x55, 0x88, 0xa5]),
            (1, [1, 1, 0x88, 0, 0xa5]),
            (2, [2, 1, 0x88, 0, 0xa5]),
        ] {
            assert_eq!(run(&reference, fail, 5), expected);
            assert_eq!(run(&checked, fail, 5), expected);
        }
    }
}

#[test]
fn mir6502_standalone_handlers() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let checked = image(Path::new("fixtures/typed-handlers.act"), goal);
        for (fail, count, seen) in [(0, 3, 1), (1, 1, 42), (2, 2, 42), (3, 3, 41)] {
            assert_eq!(run(&checked, fail, 3), [count, seen, 0xa5]);
        }
    }
}
