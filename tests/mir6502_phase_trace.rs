use actionc::compiler::Runtime;
use actionc::mir6502::{
    self, Mir6502Config,
    trace::{Mir6502Trace, TraceOptions},
};

fn nir(source: &str) -> actionc::nir::NirProgram {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}

#[atari_test::case]
fn standalone_sargs_checks_the_current_assembly_review_and_its_reads() {
    let leaf = ";@actionc reviewed-6502 7862b9362f71c385
;@actionc reads-only none
;@actionc writes-only none
PROC Scale=*()
ASM OPAQUE
  asl a
  asl a
  asl a
  asl a
  tax
  rts
ENDASM";
    let check = |body: &str, setup: &str, config: &Mir6502Config, form: &str, reason: &str| {
        let input = nir(&format!(
            "BYTE result=$600 CARD target=$610
             {body}
             PROC Receive(BYTE a,b,c,d,e) result=a+e RETURN
             PROC Main() Receive(1,2,3,4,5) {setup} Scale() RETURN"
        ));
        let mut trace = Mir6502Trace::default();
        let image = mir6502::generate_output_with_trace(
            &input,
            0x3000,
            config,
            Runtime::Standalone,
            &mut trace,
        )
        .unwrap();
        let events = trace.events();
        let event = |kind| &events.iter().find(|e| e.kind == kind).unwrap().data;
        assert_eq!(event("sargs-final")["form"], form);
        assert_eq!(
            image
                .map
                .runtime_bindings
                .iter()
                .any(|b| b.helper == "SArgs"),
            form == "generic"
        );
        assert_eq!(event("sargs-machine")["name"], "Scale");
        assert_eq!(event("sargs-link")["outcome"], reason);
        if *config == Mir6502Config::optimized() {
            let work = &trace.manifest()["work"];
            assert_eq!(work["plan_layout_solves"], 1);
            assert_eq!(work["byte_encodings"], 1);
        }
    };
    let run = |body: &str, setup: &str, form: &str, reason: &str| {
        check(body, setup, &Mir6502Config::optimized(), form, reason)
    };
    run(leaf, "", "direct", "accepted");
    let bare = &leaf[leaf.find("PROC Scale").unwrap()..];
    run(bare, "", "generic", "opaque-machine");
    let reads = |range| leaf.replacen("none", range, 1);
    run(&reads("$A2"), "", "unrolled", "accepted");
    run(&reads("$81-$82"), "", "generic", "machine-or-buffer");
    run(&reads("$01FA"), "", "generic", "unbounded-or-stack-read");
    run(
        &leaf.replace("reads-only none", "abi-inputs-only"),
        "",
        "generic",
        "unknown-machine-reads",
    );
    // The initial ZP scan already rejects stale bodies. Use the ordinary
    // standalone path to exercise the selector's own identity check.
    check(
        &leaf.replace("asl a", "lsr a"),
        "",
        &Mir6502Config {
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        },
        "generic",
        "stale-machine-review",
    );
    run(leaf, "target=@Scale", "generic", "alternate-entry");
}

#[atari_test::case]
fn standalone_default_schedules_only_eligible_balanced_requests() {
    use actionc::compiler::OptimizationGoal;

    if option_env!("ACTIONC_MIR6502_SELECTION").is_some()
        || option_env!("ACTIONC_EXPERIMENTAL_X_PLAN") == Some("1")
    {
        return;
    }
    let input = nir(
        "BYTE src=$600,dst=$601
         PROC Store(BYTE value) dst=value+1 RETURN
         PROC Main() Store(src) RETURN",
    );
    let check = |program: &actionc::nir::NirProgram, config: &Mir6502Config, expected: &str| {
        let mut trace = Mir6502Trace::default();
        mir6502::generate_output_with_trace(program, 0x3000, config, Runtime::Standalone, &mut trace)
            .unwrap();
        let manifest = trace.manifest();
        assert_eq!(manifest["selection_policy"], expected);
        let work = &manifest["work"];
        if expected == "CalleeFirst" {
            assert_eq!(work["materializations"], 1);
            assert_eq!(work["zp_verified_images"], 1);
            assert!(work["routines_lowered"].as_u64().unwrap() > 0);
            assert_eq!(work["callee_first_publications"], work["routines_lowered"]);
        } else {
            assert!(work["callee_first_publications"].is_null());
        }
    };
    let mut config = Mir6502Config::optimized();
    check(&input, &config, "CalleeFirst");
    check(&nir("PROC Main() RETURN"), &config, "Established");
    for goal in [OptimizationGoal::Size, OptimizationGoal::Speed] {
        config.optimization_goal = goal;
        check(&input, &config, "Established");
    }
    config.optimization_goal = OptimizationGoal::Balanced;
    config.enable_small_leaf_inlining = false;
    check(&input, &config, "Established");
}

#[atari_test::case]
fn standalone_work_is_independent_of_trace_detail() {
    let input = nir(
        "BYTE input,output BYTE FUNC Map(BYTE value) IF (value AND $80)#0 THEN RETURN((value LSH 1) XOR $1B) FI RETURN(value LSH 1) PROC Main() output=Map(input) RETURN",
    );
    let config = Mir6502Config::optimized();
    let runtime = Runtime::Standalone;
    let ordinary =
        mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &config, runtime).unwrap();
    let mut previous = None;
    for (routines, max_bytes) in [
        (vec![], 32 << 20),
        (vec!["r0".into()], 32 << 20),
        (vec![], 0),
    ] {
        let mut trace = Mir6502Trace::new(TraceOptions {
            routines,
            max_bytes,
            ..TraceOptions::default()
        });
        let output =
            mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, &mut trace)
                .unwrap();
        assert_eq!(ordinary, output);
        let manifest = trace.manifest();
        let work = &manifest["work"];
        if let Some(expected) = previous.replace(work.clone()) {
            assert_eq!(expected, *work);
        }
        let count = |key: &str| work[key].as_u64().unwrap_or_default();
        assert!(count("materializations") > 0);
        assert_eq!(count("form_selection_passes"), count("materializations"));
        assert_eq!(
            count("routines_lowered"),
            count("prefix_hits") + count("prefix_executions")
        );
        assert_eq!(count("byte_encodings"), count("emission_invocations"));
        if count("plan_layout_solves") != 0 {
            assert_eq!(count("plan_form_passes"), count("plan_layout_solves"));
            assert!(count("plan_layout_iterations") >= count("plan_layout_solves"));
            assert_eq!(count("sizing_walks") + count("layout_solves"), 0);
        } else {
            assert_eq!(count("layout_solves"), count("emission_invocations"));
            assert!(count("layout_iterations") >= count("layout_solves"));
        }
        assert_eq!(count("sizing_walks"), count("inner_emission_probes"));
        assert!(count("code_regions_visited") > 0);
        let events = trace.events();
        if max_bytes == 0 {
            assert_eq!(manifest["status"], "truncated");
            assert!(events.is_empty());
            continue;
        }
        assert_eq!(manifest["status"], "complete");
        let mut regions = 0;
        for event in events.iter().filter(|e| e.kind == "work") {
            if let Some(n) = event.data["regions"].as_u64() {
                regions += n;
                assert!(events.iter().any(|e| {
                    e.attempt == event.attempt
                        && e.kind == "attempt-start"
                        && e.data["stage"] == "emission"
                }));
            }
        }
        assert_eq!(regions, count("code_regions_visited"));
    }
}

