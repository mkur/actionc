//! Exercise and measure the actual sample, including packets split across CIO reads.
use super::*;

// Use entry addresses from this build. A retained function can have
// zero visits when every read takes the inlined edge.
pub(super) fn report_calls(program: &CompiledProgram, visits: &[u32]) {
    for line in program.source_listing().lines() {
        let Some(header) = line.strip_prefix("; ===== PROC ") else {
            continue;
        };
        let Some((name, range)) = header.split_once(" $") else {
            continue;
        };
        if matches!(
            name,
            "ATARI.CIO.BUFFER.ReadByte"
                | "ATARI.CIO.BUFFER.ReadBytes"
                | "ATARI.CIO.BUFFER.Refill"
                | "KOALA.ReadRun"
        ) {
            let start = range.split_once("..").unwrap().0;
            let pc = usize::from_str_radix(start, 16).unwrap();
            eprint!("{name}={} ", visits[pc]);
        }
    }
}

#[test]
#[ignore = "comparative measurements, run in release mode"]
fn mir6502_standalone_typed_qualification() {
    for (_, _, options) in io_modes::cases(true) {
        let program = viewer(&options);
        let island = simulate(&program, Some(ISLAND), &[], Some("ISLAND.PIC"));
        assert!(island.message.is_empty());
        let split = simulate(&program, Some(&split_length()), &[], Some("split length"));
        assert!(split.message.is_empty());
        assert!(split.bitmap.iter().all(|&b| b == 0x55));
    }
}

// The high length byte occupies the final byte of the first 2 KiB refill.
fn split_length() -> Vec<u8> {
    split_packet(2046)
}

// The repeat packet is control, length high, length low, value. Place
// any of those bytes at the beginning of the second 2 KiB buffer.
fn split_packet(start: u16) -> Vec<u8> {
    let mut file = picture(2, &[]);
    file.resize(usize::from(start), 0);
    file[4..6].copy_from_slice(&(start - 1).to_le_bytes());
    file.extend([0, 30, 0, 0x55]);
    file[18..20].copy_from_slice(&(start + 3).to_le_bytes());
    file
}

#[atari_test::case]
fn mir6502_standalone_split_runs_and_cleanup() {
    let errors = [
        (
            Some(picture(2, &[0, 0, 0, 7])),
            vec![],
            "Invalid run length",
        ),
        (
            Some(picture(2, &[0, 30, 1, 7])),
            vec![],
            "Invalid run length",
        ),
        (
            Some(picture(2, &[0, 30])),
            vec![],
            "Incomplete Koala picture",
        ),
        (
            Some(picture(1, &[0, 30, 0])),
            vec![],
            "Incomplete Koala picture",
        ),
        (
            Some(ISLAND[..20].to_vec()),
            vec![],
            "Incomplete Koala picture",
        ),
        (None, vec![], "Disk error "),
        (
            Some(ISLAND.to_vec()),
            vec![(CIO_COMMAND_GETCHR, 139)],
            "Disk error 139",
        ),
        (
            Some(ISLAND.to_vec()),
            vec![(CIO_COMMAND_CLOSE, 144)],
            "Disk error 144",
        ),
        (
            Some(picture(2, &[0, 0, 0, 7])),
            vec![(CIO_COMMAND_CLOSE, 144)],
            "Invalid run length",
        ),
        (
            Some(ISLAND.to_vec()),
            vec![(CIO_COMMAND_GETCHR, 139), (CIO_COMMAND_CLOSE, 144)],
            "Disk error 139",
        ),
    ];
    for (_, _, options) in io_modes::cases(true) {
        let program = viewer(&options);
        for start in [2048, 2046, 2045] {
            let file = split_packet(start);
            let got = observe(&program, Some(&file), &[]);
            assert!(got.message.is_empty(), "offset {start}: {}", got.message);
            assert!(got.bitmap.iter().all(|&b| b == 0x55));
            let truncated = observe(&program, Some(&file[..2048]), &[]);
            assert!(truncated.message.starts_with("Incomplete Koala picture"));
        }
        for (file, inject, reason) in &errors {
            let got = observe(&program, file.as_deref(), inject);
            assert!(got.message.starts_with(reason), "{reason}: {}", got.message);
        }
    }
}
