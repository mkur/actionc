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
    select::<OPTIMIZE_TRIALS>(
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
        (EXPENSIVE, vec!["declined-growth-budget"]),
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
            } else {
                assert!(decision.data["growth_bytes"].as_u64().unwrap() > 32);
            }
        }
        let manifest = session.manifest();
        let work = &manifest["work"];
        let count = |key: &str| work[key].as_u64().unwrap_or(0);
        let trials = outcomes.len() as u64;
        assert_eq!(count("inline_trials"), trials);
        assert_eq!(count("inline_baseline_materializations"), u64::from(trials > 0));
        assert_eq!(count("inline_candidate_materializations"), trials);
        assert_eq!(count("inline_replay_materializations"), 0);
        assert_eq!(count("inline_winner_reuses"), u64::from(trials > 0));
        assert_eq!(count("materializations"), 1 + trials);
        assert_eq!(
            reference.manifest()["work"]["materializations"],
            1 + trials + u64::from(trials > 0)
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
    let session = Mir6502Trace::default();
    inline_trial::<false>(&EXPENSIVE.replace("BYTE FUNC", "INLINE BYTE FUNC"), &session.context());
    assert!(!session.events().iter().any(|e| e.kind == "inline-growth-estimate"));
    assert!(
        session
            .events()
            .iter()
            .any(|e| e.kind == "inline-selection" && e.data["outcome"] == "applied")
    );
}
