use std::path::{Path, PathBuf};

use actionc::compiler::{CompileMode, CompileOptions, compile_file};
use actionc::runtime::Runtime;

const MODES: [CompileMode; 3] = [
    CompileMode::Compatibility,
    CompileMode::Optimized,
    CompileMode::Mir6502,
];

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/listing/mads_sargs.act")
}

fn assert_payloads(listing: &str, expected: usize) {
    let lines = listing.lines().collect::<Vec<_>>();
    let mut found = 0;
    for (i, line) in lines.iter().enumerate() {
        if !line.starts_with("; SArgs descriptor") {
            continue;
        }
        found += 1;
        assert!(lines[i - 1].trim_start().starts_with("JSR.A "));
        assert!(lines[i + 1].trim_start().starts_with(".WORD param_"));
        assert!(lines[i + 1].ends_with("| parameter frame address"));
        assert!(lines[i + 2].trim_start().starts_with(".BYTE $"));
        assert_eq!(lines[i + 1].find(';'), lines[i + 2].find(';'), "{listing}");
        assert!(lines[i + 2].contains("| copy "));
        assert!(lines[i + 2].ends_with(" parameter bytes"));
        assert!(!lines[i + 2].contains("minus one"));
    }
    assert_eq!(found, expected, "{listing}");
}

fn assert_parameter(listing: &str, label: &str, directive: &str, name: &str) {
    let lines = listing.lines().collect::<Vec<_>>();
    let at = lines.iter().position(|line| *line == label).expect(label);
    assert!(
        lines[at + 1].trim_start().starts_with(directive),
        "{listing}"
    );
    assert!(lines[at + 1].ends_with(&format!(" {name}")), "{listing}");
}

#[test]
fn sargs_descriptors_and_parameter_storage_are_typed_and_named() {
    for mode in MODES {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            for origin in [0x3000, 0x41C7] {
                let compiled = compile_file(
                    fixture(),
                    &CompileOptions::for_mode(mode)
                        .with_runtime(runtime)
                        .with_origin(origin),
                )
                .unwrap();
                let listing = compiled.source_listing();
                assert_payloads(
                    &listing,
                    if mode == CompileMode::Compatibility {
                        3
                    } else {
                        2
                    },
                );
                assert!(listing.contains("; SArgs descriptor for parameters: first, word, last, extra"));
                assert!(listing.contains("; SArgs descriptor for parameters: tag, ptr, items"));
                assert_eq!(listing.matches("| copy 5 parameter bytes").count(), 2);
                if mode == CompileMode::Mir6502 {
                    for label in ["param_SumFrame_first", "param_SumFrame_word", "param_Indirect_ptr", "param_Indirect_items"] {
                        assert!(listing.lines().any(|l| l.starts_with(&format!("{label} = $00E"))), "{label}");
                    }
                    assert!(listing.lines().any(|l| l.trim_start().starts_with(".WORD param_SumFrame_first ")));
                    assert!(listing.lines().any(|l| l.trim_start().starts_with(".WORD param_Indirect_tag ")));
                } else {
                    assert_parameter(&listing, "param_SumFrame_first:", ".BYTE $00", "first");
                    assert_parameter(&listing, "param_SumFrame_word:", ".WORD $0000", "word");
                    assert_parameter(&listing, "param_Indirect_ptr:", ".WORD $0000", "ptr");
                    assert_parameter(&listing, "param_Indirect_items:", ".WORD $0000", "items");
                }
                if runtime == Runtime::Standalone {
                    let lines = listing.lines().collect::<Vec<_>>();
                    let at = lines
                        .iter()
                        .position(|line| line.trim_start().starts_with("DTA D'(c)1983ACS'"))
                        .expect("SArgs copyright must be readable screen-code data");
                    assert!(lines[at].ends_with("08 63 09 11 19 18 13 21 23 33"));
                    assert!(lines[at + 1].starts_with("loc_syslib_SArgs_"));
                    assert!(lines[at + 2].trim_start().starts_with("RTS "));
                } else {
                    assert!(!listing.contains("DTA D'(c)1983ACS'"));
                }
                if mode == CompileMode::Compatibility {
                    assert!(listing.contains("; SArgs descriptor for parameters: x, y, col"));
                    assert!(listing.contains("| copy 3 parameter bytes"));
                }
            }
        }
    }
}

