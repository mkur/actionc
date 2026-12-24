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

#[test]
fn parent_gates_isolate_register_value_reuse() {
    assert!(!Mir6502Config::default().enable_register_value_reuse);
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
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

#[test]
fn paged_zero_only_replaces_the_immediate_even_across_page_carry() {
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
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
