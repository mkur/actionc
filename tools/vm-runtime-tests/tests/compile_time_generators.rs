use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};
use std::path::Path;

#[test]
fn mode_d_list_is_loaded_relocated_and_writable() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let program = compile_file(
                root.join("fixtures/runtime/compile_time_generators.act"),
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            let mut vm = CompilerVm::default();
            let profile = if runtime == Runtime::ActionCart {
                for (kind, name, base) in [
                    (ImageKind::Cartridge, "action.rom", DEFAULT_CART_BASE),
                    (ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE),
                ] {
                    vm.load_image_bytes(
                        kind,
                        name,
                        base,
                        std::fs::read(root.join("roms").join(name)).unwrap(),
                    )
                    .unwrap();
                }
                ExecutionProfile::CartridgeObject
            } else {
                ExecutionProfile::StandaloneObject
            };
            let load = vm
                .load_atari_object_for_execution(profile, program.object_bytes())
                .unwrap();
            let ram = vm.bus().ram();
            let base = load
                .segments
                .iter()
                .flat_map(|s| s.start..=s.end)
                .find(|&a| (0..3).all(|i| ram.read(a + i) == 0x70) && ram.read(a + 3) == 0x4d)
                .unwrap();
            for row in 0..96 {
                let address = base + 3 + 3 * row;
                assert_eq!(ram.read(address), 0x4d);
                assert_eq!(ram.read_word(address + 1), 0x5400);
            }
            assert_eq!(ram.read(base + 291), 0x41);
            assert_eq!(ram.read_word(base + 292), base);
            vm.bus_mut().ram_mut().write(0x600, 20);
            let result = VmRunner::new(vm).run(RunRequest {
                max_steps: 500,
                ..Default::default()
            });
            assert_eq!(
                result.stop_reason(),
                StopReason::StepLimit { max_steps: 500 }
            );
            assert_eq!(result.memory().read(0x601), 0x54);
            assert_eq!(result.memory().read(base + 20), 99);
        }
    }
}
