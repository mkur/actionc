use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{RunRequest, StopReason, VmRunner};
use std::path::Path;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

#[atari_test::case]
fn standalone_music_installs_the_antic_display_list() {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/toolkit/modern/MUSIC.DEM");
    for (goal, origin) in [
        (OptimizationGoal::Size, 0x3000),
        (OptimizationGoal::Balanced, 0x3200),
    ] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(goal)
            .with_origin(origin);
        let image = compile_file(&source, &options).unwrap();
        let listing = image.source_listing();
        let list = symbols::global_address(&listing, "DL15");
        let [lo, hi] = symbols::routine_address(&listing, "Graphics15").to_le_bytes();
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_bundled_altirra_os().unwrap();
        vm.load_atari_object_for_execution(profile, image.object_bytes())
            .unwrap();

        // Call Graphics15 directly so the test needs no MUSIC.SCR disk image.
        vm.bus_mut()
            .ram_mut()
            .map(0x600, &[0x20, lo, hi, 0xea])
            .unwrap();
        vm.set_pc(0x600);
        let result = VmRunner::new(vm).run(RunRequest {
            max_steps: 2_000_000,
            stop_after_pc: Some(0x603),
            history_len: 8,
        });
        assert_eq!(result.stop_reason(), StopReason::PcReached { pc: 0x603 });
        let vm = result.into_vm();
        let ram = vm.bus().ram();
        assert_eq!(ram.read_word(0x230), list);
        assert_eq!(ram.read_word(0x58), 0x8010);
        assert_eq!(ram.read_word(0x294), 0x9e80);

        // The two bitmap regions straddle a 4 KiB ANTIC boundary. The last
        // instruction must jump back to the relocated start of the list.
        let mut expected = vec![0x70, 0x70, 0x70, 0x4e, 0x10, 0x80];
        expected.extend([0x0e; 101]);
        expected.extend([0x4e, 0x00, 0x90]);
        expected.extend([0x0e; 57]);
        expected.extend([0x42, 0x80, 0x9e, 2, 2, 2, 0x41]);
        expected.extend(list.to_le_bytes());
        for (i, byte) in expected.into_iter().enumerate() {
            assert_eq!(ram.read(list + i as u16), byte, "{goal:?} DL15 byte {i}");
        }
    }
}
