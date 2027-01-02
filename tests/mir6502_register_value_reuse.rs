use actionc::compiler::Runtime;
use actionc::mir6502::{self, Mir6502Config};

const SOURCE: &str = include_str!("../fixtures/runtime/register_value_reuse.act");

fn compile(
    source: &str,
    runtime: Runtime,
    config: &Mir6502Config,
) -> Result<actionc::codegen::CodegenOutput, Vec<mir6502::MirDiagnostic>> {
    let source = source.replace("\r\n", "\n");
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, config, runtime)
}

#[atari_test::case]
fn parent_gates_isolate_register_value_reuse() {
    assert!(!Mir6502Config::default().enable_register_value_reuse);
    assert!(Mir6502Config::optimized().enable_register_value_reuse);
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        for mut config in [
            Mir6502Config {
                enable_peepholes: false,
                ..Mir6502Config::optimized()
            },
            Mir6502Config {
                enable_late_private_store_cleanup: false,
                ..Mir6502Config::optimized()
            },
            Mir6502Config {
                enable_late_register_reuse: false,
                ..Mir6502Config::optimized()
            },
        ] {
            config.enable_register_value_reuse = false;
            let control = compile(SOURCE, runtime, &config);
            config.enable_register_value_reuse = true;
            assert_eq!(control, compile(SOURCE, runtime, &config));
        }
    }
}

#[atari_test::case]
fn only_the_aligned_base_allows_both_y_transfers() {
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        let config = Mir6502Config {
            enable_register_value_reuse: false,
            ..Mir6502Config::optimized()
        };
        let enabled = Mir6502Config {
            enable_register_value_reuse: true,
            ..config.clone()
        };
        for base in ["$8200", "$82FF"] {
            let source = SOURCE.replace("\r\n", "\n").replace("$8200", base);
            let before = compile(&source, runtime, &config).unwrap();
            let after = compile(&source, runtime, &enabled).unwrap();
            assert_eq!(
                after,
                compile(&source, runtime, &Mir6502Config::optimized()).unwrap()
            );
            let count = |bytes: &[u8], pattern: &[u8]| {
                bytes
                    .windows(pattern.len())
                    .filter(|w| *w == pattern)
                    .count()
            };
            assert_eq!(
                count(&before.bytes, &[0xa9, 0, 0x85, 0xac, 0xa9, 0, 0x91, 0xac]),
                2
            );
            assert_eq!(count(&after.bytes, &[0xa9, 0, 0x85, 0xac, 0x91, 0xac]), 2);
            let indexed = &[0xbd, 1, 0x80];
            assert_eq!(count(&before.bytes, indexed), 2);
            assert_eq!(count(&after.bytes, indexed), 1);
            let transfers = 2 * usize::from(base == "$8200");
            assert_eq!(count(&after.bytes, &[0x91, 0xac, 0x98]), transfers);
            assert_eq!(before.bytes.len() - after.bytes.len(), 7 + transfers);
        }
    }
}

#[test]
#[ignore = "requires MADS assembler on PATH or ACTIONC_MADS"]
fn register_reuse_mads_relocates_the_selected_image() {
    use actionc::compiler::{CompileMode, CompileOptions, compile_file};
    let root = std::env::temp_dir().join(format!("actionc-register-reuse-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let src = root.join("input.act");
    let asm = root.join("source.asm");
    let xex = root.join("assembled.xex");
    for eol in ["\n", "\r\n"] {
        std::fs::write(&src, SOURCE.replace("\r\n", "\n").replace('\n', eol)).unwrap();
        for runtime in [Runtime::Standalone, Runtime::ActionCart] {
            let at = |origin| {
                compile_file(
                    &src,
                    &CompileOptions::for_mode(CompileMode::Mir6502)
                        .with_runtime(runtime)
                        .with_origin(origin),
                )
                .unwrap()
            };
            let text = at(0x3000).source_listing().replace("\r\n", "\n");
            for origin in [0x3000, 0x3200] {
                let listing = text.replace(
                    "ACTIONC_ORIGIN = $3000",
                    &format!("ACTIONC_ORIGIN = ${origin:04X}"),
                );
                std::fs::write(&asm, listing.replace('\n', eol)).unwrap();
                let result = std::process::Command::new(
                    std::env::var_os("ACTIONC_MADS").unwrap_or_else(|| "mads".into()),
                )
                .arg(&asm)
                .arg(format!("-o:{}", xex.display()))
                .arg("-s")
                .output()
                .unwrap();
                assert!(result.status.success(), "{result:?}");
                assert_eq!(std::fs::read(&xex).unwrap(), at(origin).object_bytes());
            }
        }
    }
    std::fs::remove_dir_all(&root).unwrap();
}
