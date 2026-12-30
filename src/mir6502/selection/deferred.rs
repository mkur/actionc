//! An unresolved group is valid only on its exact entering choice. Keep the
//! core forms by moving them on the first successful late change. No dormant
//! proposal owns a materialized alternative or a copy of the input program.
use super::*;
use crate::mir6502::{
    RoutineId,
    analysis::leaf_routines::{LeafCensus, LeafRoutine},
    emit::plan::Frozen,
    preparation::{Executable, Resume},
};
use std::cell::RefCell;

struct Request {
    owner: std::rc::Weak<Choice>,
    family: Family,
    sites: Vec<RoutineId>,
    inline: Option<(RoutineId, LeafRoutine)>,
    gain: Option<i64>,
}

#[derive(Default)]
pub(super) struct Deferred {
    pending: RefCell<Vec<Request>>,
    pub(super) reference: RefCell<Option<PreparedProgram>>,
    pub(super) forms: RefCell<Option<Frozen>>,
    active: Cell<Option<Family>>,
    pub(super) late: RefCell<Vec<Proposal>>,
    history: RefCell<Option<crate::mir6502::late_cleanup::preservation::Preservation>>,
    pub(super) replay: Cell<Option<Edit>>,
    caller: Cell<Option<RoutineId>>,
}

impl Trace {
    pub(in crate::mir6502) fn defer_group(
        &self,
        family: Family,
        winner: &PreparedProgram,
        sites: Vec<RoutineId>,
        inline: Option<(RoutineId, LeafRoutine)>,
        gain: Option<i64>,
    ) {
        if !self.policy.ranked() || !self.collecting() {
            return;
        }
        let Some(choice) = &winner.choice else { return };
        let tx = self.transaction.as_ref().unwrap();
        let mut pending = tx.deferred.pending.borrow_mut();
        if pending.iter().any(|r| {
            r.family == family && r.sites == sites && r.owner.ptr_eq(&Rc::downgrade(choice))
        }) {
            return;
        }
        pending.push(Request {
            owner: Rc::downgrade(choice),
            family,
            sites,
            inline,
            gain,
        });
    }

    pub(super) fn retain_groups(&self, selected: &PreparedProgram, protected: bool) {
        if !self.policy.ranked() || !self.collecting() {
            return;
        }
        let tx = self.transaction.as_ref().unwrap();
        let mut groups = tx.deferred.pending.borrow_mut();
        let valid = !protected
            && !selected.guarded
            && selected.checkpoint().is_some()
            && tx.timed.borrow().is_empty();
        groups.retain(|group| {
            let current = valid
                && group.owner.upgrade().is_some_and(|choice| {
                    selected
                        .choice
                        .as_ref()
                        .is_some_and(|s| Rc::ptr_eq(&choice, s))
                });
            if current {
                self.offer(
                    Edit::Core(group.family),
                    group.sites.iter().copied(),
                    group.gain,
                    None,
                );
            } else {
                self.unresolved(Edit::Core(group.family), "stale-or-guarded-reference");
            }
            current
        });
        if !groups.is_empty() {
            let mut reference = selected.clone();
            reference.prefix = None;
            tx.deferred.reference.replace(Some(reference));
        }
    }

    pub(in crate::mir6502) fn retrying(&self) -> bool {
        self.transaction
            .as_ref()
            .is_some_and(|t| t.deferred.active.get().is_some())
    }

    pub(in crate::mir6502) fn retry_caller(&self) -> Option<RoutineId> {
        self.transaction.as_ref()?.deferred.caller.get()
    }

