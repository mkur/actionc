use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use actionc::codegen::{
    CODE_ORIGIN, CodegenProfile, format_load_file, generate_profile_with_origin,
};
use actionc::compiler::{
    CompileErrorKind, CompileMode, CompileOptions, CompileWarning, CompilerPhase, DiagnosticSite,
    Runtime, compile_file,
};
use actionc::includes::load_program_with_expanded_source;
use actionc::mir6502::{self, Mir6502Config};
use actionc::nir;
use actionc::semantic::{analyze, ir};

static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let sequence = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("actionc-api-{}-{sequence}", std::process::id()));
        fs::create_dir_all(&path).expect("create compiler API test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hello_world() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join("hello-world.act")
}

#[atari_test::case]
fn executable_compilation_requires_a_root_entry_proc_in_all_modes_and_runtimes() {
    let temp = TestDir::new();
    write_source(
        &temp,
        "helper.act",
        "MODULE HELPER PUBLIC PROC Work() RETURN ENDMODULE",
    );
    for source in [
        "BYTE data=[3]",
        "BYTE FUNC Value() RETURN(3)",
        "MODULE LIB PUBLIC BYTE FUNC Value() RETURN(3) ENDMODULE",
        "MODULE LIB USE HELPER PUBLIC BYTE FUNC Value() RETURN(3) ENDMODULE",
        "MODULE LIB PUBLIC PROC External=$2000() ENDMODULE",
    ] {
        let path = write_source(&temp, "library.act", source);
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            for runtime in atari_test::runtimes!(Runtime) {
                let error = compile_file(&path, &CompileOptions::for_mode(mode).with_runtime(runtime))
                    .expect_err("a library cannot supply an executable entry");
                assert!(
                    error.diagnostics().iter().any(|diagnostic| {
                        diagnostic.phase == CompilerPhase::Codegen
                            && diagnostic.message.contains("root source has no executable PROC")
                    }),
                    "{source}/{mode:?}/{runtime:?}: {error}"
                );
            }
        }
    }
}

#[atari_test::case]
fn constant_zero_divisors_are_semantic_errors_in_every_mode_and_runtime() {
    let temp = TestDir::new();
    for expression in ["1/0", "1 MOD 0", "(1/0)+1", "(1 MOD 0)+1", "1/BYTE(256)"] {
        for body in [format!("q={expression}"), format!("FOR q=0 TO 1 STEP {expression} DO OD")] {
            let path = write_source(&temp, "zero.act", &format!("CARD q PROC Main() {body} RETURN"));
            for mode in [CompileMode::Compatibility, CompileMode::Optimized, CompileMode::Mir6502] {
                for runtime in atari_test::runtimes!(Runtime) {
                    let error = compile_file(&path, &CompileOptions::for_mode(mode).with_runtime(runtime))
                        .expect_err("constant zero must be diagnosed without a host panic");
                    assert!(error.diagnostics().iter().any(|diagnostic| {
                        diagnostic.phase == CompilerPhase::Semantic
                            && diagnostic.message.contains("by zero")
                    }), "{body}/{mode:?}/{runtime:?}: {error}");
                }
            }
        }
    }
}

#[atari_test::case]
fn converted_zero_is_diagnosed_in_compounds_constants_and_returns() {
    let temp = TestDir::new();
    for source in [
        "CARD q PROC Main() q==/BYTE(256) RETURN",
        "CARD q PROC Main() q==MOD BYTE(256) RETURN",
        "CONST CARD q=1/BYTE(256) PROC Main() RETURN",
        "CARD ARRAY q(1/BYTE(256)) PROC Main() RETURN",
        "CARD q=1/BYTE(256) PROC Main() RETURN",
        "CARD FUNC Divide() RETURN (1/BYTE(256)) PROC Main() CARD q q=Divide() RETURN",
    ] {
        let path = write_source(&temp,"converted-zero.act",source);
        for mode in [CompileMode::Compatibility,CompileMode::Optimized,CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let error=compile_file(&path,&CompileOptions::for_mode(mode).with_runtime(runtime)).unwrap_err();
                assert!(error.diagnostics().iter().any(|d|d.phase==CompilerPhase::Semantic && d.message.contains("by zero")),"{source}/{mode:?}/{runtime:?}: {error}");
            }
        }
    }
}

#[atari_test::case]
fn legacy_math_overrides_cannot_change_modern_operator_semantics() {
    let temp=TestDir::new();
    for (slot,operator) in [("$4EA","/"),("$4EC","MOD")] {
        for ty in ["INT","CARD"] {
            let path=write_source(&temp,"override.act",&format!("SET {slot}=$A090 {ty} a=$6E0,b=$6E2,q=$600 PROC Main() q=a {operator} b RETURN"));
            for mode in [CompileMode::Compatibility,CompileMode::Optimized,CompileMode::Mir6502] {
                for runtime in atari_test::runtimes!(Runtime) {
                    let error=compile_file(&path,&CompileOptions::for_mode(mode).with_runtime(runtime)).unwrap_err();
                    assert!(error.diagnostics().iter().any(|d|d.message.contains("override")),"{slot}/{ty}/{mode:?}/{runtime:?}: {error}");
                }
            }
        }
    }
}

