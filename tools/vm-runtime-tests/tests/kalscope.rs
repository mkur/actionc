use std::path::Path;

use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{
    CIO_COMMAND_OPEN, CIOV, CompilerVm, ExecutionProfile, IOCB_BUFFER_BASE, IOCB_COMMAND_BASE,
};

#[path = "support/tn_symbols.rs"]
mod symbols;

const SCREEN: u16 = 0x9000;
const ROW_BYTES: u16 = 32;
const SCREEN_BYTES: usize = 4096;
const KEYBOARD_IOCB: u16 = 0x70;

#[atari_test::case]
fn kalscope_matches_the_row_tables_and_framebuffer_through_the_first_erase() {
    check_kalscope(
        &[
            (Runtime::ActionCart, ExecutionProfile::CartridgeObject),
            (Runtime::Standalone, ExecutionProfile::StandaloneObject),
        ],
        CompileOptions::for_mode(CompileMode::Mir6502),
    );
}

#[atari_test::case]
fn standalone_size_kalscope_preserves_the_display_and_joystick_across_calls() {
    check_kalscope(
        &[(Runtime::Standalone, ExecutionProfile::StandaloneObject)],
        CompileOptions::for_mode(CompileMode::Mir6502)
            .with_origin(0x5000)
            .with_optimization_goal(OptimizationGoal::Size),
    );
}

fn check_kalscope(targets: &[(Runtime, ExecutionProfile)], options: CompileOptions) {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/toolkit/modern/KALSCOPE.DEM");
    let (plotted, erased) = reference_frames();
    assert!(
        plotted != erased,
        "the first GenE must clear visible pixels"
    );

    for &(runtime, profile) in targets {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let compiled = compile_file(&source, &options.clone().with_runtime(runtime))
            .unwrap_or_else(|error| panic!("compile KALSCOPE for {runtime:?}: {error}"));
        let listing = compiled.source_listing();
        let gen_p = symbols::routine_address(&listing, "GenP");
        let gen_e = symbols::routine_address(&listing, "GenE");
        let npts = symbols::global_address(&listing, "npts");
        let y_loc_l = symbols::global_address(&listing, "yLocL");
        let y_loc_h = symbols::global_address(&listing, "yLocH");
        let rsh3 = symbols::global_address(&listing, "rsh3");
        let mut vm = CompilerVm::default();
        vm.load_bundled_altirra_os().unwrap();
        vm.load_atari_object_for_execution(profile, compiled.object_bytes())
            .unwrap();
        let ram = vm.bus_mut().ram_mut();
        if runtime == Runtime::ActionCart {
            // Supply the cartridge's filename buffer pointer in headless mode.
            ram.write_word(0x009B, 0x0500);
        }
        ram.map(SCREEN, &[0xA5; SCREEN_BYTES]).unwrap();

        run_to(&mut vm, gen_e, runtime);
        let sp = vm.cpu().registers().sp;
        let return_pc = return_address(&vm);
        assert_screen(&vm, &plotted, runtime, "at the first GenE entry");

        run_to(&mut vm, return_pc, runtime);
        assert_eq!(vm.cpu().registers().sp, sp.wrapping_add(2), "{runtime:?}");
        assert_screen(&vm, &erased, runtime, "after the first GenE return");
        let ram = vm.bus().ram();
        for row in 0..129 {
            let actual = u16::from_le_bytes([ram.read(y_loc_l + row), ram.read(y_loc_h + row)]);
            assert_eq!(actual, SCREEN + row * ROW_BYTES, "{runtime:?} row {row}");
        }
        for x in 0..256 {
            assert_eq!(ram.read(rsh3 + x), (x / 8) as u8, "{runtime:?} rsh3[{x}]");
        }

        // Increasing persistence calls GenP while the joystick value is live.
        // The same iteration must preserve it for the decrease test afterward.
        vm.bus_mut().write(0xD300, 7);
        vm.bus_mut().write(0xD010, 1);
        run_to(&mut vm, gen_p, runtime);
        assert_eq!(vm.bus().ram().read_word(npts), 2501, "{runtime:?}");
        let return_pc = return_address(&vm);
        run_to(&mut vm, return_pc, runtime);

        vm.bus_mut().write(0xD300, 11);
        run_to(&mut vm, gen_p, runtime);
        assert_eq!(vm.bus().ram().read_word(npts), 2501, "{runtime:?}");
        run_to(&mut vm, gen_e, runtime);
        let return_pc = return_address(&vm);
        run_to(&mut vm, return_pc, runtime);
        run_to(&mut vm, gen_e, runtime);
        assert_eq!(vm.bus().ram().read_word(npts), 2500, "{runtime:?}");
    }
}

