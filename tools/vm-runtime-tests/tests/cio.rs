//! Exercise the embedded CIO module without the picture loader.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CIO_COMMAND_CLOSE, CIO_COMMAND_GETCHR, CIO_COMMAND_OPEN, CompilerVm, ExecutionProfile,
    RunRequest, StopReason, VmRunner,
};
use std::path::Path;

#[test]
fn binary_read_returns_the_count_even_at_eof() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cio.act");
    let mut file: Vec<u8> = (0..=255).collect();
    file.extend([0, 0x0d, 0x0a, 0x88, 0xff]);

    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for (runtime, profile) in [
            (Runtime::Standalone, ExecutionProfile::StandaloneObject),
            (Runtime::ActionCart, ExecutionProfile::CartridgeObject),
        ] {
            let program = compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            let mut vm = CompilerVm::default();
            vm.load_bundled_altirra_os().unwrap();
            vm.load_atari_object_for_execution(profile, program.object_bytes())
                .unwrap();
            vm.add_host_file_bytes("D:BLOCK.BIN", file.clone());
            let ram = vm.bus_mut().ram_mut();
            ram.map(0x0350, &[0x0f; 16]).unwrap(); // busy
            ram.write(0x0370, 0xff); // free
            ram.map(0x0380, &[0xff; 16]).unwrap(); // past the last IOCB
            ram.write(0x0800 + file.len() as u16, 0x5a);

            let run = VmRunner::new(vm).run(RunRequest {
                stop_after_pc: Some(0x07f0),
                max_steps: 200_000,
                ..Default::default()
            });
            assert_eq!(
                run.stop_reason(),
                StopReason::PcReached { pc: 0x07f0 },
                "{mode:?} {runtime:?}"
            );
            let bus = run.vm.bus();
            let output = bus.decoded_cio_channel0_output();
            assert_eq!(
                output.lines().collect::<Vec<_>>(),
                [
                    "129", "134", "134", "134", "OK", "DATA 0", "DATA 256", "EOF 5", "EOF 0", "OK",
                    "133"
                ],
                "{mode:?} {runtime:?}"
            );
            let ram = bus.ram();
            for offset in 0..16 {
                assert_eq!(ram.read(0x0350 + offset), 0x0f);
                assert_eq!(ram.read(0x0380 + offset), 0xff);
            }
            for (i, &byte) in file.iter().enumerate() {
                assert_eq!(ram.read(0x0800 + i as u16), byte, "byte {i}");
            }
            assert_eq!(ram.read(0x0800 + file.len() as u16), 0x5a);

            // A zero-size block must not request a single character from CIO.
            let calls: Vec<_> = bus
                .cio_observations()
                .iter()
                .filter(|o| o.channel == Some(3))
                .collect();
            assert_eq!(
                calls.iter().map(|o| o.command).collect::<Vec<_>>(),
                [
                    CIO_COMMAND_OPEN,
                    CIO_COMMAND_GETCHR,
                    CIO_COMMAND_GETCHR,
                    CIO_COMMAND_GETCHR,
                    CIO_COMMAND_CLOSE,
                    CIO_COMMAND_GETCHR,
                ]
            );
            assert_eq!((calls[0].aux1, calls[0].aux2), (4, 17));
        }
    }
}
