//! Check the full Action! effect on both runtimes. The VM advances VCOUNT
//! on reads. It counts CPU cycles but does not insert ANTIC DMA or WSYNC waits.
use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{AddressRange, BusAccess, CompilerVm};
use std::path::Path;

#[path = "support/indexed_reads.rs"]
mod indexed_reads;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

const VCOUNT: u16 = 0xd40b;
const WSYNC: u16 = 0xd40a;
const COLPM0: u16 = 0xd012;
const COLBAK: u16 = 0xd01a;
const LINE: u16 = 0x5400;
const WIDTH: usize = 40;
const PAIRS: usize = 96;

fn check_list(vm: &CompilerVm, base: u16) {
    let ram = vm.bus().ram();
    assert_eq!(base, 0x5000);
    let mut list = vec![0x70; 3];
    for _ in 0..PAIRS {
        list.push(0x4d);
        list.extend(LINE.to_le_bytes());
    }
    list.extend([0x41, 0x00, 0x50]);
    assert_eq!(
        base >> 10,
        (base + list.len() as u16 - 1) >> 10,
        "ANTIC list crossed a 1 KiB boundary"
    );
    for (i, byte) in list.into_iter().enumerate() {
        assert_eq!(ram.read(base + i as u16), byte, "list byte {i}");
    }
}

#[derive(Default, Debug)]
struct Timing {
    setup: u64,
    repeat: u64,
    fetch: u64,
}

fn check_setup(vm: &mut CompilerVm, frame: i32, raster: u16, timing: &mut Timing) -> u64 {
    // NTSC leaves 262 - 192 - 4 lead lines. At about 105 cycles per
    // blank line, a 5,200-cycle budget leaves about 1,730 for the OS
    // and loop overhead. Late setup makes the VCOUNT wait miss a field.
    let start = vm.cpu().cycles();
    let sp = vm.cpu().registers().sp;
    let mut page_cycles = 0;
    while vm.cpu().registers().sp != sp.wrapping_add(2) {
        page_cycles += indexed_reads::page_penalty(vm);
        let step = vm.step_cpu().unwrap();
        if step.opcode & 0x1f == 0x10
            && (step.pc.wrapping_add(2) ^ step.registers_after.pc) & 0xff00 != 0
        {
            page_cycles += 1;
        }
        let elapsed = vm.cpu().cycles() + page_cycles - start;
        timing.setup = timing.setup.max(elapsed);
        assert!(elapsed <= 5_200, "late setup on frame {frame}");
    }

    // WSYNC releases the CPU before VCOUNT advances. A read immediately
    // after each wait starts the loop a scanline late on the Atari. The
    // VM increments VCOUNT on reads, so check the polling sequence too.
    let mut last_sync = vm.cpu().cycles();
    let mut counts = [0; 2];
    let mut waits = 0;
    while vm.cpu().registers().pc != raster {
        let mark = vm.bus().events().len();
        vm.step_cpu().unwrap();
        let now = vm.cpu().cycles();
        assert!(now - start < 20_000, "no raster on frame {frame}");
        assert!(now - last_sync <= 100, "late blank line on frame {frame}");
        for event in &vm.bus().events()[mark..] {
            match (event.access, event.address) {
                (BusAccess::Read, VCOUNT) => {
                    assert_eq!(waits, 0, "VCOUNT sampled after WSYNC on frame {frame}");
                    counts = [counts[1], event.value];
                    last_sync = now;
                }
                (BusAccess::Write, WSYNC) => {
                    assert_eq!(counts, [13, 14], "expected change to lead pair at line 28");
                    waits += 1;
                    last_sync = now;
                }
                _ => {}
            }
        }
    }
    // Raster issues the third wait after selecting the first stroke.
    assert_eq!(waits, 2, "wrong raster phase on frame {frame}");
    last_sync
}

#[atari_test::case]
fn generated_mode_d_paints_only_during_repeated_lines() {
    for runtime in atari_test::runtimes!(Runtime) {
        for goal in [OptimizationGoal::Balanced, OptimizationGoal::Speed] {
            let options = CompileOptions::for_mode(CompileMode::Mir6502)
                .with_runtime(runtime)
                .with_optimization_goal(goal);
            let (size, timing) = run_cycle(options);
            eprintln!("Mode D {runtime:?} {goal:?}, {size} XEX bytes, {timing:?}");
        }
    }
}

