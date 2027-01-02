use actionc::codegen::{self, CodegenProfile, LoadLocation};
use actionc::compiler::{CompileMode, CompileOptions, CompiledProgram, Runtime, compile_file};
use actionc::mir6502::{self, Mir6502Config};
use actionc::nir::{self, NirDataFragment, NirGlobalInit};
use actionc::semantic::{self, SemanticOptions, ir};
use actionc::target::TargetId;
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const MODES: [CompileMode; 2] = [CompileMode::Optimized, CompileMode::Mir6502];
const REFS: &str = "
CONST BYTE ARRAY first(4) AT $5000=[11 <last >last 12]
BYTE ARRAY mid(9)=[1 <first >first <last >last 2 3 <mid >mid]
CARD ARRAY words(3) AT $6100=[$FFAB 2 3]
BYTE ARRAY last(6) AT $6000=[<last >last <first >first <mid >mid]
BYTE idx=$600, out=$601
PROC Main() out=first(idx)+last(idx)+words(idx) RETURN";

fn compile(src: &str, options: CompileOptions) -> Result<CompiledProgram, String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "placed-{}-{}.act",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, src).unwrap();
    let result = compile_file(&path, &options).map_err(|e| e.to_string());
    fs::remove_file(path).unwrap();
    result
}

fn analyze(src: &str, target: TargetId) -> Result<ir::SemProgram, String> {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(src).unwrap())
        .map_err(|e| format!("{e:?}"))?;
    let model = semantic::analyze_with_options(&ast, SemanticOptions::modern().with_target(target))
        .map_err(|e| format!("{e:?}"))?;
    Ok(ir::lower_program(&ast, &model))
}

fn records(bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let mut rest = bytes.strip_prefix(&[255, 255]).unwrap();
    let mut records = vec![];
    while !rest.is_empty() {
        let start = u16::from_le_bytes([rest[0], rest[1]]);
        let end = u16::from_le_bytes([rest[2], rest[3]]);
        let (data, tail) = rest[4..].split_at(usize::from(end - start) + 1);
        records.push((start, data));
        rest = tail;
    }
    records
}

#[test]
fn relocations_distinguish_moving_and_fixed_sites_and_targets() {
    use LoadLocation::*;
    let sem = analyze(REFS, TargetId::Atari6502).unwrap();
    let nir = nir::optimize_program(&nir::lower_program(&sem)).unwrap();
    for origin in [0x3000, 0x4234, 0x6800] {
        let classic =
            codegen::generate_semir_profile_with_origin(&sem, origin, CodegenProfile::Modern)
                .unwrap();
        let mir = mir6502::generate_output_with_config(&nir, origin, &Mir6502Config::optimized())
            .unwrap();
        for output in [classic, mir] {
            let bytes = codegen::format_load_file(&output);
            assert_eq!(bytes.len(), output.load_file_len());
            let rel = &output.additional.relocations;
            assert!(
                rel.iter()
                    .any(|r| matches!((r.site, r.target), (Primary(_), Fixed(0x5000)))),
                "{rel:?}"
            );
            assert!(
                rel.iter()
                    .any(|r| matches!((r.site, r.target), (Fixed(0x5001), Fixed(0x6000)))),
                "{rel:?}"
            );
            assert!(
                rel.iter()
                    .any(|r| matches!((r.site, r.target), (Fixed(0x6004), Primary(_)))),
                "{rel:?}"
            );
            assert!(
                rel.iter()
                    .any(|r| matches!((r.site, r.target), (Primary(_), Fixed(0x6000)))),
                "{rel:?}"
            );
            assert!(
                output
                    .relocations
                    .iter()
                    .all(|r| usize::from(r.target_offset) < output.bytes.len())
            );
            assert!(!output.relocations.is_empty());
            check_records(&bytes, origin, output.run_address);
        }
        for mode in MODES {
            for wait in [false, true] {
                let p = compile(
                    REFS,
                    CompileOptions::for_mode(mode)
                        .with_origin(origin)
                        .with_wait_for_key(wait),
                )
                .unwrap();
                check_records(p.object_bytes(), origin, p.run_address());
                if wait {
                    assert_eq!(p.run_address(), origin);
                    let primary = records(p.object_bytes())[0].1;
                    assert_eq!(primary[0], 0x20);
                    assert!(u16::from_le_bytes([primary[1], primary[2]]) > origin);
                }
                let listing = p.source_listing();
                for text in [
                    "ORG $5000",
                    "ORG $6000",
                    "ORG $6100",
                    "DTA L(ACTIONC_ORIGIN",
                    "DTA H(ACTIONC_ORIGIN",
                ] {
                    assert!(listing.contains(text), "{listing}");
                }
            }
        }
    }
}

