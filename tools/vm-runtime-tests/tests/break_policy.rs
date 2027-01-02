//! Observe only accesses performed by the executable, including reads of a released key.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{BusAccess, CompilerVm};

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

fn start(image: &[u8], runtime: Runtime, entry: u16, key: u8) -> CompilerVm {
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, image).unwrap();
    let ram = vm.bus_mut().ram_mut();
    ram.map(
        0x600,
        &[
            0xa9,
            1,
            0xa2,
            2,
            0xa0,
            3,
            0x20,
            entry as u8,
            (entry >> 8) as u8,
            0xea,
        ],
    )
    .unwrap();
    ram.map(0xa3, &[4, 5]).unwrap();
    ram.map(0x4cb, &[0x4c, 0x80, 7]).unwrap();
    ram.map(0xa, &[0x80, 7]).unwrap();
    ram.map(0x780, &[0xee, 0x10, 9, 0x60]).unwrap(); // INC $910 / RTS
    ram.write(0x910, 0);
    ram.write(0x11, key);
    vm.set_pc(0x600);
    vm.bus_mut().add_watchpoint(0x11);
    vm
}

fn execute(vm: &mut CompilerVm, expected: usize) {
    let sp = vm.cpu().registers().sp;
    let mut dispatched = 0;
    for _ in 0..1000 {
        let r = vm.cpu().registers();
        if r.pc == 0x609 {
            assert_eq!(r.sp, sp);
            assert_eq!(dispatched, expected);
            assert_eq!(vm.bus().ram().read(0x910), expected as u8);
            return;
        }
        if r.pc == 0x780 {
            assert_eq!((r.a, r.y), (0x80, 0x80));
            assert_eq!(vm.bus().ram().read(0x4c1), r.sp);
            assert_eq!(r.sp, sp.wrapping_sub(4));
            dispatched += 1;
        }
        vm.step_cpu().unwrap();
    }
    panic!("failed to return at {:?}", vm.cpu().registers());
}

#[atari_test::case]
fn parameter_capture_key_access_by_profile() {
    for (mode, runtime) in support::lanes() {
        for (n, params, args, value) in [
            (0, "", "", "7"),
            (3, "BYTE a,b,c", "1,2,3", "c"),
            (4, "BYTE a,b,c,d", "1,2,3,4", "d"),
            (5, "BYTE a CARD b BYTE c,d", "1,2,3,4", "d"),
        ] {
            let source = support::Source::new(&format!(
                "BYTE output=$900 CARD entry=$904\nPROC Receive({params}) output={value} RETURN\nPROC Main() entry=@Receive Receive({args}) RETURN"
            ));
            let image = compile_file(
                &source.0,
                &CompileOptions::for_mode(mode)
                    .with_origin(0x3000)
                    .with_runtime(runtime),
            )
            .unwrap();
            let entry = symbols::routine_address(&image.source_listing(), "Receive");
            let polling = mode == CompileMode::Compatibility && n >= 3;
            for key in [0, 1, 0xff] {
                let mut vm = start(image.object_bytes(), runtime, entry, key);
                let dispatch = polling && key == 0;
                execute(&mut vm, usize::from(dispatch));
                let events: Vec<_> = vm
                    .bus()
                    .events()
                    .iter()
                    .filter(|e| e.address == 0x11)
                    .collect();
                assert_eq!(
                    events.iter().any(|e| e.access == BusAccess::Read),
                    polling,
                    "{mode:?} {runtime:?} {n} {events:?}"
                );
                assert_eq!(
                    events.iter().any(|e| e.access == BusAccess::Write),
                    dispatch
                );
                assert_eq!(vm.bus().ram().read(0x11), if dispatch { 1 } else { key });
                assert_eq!(vm.bus().ram().read(0x900), if n == 0 { 7 } else { n });
            }
        }
    }
}

#[test]
fn explicit_cartridge_sargs_keeps_polling_even_at_default_rom_address() {
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        let source = support::Source::new(
            "BYTE output=$900 CARD entry=$904\nSET $4EE=$A0F5\nPROC Receive(BYTE a,b,c,d,e) output=e RETURN\nPROC Main() entry=@Receive Receive(1,2,3,4,5) RETURN",
        );
        let image = compile_file(
            &source.0,
            &CompileOptions::for_mode(mode)
                .with_runtime(Runtime::ActionCart)
                .with_origin(0x3000),
        )
        .unwrap();
        let entry = symbols::routine_address(&image.source_listing(), "Receive");
        let mut vm = start(image.object_bytes(), Runtime::ActionCart, entry, 0);
        execute(&mut vm, 1);
        assert_eq!(vm.bus().ram().read(0x11), 1);
        assert_eq!(vm.bus().ram().read(0x900), 5);
    }
}

#[path = "../../../src/capture6502.rs"]
mod capture6502;

