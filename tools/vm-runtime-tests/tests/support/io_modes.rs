use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime};

pub fn cases(mir_standalone: bool) -> Vec<(CompileMode, Runtime, CompileOptions)> {
    use CompileMode::{Mir6502, Optimized};
    use Runtime::{ActionCart, Standalone};
    if mir_standalone {
        [OptimizationGoal::Balanced, OptimizationGoal::Size]
            .map(|goal| {
                (
                    Mir6502,
                    Standalone,
                    CompileOptions::for_mode(Mir6502)
                        .with_runtime(Standalone)
                        .with_optimization_goal(goal),
                )
            })
            .into()
    } else {
        [
            (Optimized, Standalone),
            (Optimized, ActionCart),
            (Mir6502, ActionCart),
        ]
        .map(|(mode, runtime)| {
            (
                mode,
                runtime,
                CompileOptions::for_mode(mode).with_runtime(runtime),
            )
        })
        .into()
    }
}