fn check_records(bytes: &[u8], origin: u16, entry: u16) {
    let r = records(bytes);
    assert_eq!(
        r.iter().map(|x| x.0).collect::<Vec<_>>(),
        [origin, 0x5000, 0x6000, 0x6100, 0x02e2]
    );
    assert_eq!(r[1].1, [11, 0, 0x60, 12]);
    let idx = r[0]
        .1
        .windows(7)
        .position(|w| w == [1, 0, 0x50, 0, 0x60, 2, 3])
        .unwrap();
    let [lo, hi] = (origin + idx as u16).to_le_bytes();
    assert_eq!(&r[0].1[idx + 7..idx + 9], [lo, hi]);
    assert_eq!(r[2].1, [0, 0x60, 0, 0x50, lo, hi]);
    assert_eq!(r[3].1, [0xab, 0xff, 2, 0, 3, 0]);
    assert_eq!(r[4].1, entry.to_le_bytes());
}

#[atari_test::case]
fn const_arrays_allow_reads_and_numeric_addresses_but_reject_writable_uses() {
    let source = |statement: &str| {
        format!(
            "BYTE ARRAY t(2)=[3 4] BYTE POINTER p CARD w
        PROC f(BYTE POINTER q) RETURN PROC g(BYTE ARRAY a) RETURN PROC Main() {statement} RETURN"
        )
    };
    for statement in [
        "t(0)=1",
        "t(0)==+1",
        "t^=1",
        "FOR t(0)=0 TO 1 DO OD",
        "t=$6000",
        "p=t",
        "p=@t(1)",
        "p=@t^",
        "p=@t(0)+1",
        "(@t(0)+1)^=1",
        "f(t)",
        "f(@t)",
        "g(t)",
    ] {
        let mutable = if statement == "t=$6000" {
            // Inline byte arrays have no descriptor to rebind.
            source(statement).replace("BYTE ARRAY t", "CARD ARRAY t")
        } else {
            source(statement)
        };
        analyze(&mutable, TargetId::Atari6502).unwrap_or_else(|e| panic!("{statement}: {e}"));
        let err = analyze(&format!("CONST {mutable}"), TargetId::Atari6502).unwrap_err();
        assert!(err.contains("CONST array"), "{statement}: {err}");
    }
    for decl in [
        "BYTE POINTER p=t",
        "BYTE POINTER p=[@t]",
        "BYTE POINTER p=[@t(1)]",
        "BYTE ARRAY view(2)=t",
    ] {
        let src = format!("CONST BYTE ARRAY t(2)=[3 4] {decl} PROC Main() RETURN");
        assert!(
            analyze(&src, TargetId::Atari6502)
                .unwrap_err()
                .contains("CONST array")
        );
    }
    for target in [
        TargetId::Atari6502,
        TargetId::Wdc65816Small,
        TargetId::Wdc65816Native,
        TargetId::Motorola68000,
    ] {
        let reads = if target == TargetId::Atari6502 {
            "w=t(1) w=@t w=t"
        } else {
            "w=t(1)"
        };
        let sem = analyze(&format!("CONST {}", source(reads)), target).unwrap();
        nir::optimize_program(&nir::lower_program(&sem)).unwrap();
        if target != TargetId::Atari6502 {
            assert!(analyze(REFS, target).unwrap_err().contains("Atari XEX"));
        }
    }
    analyze("CONST BYTE ARRAY t(2)=[3 4] BYTE ARRAY bytes(2)=[<t >t] CARD ARRAY ptr(1)=[@t] PROC Main() RETURN",TargetId::Atari6502).unwrap();
}