#[atari_test::case]
fn traced_generation_preserves_artifacts_and_captures_the_actual_final_mir() {
    let source =
        include_str!("../fixtures/runtime/checked_pointer_ranges.act").replace("\r\n", "\n");
    for source in [source.clone(), source.replace('\n', "\r\n")] {
        let input = nir(&source);
        for runtime in atari_test::runtimes!(Runtime) {
            let mut trace = Mir6502Trace::default();
            let mut final_mirs = Vec::new();
            for enabled in [false, true] {
                let config = Mir6502Config {
                    enable_checked_range_pointer_retention: enabled,
                    // Isolate T10's boundary; terminal cleanup is qualified separately.
                    enable_late_private_store_cleanup: false,
                    ..Mir6502Config::optimized()
                };
                let old = mir6502::generate_output_with_config_and_runtime(
                    &input, 0x3000, &config, runtime,
                )
                .unwrap();
                let output = mir6502::generate_output_with_trace(
                    &input, 0x3000, &config, runtime, &mut trace,
                )
                .unwrap();
                assert_eq!(old, output);
                assert_eq!(
                    actionc::codegen::format_load_file(&old),
                    actionc::codegen::format_load_file(&output)
                );
                assert_eq!(trace.manifest()["status"], "complete");
                let events = trace.events();
                assert_eq!(events.iter().filter(|e| e.kind == "compilation").count(), 1);
                let final_mir = events
                    .iter()
                    .find(|e| e.kind == "snapshot" && e.data["stage"] == "pre-emission")
                    .unwrap()
                    .data["mir"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                if !enabled {
                    let expected = mir6502::materialize_program_with_origin_and_runtime(
                        mir6502::lower_program(&input).unwrap(),
                        &config,
                        0x3000,
                        runtime,
                    )
                    .unwrap();
                    assert_eq!(final_mir, mir6502::format_program(&expected));
                }
                final_mirs.push(final_mir);
            }
            assert_ne!(
                final_mirs[0], final_mirs[1],
                "the snapshot must include checked-range retention"
            );
        }
    }
}

fn check_core_entries(trace: &Mir6502Trace) {
    let manifest = trace.manifest();
    let work = &manifest["work"];
    let total = work["materializations"].as_u64().unwrap_or(0);
    let reasons: u64 = work.as_object().unwrap().iter()
        .filter(|(k, _)| k.starts_with("core_entry_"))
        .map(|(_, v)| v.as_u64().unwrap()).sum();
    assert_eq!(total, reasons);
    if manifest["first_omitted_stage"].is_null() {
        assert_eq!(total as usize, trace.events().iter().filter(|e| e.kind == "core-entry").count());
    }
}

#[test]
fn sessions_are_isolated_and_failures_and_truncation_are_explicit() {
    let input = nir("BYTE result\nPROC Main()\n result=7\nRETURN\n");
    let config = Mir6502Config::default();
    let mut full = Mir6502Trace::default();
    let mut limited = Mir6502Trace::new(TraceOptions {
        max_bytes: 1,
        ..Default::default()
    });
    let a = mir6502::generate_output_with_trace(
        &input,
        0x3000,
        &config,
        Runtime::ActionCart,
        &mut full,
    )
    .unwrap();
    check_core_entries(&full);
    let saved = full.manifest();
    assert_eq!(saved["work"]["materializations"], 1);
    let b = mir6502::generate_output_with_trace(
        &input,
        0x3000,
        &config,
        Runtime::ActionCart,
        &mut limited,
    )
    .unwrap();
    assert_eq!(a, b);
    assert_eq!(full.manifest(), saved);
    assert_eq!(limited.manifest()["status"], "truncated");
    check_core_entries(&limited);
    assert_eq!(limited.manifest()["work"]["materializations"], 1);
    let mut invalid = input.clone();
    invalid.target_layout.address_bits = 0;
    let old = mir6502::generate_output_with_config_and_runtime(
        &invalid,
        0x3000,
        &config,
        Runtime::ActionCart,
    );
    let new = mir6502::generate_output_with_trace(
        &invalid,
        0x3000,
        &config,
        Runtime::ActionCart,
        &mut full,
    );
    assert_eq!(old, new);
    assert_eq!(full.manifest()["status"], "compilation-failed");
    check_core_entries(&full);
    assert!(full.manifest()["final_snapshot"].is_null());
}

// These tests inspect the costs and decisions of linked trials. The standard
// standalone -O2 scheduler makes those decisions before lowering.
fn linked_trial_config(runtime: Runtime) -> Mir6502Config {
    Mir6502Config {
        enable_placement_consolidation: runtime != Runtime::Standalone,
        ..Mir6502Config::optimized()
    }
}

#[atari_test::case]
fn shared_measurements_count_real_emissions_and_preserve_selection() {
    let source = include_str!("../fixtures/runtime/word_load_sharing.act").replace("\r\n", "\n");
    for (runtime, text) in [
        (Runtime::ActionCart, source.clone()),
        (Runtime::Standalone, source.replace('\n', "\r\n")),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let input = nir(&text);
        let config = linked_trial_config(runtime);
        let plain =
            mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &config, runtime)
                .unwrap();
        let mut full = Mir6502Trace::default();
        let mut limited = Mir6502Trace::new(TraceOptions {
            max_bytes: 0,
            ..Default::default()
        });
        for trace in [&mut full, &mut limited] {
            let actual =
                mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, trace)
                    .unwrap();
            assert_eq!(actual, plain);
        }
        let report = Mir6502Config {
            peephole_report: mir6502::MirPeepholeReportMode::PerRoutine,
            ..config
        };
        assert_eq!(
            mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &report, runtime)
                .unwrap(),
            plain
        );
        assert_eq!(full.manifest()["status"], "complete");
        assert_eq!(limited.manifest()["status"], "truncated");
        assert_eq!(limited.manifest()["work"], full.manifest()["work"]);
        let events = full.events();
        let starts = |stage: &str| {
            events
                .iter()
                .filter(|e| e.kind == "attempt-start" && e.data["stage"] == stage)
                .map(|e| (e.id, e.attempt))
                .collect::<Vec<_>>()
        };
        let emissions = starts("emission");
        assert_eq!(
            full.manifest()["work"]["emission_invocations"],
            emissions.len()
        );
        let mut compared = 0;
        for (start, attempt) in starts("word_load_sharing") {
            if let Some(decision) = events.iter().find(|e| {
                e.attempt == attempt && e.kind == "selection" && e.data["outcome"] == "accepted"
            }) {
                // The selected input arrives measured. Pricing the proposal
                // can reuse a linked plan without solving the layout again.
                let count = |site: &str| {
                    events
                        .iter()
                        .filter(|e| {
                            start < e.id && e.id < decision.id
                                && e.kind == "work" && e.data["site"] == site
                        })
                        .count()
                };
                assert_eq!(count("layout_solves") + count("selector_plan_measurements"), 1);
                assert_eq!(
                    count("layout_solves") + count("plan_layout_solves") + count("plan_reuses"),
                    1
                );
                compared += 1;
            }
        }
        assert!(compared > 0);
    }
}

