use actionc_vm::{CompilerVm, ExecutionProfile, RunRequest, StopReason, VmRunner};

#[test]
fn cartridge_error_reports_the_y_register() {
    // Original arbitrary/legacy codes and every actionc extension use the
    // unchanged cartridge formatter. A and X deliberately differ from Y.
    for code in [51, 100, 101, 102, 103, 104, 105, 106, 128, 136] {
        check_cartridge_error(code);
    }
}

fn check_cartridge_error(code: u8) {
    let mut vm = CompilerVm::default();
    vm.prepare_execution_profile(ExecutionProfile::OriginalCompiler)
        .unwrap();
    vm.reset_cpu();
    for _ in 0..1_000_000 {
        vm.step_cpu().unwrap();
    }
    assert_eq!(vm.bus().ram().read(0x04CB), 0x4C);
    vm.bus_mut()
        .ram_mut()
        .map(
            0x3000,
            &[
                0xA9, 0x11, // LDA #17
                0xA2, 0x22, // LDX #34
                0xA0, code, // LDY #reported code
                0x20, 0xCB, 0x04, // JSR Error
                0xA9, 0xA5, 0x8D, 0xFF, 0x06, // mark unexpected return
                0x4C, 0x0E, 0x30,
            ],
        )
        .unwrap();
    vm.set_pc(0x3000);
    let outcome = VmRunner::new(vm).run(RunRequest {
        max_steps: 300_000,
        // Pinned ROM: stop as SPLErr enters the monitor, before it clears the
        // diagnostic. MAIN.IO SysErr converts Y into the string at $0550.
        stop_after_pc: Some(0xB889),
        history_len: 8,
    });
    assert_eq!(
        outcome.stop_reason(),
        StopReason::PcReached { pc: 0xB889 },
        "Error must enter the monitor"
    );
    let text = code.to_string();
    let expected: Vec<_> = std::iter::once(text.len() as u8)
        .chain(text.bytes())
        .collect();
    assert_eq!(
        (0x550..0x550 + expected.len() as u16)
            .map(|a| outcome.memory().read(a))
            .collect::<Vec<_>>(),
        expected,
        "Error({code})"
    );
    assert_ne!(outcome.memory().read(0x06FF), 0xA5);
}

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

#[test]
fn nested_cio_preserves_a_word_across_success_and_returning_error() {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (pointer, opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "opcode=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        let source = support::Source::new(&format!(
            "BYTE hits=$E0, opcode=$04CB CARD vector={pointer}, result=$0680
             PROC Handler() hits==+1 RETURN
             PROC Send() PutD(1,65) RETURN
             PROC Forward() Send() RETURN
             CARD FUNC Across(CARD keep) Forward() RETURN(keep+1)
             PROC Main() {opcode} vector=@Handler result=Across($1234) DO OD"
        ));
        let image = compile_file(&source.0, &CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(runtime).with_origin(0x3000)).unwrap();
        let listing = image.source_listing();
        let home = listing.lines().find_map(|line| {
            let address = line.strip_prefix("param_Across_keep = $")?;
            u16::from_str_radix(address, 16).ok()
        }).expect("live caller word has a fixed home");
        assert!((0xa0..0xff).contains(&home) && home != 0xe0, "{runtime:?}: {home:#06x}");
        for status in [1, 0x82] {
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, image.object_bytes()).unwrap();
            let ram = vm.bus_mut().ram_mut();
            ram.write(0xe0, 0x39);
            ram.write(0x0682, 0x5a);
            ram.map(0x0780, &[0xa0, status, 0x60]).unwrap();
            let mut transfers = 0;
            for _ in 0..10_000 {
                if vm.cpu().registers().pc == actionc_vm::CIOV {
                    transfers += 1;
                    vm.set_pc(0x0780);
                }
                vm.step_cpu().unwrap();
                if vm.bus().ram().read_word(0x0680) == 0x1235 {
                    break;
                }
            }
            assert_eq!(transfers, 1, "{runtime:?}");
            let ram = vm.bus().ram();
            assert_eq!(ram.read_word(0x0680), 0x1235, "{runtime:?} status {status}");
            assert_eq!(ram.read(0x0682), 0x5a, "{runtime:?}");
            assert_eq!(ram.read(0xe0), 0x39 + u8::from(status == 0x82), "{runtime:?}");
        }
    }
}

