//! Exercise both unmodified viewers, including CIO, with binary host files.
use actionc::compiler::{CompileMode, CompileOptions, CompiledProgram, Runtime, compile_file};
use actionc_vm::{
    CH_KEY_CODE, CIO_COMMAND_CLOSE, CIO_COMMAND_GETCHR, CIO_COMMAND_OPEN, CompilerVm,
    ExecutionProfile, SAVMSC_SCREEN_MEMORY_POINTER,
};
use std::path::Path;
#[path = "support/io_modes.rs"]
mod io_modes;
#[path = "support/typed_koala.rs"]
mod typed_koala;

// Leave space for the program's uninitialized arrays after the XEX.
// The bitmap and its guard bytes still fit below the cartridge at $A000.
const SCREEN: u16 = 0x8000;
const SIZE: usize = 40 * 192;
const COLORS: [u8; 5] = [0x44, 0x2a, 0x1e, 0, 0x82];
const ISLAND: &[u8] = include_bytes!("../../../samples/graphics/koala/ISLAND.PIC");
const VIEWERS: [&str; 2] = ["viewer.act", "high-level.act"];

fn picture(method: u8, payload: &[u8]) -> Vec<u8> {
    let mut file = vec![0xff, 0x80, 0xc9, 0xc7, 26, 0, 1, method, 14, 0, 40, 0, 192];
    file.extend(COLORS);
    file.extend(((27 + payload.len() - 1) as u16).to_le_bytes());
    file.extend([0, 0, 0x9b, 0x9b, 0x9b, 0x9b, 0xa2]);
    file.extend(payload);
    file
}

fn viewer(source: &str, options: &CompileOptions) -> CompiledProgram {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    compile_file(root.join("samples/graphics/koala").join(source), options).unwrap()
}

fn run(program: &CompiledProgram, file: Option<&[u8]>) -> (Vec<u8>, String) {
    let observed = simulate(
        program,
        file,
        &[],
        (file == Some(ISLAND)).then_some("ISLAND.PIC"),
    );
    (observed.bitmap, observed.message)
}

#[derive(Debug, PartialEq, Eq)]
struct Picture {
    bitmap: Vec<u8>,
    message: String,
    requests: Vec<(u8, u16, Option<u8>, Option<u16>)>,
}

fn observe(program: &CompiledProgram, file: Option<&[u8]>, failures: &[(u8, u8)]) -> Picture {
    simulate(program, file, failures, None)
}

