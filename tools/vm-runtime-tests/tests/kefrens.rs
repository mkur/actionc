//! Check the full Action! effect on both runtimes. The VM advances VCOUNT
//! on reads. It counts CPU cycles but does not insert ANTIC DMA or WSYNC waits.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{AddressRange, BusAccess, CompilerVm};
use std::path::Path;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

const WSYNC: u16 = 0xd40a;
const COLBAK: u16 = 0xd01a;
const ROW: u16 = 0x5400;

fn check_list(vm: &CompilerVm) {
    let ram = vm.bus().ram();
    assert_eq!(ram.read_word(0x230), 0x5000);
    assert_eq!(ram.read(0x22f), 0x22);
    assert_eq!(ram.read(0x26f), 0x40);
    let mut list = vec![0x70; 3];
    for _ in 0..192 {
        list.extend([0x4f, 0x00, 0x54]);
    }
    list.extend([0x41, 0x00, 0x50]);
    for (i, byte) in list.into_iter().enumerate() {
        assert_eq!(ram.read(0x5000 + i as u16), byte, "list byte {i}");
    }
}

// Evaluate the two phases directly, independently of the table windows.
fn wave(angle: i32, radius: i32) -> u16 {
    let t = (angle & 127) - 64;
    let height = ((4096 - t * t) * radius + 2048) / 4096;
    (if angle & 128 == 0 {
        radius + height
    } else {
        radius - height
    }) as u16
}

fn check_frame(vm: &mut CompilerVm, frame: i32) {
    let sp = vm.cpu().registers().sp;
    let start = vm.cpu().cycles();
    let mut sync = None;
    let mut writes = Vec::new();
    let ram = vm.bus().ram();
    assert!(
        (ROW..ROW + 40).all(|a| ram.read(a) == 0),
        "uncleared frame {frame}"
    );
    vm.bus_mut().clear_events();
    while vm.cpu().registers().sp != sp.wrapping_add(2) {
        let mark = vm.bus().events().len();
        vm.step_cpu().unwrap();
        let now = vm.cpu().cycles();
        assert!(now - start < 20_000, "raster timeout");
        for e in &vm.bus().events()[mark..] {
            if e.access != BusAccess::Write {
                continue;
            }
            if e.address == WSYNC {
                if let Some(previous) = sync {
                    // One 114-cycle scanline less 40 data bytes, three LMS
                    // bytes and refresh. Leave two cycles for the deadline.
                    assert!(
                        now - previous <= 60,
                        "frame {frame}, {} cycles between syncs",
                        now - previous
                    );
                }
                sync = Some(now);
            }
            writes.push((e.address, e.value));
        }
    }
    let mut expected = Vec::new();
    for row in 0..96 {
        let x = 1 + wave(17 * row - frame, 10) + wave(5 * (row + frame), 7);
        let h = (row + frame) & 127;
        let hue = (4 + h.min(127 - h) / 8) as u8;
        expected.extend([(WSYNC, 0), (COLBAK, hue << 4)]);
        for (i, byte) in [0x04, 0x9f, 0xc7, 0x31].into_iter().enumerate() {
            expected.push((ROW + x + i as u16, byte));
        }
        expected.push((WSYNC, 0));
    }
    assert_eq!(writes.len(), expected.len());
    for (i, (actual, want)) in writes.iter().zip(expected).enumerate() {
        assert_eq!(*actual, want, "frame {frame}, write {i}");
    }
}

#[test]
fn kefrens_draws_a_complete_cycle_then_restores_the_display() {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/demoscene/kefrens-bars.act");
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let program = compile_file(
            &source,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap();
        let listing = program.source_listing();
        let entry = |name| symbols::routine_address(&listing, &format!("KEFRENS.{name}"));
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, program.object_bytes())
            .unwrap();
        let [lo, hi] = entry("Main").to_le_bytes();
        let raster = entry("Raster");
        let saved = [
            (0x230, 0x21),
            (0x231, 0x9c),
            (0x22f, 0x2e),
            (0x26f, 1),
            (0x2c8, 6),
        ];
        for (a, v) in saved {
            vm.bus_mut().ram_mut().write(a, v);
        }
        vm.bus_mut().ram_mut().map(0x600, &[0x20, lo, hi]).unwrap();
        vm.bus_mut().add_watch_range(AddressRange {
            start: ROW - 1,
            end: ROW + 40,
        });
        vm.bus_mut().add_watchpoint(WSYNC);
        vm.bus_mut().add_watchpoint(COLBAK);
        let sp = vm.cpu().registers().sp;
        vm.set_pc(0x600);
        let mut frame = 0;
        while vm.cpu().registers().pc != 0x603 {
            assert!(
                vm.cpu().cycles() < 10_000_000,
                "{runtime:?} timeout on frame {frame}"
            );
            if vm.cpu().registers().pc == raster {
                if frame == 0 {
                    check_list(&vm);
                }
                check_frame(&mut vm, frame);
                frame += 1;
                if frame == 256 {
                    vm.bus_mut().ram_mut().write(0x2fc, 33);
                }
            } else {
                vm.step_cpu().unwrap();
            }
        }
        assert_eq!(frame, 256);
        assert_eq!(vm.cpu().registers().sp, sp);
        for (a, v) in saved {
            assert_eq!(vm.bus().ram().read(a), v, "shadow ${a:04X}");
        }
        assert_eq!(vm.bus().ram().read(0x2fc), 0xff);
    }
}