#[test]
fn nested_character_input_changes_the_result_only_when_called() {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};

    let source = support::Source::new(
        ";@actionc error-vector default
         BYTE shouldRead=$0682, observed=$0683 CARD result=$0680
         PROC ReadIfRequested()
           IF shouldRead<>0 THEN observed=GetD(1) FI
         RETURN
         PROC Forward() ReadIfRequested() RETURN
         CARD FUNC Across(CARD keep) Forward() RETURN(keep+1)
         PROC Main() result=Across($1234) DO OD",
    );
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let image = compile_file(&source.0, &CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(runtime).with_origin(0x3000)).unwrap();
        assert!(image.source_listing().lines().any(|line| line.starts_with("param_Across_keep = $00")));
        for read in [false, true] {
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, image.object_bytes()).unwrap();
            let ram = vm.bus_mut().ram_mut();
            ram.write(0x0682, u8::from(read));
            ram.write(0x0683, 0x5a);
            ram.map(0x0780, &[0xa9, 0x47, 0xa0, 1, 0x60]).unwrap();
            let mut transfers = 0;
            for _ in 0..10_000 {
                if vm.cpu().registers().pc == actionc_vm::CIOV {
                    transfers += 1;
                    vm.set_pc(0x0780);
                }
                vm.step_cpu().unwrap();
                if vm.bus().ram().read_word(0x0680) == 0x1235 {
                    break;
                }
            }
            let ram = vm.bus().ram();
            assert_eq!(transfers, usize::from(read), "{runtime:?}");
            assert_eq!(ram.read_word(0x0680), 0x1235, "{runtime:?}");
            assert_eq!(ram.read(0x0683), if read { 0x47 } else { 0x5a }, "{runtime:?}");
        }
    }
}

#[test]
fn mir6502_resumes_with_the_live_caller_value_after_a_custom_error() {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (vector, install) = match runtime {
            Runtime::ActionCart => ("$04CC", "opcode=$4C errorVec=@Callback"),
            Runtime::Standalone => ("$000A", "errorVec=@Callback"),
        };
        for installed_by_program in [true, false] {
            let setup = if installed_by_program { install } else { "" };
            // A visible installation overrides the root's default-vector declaration.
            let header = if installed_by_program { ";@actionc error-vector default\n" } else { "" };
            let src = support::Source::new(&format!(
                "{header}BYTE scratch=$E0, opcode=$04CB, result=$0680 CARD errorVec={vector}
                 PROC Callback() scratch==+1 RETURN
                 BYTE FUNC Across(BYTE keep) Error(130,0,130) keep==+1 RETURN(keep)
                 PROC Main() {setup} result=Across(23) DO OD"
            ));
            let options = CompileOptions::for_mode(CompileMode::Mir6502)
                .with_origin(0x3000)
                .with_runtime(runtime)
                .with_initial_error_handler_exits(installed_by_program);
            let image = compile_file(&src.0, &options).unwrap();
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, image.object_bytes())
                .unwrap();
            let ram = vm.bus_mut().ram_mut();
            ram.write(0xe0, 0x39);
            // The alternative loader installs INC $E0 / RTS before the program starts.
            if !installed_by_program {
                ram.map(0x0780, &[0xe6, 0xe0, 0x60]).unwrap();
                match runtime {
                    Runtime::ActionCart => ram.map(0x04cb, &[0x4c, 0x80, 0x07]).unwrap(),
                    Runtime::Standalone => ram.map(0x000a, &[0x80, 0x07]).unwrap(),
                }
            }
            let outcome = VmRunner::new(vm).run(RunRequest {
                max_steps: 10_000,
                stop_after_pc: None,
                history_len: 8,
            });
            assert_eq!(outcome.memory().read(0xe0), 0x3a, "{runtime:?} {setup}");
            assert_eq!(outcome.memory().read(0x0680), 24, "{runtime:?} {setup}");
        }
    }
}