#[atari_test::case]
fn placement_is_contextual_and_requires_exact_static_images() {
    for valid in [
        "BYTE at PROC Main() BYTE ARRAY a(2) at=1 RETURN",
        "PROC At() RETURN PROC Main() BYTE ARRAY a(2) At() RETURN",
        "CONST BYTE ARRAY a=[1] PROC Main() RETURN",
        "CONST CARD b=$4000 BYTE ARRAY a(2) AT (b+$1000)=[1 2] PROC Main() RETURN",
    ] {
        analyze(valid, TargetId::Atari6502).unwrap();
    }
    for decl in [
        "CONST BYTE ARRAY a(2)=[1]",
        "CONST CARD ARRAY a(2)=[1 2 3]",
        "CONST BYTE ARRAY a(2)=$6000",
        "BYTE ARRAY a(2) AT $5000",
        "BYTE ARRAY a(2) AT $5000=[1]",
        "BYTE ARRAY a(1) AT $5000=[1 2]",
        "CARD ARRAY a(2) AT $FFFD=[1 2]",
        "CARD base BYTE ARRAY a(1) AT base=[1]",
        "PROC Local() BYTE ARRAY a(2) AT $6000=[1 2] RETURN",
    ] {
        assert!(
            analyze(&format!("{decl} PROC Main() RETURN"), TargetId::Atari6502).is_err(),
            "{decl}"
        );
    }
}

#[atari_test::case]
fn inferred_placement_matches_the_explicit_image_at_each_origin() {
    let explicit = include_str!("../fixtures/nir/placed_arrays.act");
    let inferred = explicit.replace("dataTable(4) AT", "dataTable AT");
    assert_ne!(explicit, inferred);
    for mode in MODES {
        for origin in [0x3000, 0x4234] {
            let options = || {
                CompileOptions::for_mode(mode)
                    .with_runtime(Runtime::Standalone)
                    .with_origin(origin)
            };
            let control = compile(explicit, options()).unwrap();
            let program = compile(&inferred, options()).unwrap();
            assert_eq!(program.object_bytes(), control.object_bytes());
            assert_eq!(
                records(program.object_bytes())[1],
                (0x5000, &[1, 2, 0, 0x50][..])
            );
            assert!(program.source_listing().contains("ORG $5000"));
        }
    }
    assert!(
        analyze(&inferred, TargetId::Motorola68000)
            .unwrap_err()
            .contains("Atari XEX")
    );
}

#[atari_test::case]
fn inferred_placement_checks_the_exclusive_end_after_expansion() {
    let source = |tail| {
        format!(
            "BYTE GENERATOR Pair() YIELD(7) YIELD(9) RETURN
         CONST BYTE ARRAY last AT $FFFE=[Pair() {tail}] PROC Main() RETURN"
        )
    };
    let program = compile(&source(""), CompileOptions::for_mode(CompileMode::Mir6502)).unwrap();
    assert_eq!(records(program.object_bytes())[1], (0xfffe, &[7, 9][..]));
    for bad in [
        source("0"),
        "CARD ARRAY words AT $FFFD=[1 2] PROC Main() RETURN".to_string(),
    ] {
        let error = analyze(&bad, TargetId::Atari6502).unwrap_err();
        assert!(error.contains("crosses the end"), "{error}");
    }
}