#[test]
fn scoped_trials_publish_only_selected_inline_reports() {
    let input = nir(
        "BYTE input,output BYTE FUNC Map(BYTE value) IF (value AND $80)#0 THEN RETURN((value LSH 1) XOR $1B) FI RETURN(value LSH 1) PROC Main() output=Map(input) RETURN",
    );
    let mut trace = Mir6502Trace::default();
    let config = Mir6502Config::optimized();
    let output = mir6502::generate_output_with_trace(
        &input,
        0x3000,
        &config,
        Runtime::ActionCart,
        &mut trace,
    )
    .unwrap();
    assert_eq!(
        output,
        mir6502::generate_output_with_config_and_runtime(
            &input,
            0x3000,
            &config,
            Runtime::ActionCart
        )
        .unwrap()
    );
    let events = trace.events();
    assert_eq!(trace.manifest()["status"], "complete");
    let replay = |e: &mir6502::trace::TraceEvent| {
        e.kind == "attempt-start" && e.data["stage"] == "inline-final-rematerialization"
    };
    assert!(!events.iter().any(replay));
    assert_eq!(trace.manifest()["work"]["inline_winner_reuses"], 1);
    check_core_entries(&trace);
    let report = Mir6502Config {
        peephole_report: mir6502::MirPeepholeReportMode::Aggregate,
        ..config
    };
    let mut reported = Mir6502Trace::default();
    let with_report = mir6502::generate_output_with_trace(
        &input, 0x3000, &report, Runtime::ActionCart, &mut reported,
    ).unwrap();
    assert_eq!(output, with_report);
    let replays = reported.events().iter().filter(|e| replay(e)).count();
    let work = &trace.manifest()["work"];
    if work["core_entry_baseline"].is_number() {
        assert_eq!(replays, 0);
        assert_eq!(work["materializations"], reported.manifest()["work"]["materializations"]);
        assert_eq!(work["core_entry_inline"], work["inline_trials"]);
    } else {
        assert_eq!(replays, 1);
    }
    assert!(events.iter().any(|e| e.kind == "inline-selection"));
    for end in events
        .iter()
        .filter(|e| e.kind == "attempt-end" && e.data["returned_snapshot"].is_number())
    {
        let snapshot = events
            .iter()
            .find(|e| Some(e.id) == end.data["returned_snapshot"].as_u64())
            .unwrap();
        assert_eq!(snapshot.attempt, end.attempt);
        assert_eq!(snapshot.data["stage"], "attempt-return");
        for id in end.data["equivalent_source_snapshots"].as_array().unwrap() {
            let source = events.iter().find(|e| Some(e.id) == id.as_u64()).unwrap();
            assert_ne!(source.attempt, end.attempt);
            assert!(source.id < snapshot.id);
            assert_eq!(
                source.data["program_identity"],
                snapshot.data["program_identity"]
            );
        }
    }
}

