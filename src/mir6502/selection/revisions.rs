//! A revision belongs to an immutable, helper-resolved output in one request.
//! Handles survive cloning. Only this allocator can issue a new identity.
use std::{cell::Cell, rc::Rc};

use super::{MirProgram, PreparedProgram, Trace};
use crate::mir6502::analysis::known_callees::{MirKnownCalleeSummaries as Summaries, census};
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::mir6502) enum Mode {
    Fresh,
    Identical,
    Shadow,
    Incremental,
}

impl Default for Mode {
    fn default() -> Self {
        match option_env!("ACTIONC_MIR6502_ANALYSIS") {
            // The transaction consults this setting only for the two
            // standalone procedure policies. B remains an independent control.
            None | Some("incremental") => Self::Incremental,
            Some("shadow") => Self::Shadow,
            Some("identical") => Self::Identical,
            _ => Self::Fresh,
        }
    }
}

impl Trace {
    pub(in crate::mir6502) fn rewrite_mode(&self) -> Mode {
        self.transaction
            .as_ref()
            .filter(|_| self.policy.procedures())
            .map_or(Mode::Fresh, |t| t.revisions.mode)
    }
}

#[derive(Default)]
pub(in crate::mir6502) struct Revisions {
    pub late: LateIds,
    owner: Rc<()>,
    pub mode: Mode,
    next: Cell<u64>,
}

/// Immutable late histories can escape into shared outline evidence. Use
/// their own allocator so these identities cannot name prepared programs.
#[derive(Clone, Default, Debug)]
pub(in crate::mir6502) struct LateIds(std::sync::Arc<std::sync::atomic::AtomicU64>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::mir6502) struct LateSnapshotId(u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::mir6502) struct DecisionId(u64);

impl LateIds {
    fn issue(&self) -> u64 {
        use std::sync::atomic::Ordering::Relaxed;
        self.0
            .try_update(Relaxed, Relaxed, |n| n.checked_add(1))
            .expect("late revision overflow")
    }
    pub fn snapshot(&self) -> LateSnapshotId {
        LateSnapshotId(self.issue())
    }
    pub fn decision(&self) -> DecisionId {
        DecisionId(self.issue())
    }
}

#[derive(Debug)]
pub(in crate::mir6502) struct Revision {
    owner: Rc<()>,
    origin: u16,
    rewrite: OnceCell<Rc<Summaries>>,
    serial: u64,
}

impl Revisions {
    pub(in crate::mir6502) fn issue(&self, origin: u16) -> Rc<Revision> {
        let serial = self
            .next
            .get()
            .checked_add(1)
            .expect("procedure revision overflow");
        self.next.set(serial);
        Rc::new(Revision {
            owner: self.owner.clone(),
            origin,
            rewrite: OnceCell::new(),
            serial,
        })
    }
    pub(in crate::mir6502) fn owns(&self, r: &Revision, origin: u16) -> bool {
        Rc::ptr_eq(&self.owner, &r.owner) && origin == r.origin && r.serial <= self.next.get()
    }
}

// Only this immutable, post-resolution body can supply its own bundle.
// No witness for one candidate is published on another candidate's revision.
impl PreparedProgram {
    pub(super) fn entering_facts(&self, trace: &Trace, origin: u16) -> Rc<Summaries> {
        let _phase = census::phase("winner");
        if let Some(revision) = self.revision(trace, origin) {
            if revision.rewrite.get().is_some() {
                census::record(
                    "rewrite",
                    census::Work {
                        requests: 1,
                        ..Default::default()
                    },
                );
                #[cfg(test)]
                crate::mir6502::analysis::known_callees::oracle::cached(
                    self,
                    revision.rewrite.get().unwrap(),
                );
                trace.count("callee_winner_hits", 1);
            }
            return revision
                .rewrite
                .get_or_init(|| Rc::new(Summaries::analyze_for_rewriting(self)))
                .clone();
        }
        Rc::new(Summaries::analyze_for_rewriting(self))
    }

    pub(super) fn retain_facts(&self, trace: &Trace, origin: u16, new: Summaries) {
        if let Some(r) = self.revision(trace, origin) {
            assert!(r.rewrite.set(Rc::new(new)).is_ok());
        }
    }
}

pub(super) fn candidate_facts(
    output: &MirProgram,
    winner: &PreparedProgram,
    old: &Summaries,
    mode: Mode,
    copies: std::collections::BTreeSet<crate::mir6502::ir::RoutineId>,
) -> Summaries {
    let _phase = census::phase("candidate");
    if mode == Mode::Incremental {
        return old.rewrite_with_copies(winner, output, copies);
    }
    if mode == Mode::Shadow {
        return old.shadow_rewrite(winner, output);
    }
    Summaries::analyze_for_rewriting(output)
}

