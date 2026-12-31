use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config, trace::Mir6502Trace},
};

fn input(source: &str) -> actionc::nir::NirProgram {
    let program = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&program, &model),
    ))
    .unwrap()
}

fn compile(
    source: &str,
    rt: Runtime,
    cfg: &Mir6502Config,
) -> (actionc::codegen::CodegenOutput, String, Mir6502Trace) {
    let n = input(source);
    let mut trace = Mir6502Trace::default();
    let out = mir6502::generate_output_with_trace(&n, 0x3000, cfg, rt, &mut trace).unwrap();
    assert_eq!(
        out,
        mir6502::generate_output_with_config_and_runtime(&n, 0x3000, cfg, rt).unwrap()
    );
    let selected = trace.manifest()["final_snapshot"].as_u64().unwrap();
    let event = trace
        .events()
        .into_iter()
        .find(|e| e.id == selected)
        .unwrap();
    assert_eq!(event.data["stage"], "pre-emission");
    (out, event.data["mir"].as_str().unwrap().to_string(), trace)
}
const FIXTURE: &str = include_str!("../fixtures/runtime/direct_parameter_bytes.act");

fn body<'a>(mir: &'a str, name: &str) -> &'a str {
    mir.split_once(&format!(" {name}\n"))
        .unwrap()
        .1
        .split("\nroutine ")
        .next()
        .unwrap()
}

#[atari_test::case]
fn captured_indexes_have_both_consumer_orders_and_a_later_call() {
    let source = FIXTURE.replace("\r\n", "\n");
    let config = Mir6502Config {
        enable_direct_parameter_byte_consumption: false,
        ..Mir6502Config::optimized()
    };
    for rt in atari_test::runtimes!(Runtime) {
        let (control, mir, _) = compile(&source, rt, &config);
        let (other, crlf, _) = compile(&source.replace('\n', "\r\n"), rt, &config);
        assert_eq!(control.bytes, other.bytes);
        assert_eq!(mir, crlf);
        for (name, scale, early_load) in [
            ("Earlier", 1, false),
            ("Lower", 2, false),
            ("Sequential", 2, true),
            ("Matching", 2, true),
        ] {
            let code = body(&mir, name);
            let uses: Vec<_> = code.split("materialize_indexed ").collect();
            assert_eq!(uses.len(), 3);
            assert_eq!(
                uses[0].matches("store.b param").count(),
                if name == "Matching" { 4 } else { 3 }
            );
            for i in [0, 1] {
                assert!(
                    uses[i + 1]
                        .lines()
                        .next()
                        .unwrap()
                        .ends_with(&format!("word(*param p{i}+0, *param p{i}+1)*{scale}"))
                );
            }
            assert_eq!(uses[1].contains("load_indirect"), early_load);
            assert_eq!(uses[0].contains("load fixed_zp $A3"), name == "Matching");
            assert_eq!(uses[2].contains("  call r"), name == "Matching");
        }
    }
}