#[test]
fn home_history_has_typed_scoped_plans_remaps_and_explicit_observations() {
    let mut kinds = std::collections::BTreeSet::new();
    let mut zp = false;
    let mut reused = false;
    let mut repeated_definition = false;
    for source in [
        include_str!("../fixtures/runtime/home_value_invalidation.act"),
        include_str!("../fixtures/runtime/argument_staging.act"),
        include_str!("../fixtures/runtime/word_load_sharing.act"),
        include_str!("../fixtures/runtime/pointer_invariant_loop.act"),
        include_str!("../fixtures/runtime/mir6502_phase_trace_homes.act"),
    ] {
        let input = nir(&source.replace("\r\n", "\n"));
        let mut trace = Mir6502Trace::default();
        mir6502::generate_output_with_trace(
            &input,
            0x3000,
            &Mir6502Config::optimized(),
            Runtime::ActionCart,
            &mut trace,
        )
        .unwrap();
        assert_eq!(trace.manifest()["status"], "complete");
        let events = trace.events();
        for event in &events {
            kinds.insert(event.kind);
            if event.kind == "home-plan" {
                let snapshot = events
                    .iter()
                    .find(|s| Some(s.id) == event.data["snapshot"].as_u64())
                    .unwrap();
                assert_eq!(snapshot.attempt, event.attempt);
                assert_eq!(snapshot.data["stage"], "before-home-assignment");
                let r = snapshot.data["routines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["id"] == event.data["routine"])
                    .unwrap();
                for definition in event.data["definitions"].as_array().unwrap() {
                    let b = r["blocks"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|b| b["id"] == definition["block"])
                        .unwrap();
                    assert!(
                        definition["block_parameter"] == true
                            || definition["op"].as_u64().unwrap() < b["ops"].as_u64().unwrap()
                    );
                }
            }
            if event.kind == "home-remap" {
                for field in ["from_snapshot", "to_snapshot"] {
                    let snapshot = events
                        .iter()
                        .find(|s| Some(s.id) == event.data[field].as_u64())
                        .unwrap();
                    assert_eq!(snapshot.attempt, event.attempt);
                    assert!(
                        snapshot.data["routines"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|r| r["id"] == event.data["routine"])
                    );
                }
                let mut destinations = std::collections::BTreeSet::new();
                for entry in event.data["entries"].as_array().unwrap() {
                    assert_eq!(entry["from"]["routine"], event.data["routine"]);
                    assert_eq!(entry["to"]["routine"], event.data["routine"]);
                    zp |= entry["to"]["kind"] == "virtual-zp";
                    reused |= !destinations.insert(entry["to"].to_string());
                    let before = events
                        .iter()
                        .find(|s| Some(s.id) == event.data["from_snapshot"].as_u64())
                        .unwrap();
                    reused |= entry["from"] != entry["to"]
                        && entry["to"]["kind"] == "spill"
                        && before.data["frames"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .filter(|f| f["routine"] == event.data["routine"])
                            .any(|f| f["spills"].as_array().unwrap().contains(&entry["to"]));
                }
            }
            if event.kind == "snapshot" {
                for r in event.data["accesses"].as_array().unwrap() {
                    assert_eq!(
                        r["interpretation"],
                        "zero explicit reads is not a deadness proof"
                    );
                    for h in r["homes"].as_array().unwrap() {
                        repeated_definition |= h["home"]["kind"] == "spill"
                            && h["counts"]["writes"].as_u64().unwrap() > 1;
                    }
                }
            }
        }
    }
    for kind in [
        "home-plan",
        "home-assignment",
        "home-elision",
        "home-fate",
        "home-remap",
        "home-prune",
        "abi-home-elision",
    ] {
        assert!(kinds.contains(kind), "missing coverage for {kind}");
    }
    assert!(zp, "zero-page remapping must be observed");
    assert!(
        reused,
        "distinct homes must be observed sharing a colored home"
    );
    assert!(
        repeated_definition,
        "stores to the same home remain distinct points"
    );
}

#[test]
fn final_ranges_join_the_exact_mir_and_expose_zero_byte_consumers() {
    let mut empty_reads = 0;
    for source in [
        include_str!("../fixtures/runtime/argument_staging.act"),
        include_str!("../fixtures/runtime/word_load_sharing.act"),
    ] {
        let mut trace = Mir6502Trace::default();
        mir6502::generate_output_with_trace(
            &nir(&source.replace("\r\n", "\n")),
            0x3000,
            // Keep a redundant inline read for the zero-byte event oracle.
            &Mir6502Config { enable_acyclic_call_homes: false, ..Mir6502Config::optimized() },
            Runtime::ActionCart,
            &mut trace,
        )
        .unwrap();
        assert_eq!(trace.manifest()["status"], "complete");
        assert!(trace.manifest()["final_layout"].is_number());
        let events = trace.events();
        let final_id = trace.manifest()["final_snapshot"].as_u64().unwrap();
        let snapshot = events.iter().find(|e| e.id == final_id).unwrap();
        let expected: usize = snapshot.data["routines"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["blocks"].as_array().unwrap())
            .map(|b| b["ops"].as_u64().unwrap() as usize + 1)
            .sum();
        let ranges: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "emitted-range" && e.data["snapshot"] == final_id)
            .collect();
        assert_eq!(ranges.len(), expected);
        let layout_id = trace.manifest()["final_layout"].as_u64().unwrap();
        assert_eq!(
            events.iter().find(|e| e.id == layout_id).unwrap().data["snapshot"],
            final_id
        );
        for range in ranges {
            assert_eq!(range.data["snapshot"], final_id);
            assert!(
                range.data["offset_start"].as_u64().unwrap()
                    <= range.data["offset_end"].as_u64().unwrap()
            );
        }
        let summary = trace.home_summary();
        for r in summary["routines"].as_array().unwrap() {
            for h in r["homes"].as_array().unwrap() {
                empty_reads += h["zero_byte_read_events"].as_array().unwrap().len();
            }
        }
        assert!(events.iter().any(|e| e.kind == "compat-spill-stop"));
        assert!(
            events
                .iter()
                .any(|e| e.kind == "rewrite" && e.data["outcome"] == "applied")
        );
    }
    assert!(empty_reads > 0, "final MIR consumers can emit no bytes");
}

mod cli {
    use serde_json::Value;
    use std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
        process::{Command, Output},
    };
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("actionc-phase-trace-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn emit(source: &Path, args: &[&str], trace: Option<&Path>, report: bool) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_actionc-emit"));
        cmd.args(["--profile", "modern", "--backend", "mir6502"]);
        if report {
            cmd.env("ACTIONC_MIR6502_PEEPHOLES", "sites");
        } else {
            cmd.env_remove("ACTIONC_MIR6502_PEEPHOLES");
        }
        if let Some(trace) = trace {
            cmd.arg("--trace-mir6502").arg(trace);
        }
        cmd.args(args).arg(source).output().unwrap()
    }
    fn bundle(path: &Path) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(path)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                (
                    p.file_name().unwrap().to_str().unwrap().to_owned(),
                    fs::read(p).unwrap(),
                )
            })
            .collect()
    }
    fn manifest(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path.join("manifest.json")).unwrap()).unwrap()
    }
    #[atari_test::case]
    fn size_goal_publishes_the_same_outlined_artifact_with_filtered_and_truncated_traces() {
        use actionc::compiler::{OptimizationGoal, Runtime};
        use actionc::mir6502::{self, Mir6502Config};
        let source = "CARD POINTER table
            BYTE k=$600 CARD out=$604, other=$606
            PROC Consume=*(CARD x,y) out=x other=y RETURN
            PROC Read=*() Consume(table(k),table(k+1)) k==+1 RETURN
            PROC Main() table=$70F1 Read() other=table(k) RETURN";
        let dir = Scratch::new("outlined");
        let input = dir.path("size.act");
        let config = Mir6502Config {
            enable_address_outlining: true,
            optimization_goal: OptimizationGoal::Size,
            ..Mir6502Config::optimized()
        };
        for runtime in atari_test::runtimes!(Runtime) {
            let expected = mir6502::generate_output_with_config_and_runtime(
                &super::nir(source), 0x3000, &config, runtime,
            ).unwrap();
            assert!(expected.routine_addresses.iter().any(|r| r.name == "ACTIONC.OUTLINE.Scale2"));
            let args = ["-Os", "--runtime", runtime.as_str(), "--origin", "0x3000"];
            let mut work = None;
            for (ending, text) in [("lf", source.to_owned()), ("crlf", source.replace('\n', "\r\n"))] {
                fs::write(&input, text).unwrap();
                for limit in ["0", "4194304"] {
                    let path = dir.path(&format!("trace-{runtime:?}-{ending}-{limit}"));
                    let mut flags = args.to_vec();
                    flags.extend(["--emit-load", "--trace-routine", "Read", "--trace-max-bytes", limit]);
                    let result = emit(&input, &flags, Some(&path), false);
                    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
                    assert_eq!(result.stdout, actionc::codegen::format_load_file(&expected));
                    let m = manifest(&path);
                    assert_eq!(m["work"]["outline_trials"], 1);
                    assert_eq!(m["status"], if limit == "0" { "truncated" } else { "complete" });
                    if limit != "0" {
                        let events = fs::read_to_string(path.join("events.jsonl")).unwrap();
                        let discovery = events.lines()
                            .map(|line| serde_json::from_str::<Value>(line).unwrap())
                            .find(|event| event["kind"] == "outline-discovery").unwrap();
                        let data = &discovery["data"];
                        assert_eq!(data["sites"], 3);
                        assert_eq!(data["later_sites"], 2);
                        let rejected: u64 = ["owner_rejected", "missing_call", "invalid_linked_call"]
                            .iter().map(|key| data[*key].as_u64().unwrap()).sum();
                        assert_eq!(data["no_stack_witness"], rejected);
                    }
                    assert_eq!(&*work.get_or_insert_with(|| m["work"].clone()), &m["work"]);
                }
            }
        }
    }

    #[test]
    fn bundles_are_deterministic_and_real_lf_crlf_paths_preserve_outputs() {
        let dir = Scratch::new("determinism");
        let source = "BYTE input,output\nPROC Main()\n output=input+1\nRETURN\n";
        for (label, source) in [
            ("lf", source.to_owned()),
            ("crlf", source.replace('\n', "\r\n")),
        ] {
            let input = dir.path(&format!("{label}.act"));
            fs::write(&input, source).unwrap();
            for (mode, report) in [
                ("--emit-load", false),
                ("--emit-listing", false),
                ("--emit-map", true),
            ] {
                let a = dir.path(&format!("{label}-{mode}-a"));
                let b = dir.path(&format!("{label}-{mode}-b"));
                let off = emit(&input, &[mode], None, report);
                let on = emit(&input, &[mode, "--trace-routine", "Main"], Some(&a), report);
                let again = emit(&input, &[mode, "--trace-routine", "Main"], Some(&b), report);
                assert!(
                    on.status.success(),
                    "{}",
                    String::from_utf8_lossy(&on.stderr)
                );
                assert_eq!(on.stdout, off.stdout);
                assert_eq!(on.stderr, off.stderr);
                assert_eq!(on.stdout, again.stdout);
                assert_eq!(bundle(&a), bundle(&b));
                assert_eq!(manifest(&a)["status"], "complete");
                let journal = fs::read_to_string(a.join("events.jsonl"))
                    .unwrap()
                    .replace("\r\n", "\n");
                for line in journal.lines() {
                    let event: Value = serde_json::from_str(line).unwrap();
                    if let Some(file) = event["data"]["mir_file"].as_str() {
                        assert!(a.join(file).is_file());
                    }
                }
            }
        }
    }
    #[test]
    fn filters_limits_and_frontend_failures_have_explicit_status() {
        let dir = Scratch::new("statuses");
        let source = dir.path("input.act");
        fs::write(&source, "BYTE output\nPROC Main()\n output=7\nRETURN\n").unwrap();
        let off = emit(&source, &["--emit-load"], None, false);
        let limited = dir.path("limited");
        let out = emit(
            &source,
            &["--emit-load", "--trace-max-bytes", "0"],
            Some(&limited),
            false,
        );
        assert!(out.status.success());
        assert_eq!(out.stdout, off.stdout);
        assert_eq!(manifest(&limited)["status"], "truncated");
        let unknown = dir.path("unknown");
        assert!(
            !emit(
                &source,
                &["--trace-routine", "absent"],
                Some(&unknown),
                false
            )
            .status
            .success()
        );
        assert_eq!(manifest(&unknown)["status"], "filter-error");
        let existing = dir.path("existing");
        fs::create_dir(&existing).unwrap();
        fs::write(existing.join("sentinel"), "keep").unwrap();
        assert!(!emit(&source, &[], Some(&existing), false).status.success());
        assert_eq!(fs::read(existing.join("sentinel")).unwrap(), b"keep");
        for args in [
            vec!["--emit-nir"],
            vec!["--emit-materialized-mir6502"],
            vec!["--backend", "classic"],
        ] {
            let rejected = dir.path("rejected");
            assert!(
                !emit(&source, &args, Some(&rejected), false)
                    .status
                    .success()
            );
            assert!(!rejected.exists());
        }
        assert!(
            !emit(&source, &["--trace-routine", "Main"], None, false)
                .status
                .success()
        );
        fs::write(&source, "PROC Main(???").unwrap();
        let failed = dir.path("failed");
        assert!(!emit(&source, &[], Some(&failed), false).status.success());
        assert_eq!(manifest(&failed)["status"], "compilation-failed");
    }
}

