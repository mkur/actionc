//! Replay exactly one image captured by the standalone selection benchmark.
use actionc::compiler::{
    CompileMode, CompileOptions, CompiledProgram, OptimizationGoal, Runtime, compile_file,
};
use std::path::PathBuf;

pub fn image(case: &str) -> CompiledProgram {
    let dir = PathBuf::from(std::env::var_os("ACTIONC_SELECTION_IMAGE").unwrap());
    assert_eq!(dir.file_name().unwrap(), case);
    let goal = match dir.parent().unwrap().file_name().unwrap().to_str().unwrap() {
        "O2" => OptimizationGoal::Balanced,
        "Os" => OptimizationGoal::Size,
        "O3" => OptimizationGoal::Speed,
        _ => panic!("missing optimization goal"),
    };
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone)
        .with_optimization_goal(goal);
    let path = if case == "tn-standalone" {
        options = options.with_origin(0x2c00);
        "samples/tn/modern/TN.ACT"
    } else {
        options = options.with_origin(0x3000);
        if case == "robot-full" {
            for path in [
                "build/mr-robot/original",
                "samples/mr-robot/atari",
                "build/mr-robot/graphics",
            ] {
                options = options.with_module_path(root.join(path));
            }
        } else {
            assert_eq!(case, "robot-standalone");
            options = options.with_module_path(root.join("samples/mr-robot/practice"));
        }
        "samples/mr-robot/main.act"
    };
    let compiled = compile_file(root.join(path), &options).unwrap();
    assert_eq!(
        compiled.object_bytes(),
        std::fs::read(dir.join("xex")).unwrap()
    );
    compiled
}
