//! Keep the shipped viewer as the reference. Vary one reader boundary at a time.
use super::*;
use actionc::compiler::OptimizationGoal;
use std::time::Instant;

const KOALA: &str = include_str!("../../../../samples/graphics/koala/koala.act");
const VIEWER: &str = include_str!("../../../../samples/graphics/koala/high-level.act");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Header,
    Run,
    Length,
}

fn replace_once(source: &mut String, old: &str, new: &str) {
    assert_eq!(source.matches(old).count(), 1, "changed reference: {old}");
    *source = source.replacen(old, new, 1);
}

fn typed_source(original: &str, stage: Stage, checked: bool) -> String {
    let mut s = original.replace("\r\n", "\n");
    if checked {
        replace_once(
            &mut s,
            "Result FUNC ReadPicture()",
            "Result FUNC ReadPicture()\n  ON CIO.ReadError(e) RETURN(ReadFailure(e))",
        );
    }
    for (flag, typed) in [
        (
            "ReadBytes(@input,BYTE POINTER(@header),SIZEOF(PicHeader))",
            "ReadExact(@input,BYTE POINTER(@header),SIZEOF(PicHeader))",
        ),
        ("SkipBytes(@input,extra)", "SkipExact(@input,extra)"),
    ] {
        let old = format!("IF CIO.{flag}=0 THEN\n    RETURN(ReadFailure(input.error))\n  FI");
        let new = if checked {
            format!("CIO.{typed}?")
        } else {
            format!(
                "CASE CIO.{typed} OF
    WHEN CIO.ReadStatus.FAILED(e) THEN RETURN(ReadFailure(e))
    WHEN CIO.ReadStatus.OK THEN
  ESAC"
            )
        };
        replace_once(&mut s, &old, &new);
    }
    if stage == Stage::Header {
        return s;
    }
    if checked {
        replace_once(
            &mut s,
            "  USE ALL FROM Run\n\n  IF header",
            "  USE ALL FROM Run\n  ON CIO.ReadError(e) RETURN(READ_FAILED(e))\n\n  IF header",
        );
    }
    for dest in ["control", "value"] {
        let old = format!(
            "IF CIO.ReadByte(@input,@{dest})=0 THEN\n    RETURN(READ_FAILED(input.error))\n  FI"
        );
        let new = if checked {
            format!("{dest}=CIO.NextByte(@input)?")
        } else {
            format!(
                "CASE CIO.NextByte(@input) OF
    WHEN CIO.ReadValue<BYTE>.FAILED(e) THEN RETURN(READ_FAILED(e))
    WHEN CIO.ReadValue<BYTE>.OK(b) THEN {dest}=b
  ESAC"
            )
        };
        replace_once(&mut s, &old, &new);
    }
    if stage == Stage::Run {
        return s;
    }
    replace_once(&mut s, "  BYTE ARRAY length(2)\n", "");
    replace_once(
        &mut s,
        "IF CIO.ReadBytes(@input,@length(0),2)=0 THEN
      RETURN(READ_FAILED(input.error))
    FI
    count=(CARD(length(0)) LSH 8)%length(1)",
        if checked {
            "count=ReadLength()?"
        } else {
            "CASE ReadLength() OF
      WHEN CIO.ReadValue<CARD>.FAILED(e) THEN RETURN(READ_FAILED(e))
      WHEN CIO.ReadValue<CARD>.OK(n) THEN count=n
    ESAC"
        },
    );
    let mut helper = "CIO.ReadValue<CARD> FUNC ReadLength()\n  BYTE high,low\n".to_string();
    for dest in ["high", "low"] {
        if checked {
            helper.push_str(&format!("  {dest}=CIO.NextByte(@input)?\n"));
        } else {
            helper.push_str(&format!(
                "  CASE CIO.NextByte(@input) OF
    WHEN CIO.ReadValue<BYTE>.FAILED(e) THEN RETURN(CIO.ReadValue<CARD>.FAILED(e))
    WHEN CIO.ReadValue<BYTE>.OK(b) THEN {dest}=b
  ESAC\n"
            ));
        }
    }
    helper.push_str("RETURN(CIO.ReadValue<CARD>.OK((CARD(high) LSH 8)%low))\n\nENDMODULE");
    replace_once(&mut s, "ENDMODULE", &helper);
    s
}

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
            "ATARI.CIO.NextByte" | "ATARI.CIO.ReadByte" | "ATARI.CIO.Refill" | "KOALA.ReadRun"
        ) {
            let start = range.split_once("..").unwrap().0;
            let pc = usize::from_str_radix(start, 16).unwrap();
            eprint!("{name}={} ", visits[pc]);
        }
    }
}