fn run_cycle(options: CompileOptions) -> (usize, Timing) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/demoscene/kefrens.act");
    let runtime = options.runtime();
    let program = compile_file(&source, &options).unwrap();
    let listing = program.source_listing();
    let entry = |name| symbols::routine_address(&listing, &format!("KEFRENS.{name}"));
    let (mut vm, profile) = support::vm_for(runtime);
    let loaded = vm
        .load_atari_object_for_execution(profile, program.object_bytes())
        .unwrap();
    let records = loaded
        .segments
        .iter()
        .filter(|s| s.start >= 0x5000 && s.start <= 0x5fff)
        .map(|s| (s.start, s.end))
        .collect::<Vec<_>>();
    assert_eq!(
        records,
        [(0x5000, 0x5125), (0x5500, 0x55ff), (0x5700, 0x57ff)]
    );
    check_list(&vm, records[0].0);
    let ram = vm.bus().ram();
    for i in 0..256u16 {
        assert_eq!(
            ram.read(0x5500 + i),
            (22 + sine(13 * i32::from(i), 22)) as u8
        );
        assert_eq!(
            ram.read(0x5700 + i),
            (46 + sine(3 * i32::from(i), 46)) as u8
        );
    }
    assert!(!listing.contains("BuildWave") && !listing.contains("BuildList"));

    let [lo, hi] = entry("Main").to_le_bytes();
    let setup = entry("PrepareFrame");
    let raster = entry("Raster");
    // Seed the display shadows so the demo has to set each of them.
    for (a, v) in [(0x230, 0x21), (0x231, 0x9c), (0x22f, 0x2e), (0x26f, 1)] {
        vm.bus_mut().ram_mut().write(a, v);
    }
    vm.bus_mut().ram_mut().map(0x600, &[0x20, lo, hi]).unwrap();
    // Include the position table in the same page to catch stray raster writes.
    vm.bus_mut().add_watch_range(AddressRange {
        start: LINE - 1,
        end: LINE + 0xff,
    });
    vm.bus_mut().add_watchpoint(VCOUNT);
    vm.bus_mut().add_watchpoint(WSYNC);
    vm.bus_mut().add_watch_range(AddressRange {
        start: COLPM0,
        end: COLBAK,
    });
    vm.set_pc(0x600);
    let mut timing = Timing::default();
    let mut setup_sp = None;
    for frame in 0..=256 {
        // The first frame of the next cycle must draw even with a key pending.
        if frame == 256 {
            vm.bus_mut().ram_mut().write(0x2fc, 33);
        }
        while vm.cpu().registers().pc != setup {
            assert_ne!(vm.cpu().registers().pc, 0x603, "continuous demo returned");
            assert!(
                vm.cpu().cycles() < 10_000_000,
                "{runtime:?} timeout on frame {frame}"
            );
            vm.step_cpu().unwrap();
        }
        let current_sp = vm.cpu().registers().sp;
        assert_eq!(
            *setup_sp.get_or_insert(current_sp),
            current_sp,
            "stack drift on frame {frame}"
        );
        let last_blank = check_setup(&mut vm, frame, raster, &mut timing);
        check_pixel_frame(&mut vm, frame, last_blank, &mut timing);
        if frame == 0 || frame == 256 {
            let ram = vm.bus().ram();
            check_list(&vm, ram.read_word(0x230));
            assert_eq!(ram.read(0x22f), 0x22);
            assert_eq!(ram.read(0x26f), 0);
        }
    }
    (program.object_bytes().len(), timing)
}

// Evaluate the source geometry in pixels, independently of the compiler's
// quarter wave, table layout, phase advances and wrapping byte indices.
fn sine(phase: i32, radius: i32) -> i32 {
    let angle = f64::from(phase.rem_euclid(256)) * std::f64::consts::TAU / 256.0;
    (angle.sin() * f64::from(radius)).round() as i32
}

fn position(frame: i32, pair: usize) -> usize {
    let row = pair as i32;
    (68 + sine(13 * row - frame, 22) + sine(3 * (row + frame), 46)) as usize
}

#[atari_test::case]
fn mode_d_fits_the_row_and_overlaps_by_two_pixels() {
    let mut bounds = (usize::MAX, 0);
    let mut step = 0;
    for frame in 0..256 {
        let mut last = position(frame, 0);
        for pair in 0..PAIRS {
            let x = position(frame, pair);
            bounds = (bounds.0.min(x), bounds.1.max(x));
            step = step.max(x.abs_diff(last));
            last = x;
        }
    }
    assert_eq!(bounds, (0, 136));
    assert_eq!(step, 11);
}

