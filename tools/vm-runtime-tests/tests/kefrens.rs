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
const LINES: [u16; 2] = [0x5400, 0x54c0];
const WIDTH: usize = 40;
const PAIRS: usize = 96;
const STROKE: [u8; 4] = [0x87, 0x65, 0x43, 0x24];

fn line_buffers(mode: u8) -> &'static [u16] {
    match mode {
        0x4d => &LINES[..1],
        0x4e | 0x4f => &LINES,
        _ => panic!("unexpected display list mode ${mode:02x}"),
    }
}

fn check_list(vm: &CompilerVm, mode: u8, priority: u8) {
    let ram = vm.bus().ram();
    assert_eq!(ram.read_word(0x230), 0x5000);
    assert_eq!(ram.read(0x22f), 0x22);
    assert_eq!(ram.read(0x26f), priority);
    let mut list = vec![0x70; 3];
    let buffers = line_buffers(mode);
    for _ in 0..PAIRS {
        for line in buffers {
            list.push(mode);
            list.extend(line.to_le_bytes());
        }
    }
    list.extend([0x41, 0x00, 0x50]);
    for (i, byte) in list.into_iter().enumerate() {
        assert_eq!(ram.read(0x5000 + i as u16), byte, "list byte {i}");
    }
}

// Evaluate the two phases directly, independently of the table windows.
fn wave(angle: i32, radius: i32) -> usize {
    let t = (angle & 127) - 64;
    let height = ((4096 - t * t) * radius + 2048) / 4096;
    (if angle & 128 == 0 {
        radius + height
    } else {
        radius - height
    }) as usize
}

fn check_palette(vm: &CompilerVm, frame: i32) {
    let mut colors = vec![(COLPM0, 0), (COLPM0 + 1, 0x80)];
    for (i, luma) in [14, 10, 8, 6, 4, 2].into_iter().enumerate() {
        let hue = ((frame as u8).wrapping_add(15 * i as u8) & 0xf0).max(0x10);
        colors.push((COLBAK - 1 - i as u16, hue | luma));
    }
    colors.push((COLBAK, 14));
    colors.sort_unstable();
    let writes: Vec<_> = vm
        .bus()
        .events()
        .iter()
        .filter(|e| e.access == BusAccess::Write && (COLPM0..=COLBAK).contains(&e.address))
        .map(|e| (e.address, e.value))
        .collect();
    assert_eq!(writes, colors, "palette on frame {frame}");
}

fn check_setup(vm: &mut CompilerVm, frame: i32, raster: u16, lead_waits: usize) -> u64 {
    // NTSC leaves 262 - 192 - 4 lead lines. At about 105 cycles per
    // blank line, a 5,200-cycle budget leaves about 1,730 for the OS
    // and loop overhead. Late setup makes the VCOUNT wait miss a field.
    let start = vm.cpu().cycles();
    let sp = vm.cpu().registers().sp;
    while vm.cpu().registers().sp != sp.wrapping_add(2) {
        vm.step_cpu().unwrap();
        assert!(
            vm.cpu().cycles() - start <= 5_200,
            "late setup on frame {frame}"
        );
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
    assert_eq!(waits, lead_waits, "wrong raster phase on frame {frame}");
    last_sync
}

fn check_frame(vm: &mut CompilerVm, frame: i32, _last_blank: u64) {
    check_palette(vm, frame);
    let ram = vm.bus().ram();
    for base in LINES {
        assert!(
            (base..base + WIDTH as u16).all(|a| ram.read(a) == 0x01),
            "missing background at ${base:04x} on frame {frame}"
        );
    }

    // Render a full copy of every forward pair. Unlike the effect, the
    // reference reflects the finished image, with no saved-byte stack.
    let reflected = (frame.min(255 - frame) - 48).clamp(0, 48) as usize;
    let turn = PAIRS - reflected;
    let mut line = [0x01; WIDTH];
    let mut history = Vec::new();
    for row in 0..turn as i32 {
        let x = 1 + wave(13 * row - frame, 7) + wave(3 * (row + frame), 10);
        line[x..x + STROKE.len()].copy_from_slice(&STROKE);
        history.push(line);
    }

    let sp = vm.cpu().registers().sp;
    let start = vm.cpu().cycles();
    let mut sync = None;
    let mut scan = 0;
    let mut writes = 0;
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
            assert!(scan < PAIRS * 2, "extra scanline on frame {frame}");
            let base = LINES[scan % 2];
            let pair = scan / 2;
            if e.address != WSYNC {
                // Never paint the row ANTIC is fetching, even transiently.
                assert!(
                    (base + 1..base + WIDTH as u16 - 1).contains(&e.address),
                    "frame {frame}, line {scan}, stray write to ${:04x}",
                    e.address
                );
                writes += 1;
                continue;
            }
            if let Some(previous) = sync {
                // 114 cycles less 40 data bytes, three LMS bytes, refresh
                // and two cycles of headroom before the next deadline.
                assert!(
                    now - previous <= 60,
                    "frame {frame}, line {scan}, {} cycles between syncs",
                    now - previous
                );
            }
            sync = Some(now);
            let want = if pair < turn {
                pair
            } else {
                2 * turn - 1 - pair
            };
            assert_eq!(writes, if pair == turn { 0 } else { STROKE.len() });
            let actual: [u8; WIDTH] = std::array::from_fn(|i| vm.bus().ram().read(base + i as u16));
            assert_eq!(actual, history[want], "frame {frame}, line {scan}");
            writes = 0;
            scan += 1;
        }
    }
    assert_eq!(scan, PAIRS * 2);
}