fn return_address(vm: &CompilerVm) -> u16 {
    let sp = vm.cpu().registers().sp;
    let ram = vm.bus().ram();
    u16::from_le_bytes([
        ram.read(0x0100 | u16::from(sp.wrapping_add(1))),
        ram.read(0x0100 | u16::from(sp.wrapping_add(2))),
    ])
    .wrapping_add(1)
}

fn run_to(vm: &mut CompilerVm, target: u16, runtime: Runtime) {
    for _ in 0..1_000_000 {
        let registers = vm.cpu().registers();
        if registers.pc == target {
            return;
        }
        let ram = vm.bus().ram();
        let keyboard_open = registers.pc == CIOV
            && u16::from(registers.x) == KEYBOARD_IOCB
            && ram.read(IOCB_COMMAND_BASE + KEYBOARD_IOCB) == CIO_COMMAND_OPEN;
        let filename = if keyboard_open {
            let address = ram.read_word(IOCB_BUFFER_BASE + KEYBOARD_IOCB);
            assert_eq!([ram.read(address), ram.read(address + 1)], *b"K:");
            // The headless CIO bridge handles Q:. The sample has yet to read
            // from channel 7 when the test stops.
            vm.bus_mut().ram_mut().write(address, b'Q');
            Some(address)
        } else {
            None
        };
        let step = vm.step_cpu();
        if let Some(address) = filename {
            vm.bus_mut().ram_mut().write(address, b'K');
        }
        step.unwrap_or_else(|error| panic!("{runtime:?} at PC=${:04X}: {error:?}", registers.pc));
    }
    panic!(
        "{runtime:?} did not reach ${target:04X}, stopped at ${:04X}",
        vm.cpu().registers().pc
    );
}

fn assert_screen(vm: &CompilerVm, expected: &[u8; SCREEN_BYTES], runtime: Runtime, stage: &str) {
    for (offset, &byte) in expected.iter().enumerate() {
        let address = SCREEN + offset as u16;
        assert_eq!(
            vm.bus().ram().read(address),
            byte,
            "{runtime:?} screen ${address:04X} {stage}"
        );
    }
}

fn reference_frames() -> ([u8; SCREEN_BYTES], [u8; SCREEN_BYTES]) {
    let initial = [22175u16, 17791];
    let advance = |[x, y]: [u16; 2]| [x.wrapping_add(63751) ^ 63751, y.wrapping_add(63791) ^ 63791];
    let mut plotted = [0; SCREEN_BYTES];
    let mut coordinates = initial;
    // Kal3 plots 2500 initial points and one more before calling GenE. The
    // generator's 10000-step period keeps both increments fixed in this run.
    for _ in 0..2501 {
        coordinates = advance(coordinates);
        for (offset, mask) in pixel_bytes(coordinates) {
            plotted[offset] |= mask;
        }
    }
    let mut erased = plotted;
    for (offset, mask) in pixel_bytes(advance(initial)) {
        erased[offset] &= !mask;
    }
    (plotted, erased)
}

fn pixel_bytes([x, y]: [u16; 2]) -> impl Iterator<Item = (usize, u8)> {
    let (x1, y1) = (x >> 9, y >> 9);
    let (x0, y0) = (x1 / 2, y1 / 2);
    (x0 <= y0)
        .then_some([
            (127 + x0 + y0, 127 + x1 - y1),
            (127 - x0 - y0, 127 + x1 - y1),
            (127 + x0 - y1, 127 - x1),
            (127 - x0 + y1, 127 - x1),
            (127 + x1 - y0, 127 - y1),
            (127 - x1 + y0, 127 - y1),
        ])
        .into_iter()
        .flatten()
        .filter_map(|(x, y)| {
            // The sample also addresses row 128, beyond its 4 KiB buffer.
            let offset = usize::from(y * ROW_BYTES + x / 8);
            (offset < SCREEN_BYTES).then_some((offset, 0x80 >> (x % 8)))
        })
}