    /// The original selector repeats only its own proof and profitability
    /// gates. A subset requiring a third core is declined by the transaction.
    pub(in crate::mir6502) fn compare_group(
        &self,
        nir: &crate::nir::NirProgram,
        resume: &Resume,
        settings: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
    ) -> Option<Executable> {
        let tx = self.transaction.as_ref()?;
        let deferred = &tx.deferred;
        let reference = deferred.reference.take()?;
        let requests = deferred.pending.take();
        let frozen = deferred.forms.take();
        let request = requests
            .into_iter()
            .find(|r| tx.inventory.selected_group(Edit::Core(r.family), &r.sites))?;
        let choice = reference.choice.as_ref()?.clone();
        let family = request.family;
        let edit = Edit::Core(family);
        if !self.permit(|| Proposal::routines(edit, &reference.program, request.sites)) {
            return None;
        }
        if let Some(plan) = frozen {
            tx.plans.replace(vec![plan]);
        }
        if tx.plans.borrow().first()?.input() != (&reference.program, origin) {
            return None;
        }
        deferred.active.set(Some(family));
        let driver = Driver {
            winner: Some(Box::new(reference)),
            pending_scalar: (family == Family::Copy && Family::Scalar.enabled(settings))
                .then(|| settings.clone()),
            ..Driver::default()
        };
        let mut cfg = choice.settings.clone();
        family.configure(&mut cfg, Some(settings));
        let t = self.for_edit(edit);
        let (candidate, report) =
            materialize::stats::capture(materialize::stats::reporting_enabled(settings), || {
                if let Some((caller, leaf)) = request.inline {
                    deferred.caller.set(Some(caller));
                    let mut census = LeafCensus::default();
                    census.leaves.insert(leaf.routine.id, leaf);
                    materialize::inlining::materialize_traced(
                        &driver,
                        choice.source.clone(),
                        census,
                        &cfg,
                        origin,
                        runtime,
                        &t,
                    )
                } else {
                    family.select(
                        &driver,
                        choice.source.clone(),
                        &cfg,
                        origin,
                        runtime,
                        false,
                        &t,
                    )
                }
            });
        deferred.active.set(None);
        deferred.caller.set(None);
        let candidate = candidate.ok()?;
        if candidate.program == driver.winner.as_ref()?.program {
            return None;
        }
        t.retain_measurement(&candidate.program);
        let image = preparation::finish_resume(
            nir,
            resume,
            candidate.program,
            settings,
            origin,
            runtime,
            self,
        )
        .ok()?;
        materialize::stats::publish(&report);
        Some(image)
    }
}

impl Trace {
    pub(in crate::mir6502) fn replaying_late(&self) -> bool {
        self.transaction
            .as_ref()
            .is_some_and(|t| t.deferred.replay.get().is_some())
    }

    pub(in crate::mir6502) fn retain_late(
        &self,
        program: &MirProgram,
        history: &crate::mir6502::late_cleanup::preservation::Preservation,
    ) {
        if !self.policy.ranked() || !self.collecting() || !history.covers(program) {
            return;
        }
        let deferred = &self.transaction.as_ref().unwrap().deferred;
        if !self.transaction.as_ref().unwrap().timed.borrow().is_empty() {
            return;
        }
        let requests = deferred.late.borrow();
        if requests.is_empty() {
            return;
        }
        for p in &*requests {
            self.offer(p.edit, p.affected.iter().copied(), None, None);
        }
        deferred.history.replace(Some(history.clone()));
    }

    pub(in crate::mir6502) fn compare_late(
        &self,
        nir: &crate::nir::NirProgram,
        resume: &Resume,
        baseline: &Executable,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
    ) -> Option<Executable> {
        let tx = self.transaction.as_ref()?;
        let deferred = &tx.deferred;
        let history = deferred.history.take()?;
        let chosen = deferred
            .late
            .take()
            .into_iter()
            .find(|p| tx.inventory.selected_group(p.edit, &p.affected))?;
        let edit = chosen.edit;
        if !history.covers(&baseline.program) || !self.permit(|| chosen) {
            return None;
        }
        deferred.replay.set(Some(edit));
        let result = preparation::finish_late(
            nir,
            resume,
            baseline.program.clone(),
            config,
            origin,
            runtime,
            self,
            history,
        );
        deferred.replay.set(None);
        let image = result.ok()?;
        (image.program != baseline.program).then_some(image)
    }
}
