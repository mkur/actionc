use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use std::path::Path;

#[atari_test::case]
fn concrete_stack_control_compiles() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(goal);
        compile_file(
            Path::new("fixtures/runtime/generics/concrete.act"),
            &options,
        )
        .unwrap();
    }
}
