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

#[atari_test::case]
fn optimized_dispatch_has_five_direct_tails_with_two_return_shapes() {
    let lf = include_str!("../fixtures/runtime/branching_tail_calls.act").replace("\r\n", "\n");
    for runtime in atari_test::runtimes!(Runtime) {
        let cfg = Mir6502Config {
            enable_branching_tail_call_forwarding: false,
            ..Mir6502Config::optimized()
        };
        let (output, mir, _) = compile(&lf, runtime, &cfg);
        let (crlf, other, _) = compile(&lf.replace('\n', "\r\n"), runtime, &cfg);
        assert_eq!(output.bytes, crlf.bytes);
        assert_eq!(mir, other);
        for (name, calls, returns) in [("Evaluate", 3, 3), ("Arrange", 2, 1)] {
            let arm = mir
                .split_once(&format!(" {name}\n"))
                .unwrap()
                .1
                .split("\nroutine ")
                .next()
                .unwrap();
            assert_eq!(arm.matches("  call r").count(), calls);
            assert_eq!(arm.matches("  return").count(), returns);
            for reg in ["x", "y"] {
                assert_eq!(
                    arm.matches(&format!("  {reg} =.b load fixed_zp")).count(),
                    calls
                );
            }
        }
    }
}

#[atari_test::case]
fn standalone_default_saves_28_bytes_within_the_selected_placement() {
    let source = include_str!("../fixtures/runtime/branching_tail_calls.act").replace("\r\n", "\n");
    let (out, _, trace) = compile(&source, Runtime::Standalone, &Mir6502Config::optimized());
    // Measure against the same placed image before cleanup. Disabling
    // forwarding also takes standalone out of the callee-first preset.
    let results = trace.events();
    let edit = results
        .iter()
        .find(|e| {
            e.kind == "late-cleanup-result"
                && e.data["accepted"] == true
                && e.data["tail_reloads"] == 10
                && e.data["tail_captures"] == 4
        })
        .expect("forward X and Y across all five tails");
    assert_eq!(edit.data["instruction_bytes_after"], out.bytes.len());
    assert_eq!(edit.data["instruction_bytes_before"], out.bytes.len() + 28);
}

#[atari_test::case]
fn forwarding_is_separately_costed_and_replayed_with_the_final_map() {
    assert!(!Mir6502Config::default().enable_branching_tail_call_forwarding);
    let source = include_str!("../fixtures/runtime/branching_tail_calls.act").replace("\r\n", "\n");
    let cfg = Mir6502Config::optimized();
    assert!(cfg.enable_branching_tail_call_forwarding);
    for runtime in atari_test::runtimes!(Runtime) {
        // Keep both sides on the same placement path when toggling forwarding.
        let cfg = Mir6502Config {
            enable_placement_consolidation: runtime != Runtime::Standalone,
            ..cfg.clone()
        };
        let off = Mir6502Config {
            enable_branching_tail_call_forwarding: false,
            ..cfg.clone()
        };
        let (base, _, control) = compile(&source, runtime, &off);
        let (on, mir, trace) = compile(&source, runtime, &cfg);
        assert_eq!(
            control.manifest()["selection_policy"],
            trace.manifest()["selection_policy"]
        );
        let results = trace
            .events()
            .iter()
            .filter(|e| e.kind == "late-cleanup-result")
            .map(|e| e.data.clone())
            .collect::<Vec<_>>();
        assert!(
            results.iter().any(|e| e["accepted"] == true
                && e["tail_reloads"] == 10
                && e["tail_captures"] == 4),
            "{results:?}"
        );
        assert_eq!(base.bytes.len() - on.bytes.len(), 28);
        let before = &control.manifest()["work"];
        let after = &trace.manifest()["work"];
        for field in [
            "materializations",
            "parameter_home_trials",
            "cross_call_home_trials",
        ] {
            assert_eq!(before[field], after[field], "{field}");
        }
        let measurements = |work: &serde_json::Value| {
            ["layout_solves", "plan_layout_solves"].into_iter()
                .map(|site| work[site].as_u64().unwrap_or_default()).sum::<u64>()
        };
        assert_eq!(measurements(after), measurements(before) + 2);
        // BCS skips both inner arms. Its displacement shrinks by four
        // loads, independent of the two removed stores before the branch.
        let skip = |out: &actionc::codegen::CodegenOutput| {
            let start = out
                .routine_addresses
                .iter()
                .find(|r| r.name == "Evaluate")
                .unwrap()
                .address;
            let index = usize::from(start - 0x3000);
            let branch = out.bytes[index..]
                .windows(4)
                .find(|b| b[..3] == [0xc9, 2, 0xb0])
                .unwrap();
            branch[3]
        };
        assert_eq!(skip(&base) - skip(&on), 8);
        for name in ["Evaluate", "Arrange"] {
            let body = mir
                .split_once(&format!(" {name}\n"))
                .unwrap()
                .1
                .split("\nroutine ")
                .next()
                .unwrap();
            for reg in ["x", "y"] {
                assert!(!body.contains(&format!("  {reg} =.b load fixed_zp")));
            }
        }
        let (other, _, _) = compile(
            &source.replace('\n', "\r\n"),
            runtime,
            &Mir6502Config {
                enable_late_spill_pruning: true,
                enable_late_register_reuse: false,
                ..cfg.clone()
            },
        );
        assert_eq!(on.bytes, other.bytes);
    }
}