#[cfg(test)]
#[atari_test::case]
fn standalone_callee_reuse_requires_a_procedure_policy_and_transaction() {
    use super::planning::Policy;
    let mut trace = Trace::disabled();
    trace.policy = Policy::Strict;
    assert_eq!(trace.rewrite_mode(), Mode::Fresh);
    trace.transaction = Some(Default::default());
    for policy in [Policy::Strict, Policy::Estimated] {
        trace.policy = policy;
        assert_eq!(trace.rewrite_mode(), Mode::default());
        if option_env!("ACTIONC_MIR6502_ANALYSIS").is_none() {
            assert_eq!(trace.rewrite_mode(), Mode::Incremental);
        }
    }
    for policy in [Policy::Established, Policy::Goal, Policy::Priority] {
        trace.policy = policy;
        assert_eq!(trace.rewrite_mode(), Mode::Fresh);
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_sibling_proposals_share_only_the_entering_analysis() {
    use super::{planning::Policy, transaction::Transaction, transaction_tests::source};
    let n = source("BYTE x=$600 PROC Main() x=7 RETURN");
    let input = crate::mir6502::lower_program(&n).unwrap();
    let run = |mode, promote: bool| {
        let mut t = Trace::disabled();
        t.policy = Policy::Strict;
        let mut tx = Transaction::default();
        tx.revisions.mode = mode;
        t.transaction = Some(Rc::new(tx));
        let _observer = census::observe(&t);
        let mut original = PreparedProgram::new(input.clone(), None);
        original.identify(&t, 0x3000);
        let mut winner = original.clone();
        let mut first = None;
        for i in 0..3 {
            let old = winner.entering_facts(&t, 0x3000);
            if i == 0 {
                first = Some(old.clone())
            }
            if mode != Mode::Fresh {
                assert_eq!(Rc::ptr_eq(&old, first.as_ref().unwrap()), !promote || i < 2);
            }
            let mut candidate = original.clone();
            candidate.routines[0].blocks[0]
                .label
                .push_str(&i.to_string());
            candidate.identify(&t, 0x3000);
            let fresh = candidate_facts(&candidate, &winner, &old, mode, Default::default());
            candidate.retain_facts(&t, 0x3000, fresh);
            if i == 1 && promote {
                winner = candidate
            }
        }
        let counts = t.transaction.as_ref().unwrap().census.totals();
        assert_eq!(
            (counts.requests, counts.builds),
            (
                6,
                match mode {
                    Mode::Fresh => 6,
                    Mode::Incremental => 1,
                    _ => 4,
                }
            )
        );
        if mode != Mode::Fresh {
            assert!(Rc::ptr_eq(
                &original.entering_facts(&t, 0x3000),
                &first.unwrap()
            ));
        }
    };
    run(Mode::Fresh, true);
    run(Mode::Identical, true);
    run(Mode::Incremental, true);
    run(Mode::Identical, false);
}

#[cfg(test)]
#[atari_test::case]
fn standalone_revision_is_immutable_and_request_local() {
    use super::{PreparedProgram, Trace, planning::Policy, transaction_tests::source};
    let n = source("PROC Main() RETURN");
    let make = || {
        let mut t = Trace::disabled();
        t.policy = Policy::Strict;
        t.transaction = Some(Default::default());
        t
    };
    let mut t = make();
    Rc::get_mut(t.transaction.as_mut().unwrap())
        .unwrap()
        .revisions
        .mode = Mode::Identical;
    let mut p = PreparedProgram::new(crate::mir6502::lower_program(&n).unwrap(), None);
    p.identify(&t, 0x3000);
    let initial = p.revision(&t, 0x3000).unwrap();
    assert!(p.revision(&make(), 0x3000).is_none());
    assert!(p.revision(&t, 0x4000).is_none());
    let mut other = t.clone();
    other.policy = Policy::Established;
    assert!(p.revision(&other, 0x3000).is_none());
    let mut last = initial.serial;
    for edit in 0..3 {
        let mut candidate = p.clone();
        assert_eq!(
            candidate.revision(&t, 0x3000).unwrap().serial,
            initial.serial
        );
        match edit {
            0 => candidate.routines[0]
                .frame
                .fixed_zero_page
                .push(crate::mir6502::ir::MirFixedZpSlot(0xe0)),
            1 => candidate.runtime_helpers.clear(),
            _ => candidate.adopt_refinement(PreparedProgram::new(p.clone().into_program(), None)),
        }
        assert!(candidate.revision(&t, 0x3000).is_none());
        candidate.identify(&t, 0x3000);
        let id = candidate.revision(&t, 0x3000).unwrap().serial;
        assert!(id > last);
        last = id;
    }
}