#[atari_test::case]
fn final_layout_rejects_collisions_but_permits_views_and_adjacent_records() {
    for mode in MODES {
        let program = |decl: &str, wait| {
            compile(
                &format!("{decl} PROC Main() RETURN"),
                CompileOptions::for_mode(mode)
                    .with_origin(0x3000)
                    .with_wait_for_key(wait),
            )
        };
        for (decl, wait) in [
            ("BYTE ARRAY a(2) AT $5000=[1 2], b(1) AT $5001=[3]", false),
            ("BYTE ARRAY a AT $5000=[1 2], b AT $5001=[3]", false),
            ("BYTE ARRAY a AT $02E2=[1]", false),
            ("BYTE ARRAY a(1) AT $3000=[1]", false),
            ("BYTE ARRAY a(1) AT $3001=[1]", true),
            ("BYTE ARRAY a(1) AT $02E2=[1]", false),
            ("BYTE ARRAY a(1) AT $02E0=[1]", false),
            ("BYTE ARRAY a(1) AT $02FC=[1]", true),
            ("BYTE ARRAY a(1) AT $FFFF=[1]", false),
        ] {
            let err = program(decl, wait)
                .err()
                .unwrap_or_else(|| panic!("{mode:?}: {decl}"));
            assert!(
                err.contains("overlap") || err.contains("XEX header"),
                "{mode:?}: {decl}: {err}"
            );
        }
        let p = program(
            "BYTE ARRAY a AT $5000=[1 2], b(1) AT $5002=[3], view(3)=$5000",
            false,
        )
        .unwrap();
        let r = records(p.object_bytes());
        assert_eq!(r.len(), 4);
        assert_eq!(r[1], (0x5000, &[1, 2][..]));
        assert_eq!(r[2], (0x5002, &[3][..]));
    }
}

#[atari_test::case]
fn display_list_survives_numeric_only_hardware_use() {
    let list = include_str!("../fixtures/runtime/compile_time_generators.act")
        .replace("\r\n", "\n")
        .replace("USE ATARI.ANTIC", "USE ATARI.ANTIC\nUSE ATARI.OS")
        .replace(
            "BYTE ARRAY displayList(LIST_SIZE)=[",
            "CONST BYTE ARRAY displayList(LIST_SIZE) AT LIST_BASE=[",
        )
        .replace(
            "  result=displayList(index)\n  displayList(index)=99",
            "  OS.SDLST=LIST_BASE",
        );
    assert!(!list.contains("displayList(index)"));
    for (base, origin) in [(0x5000u16, 0x3000), (0x5000, 0x4234), (0x6000, 0x3000)] {
        let src = list.replace(
            "CONST CARD LINE_BASE",
            &format!("CONST CARD LIST_BASE=${base:04X}, LINE_BASE"),
        );
        let mut expected = vec![0x70; 3];
        expected.extend([0x4d, 0, 0x54].repeat(96));
        expected.push(0x41);
        expected.extend(base.to_le_bytes());
        for mode in MODES {
            for runtime in atari_test::runtimes!(Runtime) {
                let text = if runtime == Runtime::ActionCart {
                    src.clone()
                } else {
                    src.replace('\n', "\r\n")
                };
                let p = compile(
                    &text,
                    CompileOptions::for_mode(mode)
                        .with_runtime(runtime)
                        .with_origin(origin),
                )
                .unwrap();
                let r = records(p.object_bytes());
                assert_eq!(r.len(), 3);
                assert_eq!(r[1], (base, expected.as_slice()));
                assert!(!r[0].1.windows(96).any(|w| w == &expected[3..99]));
            }
        }
    }
}

