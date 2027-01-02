#[path = "support/generics.rs"]
mod support;
use actionc::compiler::OptimizationGoal;
use std::path::Path;

fn check_stacks(name: &str) {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let bytes = support::execute(
            &Path::new("../../fixtures/runtime/generics").join(name),
            goal,
        );
        assert_eq!(&bytes[..4], &[1, 1, 17, 17]);
        assert_eq!(
            [bytes[16], bytes[34], bytes[48], bytes[66]],
            [0xa1, 0xa2, 0xb1, 0xb2]
        );
        assert_eq!(bytes[17], 0);
        assert_eq!(&bytes[18..34], &(1..=16).collect::<Vec<_>>());
        assert_eq!(&bytes[49..52], &[1, 0x34, 0x12]);
        assert_eq!(&bytes[64..66], &[8, 0x40]);
    }
}

#[atari_test::case]
fn concrete_stack_control() {
    check_stacks("concrete.act");
}

#[atari_test::case]
fn mixed_capacity_stacks() {
    check_stacks("capacity.act");
}

#[atari_test::case]
fn grid_dimensions_use_checked_products() {
    let bytes = support::execute(
        Path::new("../../fixtures/runtime/generics/grid.act"),
        OptimizationGoal::Balanced,
    );
    assert_eq!(&bytes[..4], &[0xc0, 3, 42, 99]);
}
