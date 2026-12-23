use std::path::Path;

use actionc::codegen::CODE_ORIGIN;
use actionc::includes::load_program_with_expanded_source;
use actionc::mir6502;
use actionc::nir;
use actionc::semantic::{analyze, ir};

#[test]
fn unsigned_byte_results_go_straight_to_the_word_destination() {
    let source = "BYTE input=$6E0 CARD difference,sum \
                  PROC Main() difference=100-input sum=13+input RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = nir::optimize_program(&nir::lower_program(&ir::lower_program(&ast, &model))).unwrap();
    for runtime in [
        actionc::compiler::Runtime::ActionCart,
        actionc::compiler::Runtime::Standalone,
    ] {
        let program = mir6502::materialize_program_with_origin_and_runtime(
            mir6502::lower_program(&nir).unwrap(),
            &mir6502::Mir6502Config::optimized(),
            CODE_ORIGIN,
            runtime,
        )
        .unwrap();
        mir6502::verify_program(&program, mir6502::MirPhase::PreEmission).unwrap();
        let text = mir6502::format_program(&program);
        let lines: Vec<_> = text.lines().map(str::trim_start).collect();
        for (op, dst) in [("sub", "g1"), ("add", "g2")] {
            assert!(
                lines.windows(4).any(|w| {
                    w[0].starts_with(&format!("a =.b a {op} "))
                        && w[1] == format!("store.b global {dst}+0, a")
                        && w[2] == "a =.b #0"
                        && w[3] == format!("store.b global {dst}+1, a")
                }),
                "{text}"
            );
        }
    }
}

#[test]
fn word_store_consumer_materializes_directly_without_spills() {
    let (formatted, bytes) = compile_materialized_mir6502_fixture("word_arithmetic.act");

    assert!(!formatted.contains("spill sp"));
    assert!(formatted.contains("a =.b #3"));
    assert!(formatted.contains("a =.b #2"));
    assert!(formatted.contains("store.b global g1+0, a"));
    assert!(formatted.contains("store.b global g1+1, a"));
    assert!(!formatted.contains(" add "));
    assert!(!bytes.is_empty());
}

#[test]
fn int_store_consumer_materializes_like_word_without_spills() {
    let (formatted, bytes) = compile_materialized_mir6502_fixture("int_arithmetic.act");

    assert!(!formatted.contains("spill sp"));
    assert!(formatted.contains("a =.b #3"));
    assert!(formatted.contains("a =.b #2"));
    assert!(formatted.contains("store.b global g1+0, a"));
    assert!(formatted.contains("store.b global g1+1, a"));
    assert!(!formatted.contains(" add "));
    assert!(!bytes.is_empty());
}

#[test]
fn byte_store_consumer_materializes_directly_without_spills() {
    let (formatted, bytes) = compile_materialized_mir6502_fixture("byte_arithmetic.act");

    assert!(!formatted.contains("spill sp"));
    assert!(formatted.contains("a =.b #1"), "{formatted}");
    assert!(formatted.contains("a =.b #3"));
    assert!(formatted.contains("a =.b #2"));
    assert!(formatted.contains("store.b global g1+0, a"));
    assert!(!formatted.contains(" add "));
    assert!(!bytes.is_empty());
}

fn compile_materialized_mir6502_fixture(name: &str) -> (String, Vec<u8>) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("mir6502")
        .join(name);
    let loaded = load_program_with_expanded_source(&fixture)
        .unwrap_or_else(|err| panic!("load {}: {err:?}", fixture.display()));
    let model = analyze(&loaded.program)
        .unwrap_or_else(|err| panic!("analyze {}: {err:?}", fixture.display()));
    let semir = ir::lower_program(&loaded.program, &model);
    let nir_program = nir::optimize_program(&nir::lower_program(&semir))
        .unwrap_or_else(|err| panic!("optimize NIR for {}: {err:?}", fixture.display()));

    let mir = mir6502::lower_program(&nir_program)
        .unwrap_or_else(|err| panic!("lower MIR6502 for {}: {err:?}", fixture.display()));
    let materialized = mir6502::materialize_program(mir, &mir6502::Mir6502Config::default())
        .unwrap_or_else(|err| panic!("materialize MIR6502 for {}: {err:?}", fixture.display()));
    mir6502::verify_program(&materialized, mir6502::MirPhase::PreEmission).unwrap_or_else(|err| {
        panic!(
            "verify materialized MIR6502 for {}: {err:?}",
            fixture.display()
        )
    });

    let formatted = mir6502::format_program(&materialized);
    let output = mir6502::generate_output(&nir_program, CODE_ORIGIN)
        .unwrap_or_else(|err| panic!("emit MIR6502 for {}: {err:?}", fixture.display()));
    (formatted, output.bytes)
}
