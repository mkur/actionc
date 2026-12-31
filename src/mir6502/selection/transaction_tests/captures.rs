use super::*;

const TWO: &str = "BYTE index=$E0,result=$0680
    PROC Observe() result=9 RETURN
    PROC First(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=29 FI RETURN
    PROC Second(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=31 FI RETURN
    PROC Main() First($4567) Second($4568) RETURN";

fn trial_trace(trace: Trace, batch: bool) -> Trace {
    // Capture batching replays procedure tails on the original pool path.
    // Callee-first resolves these decisions before lowering.
    let mut t = budget(trace);
    t.initial_zp = true;
    t.policy = planning::Policy::Estimated;
    t.transaction
        .as_ref()
        .unwrap()
        .capture_batch
        .set(Some(batch));
    t
}

fn select(text: &str, trace: &Trace, origin: u16) -> PreparedProgram {
    let input = mir::lower_program(&source(text)).unwrap();
    Driver::new(true)
        .bounded(
            &[Family::Captured],
            None,
            input,
            &Mir6502Config::optimized(),
            origin,
            Runtime::Standalone,
            trace,
        )
        .unwrap()
}

fn decisions(session: &Mir6502Trace) -> Vec<serde_json::Value> {
    session
        .events()
        .iter()
        .filter(|e| e.kind == "procedure-capture")
        .map(|e| e.data.clone())
        .collect()
}

#[atari_test::case]
fn standalone_capture_batch_shares_one_pass() {
    for origin in [0x3000, 0x41c7] {
        let session = Mir6502Trace::default();
        let grouped = select(TWO, &trial_trace(session.context(), true), origin);
        let control = Mir6502Trace::default();
        let ordered = select(TWO, &trial_trace(control.context(), false), origin);
        assert!(ordered == grouped);
        let work = &session.manifest()["work"];
        assert_eq!(work["capture_batch_wins"], 1, "{work}");
        assert_eq!(work["procedure_tail_replays"], 1);
        assert_eq!(control.manifest()["work"]["procedure_tail_replays"], 2);
        let events = decisions(&session);
        assert_eq!(events, decisions(&control));
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e["accepted"] == true));

        let choice = grouped.choice.as_ref().unwrap();
        // A fresh fixed build must collect the same reservations, without
        // access to the procedure cache or the selected checkpoint.
        let mut independent = Trace::disabled();
        independent.initial_zp = true;
        let fresh = Driver::new(false)
            .fixed(
                choice.source.clone(),
                &choice.settings,
                origin,
                Runtime::Standalone,
                &independent,
            )
            .unwrap();
        assert!(fresh == grouped);
    }
}

#[atari_test::case]
fn standalone_capture_batch_counts_routines_and_keeps_dual_indirect() {
    let pair = "BYTE FUNC Pair(BYTE POINTER p,q) IF p^>q^ THEN RETURN(17) ELSE RETURN(29) FI";
    let two_sites = "BYTE FUNC Two(BYTE POINTER p,q) IF p^>q^ THEN RETURN(17) FI
        IF p^<=q^ THEN RETURN(29) FI RETURN(3)";
    for (body, expected) in [
        ("", 0),
        (pair, 0),
        (two_sites, 1),
        (
            "PROC Keep(BYTE POINTER p) IF index<=p^ THEN result=17 ELSE result=29 FI RETURN",
            1,
        ),
    ] {
        let text = format!("BYTE index=$E0,result=$0680\n{body}\nPROC Main() result=9 RETURN");
        let session = Mir6502Trace::default();
        let grouped = select(&text, &trial_trace(session.context(), true), 0x3000);
        let control = select(&text, &trial_trace(Trace::disabled(), false), 0x3000);
        assert!(grouped == control);
        assert!(session.manifest()["work"]["capture_batch_attempts"].is_null());
        assert_eq!(decisions(&session).len(), expected, "{body}");
    }

    let text = TWO.replace("PROC Main()", &format!("{pair}\nPROC Main()"));
    let session = Mir6502Trace::default();
    let grouped = select(&text, &trial_trace(session.context(), true), 0x3000);
    assert_eq!(session.manifest()["work"]["capture_batch_wins"], 1);
    assert_eq!(decisions(&session).len(), 2);
    let input = mir::lower_program(&source(&text)).unwrap();
    let pair = input.routines.iter().find(|r| r.name == "Pair").unwrap();
    assert!(grouped.choice.unwrap().source.routines.contains(pair));
}