#[test]
fn shared_copy_skips_descriptor_even_across_a_page() {
    // Invoke the shared instruction body directly, with no ROM or linker.
    for (base, n) in [(0xe0, 5), (0x20fd, 6), (0x22ff, 96)] {
        let mut vm = CompilerVm::default();
        let ram = vm.bus_mut().ram_mut();
        let mut body = capture6502::COPY_BODY.to_vec();
        body.push(0x60);
        ram.map(0x800, &body).unwrap();
        ram.map(
            0x6f6,
            &[
                0xa9,
                1,
                0xa2,
                2,
                0xa0,
                3,
                0x20,
                0,
                8,
                base as u8,
                (base >> 8) as u8,
                n - 1,
            ],
        )
        .unwrap();
        ram.map(0xa3, &(4..=n).collect::<Vec<_>>()).unwrap();
        ram.write(base - 1, 0xdb);
        ram.write(base + u16::from(n), 0xcd);
        vm.bus_mut().add_watchpoint(0x11);
        vm.set_pc(0x6f6);
        let sp = vm.cpu().registers().sp;
        for _ in 0..500 {
            if vm.cpu().registers().pc == 0x702 {
                break;
            }
            vm.step_cpu().unwrap();
        }
        let r = vm.cpu().registers();
        assert_eq!((r.pc, r.sp), (0x702, sp));
        assert!(vm.bus().events().iter().all(|e| e.address != 0x11));
        let mem = vm.bus().ram();
        for index in 0..n {
            assert_eq!(mem.read(base + u16::from(index)), index + 1);
        }
        assert_eq!(
            (mem.read(base - 1), mem.read(base + u16::from(n))),
            (0xdb, 0xcd)
        );
    }
}

#[atari_test::case]
fn explicit_checks_acknowledge_before_dispatch_and_can_resume() {
    for (mode, runtime) in support::lanes().filter(|(m, _)| *m != CompileMode::Compatibility) {
        for (calls, key, expected, final_key, tests) in [
            ("SYS.CheckBreak() SYS.CheckBreak()", 0, 1, 1, 2),
            ("SYS.CheckBreak() SYS.CheckBreak()", 0xff, 0, 0xff, 2),
            ("SYS.CheckBreak() key=0 SYS.CheckBreak()", 0, 2, 1, 2),
            ("SYS.Break()", 0, 1, 0, 0),
        ] {
            let source = support::Source::new(&format!(
                "MODULE App USE SYS VOLATILE BYTE key=$11 BYTE done=$900 PROC Main() {calls} done=7 RETURN ENDMODULE"
            ));
            let image = compile_file(
                &source.0,
                &CompileOptions::for_mode(mode)
                    .with_origin(0x3000)
                    .with_runtime(runtime)
                    .with_initial_error_handler_exits(false),
            )
            .unwrap();
            let mut vm = start(image.object_bytes(), runtime, image.run_address(), key);
            // Snapshot BRKKEY before doing any work in the returning handler.
            vm.bus_mut()
                .ram_mut()
                .map(0x780, &[0xa5, 0x11, 0x8d, 0x11, 9, 0xee, 0x10, 9, 0x60])
                .unwrap();
            execute(&mut vm, expected);
            let mem = vm.bus().ram();
            assert_eq!(mem.read(0x900), 7);
            assert_eq!(mem.read(0x11), final_key);
            if expected > 0 {
                assert_eq!(mem.read(0x911), final_key);
            }
            // INC and the probe in the callback each perform one additional read.
            let reads = vm
                .bus()
                .events()
                .iter()
                .filter(|e| e.address == 0x11 && e.access == BusAccess::Read)
                .count();
            let extra = if tests == 0 { expected } else { 2 * expected };
            assert_eq!(reads, tests + extra, "{mode:?} {runtime:?} {calls}");
        }
    }
}

#[atari_test::case]
fn check_break_preserves_the_no_event_path_and_live_values_across_callbacks() {
    for runtime in atari_test::runtimes!(Runtime) {
        let (vector, opcode) = match runtime {
            Runtime::ActionCart => ("$4CC", "jump=$4C"),
            Runtime::Standalone => ("$A", ""),
        };
        for installed in [false, true] {
            let setup = if installed {
                format!("{opcode} vec=@Callback")
            } else {
                String::new()
            };
            let source = support::Source::new(&format!(
                ";@actionc error-vector default\nMODULE App USE SYS
                BYTE scratch=$E0, jump=$4CB, out=$900 CARD vec={vector}
                PROC Callback() scratch==+1 RETURN
                BYTE FUNC Across(BYTE keep) SYS.CheckBreak() RETURN(keep+1)
                PROC Main() {setup} out=Across(23) DO OD ENDMODULE"
            ));
            let image = compile_file(
                &source.0,
                &CompileOptions::for_mode(CompileMode::Mir6502)
                    .with_origin(0x3000)
                    .with_runtime(runtime),
            )
            .unwrap();
            for key in [1, 0] {
                if !installed && key == 0 {
                    continue;
                }
                let mut vm = start(image.object_bytes(), runtime, image.run_address(), key);
                vm.bus_mut().ram_mut().write(0xe0, 0x39);
                for _ in 0..500 {
                    if vm.bus().ram().read(0x900) == 24 {
                        break;
                    }
                    vm.step_cpu().unwrap();
                }
                assert_eq!(vm.bus().ram().read(0x900), 24);
                assert_eq!(vm.bus().ram().read(0xe0), 0x39 + u8::from(key == 0));
                assert_eq!(vm.bus().ram().read(0x11), 1);
            }
        }
    }
}

