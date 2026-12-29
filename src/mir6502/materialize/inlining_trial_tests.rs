// With separate input and output storage the byte disjunction exceeds the
// automatic growth limit. Map is a profitable control with the same arity.
const EXPENSIVE: &str = "BYTE input,output BYTE FUNC Either(BYTE x) RETURN(x=3 OR x=9)
     PROC Main() output=Either(input) RETURN";
const MIXED: &str = "BYTE input,output
     BYTE FUNC Map(BYTE value)
       IF (value AND $80)#0 THEN RETURN((value LSH 1) XOR $1B) FI
     RETURN(value LSH 1)
     BYTE FUNC Either(BYTE x) RETURN(x=3 OR x=9)
     PROC Main() output=Map(input) output=Either(output) RETURN";

fn modern_trial_program(source: &str) -> MirProgram {
    use crate::{lexer, mir6502, nir, parser, semantic};
    let ast = parser::parse(&lexer::tokenize(source).unwrap()).unwrap();
    let model = semantic::analyze_with_options(&ast, semantic::SemanticOptions::modern()).unwrap();
    let raw = nir::lower_program(&semantic::ir::lower_program(&ast, &model));
    mir6502::lower_program(&nir::optimize_program(&raw).unwrap()).unwrap()
}

fn inline_trial<const OPTIMIZE_TRIALS: bool>(
    source: &str,
    trace: &crate::mir6502::trace::Trace,
) -> crate::mir6502::preparation::PreparedProgram {
    let program = modern_trial_program(source);
    let census = analyze(&program);
    select::<OPTIMIZE_TRIALS>(&crate::mir6502::selection::Driver::default(),
        program,
        census,
        &Mir6502Config::optimized(),
        0x3000,
        Runtime::Standalone,
        trace,
    )
    .unwrap()
}

#[test]
fn inline_trial_costs_and_returned_program_follow_the_winner() {
    use crate::mir6502::trace::{Mir6502Trace, TraceOptions};
    for (source, outcomes) in [
        (EXPENSIVE, vec!["declined-estimated-growth"]),
        (MIXED, vec!["applied", "declined-growth-budget"]),
        (SOURCE, vec!["applied"]),
        ("PROC Main() RETURN", vec![]),
    ] {
        let session = Mir6502Trace::default();
        let winner = inline_trial::<true>(source, &session.context());
        let reference = Mir6502Trace::default();
        let replayed = inline_trial::<false>(source, &reference.context());
        assert_eq!(winner, replayed);
        let decisions: Vec<_> =
            session.events().into_iter().filter(|e| e.kind == "inline-selection").collect();
        assert_eq!(
            decisions.iter().map(|e| e.data["outcome"].as_str().unwrap()).collect::<Vec<_>>(),
            outcomes
        );
        for decision in &decisions {
            let callee = RoutineId(decision.data["callee"].as_u64().unwrap() as _);
            let accepted = decision.data["outcome"] == "applied";
            assert_eq!(calls_to(&winner, callee), usize::from(!accepted));
            if accepted {
                assert!(decision.data["estimated_cycles_saved"].as_u64().unwrap() >= 4);
            } else if decision.data["outcome"] == "declined-estimated-growth" {
                assert!(decision.data["growth_bytes"].is_null());
            } else {
                assert!(decision.data["growth_bytes"].as_u64().unwrap() > 32);
            }
        }
        let manifest = session.manifest();
        let work = &manifest["work"];
        let count = |key: &str| work[key].as_u64().unwrap_or(0);
        let groups = outcomes.len() as u64;
        let early = u64::from(source == EXPENSIVE);
        let trials = groups - early;
        assert_eq!(count("inline_early_declines"), early);
        assert_eq!(count("inline_trials"), trials);
        assert_eq!(count("inline_baseline_materializations"), u64::from(groups > 0));
        assert_eq!(count("inline_candidate_materializations"), trials);
        assert_eq!(count("inline_replay_materializations"), 0);
        assert_eq!(count("inline_winner_reuses"), u64::from(groups > 0));
        assert_eq!(count("materializations"), 1 + trials);
        assert_eq!(
            reference.manifest()["work"]["materializations"],
            1 + groups + u64::from(groups > 0)
        );
        assert!(winner.checkpoint().is_some());
        let truncated = Mir6502Trace::new(TraceOptions { max_bytes: 1, ..Default::default() });
        let other = inline_trial::<true>(source, &truncated.context());
        assert_eq!(&truncated.manifest()["work"], work);
        assert_eq!(other, winner);
    }
}