#[test]
fn long_parameter_labels_keep_payload_comments_aligned_with_lf_and_crlf() {
    let temp = TestDir::new();
    let source = std::fs::read_to_string(fixture())
        .unwrap()
        .replace("\r\n", "\n")
        .replace("SumFrame", "SumWithALongRoutineName")
        .replace("first", "firstParameterWithALongName");
    for newline in ["\n", "\r\n"] {
        let path = temp.0.join("long-names.act");
        std::fs::write(&path, source.replace('\n', newline)).unwrap();
        for mode in MODES {
            let listing = compile_file(
                &path,
                &CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone),
            )
            .unwrap()
            .source_listing();
            assert_payloads(
                &listing,
                if mode == CompileMode::Compatibility {
                    3
                } else {
                    2
                },
            );
            assert!(listing.contains(
                "; SArgs descriptor for parameters: firstParameterWithALongName, word, last, extra"
            ));
        }
    }
}

#[test]
fn sargs_overrides_are_recognized_by_binding_instead_of_implementation_name() {
    let temp = TestDir::new();
    let source = std::fs::read_to_string(fixture()).unwrap();
    // This helper implements the SArgs descriptor ABI without a BREAK-key check.
    let helper = "PROC CopyFrame=*()\n\
        [$A085$A186$A284$18$68$8485$369$A8$68$8585$69$0$48$98$48$1A0\n\
         $84B1$8285$C8$84B1$8385$C8$84B1$A8$B9$A0$0$8291$88$F810$60]\n\
         SET $4EE=CopyFrame\n";
    let path = temp.0.join("overridden.act");
    std::fs::write(&path, format!("{helper}{source}")).unwrap();
    for mode in MODES {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let listing =
                compile_file(&path, &CompileOptions::for_mode(mode).with_runtime(runtime))
                    .unwrap()
                    .source_listing();
            assert_payloads(
                &listing,
                if mode == CompileMode::Compatibility {
                    3
                } else {
                    2
                },
            );
            assert!(
                listing
                    .lines()
                    .any(|line| line.trim_start().starts_with("JSR.A proc_CopyFrame "))
            );
            assert!(listing.contains("; SArgs descriptor for parameters: first, word, last, extra"));
            assert!(!listing.contains("DTA D'(c)1983ACS'"));
            // A custom implementation has no matched placement contract.
            assert_parameter(&listing, "param_SumFrame_first:", ".BYTE $00", "first");
        }
    }
}

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "actionc-sargs-test-{}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn generated_capture_keeps_inline_parameter_names_and_decodes_the_continuation() {
    let path = fixture().with_file_name("mads_generated_capture.act");
    for origin in [0x3000, 0x30fe, 0x41c7] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_origin(origin);
        let selected = compile_file(&path, &options).unwrap();
        assert!(!selected.warnings().is_empty(), "the linked Break still uses SYSLIB");
        let listing = selected.source_listing();
        assert_payloads(&listing, 0);
        assert_parameter(&listing, "param_Receive_a:", ".BYTE $00", "a");
        assert_parameter(&listing, "param_Receive_b:", ".WORD $0000", "b");
        assert_parameter(&listing, "param_Receive_d:", ".BYTE $00", "d");
        let mut lines = listing.lines();
        lines.find(|l| l.trim_start().starts_with("JSR.A proc_actionc_Capture_r")).unwrap();
        assert!(lines.next().unwrap().trim_start().starts_with("LDA #<(param_Receive_b)"));
        assert!(!listing.contains("proc_syslib_SArgs"));
        let generic = compile_file(&path, &options.with_initial_error_handler_exits(false)).unwrap();
        assert_payloads(&generic.source_listing(), 1);
        assert!(selected.object_bytes().len() < generic.object_bytes().len());
    }
}