fn write_source(temp: &TestDir, name: &str, source: &str) -> PathBuf {
    let path = temp.path().join(name);
    fs::write(&path, source).expect("write Action source");
    path
}

fn cartridge_baseline_object(path: &Path, mode: CompileMode) -> Vec<u8> {
    let loaded = load_program_with_expanded_source(path).expect("load baseline program");
    let model = analyze(&loaded.program).expect("analyze baseline program");
    let output = match mode {
        CompileMode::Compatibility => {
            generate_profile_with_origin(&loaded.program, CODE_ORIGIN, CodegenProfile::Compat)
                .expect("compile compatibility baseline")
        }
        CompileMode::Optimized => {
            generate_profile_with_origin(&loaded.program, CODE_ORIGIN, CodegenProfile::Modern)
                .expect("compile optimized baseline")
        }
        CompileMode::Mir6502 => {
            let semir = ir::lower_program(&loaded.program, &model);
            let lowered = nir::lower_program(&semir);
            let optimized = nir::optimize_program(&lowered).expect("optimize NIR baseline");
            mir6502::generate_output_with_config(
                &optimized,
                CODE_ORIGIN,
                &Mir6502Config::optimized(),
            )
            .expect("compile MIR6502 baseline")
        }
    };
    format_load_file(&output)
}

#[atari_test::case]
fn compiler_options_default_to_standalone() {
    let source = hello_world();
    for options in [
        CompileOptions::default(),
        CompileOptions::for_mode(CompileMode::Compatibility),
        CompileOptions::for_mode(CompileMode::Optimized),
        CompileOptions::for_mode(CompileMode::Mir6502),
    ] {
        assert_eq!(options.runtime(), Runtime::Standalone);
        let implicit = compile_file(&source, &options).unwrap();
        let explicit = compile_file(&source, &options.with_runtime(Runtime::Standalone)).unwrap();
        assert_eq!(implicit.runtime(), Runtime::Standalone);
        assert_eq!(implicit, explicit);
    }
}

#[test]
fn compatibility_api_matches_the_existing_classic_pipeline() {
    let source = hello_world();
    let compiled = compile_file(
        &source,
        &CompileOptions::for_mode(CompileMode::Compatibility).with_runtime(Runtime::ActionCart),
    )
    .expect("compile through reusable API");

    let loaded = load_program_with_expanded_source(&source).expect("load baseline program");
    let baseline = generate_profile_with_origin(&loaded.program, 0x3000, CodegenProfile::Compat)
        .expect("compile through existing classic pipeline");

    assert_eq!(compiled.object_bytes(), format_load_file(&baseline));
    assert_eq!(compiled.origin(), baseline.origin);
    assert_eq!(compiled.run_address(), baseline.run_address);
}

#[atari_test::case]
fn embedded_record_arrays_are_modern_only_in_both_backends_and_runtimes() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "embedded-record-array.act",
        "TYPE Buffer=[INT ARRAY values(100)] Buffer data=[1 2 3],copy \
         INT POINTER p=data.values PROC Main() copy=data copy.values(99)=p(1) RETURN",
    );
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            let result = compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            );
            if mode != CompileMode::Compatibility {
                result.unwrap_or_else(|error| panic!("{mode:?}/{runtime:?}: {error}"));
                continue;
            }
            let error = result.unwrap_err();
            assert!(error.diagnostics().iter().all(|diagnostic| {
                diagnostic.phase == CompilerPhase::Semantic
            }));
            assert!(error.diagnostics().iter().any(|diagnostic| {
                diagnostic.message.contains("record fields must be fundamental variables")
            }));
        }
    }
}

#[atari_test::case]
fn comparison_values_have_a_semantic_profile_gate() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "comparison-value.act",
        "INT x=$0600 BYTE y=$0602,result=$0603 PROC Main() result=(x<y) RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let error = compile_file(
            &source,
            &CompileOptions::for_mode(CompileMode::Compatibility).with_runtime(runtime),
        )
        .unwrap_err();
        assert!(
            error
                .diagnostics()
                .iter()
                .all(|diagnostic| diagnostic.phase == CompilerPhase::Semantic)
        );
        assert!(
            error
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.message
                    == "comparison values require the modern profile")
        );
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|error| panic!("{mode:?}/{runtime:?}: {error}"));
        }
    }
}

#[test]
fn compile_options_preserve_project_root_and_ordered_module_paths() {
    let options = CompileOptions::default()
        .with_project_root("project")
        .with_module_path("first")
        .with_module_path("second");

    assert_eq!(options.project_root(), Some(Path::new("project")));
    assert_eq!(
        options.module_paths(),
        [PathBuf::from("first"), PathBuf::from("second")]
    );
}

#[test]
fn compiled_program_formats_a_mads_compatible_source_listing() {
    let compiled = compile_file(
        hello_world(),
        &CompileOptions::for_mode(CompileMode::Compatibility),
    )
    .expect("compile source listing input");

    let listing = compiled.source_listing();
    assert!(listing.contains("; ===== PROC Main"));
    assert!(listing.contains("JSR.A proc_resident_PrintE"));
    assert!(listing.contains("| PrintE(\"Hello, world!\")"));
    assert!(listing.contains("ORG $02E2\n        DTA A(proc_Main)"));
}