#[test]
fn reviewed_cio_output_preserves_a_live_value_across_returning_errors() {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (pointer, install_opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "opcode=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        let src = support::Source::new(&format!(
            "BYTE hits=$C8, opcode=$04CB, result=$0680, channel=$B7 CARD vec={pointer}
             PROC Handler() hits==+1 IF hits=$3E THEN channel=4 FI RETURN
             BYTE FUNC Across(BYTE keep)
               PutE() Print(\"\") PrintD(7,\"\") Print(\"abc\") PrintD(3,\"XY\")
               PrintC(65535) PrintCE(42) Plot(309,42)
               keep==+1 RETURN(keep)
             PROC Main() {install_opcode} vec=@Handler channel=2 result=Across(23) DO OD"
        ));
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_origin(0x3000)
            .with_runtime(runtime);
        let expected: &[(u8, &[u8])] = &[
            (2, b"\x9b"),
            (2, b"abc"),
            (3, b"XY"),
            (2, b"65535"),
            (2, b"42"),
            (2, b"\x9b"),
            (6, b"\x37"),
        ];
        for integer_formatter in [false, true] {
            let image = compile_file(
                &src.0,
                &options.clone().with_integer_card_output(integer_formatter),
            )
            .unwrap();
            for status in [1, 0x82] {
                let (mut vm, profile) = support::vm_for(runtime);
                if runtime == Runtime::Standalone {
                    // The shared standalone setup omits the ROM. CToStr uses IFP and FASC.
                    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../roms/altirraos-xl.rom");
                    vm.load_image_bytes(
                        actionc_vm::ImageKind::Rom,
                        "altirraos-xl.rom",
                        actionc_vm::OS_ROM_BASE,
                        std::fs::read(path).unwrap(),
                    )
                    .unwrap();
                }
                vm.load_atari_object_for_execution(profile, image.object_bytes())
                    .unwrap();
                let ram = vm.bus_mut().ram_mut();
                ram.write(0xc8, 0x39);
                ram.write(0x0680, 0);
                ram.write(0x02fd, 0x37);
                // Supply a device result at CIOV. The real SYS wrapper handles
                // the status and dispatches Error through the selected vector.
                ram.map(0x0780, &[0xa0, status, 0x60]).unwrap();
                let mut transfers = 0;
                for _ in 0..10_000 {
                    let regs = vm.cpu().registers();
                    if regs.pc == actionc_vm::CIOV {
                        let ram = vm.bus().ram();
                        let iocb = u16::from(regs.x);
                        assert_eq!(ram.read(actionc_vm::IOCB_COMMAND_BASE + iocb), 0x0b);
                        let length = ram.read_word(actionc_vm::IOCB_LENGTH_BASE + iocb);
                        let &(channel, payload) = expected
                            .get(transfers)
                            .unwrap_or_else(|| panic!("{runtime:?} unexpected CIO transfer"));
                        if channel == 6 {
                            assert_eq!(ram.read(0x54), 42);
                            assert_eq!(ram.read_word(0x55), 309);
                        }
                        let channel = if status == 0x82 && transfers == 5 {
                            4
                        } else {
                            channel
                        };
                        assert_eq!(regs.x, channel << 4);
                        if let [byte] = payload {
                            assert_eq!((regs.a, length), (*byte, 0));
                        } else {
                            assert_eq!(usize::from(length), payload.len());
                            let buffer = ram.read_word(actionc_vm::IOCB_BUFFER_BASE + iocb);
                            for (offset, &byte) in payload.iter().enumerate() {
                                assert_eq!(ram.read(buffer + offset as u16), byte);
                            }
                        }
                        transfers += 1;
                        vm.set_pc(0x0780);
                    }
                    vm.step_cpu().unwrap();
                    if vm.bus().ram().read(0x0680) == 24 {
                        break;
                    }
                }
                assert_eq!(transfers, expected.len(), "{runtime:?}");
                assert_eq!(
                    vm.bus().ram().read(0xc8),
                    0x39 + expected.len() as u8 * u8::from(status == 0x82),
                    "{runtime:?}"
                );
                assert_eq!(
                    vm.bus().ram().read(0x0680),
                    24,
                    "{runtime:?} status={status:#04x}"
                );
            }
        }
    }
}

#[test]
fn record_output_preserves_a_live_value_across_returning_errors() {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
    use actionc_vm::{CIOV, IOCB_BUFFER_BASE, IOCB_COMMAND_BASE, IOCB_LENGTH_BASE};

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (vector, opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "jump=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        for (call, channel, payload) in [
            ("PrintE(\"ABC\")", 2, b"ABC".as_slice()),
            ("PrintE(\"\")", 2, b"".as_slice()),
            ("PrintDE(3,\"DEF\")", 3, b"DEF".as_slice()),
            ("PrintDE(3,\"\")", 3, b"".as_slice()),
        ] {
            let source = support::Source::new(&format!(
                "BYTE hits=$EC, jump=$04CB, result=$0680, deviceByte=$B7 CARD vec={vector}
                 PROC Handler() hits==+1 RETURN
                 BYTE FUNC Across(BYTE keep) {call} keep==+1 RETURN(keep)
                 PROC Main() {opcode} vec=@Handler deviceByte=2 result=Across(23) DO OD"
            ));
            let options = CompileOptions::for_mode(CompileMode::Mir6502)
                .with_origin(0x3000)
                .with_runtime(runtime);
            let image = compile_file(&source.0, &options).unwrap();
            for status in [1, 0x82, 0] {
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, image.object_bytes())
                    .unwrap();
                let ram = vm.bus_mut().ram_mut();
                ram.write(0xec, 0);
                ram.write(0x0680, 0);
                ram.map(0x0780, &[0xa0, status, 0x60, 0xa0, 0x82, 0x60])
                    .unwrap();
                // Status zero sets Z and forces Prt's second transfer for a
                // nonempty record. Fail that transfer to check final status.
                let fallback = status == 0 && !payload.is_empty();
                let expected = 1 + usize::from(fallback);
                let mut transfers = 0;
                for _ in 0..10_000 {
                    let regs = vm.cpu().registers();
                    if regs.pc == CIOV {
                        assert!(
                            transfers < expected,
                            "{runtime:?} {call} status {status:02X}"
                        );
                        assert_eq!(regs.x, channel << 4);
                        let iocb = u16::from(regs.x);
                        let ram = vm.bus().ram();
                        let length = ram.read_word(IOCB_LENGTH_BASE + iocb);
                        assert_eq!(usize::from(length), payload.len());
                        if transfers == 0 && !payload.is_empty() {
                            assert_eq!(ram.read(IOCB_COMMAND_BASE + iocb), 0x09);
                            let buffer = ram.read_word(IOCB_BUFFER_BASE + iocb);
                            for (offset, &byte) in payload.iter().enumerate() {
                                assert_eq!(ram.read(buffer + offset as u16), byte);
                            }
                        } else {
                            assert_eq!(ram.read(IOCB_COMMAND_BASE + iocb), 0x0b);
                            assert_eq!(regs.a, 0x9b);
                        }
                        vm.set_pc(if transfers == 0 { 0x0780 } else { 0x0783 });
                        transfers += 1;
                    }
                    vm.step_cpu().unwrap();
                    if vm.bus().ram().read(0x0680) == 24 {
                        break;
                    }
                }
                let case = format!("{runtime:?} {call} status {status:02X}");
                assert_eq!(transfers, expected, "{case}");
                assert_eq!(
                    vm.bus().ram().read(0xec),
                    u8::from(status == 0x82 || fallback),
                    "{case}"
                );
                assert_eq!(vm.bus().ram().read(0x0680), 24, "{case}");
            }
        }
    }
}