#[atari_test::case]
fn kefrens_draws_a_complete_cycle_then_restores_the_display() {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/demoscene/kefrens-bars.act");
    for runtime in atari_test::runtimes!(Runtime) {
        let options = CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime);
        run_cycle(&source, runtime, &options, 0x4f, 0x80, check_frame);
    }
}

fn run_cycle(
    source: &Path,
    runtime: Runtime,
    options: &CompileOptions,
    mode: u8,
    priority: u8,
    check: fn(&mut CompilerVm, i32, u64),
) {
    let program = compile_file(source, options).unwrap();
    let listing = program.source_listing();
    let entry = |name| symbols::routine_address(&listing, &format!("KEFRENS.{name}"));
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, program.object_bytes())
        .unwrap();
    let [lo, hi] = entry("Main").to_le_bytes();
    let setup = entry("PrepareFrame");
    let raster = entry("Raster");
    let saved = [
        (0x230, 0x21),
        (0x231, 0x9c),
        (0x22f, 0x2e),
        (0x26f, 1),
        (0x2c0, 0x42),
        (0x2c7, 0x68),
        (0x2c8, 6),
    ];
    for (a, v) in saved {
        vm.bus_mut().ram_mut().write(a, v);
    }
    vm.bus_mut().ram_mut().map(0x600, &[0x20, lo, hi]).unwrap();
    vm.bus_mut().add_watch_range(AddressRange {
        start: LINES[0] - 1,
        end: LINES[1] + WIDTH as u16,
    });
    vm.bus_mut().add_watchpoint(VCOUNT);
    vm.bus_mut().add_watchpoint(WSYNC);
    vm.bus_mut().add_watch_range(AddressRange {
        start: COLPM0,
        end: COLBAK,
    });
    let sp = vm.cpu().registers().sp;
    vm.set_pc(0x600);
    let mut frame = 0;
    while vm.cpu().registers().pc != 0x603 {
        assert!(
            vm.cpu().cycles() < 10_000_000,
            "{runtime:?} timeout on frame {frame}"
        );
        if vm.cpu().registers().pc == setup {
            // The mirrored loop starts painting immediately. The other
            // loops issue their third wait inside Raster.
            let lead_waits = if mode == 0x4f { 3 } else { 2 };
            let last_blank = check_setup(&mut vm, frame, raster, lead_waits);
            if frame == 0 {
                check_list(&vm, mode, priority);
            }
            check(&mut vm, frame, last_blank);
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

fn position(frame: i32, pair: usize) -> usize {
    let row = pair as i32;
    let phase = 13 * row - frame;
    // Evaluate the clipped parabola directly. The slower wave already
    // stays inside the limit and retains its original shape.
    let t = 64 - ((phase & 127) - 64).abs();
    let limit = (7 * t + 6) / 13;
    let fast = (wave(phase, 23) as i32 - 23).clamp(-limit, limit);
    (23 + fast) as usize + wave(3 * (row + frame), 45)
}

fn check_pixel_frame<const MODE: u8>(vm: &mut CompilerVm, frame: i32, last_blank: u64) {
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
    let buffers = line_buffers(MODE);
    for &base in buffers {
        assert!((0..WIDTH).all(|n| vm.bus().ram().read(base + n as u16) == 0));
    }
    // Draw independently in pixel space, then compare the four packed
    // writes to the buffer that ANTIC is not currently displaying.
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
            let budget = match (MODE, line % 2) {
                (0x4d, 0) => 85,
                (0x4d, _) => 45,
                _ => 60,
            };
            assert!(
                now - last <= budget,
                "frame {frame}, line {line} took {} cycles",
                now - last
            );
            let pair = line / 2;
            let x = position(frame, pair) + 6;
            let base = buffers[line % buffers.len()];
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
            let column = base + (x / 4) as u16;
            if MODE == 0x4d && line % 2 == 1 {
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
                    vm.bus().ram().read(base + i as u16),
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

fn check_pixel_mode<const MODE: u8>(name: &str) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../experiments/kefrens-mode-e")
        .join(name);
    for runtime in atari_test::runtimes!(Runtime) {
        for goal in [OptimizationGoal::Balanced, OptimizationGoal::Speed] {
            let options = CompileOptions::for_mode(CompileMode::Mir6502)
                .with_runtime(runtime)
                .with_optimization_goal(goal);
            run_cycle(
                &source,
                runtime,
                &options,
                MODE,
                0,
                check_pixel_frame::<MODE>,
            );
        }
    }
}

#[atari_test::case]
fn mode_e_matches_every_pixel_and_scanline_deadline() {
    check_pixel_mode::<0x4e>("kefrens-mode-e.act");
}

#[atari_test::case]
fn mode_d_paints_only_during_repeated_lines() {
    check_pixel_mode::<0x4d>("kefrens-mode-d.act");
}