#[atari_test::case]
fn mir6502_listing_uses_real_routine_and_machine_source_locations() {
    let temp = TestDir::new();
    let source = concat!(
        "; source locations must not fall back to this first line\n",
        "BYTE out=$0600\n",
        "PROC Helper()\n",
        " [ $EA ]\n",
        "RETURN\n",
        "PROC Main()\n",
        " Helper()\n",
        " ASM\n",
        "  lda #7\n",
        "  sta out\n",
        " ENDASM\n",
        "RETURN\n",
    );
    for newline in ["\n", "\r\n"] {
        let path = write_source(&temp, "mir-locations.act", &source.replace('\n', newline));
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = compile_file(
                &path,
                &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
            )
            .unwrap();
            let listing = compiled.source_listing();
            for expected in [
                "; 3:1 routine Helper | PROC Helper()",
                "; 4:2 machine ",
                "; 6:1 routine Main | PROC Main()",
                "; 8:2 machine ",
            ] {
                assert!(
                    listing.contains(expected),
                    "{runtime:?}/{newline:?}: missing {expected}\n{listing}"
                );
            }
            assert!(!listing.contains("; 1:1 "), "{listing}");
        }
    }
}

#[atari_test::case]
fn linked_runtime_listing_does_not_borrow_application_source_lines() {
    let temp = TestDir::new();
    let source = concat!(
        "CARD value=[1234]\n",
        "PROC Main()\n",
        " Graphics(0)\n",
        " PrintCE(value)\n",
        "RETURN\n",
    );
    for newline in ["\n", "\r\n"] {
        let path = write_source(
            &temp,
            "runtime-locations.act",
            &source.replace('\n', newline),
        );
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            let compiled = compile_file(
                &path,
                &CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone),
            )
            .unwrap();
            let listing = compiled.source_listing();
            assert!(
                listing
                    .to_ascii_lowercase()
                    .contains("global_resident_dev_s"),
                "fixture must link runtime storage: {listing}"
            );
            assert!(
                !listing.lines().any(|line| {
                    line.strip_prefix("; ").is_some_and(|comment| {
                        comment.starts_with(|c: char| c.is_ascii_digit())
                            && (comment.contains("M_ACTION_RUNTIME_")
                                || comment.contains("ACTION.RUNTIME."))
                    })
                }),
                "{mode:?}/{newline:?}: runtime borrowed application source locations\n{listing}"
            );
            assert!(listing.contains("proc_Main:"));
        }
    }
}

#[atari_test::case]
fn classic_listing_renders_arithmetic_helpers_as_code() {
    let temp = TestDir::new();
    for (types, names) in [
        ("INT", ["DivI", "RemI"].as_slice()),
        ("CARD", ["DivU16", "RemU16"].as_slice()),
        ("LONGINT", ["Div32", "Mod32"].as_slice()),
        ("LONGCARD", ["UDiv32", "UMod32"].as_slice()),
    ] {
        let path = write_source(
            &temp,
            "arithmetic-listing.act",
            &format!(
                "{types} a=$0600,b=$0604,q=$0608,r=$060C\nPROC Main()\n q=a/b\n r=a MOD b\nRETURN\n"
            ),
        );
        for mode in [CompileMode::Compatibility, CompileMode::Optimized] {
            if types.starts_with("LONG") && mode == CompileMode::Compatibility {
                continue;
            }
            for runtime in atari_test::runtimes!(Runtime) {
                let compiled =
                    compile_file(&path, &CompileOptions::for_mode(mode).with_runtime(runtime))
                        .unwrap();
                let listing = compiled.source_listing();
                for name in names {
                    let label = format!("proc_actionc_{name}:");
                    let helper = listing
                        .split_once(&label)
                        .unwrap_or_else(|| {
                            panic!("{types}/{mode:?}/{runtime:?}: missing {label}\n{listing}")
                        })
                        .1;
                    let body = helper.split("; =====").next().unwrap();
                    assert!(body.contains("RTS"), "{body}");
                    assert!(
                        !body.contains(".BYTE"),
                        "{types}/{mode:?}/{runtime:?}: helper is data\n{body}"
                    );
                    assert!(
                        !body.lines().any(|line| line.starts_with("; 1:1 ")),
                        "{body}"
                    );
                }
            }
        }
    }
}

