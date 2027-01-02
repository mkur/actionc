//! Exercise the embedded CIO module without the picture loader.
use actionc::compiler::{CompileMode, Runtime, compile_file};
use actionc_vm::{
    CIO_COMMAND_CLOSE, CIO_COMMAND_GETCHR, CIO_COMMAND_OPEN, CIO_COMMAND_PUTCHR, CompilerVm,
    ExecutionProfile, RunRequest, StopReason, VmRunner,
};
use std::path::Path;
#[path = "support/io_modes.rs"]
mod io_modes;

fn run_fixture(
    mir_standalone: bool,
    name: &str,
    check: impl Fn(&CompilerVm, &[u8], CompileMode, Runtime),
) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    let mut file: Vec<u8> = (0..=255).collect();
    file.extend([0, 0x0d, 0x0a, 0x88, 0xff]);

    for (mode, runtime, options) in io_modes::cases(mir_standalone) {
        let program = compile_file(&source, &options).unwrap();
        let mut vm = CompilerVm::default();
        let profile = if runtime == Runtime::Standalone {
            ExecutionProfile::StandaloneObject
        } else {
            ExecutionProfile::CartridgeObject
        };
        vm.load_bundled_altirra_os().unwrap();
        vm.load_atari_object_for_execution(profile, program.object_bytes())
            .unwrap();
        vm.add_host_file_bytes("D:BLOCK.BIN", file.clone());
        vm.add_host_file_bytes("D:OTHER.BIN", vec![0x70, 0x71, 0x72]);
        vm.add_host_output("D:COPY.BIN");
        let ram = vm.bus_mut().ram_mut();
        ram.map(0x0350, &[0x0f; 16]).unwrap(); // busy
        ram.write(0x0360, 0xff); // free
        ram.write(0x0370, 0xff); // free
        ram.map(0x0380, &[0xff; 16]).unwrap(); // untouched channel
        ram.map(0x0800, &[0x5a; 16]).unwrap();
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
        check(&run.vm, &file, mode, runtime);
    }
}

#[atari_test::case]
fn binary_read_returns_the_count_even_at_eof() {
    check_binary_read_returns_the_count_even_at_eof(false);
}

#[atari_test::case]
fn binary_read_returns_the_count_even_at_eof_mir6502_standalone() {
    check_binary_read_returns_the_count_even_at_eof(true);
}

fn check_binary_read_returns_the_count_even_at_eof(mir_standalone: bool) {
    run_fixture(mir_standalone, "cio.act", |vm, file, mode, runtime| {
        let bus = vm.bus();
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
    });
}

#[atari_test::case]
fn burst_io_copies_binary_data_including_the_partial_last_block() {
    check_burst_io_copies_binary_data_including_the_partial_last_block(false);
}

#[atari_test::case]
fn burst_io_copies_binary_data_including_the_partial_last_block_mir6502_standalone() {
    check_burst_io_copies_binary_data_including_the_partial_last_block(true);
}

fn check_burst_io_copies_binary_data_including_the_partial_last_block(mir_standalone: bool) {
    run_fixture(
        mir_standalone,
        "cio-burst.act",
        |vm, file, mode, runtime| {
            let output = vm.bus().decoded_cio_channel0_output();
            assert_eq!(
                output.lines().collect::<Vec<_>>(),
                [
                    "OK", "OK", "DATA 0", "OK", "DATA 256", "OK", "EOF 5", "OK", "OK", "OK", "133",
                    "133", "134"
                ],
                "{mode:?} {runtime:?}"
            );
            assert_eq!(vm.host_file_bytes("D:COPY.BIN"), Some(file));

            // Empty blocks bypass CIO. Each nonempty transfer uses one GET or PUT,
            // including the two attempts on closed channels.
            let transfers = vm
                .bus()
                .cio_observations()
                .iter()
                .filter(|o| matches!(o.channel, Some(2 | 3)))
                .filter(|o| matches!(o.command, CIO_COMMAND_GETCHR | CIO_COMMAND_PUTCHR))
                .map(|o| (o.command, o.length))
                .collect::<Vec<_>>();
            assert_eq!(
                transfers,
                [
                    (CIO_COMMAND_GETCHR, 256),
                    (CIO_COMMAND_PUTCHR, 256),
                    (CIO_COMMAND_GETCHR, 256),
                    (CIO_COMMAND_PUTCHR, 5),
                    (CIO_COMMAND_GETCHR, 1),
                    (CIO_COMMAND_PUTCHR, 1),
                ]
            );
        },
    );
}

#[atari_test::case]
fn buffered_reads_and_skips_preserve_partial_eof_and_isolate_channels() {
    check_buffered_reads_and_skips_preserve_partial_eof_and_isolate_channels(false);
}