#[atari_test::case]
fn exiting_break_handler_observes_completed_capture_or_explicit_checkpoint() {
    for (mode, runtime) in support::lanes() {
        let legacy = mode == CompileMode::Compatibility;
        let source = support::Source::new(if legacy {
            "BYTE done=$900 PROC Receive(BYTE a CARD b BYTE c,d) done=d RETURN PROC Main() Receive(1,2,3,4) RETURN"
        } else {
            "MODULE App USE SYS BYTE done=$900 PROC Main() SYS.CheckBreak() done=7 RETURN ENDMODULE"
        });
        let image = compile_file(
            &source.0,
            &CompileOptions::for_mode(mode)
                .with_runtime(runtime)
                .with_origin(0x3000),
        )
        .unwrap();
        let entry = if legacy {
            symbols::routine_address(&image.source_listing(), "Receive")
        } else {
            image.run_address()
        };
        let mut vm = start(image.object_bytes(), runtime, entry, 0);
        let ram = vm.bus_mut().ram_mut();
        ram.map(0x780, &[0x4c, 0x80, 7]).unwrap(); // Terminal handler.
        ram.write(0x900, 0xdb);
        let frame = legacy.then(|| {
            assert_eq!(ram.read(entry), 0x4c); // Classic entry jumps over local data.
            let call = ram.read_word(entry + 1);
            assert_eq!(ram.read(call), 0x20);
            let base = ram.read_word(call + 3);
            assert_eq!(ram.read(call + 5), 4);
            (base, ram.read(base - 1), ram.read(base + 5))
        });
        let sp = vm.cpu().registers().sp;
        for _ in 0..500 {
            if vm.cpu().registers().pc == 0x780 {
                break;
            }
            vm.step_cpu().unwrap();
        }
        let r = vm.cpu().registers();
        let ram = vm.bus().ram();
        assert_eq!((r.pc, r.a, r.y), (0x780, 0x80, 0x80));
        assert_eq!(r.sp, sp.wrapping_sub(4));
        assert_eq!(ram.read(0x4c1), r.sp);
        assert_eq!(ram.read(0x11), 1);
        assert_eq!(ram.read(0x900), 0xdb);
        if let Some((base, left, right)) = frame {
            assert_eq!((ram.read(base - 1), ram.read(base + 5)), (left, right));
            for i in 0..5 {
                assert_eq!(ram.read(base + i), i as u8 + 1);
            }
        }
    }
}

#[atari_test::case]
fn live_overflow_is_restored_unless_the_descriptor_can_cross_8000() {
    // The path to MoveBlock keeps V live. At $7FFD the last ADC in the
    // helper increments the high byte from $7F to $80 and sets overflow.
    let source = support::Source::new(
        "BYTE out=$900
         PROC Receive(BYTE POINTER source,mask,dest)
           IF source=$A400 THEN MoveBlock(dest,mask,8)
           ELSE dest^=source^ % mask^ FI
         RETURN
         PROC Main() Receive($910,$920,$930) RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let options = CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime);
        let probe = compile_file(&source.0, &options.clone().with_origin(0x7f90)).unwrap();
        let offset = symbols::routine_address(&probe.source_listing(), "Receive") - 0x7f90;
        for (origin, crossing) in [(0x3000, false), (0x7ffb - offset, true)] {
            let image = compile_file(&source.0, &options.clone().with_origin(origin)).unwrap();
            let entry = symbols::routine_address(&image.source_listing(), "Receive");
            let mut vm = start(image.object_bytes(), runtime, entry, 0);
            let ram = vm.bus_mut().ram_mut();
            // BIT $70 sets V before the call. Keep the same argument registers.
            ram.map(0x5fe, &[0x24, 0x70]).unwrap();
            ram.write(0x70, 0x40);
            let resume = if crossing {
                assert_eq!((entry, ram.read(entry)), (0x7ffb, 0x20));
                entry + 6
            } else {
                assert_eq!(ram.read(entry), 0x85);
                assert_eq!(ram.read(entry + 20), 0xb8);
                entry + 21
            };
            vm.set_pc(0x5fe);
            for _ in 0..200 {
                if vm.cpu().registers().pc == resume {
                    break;
                }
                vm.step_cpu().unwrap();
            }
            let r = vm.cpu().registers();
            assert_eq!(r.pc, resume);
            assert_eq!(r.status & 0x40 != 0, crossing);
            assert!(vm.bus().events().iter().all(|e| e.address != 0x11));
        }
    }
}