#[atari_test::case]
fn classic_listing_keeps_tail_calls_and_bare_returns_on_their_source_lines() {
    let temp = TestDir::new();
    let source = concat!(
        "BYTE out=$0600\n",
        "PROC Plot(BYTE a,b,c)\n",
        " out=c\n",
        "RETURN\n",
        "PROC Mirror(BYTE n,c)\n",
        " Plot(n,n,c)\n",
        " Plot(n,191-n,c)\n",
        "RETURN\n",
        "PROC Pause(CARD n)\n",
        " CARD i\n",
        " FOR i=0 TO n*2 DO OD\n",
        "RETURN\n",
        "PROC Implicit(BYTE c)\n",
        " Plot(1,2,c)\n",
        "PROC Main()\n",
        " Mirror(9,6)\n",
        " Pause(1)\n",
        " Implicit(9)\n",
        "RETURN\n",
    );
    for newline in ["\n", "\r\n"] {
        let source = source.replace('\n', newline);
        let path = write_source(&temp, "tail-listing.act", &source);
        for mode in [CompileMode::Compatibility, CompileMode::Optimized] {
            for runtime in atari_test::runtimes!(Runtime) {
                let compiled = compile_file(
                    &path,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap();
                let listing = compiled.source_listing();
                for expected in [
                    "; 7:2 statement call | Plot(n,191-n,c)",
                    "; 12:1 statement return | RETURN",
                    "; 14:2 statement call | Plot(1,2,c)",
                ] {
                    assert!(
                        listing.contains(expected),
                        "{mode:?}/{runtime:?}/{newline:?} missing {expected}:\n{listing}"
                    );
                }
                for name in ["Mirror", "Pause"] {
                    assert_eq!(
                        listing.matches(&format!("routine {name} |")).count(),
                        1,
                        "{mode:?}/{runtime:?}/{newline:?}: duplicated routine header for {name}"
                    );
                }
            }
        }
    }
}

#[test]
fn all_public_modes_match_the_existing_pipelines() {
    let source = hello_world();
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let options = CompileOptions::for_mode(mode).with_runtime(Runtime::ActionCart);
        let compiled = compile_file(&source, &options)
            .unwrap_or_else(|error| panic!("compile {mode:?} through reusable API: {error}"));

        assert_eq!(
            compiled.object_bytes(),
            cartridge_baseline_object(&source, mode)
        );
    }
}

#[test]
fn compatibility_api_honors_an_explicit_nondefault_origin() {
    let compiled = compile_file(
        hello_world(),
        &CompileOptions::for_mode(CompileMode::Compatibility).with_origin(0x3a00),
    )
    .expect("compile at an explicit origin");

    assert_eq!(compiled.origin(), 0x3a00);
    assert_eq!(&compiled.object_bytes()[2..4], &0x3a00u16.to_le_bytes());
}

#[atari_test::case]
fn standalone_sys_warning_is_structured_and_backend_independent() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "sys-warning.act",
        "MODULE APP\n\
         USE SYS\n\
         BYTE ARRAY buffer(1)\n\
         PROC Main() SYS.Zero(buffer,1) PrintE(\"Ready\") RETURN\n\
         ENDMODULE\n",
    );
    let expected = [CompileWarning::StandaloneGplRuntime {
        sys_routines: vec!["SYS.PrintE".to_string(), "SYS.Zero".to_string()],
        helpers: Vec::new(),
    }];

    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let compiled = compile_file(
            &source,
            &CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone),
        )
        .unwrap_or_else(|error| panic!("compile standalone SYS warning in {mode:?}: {error}"));
        assert_eq!(compiled.warnings(), expected, "{mode:?}");
    }

    if !atari_test::standalone_only!() {
        let cart = compile_file(
            &source,
            &CompileOptions::for_mode(CompileMode::Optimized).with_runtime(Runtime::ActionCart),
        )
        .expect("compile cart SYS program");
        assert!(cart.warnings().is_empty());
    }

    let helper_only = write_source(
        &temp,
        "helper-only.act",
        "CARD left,right,value\n\
         PROC Main() left=300 right=300 value=left*right RETURN\n",
    );
    let helper_only = compile_file(
        &helper_only,
        &CompileOptions::for_mode(CompileMode::Optimized).with_runtime(Runtime::Standalone),
    )
    .expect("compile helper-only standalone program");
    assert_eq!(
        helper_only.warnings(),
        [CompileWarning::StandaloneGplRuntime {
            sys_routines: Vec::new(),
            helpers: vec!["MultI".to_string()],
        }]
    );
}

#[atari_test::case]
fn standalone_arithmetic_fault_records_the_error_runtime_dependency() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "error-dependency.act",
        "CARD a,b,q PROC Main() q=a/b RETURN",
    );
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let standalone = compile_file(
            &source,
            &CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone),
        )
        .unwrap();
        assert_eq!(
            standalone.warnings(),
            &[CompileWarning::StandaloneGplRuntime {
                sys_routines: Vec::new(),
                helpers: vec!["Error".to_string()],
            }],
            "{mode:?}"
        );
        if !atari_test::standalone_only!() {
            let cart = compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(Runtime::ActionCart),
            )
            .unwrap();
            assert!(cart.warnings().is_empty(), "{mode:?}");
        }
    }
}

#[atari_test::case]
fn wait_for_key_calls_the_original_entry_at_the_reserved_origin() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "wait.act",
        "ORG $4000\nBYTE ARRAY data(32)\nPROC Start()\n  data(0)=1\nRETURN\n",
    );
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            let options = CompileOptions::for_mode(mode).with_runtime(runtime);
            let normal = compile_file(&source, &options.clone().with_origin(0x4011)).unwrap();
            let waiting = compile_file(&source, &options.with_wait_for_key(true)).unwrap();
            assert_eq!(waiting.origin(), 0x4000);
            assert_eq!(waiting.run_address(), 0x4000);
            let bytes = waiting.object_bytes();
            assert_eq!(bytes.len(), normal.object_bytes().len() + 17);
            assert_eq!(bytes[6], 0x20); // JSR
            assert_eq!(&bytes[7..9], &normal.run_address().to_le_bytes());
            assert_eq!(
                &bytes[6 + 17..bytes.len() - 6],
                &normal.object_bytes()[6..normal.object_bytes().len() - 6],
                "{mode:?} {runtime:?}"
            );
            assert_eq!(&bytes[bytes.len() - 2..], &0x4000u16.to_le_bytes());
        }
    }
}