#[atari_test::case]
fn buffered_reads_and_skips_preserve_partial_eof_and_isolate_channels_mir6502_standalone() {
    check_buffered_reads_and_skips_preserve_partial_eof_and_isolate_channels(true);
}

fn check_buffered_reads_and_skips_preserve_partial_eof_and_isolate_channels(mir_standalone: bool) {
    check_reader(mir_standalone, "cio-reader.act");
}

#[atari_test::case]
fn typed_reader_mir6502_standalone() {
    check_reader(true, "cio-typed.act");
}

fn check_reader(mir_standalone: bool, fixture: &str) {
    run_fixture(mir_standalone, fixture, |vm, _, mode, runtime| {
        let bus = vm.bus();
        let output = bus.decoded_cio_channel0_output();
        assert_eq!(
            output.lines().collect::<Vec<_>>(),
            ["133", "EOF", "EOF", "EOF"],
            "{mode:?} {runtime:?}"
        );

        let expected = [
            0, 61, 62, 63, 64, 65, 254, 255, 0, 13, 10, 255, 0x70, 0x71, 0x72, 0x5a,
        ];
        for (i, byte) in expected.into_iter().enumerate() {
            assert_eq!(
                bus.ram().read(0x0800 + i as u16),
                byte,
                "{mode:?} {runtime:?} byte {i}"
            );
        }

        // Channel 2 has one failed GET before open and five refills. Channel 3
        // reads three individual bytes and checks EOF once.
        let requests = |channel| {
            bus.cio_observations()
                .iter()
                .filter(|o| o.channel == Some(channel) && o.command == CIO_COMMAND_GETCHR)
                .map(|o| o.length)
                .collect::<Vec<_>>()
        };
        assert_eq!(requests(2), [64; 6]);
        assert_eq!(requests(3), [1; 4]);
    });
}

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

#[path = "support/cio_device.rs"]
mod cio_device;

fn controlled_device(
    fixture: &str,
    options: &actionc::compiler::CompileOptions,
    expected_calls: usize,
    respond: impl FnMut(&mut CompilerVm, usize) -> (u8, u8),
) -> CompilerVm {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(fixture);
    let program = compile_file(path, options).unwrap();
    cio_device::run(fixture, &program, expected_calls, respond)
}

#[atari_test::case]
fn raw_block_reports_zero_progress_separately_from_eof() {
    let source = support::Source::new(
        "MODULE RAWBLOCK
         USE ATARI.CIO
         BYTE ARRAY data(4)
         CARD count=$600
         BYTE eof=$602
         PROC Done=$7F0()
         PROC Main()
           count=99 eof=99
           CASE CIO.BGet(2,@data(0),4) OF
             WHEN .OK(part) THEN count=part.count eof=part.atEnd
             WHEN .ERROR(e) THEN eof=BYTE(e)
           ESAC
           Done()
         RETURN ENDMODULE",
    );
    for (_, _, options) in io_modes::cases(true) {
        let program = compile_file(&source.0, &options).unwrap();
        for (status, eof) in [(1, 0), (0x88, 1)] {
            let vm = cio_device::run("raw block", &program, 1, |vm, _| {
                cio_device::block(vm, 4, &[], status)
            });
            assert_eq!(vm.bus().ram().read_word(0x600), 0);
            assert_eq!(vm.bus().ram().read(0x602), eof);
        }
    }
}

#[atari_test::case]
fn short_blocks_drain_before_eof_or_a_sticky_device_failure() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cio-refill.act");
    for (_, _, options) in io_modes::cases(true) {
        let program = compile_file(&path, &options).unwrap();
        // The first GET is short without EOF. The second completes the request
        // exactly, ends early, makes no progress, or reports an unnamed error.
        for (tail, status, first, later) in [
            (&[0xff][..], 0x88, 0, 0x88),
            (&[][..], 0x88, 0x88, 0x88),
            (&[][..], 1, 0x90, 0x90),
            (&[][..], 0xfe, 0xfe, 0xfe),
        ] {
            let vm = cio_device::run("refill", &program, 2, |vm, n| {
                if n == 0 {
                    cio_device::block(vm, 4, &[0, 0x88], 1)
                } else {
                    cio_device::block(vm, 4, tail, status)
                }
            });
            let expected = [
                0,
                0x88,
                tail.first().copied().unwrap_or(0x55),
                0x55,
                first,
                later,
                0,
                0,
                later,
                first,
            ];
            for (i, byte) in expected.into_iter().enumerate() {
                assert_eq!(
                    vm.bus().ram().read(0x600 + i as u16),
                    byte,
                    "status {status}, index {i}"
                );
            }
        }
    }
}

