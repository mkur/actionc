//! A recoverable read result using today's generic variants and the Atari CIO vector.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};
use std::path::Path;

#[test]
fn read_distinguishes_data_eof_and_closed_channel() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR"));
    let roms = project.join("../../roms");
    let os = std::fs::read(roms.join("altirraos-xl.rom")).unwrap();
    let cart = std::fs::read(roms.join("action.rom")).unwrap();
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let program = compile_file(
                project.join("fixtures/io-result.act"),
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();

            // $88 in the file is a real byte. Only $88 in the status register means EOF.
            for (file, sum) in [(vec![], 0), (vec![0, 0x88, 0xff, 1], 392)] {
                let mut vm = CompilerVm::default();
                vm.load_image_bytes(ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE, os.clone())
                    .unwrap();
                let profile = if runtime == Runtime::ActionCart {
                    vm.load_image_bytes(
                        ImageKind::Cartridge,
                        "action.rom",
                        DEFAULT_CART_BASE,
                        cart.clone(),
                    )
                    .unwrap();
                    ExecutionProfile::CartridgeObject
                } else {
                    ExecutionProfile::StandaloneObject
                };
                vm.load_atari_object_for_execution(profile, program.object_bytes())
                    .unwrap();
                vm.add_host_file_bytes("D:DATA.BIN", file);
                // The VM handles the host file, then passes the closed read to the OS.
                // Object execution skips OS startup, so initialize IOCB 1 as closed.
                vm.bus_mut().ram_mut().write(0x0350, 0xff);
                let result = VmRunner::new(vm).run(RunRequest {
                    max_steps: 100_000,
                    stop_after_pc: Some(0x07F0),
                    ..Default::default()
                });
                assert_eq!(
                    result.stop_reason(),
                    StopReason::PcReached { pc: 0x07F0 },
                    "{mode:?} {runtime:?} sum={sum}"
                );
                let expected = format!("SUM {sum}\nREAD ERROR 133\nSTILL RUNNING\n");
                let bytes: Vec<_> = expected
                    .bytes()
                    .map(|b| if b == b'\n' { 0x9b } else { b })
                    .collect();
                assert_eq!(
                    result.vm.bus().cio_channel0_output(),
                    bytes,
                    "{mode:?} {runtime:?}"
                );
            }
        }
    }
}