#[atari_test::case]
fn classic_split_set_origin_reserves_the_launcher_across_a_page_boundary() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "split.act",
        "SET $E=$E6\nSET $F=0\nBYTE scratch\n\
         SET $E=$FA\nSET $F=$40\nSET $491=$FA\nSET $492=$40\n\
         CARD score=[950]\nPROC Main()\n  scratch=3\n  PrintCE(score)\nRETURN\n",
    );
    for mode in [CompileMode::Compatibility, CompileMode::Optimized] {
        for runtime in atari_test::runtimes!(Runtime) {
            let options = CompileOptions::for_mode(mode)
                .with_runtime(runtime)
                .with_wait_for_key(true);
            let waiting = compile_file(&source, &options).unwrap();
            assert_eq!(waiting.origin(), 0x40FA);
            assert_eq!(waiting.run_address(), 0x40FA);
            // The launcher crosses into page $41, followed by score and then Main.
            let bytes = waiting.object_bytes();
            assert_eq!(&bytes[6 + 17..6 + 19], &950u16.to_le_bytes());
            assert_eq!(&bytes[7..9], &0x410Du16.to_le_bytes());
            assert!(waiting.source_listing().contains("global_scratch = $00E6"));
        }
    }
}

#[atari_test::case]
fn origin_precedence_is_consistent_in_all_modes() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "origin.act",
        "CONST CARD BASE=$A000\n\
         ORG BASE\n\
         BYTE value\n\
         PROC Main()\nvalue=1\nRETURN\n",
    );

    for runtime in atari_test::runtimes!(Runtime) {
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            let implicit = compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|error| {
                panic!("compile implicit ORG with {mode:?}/{runtime:?}: {error}")
            });
            assert_eq!(implicit.origin(), 0xA000);

            let explicit = compile_file(
                &source,
                &CompileOptions::for_mode(mode)
                    .with_runtime(runtime)
                    .with_origin(CODE_ORIGIN),
            )
            .unwrap_or_else(|error| {
                panic!("compile explicit origin with {mode:?}/{runtime:?}: {error}")
            });
            assert_eq!(explicit.origin(), CODE_ORIGIN);
        }
    }
}

#[test]
fn origin_after_declarations_preserves_ordinary_org_names() {
    let temp = TestDir::new();
    let placed = write_source(
        &temp,
        "placed.act",
        "BYTE key,out\nORG $4000\nPROC Main() out=key RETURN",
    );
    let names = write_source(
        &temp,
        "names.act",
        "TYPE Org=[BYTE field]\nPROC Main()\nOrg item\nitem.field=1 RETURN",
    );
    let calls = write_source(
        &temp,
        "calls.act",
        "TYPE Item=[BYTE Org] Item obj\nPROC Org() obj.Org=1 RETURN\nPROC Main()\nOrg\n() RETURN",
    );
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let options = CompileOptions::for_mode(mode);
        let output = compile_file(&placed, &options).unwrap();
        assert_eq!(output.origin(), 0x4000);
        assert_eq!(&output.object_bytes()[..4], &[0xff, 0xff, 0, 0x40]);
        for path in [&names, &calls] {
            let output = compile_file(path, &options).unwrap();
            assert_eq!(output.origin(), CODE_ORIGIN);
        }
    }
}

#[test]
fn origin_misplacement_and_malformed_calls_cannot_reach_codegen() {
    let temp = TestDir::new();
    for (text, expected) in [
        (
            "BYTE key,out ORG $4000\nPROC Main() out=key RETURN",
            "ORG must start",
        ),
        ("Foo $4000\nPROC Main() RETURN", "invalid call statement"),
        ("PROC Main()\nFoo $4000\nRETURN", "invalid call statement"),
    ] {
        let path = write_source(&temp, "bad.act", text);
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            let err = compile_file(&path, &CompileOptions::for_mode(mode)).unwrap_err();
            assert!(
                err.diagnostics()
                    .iter()
                    .any(|d| d.message.contains(expected)),
                "{err}"
            );
        }
    }

    write_source(&temp, "fragment.inc", "ORG $4000\n");
    let path = write_source(
        &temp,
        "root.act",
        "INCLUDE \"fragment.inc\"\nPROC Main() RETURN",
    );
    let err = compile_file(&path, &CompileOptions::default()).unwrap_err();
    assert!(
        err.to_string()
            .contains("included fragment cannot declare ORG"),
        "{err}"
    );
}

#[test]
fn org_rejects_runtime_dependent_addresses() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "invalid-org.act",
        "CARD address\nORG address\nPROC Main() RETURN\n",
    );

    let error = compile_file(&source, &CompileOptions::default()).unwrap_err();
    assert_eq!(error.diagnostics()[0].phase, CompilerPhase::Semantic);
    assert!(error.diagnostics().iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("ORG address must be a compile-time")
    }));
}