#[test]
fn selected_artifact_ranges_and_homes_follow_acceptance_and_rollback() {
    let registers =
        include_str!("../fixtures/runtime/parameter_registers.act").replace("\r\n", "\n");
    for (source, accepted) in [
        (registers.as_str(), true),
        ("CARD FUNC Echo(CARD x) x==+1 RETURN(x)", false),
    ] {
        let mut trace = Mir6502Trace::default();
        mir6502::generate_output_with_trace(
            &nir(source),
            0x3000,
            &Mir6502Config {
                enable_small_leaf_inlining: false,
                ..Mir6502Config::optimized()
            },
            Runtime::ActionCart,
            &mut trace,
        )
        .unwrap();
        let events = trace.events();
        let outcome = events
            .iter()
            .find(|e| e.kind == "parameter-home-result")
            .unwrap();
        assert_eq!(outcome.data["accepted"], accepted);
        let selected = trace.manifest()["final_snapshot"].as_u64().unwrap();
        let latest = events
            .iter()
            .rev()
            .find(|e| e.kind == "snapshot" && e.data["stage"] == "pre-emission")
            .unwrap()
            .id;
        assert_eq!(selected == latest, accepted);
        let layout = trace.manifest()["final_layout"].as_u64().unwrap();
        assert_eq!(
            events.iter().find(|e| e.id == layout).unwrap().data["snapshot"],
            selected
        );
        let summary = trace.home_summary();
        assert_eq!(summary["final_snapshot"], selected);
        for routine in summary["routines"].as_array().unwrap() {
            for home in routine["homes"].as_array().unwrap() {
                let ids = home["placements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| p["event"].as_u64().unwrap())
                    .chain(
                        home["zero_byte_read_events"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|id| id.as_u64().unwrap()),
                    );
                for id in ids {
                    assert_eq!(
                        events.iter().find(|e| e.id == id).unwrap().data["snapshot"],
                        selected
                    );
                }
            }
        }
    }
}

#[atari_test::case]
fn loop_layout_uses_one_finalization_and_selects_its_own_snapshot() {
    let input = nir("BYTE ARRAY flags(8192)=$8000
         CARD first=$0600, stride=$0602, k=$E4
         PROC Main()
           k=first
           WHILE k<=8191 DO flags(k)=0 k==+stride OD
         RETURN");
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        let run = |enabled, peepholes| {
            let config = Mir6502Config {
                enable_loop_layout: enabled,
                enable_peepholes: peepholes,
                ..Mir6502Config::optimized()
            };
            let mut trace = Mir6502Trace::default();
            let output =
                mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, &mut trace)
                    .unwrap();
            assert_eq!(
                output,
                mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &config, runtime)
                    .unwrap()
            );
            let mut truncated = Mir6502Trace::new(TraceOptions {
                max_bytes: 1,
                ..TraceOptions::default()
            });
            assert_eq!(
                output,
                mir6502::generate_output_with_trace(
                    &input,
                    0x3000,
                    &config,
                    runtime,
                    &mut truncated
                )
                .unwrap()
            );
            if enabled && peepholes {
                let events = trace.events();
                let group = events
                    .iter()
                    .find(|e| e.kind == "loop-layout-group")
                    .unwrap();
                assert_eq!(group.data["outcome"], "accepted");
                let last = events
                    .iter()
                    .rev()
                    .find(|e| e.kind == "snapshot" && e.data["stage"] == "pre-emission")
                    .unwrap();
                assert_eq!(trace.manifest()["final_snapshot"], last.id);
                assert_eq!(trace.manifest()["work"]["loop_layout_trials"], 1);
            } else {
                assert!(trace.manifest()["work"]["loop_layout_trials"].is_null());
            }
            (output, trace.manifest()["work"].clone())
        };
        let (control, before) = run(false, true);
        let (chosen, after) = run(true, true);
        assert_ne!(control.bytes, chosen.bytes);
        assert_eq!(
            after["emission_invocations"],
            before["emission_invocations"].as_u64().unwrap() + 1
        );
        for key in [
            "materializations",
            "parameter_home_trials",
            "widened_byte_product_trials",
        ] {
            assert_eq!(before[key], after[key]);
        }
        assert_eq!(run(false, false), run(true, false));
    }
}