fn check_pixel_frame(vm: &mut CompilerVm, frame: i32, last_blank: u64, timing: &mut Timing) {
    let colors = [
        (COLBAK, 0),
        (0xd016, (((frame + 40) as u8) & 240) | 4),
        (0xd017, ((frame as u8) & 240) | 8),
        (0xd018, 14),
    ];
    let palette: Vec<_> = vm
        .bus()
        .events()
        .iter()
        .filter(|e| e.access == BusAccess::Write && (COLPM0..=COLBAK).contains(&e.address))
        .map(|e| (e.address, e.value))
        .collect();
    assert_eq!(palette, colors);
    assert!((0..WIDTH).all(|n| vm.bus().ram().read(LINE + n as u16) == 0));
    // Draw independently in pixel space, then compare the four packed
    // writes to the row ANTIC will fetch on the next scanline.
    let mut pixels = [0u8; WIDTH * 4];
    let mut line = 0;
    let mut writes = Vec::new();
    let mut previous = None;
    vm.bus_mut().clear_events();
    let start = vm.cpu().cycles();
    let sp = vm.cpu().registers().sp;
    let mut page_cycles = 0;
    while vm.cpu().registers().sp != sp.wrapping_add(2) {
        let mark = vm.bus().events().len();
        page_cycles += indexed_reads::page_penalty(vm);
        let step = vm.step_cpu().unwrap();
        if step.opcode & 0x1f == 0x10
            && (step.pc.wrapping_add(2) ^ step.registers_after.pc) & 0xff00 != 0
        {
            page_cycles += 1;
        }
        let now = vm.cpu().cycles() + page_cycles;
        assert!(now - start < 20_000);
        for event in vm.bus().events()[mark..]
            .iter()
            .filter(|e| e.access == BusAccess::Write)
        {
            assert!(line < PAIRS * 2);
            if event.address != WSYNC {
                writes.push(event.address);
                continue;
            }
            let Some(last) = previous.replace(now) else {
                assert!(now - last_blank <= 100 && writes.is_empty());
                assert_eq!(event.value, position(frame, 0) as u8);
                continue;
            };
            // Mode D has no playfield fetch on the repeat. Leave at
            // least 15 spare cycles on both halves of the pair.
            let (peak, budget) = if line % 2 == 0 {
                (&mut timing.repeat, 85)
            } else {
                (&mut timing.fetch, 45)
            };
            *peak = (*peak).max(now - last);
            assert!(
                now - last <= budget,
                "frame {frame}, line {line} took {} cycles",
                now - last
            );
            let pair = line / 2;
            let x = position(frame, pair) + 6;
            let value = if line % 2 == 0 {
                const INK: [u8; 13] = [3, 3, 3, 3, 2, 2, 2, 2, 2, 1, 1, 1, 1];
                if pair > 0 {
                    let step = x.abs_diff(position(frame, pair - 1) + 6);
                    assert!(
                        step + 2 <= INK.len(),
                        "frame {frame}, pair {pair}, step {step}"
                    );
                }
                pixels[x..x + INK.len()].copy_from_slice(&INK);
                x / 4
            } else if pair + 1 < PAIRS {
                position(frame, pair + 1)
            } else {
                0
            };
            assert_eq!(event.value, value as u8, "frame {frame} line {line}");
            let column = LINE + (x / 4) as u16;
            if line % 2 == 1 {
                assert!(
                    writes.is_empty(),
                    "write during mode D fetch on frame {frame}"
                );
            } else {
                assert_eq!(writes, [column, column + 1, column + 2, column + 3]);
            }
            writes.clear();
            for (i, p) in pixels.chunks_exact(4).enumerate() {
                let byte = p.iter().fold(0u8, |b, c| (b << 2) | *c);
                assert_eq!(
                    vm.bus().ram().read(LINE + i as u16),
                    byte,
                    "frame {frame}, line {line}, byte {i}"
                );
            }
            line += 1;
        }
    }
    assert_eq!(line, PAIRS * 2);
    // Include the return and the caller's first blank line.
    let last = previous.unwrap();
    loop {
        let mark = vm.bus().events().len();
        vm.step_cpu().unwrap();
        assert!(vm.cpu().cycles() + page_cycles - last <= 60);
        if vm.bus().events()[mark..]
            .iter()
            .any(|e| e.access == BusAccess::Write && e.address == WSYNC)
        {
            break;
        }
    }
}