#[test]
fn source_annotations_fill_defaults_but_do_not_override_an_explicit_mode() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "annotated.act",
        ";@actionc backend classic\nPROC Main() PrintE(\"classic\") RETURN\n",
    );
    let implicit = compile_file(&source, &CompileOptions::default()).unwrap();
    let classic = compile_file(&source, &CompileOptions::for_mode(CompileMode::Optimized)).unwrap();
    let mir = compile_file(&source, &CompileOptions::for_mode(CompileMode::Mir6502)).unwrap();
    assert_eq!(implicit, classic);
    assert_ne!(implicit.object_bytes(), mir.object_bytes());
}

#[test]
fn nir_preflight_failure_is_returned_as_a_source_diagnostic() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "retarget.act",
        "PROC A() RETURN PROC T() PROC Main() T=A T() RETURN",
    );

    let error = compile_file(&source, &CompileOptions::for_mode(CompileMode::Mir6502)).unwrap_err();

    assert_eq!(error.kind(), CompileErrorKind::Compilation);
    assert_eq!(error.diagnostics()[0].phase, CompilerPhase::Nir);
    assert!(
        error.diagnostics()[0]
            .message
            .contains("legacy routine-name retargeting")
    );
    assert!(matches!(
        &error.diagnostics()[0].site,
        DiagnosticSite::Source { origin, .. }
            if origin.host_path() == Some(source.as_path())
    ));
}

#[atari_test::case]
fn native_real_core_arithmetic_compiles_with_both_backends_and_runtimes() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "native-real.act",
        "REAL value PROC Main() value=1.25+2 RETURN",
    );

    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|error| panic!("compile native REAL for {mode:?}/{runtime}: {error}"));
            assert_eq!(compiled.runtime(), runtime);
            assert!(
                compiled
                    .object_bytes()
                    .windows(3)
                    .any(|bytes| bytes == [0x20, 0x66, 0xDA]),
                "expected FADD call for {mode:?}/{runtime}"
            );
            let listing = compiled.source_listing();
            assert!(listing.contains("ATARI_FPP_FADD"));
            assert!(listing.contains("Atari OS ROM"));
        }
    }

    let compatibility = compile_file(
        &source,
        &CompileOptions::for_mode(CompileMode::Compatibility),
    )
    .unwrap_err();
    assert_eq!(
        compatibility.diagnostics()[0].phase,
        CompilerPhase::Semantic
    );
    assert!(
        compatibility
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("unknown type `REAL`"))
    );
}

#[test]
fn optimized_classic_folds_integer_real_constants_and_negates_without_fpp() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "native-real-compact.act",
        r#"
            REAL byte_value, char_value, card_value, int_value, negated

            PROC Main()
              byte_value=BYTE(200)
              char_value=CHAR('A)
              card_value=CARD(65535)
              int_value=INT(-123)
              negated=-byte_value
            RETURN
        "#,
    );

    let compiled = compile_file(&source, &CompileOptions::for_mode(CompileMode::Optimized))
        .expect("compile compact classic native REAL operations");
    let object = compiled.object_bytes();

    assert!(
        !object.windows(3).any(|bytes| bytes == [0x20, 0xAA, 0xD9]),
        "constant integer promotions must not call Atari FPP IFP"
    );
    assert!(
        !object.windows(3).any(|bytes| bytes == [0x20, 0x60, 0xDA]),
        "native REAL negation must not call Atari FPP FSUB"
    );
    assert!(
        object.windows(2).any(|bytes| bytes == [0x49, 0x80]),
        "native REAL negation should toggle the packed sign bit"
    );
}

#[test]
fn optimized_classic_pools_real_literals_and_uses_compact_copy_loops() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "native-real-copy-pool.act",
        r#"
            REAL first, second, copied
            REAL POINTER destination

            PROC StoreFirst()
              first=1.23456789
              copied=first
              destination=@second
              destination^=copied
            RETURN

            PROC Main()
              second=1.23456789
              StoreFirst()
            RETURN
        "#,
    );

    let compiled = compile_file(&source, &CompileOptions::for_mode(CompileMode::Optimized))
        .expect("compile pooled classic native REAL literals");
    let object = compiled.object_bytes();
    let literal = [0x40, 0x01, 0x23, 0x45, 0x67, 0x89];

    assert_eq!(
        object
            .windows(literal.len())
            .filter(|bytes| *bytes == literal)
            .count(),
        1,
        "identical executable REAL literals should share one pool entry"
    );
    assert!(
        object.windows(11).any(|bytes| {
            bytes[0] == 0xA2
                && bytes[1] == 5
                && bytes[2] == 0xBD
                && bytes[5] == 0x9D
                && bytes[8] == 0xCA
                && bytes[9] == 0x10
        }),
        "direct REAL copies should use an X-indexed descending loop"
    );
    assert!(
        object.windows(11).any(|bytes| {
            bytes[0] == 0xA0
                && bytes[1] == 0
                && bytes[2] == 0xB9
                && bytes[5] == 0x48
                && bytes[6] == 0xC8
                && bytes[7] == 0xC0
                && bytes[8] == 6
                && bytes[9] == 0xD0
        }),
        "an indirect REAL copy should use a compact staged load loop"
    );
    assert!(
        object.windows(8).any(|bytes| {
            bytes[0] == 0xA0
                && bytes[1] == 5
                && bytes[2] == 0x68
                && bytes[3] == 0x91
                && bytes[5] == 0x88
                && bytes[6] == 0x10
        }),
        "an indirect REAL copy should use a compact staged store loop"
    );
}

