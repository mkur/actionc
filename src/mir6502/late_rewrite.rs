//! A late selector can run discovery, exit checks and replay against the
//! same source. Only plain rewrite summaries follow that immutable borrow.
//! The replay's physical layout and local snapshots are always independent.
use super::{ir::MirReg, LateProgram, MirProgram, RoutineId, analysis::known_callees::MirKnownCalleeSummaries};
use std::{cell::OnceCell, collections::BTreeSet};

pub(super) struct RewriteInput<'a> {
    program: &'a MirProgram,
    summaries: OnceCell<MirKnownCalleeSummaries>,
}

impl<'a> RewriteInput<'a> {
    pub fn new(program: &'a MirProgram) -> Self {
        Self {
            program,
            summaries: OnceCell::new(),
        }
    }

    pub fn program(&self) -> &'a MirProgram {
        self.program
    }

    pub fn summaries(&self) -> &MirKnownCalleeSummaries {
        self.summaries
            .get_or_init(|| MirKnownCalleeSummaries::analyze_for_rewriting(self.program))
    }
}

/// A partial rollback consumes the checked trial before changing any routine.
/// The mixed candidate must earn its own verification at the original origin.
pub(super) fn restore_proposal(
    baseline: &LateProgram,
    trial: LateProgram,
    affected: &BTreeSet<RoutineId>,
    accepted: &BTreeSet<RoutineId>,
) -> LateProgram {
    let mut mixed = trial.into_program();
    restore_rejected(baseline.program(), &mut mixed, affected, accepted);
    baseline.proposal(mixed)
}

/// Reverting even one routine ends both proposal borrows. Callers create
/// fresh inputs for the resulting program before checking its final layout.
pub(super) fn restore_rejected(
    baseline: &MirProgram,
    proposal: &mut MirProgram,
    affected: &BTreeSet<RoutineId>,
    accepted: &BTreeSet<RoutineId>,
) {
    for routine in &mut proposal.routines {
        if affected.contains(&routine.id) && !accepted.contains(&routine.id) {
            *routine = baseline
                .routines
                .iter()
                .find(|r| r.id == routine.id)
                .expect("late rewrites retain routine identities")
                .clone();
        }
    }
}

pub(super) fn exit_facts_preserved(
    old: &MirKnownCalleeSummaries,
    new: &MirKnownCalleeSummaries,
    id: RoutineId,
) -> bool {
    let Some(a) = old.get(id) else {
        return true;
    };
    let Some(b) = new.get(id) else {
        return false;
    };
    (!old.accumulator_summary_is_observable(id) || a.accumulator() == b.accumulator())
        && a.writes() == b.writes()
        && a.reads() == b.reads()
        && [MirReg::X, MirReg::Y]
            .iter()
            .all(|&r| !a.preserves_register(r) || b.preserves_register(r))
}
