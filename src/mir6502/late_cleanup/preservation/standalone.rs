use super::*;
use crate::mir6502::{
    selection::planning::Policy,
    selection::transaction_tests::source,
    trace::{Mir6502Trace, TraceOptions},
};

pub(super) fn baseline() -> MirProgram {
    crate::mir6502::lower_program(&source("PROC Main() RETURN")).unwrap()
}

pub(super) fn request(mut trace: Trace) -> Trace {
    trace.policy = Policy::Strict;
    trace.planned = true;
    trace.transaction = Some(Default::default());
    trace
}

#[test]
fn standalone_validation_counts_failed_attempts_without_a_journal() {
    for budget in [None, Some(0), Some(65536)] {
        let session = Mir6502Trace::new(TraceOptions {
            max_bytes: budget.unwrap_or_default(),
            ..Default::default()
        });
        let counts = std::rc::Rc::default();
        let trace = request(if budget.is_some() {
            session.context()
        } else {
            Trace::with_counts(std::rc::Rc::clone(&counts))
        });
        {
            let _report = validation::Report(&trace);
            let mut proof = Preservation::new(true);
            proof.start_history(&trace);
            proof
                .select(Family::CheckedRanges, baseline(), |mut p| {
                    p.routines.pop();
                    Ok(p)
                })
                .unwrap();
            for t in [&trace, &Trace::disabled()] {
                assert_eq!(
                    proof.validate(
                        &MirPhysicalMemory::default(),
                        None,
                        &Mir6502Config::optimized(),
                        0x3000,
                        t
                    ),
                    Err(Family::CheckedRanges)
                );
            }
        }
        for key in ["rewrite_validation_checks", "rewrite_validation_fresh"] {
            if budget.is_some() {
                assert_eq!(session.manifest()["work"][key], 2);
            } else {
                assert_eq!(counts.borrow()[key], 2);
            }
        }
    }
}
