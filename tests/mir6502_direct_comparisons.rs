use actionc::compiler::Runtime;
use actionc::mir6502::{self, Mir6502Config};
use std::path::Path;

#[atari_test::case]
fn captured_byte_comparisons_reduce_neutral_images_and_routines() {
    assert!(!Mir6502Config::default().enable_captured_byte_comparisons);
    assert!(Mir6502Config::optimized().enable_captured_byte_comparisons);
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/runtime/direct_comparisons.act");
    let loaded = actionc::includes::load_program_with_expanded_source(path).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let semir = actionc::semantic::ir::lower_program(&loaded.program, &model);
    let raw = actionc::nir::lower_program(&semir);
    actionc::nir::verify_program(&raw).unwrap();
    let optimized = actionc::nir::optimize_program(&raw).unwrap();
    for nir in [&raw, &optimized] {
        for runtime in atari_test::runtimes!(Runtime) {
            for origin in [0x3000, 0x41C7] {
                let mut config = Mir6502Config::optimized();
                config.enable_captured_byte_comparisons = false;
                let before =
                    mir6502::generate_output_with_config_and_runtime(nir, origin, &config, runtime)
                        .unwrap();
                config.enable_captured_byte_comparisons = true;
                let after =
                    mir6502::generate_output_with_config_and_runtime(nir, origin, &config, runtime)
                        .unwrap();
                assert!(
                    after.bytes.len() < before.bytes.len(),
                    "{runtime:?}/{origin:04X}"
                );
                for name in ["AtMost", "Greater", "NamedAtMost"] {
                    let size = |output: &actionc::codegen::CodegenOutput| {
                        let range = output
                            .map
                            .routine_ranges
                            .iter()
                            .find(|r| r.name.eq_ignore_ascii_case(name))
                            .unwrap();
                        range.end - range.start
                    };
                    assert!(
                        size(&after) < size(&before),
                        "{name}/{runtime:?}/{origin:04X}"
                    );
                }
            }
        }
    }
}

#[atari_test::case]
fn unsigned_boundary_uses_one_high_compare_for_an_ordinary_word() {
    let source = "CARD input=$620,x BYTE result=$600 PROC Main() \
                  x=input IF x<=$1FFF THEN result=1 ELSE result=0 FI RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let raw = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(&ast, &model));
    actionc::nir::verify_program(&raw).unwrap();
    for runtime in atari_test::runtimes!(Runtime) {
        let program = mir6502::materialize_program_with_origin_and_runtime(
            mir6502::lower_program(&raw).unwrap(),
            &Mir6502Config::optimized(),
            0x41C7,
            runtime,
        )
        .unwrap();
        mir6502::verify_program(&program, mir6502::MirPhase::PreEmission).unwrap();
        let text = mir6502::format_program(&program);
        assert!(text.contains("flags = cmp.b a lt *global g1+1"), "{text}");
        assert!(!text.contains("carry_in=previous"), "{text}");
    }
}

#[atari_test::case]
fn compound_returns_need_both_switches_and_a_private_byte_operand() {
    fn build(expr: &str, peepholes: bool, enabled: bool, runtime: Runtime) -> Vec<u8> {
        let source = format!(
            "BYTE input=$7100,result=$7101 BYTE FUNC Decide(BYTE x) RETURN({expr})
             PROC Main() result=Decide(input) RETURN"
        );
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
        let model = actionc::semantic::analyze_with_options(
            &ast,
            actionc::semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let sem = actionc::semantic::ir::lower_program(&ast, &model);
        let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
        let config = Mir6502Config {
            enable_peepholes: peepholes,
            enable_boolean_returns: enabled,
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        };
        mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
            .unwrap()
            .bytes
    }
    assert!(!Mir6502Config::default().enable_boolean_returns);
    assert!(Mir6502Config::optimized().enable_boolean_returns);
    for runtime in atari_test::runtimes!(Runtime) {
        let expr = "x<7 OR (x>=34 AND x<=44) OR x=255";
        for master in [false, true] {
            let before = build(expr, master, false, runtime);
            let after = build(expr, master, true, runtime);
            if master {
                assert!(after.len() < before.len(), "{runtime:?}");
            } else {
                assert_eq!(before, after);
            }
        }
        for expr in ["(x<7) OR 2", "x<7 OR input=255", "x=1 XOR x=2"] {
            assert_eq!(
                build(expr, true, false, runtime),
                build(expr, true, true, runtime),
                "{runtime:?}: {expr}"
            );
        }
    }
}

#[atari_test::case]
fn shared_values_reduce_adjacent_assignments_without_inlining() {
    use actionc::compiler::OptimizationGoal::{Balanced, Size, Speed};
    let text = "BYTE tile,first,second
        PROC Main()
          LET direction=tile & 12
          LET ladder=tile=22 OR tile=23
          LET walking=direction=4 OR direction=8
          first=ladder second=walking
        RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = actionc::semantic::ir::lower_program(&ast, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    for runtime in atari_test::runtimes!(Runtime) {
        for goal in [Size, Balanced, Speed] {
            let build = |enabled| {
                let config = Mir6502Config {
                    enable_boolean_returns: enabled,
                    enable_small_leaf_inlining: false,
                    optimization_goal: goal,
                    ..Mir6502Config::optimized()
                };
                mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
                    .unwrap()
                    .bytes
                    .len()
            };
            let (before, after) = (build(false), build(true));
            assert!(after < before, "{runtime:?} {goal:?} {before} -> {after}");
        }
    }
}