const MIXED: &str = include_str!("../../../../fixtures/runtime/captured_comparison_batch.act");

#[atari_test::case]
fn standalone_capture_batch_restores_the_entering_plan() {
    let control = Mir6502Trace::default();
    let expected = select(TWO, &trial_trace(control.context(), false), 0x3000);
    for point in [
        "candidate-analysis",
        "candidate-contracts",
        "candidate-link",
        "capture-cost",
    ] {
        let session = Mir6502Trace::default();
        let trace = trial_trace(session.context(), true);
        let tx = trace.transaction.as_ref().unwrap();
        tx.fault.set(Some(point));
        let got = select(TWO, &trace, 0x3000);
        assert_eq!(tx.fault.get(), None, "{point}");
        assert!(got == expected, "{point}");
        assert_eq!(decisions(&session), decisions(&control), "{point}");
        let plans = tx.plans.borrow();
        assert_eq!(plans.len(), 1);
        assert!(plans[0].input() == (&*got, 0x3000));
        let w = &session.manifest()["work"];
        assert_eq!(w["capture_batch_fallbacks"], 1, "{point}");
        assert_eq!(w["procedure_tail_replays"], 3);
        assert_eq!(w["procedure_unique_expansions"], 2);
        assert!(w["capture_batch_wins"].is_null());
        assert_eq!(w["plan_layout_solves"], 1);
    }
}

#[atari_test::case]
fn standalone_capture_batch_keeps_a_profitable_sibling_through_placement() {
    let input = source(MIXED);
    let run = |batch| {
        let session = Mir6502Trace::default();
        let t = trial_trace(session.context(), batch);
        let out = mir::generate_request(
            &input,
            0x3000,
            &Mir6502Config::optimized(),
            Runtime::Standalone,
            &t,
        )
        .unwrap();
        let work = &session.manifest()["work"];
        assert_eq!(work["zp_verified_images"], 1, "{work}");
        assert!(work["zp_fallbacks"].is_null());
        assert_eq!(work["byte_encodings"], 1);
        assert_eq!(t.transaction.as_ref().unwrap().inline.borrow().len(), 1);
        assert_eq!(work["procedure_tail_replays"], if batch { 4 } else { 3 });
        if batch {
            assert_eq!(work["capture_batch_fallbacks"], 1, "{work}");
        }
        let captures = decisions(&session);
        assert_eq!(captures.len(), 2);
        assert_eq!(captures.iter().filter(|e| e["accepted"] == true).count(), 1);
        (out, captures)
    };
    assert!(run(true) == run(false));
}

#[atari_test::case]
fn standalone_capture_batch_ignores_trace_detail() {
    let input = source(TWO);
    let run = |t| {
        mir::generate_request(
            &input,
            0x3000,
            &Mir6502Config::optimized(),
            Runtime::Standalone,
            &trial_trace(t, true),
        )
    };
    let expected = run(Trace::disabled()).unwrap();
    let mut previous = None;
    for limit in [0, 8 << 20] {
        let session = Mir6502Trace::new(TraceOptions {
            max_bytes: limit,
            ..Default::default()
        });
        let actual = run(session.context());
        session.finish(&actual);
        assert!(actual.unwrap() == expected);
        let manifest = session.manifest();
        assert_eq!(
            manifest["status"],
            if limit == 0 { "truncated" } else { "complete" }
        );
        let work = &manifest["work"];
        assert_eq!(work["capture_batch_wins"], 1, "{work}");
        assert_eq!(work["zp_verified_images"], 1);
        assert_eq!(work["byte_encodings"], 1);
        if let Some(first) = previous.replace(work.clone()) {
            assert_eq!(first, *work);
        }
    }
}