#[atari_test::case]
fn unlimited_bobs_keeps_fixed_tables_and_relocates_the_shared_status_row() {
    let source = "samples/demoscene/unlimited-bobs.act";
    let legacy =
        CompileOptions::for_mode(CompileMode::Compatibility).with_runtime(Runtime::Standalone);
    let error = compile_file(source, &legacy).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("GENERATOR requires the modern profile")
    );

    for mode in MODES {
        let options = CompileOptions::for_mode(mode)
            .with_runtime(Runtime::Standalone)
            .with_origin(0xa000);
        let program = compile_file(source, &options).unwrap();
        let segments = records(program.object_bytes());
        let segment = |address| segments.iter().find(|r| r.0 == address).unwrap().1;
        let main = segment(0xa000);
        assert!(main.len() <= 0x2000);
        assert_eq!(segment(0x02e2), program.run_address().to_le_bytes());

        let label =
            b"      Animation #1/4    Bobs: 0000      ".map(|c| if c < 96 { c - 32 } else { c });
        let offset = main.windows(label.len()).position(|w| w == label).unwrap();
        let status = (0xa000 + offset as u16).to_le_bytes();
        for i in 0..3u16 {
            let screen = 0x1010 + i * 0x2000;
            let list = 0x7000 + i * 0x400;
            let mut expected = vec![0x70, 0x70, 0x70, 0x4e];
            expected.extend(screen.to_le_bytes());
            expected.extend([0x0e; 101]);
            expected.push(0x4e);
            expected.extend((screen + 4080).to_le_bytes());
            expected.extend([0x0e; 88]);
            expected.extend([0x8e, 0x42, status[0], status[1], 0x41]);
            expected.extend(list.to_le_bytes());
            assert_eq!(segment(list), expected);
        }

        let rows: Vec<_> = (0..192u16).flat_map(|y| (40 * y).to_le_bytes()).collect();
        assert_eq!(segment(0x7100), rows);
        for (addr, fill) in [(0x7c00, 0xffu8), (0x7d00, 0)] {
            // Recreate the old one-pixel shift from the previous variant.
            let page = segment(addr);
            assert_eq!(page.len(), 256);
            for (index, slot) in page.chunks_exact(64).enumerate() {
                assert_eq!(&slot[48..], &[fill; 16]);
                if index > 0 {
                    let mut carry = fill << 6;
                    let previous = &page[(index - 1) * 64..];
                    for (&value, &byte) in previous.iter().zip(&slot[..48]) {
                        assert_eq!(byte, (value >> 2) | carry);
                        carry = value << 6;
                    }
                }
            }
        }

        // The original samples match a 6.28-radian cycle with the X peak at 74.
        let turn = 628.0 / 100.0;
        for phase in 0..256 {
            let wave = 1.0 + (turn * phase as f64 / 256.0).sin();
            let x = if phase == 64 { 74 } else { (37.0 * wave) as u8 };
            assert_eq!(segment(0x7e00)[phase], x, "X at phase {phase}");
            assert_eq!(
                segment(0x7f00)[phase],
                (44.0 * wave).round() as u8,
                "Y at phase {phase}"
            );
        }
        for hz in [50, 60] {
            let fade: Vec<_> = (0..=hz).map(|tick| ((tick * 12 / hz) & 14) as u8).collect();
            assert!(main.windows(fade.len()).any(|w| w == fade), "{hz} Hz fade");
        }
    }
}

