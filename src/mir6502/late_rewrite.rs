//! A late selector can run discovery, exit checks and replay against the
//! same source. Only plain rewrite summaries follow that immutable borrow.
//! The replay's physical layout and local snapshots are always independent.
use super::{
    LateProgram, MirProgram, RoutineId, analysis::known_callees::MirKnownCalleeSummaries,
    ir::MirReg,
};
use std::{cell::OnceCell, collections::BTreeSet};

pub(super) struct RewriteInput<'a> {
    program: &'a MirProgram,
    summaries: OnceCell<MirKnownCalleeSummaries>,
    retained: Option<&'a MirKnownCalleeSummaries>,
    seen: std::cell::Cell<bool>,
    shared: Option<&'a OnceCell<Box<MirKnownCalleeSummaries>>>,
    previous: Option<(&'a MirProgram, &'a MirKnownCalleeSummaries)>,
}

impl<'a> RewriteInput<'a> {
    pub fn new(program: &'a MirProgram) -> Self {
        Self {
            program,
            summaries: OnceCell::new(),
            retained: None,
            seen: std::cell::Cell::new(false),
            shared: None,
            previous: None,
        }
    }

    pub fn late(input: &'a LateProgram, trace: &super::trace::Trace) -> Self {
        let mut source = Self::new(input.program());
        if trace.rewrite_mode() == super::selection::revisions::Mode::Incremental {
            source.shared = Some(input.rewrite_cell());
        }
        source
    }

    pub fn trial<'b>(&'b self, selection: &'b LateProgram) -> RewriteInput<'b> {
        let mut input = RewriteInput::new(selection.program());
        if let Some(cell) = self.shared {
            input.shared = Some(selection.rewrite_cell());
            input.previous = cell.get().map(|old| (self.program, old.as_ref()));
        }
        input
    }

    pub fn program(&self) -> &'a MirProgram {
        self.program
    }

    pub fn retained(program: &'a MirProgram, facts: &'a MirKnownCalleeSummaries) -> Self {
        Self { retained: Some(facts), ..Self::new(program) }
    }

    pub fn into_summaries(self) -> Option<MirKnownCalleeSummaries> {
        self.summaries.into_inner()
    }

    pub fn summaries(&self) -> &MirKnownCalleeSummaries {
        if let Some(facts) = self.retained { return facts; }
        let Some(cell) = self.shared else {
            return self
                .summaries
                .get_or_init(|| MirKnownCalleeSummaries::analyze_for_rewriting(self.program));
        };
        use super::analysis::known_callees::census;
        // A shared hit is charged once per new source borrow, including
        // repeated discovery after another late selector declined a trial.
        if cell.get().is_some() && !self.seen.replace(true) {
            #[cfg(test)]
            super::analysis::known_callees::oracle::cached(self.program, cell.get().unwrap());
            census::record(
                "rewrite",
                census::Work {
                    requests: 1,
                    ..Default::default()
                },
            );
        }
        self.seen.set(true);
        cell.get_or_init(|| {
            Box::new(match self.previous {
                Some((before, old)) => old.rewrite_after(before, self.program),
                None => MirKnownCalleeSummaries::analyze_for_rewriting(self.program),
            })
        })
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

#[cfg(test)]
#[atari_test::case]
fn standalone_callee_late_evidence_ends_at_restoration() {
    use super::{
        selection::{
            planning::Policy, revisions::Mode, transaction::Transaction, transaction_tests::source,
        },
        trace::Trace,
    };
    let n = source("BYTE x=$600 PROC Main() x=7 RETURN");
    let mut trace = Trace::disabled();
    trace.policy = Policy::Strict;
    let mut tx = Transaction::default();
    tx.revisions.mode = Mode::Incremental;
    trace.transaction = Some(std::rc::Rc::new(tx));
    let input = LateProgram::new(super::lower_program(&n).unwrap(), 0x3000);
    let source = RewriteInput::late(&input, &trace);
    let same = RewriteInput::late(&input, &trace);
    assert!(std::ptr::eq(source.summaries(), same.summaries()));
    let mut after = input.program().clone();
    after.routines[0].blocks[0].ops.clear();
    let proposal = input.proposal(after);
    assert_eq!(
        source.trial(&proposal).summaries(),
        &MirKnownCalleeSummaries::analyze_for_rewriting(proposal.program())
    );
    let restored = restore_proposal(
        &input,
        proposal,
        &BTreeSet::from([input.program().routines[0].id]),
        &BTreeSet::new(),
    );
    assert!(restored.rewrite_cell().get().is_none());
    assert_eq!(source.trial(&restored).summaries(), source.summaries());
}
