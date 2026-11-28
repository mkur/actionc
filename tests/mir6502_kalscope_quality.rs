use std::path::Path;

use actionc::codegen::CODE_ORIGIN;
use actionc::includes::load_program_with_expanded_source;
use actionc::mir6502;
use actionc::nir;
use actionc::semantic::{analyze, ir};

fn optimized_kalscope() -> nir::NirProgram {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join("toolkit")
        .join("modern")
        .join("KALSCOPE.DEM");
    assert!(
        fixture.exists(),
        "required Toolkit fixture is missing: {}",
        fixture.display()
    );
    let loaded = load_program_with_expanded_source(&fixture)
        .unwrap_or_else(|err| panic!("load {}: {err:?}", fixture.display()));
    let model = analyze(&loaded.program)
        .unwrap_or_else(|err| panic!("analyze {}: {err:?}", fixture.display()));
    let semir = ir::lower_program(&loaded.program, &model);
    nir::optimize_program(&nir::lower_program(&semir))
        .unwrap_or_else(|err| panic!("optimize NIR for {}: {err:?}", fixture.display()))
}

#[test]
fn kalscope_exposes_the_expected_codegen_baseline() {
    let nir_program = optimized_kalscope();
    let mir = mir6502::lower_program(&nir_program).expect("lower KALSCOPE MIR6502");
    let materialized = mir6502::materialize_program(mir, &mir6502::Mir6502Config::default())
        .expect("materialize KALSCOPE MIR6502");
    mir6502::verify_program(&materialized, mir6502::MirPhase::PreEmission)
        .expect("verify KALSCOPE materialized MIR6502");

    let formatted = mir6502::format_program(&materialized);
    assert_eq!(
        formatted
            .matches("call r2 args=[a.b -> a, x.b -> x]")
            .count(),
        6,
        "{formatted}"
    );
    assert_eq!(
        formatted
            .matches("call r3 args=[a.b -> a, x.b -> x]")
            .count(),
        6,
        "{formatted}"
    );
    assert_eq!(
        formatted.matches("inc.w local l6+0").count(),
        11,
        "{formatted}"
    );
    assert_eq!(
        formatted.matches("a =.b a xor *global").count(),
        16,
        "{formatted}"
    );
    assert!(!formatted.contains("spill sp78"), "{formatted}");
    assert!(!formatted.contains("spill sp86"), "{formatted}");
    // Its remaining small constant shift is now inline.
    assert_eq!(formatted.matches("helper rsh").count(), 0, "{formatted}");
    assert!(
        !formatted.contains("a =.b #8\n  store.b fixed_zp $84, a"),
        "{formatted}"
    );

    let output =
        mir6502::generate_output(&nir_program, CODE_ORIGIN).expect("emit KALSCOPE MIR6502");
    assert!(
        output.bytes.len() <= 3_393,
        "expected KALSCOPE MIR6502 output no larger than 3393 bytes, got {}",
        output.bytes.len()
    );
}

#[test]
fn kalscope_places_cio_homes_with_the_selected_formatter() {
    use actionc::codegen::CodegenSymbolScope;
    use actionc::runtime::Runtime;
    let nir = optimized_kalscope();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for integer_card_output in [false, true] {
            let config = mir6502::Mir6502Config {
                // The sample's root header declares this for CLI builds.
                default_error_vector: true,
                integer_card_output,
                ..mir6502::Mir6502Config::optimized()
            };
            let output =
                mir6502::generate_output_with_config_and_runtime(&nir, 0x5000, &config, runtime)
                    .unwrap();
            let in_zp = |routine: &str, name: &str| {
                let scope = CodegenSymbolScope::Routine(routine.to_owned());
                let slot = output
                    .map
                    .storage_symbols
                    .iter()
                    .find(|slot| slot.scope == scope && slot.name == name)
                    .unwrap();
                u32::from(slot.address) + u32::from(slot.size) <= 256
            };
            for (routine, name) in [
                ("InitGr8", "dl"),
                ("GetParam", "resultC"),
                ("Kal3", "init"),
                ("Kal3", "c"),
            ] {
                assert!(in_zp(routine, name), "{runtime:?} {routine}.{name}");
            }
            for name in ["param", "cur", "initial"] {
                assert_eq!(
                    in_zp("GetParam", name),
                    integer_card_output,
                    "{runtime:?} GetParam.{name}"
                );
            }
        }
    }
}