#[atari_test::case]
fn all_status_bytes_use_the_typed_local_handler() {
    for (_, _, options) in io_modes::cases(true) {
        let vm = controlled_device("cio-status.act", &options, 256, |vm, n| {
            assert_eq!(vm.cpu().registers().x, 0x30);
            assert_eq!(vm.bus().ram().read(0x0372), CIO_COMMAND_CLOSE);
            (0, n as u8)
        });
        let ram = vm.bus().ram();
        for (i, width) in [1, 2, 2, 2, 3, 3, 4].into_iter().enumerate() {
            assert_eq!(ram.read(0x0600 + i as u16), width, "width {i}");
        }
        for y in 0u16..=255 {
            let code = if y < 128 { 0x88 } else { y as u8 };
            let named = if matches!(y, 128..=147 | 160..=171) {
                y as u8
            } else {
                0
            };
            assert_eq!(ram.read(0x0800 + y), code, "numeric {y}");
            assert_eq!(ram.read(0x0900 + y), named, "named {y}");
            assert_eq!(ram.read(0x0a00 + y), u8::from(y < 128), "continued {y}");
        }
    }
}

#[atari_test::case]
fn checked_calls_require_the_right_context_and_error_type() {
    let options = actionc::compiler::CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone);
    for (handler, body, diagnostic) in [
        (
            "CIO.IOError",
            "LET part=CIO.BGet(2,@data(0),16)? CIO.Close(2)?",
            None,
        ),
        (
            "CIO.IOError",
            "CIO.BGet(2,@data(0),16)?",
            Some("OK carries a value"),
        ),
        (
            "CIO.IOError",
            "Buf.InitReader(@input,2,0,0) Buf.SkipBytes(@input,1)? Buf.ReadBytes(@input,@data(0),16)?",
            None,
        ),
        (
            "CIO.IOError",
            "Buf.ReadByte(@input)?",
            Some("OK carries a value"),
        ),
        ("CIO.IOError", "data(0)?", Some("? requires exactly")),
        ("BYTE", "CIO.Close(2)?", Some("cannot forward")),
    ] {
        let source = support::Source::new(&format!(
            "MODULE Checks USE ATARI.CIO USE ATARI.CIO.BUFFER AS Buf Buf.Reader input BYTE ARRAY data(16)
             PROC Main() ON {handler}(e) RETURN {body} RETURN ENDMODULE"
        ));
        let result = compile_file(&source.0, &options);
        if let Some(message) = diagnostic {
            let error = result.unwrap_err();
            assert!(
                error
                    .diagnostics()
                    .iter()
                    .any(|d| d.message.contains(message)),
                "{body}: {error:?}"
            );
        } else {
            // Reaching BGet must not pull either character ASM entry into the image.
            let listing = result.unwrap().source_listing();
            assert!(!listing.contains("; ===== PROC ATARI.CIO.DRIVER.INPUT."));
            assert!(!listing.contains("; ===== PROC ATARI.CIO.DRIVER.OUTPUT."));
        }
    }
}

#[atari_test::case]
fn character_transfers_use_a_for_data_and_y_for_status() {
    for (_, _, options) in io_modes::cases(false)
        .into_iter()
        .chain(io_modes::cases(true))
    {
        let vm = controlled_device("cio-characters.act", &options, 515, |vm, n| {
            let regs = vm.cpu().registers();
            let ram = vm.bus().ram();
            let write = n == 514 || (n < 512 && n % 2 == 1);
            let x = if write { 0x70 } else { 0x10 };
            assert_eq!(regs.x, x);
            let addr = 0x340 + u16::from(x);
            assert_eq!(ram.read_word(addr + 8), 0);
            assert_eq!(
                ram.read(addr + 2),
                if write {
                    CIO_COMMAND_PUTCHR
                } else {
                    CIO_COMMAND_GETCHR
                }
            );
            match n {
                512 => (42, 0x88),
                513 => (42, 0xfe),
                514 => {
                    assert_eq!(regs.a, b'X');
                    (0, 0x90)
                }
                _ if write => {
                    assert_eq!(regs.a, (n / 2) as u8);
                    (0, 1)
                }
                _ => ((n / 2) as u8, 1),
            }
        });
        let ram = vm.bus().ram();
        for (i, code) in [134, 134, 136, 254, 144].into_iter().enumerate() {
            assert_eq!(ram.read(0x600 + i as u16), code);
        }
    }
}