#[test]
fn cartridge_forwarding_respects_entry_proofs_and_cleanup_gates() {
    let source = include_str!("../fixtures/runtime/branching_tail_calls.act").replace("\r\n", "\n");
    let cfg = Mir6502Config::optimized();
    for (precise, loads) in [(true, 10), (false, 5)] {
        let (_, _, trace) = compile(
            &source,
            Runtime::ActionCart,
            &Mir6502Config {
                enable_precise_callee_entry_flags: precise,
                enable_scoped_storage_observation: false,
                ..cfg.clone()
            },
        );
        assert!(
            trace
                .events()
                .iter()
                .any(|e| e.kind == "late-cleanup-result"
                    && e.data["accepted"] == true
                    && e.data["tail_reloads"] == loads
                    && e.data["tail_captures"] == 0)
        );
    }
    let n = input(&source);
    for (peepholes, cleanup) in [(true, false), (false, true)] {
        let run = |enabled| {
            let config = Mir6502Config {
                enable_peepholes: peepholes,
                enable_late_private_store_cleanup: cleanup,
                enable_branching_tail_call_forwarding: enabled,
                ..cfg.clone()
            };
            let mut trace = Mir6502Trace::default();
            let result = mir6502::generate_output_with_trace(
                &n,
                0x3000,
                &config,
                Runtime::ActionCart,
                &mut trace,
            );
            assert!(!trace.events().iter().any(|e| e.kind == "tail-reload"));
            result
        };
        // Without peepholes some branches still have abstract conditions.
        // Forwarding must leave any existing diagnostics unchanged as well.
        let control = run(false);
        if peepholes {
            assert!(control.is_ok());
        }
        assert_eq!(control, run(true));
    }
}

#[test]
fn no_dispatcher_adds_no_cost_emission() {
    let source = include_str!("../fixtures/runtime/argument_staging.act").replace("\r\n", "\n");
    let mut config = Mir6502Config::optimized();
    config.enable_branching_tail_call_forwarding = false;
    let (control, _, before) = compile(&source, Runtime::ActionCart, &config);
    config.enable_branching_tail_call_forwarding = true;
    let (output, _, after) = compile(&source, Runtime::ActionCart, &config);
    assert_eq!(control, output);
    assert_eq!(
        before.manifest()["work"]["emission_invocations"],
        after.manifest()["work"]["emission_invocations"]
    );
    assert!(!after.events().iter().any(|e| e.kind == "tail-reload"));
}