#[atari_test::case]
fn register_reuse_reports_replayed_and_selected_sites_separately() {
    let source = include_str!("../fixtures/runtime/register_value_reuse.act").replace("\r\n", "\n");
    let input = nir(&source);
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        let config = Mir6502Config {
            enable_register_value_reuse: true,
            enable_late_spill_pruning: true,
            ..Mir6502Config::optimized()
        };
        let mut trace = Mir6502Trace::default();
        let out = mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, &mut trace)
            .unwrap();
        assert_eq!(
            out,
            mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &config, runtime)
                .unwrap()
        );
        let mut short = Mir6502Trace::new(TraceOptions {
            max_bytes: 1,
            ..Default::default()
        });
        assert_eq!(
            out,
            mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, &mut short)
                .unwrap()
        );
        let events = trace.events();
        let selected = events
            .iter()
            .find(|e| e.kind == "register-reuse-selection")
            .unwrap();
        let accepted = events
            .iter()
            .find(|e| {
                e.kind == "register-reuse-accepted"
                    && e.id == selected.data["accepted_event"].as_u64().unwrap()
            })
            .unwrap();
        assert_eq!(accepted.data["sites"], selected.data["sites"]);
        assert_eq!(selected.data["sites"].as_array().unwrap().len(), 5);
        for stage in ["physical-deletion", "final-placement-deletion-replay"] {
            assert!(events.iter().any(|e| e.kind == "register-reuse-applied"
                && e.data["stage"] == stage
                && e.data["sites"] == selected.data["sites"]));
        }
    }
}

#[atari_test::case]
fn no_indexed_candidates_add_no_compiler_work() {
    let input = nir("BYTE n=$0600\nPROC Main() n==+1 RETURN");
    let run = |on| {
        let mut trace = Mir6502Trace::default();
        let config = Mir6502Config {
            enable_register_value_reuse: on,
            ..Mir6502Config::optimized()
        };
        let out = mir6502::generate_output_with_trace(
            &input,
            0x3000,
            &config,
            Runtime::Standalone,
            &mut trace,
        )
        .unwrap();
        assert!(
            !trace
                .events()
                .iter()
                .any(|e| e.kind.starts_with("register-reuse-"))
        );
        (out, trace.manifest()["work"].clone())
    };
    assert_eq!(run(false), run(true));
}

#[atari_test::case]
fn mixed_outline_trace_keeps_each_operation_and_assigns_the_call_only_once() {
    let source = include_str!("fixtures/outline_mixed.act");
    check_mixed_outline_trace(source);
    // Keep the address helpers, ordinary ending and argument prefix.
    // Exercise arithmetic separately in the moved leaf and in the callee.
    let extend = |s: &str| {
        s.replace("\r\n", "\n")
            .replace("alpha=a beta=b gamma=c", "alpha=a+1 beta=b gamma=c")
            .replace("alpha=3 beta=4 gamma=5", "alpha=u+1 beta=4 gamma=5")
    };
    let lf = source.replace("\r\n", "\n");
    let extended = extend(&lf);
    assert_eq!(extended, extend(&lf.replace('\n', "\r\n")));
    assert_eq!(extended.matches("alpha=u+1").count(), 3);
    assert!(extended.contains("alpha=a+1"));
    check_mixed_outline_trace(&extended);
}

fn check_mixed_outline_trace(source: &str) {
    let n = nir(source);
    let cfg = Mir6502Config {
        optimization_goal: actionc::compiler::OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let expected =
            mir6502::generate_output_with_config_and_runtime(&n, 0x2c00, &cfg, runtime).unwrap();
        let copy = expected
            .routine_addresses
            .iter()
            .find(|r| r.name == "ACTIONC.OUTLINE.Copy")
            .unwrap()
            .address;
        let mut full = Mir6502Trace::default();
        assert_eq!(
            mir6502::generate_output_with_trace(&n, 0x2c00, &cfg, runtime, &mut full).unwrap(),
            expected
        );
        let work = &full.manifest()["work"];
        assert_eq!(work["outline_trials"], 1);
        for options in [
            TraceOptions {
                routines: vec!["Read".into()],
                ..Default::default()
            },
            TraceOptions {
                max_bytes: 32,
                ..Default::default()
            },
        ] {
            let mut trace = Mir6502Trace::new(options);
            assert_eq!(
                mir6502::generate_output_with_trace(&n, 0x2c00, &cfg, runtime, &mut trace).unwrap(),
                expected
            );
            assert_eq!(&trace.manifest()["work"], work);
        }
        let events = full.events();
        let id = full.manifest()["final_snapshot"].as_u64().unwrap();
        let snapshot = events.iter().find(|e| e.id == id).unwrap();
        let expected_ranges: usize = snapshot.data["routines"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["blocks"].as_array().unwrap())
            .map(|b| b["ops"].as_u64().unwrap() as usize + 1)
            .sum();
        let sharing = events.iter().find(|e| e.kind == "outline-sharing").unwrap();
        let groups = sharing.data["groups"].as_array().unwrap();
        for kind in ["Tail", "Leaf", "Call"] {
            assert!(groups.iter().any(|g| g["label"].as_str().unwrap()
                .starts_with(&format!("ACTIONC.OUTLINE.{kind}."))));
        }
        let ranges: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "emitted-range" && e.data["snapshot"] == id)
            .map(|e| &e.data)
            .collect();
        assert_eq!(ranges.len(), expected_ranges);
        let [lo, hi] = copy.to_le_bytes();
        let mut calls = 0;
        for (i, range) in ranges.iter().enumerate() {
            let start = range["offset_start"].as_u64().unwrap() as usize;
            let end = range["offset_end"].as_u64().unwrap() as usize;
            if expected.bytes[start..end] != [0x20, lo, hi] {
                continue;
            }
            calls += 1;
            let first = range["op"].as_u64().unwrap();
            for lane in 1..4 {
                let next = ranges[i + lane];
                assert_eq!(next["routine"], range["routine"]);
                assert_eq!(next["block"], range["block"]);
                assert_eq!(next["op"], first + lane as u64);
                assert_eq!(next["offset_start"], end);
                assert_eq!(next["offset_end"], end);
            }
            assert_eq!(ranges[i + 4]["offset_start"], end);
        }
        assert_eq!(calls, 3);
    }
}

