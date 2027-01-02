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

fn game(path: &str) {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
    use actionc_vm::{CompilerVm, ExecutionProfile, RunRequest, StopReason, VmRunner};
    for goal in GOALS {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_module_path("../../samples/generic-routines")
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(goal);
        let image = compile_file(Path::new(path), &options).unwrap_or_else(|e| panic!("{e}"));
        let mut vm = CompilerVm::default();
        vm.load_bundled_altirra_os().unwrap();
        let entry = vm
            .load_atari_object_for_execution(
                ExecutionProfile::StandaloneObject,
                image.object_bytes(),
            )
            .unwrap()
            .run_address
            .unwrap();
        let [lo, hi] = entry.to_le_bytes();
        vm.bus_mut()
            .ram_mut()
            .map(0x600, &[0x20, lo, hi, 0xEA])
            .unwrap();
        vm.set_pc(0x600);
        let result = VmRunner::new(vm).run(RunRequest {
            stop_after_pc: Some(0x603),
            max_steps: 100_000,
            ..Default::default()
        });
        assert_eq!(result.stop_reason(), StopReason::PcReached { pc: 0x603 });
        assert_eq!(result.vm.bus().cio_channel0_output(), b"16384\x9b");
    }
}
#[atari_test::case]
fn explicit_game() {
    game("../../fixtures/runtime/generics/explicit.act");
}

#[atari_test::case]
fn imported_record() {
    for goal in GOALS {
        let ram = support::execute(
            Path::new("../../fixtures/runtime/generics/record.act"),
            goal,
        );
        assert_eq!(&ram[..3], &[42, 0x34, 0x42]);
        let control = support::execute(
            Path::new("../../fixtures/runtime/generics/record-concrete.act"),
            goal,
        );
        assert_eq!(&control[..3], &ram[..3]);
    }
}

#[atari_test::case]
fn inferred_game() {
    game("../../samples/generic-routines/game.act");
}

#[atari_test::case]
fn inferred_control() {
    let exercise =
        include_str!("../../../fixtures/runtime/generics/exercise.act").replace("\r\n", "\n");
    let inferred =
        include_str!("../../../fixtures/runtime/generics/inferred.act").replace("\r\n", "\n");
    assert!(inferred.ends_with(&exercise.replace("Key(@", "(@").replace("Word(@", "(@")));
    let root = Path::new("../../fixtures/runtime/generics");
    for goal in GOALS {
        let control = support::execute(&root.join("concrete.act"), goal);
        let generic = support::execute(&root.join("inferred.act"), goal);
        assert_eq!(&generic[..0x43], &control[..0x43]);
    }
}

#[atari_test::case]
fn callbacks() {
    for goal in GOALS {
        let ram = support::execute(
            Path::new("../../fixtures/runtime/generics/callbacks.act"),
            goal,
        );
        assert_eq!(&ram[..10], &[2, 1, 1, 2, 27, 16, 54, 0, 0x44, 0x44]);
    }
}

#[atari_test::case]
fn checked_wrapper() {
    for goal in GOALS {
        let ram = support::execute(Path::new("../../fixtures/nir/generic_checked.act"), goal);
        assert_eq!(&ram[..4], &[2, 7, 42, 1]);
    }
}

#[atari_test::case]
fn circular_queues() {
    let root = Path::new("../../fixtures/runtime/generics");
    for capacity in [1u16, 256] {
        let [lo, hi] = (capacity + 6).to_le_bytes();
        for goal in GOALS {
            for variant in ["concrete", "generic"] {
                let path = root.join(format!("queue-{variant}-{capacity}.act"));
                let ram = support::execute(&path, goal);
                assert_eq!(&ram[..6], &[1, 1, lo, hi, 0, 0], "{}", path.display());
            }
        }
    }
}

#[path = "../../../tests/support/generic_scale.rs"]
mod scale;
#[atari_test::case]
fn live_calls() {
    for (n, distinct) in [(1, false), (32, false), (32, true)] {
        let path =
            std::env::temp_dir().join(format!("next-{}-{n}-{distinct}.act", std::process::id()));
        std::fs::write(&path, scale::next_calls(n, distinct)).unwrap();
        for goal in GOALS {
            let ram = support::execute(&path, goal);
            for (i, &byte) in ram.iter().take(n).enumerate() {
                assert_eq!(byte, if distinct { 1 } else { i as u8 + 1 });
            }
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[atari_test::case]
fn shared_globals_and_order() {
    for goal in GOALS {
        let ram = support::execute(
            Path::new("../../fixtures/runtime/generics/aliases.act"),
            goal,
        );
        assert_eq!(&ram[..5], &[1, 1, 2, 3, 2]);
        assert_eq!(ram[5], ram[7]);
        assert_eq!(ram[6], ram[7]);
        assert!(matches!(ram[7], 0x12 | 0x21));
    }
}