#[test]
fn optimized_classic_stages_cast_wrapped_call_arguments() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "cast-wrapped-call-arguments.act",
        r#"
            INT left, right
            CARD input

            PROC Capture(CARD first BYTE second)
            RETURN

            PROC Consume(INT value)
            RETURN

            PROC Main()
              Capture(left+right,BYTE(left-right))
              Consume(input-700)
            RETURN
        "#,
    );

    compile_file(&source, &CompileOptions::for_mode(CompileMode::Optimized))
        .expect("compile cast-wrapped computed call arguments");
}

#[test]
fn every_native_real_fpp_call_restores_binary_decimal_mode() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "native-real-fpp-decimal.act",
        r#"
            REAL left, right, result
            INT integer

            PROC Main()
              left=integer
              integer=INT(left)
              result=left+right
              result=left-right
              result=left*right
              result=left/right
            RETURN
        "#,
    );

    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        let compiled = compile_file(&source, &CompileOptions::for_mode(mode))
            .unwrap_or_else(|error| panic!("compile native REAL FPP calls for {mode:?}: {error}"));
        for address in [0xD9AAu16, 0xD9D2, 0xDA66, 0xDA60, 0xDADB, 0xDB28] {
            let [lo, hi] = address.to_le_bytes();
            assert!(
                compiled
                    .object_bytes()
                    .windows(4)
                    .any(|bytes| bytes == [0x20, lo, hi, 0xD8]),
                "expected JSR ${address:04X}; CLD for {mode:?}"
            );
        }
    }
}

#[atari_test::case]
fn loop_conditions_accept_all_original_binary_operators_in_all_pipelines() {
    let temp = TestDir::new();
    let mut source = String::from(
        "CONST BYTE UNDERFLOW=$FF\n\
         BYTE left,right\n\
         CARD wide\n\
         PROC Main()\n\
           left=2 right=1 wide=1\n",
    );

    for op in [
        "+", "-", "*", "/", " MOD ", " LSH ", " RSH ", "&", "%", "!", "=", "#", "<", "<=", ">",
        ">=",
    ] {
        source.push_str(&format!(
            "  WHILE left{op}right DO EXIT OD\n  DO UNTIL left{op}right OD\n"
        ));
    }

    source.push_str("  WHILE left#UNDERFLOW DO EXIT OD\n  DO UNTIL left#UNDERFLOW OD\n");
    for op in ["=", "#", "<", "<=", ">", ">="] {
        source.push_str(&format!(
            "  WHILE left{op}wide DO EXIT OD\n\
               WHILE wide{op}left DO EXIT OD\n\
               DO UNTIL left{op}wide OD\n\
               DO UNTIL wide{op}left OD\n"
        ));
    }
    source.push_str("RETURN\n");
    let source = write_source(&temp, "loop-operators.act", &source);

    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|error| {
                panic!("compile loop operators for {mode:?}/{runtime}: {error}")
            });
        }
    }
}

#[atari_test::case]
fn standalone_runtime_linking_preserves_the_last_application_proc_as_runad() {
    let temp = TestDir::new();
    let source = write_source(
        &temp,
        "last-proc-entry.act",
        "BYTE result=$0600\n\
         PROC Main() result=1 RETURN\n\
         PROC KeepFourth(BYTE first,second,third,fourth) result=fourth RETURN\n\
         PROC Start() KeepFourth(1,2,3,4) RETURN\n\
         BYTE FUNC Helper() RETURN(0)\n",
    );

    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let compiled = compile_file(
            &source,
            &CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone),
        )
        .unwrap_or_else(|error| panic!("compile last-PROC standalone {mode:?}: {error}"));
        let listing = compiled.source_listing();
        let start_header = listing
            .lines()
            .find(|line| line.contains("PROC Start $") && line.contains("..$"))
            .unwrap_or_else(|| panic!("missing Start listing header for {mode:?}:\n{listing}"));
        let start_entry_hex = start_header
            .split(" entry $")
            .nth(1)
            .and_then(|tail| tail.split_whitespace().next())
            .or_else(|| {
                start_header
                    .split("PROC Start $")
                    .nth(1)
                    .and_then(|tail| tail.split("..$").next())
            })
            .expect("find Start entry address");
        let start_entry =
            u16::from_str_radix(start_entry_hex, 16).expect("parse Start entry address");

        assert_eq!(compiled.run_address(), start_entry, "{mode:?}");
        assert_eq!(
            listing.contains("proc_syslib_SArgs:"),
            mode == CompileMode::Compatibility,
            "{mode:?}: {listing}"
        );
        assert!(
            listing.contains("ORG $02E2\n        DTA A(proc_Start)"),
            "{mode:?}: {listing}"
        );
    }
}

#[test]
fn historical_toolkit_real_source_remains_a_record_in_modern_backends() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/toolkit/modern/REAL.ACT");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        compile_file(&source, &CompileOptions::for_mode(mode))
            .unwrap_or_else(|error| panic!("compile Toolkit REAL.ACT with {mode:?}: {error}"));
    }
}