#[atari_test::case]
fn bounded_sharing_prices_explicit_jumps_and_eight_six_byte_copies() {
    let repeated = (0..8)
        .map(|n| format!("toByte=fromByte out={n} "))
        .collect::<String>();
    let copies = |address: &str, before: &str, after: &str| {
        format!(
            "BYTE k={address},out=$601,fromByte,toByte
             PROC Touch() k==+1 RETURN
             PROC Main() {before} {repeated} {after} RETURN"
        )
    };
    let jumps = "BYTE k=$600,out=$601,tmp
        PROC Test()
          IF k=1 THEN tmp=8
          ELSEIF k=2 THEN tmp=8
          ELSEIF k=3 THEN tmp=8
          ELSE tmp=9 FI
          out=tmp
        RETURN
        PROC Main() Test() RETURN";
    let config = Mir6502Config {
        optimization_goal: actionc::compiler::OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    for (source, form, sites, saved) in [
        (jumps.to_owned(), "Jump", 3, 10),
        (copies("$600", "Touch()", ""), "Leaf", 8, 17),
        (copies("$600", "", "Touch() k==+1"), "Leaf", 8, 17),
        (copies("$100", "Touch()", ""), "", 0, 0),
    ] {
        let n = nir(&source);
        let mut trace = Mir6502Trace::default();
        let runtime = Runtime::Standalone;
        let output =
            mir6502::generate_output_with_trace(&n, 0x3000, &config, runtime, &mut trace).unwrap();
        let baseline = mir6502::generate_output_with_config_and_runtime(
            &n,
            0x3000,
            &Mir6502Config {
                enable_address_outlining: false,
                ..config.clone()
            },
            runtime,
        )
        .unwrap();
        let events = trace.events();
        let evidence = &events
            .iter()
            .find(|e| e.kind == "outline-sharing")
            .unwrap()
            .data;
        let groups = evidence["groups"].as_array().unwrap();
        assert_eq!(
            trace.manifest()["work"]["outline_trials"]
                .as_u64()
                .unwrap_or(0),
            u64::from(saved > 0)
        );
        if saved == 0 {
            assert_eq!(evidence["stack_observed"], true);
            assert!(groups.is_empty());
            assert_eq!(output, baseline);
        } else {
            assert_eq!(groups.len(), 1);
            assert!(groups[0]["end"].as_str().unwrap().starts_with(form));
            assert_eq!(groups[0]["sites"], sites);
            assert_eq!(groups[0]["estimated_saving"], saved);
            assert_eq!(baseline.bytes.len() - output.bytes.len(), saved);
        }
    }
}

#[atari_test::case]
fn scalar_windows_stop_after_sixteen_whole_operations() {
    let cfg = Mir6502Config {
        optimization_goal: actionc::compiler::OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    for count in [8, 9, 24] {
        let vars = (0..count)
            .map(|i| format!(",x{i},y{i}"))
            .collect::<String>();
        let body = (0..count)
            .map(|i| format!("y{i}=x{i} "))
            .collect::<String>();
        let source = format!(
            "BYTE k=$600,out=$601{vars}
             PROC Touch() k==+1 RETURN
             PROC Main() Touch() {body} out=1 {body} out=2 RETURN"
        );
        let mut trace = Mir6502Trace::default();
        mir6502::generate_output_with_trace(
            &nir(&source),
            0x3000,
            &cfg,
            Runtime::Standalone,
            &mut trace,
        )
        .unwrap();
        let events = trace.events();
        let evidence = &events
            .iter()
            .find(|e| e.kind == "outline-sharing")
            .unwrap()
            .data;
        let groups = evidence["groups"].as_array().unwrap();
        // Eight absolute loads and stores cost 48 bytes. Keep one body,
        // add RTS and pay for both calls, even if a ninth pair matches.
        assert_eq!(groups[0]["sites"], 2);
        assert_eq!(groups[0]["estimated_saving"], 48 - 1 - 6);
        let windows = evidence["windows"][1].as_u64().unwrap();
        let ops = evidence["operations"].as_u64().unwrap();
        assert!(windows <= ops * 16);
        if count == 24 {
            assert_eq!(groups.len(), 3);
        }
    }
}

#[atari_test::case]
fn leaf_loop_selection_precedes_publication_in_each_checked_attempt() {
    let source = include_str!("../fixtures/runtime/leaf_loop_callers.act").replace("\r\n", "\n");
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let mut trace = Mir6502Trace::default();
        let mut image = None;
        for text in [source.clone(), source.replace('\n', "\r\n")] {
            let input = nir(&text);
            let expected =
                mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &config, runtime)
                    .unwrap();
            let traced =
                mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, &mut trace)
                    .unwrap();
            // Source spans count the actual input bytes. Compare the entire
            // artifact within one encoding, then the load files across both.
            assert_eq!(traced, expected);
            let bytes = actionc::codegen::format_load_file(&traced);
            assert_eq!(image.get_or_insert_with(|| bytes.clone()), &bytes);
        }
        let manifest = trace.manifest();
        assert_eq!(manifest["status"], "complete");
        let work = &manifest["work"];
        let runs = work["materializations"].as_u64().unwrap();
        assert!(runs > 0);
        assert_eq!(work["core_loop_registers_early"], 2 * runs);
        assert!(work["core_loop_registers_late"].is_null());
        assert!(work["core_callee_scope_fallbacks"].is_null());
        let events = trace.events();
        let publications: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "core-callee-first-publication")
            .collect();
        assert_eq!(publications.len() as u64, runs);
        for publication in publications {
            assert_eq!(publication.data["boundary"], "post-zp-remapping");
            let mut selected = std::collections::BTreeSet::new();
            let mut checked = 0;
            for e in events.iter().filter(|e| e.attempt == publication.attempt) {
                match e.kind {
                    "core-loop-registers" => {
                        assert!(e.id < publication.id);
                        assert_eq!(e.data["stage"], "early");
                        assert_eq!(e.data["selected"], 1);
                        assert!(selected.insert(e.data["routine"].as_u64().unwrap()));
                    }
                    "core-callee-scope-selected" => {
                        assert!(e.id > publication.id);
                        assert_eq!(e.data["mode"], "checked");
                        checked += 1;
                    }
                    _ => {}
                }
            }
            assert_eq!((selected.len(), checked), (2, 1));
        }
    }
}