#[atari_test::case]
fn the_complete_candidate_is_measured_once_and_replayed_with_its_final_layout() {
    assert!(!Mir6502Config::default().enable_direct_parameter_byte_consumption);
    assert!(Mir6502Config::optimized().enable_direct_parameter_byte_consumption);
    let source = FIXTURE.replace("\r\n", "\n");
    for runtime in atari_test::runtimes!(Runtime) {
        let control = Mir6502Config {
            // Both sides must replay the same placement trials.
            enable_placement_consolidation: false,
            enable_direct_parameter_byte_consumption: false,
            ..Mir6502Config::optimized()
        };
        let enabled = Mir6502Config {
            enable_direct_parameter_byte_consumption: true,
            ..control.clone()
        };
        let (old, _, before) = compile(&source, runtime, &control);
        let (new, mir, after) = compile(&source, runtime, &enabled);
        let results = after
            .events()
            .into_iter()
            .filter(|e| e.kind == "late-cleanup-result" || e.kind == "late-cleanup-verification")
            .map(|e| e.data)
            .collect::<Vec<_>>();
        assert!(
            results.iter().any(|e| e["accepted"] == true
                && e["direct_register_bytes"] == 10
                && e["direct_captures"] == 11
                && e["direct_fourth_bytes"] == 1),
            "{results:?}"
        );
        assert_eq!(old.bytes.len() - new.bytes.len(), 38);
        assert!(body(&mir, "Earlier").contains("word(a, x)*1"));
        assert!(body(&mir, "Lower").contains("word(y, *param p1+1)*2"));
        assert!(body(&mir, "Sequential").contains("word(*param p1+0, *param p1+1)*2"));
        let last = body(&mir, "Matching");
        assert!(
            last.contains("word(*param p1+0, *fixed_zp $A3)*2"),
            "{last}"
        );
        assert!(last.contains("store.b fixed_zp $A3, a"));
        assert!(!last.contains("load fixed_zp $A3"));
        for field in [
            "materializations",
            "parameter_home_trials",
            "cross_call_home_trials",
        ] {
            assert_eq!(
                before.manifest()["work"][field],
                after.manifest()["work"][field]
            );
        }
        let emissions = |t: &Mir6502Trace| {
            t.manifest()["work"]["emission_invocations"]
                .as_u64()
                .unwrap()
        };
        // The selector can clean more than one placement. Each newly active
        // transaction may measure its input and candidate once.
        let trials = results
            .iter()
            .filter(|e| {
                e["accepted"] == true && e["direct_register_bytes"].as_u64().unwrap_or_default() > 0
            })
            .count() as u64;
        assert!(
            emissions(&after) <= emissions(&before) + 2 * trials,
            "{results:?}, {} -> {}",
            emissions(&before),
            emissions(&after)
        );
        let retained = Mir6502Config {
            enable_scoped_storage_observation: false,
            enable_late_register_reuse: false,
            enable_late_spill_pruning: true,
            ..enabled
        };
        let (partial, mir, _) = compile(&source, runtime, &retained);
        assert_eq!(old.bytes.len() - partial.bytes.len(), 12);
        assert!(body(&mir, "Matching").contains("load fixed_zp $A3"));
    }
}

#[test]
fn misses_and_disabled_parents_keep_the_image_and_measurement_count() {
    let source = FIXTURE.replace("\r\n", "\n");
    for (src, peepholes, cleanup) in [
        ("PROC Main() RETURN", true, true),
        (&source, false, true),
        (&source, true, false),
    ] {
        let run = |enabled| {
            let config = Mir6502Config {
                enable_direct_parameter_byte_consumption: enabled,
                enable_peepholes: peepholes,
                enable_late_private_store_cleanup: cleanup,
                ..Mir6502Config::optimized()
            };
            // Some unoptimized branches have pre-existing diagnostics.
            // Compare the entire result with and without this pass.
            let mut trace = Mir6502Trace::default();
            let out = mir6502::generate_output_with_trace(
                &input(src),
                0x3000,
                &config,
                Runtime::ActionCart,
                &mut trace,
            );
            assert!(
                !trace
                    .events()
                    .iter()
                    .any(|e| e.kind.starts_with("direct-parameter"))
            );
            (
                out,
                trace.manifest()["work"]["emission_invocations"].clone(),
            )
        };
        assert_eq!(run(false), run(true));
    }
}

#[test]
fn resuming_placement_reserves_the_entry_writes_that_cleanup_will_remove_again() {
    // At the first placement Write loses its A/X stores. The next trial
    // expands both stores again before reaching terminal cleanup.
    let source = "BYTE ARRAY data(512), ptr
        CARD seen=$0900, next=$0902, idx=$0904
        PROC Write(CARD i,j) ptr(i)=21 ptr(j)=42 RETURN
        PROC Runner(CARD keep)
            ptr=data Write(1,idx) seen=keep next=keep+1
        RETURN
        PROC Main() Runner(1) RETURN";
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        enable_parameter_argument_handoff: false,
        ..Mir6502Config::optimized()
    };
    let (control, _, before) = compile(
        source,
        Runtime::ActionCart,
        &Mir6502Config {
            enable_direct_parameter_byte_consumption: false,
            ..config.clone()
        },
    );
    let (out, mir, after) = compile(source, Runtime::ActionCart, &config);
    let home = |out: &actionc::codegen::CodegenOutput| {
        out.map
            .storage_symbols
            .iter()
            .find(|s| s.name == "keep")
            .unwrap()
            .address
    };
    assert!(home(&control) < 255);
    assert_eq!(home(&out), home(&control));
    assert!(body(&mir, "Write").contains("word(a, x)*1"));
    assert!(out.bytes.len() < control.bytes.len());
    assert_eq!(
        before.manifest()["work"]["cross_call_home_trials"],
        after.manifest()["work"]["cross_call_home_trials"]
    );
    assert!(
        after
            .events()
            .iter()
            .any(|e| e.kind == "cross-call-home-result" && e.data["accepted"] == true)
    );
}