fn simulate(
    program: &CompiledProgram,
    file: Option<&[u8]>,
    failures: &[(u8, u8)],
    label: Option<&str>,
) -> Picture {
    let mut vm = CompilerVm::default();
    vm.load_bundled_altirra_os().unwrap();
    let profile = match program.runtime() {
        Runtime::ActionCart => ExecutionProfile::CartridgeObject,
        _ => ExecutionProfile::StandaloneObject,
    };
    vm.load_atari_object_for_execution(profile, program.object_bytes())
        .unwrap();
    if let Some(data) = file {
        vm.add_host_file_bytes("D:ISLAND.PIC", data);
    }
    // The headless screen device leaves SAVMSC alone. Set up a full bitmap
    // below the cartridge and stop when the viewer waits for a new key.
    let ram = vm.bus_mut().ram_mut();
    ram.write_word(SAVMSC_SCREEN_MEMORY_POINTER, SCREEN);
    ram.write(0x0350, 0x0f); // MyDOS can own channel 1 during autorun.
    ram.write(0x0360, 0xff); // Channel 2 is free.
    ram.write(CH_KEY_CODE, 0x0c);
    ram.write(SCREEN - 1, 0x5a);
    ram.write(SCREEN + SIZE as u16, 0xa5);
    // Observe the palette write even if Graphics(0) later resets the colors.
    vm.bus_mut().add_watchpoint(0x02c4);
    let mut injected = 0;
    let mut seen = 0;
    let mut visits = label.map(|_| vec![0u32; 65536]);
    // Vertical runs in KOALA still visit each row individually.
    for _ in 0..3_000_000 {
        if let Some(counts) = visits.as_mut() {
            counts[usize::from(vm.cpu().registers().pc)] += 1;
        }
        vm.step_cpu().unwrap();
        let calls = vm.bus().cio_observations();
        if injected < failures.len() && calls.len() != seen {
            seen = calls.len();
            let call = calls.back().unwrap();
            let (command, status) = failures[injected];
            if call.channel == Some(2) && call.command == command {
                // CIOV has completed the real transfer or close. Override only
                // the returned status in Y before the driver can observe it.
                assert!(call.handled);
                let resume = call.return_pc;
                assert_eq!(vm.cpu().registers().pc, resume);
                vm.bus_mut().ram_mut().map(0x0b80, &[0xa0, status]).unwrap();
                vm.set_pc(0x0b80);
                vm.step_cpu().unwrap();
                vm.set_pc(resume);
                injected += 1;
            }
        }
        if vm.bus().ram().read(CH_KEY_CODE) == 0xff {
            break;
        }
    }
    if let (Some(label), Some(counts)) = (label, visits) {
        typed_koala::report_calls(program, &counts);
        eprintln!(
            "{label}: {} bytes, {} cycles",
            program.object_bytes().len(),
            vm.cpu().cycles()
        );
    }
    assert_eq!(injected, failures.len());
    let mem = vm.bus().ram();
    assert_eq!(mem.read(CH_KEY_CODE), 0xff, "did not reach WaitForKey");
    assert_eq!(mem.read(0x0350), 0x0f);
    assert_eq!(mem.read(SCREEN - 1), 0x5a);
    assert_eq!(mem.read(SCREEN + SIZE as u16), 0xa5);

    let calls: Vec<_> = vm
        .bus()
        .cio_observations()
        .iter()
        .filter(|o| o.channel == Some(2))
        .collect();
    assert_eq!(calls[0].command, CIO_COMMAND_OPEN);
    if file.is_some() {
        assert_eq!(calls.last().unwrap().command, CIO_COMMAND_CLOSE);
        for call in &calls[1..calls.len() - 1] {
            assert_eq!((call.command, call.length), (CIO_COMMAND_GETCHR, 2048));
        }
    } else {
        assert_eq!(calls.len(), 1, "failed open must not close another file");
    }
    let message = vm.bus().decoded_cio_channel0_output();
    if message.is_empty() {
        for (i, color) in COLORS.iter().enumerate() {
            assert_eq!(mem.read(0x02c4 + i as u16), *color);
        }
    }
    let bitmap = (0..SIZE).map(|i| mem.read(SCREEN + i as u16)).collect();
    if !message.is_empty() {
        assert!(
            !vm.bus().events().iter().any(|e| e.address == 0x02c4
                && e.access == actionc_vm::BusAccess::Write
                && e.value == COLORS[0]),
            "installed palette on failure"
        );
    }
    let requests = calls
        .iter()
        .map(|o| (o.command, o.length, o.result_y, o.bytes_read))
        .collect();
    Picture {
        bitmap,
        message,
        requests,
    }
}

#[atari_test::case]
fn viewer_decodes_raw_and_both_rle_orders() {
    check_viewer_decodes_raw_and_both_rle_orders(false);
}

#[atari_test::case]
fn viewer_decodes_raw_and_both_rle_orders_mir6502_standalone() {
    check_viewer_decodes_raw_and_both_rle_orders(true);
}

