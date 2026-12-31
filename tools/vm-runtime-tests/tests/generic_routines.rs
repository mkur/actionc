#[path = "support/generics.rs"]
mod support;
use actionc::compiler::OptimizationGoal;
use std::path::Path;
const GOALS: [OptimizationGoal; 2] = [OptimizationGoal::Balanced, OptimizationGoal::Size];

#[atari_test::case]
fn explicit_scalar_instances() {
    for goal in GOALS {
        let ram = support::execute(Path::new("../../fixtures/nir/generic_routines.act"), goal);
        assert_eq!(&ram[..4], &[0xfe, 0x67, 0x45, 9]);
    }
}

#[atari_test::case]
fn private_state() {
    for goal in GOALS {
        let ram = support::execute(Path::new("../../fixtures/runtime/generics/state.act"), goal);
        assert_eq!(&ram[..4], &[1, 1, 2, 0]);
    }
}
