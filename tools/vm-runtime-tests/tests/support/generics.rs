use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{CompilerVm, ExecutionProfile, RunRequest, StopReason, VmRunner};
use std::path::Path;

pub fn execute(path: &Path, goal: OptimizationGoal) -> Vec<u8> {
    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_module_path("../../samples/generic-routines")
        .with_runtime(Runtime::Standalone)
        .with_optimization_goal(goal);
    let image = compile_file(path, &options).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut vm = CompilerVm::default();
    vm.load_bundled_altirra_os().unwrap();
    vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, image.object_bytes())
        .unwrap();
    let result = VmRunner::new(vm).run(RunRequest {
        stop_after_pc: Some(0x07f0),
        max_steps: 200_000,
        ..Default::default()
    });
    assert_eq!(result.stop_reason(), StopReason::PcReached { pc: 0x07f0 });
    eprintln!(
        "{} {goal:?} {} bytes {} cycles",
        path.display(),
        image.object_bytes().len(),
        result.vm.cpu().cycles()
    );
    (0x600..0x700)
        .map(|p| result.vm.bus().ram().read(p))
        .collect()
}
