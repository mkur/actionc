use super::*;
use crate::{compiler::OptimizationGoal, runtime::Runtime};

fn scheduled(trace: Trace) -> Trace {
    let mut trace = ordered(trace, Some(Capture::default()));
    trace.callee_first = true;
    trace
}

#[test]
fn standalone_callee_first_size_relinks_once_per_group_and_checks_the_winner() {
    // Repeated indexed accesses, two long branches to a common exit and a
    // loop with a movable test each admit one linked group.
    let n = mir::selection::transaction_tests::source(&format!(
        "CARD POINTER table
         BYTE k=$600,a=$601 CARD out=$604,other=$606
         BYTE ARRAY flags(8192)=$8000
         CARD first=$610, stride=$612, j=$E4
         PROC Touch() k==+1 RETURN
         PROC Read() Touch() out=table(k) RETURN
         PROC Main() table=$70F1 Read() other=table(k) table(k)=out+1
           IF k#1 AND k#2 THEN {} FI a==+3
           j=first WHILE j<=8191 DO flags(j)=0 j==+stride OD
         RETURN",
        "a==+1 ".repeat(56)
    ));
    let cfg = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    let mut stock = Trace::disabled();
    stock.planned = true;
    let reference = mir::run_request(&n, 0x3000, &cfg, Runtime::Standalone, &stock).unwrap();
    for fault in [None, Some("late-conflict")] {
        let session = Mir6502Trace::default();
        let trace = scheduled(session.context());
        let tx = trace.transaction.as_ref().unwrap();
        tx.fault.set(fault);
        let out = mir::generate_request(&n, 0x3000, &cfg, Runtime::Standalone, &trace).unwrap();
        let w = &session.manifest()["work"];
        assert!(tx.fault.get().is_none());
        if fault.is_some() {
            assert_eq!(w["zp_fallbacks"], 1);
            assert!(out == reference);
        } else {
            assert_eq!(w["zp_verified_images"], 1);
            assert_eq!(w["materializations"], 1);
            assert_eq!(w["callee_first_visits"], n.routines.len());
            for pass in [
                "outline_trials",
                "branch_sharing_trials",
                "loop_layout_trials",
            ] {
                assert_eq!(w[pass], 1, "{pass}");
            }
            assert_eq!(w["plan_layout_solves"], 4);
            assert_eq!(w["byte_encodings"], 4);
        }
    }
}