#[atari_test::case]
fn direct_exit_costs_and_exact_return_bytes_belong_to_the_inline_attempt() {
    let source = "TYPE Color=ENUM [Red=3 Blue=9]
        BYTE raw=$0600,result=$0601
        Color FUNC Pick(BYTE x)
          IF x=3 THEN RETURN(Color.Red) FI
        RETURN(Color.Blue)
        PROC Main()
          IF Pick(raw)=Color.Red THEN result=5 FI
        RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let config = linked_trial_config(runtime);
        let mut reference = None;
        for text in [source.to_owned(), source.replace('\n', "\r\n")] {
            let input = nir(&text);
            let plain =
                mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &config, runtime)
                    .unwrap();
            let xex = actionc::codegen::format_load_file(&plain);
            assert_eq!(reference.get_or_insert_with(|| xex.clone()), &xex);
            let mut session = Mir6502Trace::default();
            let output =
                mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, &mut session)
                    .unwrap();
            assert_eq!(output, plain);
            let events = session.events();
            let expansion = events
                .iter()
                .find(|e| e.kind == "inline-expansion")
                .unwrap();
            assert_eq!(expansion.data["form"], "constant");
            let routes = expansion.data["routes"].as_array().unwrap();
            assert_eq!(routes.len(), 2);
            for (route, value) in routes.iter().zip([3, 9]) {
                assert_eq!(route["byte"], value);
                assert_eq!(route["slot"], 0xa0);
                assert_eq!(route["write"], true);
            }
            assert_ne!(routes[0]["target"], routes[1]["target"]);
            let related = |kind| {
                events
                    .iter()
                    .filter(move |e| e.kind == kind && e.attempt == expansion.attempt)
            };
            let costs: Vec<_> = related("inline-path-cost").collect();
            // The trace includes the two unaffected returns as well as both
            // exits from the expanded site.
            assert_eq!(costs.iter().filter(|e| e.data["sites"] == 1).count(), 2);
            assert_eq!(costs.iter().filter(|e| e.data["sites"] == 0).count(), 2);
            for cost in costs {
                let d = &cost.data;
                let required = 4 * d["sites"].as_i64().unwrap();
                assert_eq!(d["required"], required);
                assert_eq!(d["penalty"], 0);
                assert_eq!(d["proof"], "independent");
                assert!(d["saved"].as_i64().unwrap() >= required);
                assert_eq!(d["saved"], d["independent"]);
                assert_eq!(
                    d["old_min"].as_i64().unwrap() - d["new_max"].as_i64().unwrap(),
                    d["independent"].as_i64().unwrap()
                );
            }
            assert_eq!(
                related("inline-layout").next().unwrap().data["branch_timing"],
                "untaken-2-taken-3"
            );
            assert_eq!(related("inline-layout").count(), 1);
            assert_eq!(
                related("inline-selection").next().unwrap().data["outcome"],
                "applied"
            );
            assert_eq!(session.manifest()["work"]["inline_trials"], 1);
        }
    }
}

#[atari_test::case]
fn direct_exit_trials_obey_existing_switches_and_linked_budgets() {
    use actionc::compiler::OptimizationGoal::{Balanced, Size, Speed};
    let input = nir("BYTE raw=$600,result=$601
        INLINE BYTE FUNC Pick(BYTE x) RETURN(x=3 OR x=9)
        PROC Main() IF Pick(raw)>0 THEN result=5 FI RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        for (inlining, peepholes, boolean, goal) in [
            (false, true, true, Balanced),
            (true, false, true, Balanced),
            (true, true, false, Balanced),
            (true, true, true, Balanced),
            (true, true, true, Speed),
            (true, true, true, Size),
        ] {
            let config = Mir6502Config {
                enable_small_leaf_inlining: inlining,
                enable_peepholes: peepholes,
                enable_boolean_returns: boolean,
                optimization_goal: goal,
                ..linked_trial_config(runtime)
            };
            let mut session = Mir6502Trace::default();
            let output =
                mir6502::generate_output_with_trace(&input, 0x30e6, &config, runtime, &mut session)
                    .unwrap_or_else(|e| panic!("{inlining} {peepholes} {boolean} {goal:?} {e:?}"));
            let events = session.events();
            let proposals: Vec<_> = events
                .iter()
                .filter(|e| e.kind == "inline-expansion")
                .collect();
            let eligible = inlining && peepholes && boolean;
            assert_eq!(
                proposals.iter().any(|e| e.data["form"] == "boolean"),
                eligible
            );
            assert!(proposals.len() <= 1);
            if eligible {
                let choice = events
                    .iter()
                    .find(|e| e.kind == "inline-selection")
                    .unwrap();
                assert_eq!(
                    choice.data["outcome"] == "applied",
                    goal != Size,
                    "{:?}",
                    choice.data
                );
                let price = events
                    .iter()
                    .find(|e| e.kind == "goal-comparison" && e.data["selector"] == "inline")
                    .unwrap();
                assert!(price.data["image_delta"].as_i64().unwrap() > 0);
                assert_eq!(price.data["committed_charge"] == 0, goal == Size);
                assert!(output.routine_addresses.iter().any(|r| r.name == "Pick"));
            }
        }
    }
}

#[atari_test::case]
fn disabling_peepholes_preserves_the_original_zero_test_before_emission() {
    // In this diagnostic configuration the backend leaves simple BoolValue
    // tests abstract. Check the same boundary as the branch fusion unit test.
    let input = nir(
        "BYTE raw,result INLINE BYTE FUNC Pick(BYTE x) RETURN(x=3 OR x=9)
        PROC Main() IF Pick(raw)#0 THEN result=5 FI RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let run = |inline| {
            let config = Mir6502Config {
                enable_peepholes: false,
                enable_small_leaf_inlining: inline,
                ..Mir6502Config::optimized()
            };
            mir6502::materialize_program_with_origin_and_runtime(
                mir6502::lower_program(&input).unwrap(),
                &config,
                0x3000,
                runtime,
            )
            .unwrap()
        };
        let program = run(true);
        assert_eq!(program, run(false));
        let caller = program.routines.iter().find(|r| r.name == "Main").unwrap();
        assert!(caller.blocks.iter().flat_map(|b| &b.ops).any(|op| matches!(
            op,
            mir6502::MirOp::Call {
                target: mir6502::MirCallTarget::Routine(mir6502::RoutineId(0)),
                ..
            }
        )));
    }
}
