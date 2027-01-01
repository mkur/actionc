const PAIR: &str = "BYTE input,output BYTE FUNC Either(BYTE x) RETURN(x=3 OR x=9)
     PROC Main() output=Either(input) RETURN";
// An eager XOR leaf exceeds the automatic budget independently of Boolean lowering.
const EXPENSIVE: &str = "BYTE input,output BYTE FUNC Parity(BYTE x) RETURN((x=3) XOR (x=9) XOR (x=11))
     PROC Main() output=Parity(input) RETURN";
const MIXED: &str = "BYTE input,output
     BYTE FUNC Map(BYTE value)
       IF (value AND $80)#0 THEN RETURN((value LSH 1) XOR $1B) FI
     RETURN(value LSH 1)
     BYTE FUNC Parity(BYTE x) RETURN((x=3) XOR (x=9) XOR (x=11))
     PROC Main() output=Map(input) output=Parity(output+1) RETURN";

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
    select::<OPTIMIZE_TRIALS, OPTIMIZE_TRIALS>(&crate::mir6502::selection::Driver::default(),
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

#[atari_test::case]
fn inline_estimate_distinguishes_dynamic_loads_from_simplifiable_calls() {
    use crate::mir6502::trace::Mir6502Trace;
    for (expr, sites) in [
        ("Parity(input)", 1),
        ("Parity(input) OR Parity(input)", 2),
        ("Parity(7)", 0),
        ("Parity(input+1)", 0),
    ] {
        let session = Mir6502Trace::default();
        let source = EXPENSIVE.replace("Parity(input)", expr);
        inline_trial::<false>(&source, &session.context());
        let events = session.events();
        let event = |name| &events.iter().find(|e| e.kind == name).unwrap().data;
        let estimate = event("inline-growth-estimate");
        if sites == 0 {
            assert!(estimate["estimated_growth_bytes"].is_null());
        } else {
            assert_eq!(estimate["sites"], sites);
            let growth = estimate["estimated_growth_bytes"].as_u64().unwrap();
            assert!(growth > estimate["allowance_bytes"].as_u64().unwrap(), "{estimate}");
            let actual = event("inline-selection");
            assert_eq!(actual["outcome"], "declined-growth-budget");
            assert!(growth <= actual["growth_bytes"].as_u64().unwrap());
        }
    }
    // Explicit requests always get measured under both lowering policies.
    for (enabled, expected) in [(false, "applied"), (true, "applied")] {
        let session = Mir6502Trace::default();
        let program = modern_trial_program(&PAIR.replace("BYTE FUNC", "INLINE BYTE FUNC"));
        let census = analyze(&program);
        let config = Mir6502Config { enable_boolean_returns: enabled, ..Mir6502Config::optimized() };
        let winner = select::<true, true>(&crate::mir6502::selection::Driver::default(),
            program, census, &config, 0x3000, Runtime::Standalone, &session.context(),
        ).unwrap();
        let events = session.events();
        assert!(!events.iter().any(|e| e.kind == "inline-growth-estimate"));
        assert_eq!(session.manifest()["work"]["inline_trials"], 1);
        let decision = events.iter().find(|e| e.kind == "inline-selection").unwrap();
        assert_eq!(decision.data["outcome"], expected);
        assert_eq!(calls_to(&winner, RoutineId(0)), usize::from(expected != "applied"));
    }
}

#[test]
fn inline_early_declines_preserve_the_search_window() {
    use crate::mir6502::trace::Mir6502Trace;
    // The final small leaf would win a full trial. Skipping the first
    // sixteen groups must not promote it into the search window.
    let mut source = String::from(
        "BYTE input,output BYTE FUNC Parity(BYTE x) RETURN((x=3) XOR (x=9) XOR (x=11))
         BYTE FUNC Small(BYTE x) RETURN(x+1) ",
    );
    for n in 0..MAX_TRIALS {
        source.push_str(&format!("PROC Caller{n}() output=Parity(input) RETURN "));
    }
    source.push_str("PROC Main() output=Small(input) RETURN");
    let session = Mir6502Trace::default();
    let result = inline_trial::<true>(&source, &session.context());
    assert_eq!(result, inline_trial::<false>(&source, &Mir6502Trace::default().context()));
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
        BYTE FUNC Parity(BYTE x) RETURN((x=3) XOR (x=9) XOR (x=11))
        BYTE FUNC Small(BYTE x) RETURN(x+1)
        PROC Main() b=Parity(a) c=Small(a) RETURN";
    let session = Mir6502Trace::default();
    let winner = inline_trial::<true>(source, &session.context());
    let control = inline_trial::<false>(source, &Mir6502Trace::default().context());
    assert_eq!(winner, control);
    assert_eq!(session.manifest()["work"]["inline_early_declines"], 1);
    assert_eq!(session.manifest()["work"]["inline_trials"], 1);
    assert_eq!(calls_to(&winner, RoutineId(0)), 1);
    assert_eq!(calls_to(&winner, RoutineId(1)), 0);
}

#[atari_test::case]
fn speed_expands_an_automatic_group_after_the_estimate_and_replays_the_winner() {
    use crate::mir6502::trace::Mir6502Trace;
    let run = |optimized, goal| {
        let session = Mir6502Trace::default();
        let program = modern_trial_program("BYTE input=$600,output=$601 BYTE FUNC ShiftMix(BYTE x) RETURN((((((((((x LSH 5) XOR 1) RSH 5) XOR 2) LSH 5) XOR 3) RSH 5) XOR 4) LSH 5) XOR 5) PROC Main() output=ShiftMix(input) RETURN");
        let census = analyze(&program);
        let mut config = Mir6502Config::optimized();
        config.optimization_goal = goal;
        let f = if optimized { select::<true, true> } else { select::<false, false> };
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

#[atari_test::case]
fn bounded_inline_trials_do_not_multiply_family_batches() {
    use crate::mir6502::selection::{Driver, Family};
    use crate::mir6502::trace::Trace;
    for source in [PAIR, EXPENSIVE, MIXED, SOURCE, "PROC Main() RETURN"] {
        let p = modern_trial_program(source);
        let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
        let trace = Trace::with_counts(counts.clone());
        let fixed = Driver::new(true).bounded(&Family::ORDER, Some(analyze(&p)), p,
            &Mir6502Config::optimized(), 0x3000, Runtime::Standalone, &trace).unwrap();
        let reference = inline_trial::<true>(source, &Trace::disabled());
        assert_eq!(*fixed, *reference, "{source}");
        let work = counts.borrow();
        let n = |k| work.get(k).copied().unwrap_or(0);
        assert_eq!(n("core_entry_baseline"), 1);
        assert_eq!(n("core_entry_inline"), n("inline_trials"));
        assert_eq!(n("materializations"),
            1 + n("inline_trials") + n("selection_batches") + n("selection_restorations"));
        assert_eq!(n("inline_replay_materializations"), 0);
    }
}

#[atari_test::case]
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
        (output.into_program(), text, n)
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
            PAIR.replace("BYTE FUNC", "INLINE BYTE FUNC")
        } else {
            PAIR.into()
        };
        let mut p = modern_trial_program(&text);
        let census = analyze(&p);
        expand_group(&mut p.routines[1], &census.leaves[&RoutineId(0)]).unwrap();
        let inputs = private_inputs(&p);
        let r = &mut p.routines[1];
        lower_block_arguments(r).unwrap();
        let mut stats = MirPeepholeStats::default();
        boolean_returns::expand(r, &inputs, &mut stats);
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

#[test]
fn shared_boolean_clones_reach_the_linked_trial_for_every_dynamic_site() {
    use crate::mir6502::trace::Mir6502Trace;
    for (expr, sites) in [("Either(input)", 1), ("Either(input) OR Either(input)", 2)] {
        let source = PAIR.replace("Either(input)", expr);
        let session = Mir6502Trace::default();
        let winner = inline_trial::<true>(&source, &session.context());
        let reference = inline_trial::<false>(&source, &Mir6502Trace::default().context());
        assert_eq!(winner, reference);
        let events = session.events();
        let event = |name| &events.iter().find(|e| e.kind == name).unwrap().data;
        let estimate = event("inline-growth-estimate");
        let actual = event("inline-selection");
        assert_eq!(estimate["sites"], sites);
        assert_eq!(
            estimate["estimated_growth_bytes"],
            17 * sites,
            "{estimate} {actual}"
        );
        let expected = if sites == 1 {
            "applied"
        } else {
            "declined-non-improvement"
        };
        assert_eq!(actual["outcome"], expected, "{expr} {actual}");
        assert_eq!(
            calls_to(&winner, RoutineId(0)),
            if sites == 1 { 0 } else { 2 }
        );
        let work = &session.manifest()["work"];
        assert_eq!(work["inline_trials"], 1);
        assert_eq!(work["materializations"], 2);
        assert_eq!(work["inline_winner_reuses"], 1);
        assert!(work["inline_early_declines"].is_null());
    }
}

#[test]
fn clone_estimate_requires_result_transport_at_every_site() {
    use crate::mir6502::analysis::boolean_returns::clone_leaf_count;
    let mut p =
        modern_trial_program(&PAIR.replace("Either(input)", "Either(input) OR Either(input)"));
    let census = analyze(&p);
    let leaf = &census.leaves[&RoutineId(0)];
    let caller = &mut p.routines[1];
    assert_eq!(clone_leaf_count(leaf, caller), Some(2));
    let result = caller
        .blocks
        .iter_mut()
        .flat_map(|b| &mut b.ops)
        .filter_map(|op| {
            if let MirOp::Call { result, .. } = op {
                Some(result)
            } else {
                None
            }
        })
        .nth(1)
        .unwrap();
    *result = None;
    assert_eq!(clone_leaf_count(leaf, caller), None);
}

const PICK: &str = "BYTE raw=$0600,result=$0601
    BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI RETURN(9)
    PROC Main() IF Pick(raw)=3 THEN result=5 FI RETURN";
const COLOR_PICK: &str = "TYPE Color=ENUM [Red=3 Blue=9]
    BYTE raw=$0600,result=$0601
    Color FUNC Pick(BYTE x) IF x=3 THEN RETURN(Color.Red) FI RETURN(Color.Blue)
    PROC Main() IF Pick(raw)=Color.Red THEN result=5 FI RETURN";
const TEST_BRANCH: &str = "BYTE raw,result BYTE FUNC Test(BYTE x) RETURN(x=22 OR x=23)
    PROC Main() IF Test(raw)=0 THEN result=5 FI RETURN";

#[test]
fn direct_unsigned_byte_pairs() {
    use MirCompareOp::*;
    for a in 0..=u8::MAX {
        for b in 0..=u8::MAX {
            for (op, expected) in [
                (Eq, a == b),
                (Ne, a != b),
                (Ge, a >= b),
                (Gt, a > b),
                (Le, a <= b),
                (Lt, a < b),
            ] {
                for (literal, byte, reversed) in [(b, a, false), (a, b, true)] {
                    assert_eq!(
                        direct::Comparison {
                            op,
                            literal,
                            reversed
                        }
                        .evaluate(byte),
                        expected
                    );
                }
            }
        }
    }
}

fn direct_match(source: &str) -> Option<(usize, usize, Vec<u8>)> {
    let program = modern_trial_program(source);
    let census = analyze(&program);
    let leaf = census.leaves.get(&RoutineId(0))?;
    let plan = direct::plan(program.routines.last()?, leaf)?;
    let bytes = plan
        .sites
        .values()
        .next()?
        .exits
        .iter()
        .map(|e| e.byte)
        .collect();
    Some((plan.sites.len(), plan.tree.map_or(0, |(_, n)| n), bytes))
}

#[test]
fn direct_proof_covers_known_exits_and_all_sites() {
    for s in [PICK, COLOR_PICK] {
        assert_eq!(direct_match(s), Some((1, 0, vec![3, 9])));
    }
    assert_eq!(
        direct_match(&PICK.replace("Pick(raw)=3", "5>Pick(raw)")),
        Some((1, 0, vec![3, 9]))
    );
    let triple = PICK
        .replace("BYTE FUNC", "INLINE BYTE FUNC")
        .replace("RETURN(9)", "IF x=9 THEN RETURN(9) FI RETURN(255)")
        .replace("Pick(raw)=3", "Pick(raw)<10");
    assert_eq!(direct_match(&triple), Some((1, 0, vec![3, 9, 255])));
    assert_eq!(
        direct_match(&triple.replace("RETURN(9)", "RETURN(3)")),
        Some((1, 0, vec![3, 3, 255]))
    );
    assert!(direct_match(&triple.replace("INLINE ", "")).is_none());
    for (tree, n) in [
        ("x=3", 1),
        ("x=22 OR x=23", 2),
        ("(x=22 OR x=23) AND x<128", 3),
    ] {
        let s = TEST_BRANCH
            .replace("x=22 OR x=23", tree)
            .replace("BYTE FUNC", "INLINE BYTE FUNC");
        assert_eq!(direct_match(&s), Some((1, n, vec![0, 1])));
        let two = s.replace("FI RETURN", "FI IF Test(result)#0 THEN raw=0 FI RETURN");
        assert_eq!(direct_match(&two), Some((2, n, vec![0, 1])));
    }
    for s in [
        PICK.replace("RETURN(9)", "RETURN(x)"),
        PICK.replace("Pick(raw)=3", "Pick(raw)=raw"),
        PICK.replace("Pick(raw)=3", "Pick(raw)<10"),
        PICK.replace("result=5", "result=Pick(raw)"),
        TEST_BRANCH.replace("x=22 OR x=23", "x AND 7"),
        TEST_BRANCH.replace("Test(raw)=0", "(Test(raw) OR Test(result))=0"),
    ] {
        assert!(direct_match(&s).is_none(), "{s}");
    }
}

#[test]
fn direct_rejects_bad_flow_and_result_contracts() {
    let p = modern_trial_program(TEST_BRANCH);
    let census = analyze(&p);
    let leaf = &census.leaves[&RoutineId(0)];
    let caller = p.routines.last().unwrap();
    let plan = direct::plan(caller, leaf).unwrap();
    let s = plan.sites.values().next().unwrap();
    let mut bad = leaf.clone();
    bad.routine.direct_result_abi = None;
    assert!(direct::plan(caller, &bad).is_none());
    for case in 0..6 {
        let mut r = caller.clone();
        let b = &mut r.blocks[0];
        let op = b.ops[0].clone();
        match case {
            0 => b.ops.insert(s.index + 1, op),
            1 => b.ops.insert(0, op),
            2 => {
                if let MirOp::Compare { signed, .. } = &mut b.ops[s.index + 1] {
                    *signed = true;
                }
            }
            3 => {
                if let MirTerminator::Branch { then_edge, .. } = &mut b.terminator {
                    then_edge.args.push(MirEdgeArg {
                        value: MirValue::Def(MirDef::VTemp(s.result)),
                        width: MirWidth::Byte,
                    });
                }
            }
            4 => {
                if let MirOp::Call {
                    result: Some(out), ..
                } = &mut b.ops[s.index]
                {
                    out.home = MirResultHome::ReturnSlot { offset: 1 };
                }
            }
            _ => r.blocks[1].ops.insert(
                0,
                MirOp::Binary {
                    dst: MirDef::VTemp(MirTempId(101)),
                    op: MirBinaryOp::Add,
                    left: MirValue::ConstU8(0),
                    right: MirValue::ConstU8(1),
                    carry_in: Some(MirCarryIn::FromPrevious),
                    carry_out: MirCarryOut::Ignore,
                    width: MirWidth::Byte,
                },
            ),
        }
        assert!(direct::plan(&r, leaf).is_none(), "{case}");
    }
}

#[test]
fn direct_expansion_keeps_private_writes_and_plain_tests() {
    for s in [
        PICK.to_owned(),
        COLOR_PICK.to_owned(),
        TEST_BRANCH.to_owned(),
        TEST_BRANCH.replace("result=5", "result=5 FI IF Test(result)#0 THEN raw=1"),
        TEST_BRANCH.replace(
            "IF Test(raw)=0 THEN result=5 FI",
            "WHILE Test(raw)=0 DO raw==+1 OD",
        ),
        PICK.replace("BYTE FUNC", "INLINE BYTE FUNC")
            .replace("RETURN(9)", "IF x=9 THEN RETURN(9) FI RETURN(255)")
            .replace("Pick(raw)=3", "Pick(raw)<10"),
    ] {
        let p = modern_trial_program(&s);
        let census = analyze(&p);
        let leaf = &census.leaves[&RoutineId(0)];
        let r = p.routines.last().unwrap();
        let plan = direct::plan(r, leaf).unwrap();
        let mut candidate = p.clone();
        let c = candidate.routines.last_mut().unwrap();
        let expansion = expand_planned(c, leaf, Some(&plan)).unwrap();
        assert!(direct::valid(r, c, &plan), "{s}");
        assert!(caller_supported(c));
        assert_eq!(expansion.sites, plan.sites.len());
        assert_eq!(c.blocks.len(), expansion.origins.len());
        for (block, site) in &plan.sites {
            let region: Vec<_> = c
                .blocks
                .iter()
                .filter(|b| expansion.origins[&b.id] == *block)
                .collect();
            let ops = region.iter().flat_map(|b| &b.ops);
            assert!(!ops.clone().any(|op| matches!(op, MirOp::Call { .. })));
            assert_eq!(
                ops.clone()
                    .filter(|op| matches!(op, MirOp::Compare { .. }))
                    .count(),
                leaf.routine
                    .blocks
                    .iter()
                    .flat_map(|b| &b.ops)
                    .filter(|op| matches!(op, MirOp::Compare { .. }))
                    .count()
            );
            for e in &site.exits {
                assert!(region.iter().any(|b| b.terminator
                    == MirTerminator::Jump(MirEdge::plain(e.target))
                    && b.ops.last().and_then(return_store) == Some(&MirValue::ConstU8(e.byte))));
            }
        }
        crate::mir6502::verify_program(&candidate, MirPhase::PreMaterialization).unwrap();
        let mut exhausted = r.clone();
        exhausted.temps.push(MirTemp {
            id: MirTempId(u32::MAX),
        });
        assert!(expand_planned(&mut exhausted, leaf, Some(&plan)).is_err());
    }
}

#[test]
fn direct_linked_choice_matches_unpruned_search() {
    use crate::mir6502::trace::Mir6502Trace;
    for s in [
        PICK,
        COLOR_PICK,
        TEST_BRANCH,
        "BYTE raw,result BYTE FUNC Test(BYTE x) RETURN(x=3)
        BYTE FUNC Other(BYTE y) RETURN(y<9)
        PROC Main() IF Test(raw)=1 THEN result=4 FI IF Other(raw)=0 THEN result=5 FI RETURN",
    ] {
        let trial = Mir6502Trace::default();
        let selected = inline_trial::<true>(s, &trial.context());
        let control = Mir6502Trace::default();
        assert_eq!(selected, inline_trial::<false>(s, &control.context()));
        let decisions = |t: &Mir6502Trace| {
            t.events()
                .into_iter()
                .filter(|e| e.kind == "inline-selection")
                .map(|e| e.data)
                .collect::<Vec<_>>()
        };
        let choices = decisions(&trial);
        assert_eq!(choices, decisions(&control));
        assert!(
            choices[0]["outcome"] == "applied"
                && choices.len() == s.matches("BYTE FUNC").count().max(1),
            "{s} {choices:?}"
        );
    }
}

fn proved_exits(source: &str, caller: usize) -> Vec<(u8, bool)> {
    let mut p = modern_trial_program(source);
    let census = analyze(&p);
    let leaf = &census.leaves[&RoutineId(0)];
    let mut plan = direct::plan(&p.routines[caller], leaf).unwrap();
    observation::prove(
        &p,
        p.routines[caller].id,
        &census,
        0x3000,
        &mut plan,
        &crate::mir6502::trace::Trace::disabled(),
    );
    let mut r = p.routines[caller].clone();
    expand_planned(&mut r, leaf, Some(&plan)).unwrap();
    assert!(direct::valid(&p.routines[caller], &r, &plan));
    let decisions = plan
        .sites
        .values()
        .flat_map(|s| &s.exits)
        .map(|e| (e.byte, e.omit()))
        .collect();
    p.routines[caller] = r;
    crate::mir6502::verify_program(&p, MirPhase::PreMaterialization).unwrap();
    decisions
}

#[test]
fn direct_overwrite_is_required_before_any_observation() {
    let probe = |body: &str| {
        format!(
            "BYTE raw=$600,result=$601,slot=$A0 CARD pair=$9F
        BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI RETURN(9)
        PROC Main() IF Pick(raw)=3 THEN {body} ELSE slot=8 FI RETURN"
        )
    };
    for (body, omit) in [
        ("slot=6", true),
        ("pair=700", true),
        ("result=slot slot=6", false),
        ("slot==+1", false),
        ("IF raw=4 THEN slot=6 FI", false),
        ("IF raw#5 THEN slot=6 ELSE slot=7 FI", true),
        ("result=pair RSH 8 slot=6", false),
        ("WHILE raw#0 DO raw==-1 OD slot=7", false),
        ("WHILE raw#0 DO result=slot OD slot=7", false),
    ] {
        assert_eq!(
            proved_exits(&probe(body), 1),
            [(3, omit), (9, true)],
            "{body}"
        );
    }
    let indirect = probe("result=ptr^ slot=6").replace("CARD pair", "BYTE POINTER ptr CARD pair");
    assert_eq!(proved_exits(&indirect, 1), [(3, false), (9, true)]);
    let shared = probe("result=slot")
        .replace("BYTE FUNC", "INLINE BYTE FUNC")
        .replace("RETURN(9)", "IF x=9 THEN RETURN(9) FI RETURN(255)")
        .replace("Pick(raw)=3", "Pick(raw)<10");
    assert_eq!(
        proved_exits(&shared, 1),
        [(3, false), (9, false), (255, true)]
    );
    let looped = probe("result=slot").replace(
        "IF Pick(raw)=3 THEN result=slot ELSE slot=8 FI",
        "DO IF Pick(raw)=3 THEN raw==-1 FI IF Pick(result)=3 THEN result==+1 FI OD",
    );
    assert!(proved_exits(&looped, 1).iter().all(|(_, omitted)| !omitted));
}

#[test]
fn direct_selected_overwrites_drop_only_private_stores() {
    use crate::mir6502::trace::Mir6502Trace;
    for s in [PICK, TEST_BRANCH] {
        let source = format!(
            "BYTE slot=$A0 {}",
            s.replace("result=5 FI", "result=5 FI slot=77")
        );
        let session = Mir6502Trace::default();
        let selected = inline_trial::<true>(&source, &session.context());
        let events = session.events();
        let proposal = events
            .iter()
            .find(|e| e.kind == "inline-expansion")
            .unwrap();
        assert!(
            proposal.data["routes"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["write"] == false),
            "{proposal:?}"
        );
        assert_eq!(calls_to(&selected, RoutineId(0)), 0, "{source}");
        let image = Image::build(&selected, 0x3000).unwrap();
        let stores = |owner| {
            image
                .blocks
                .iter()
                .filter(|(r, _, _)| *r == owner)
                .map(|(_, _, range)| {
                    image.bytes[range.clone()]
                        .windows(2)
                        .filter(|bytes| *bytes == [0x85, 0xa0])
                        .count()
                })
                .sum::<usize>()
        };
        assert_eq!(stores(RoutineId(1)), 1);
        assert_eq!(stores(RoutineId(0)), 2);
    }
}

#[test]
fn direct_overwrite_walk_checks_every_call_and_return_context() {
    let source = |inside: &str, main: &str| {
        format!(
            "BYTE raw=$600,result=$601,slot=$A0
        BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI RETURN(9)
        PROC Pass() result=7 RETURN
        BYTE FUNC Observe() result=slot RETURN(5)
        BYTE FUNC Independent() result=7 RETURN(5)
        PROC Check() IF Pick(raw)=3 THEN result=5 FI {inside} RETURN
        PROC Tail() Check() RETURN
        PROC Main() {main} RETURN"
        )
    };
    for (inside, main, omit) in [
        ("", "Tail() slot=5", true),
        ("", "Tail() result=slot slot=5", false),
        (
            "",
            "IF raw=0 THEN Tail() slot=3 ELSE Check() slot=7 FI",
            true,
        ),
        (
            "",
            "IF raw=0 THEN Tail() slot=3 ELSE Check() result=slot FI",
            false,
        ),
        ("Pass()", "Tail() slot=6", true),
        ("Pass()", "Tail() result=slot", false),
        ("result=Observe()", "Tail() slot=6", false),
        ("result=Independent()", "Tail() result=slot", true),
        ("", "Tail() result=slot", false),
        ("", "CARD ptr=$604 ptr=@Check Tail() slot=7", false),
    ] {
        let s = source(inside, main);
        assert_eq!(
            proved_exits(&s, 4),
            [(3, omit), (9, omit)],
            "{inside} {main}"
        );
    }
    let deep = source("", "Tail() slot=6")
        .replace(
            "PROC Main()",
            &format!(
                "{} PROC Main()",
                (0..10)
                    .map(|i| format!(
                        "PROC F{i}() {}() RETURN ",
                        if i == 0 {
                            "Tail".into()
                        } else {
                            format!("F{}", i - 1)
                        }
                    ))
                    .collect::<String>()
            ),
        )
        .replace("Main() Tail()", "Main() F9()");
    assert!(proved_exits(&deep, 4).iter().all(|(_, omitted)| !omitted));
    let loop_call = source("", "Tail() slot=7").replace(
        "PROC Tail() Check()",
        "PROC Tail() Check() IF raw=4 THEN Tail() FI",
    );
    assert!(
        proved_exits(&loop_call, 4)
            .iter()
            .all(|(_, omitted)| !omitted)
    );
}

#[test]
fn direct_later_callee_cannot_justify_an_earlier_omission() {
    let source="BYTE raw=$600,result=$601,slot=$A0
        BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI RETURN(9)
        BYTE FUNC Other(BYTE y) RETURN(y<9)
        PROC Main() IF Pick(raw)=3 THEN result=5 FI IF Other(raw)=0 THEN result=7 FI slot=77 RETURN";
    assert_eq!(proved_exits(source, 2), [(3, false), (9, false)]);
}

mod size_admission {
    use super::*;
    use crate::mir6502::trace::{Mir6502Trace, Trace, TraceOptions};
    use crate::nir;

    fn linked(body: &str, action: &str, hint: &str) -> nir::NirProgram {
        let source = format!(
            "TYPE Item=VARIANT [NONE SOME [BYTE value]]
             BYTE input=$6FF,out=$600
             {hint} BYTE FUNC F(BYTE n) RETURN({body})
             Item FUNC Apply(Item itemValue BYTE FUNC POINTER cb(BYTE n))
               CASE itemValue OF
                 WHEN Item.SOME(v) THEN {action}
                 WHEN Item.NONE THEN RETURN(itemValue)
               ESAC
             PROC Main()
               LET x=Apply(Item.SOME(input),@F)
               CASE x OF
                 WHEN Item.SOME(v) THEN out=v
                 WHEN Item.NONE THEN out=0
               ESAC
             RETURN"
        );
        lower(&source)
    }

    fn lower(source: &str) -> nir::NirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let raw = nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let mut program = nir::optimize_program(&raw).unwrap();
        nir::known_callbacks::resolve(&mut program, &Default::default()).unwrap();
        program
    }

    const MAP: &str = "RETURN(Item.SOME(cb(v)))";
    const FILTER: &str = "IF cb(v) THEN RETURN(itemValue) FI RETURN(Item.NONE)";

    fn run<const PRUNE: bool>(
        program: &MirProgram,
        trace: &Trace,
    ) -> crate::mir6502::preparation::PreparedProgram {
        let mut config = Mir6502Config::optimized();
        config.optimization_goal = OptimizationGoal::Size;
        select::<true, PRUNE>(
            &crate::mir6502::selection::Driver::default(),
            program.clone(),
            analyze(program),
            &config,
            0x3000,
            Runtime::Standalone,
            trace,
        )
        .unwrap()
    }

    #[atari_test::case]
    fn size_admission_matches_full_trials_with_and_without_tracing() {
        for (body, action, hint, skip) in [
            ("n+1", MAP, "", true),
            ("n<10", FILTER, "", true),
            ("n+1", MAP, "INLINE", false),
            ("n#0", FILTER, "", false),
            ("n AND 15", FILTER, "", false),
            ("n LSH 2", MAP, "", false),
        ] {
            let program = crate::mir6502::lower_program(&linked(body, action, hint)).unwrap();
            let trace = Mir6502Trace::default();
            let winner = run::<true>(&program, &trace.context());
            let reference = run::<false>(&program, &Trace::disabled());
            assert_eq!(winner, reference, "{hint} {body}");
            let work = &trace.manifest()["work"];
            let count = |key: &str| work[key].as_u64().unwrap_or(0);
            assert_eq!(
                count("inline_size_declines"),
                u64::from(skip),
                "{hint} {body}"
            );
            assert_eq!(count("inline_trials"), u64::from(!skip), "{hint} {body}");
            if skip {
                let events = trace.events();
                let decision = events
                    .iter()
                    .find(|e| e.kind == "inline-selection")
                    .unwrap();
                assert_eq!(decision.data["outcome"], "declined-size-prediction");
                assert!(decision.data["growth_bytes"].is_null());
                assert_eq!(count("inline_candidate_materializations"), 0);
                let truncated = Mir6502Trace::new(TraceOptions {
                    max_bytes: 0,
                    ..Default::default()
                });
                assert_eq!(run::<true>(&program, &truncated.context()), reference);
                assert_eq!(truncated.manifest()["work"]["inline_size_declines"], 1);
                assert_eq!(run::<true>(&program, &Trace::disabled()), reference);
            }
        }
    }
    #[atari_test::case]
    fn size_admission_preserves_later_winners_and_the_last_trial_slot() {
        for slots in [1, MAX_TRIALS] {
            let mut source = String::from(
                "TYPE Item=VARIANT [NONE SOME [BYTE value]]
                BYTE input=$6FF,out=$600
                BYTE FUNC F(BYTE n) RETURN(n+1)
                PROC Ping() RETURN ",
            );
            for i in 0..slots {
                source.push_str(&format!(
                    "Item FUNC Apply{i}(Item arg BYTE FUNC POINTER cb(BYTE n))
                    CASE arg OF
                      WHEN Item.SOME(v) THEN {MAP}
                      WHEN Item.NONE THEN RETURN(arg)
                    ESAC "
                ));
            }
            // Give the final small call an independently measurable caller.
            // Timing the entire aggregate-building Main would be uncertain.
            source.push_str("PROC Later() Ping() out=input RETURN PROC Main() ");
            for i in 0..slots {
                source.push_str(&format!("LET x{i}=Apply{i}(Item.SOME(input),@F) "));
            }
            source.push_str("Later() RETURN");
            let program = crate::mir6502::lower_program(&lower(&source)).unwrap();
            let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
            let winner = run::<true>(&program, &Trace::with_counts(counts.clone()));
            let counts = counts.borrow();
            assert_eq!(
                counts.get("inline_size_declines").copied().unwrap_or(0),
                slots
            );
            assert_eq!(
                calls_to(&winner, RoutineId(1)),
                usize::from(slots == MAX_TRIALS)
            );
        }
    }

    #[atari_test::case]
    fn size_admission_keeps_a_branch_that_can_drop_a_public_write() {
        let input = lower(
            "TYPE Item=VARIANT [NONE SOME [BYTE value]]
             TYPE Score=VARIANT [NONE SOME [CARD value]]
             BYTE input=$6FF
             CARD out=$600
             BYTE FUNC Keep(BYTE v) RETURN(v<10)
             CARD FUNC Points(BYTE v) RETURN(CARD(v)+256)
             Score FUNC ScoreOf(Item itemValue)
               CASE itemValue OF
                 WHEN Item.SOME(v) THEN
                   IF Keep(v) THEN RETURN(Score.SOME(Points(v))) FI
                 WHEN Item.NONE THEN
               ESAC
             RETURN(Score.NONE)
             PROC Main()
               LET x=ScoreOf(Item.SOME(input))
               CASE x OF
                 WHEN Score.SOME(v) THEN out=v
                 WHEN Score.NONE THEN out=0
               ESAC
             RETURN",
        );
        let program = crate::mir6502::lower_program(&input).unwrap();
        let session = Mir6502Trace::default();
        let winner = run::<true>(&program, &session.context());
        assert_eq!(winner, run::<false>(&program, &Trace::disabled()));
        assert_eq!(calls_to(&winner, RoutineId(0)), 0);
        let events = session.events();
        let expansion = events
            .iter()
            .find(|e| e.kind == "inline-expansion")
            .unwrap();
        assert_eq!(expansion.data["form"], "boolean");
        assert!(
            expansion.data["routes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["write"] == false)
        );
    }

    #[atari_test::case]
    fn size_admission_keeps_smaller_images_and_faster_ties() {
        let config = Mir6502Config {
            optimization_goal: OptimizationGoal::Size,
            ..Mir6502Config::optimized()
        };
        for (expr, expected) in [("n#0", -1), ("n AND 15", 0)] {
            let mut trace = Mir6502Trace::default();
            crate::mir6502::generate_output_with_trace(
                &linked(expr, FILTER, ""),
                0x3000,
                &config,
                Runtime::Standalone,
                &mut trace,
            )
            .unwrap();
            let events = trace.events();
            let costs: Vec<_> = events
                .iter()
                .filter(|e| e.kind == "goal-comparison" && e.data["selector"] == "inline")
                .map(|e| &e.data)
                .collect();
            assert_eq!(costs.len(), 2, "{expr} {costs:?}");
            assert_eq!(costs[1]["image_delta"], expected, "{expr} {costs:?}");
            assert_eq!(costs[1]["reason"], "applied", "{expr} {costs:?}");
        }
    }
}