#[test]
fn inline_estimate_distinguishes_dynamic_loads_from_simplifiable_calls() {
    use crate::mir6502::trace::Mir6502Trace;
    for (expr, sites) in [
        ("Either(input)", 1),
        ("Either(input) OR Either(input)", 2),
        ("Either(7)", 0),
        ("Either(input+1)", 0),
    ] {
        let session = Mir6502Trace::default();
        let source = EXPENSIVE.replace("Either(input)", expr);
        inline_trial::<false>(&source, &session.context());
        let events = session.events();
        let event = |name| &events.iter().find(|e| e.kind == name).unwrap().data;
        let estimate = event("inline-growth-estimate");
        if sites == 0 {
            assert!(estimate["estimated_growth_bytes"].is_null());
        } else {
            assert_eq!(estimate["sites"], sites);
            let growth = estimate["estimated_growth_bytes"].as_u64().unwrap();
            assert!(growth > estimate["allowance_bytes"].as_u64().unwrap());
            let actual = event("inline-selection");
            assert_eq!(actual["outcome"], "declined-growth-budget");
            assert!(growth <= actual["growth_bytes"].as_u64().unwrap());
        }
    }
    // Explicit requests always get measured. A shared-return callee is
    // faster than the numeric expression copied into the caller.
    for (enabled, expected) in [(false, "applied"), (true, "declined-non-improvement")] {
        let session = Mir6502Trace::default();
        let program = modern_trial_program(&EXPENSIVE.replace("BYTE FUNC", "INLINE BYTE FUNC"));
        let census = analyze(&program);
        let config = Mir6502Config { enable_boolean_returns: enabled, ..Mir6502Config::optimized() };
        let winner = select::<true>(&crate::mir6502::selection::Driver::default(),
            program, census, &config, 0x3000, Runtime::Standalone, &session.context(),
        ).unwrap();
        let events = session.events();
        assert!(!events.iter().any(|e| e.kind == "inline-growth-estimate"));
        assert_eq!(session.manifest()["work"]["inline_trials"], 1);
        let decision = events.iter().find(|e| e.kind == "inline-selection").unwrap();
        assert_eq!(decision.data["outcome"], expected);
        assert_eq!(calls_to(&winner, RoutineId(0)), usize::from(enabled));
    }
}

#[test]
fn inline_early_declines_preserve_the_search_window() {
    use crate::mir6502::trace::Mir6502Trace;
    // The final small leaf would win a full trial. Skipping the first
    // sixteen groups must not promote it into the search window.
    let mut source = String::from(
        "BYTE input,output BYTE FUNC Either(BYTE x) RETURN(x=3 OR x=9)
         BYTE FUNC Small(BYTE x) RETURN(x+1) ",
    );
    for n in 0..MAX_TRIALS {
        source.push_str(&format!("PROC Caller{n}() output=Either(input) RETURN "));
    }
    source.push_str("PROC Main() output=Small(input) RETURN");
    let session = Mir6502Trace::default();
    let result = inline_trial::<true>(&source, &session.context());
    let work = &session.manifest()["work"];
    assert_eq!(work["inline_early_declines"], MAX_TRIALS);
    assert!(work["inline_trials"].is_null());
    assert_eq!(work["materializations"], 1);
    assert_eq!(calls_to(&result, RoutineId(1)), 1);
    let events = session.events();
    let last = events.iter().rev().find(|e| e.kind == "inline-selection").unwrap();
    assert_eq!(last.data["callee"], 1);
    assert_eq!(last.data["outcome"], "declined-budget");
}

#[test]
fn inline_early_decline_still_allows_later_profitable_groups() {
    use crate::mir6502::trace::Mir6502Trace;
    let source = "BYTE a,b,c
        BYTE FUNC Either(BYTE x) RETURN(x=3 OR x=9)
        BYTE FUNC Small(BYTE x) RETURN(x+1)
        PROC Main() b=Either(a) c=Small(a) RETURN";
    let session = Mir6502Trace::default();
    let winner = inline_trial::<true>(source, &session.context());
    let control = inline_trial::<false>(source, &Mir6502Trace::default().context());
    assert_eq!(winner, control);
    assert_eq!(session.manifest()["work"]["inline_early_declines"], 1);
    assert_eq!(session.manifest()["work"]["inline_trials"], 1);
    assert_eq!(calls_to(&winner, RoutineId(0)), 1);
    assert_eq!(calls_to(&winner, RoutineId(1)), 0);
}

#[test]
fn speed_expands_an_automatic_group_after_the_estimate_and_replays_the_winner() {
    use crate::mir6502::trace::Mir6502Trace;
    let run = |optimized, goal| {
        let session = Mir6502Trace::default();
        let program = modern_trial_program("BYTE input=$600,output=$601 BYTE FUNC ShiftMix(BYTE x) RETURN((((((((((x LSH 5) XOR 1) RSH 5) XOR 2) LSH 5) XOR 3) RSH 5) XOR 4) LSH 5) XOR 5) PROC Main() output=ShiftMix(input) RETURN");
        let census = analyze(&program);
        let mut config = Mir6502Config::optimized();
        config.optimization_goal = goal;
        let f = if optimized { select::<true> } else { select::<false> };
        let winner = f(&crate::mir6502::selection::Driver::default(), program, census, &config, 0x3000, Runtime::Standalone, &session.context()).unwrap();
        let events: Vec<_> = session.events().into_iter()
            .filter(|e| e.kind.starts_with("inline-") || e.kind == "goal-comparison").collect();
        (winner, events)
    };
    let (control, _) = run(true, OptimizationGoal::Balanced);
    let (winner, events) = run(true, OptimizationGoal::Speed);
    assert_eq!(calls_to(&control, RoutineId(0)), 1);
    assert_eq!(calls_to(&winner, RoutineId(0)), 0, "{events:?}");
    assert_eq!(winner, run(false, OptimizationGoal::Speed).0);
}