struct Project(std::path::PathBuf);
impl Project {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "actionc-koala-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("high-level.act"), VIEWER).unwrap();
        Self(dir)
    }
    fn build(&self, reader: &str, options: &CompileOptions) -> CompiledProgram {
        std::fs::write(self.0.join("koala.act"), reader).unwrap();
        let start = Instant::now();
        let result = compile_file(self.0.join("high-level.act"), options).unwrap();
        let elapsed = start.elapsed();
        // Count only emitted bytes in the compiler's private value homes.
        // Exclude parameter slots, user locals and reserved zero page.
        let mut temporary = false;
        let mut bytes = 0;
        for line in result.source_listing().lines() {
            if line.starts_with("; =====") {
                temporary = line.starts_with("; ===== DATA __actionc_value_");
            } else if temporary && let Some(data) = line.trim_start().strip_prefix(".BYTE ") {
                bytes += data.split(';').next().unwrap().split(',').count();
            }
        }
        assert!(bytes > 0);
        eprintln!(
            "{} private bytes, {:.1} ms",
            bytes,
            elapsed.as_secs_f64() * 1000.
        );
        result
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "comparative measurements, run in release mode"]
fn mir6502_standalone_typed_qualification() {
    let project = Project::new();
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(goal);
        eprintln!("{goal:?} flags");
        let original = project.build(KOALA, &options);
        let reference = simulate(&original, Some(ISLAND), &[], Some("ISLAND.PIC"));
        assert!(reference.message.is_empty());
        let split = split_length();
        let split_reference = simulate(&original, Some(&split), &[], Some("split length"));
        for stage in [Stage::Header, Stage::Run, Stage::Length] {
            for checked in [false, true] {
                eprintln!("{goal:?} {stage:?} checked={checked}");
                let program = project.build(&typed_source(KOALA, stage, checked), &options);
                assert_eq!(
                    simulate(&program, Some(ISLAND), &[], Some("ISLAND.PIC")),
                    reference
                );
                assert_eq!(
                    simulate(&program, Some(&split), &[], Some("split length")),
                    split_reference
                );
            }
        }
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
fn mir6502_standalone_typed_readers_and_cleanup() {
    let project = Project::new();
    let raw: Vec<u8> = (0..SIZE).map(|i| (i % 251) as u8).collect();
    let mut literal = vec![0x80, 30, 0];
    literal.extend_from_slice(&raw);
    let valid = [
        picture(0, &raw),
        picture(1, &literal),
        picture(2, &literal),
        split_length(),
        split_packet(2048), // control after refill
        split_packet(2045), // repeat value after refill
    ];
    let errors = [
        (
            Some(split_packet(2048)[..2048].to_vec()),
            vec![],
            "Incomplete Koala picture",
        ),
        (
            Some(split_packet(2045)[..2048].to_vec()),
            vec![],
            "Incomplete Koala picture",
        ),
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
    for (goal, newline) in [
        (OptimizationGoal::Balanced, "\n"),
        (OptimizationGoal::Size, "\r\n"),
    ] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(goal);
        let reference = project.build(KOALA, &options);
        let expected = valid
            .iter()
            .map(|file| observe(&reference, Some(file), &[]))
            .collect::<Vec<_>>();
        assert!(expected.iter().all(|p| p.message.is_empty()));
        assert!(
            expected[3..]
                .iter()
                .all(|p| p.bitmap.iter().all(|b| *b == 0x55))
        );
        let failures = errors
            .iter()
            .map(|(file, inject, reason)| {
                let got = observe(&reference, file.as_deref(), inject);
                assert!(got.message.starts_with(reason), "{reason}: {}", got.message);
                got
            })
            .collect::<Vec<_>>();
        let original = KOALA.replace("\r\n", "\n").replace('\n', newline);
        for checked in [false, true] {
            let source = typed_source(&original, Stage::Length, checked).replace('\n', newline);
            let viewer = project.build(&source, &options);
            for (file, want) in valid.iter().zip(&expected) {
                assert_eq!(&observe(&viewer, Some(file), &[]), want);
            }
            for ((file, inject, _), want) in errors.iter().zip(&failures) {
                assert_eq!(&observe(&viewer, file.as_deref(), inject), want);
            }
        }
    }
}