#[test]
fn include_diagnostics_keep_the_included_path() {
    let temp = TestDir::new();
    let source_dir = temp.path().join("source tree");
    fs::create_dir_all(&source_dir).expect("create spaced source directory");
    let source = source_dir.join("main.act");
    let included = source_dir.join("library.act");
    fs::write(&source, "INCLUDE \"library.act\"\nPROC Main() RETURN\n")
        .expect("write including source");
    fs::write(&included, "PROC Broken()\n  missing_symbol=1\nRETURN\n")
        .expect("write broken include");

    let error = compile_file(&source, &CompileOptions::default()).unwrap_err();

    assert_eq!(error.diagnostics()[0].phase, CompilerPhase::Semantic);
    assert!(matches!(
        &error.diagnostics()[0].site,
        DiagnosticSite::Source { origin, .. }
            if origin.host_path() == Some(included.as_path())
    ));
}

#[atari_test::case]
fn repeated_and_concurrent_compilations_are_independent() {
    let source = hello_world();
    let compile = |mode| {
        compile_file(&source, &CompileOptions::for_mode(mode))
            .unwrap_or_else(|error| panic!("compile {mode:?}: {error}"))
    };
    let serial = [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ]
    .map(|mode| {
        let expected = compile(mode);
        assert_eq!(compile(mode), expected, "repeated {mode:?}");
        (mode, expected)
    });

    let start = std::sync::Barrier::new(serial.len());
    std::thread::scope(|scope| {
        let start = &start;
        for (mode, expected) in serial {
            scope.spawn(move || {
                start.wait();
                assert_eq!(compile(mode), expected, "concurrent {mode:?}");
            });
        }
    });
}

#[test]
fn invalid_source_returns_diagnostics_without_creating_outputs() {
    let temp = TestDir::new();
    let source = temp.path().join("broken.act");
    fs::write(&source, "PROC Main( RETURN").expect("write invalid source");

    let error = compile_file(&source, &CompileOptions::default()).unwrap_err();

    assert_eq!(error.kind(), CompileErrorKind::Compilation);
    assert_eq!(error.diagnostics()[0].phase, CompilerPhase::Frontend);
    assert!(error.diagnostics()[0].message.contains("expected"));
    assert!(matches!(
        &error.diagnostics()[0].site,
        DiagnosticSite::Source { origin, .. }
            if origin.host_path() == Some(source.as_path())
    ));
    assert_eq!(
        fs::read_dir(temp.path()).unwrap().count(),
        1,
        "the compiler API wrote an output file"
    );
}

#[atari_test::case]
fn case_layout_preserves_executable_bytes() {
    let temp = TestDir::new();
    let expanded = "BYTE key,out
PROC Main()
  CASE key OF
  WHEN 1,2 TO 4 IF key THEN
    out=CASE key OF
    WHEN 1 THEN
      7
    ELSE
      3
    ESAC
  ELSE
    out=9
  ESAC
RETURN";
    let compact = expanded.split_whitespace().collect::<Vec<_>>().join(" ");
    let wrapped = compact.replace(' ', "\r\n");
    let path = write_source(&temp, "expanded.act", expanded);
    let joined = write_source(&temp, "joined.act", &compact);
    let split = write_source(&temp, "wrapped.act", &wrapped);
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            let options = CompileOptions::for_mode(mode)
                .with_runtime(runtime)
                .with_origin(0x4000);
            let expected = compile_file(&path, &options).unwrap();
            for layout in [&joined, &split] {
                let actual = compile_file(layout, &options).unwrap();
                assert_eq!(
                    expected.object_bytes(),
                    actual.object_bytes(),
                    "{mode:?} {runtime:?} {layout:?}"
                );
            }
        }
    }
    let errors = compile_file(
        &joined,
        &CompileOptions::for_mode(CompileMode::Compatibility),
    )
    .unwrap_err();
    assert!(
        errors
            .to_string()
            .contains("CASE requires the modern profile"),
        "{errors}"
    );
}

#[atari_test::case]
fn atari_typed_error_propagation_requires_the_resolved_mir6502_backend() {
    let dir = TestDir::new();
    let path = write_source(
        &dir,
        "checked.act",
        ";@actionc backend classic\nPROC Main()\n  ON BYTE(e) RETURN\nRETURN\n",
    );
    for options in [
        CompileOptions::default(),
        CompileOptions::for_mode(CompileMode::Optimized),
        CompileOptions::for_mode(CompileMode::Compatibility),
    ] {
        let error = compile_file(&path, &options.with_runtime(Runtime::Standalone)).unwrap_err();
        assert!(
            error.diagnostics().iter().any(|diagnostic| {
                diagnostic.message.contains("requires modern Atari MIR6502 or Motorola 68000")
                    && matches!(
                        diagnostic.site,
                        DiagnosticSite::Source {
                            line: 3,
                            column: 3,
                            ..
                        }
                    )
            }),
            "{error:?}"
        );
    }
    compile_file(
        &path,
        &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(Runtime::Standalone),
    )
    .unwrap();
    let emit = std::process::Command::new(env!("CARGO_BIN_EXE_actionc-emit"))
        .args(["--emit-code", "--runtime", "standalone"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(!emit.status.success());
    let errors = String::from_utf8_lossy(&emit.stderr);
    assert!(
        errors.contains(":3:3: typed error propagation requires modern Atari MIR6502 or Motorola 68000"),
        "{errors}"
    );
}