#[atari_test::case]
fn malformed_placed_nir_is_rejected() {
    let sem = analyze(REFS, TargetId::Atari6502).unwrap();
    let valid = nir::lower_program(&sem);
    nir::verify_program(&valid).unwrap();
    let reject = |change: fn(&mut nir::NirGlobal)| {
        let mut p = valid.clone();
        let g = p.globals.iter_mut().find(|g| g.name == "first").unwrap();
        change(g);
        assert!(nir::verify_program(&p).is_err(), "{p:?}");
    };
    reject(|g| g.init = None);
    reject(|g| g.array = None);
    reject(|g| g.ty.as_mut().unwrap().kind = nir::NirTypeKind::Bool);
    reject(|g| g.array.as_mut().unwrap().owns_image = false);
    reject(|g| g.array.as_mut().unwrap().length = Some(5));
    reject(|g| g.array.as_mut().unwrap().address_initializer = None);
    reject(|g| {
        let Some(NirGlobalInit::Bytes { image, .. }) = &mut g.init else {
            panic!()
        };
        image.bytes.pop();
    });
    reject(|g| {
        let Some(NirGlobalInit::Bytes { image, .. }) = &mut g.init else {
            panic!()
        };
        let NirDataFragment::Address { offset, .. } = &mut image.fragments[0] else {
            panic!()
        };
        *offset = nir::ByteOffset::from(999u16);
    });
    reject(|g| {
        let Some(NirGlobalInit::Bytes { image, .. }) = &mut g.init else {
            panic!()
        };
        let NirDataFragment::Address { target, .. } = &mut image.fragments[0] else {
            panic!()
        };
        *target = nir::NirDataAddressTarget::Storage(nir::NirStorageId::Global(nir::SymbolId(999)));
    });
}

#[atari_test::case]
fn cli_reports_fixed_ranges_and_rejects_lossy_output() {
    for backend in ["classic", "mir6502"] {
        let run = |flag: &str| {
            Command::new(env!("CARGO_BIN_EXE_actionc-emit"))
                .args([
                    "--profile",
                    "modern",
                    "--backend",
                    backend,
                    flag,
                    "fixtures/nir/placed_arrays.act",
                ])
                .output()
                .unwrap()
        };
        let map = run("--emit-map");
        assert!(map.status.success());
        assert!(String::from_utf8_lossy(&map.stdout).contains("load-range $5000-$5003"));
        let xex = run("--emit-load");
        assert!(xex.status.success());
        assert_eq!(records(&xex.stdout)[1], (0x5000, &[1, 2, 0, 0x50][..]));
        let raw = run("--emit-code");
        assert!(!raw.status.success());
        assert!(String::from_utf8_lossy(&raw.stderr).contains("require XEX"));
    }
}

#[test]
fn raw_ast_generation_never_discards_const_or_placement() {
    for decl in [
        "CONST BYTE ARRAY a(2)=[1 2]",
        "BYTE ARRAY a(2) AT $5000=[1 2]",
    ] {
        let source = format!("{decl} PROC Main() RETURN");
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
        assert!(
            codegen::generate_profile_with_origin(&ast, 0x3000, CodegenProfile::Modern).is_err()
        );
        assert!(
            compile(
                &source,
                CompileOptions::for_mode(CompileMode::Compatibility)
            )
            .is_err()
        );
    }
}

#[test]
fn adding_a_disjoint_segment_preserves_the_primary_record_and_run_vector() {
    let sem = analyze("PROC Main() RETURN", TargetId::Atari6502).unwrap();
    let mut output =
        codegen::generate_semir_profile_with_origin(&sem, 0x3000, CodegenProfile::Modern).unwrap();
    let original = codegen::format_load_file(&output);
    output.additional.segments.push(codegen::LoadSegment {
        name: "example".into(),
        origin: 0x2000,
        bytes: vec![0xff, 0xff, 0, 0x42],
    });
    output.validate_load_ranges().unwrap();
    let extended = codegen::format_load_file(&output);
    let at = original.len() - 6;
    assert_eq!(extended.len(), output.load_file_len());
    assert_eq!(extended[..at], original[..at]);
    assert_eq!(
        extended[at..at + 8],
        [0, 0x20, 3, 0x20, 0xff, 0xff, 0, 0x42]
    );
    assert_eq!(extended[at + 8..], original[at..]);
    let reserved = codegen::SkippedRange {
        start: 0x2003,
        len: 1,
    };
    output.skipped_ranges.push(reserved);
    assert!(
        output
            .validate_load_ranges()
            .unwrap_err()
            .contains("reserved")
    );
}
