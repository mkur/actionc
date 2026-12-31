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
                // Exercise cross-call placement after leaf homes are known.
                enable_placement_consolidation: false,
                // The sample's root header declares this for CLI builds.
                default_error_vector: true,
                integer_card_output,
                ..mir6502::Mir6502Config::optimized()
            };
            let output =
                mir6502::generate_output_with_config_and_runtime(&nir, 0x5000, &config, runtime)
                    .unwrap();
            for routine in ["Plot8", "Erase8"] {
                let scope = CodegenSymbolScope::Routine(routine.to_owned());
                assert!(
                    output.map.storage_symbols.iter().all(|slot| {
                        slot.scope != scope || !matches!(slot.name.as_str(), "x" | "y")
                    }),
                    "{runtime:?} integer_card_output={integer_card_output} {routine}"
                );
            }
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
                ("Kal3", "s"),
                ("Kal3", "i"),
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

#[test]
fn split_row_tables_preserve_the_plot_callers_private_word() {
    use actionc::codegen::CodegenSymbolScope;
    use actionc::runtime::Runtime;
    let source = include_str!("../samples/toolkit/modern/KALSCOPE.DEM").replace("\r\n", "\n");
    let capture = "[$85 $A0 $86 $A1]";
    assert_eq!(source.matches(capture).count(), 2);
    // Use native capture in the probe so that the raw-entry proof cannot
    // mask the write analysis of the rest of the pixel routine.
    let native = source.replace(capture, "plotArgX=x\n  plotArgY=y");
    let config = mir6502::Mir6502Config {
        default_error_vector: true,
        ..mir6502::Mir6502Config::optimized()
    };
    let is_zero_page = |source: &str, runtime| {
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
        let model = actionc::semantic::analyze_with_options(
            &ast,
            actionc::semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let nir =
            nir::optimize_program(&nir::lower_program(&ir::lower_program(&ast, &model))).unwrap();
        let output =
            mir6502::generate_output_with_config_and_runtime(&nir, 0x5000, &config, runtime)
                .unwrap();
        let i = output
            .map
            .storage_symbols
            .iter()
            .find(|slot| {
                slot.scope == CodegenSymbolScope::Routine("Kal3".into()) && slot.name == "i"
            })
            .unwrap();
        assert_eq!(i.size, 2);
        i.address <= 0xFE
    };
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        assert!(is_zero_page(&native, runtime), "{runtime:?}");
    }
    for (original, replacement) in [
        ("yLocH(plotArgY)", "yLocH(plotArgY+1)"),
        ("next=ytop", "next=$00E4"),
    ] {
        assert!(native.contains(original));
        assert!(
            !is_zero_page(&native.replace(original, replacement), Runtime::ActionCart),
            "{replacement}"
        );
    }
}

#[test]
fn literal_abi_capture_drops_homes_only_when_they_are_unobserved() {
    use actionc::codegen::CodegenSymbolScope;
    use actionc::runtime::Runtime;

    let compile = |machine: &str, value: &str, observer: &str, select: bool| {
        let source = format!(
            "BYTE savedA=$A0,savedX=$A1,result=$0600\n\
             PROC Save=*(BYTE a,b)\n\
               [{machine}]\n\
               result={value}\n\
             RETURN\n\
             PROC Main()\n\
               Save(17,29)\n\
               {observer}\n\
             RETURN\n"
        );
        let program = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
        let model = actionc::semantic::analyze_with_options(
            &program,
            actionc::semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let program =
            nir::optimize_program(&nir::lower_program(&ir::lower_program(&program, &model)))
                .unwrap();
        let config = mir6502::Mir6502Config {
            enable_parameter_home_selection: select,
            ..mir6502::Mir6502Config::optimized()
        };
        mir6502::generate_output_with_config_and_runtime(
            &program,
            CODE_ORIGIN,
            &config,
            Runtime::ActionCart,
        )
        .unwrap()
    };
    let parameter_address = |output: &actionc::codegen::CodegenOutput| {
        output
            .map
            .storage_symbols
            .iter()
            .find(|s| s.scope == CodegenSymbolScope::Routine("Save".into()) && s.name == "a")
            .map(|s| s.address)
    };
    let capture = "$85 $A0 $86 $A1";
    let baseline = compile(capture, "savedA+savedX", "", false);
    let optimized = compile(capture, "savedA+savedX", "", true);
    assert_eq!(parameter_address(&optimized), None);
    assert_eq!(baseline.bytes.len() - optimized.bytes.len(), 2);
    assert!(parameter_address(&compile(capture, "a+savedX", "", true)).is_some());
    assert!(parameter_address(&compile("$95 $A0 $86 $A1", "savedA+savedX", "", true)).is_some());

    let address = parameter_address(&baseline).unwrap();
    let observer = format!("[$AD ${address:04X}]");
    let protected = compile(capture, "savedA+savedX", &observer, true);
    assert_eq!(parameter_address(&protected), Some(address));
}