fn check_viewer_decodes_raw_and_both_rle_orders(mir_standalone: bool) {
    // Place the two bytes of a long count on opposite sides of the first
    // refill. Include both short forms and a repeat spanning several columns.
    let mut packets = vec![0x80, 0x07, 0xe0];
    packets.extend((0..2016).map(|i| (i * 73 + i / 31) as u8));
    let mut expanded = packets[3..].to_vec();
    packets.extend([0, 2, 1, 0x88, 3, 0xff, 0x82, 0x0d, 0x0a]);
    expanded.extend([0x88; 513]);
    expanded.extend([0xff, 0xff, 0xff, 0x0d, 0x0a]);
    let rest = (SIZE - expanded.len()) as u16;
    packets.push(0x80);
    packets.extend(rest.to_be_bytes());
    packets.extend((0..rest).map(|i| i as u8));
    expanded.extend((0..rest).map(|i| i as u8));

    let mut vertical = vec![0; SIZE];
    for y in 0..192 {
        for x in 0..40 {
            vertical[y * 40 + x] = expanded[x * 192 + (y % 2) * 96 + y / 2];
        }
    }
    for (mode, runtime, options) in io_modes::cases(mir_standalone) {
        for source in VIEWERS {
            let program = viewer(source, &options);
            let case = format!("{source} {mode:?} {runtime:?}");
            for (method, payload, expected) in [
                (0, &expanded, &expanded),
                (1, &packets, &vertical),
                (2, &packets, &expanded),
            ] {
                let (screen, message) = run(&program, Some(&picture(method, payload)));
                assert!(message.is_empty(), "{case} {method}: {message}");
                assert_eq!(&screen, expected, "{case} {method}");
            }
            eprintln!("{case}");
            let (screen, message) = run(&program, Some(ISLAND));
            assert!(message.is_empty(), "{case}: {message}");
            // FNV-1a of the original uncompressed artwork.
            let checksum = screen.iter().fold(0x811c9dc5u32, |v, b| {
                (v ^ u32::from(*b)).wrapping_mul(16777619)
            });
            assert_eq!(checksum, 0xfc84d034, "{case}");
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_handles_extended_headers_truncation_and_invalid_input() {
    let mut bad_signature = picture(2, &[0, 30, 0, 0x55]);
    bad_signature[0] = 0;
    let mut bad_window = picture(2, &[0, 30, 0, 0x55]);
    bad_window[10] = 41;
    let invalid = [
        (bad_signature, "Invalid Koala header"),
        (bad_window, "Unsupported Koala picture"),
        (ISLAND[..20].to_vec(), "Incomplete Koala picture"),
        (ISLAND[..2048].to_vec(), "Incomplete Koala picture"),
        (picture(3, &[0, 30, 0, 0x55]), "Unsupported Koala picture"),
        (picture(2, &[0, 0, 0, 0x55]), "Invalid run length"),
        (picture(2, &[0, 30, 1, 0x55]), "Invalid run length"),
        (picture(2, &[1, 0, 0x80, 30, 0]), "Invalid run length"),
        (picture(1, &[0, 30, 0]), "Incomplete Koala picture"),
        (picture(2, &[0x80, 30]), "Incomplete Koala picture"),
        (picture(2, &[0x82, 0x10]), "Incomplete Koala picture"),
        (
            ISLAND[..ISLAND.len() - 1].to_vec(),
            "Incomplete Koala picture",
        ),
    ];

    // The last header byte is in the second block. The entire bitmap is
    // a single long repeat and the short final read reports EOF.
    let mut file = picture(1, &[]);
    file.resize(2049, 0);
    file[4..6].copy_from_slice(&2048u16.to_le_bytes());
    file.extend([0, 30, 0, 0x55]);
    file[18..20].copy_from_slice(&2052u16.to_le_bytes());
    for source in VIEWERS {
        let program = viewer(
            source,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(Runtime::Standalone),
        );
        for (input, reason) in &invalid {
            let (_, message) = run(&program, Some(input));
            let expected = if source == "viewer.act" {
                "Invalid or incomplete Koala picture"
            } else {
                reason
            };
            assert!(
                message.starts_with(expected),
                "{source}: expected {expected}, got {message:?}"
            );
        }
        let (_, message) = run(&program, None);
        assert!(message.starts_with("Disk error "), "{source}: {message}");
        let (screen, message) = run(&program, Some(&file));
        assert!(message.is_empty(), "{source}: {message}");
        assert!(screen.iter().all(|&b| b == 0x55), "{source}");
    }
}
