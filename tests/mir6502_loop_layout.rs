use actionc::codegen::{CodegenRelocationKind as Kind, format_load_file};
use actionc::compiler::Runtime;
use actionc::mir6502::{self, Mir6502Config};

const SOURCE: &str = "
BYTE ARRAY data(255)=$8000
BYTE i=$F0, tmp=$F1
PROC Main()
  FOR i=0 TO 253 DO
    IF data(i+1)<data(i) THEN
      tmp=data(i+1)
      data(i+1)=data(i)
      data(i)=tmp
    FI
  OD
RETURN
";

#[test]
fn linked_layout_preserves_entry_test_and_reprices_at_the_actual_origin() {
    check_linked_layout_preserves_entry_test_and_reprices_at_the_actual_origin(&[Runtime::ActionCart]);
}

#[atari_test::case]
fn linked_layout_preserves_entry_test_and_reprices_at_the_actual_origin_standalone() {
    check_linked_layout_preserves_entry_test_and_reprices_at_the_actual_origin(&[Runtime::Standalone]);
}

fn check_linked_layout_preserves_entry_test_and_reprices_at_the_actual_origin(runtimes: &[Runtime]) {
    assert!(!Mir6502Config::default().enable_loop_layout);
    assert!(Mir6502Config::optimized().enable_loop_layout);
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(SOURCE).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    for &runtime in runtimes {
        let compile = |origin, config: &Mir6502Config| {
            mir6502::generate_output_with_config_and_runtime(&nir, origin, config, runtime).unwrap()
        };
        let control = Mir6502Config {
            enable_loop_layout: false,
            ..Mir6502Config::optimized()
        };
        let enabled = Mir6502Config {
            enable_loop_layout: true,
            ..Mir6502Config::optimized()
        };
        let before = compile(0x3000, &control);
        let after = compile(0x3000, &enabled);
        assert_eq!(after, compile(0x3000, &Mir6502Config::optimized()));
        assert_ne!(before.bytes, after.bytes);
        assert_eq!(
            format_load_file(&before).len(),
            format_load_file(&after).len()
        );
        assert_eq!(before.map, after.map);
        assert_eq!(before.routine_addresses, after.routine_addresses);
        let jump = after
            .relocations
            .iter()
            .find(|r| r.kind == Kind::Word16 && after.bytes[r.value_offset as usize - 1] == 0x4c)
            .unwrap();
        let body = jump.value_offset + 2;
        let header = jump.target_offset as usize;
        assert!(body < jump.target_offset);
        assert_eq!(&after.bytes[header..header + 3], &[0xe0, 254, 0x90]); // CPX, BCC
        assert!(after.relocations.iter().any(|r| r.kind == Kind::Relative8
            && r.value_offset as usize == header + 3
            && r.target_offset == body));

        // Put the control swap branch's PC + 2 exactly on a page boundary.
        // Moving it back one byte would consume the last cycle of gain.
        let skip = before
            .relocations
            .iter()
            .filter(|r| r.kind == Kind::Relative8)
            .map(|r| r.value_offset)
            .max()
            .unwrap();
        let origin = 0x3100 - (skip + 1);
        assert_eq!(compile(origin, &enabled), compile(origin, &control));
    }
}

#[test]
#[ignore = "requires MADS assembler on PATH or ACTIONC_MADS"]
fn loop_layout_mads_relocates_the_entry_jump_and_preserves_fixed_data() {
    use actionc::compiler::{CompileMode, CompileOptions, compile_file};
    let dir = std::env::temp_dir().join(format!("actionc-loop-layout-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("swap.act");
    let asm = dir.join("swap.asm");
    let xex = dir.join("swap.xex");
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for eol in ["\n", "\r\n"] {
            std::fs::write(&src, SOURCE.replace("\r\n", "\n").replace('\n', eol)).unwrap();
            let compile = |origin| {
                compile_file(
                    &src,
                    &CompileOptions::for_mode(CompileMode::Mir6502)
                        .with_origin(origin)
                        .with_runtime(runtime),
                )
                .unwrap()
            };
            let base = compile(0x3000);
            let listing = base.source_listing().replace("\r\n", "\n");
            for origin in [0x3000, 0x41c7] {
                let text = listing.replace(
                    "ACTIONC_ORIGIN = $3000",
                    &format!("ACTIONC_ORIGIN = ${origin:04X}"),
                );
                std::fs::write(&asm, text.replace('\n', eol)).unwrap();
                let result = std::process::Command::new(
                    std::env::var_os("ACTIONC_MADS").unwrap_or_else(|| "mads".into()),
                )
                .arg(&asm)
                .arg(format!("-o:{}", xex.display()))
                .arg("-s")
                .output()
                .unwrap();
                assert!(result.status.success(), "{result:?}");
                assert_eq!(std::fs::read(&xex).unwrap(), compile(origin).object_bytes());
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