#[atari_test::case]
fn word_reads_stop_at_the_failed_byte_and_skip_callbacks() {
    for (_, _, options) in io_modes::cases(true) {
        // Fail high, low, then the third read. Only a complete fourth run echoes.
        let reads = [
            (0, 0x8a),
            (1, 1),
            (0, 0x88),
            (2, 1),
            (3, 1),
            (0, 0x90),
            (0x88, 1),
            (0xff, 1),
            (0x9b, 1),
        ];
        let vm = controlled_device("cio-word.act", &options, reads.len() + 1, |vm, n| {
            let regs = vm.cpu().registers();
            if n == reads.len() {
                assert_eq!((regs.x, regs.a), (0x30, 0x9b));
                assert_eq!(vm.bus().ram().read(0x372), CIO_COMMAND_PUTCHR);
                (0, 1)
            } else {
                assert_eq!(regs.x, 0x20);
                assert_eq!(vm.bus().ram().read(0x362), CIO_COMMAND_GETCHR);
                reads[n]
            }
        });
        for (i, (error, word)) in [(0x8a, 0), (0x88, 0), (0x90, 0x203), (0, 0x88ff)]
            .into_iter()
            .enumerate()
        {
            let ram = vm.bus().ram();
            let i = i as u16;
            assert_eq!(ram.read(0x600 + i), error);
            assert_eq!(ram.read(0x610 + i), u8::from(i == 3));
            assert_eq!(ram.read_word(0x620 + 2 * i), word);
        }
    }
}

#[atari_test::case]
fn character_echo_preserves_binary_data_and_reports_closed_input() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cio-echo.act");
    for (_, _, options) in io_modes::cases(true) {
        let program = compile_file(&path, &options).unwrap();
        let listing = program.source_listing();
        assert!(!listing.contains("; ===== PROC ATARI.CIO.BUFFER."));
        assert!(!listing.contains("; ===== PROC RESULTS.Map "));
        for data in [&[][..], &[0, 0x88, 0x9b, 0xff][..]] {
            let mut vm = CompilerVm::default();
            vm.load_bundled_altirra_os().unwrap();
            vm.load_atari_object_for_execution(
                ExecutionProfile::StandaloneObject,
                program.object_bytes(),
            )
            .unwrap();
            vm.add_host_file_bytes("D:INPUT.BIN", data);
            vm.add_host_output("D:COPY.BIN");
            let ram = vm.bus_mut().ram_mut();
            ram.write(0x360, 0xff);
            ram.write(0x370, 0xff);
            ram.map(0x380, &[0x5a; 16]).unwrap();
            let run = VmRunner::new(vm).run(RunRequest {
                stop_after_pc: Some(0x7f0),
                max_steps: 100_000,
                ..Default::default()
            });
            assert_eq!(run.stop_reason(), StopReason::PcReached { pc: 0x7f0 });
            assert_eq!(run.vm.host_file_bytes("D:COPY.BIN"), Some(data));
            assert_eq!(run.memory().read(0x600), 133);
            for offset in 0..16 {
                assert_eq!(run.memory().read(0x380 + offset), 0x5a);
            }
        }
    }
}

#[atari_test::case]
fn xio_stages_the_specification_and_preserves_auxiliary_bytes() {
    let requests = [
        (0x0e, 0, 0, 0, 1),
        (0xff, 0x12, 0x34, 255, 0xed),
        (0x20, 0, 0, 255, 0),
    ];
    for (_, _, options) in io_modes::cases(false)
        .into_iter()
        .chain(io_modes::cases(true))
    {
        let vm = controlled_device("cio-xio.act", &options, requests.len(), |vm, n| {
            let (command, aux1, aux2, len, status) = requests[n];
            assert_eq!(vm.cpu().registers().x, 0x30);
            let ram = vm.bus().ram();
            assert_eq!(ram.read(0x372), command);
            assert_eq!(ram.read_word(0x378), 0);
            assert_eq!((ram.read(0x37a), ram.read(0x37b)), (aux1, aux2));
            let buffer = ram.read_word(0x374);
            assert_eq!(ram.read(0x800), len as u8);
            for i in 0..len {
                assert_eq!(ram.read(buffer + i), (i + 1) as u8);
                assert_eq!(ram.read(0x801 + i), (i + 1) as u8);
            }
            assert_eq!(ram.read(buffer + len), 0x9b);
            (0, status)
        });
        let ram = vm.bus().ram();
        for (i, code) in [134, 132, 0, 0xed, 0].into_iter().enumerate() {
            assert_eq!(ram.read(0x600 + i as u16), code);
        }
        for addr in (0x340..0x370).chain(0x380..0x3d0) {
            assert_eq!(ram.read(addr), 0x5a, "unexpected write at {addr:#x}");
        }
    }
}