#[test]
fn inputc_parses_after_the_callback_and_preserves_a_live_word() {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
    use actionc_vm::{CIOV, IOCB_BUFFER_BASE, IOCB_COMMAND_BASE, IOCB_LENGTH_BASE};

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (vector, opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "jump=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        let source = support::Source::new(&format!(
            "BYTE hits=$EC, jump=$04CB, channel=$B7, count=$0550, digit=$0551, done=$0684
             CARD vec={vector}, answer=$0680, live=$0682, parserPointer=$A4
             PROC Handler() count=1 digit='9 parserPointer=$0700 hits==+1 RETURN
             CARD FUNC Across(CARD keep) answer=InputC() RETURN(keep+1)
             PROC Main() {opcode} vec=@Handler channel=2 live=Across($4321) done=1 DO OD"
        ));
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_origin(0x3000)
            .with_runtime(runtime);
        let image = compile_file(&source.0, &options).unwrap();
        for (status, record, expected, count, hits) in [
            (1, b"65535\x9b".as_slice(), 65535, 5, 0),
            (1, b"\x9b".as_slice(), 0, 0, 0),
            (0x88, b"".as_slice(), 0, 0, 0),
            (0x82, b"42\x9b".as_slice(), 9, 1, 1),
            (0x80, b"42\x9b".as_slice(), 9, 1, 1),
        ] {
            let case = format!("{runtime:?} status {status:02X} record {record:?}");
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, image.object_bytes())
                .unwrap();
            let ram = vm.bus_mut().ram_mut();
            ram.write(0xec, 0);
            ram.write(0x0684, 0);
            ram.map(0x0780, &[0xa0, status, 0x60]).unwrap();
            let mut transferred = false;
            for _ in 0..10_000 {
                let regs = vm.cpu().registers();
                if regs.pc == CIOV {
                    assert!(!transferred, "{case}");
                    assert_eq!(regs.x, 0x20, "{case}");
                    let iocb = u16::from(regs.x);
                    let ram = vm.bus_mut().ram_mut();
                    assert_eq!(ram.read(IOCB_COMMAND_BASE + iocb), 5, "{case}");
                    assert_eq!(ram.read_word(IOCB_BUFFER_BASE + iocb), 0x0551, "{case}");
                    assert_eq!(ram.read_word(IOCB_LENGTH_BASE + iocb), 19, "{case}");
                    if !record.is_empty() {
                        ram.map(0x0551, record).unwrap();
                    }
                    ram.write_word(IOCB_LENGTH_BASE + iocb, record.len() as u16);
                    vm.set_pc(0x0780);
                    transferred = true;
                }
                vm.step_cpu().unwrap();
                if vm.bus().ram().read(0x0684) == 1 {
                    break;
                }
            }
            let ram = vm.bus().ram();
            assert!(transferred, "{case}");
            assert_eq!(ram.read(0x0684), 1, "{case}");
            assert_eq!(ram.read_word(0x0680), expected, "{case}");
            assert_eq!(ram.read_word(0x0682), 0x4322, "{case}");
            assert_eq!(ram.read(0x0550), count, "{case}");
            assert_eq!(ram.read(0xec), hits, "{case}");
        }
    }
}