#[test]
fn bounded_inline_trials_do_not_multiply_family_batches() {
    use crate::mir6502::selection::{Driver, Family};
    use crate::mir6502::trace::Trace;
    for source in [EXPENSIVE, MIXED, SOURCE, "PROC Main() RETURN"] {
        let p = modern_trial_program(source);
        let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
        let trace = Trace::with_counts(counts.clone());
        let fixed = Driver::new(true).bounded(&Family::ORDER, Some(analyze(&p)), p,
            &Mir6502Config::optimized(), 0x3000, Runtime::Standalone, &trace).unwrap();
        let reference = inline_trial::<true>(source, &Trace::disabled());
        assert_eq!(fixed.program, reference.program, "{source}");
        let work = counts.borrow();
        let n = |k| work.get(k).copied().unwrap_or(0);
        assert_eq!(n("core_entry_baseline"), 1);
        assert_eq!(n("core_entry_inline"), n("inline_trials"));
        assert_eq!(n("materializations"),
            1 + n("inline_trials") + n("selection_batches") + n("selection_restorations"));
        assert_eq!(n("inline_replay_materializations"), 0);
    }
}

#[test]
fn bounded_reports_use_only_the_winner_without_reopening_selection() {
    use crate::mir6502::{selection::{Driver, Family}, trace::Trace, MirPeepholeReportMode};
    use crate::mir6502::materialize::stats;
    let run = |mode| {
        let p = modern_trial_program(MIXED);
        let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
        let trace = Trace::with_counts(counts.clone());
        let config = Mir6502Config { peephole_report: mode, ..Mir6502Config::optimized() };
        let (output, text) = stats::capture(true, || Driver::new(true).bounded(
            &Family::ORDER, Some(analyze(&p)), p, &config, 0x3000, Runtime::Standalone, &trace,
        ).unwrap());
        let n = counts.borrow()["materializations"];
        (output.program, text, n)
    };
    stats::without_env_report(|| {
        let (quiet, none, calls) = run(MirPeepholeReportMode::Off);
        let (reported, text, report_calls) = run(MirPeepholeReportMode::Aggregate);
        assert!(none.is_empty());
        assert!(!text.is_empty());
        assert_eq!(quiet, reported);
        assert_eq!(calls, report_calls);
    });
}

#[test]
fn boolean_clone_preserves_result_slot_and_remapped_value() {
    use crate::mir6502::{
        analysis::boolean_returns::private_inputs,
        materialize::{boolean_returns, lower_block_arguments},
    };
    for requested in [false, true] {
        let text = if requested {
            EXPENSIVE.replace("BYTE FUNC", "INLINE BYTE FUNC")
        } else {
            EXPENSIVE.into()
        };
        let mut p = modern_trial_program(&text);
        let census = analyze(&p);
        expand_group(&mut p.routines[1], &census.leaves[&RoutineId(0)]).unwrap();
        let inputs = private_inputs(&p);
        let r = &mut p.routines[1];
        lower_block_arguments(r).unwrap();
        let mut stats = MirPeepholeStats::default();
        boolean_returns::expand_trees::<true>(r, &inputs, &mut stats);
        assert_eq!(
            stats.count_for(r.id, "boolean-value-selected"),
            1,
            "requested={requested} {:?} {r:?}",
            stats.aggregate_counts()
        );
        let join = r.blocks.iter().find(|b| !b.params.is_empty()).unwrap();
        let root = &MirValue::Def(MirDef::VTemp(join.params[0].dest));
        let ops = || r.blocks.iter().flat_map(|b| &b.ops);
        assert_eq!(ops().filter(|op|matches!(op,MirOp::Store{dst:MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))),src,..} if src==root)).count(),1);
        assert_eq!(
            ops()
                .filter(|op| matches!(
                    op,
                    MirOp::Load {
                        src: MirAddr::Direct(MirMem::Global { .. }),
                        ..
                    }
                ))
                .count(),
            1
        );
        assert_eq!(
            ops()
                .filter(|op| matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::Global { .. }),
                        ..
                    }
                ))
                .count(),
            1
        );
        assert_eq!(
            ops()
                .filter(|op| matches!(op,MirOp::Store{src,..}|MirOp::Move{src,..} if src==root))
                .count(),
            2
        );
    }
}
