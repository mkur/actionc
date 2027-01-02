//! Request-local authority. Counters and journal events only observe decisions.
//! A permit is consumed on entry, including when evaluation subsequently fails.
use super::{Family, MirDiagnostic, MirProgram, Trace};
use crate::mir6502::{RoutineId, late_cleanup::preservation};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::mir6502) enum Edit {
    Core(Family),
    Late(preservation::Family),
    Cleanup,
    Placement,
    Product,
    Aggregate,
    Outline,
    Sharing,
    Rotation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Evidence {
    InlinePaths,
    CallerAndCallee,
    PhysicalReplay,
    Relocation,
    HelperAndStorage,
    StackAndTransfers,
    LoopPaths,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    GrowthAndCycles,
    FamilyLimits,
    PackagedSaving,
    LinkedGoal,
}

impl Edit {
    fn contract(self) -> (Rule, Evidence) {
        use self::{Evidence::*, Rule::*};
        match self {
            Self::Core(Family::Inline) => (GrowthAndCycles, InlinePaths),
            Self::Core(_) => (FamilyLimits, CallerAndCallee),
            Self::Late(_) => (FamilyLimits, PhysicalReplay),
            Self::Cleanup => (PackagedSaving, PhysicalReplay),
            Self::Placement => (PackagedSaving, Relocation),
            Self::Product | Self::Aggregate => (FamilyLimits, HelperAndStorage),
            Self::Outline | Self::Sharing => (LinkedGoal, StackAndTransfers),
            Self::Rotation => (LinkedGoal, LoopPaths),
        }
    }

    fn needs_core(self) -> bool {
        matches!(
            self,
            Self::Core(_) | Self::Placement | Self::Product | Self::Aggregate
        )
    }
}

/// The owner never conflates an unchanged routine with an unaffected
/// dependency. Call, storage and transfer witnesses can span the whole input.
#[derive(Debug)]
pub(in crate::mir6502) struct Proposal {
    pub(super) edit: Edit,
    pub(super) affected: Vec<RoutineId>,
    dependencies: Vec<RoutineId>,
}

impl Proposal {
    pub fn new(edit: Edit, before: &MirProgram, after: &MirProgram) -> Self {
        let mut affected: Vec<_> = before
            .routines
            .iter()
            .filter(|r| !after.routines.iter().any(|other| other == *r))
            .map(|r| r.id)
            .collect();
        affected.extend(
            after
                .routines
                .iter()
                .filter(|r| !before.routines.iter().any(|other| other.id == r.id))
                .map(|r| r.id),
        );
        Self::routines(edit, after, affected)
    }

    pub fn routines(edit: Edit, input: &MirProgram, mut affected: Vec<RoutineId>) -> Self {
        affected.sort_unstable();
        affected.dedup();
        Self {
            edit,
            affected,
            dependencies: input.routines.iter().map(|r| r.id).collect(),
        }
    }

    pub(super) fn report(&self, trace: &Trace, priority: usize, outcome: &'static str) {
        let (rule, evidence) = self.edit.contract();
        trace.event("proposal", || {
            serde_json::json!({
                "edit":format!("{:?}", self.edit), "priority":priority,
                "routines":self.affected.iter().map(|id| id.0).collect::<Vec<_>>(),
                "dependencies":self.dependencies.iter().map(|id| id.0).collect::<Vec<_>>(),
                "rule":format!("{rule:?}"), "evidence":format!("{evidence:?}"), "outcome":outcome
            })
        });
    }
}

struct Registered {
    request: Proposal,
    generation: usize,
    priority: usize,
}

// Save the entering plan by moving it out on the first replacement. No
// selector in this group needs a second solve or a ranked replay slot.
struct PointerTrial {
    entering: Option<crate::mir6502::emit::plan::Frozen>,
    commits: usize,
}

#[derive(Default)]
pub(in crate::mir6502) struct Transaction {
    pointer_trial: std::cell::RefCell<Option<PointerTrial>>,
    #[cfg(test)]
    pub(super) try_pointer: Cell<Option<bool>>,
    pub(in crate::mir6502) persistence: super::persistent::Reuse,
    pub(in crate::mir6502) validation: std::sync::Arc<preservation::validation::Validation>,
    pub(in crate::mir6502) revisions: super::revisions::Revisions,
    pub(in crate::mir6502) census: std::rc::Rc<crate::mir6502::analysis::known_callees::census::Census>,
    pub(in crate::mir6502) reservations: std::cell::RefCell<crate::mir6502::parameter_homes::pressure::Reservations>,
    pub(in crate::mir6502) inline: std::cell::RefCell<Vec<super::materialize::inlining::replay::Proof>>,
    pub(in crate::mir6502) procedures: std::cell::RefCell<Option<super::materialize::procedure::Store>>,
    pub(in crate::mir6502) assignment: std::cell::OnceCell<crate::mir6502::parameter_homes::initial::ordered::Assignment>,
    pub(in crate::mir6502) structural: StructuralChecks,
    pub(in crate::mir6502) schedule: std::cell::RefCell<super::procedure::Plan>,
    pub(in crate::mir6502) work: std::cell::RefCell<super::work::Work>,
    pub(in crate::mir6502) prefix: std::cell::RefCell<Option<crate::mir6502::emit::plan::Prefix>>,
    pub(in crate::mir6502) plans: std::cell::RefCell<Vec<crate::mir6502::emit::plan::Frozen>>,
    pub(in crate::mir6502) timed: std::cell::RefCell<std::collections::BTreeSet<RoutineId>>,
    pub(super) deferred: super::deferred::Deferred,
    pub(super) inventory: super::inventory::Inventory,
    priority: Cell<usize>,
    generation: Cell<usize>,
    reference: Cell<bool>,
    competitor: Cell<Option<Edit>>,
    cores: Cell<usize>,
    solves: Cell<usize>,
    encodings: Cell<usize>,
    #[cfg(test)]
    pub(in crate::mir6502) early: std::cell::RefCell<Option<super::early::Study>>,
    #[cfg(test)]
    pub(in crate::mir6502) homes: Option<crate::mir6502::parameter_homes::initial::study::Capture>,
    #[cfg(test)]
    pub(super) replay: std::cell::RefCell<Option<super::fixed::workload::ReplayInputs>>,
    #[cfg(test)]
    pub(in crate::mir6502) capture_batch: Cell<Option<bool>>,
    #[cfg(test)]
    pub(in crate::mir6502) fault: Cell<Option<&'static str>>,
}

type PhysicalCheck = Box<dyn Fn(&MirProgram) -> bool>;

#[derive(Default)]
pub(in crate::mir6502) struct StructuralChecks(std::cell::RefCell<Vec<PhysicalCheck>>);

impl StructuralChecks {
    pub fn retain(&self, check: impl Fn(&MirProgram) -> bool + 'static) {
        self.0.borrow_mut().push(Box::new(check));
    }

    pub fn validate(&self, program: &MirProgram) -> Permission {
        require(self.0.borrow().iter().all(|check| check(program)),
            "structural choice lost its physical proof")
    }
}

type Permission = Result<(), Vec<MirDiagnostic>>;

fn require(ok: bool, message: &'static str) -> Permission {
    if ok {
        Ok(())
    } else {
        Err(vec![MirDiagnostic::routine("<selection>", message)])
    }
}

impl Transaction {
    pub fn available(&self) -> bool {
        self.reference.get() && self.competitor.get().is_none()
    }

    fn register(&self, request: Proposal, trace: &Trace) -> Registered {
        let index = self.priority.get();
        self.priority.set(index + 1);
        request.report(trace, index, "eligible");
        Registered {
            request,
            generation: self.generation.get(),
            priority: index,
        }
    }

    pub fn admit(&self, request: Proposal, trace: &Trace) -> bool {
        self.reserve(self.register(request, trace), trace)
    }

    fn reserve(&self, pending: Registered, trace: &Trace) -> bool {
        let Registered {
            request,
            generation,
            priority: index,
        } = pending;
        if !self.available()
            || generation != self.generation.get()
            || !trace.can_compete(request.edit)
        {
            trace.count("budget_denials", 1);
            request.report(trace, index, "declined");
            return false;
        }
        self.competitor.set(Some(request.edit));
        trace.count("budget_admissions", 1);
        request.report(trace, index, "reserved");
        true
    }

    pub fn core(&self) -> Permission {
        let count = self.cores.get();
        require(
            count == 0 || count == 1 && self.competitor.get().is_some_and(Edit::needs_core),
            "no core evaluation reserved",
        )?;
        self.cores.set(count + 1);
        Ok(())
    }

    pub fn needs_layout(&self) -> bool {
        self.cores.get() > self.solves.get()
    }

    pub fn solve(&self) -> Permission {
        let count = self.solves.get();
        require(
            count == 0 && self.cores.get() == 1
                || count == 1
                    && self
                        .competitor
                        .get()
                        .is_some_and(|e| !e.needs_core() || self.cores.get() == 2),
            "no layout reserved",
        )?;
        self.solves.set(count + 1);
        Ok(())
    }

    pub fn freeze(&self) {
        assert!(self.solves.get() > 0);
        self.deferred.late.borrow_mut().clear();
        self.generation.set(self.generation.get() + 1);
        self.reference.set(true);
    }

    pub fn encode(&self) -> Permission {
        let count = self.encodings.get();
        require(count < self.solves.get(), "no encoding reserved")?;
        self.encodings.set(count + 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(edit: Edit) -> Proposal {
        Proposal {
            edit,
            affected: vec![],
            dependencies: vec![],
        }
    }

    #[test]
    fn registration_is_free_and_scoped_to_the_entering_choice() {
        let tx = Transaction::default();
        let trace = Trace::disabled();
        tx.core().unwrap();
        tx.solve().unwrap();
        tx.freeze();
        let stale = tx.register(request(Edit::Rotation), &trace);
        tx.freeze();
        assert!(!tx.reserve(stale, &trace));
        assert!(tx.available());
        assert!(tx.solve().is_err());
        assert!(tx.admit(request(Edit::Placement), &trace));
        assert!(!tx.admit(request(Edit::Rotation), &trace));
    }

    #[test]
    fn reservations_survive_failure_and_layout_edits_exclude_core_edits() {
        for edit in [Edit::Placement, Edit::Rotation] {
            let tx = Transaction::default();
            let trace = Trace::disabled();
            assert!(!tx.admit(request(Edit::Aggregate), &trace));
            tx.core().unwrap();
            assert!(tx.core().is_err());
            tx.solve().unwrap();
            tx.freeze();
            assert!(tx.admit(request(edit), &trace));
            assert_eq!(tx.core().is_ok(), edit == Edit::Placement);
            tx.solve().unwrap();
            for _ in 0..100 {
                assert!(!tx.admit(request(Edit::Product), &trace));
                assert!(tx.core().is_err());
                assert!(tx.solve().is_err());
            }
            tx.encode().unwrap();
            tx.encode().unwrap();
            assert!(tx.encode().is_err());
        }
    }
}

impl Trace {
    pub(in crate::mir6502) fn try_pointer(&self) -> bool {
        #[cfg(test)]
        if let Some(setting) = self.transaction.as_ref().and_then(|tx| tx.try_pointer.get()) {
            return setting;
        }
        matches!(option_env!("ACTIONC_LATE_POINTER"), None | Some("defer" | "retry"))
    }

    pub(in crate::mir6502) fn begin_pointer_trial(&self, input: &MirProgram, origin: u16) -> bool {
        let Some(tx) = &self.transaction else { return false };
        if tx.pointer_trial.borrow().is_some() || tx.deferred.reference.borrow().is_some()
            || !matches!(&tx.plans.borrow()[..], [plan] if plan.input() == (input, origin))
        {
            return false;
        }
        tx.pointer_trial.replace(Some(PointerTrial {
            entering: None,
            commits: tx.work.borrow().commits.len(),
        }));
        self.event("pointer-trial-start", || serde_json::json!({}));
        true
    }

    #[cfg(test)]
    pub(in crate::mir6502) fn in_pointer_trial(&self) -> bool {
        self.transaction.as_ref().is_some_and(|tx| tx.pointer_trial.borrow().is_some())
    }

    pub(in crate::mir6502) fn finish_pointer_trial(&self, commit: bool) {
        let tx = self.transaction.as_ref().unwrap();
        let trial = tx.pointer_trial.take().unwrap();
        if commit {
            if trial.entering.is_some() {
                tx.freeze();
            }
            self.event("pointer-trial-commit", || serde_json::json!({}));
        } else {
            // Coverage and actual work stay charged, only the winners rewind.
            tx.work.borrow_mut().commits.truncate(trial.commits);
            let mut plans = tx.plans.borrow_mut();
            if let Some(entering) = trial.entering {
                plans.clear();
                plans.push(entering);
            } else {
                plans.truncate(1);
            }
            self.count("pointer_group_retries", 1);
            self.event("pointer-trial-rollback", || serde_json::json!({}));
        }
    }

    #[cfg(test)]
    pub(in crate::mir6502) fn inject_failure(&self, point: &'static str) -> Permission {
        if let Some(tx) = &self.transaction
            && tx.fault.get() == Some(point)
        {
            tx.fault.set(None);
            return require(false, point);
        }
        Ok(())
    }

    fn local_edit(&self, edit: Edit) -> bool {
        if self.initial_zp && edit == Edit::Late(preservation::Family::SArgs) {
            return true;
        }
        self.policy.regional()
            && matches!(
                edit,
                // Row address can change storage and helper inventory.
                // CheckedRanges needs an external range projection at replay.
                Edit::Core(Family::Inline)
                    | Edit::Core(Family::Motion)
                    | Edit::Core(Family::Comparison)
                    | Edit::Core(Family::Call)
                    | Edit::Core(Family::Address)
                    | Edit::Core(Family::Copy)
                    | Edit::Core(Family::Scalar)
                    | Edit::Core(Family::Captured)
                    | Edit::Cleanup
                    | Edit::Late(
                        preservation::Family::RecordBases
                            | preservation::Family::RegisterCopies
                            | preservation::Family::PointerRetention
                            | preservation::Family::PointerLoadSharing
                            | preservation::Family::WordLoadSharing
                            | preservation::Family::ArgumentStaging
                            | preservation::Family::PointerBytePlusOne
                            | preservation::Family::PointerPromotion
                            | preservation::Family::ConstantSelection
                            | preservation::Family::ArgumentXForwarding
                    )
            )
    }

    // Only the owning selector can advance the entering choice. A measurement
    // alone says nothing about whether the selector's proofs succeeded.
    pub(in crate::mir6502) fn retain_measurement(&self, winner: &MirProgram) {
        if let Some(tx) = &self.transaction
            && self.edit.is_some_and(|e| self.local_edit(e))
        {
            let mut plans = tx.plans.borrow_mut();
            if plans.len() > 1
                && let Some(index) = plans.iter().position(|p| p.input().0 == winner)
            {
                if index != 0 {
                    self.count("regional_acceptances", 1);
                    if let Some(edit) = self.edit {
                        tx.work.borrow_mut().accepted(edit, plans[0].input().0, winner, self);
                    }
                    plans.swap(0, index);
                    if let Some(trial) = tx.pointer_trial.borrow_mut().as_mut() {
                        if trial.entering.is_none() {
                            trial.entering = Some(plans.swap_remove(index));
                        }
                    } else {
                        if self.collecting()
                            && tx.deferred.reference.borrow().is_some()
                            && tx.deferred.forms.borrow().is_none()
                        {
                            tx.deferred.forms.replace(Some(plans.swap_remove(index)));
                        }
                        tx.freeze();
                    }
                } else {
                    self.count("regional_rejections", 1);
                }
                plans.truncate(1);
            }
        }
    }

    /// Only the selector that owns a cost question can request another
    /// program. Looking up an unrelated input at the linker never admits it.
    pub(in crate::mir6502) fn authorize_measurement(
        &self,
        input: &crate::mir6502::pre_emission::PreEmission<'_>,
    ) -> Permission {
        let Some(tx) = &self.transaction else {
            return Ok(());
        };
        let Some(edit @ (Edit::Late(_) | Edit::Cleanup)) = self.edit else {
            return Ok(());
        };
        if tx.deferred.replay.get() == Some(edit) {
            // A selected unresolved family has already reserved the solve.
            return Ok(());
        }
        if !tx.available() && !self.local_edit(edit) {
            return Ok(());
        }
        let plans = tx.plans.borrow();
        require(
            plans.last().is_some_and(|p| p.input().1 == input.origin()),
            "different origin",
        )?;
        if plans
            .iter()
            .any(|p| p.input() == (input.program(), input.origin()))
        {
            return Ok(());
        }
        input.verify()?;
        if self.local_edit(edit) {
            let revised = plans[0].revise(input, self);
            if revised.is_none() && self.policy.ranked() && self.collecting() {
                let mut pending = tx.deferred.late.borrow_mut();
                if !pending.iter().any(|p| p.edit == edit) {
                    pending.push(Proposal::new(edit, plans[0].input().0, input.program()));
                }
            }
            drop(plans);
            if let Some(revised) = revised {
                self.count("regional_exact", 1);
                tx.plans.borrow_mut().push(revised);
                return Ok(());
            }
            self.count("regional_unknown", 1);
            self.unresolved(edit, "open-layout-dependency");
            self.event(
                "regional-decline",
                || serde_json::json!({"edit":format!("{edit:?}"), "reason":"open-dependency"}),
            );
            return require(false, "unresolved local measurement");
        }
        let proposal = Proposal::new(edit, plans.last().unwrap().input().0, input.program());
        drop(plans);
        require(tx.admit(proposal, self), "unreserved measurement")
    }

    fn can_compete(&self, edit: Edit) -> bool {
        use super::planning::Policy;
        match self.policy {
            Policy::Strict | Policy::Estimated => false,
            Policy::Priority | Policy::Goal => self
                .transaction
                .as_ref()
                .is_some_and(|tx| tx.inventory.selected(edit)),
            Policy::Reserve | Policy::Joint | Policy::Local => edit == Edit::Placement,
            _ => true,
        }
    }

    /// Discovery only records that a selector has work. Eligibility and a
    /// deterministic rank within that selector are decided before submission.
    pub(in crate::mir6502) fn discovered(&self, edit: Edit) {
        if self.transaction.is_some() {
            self.event(
                "proposal-discovery",
                || serde_json::json!({"edit": format!("{edit:?}")}),
            );
        }
    }

    pub(in crate::mir6502) fn may_try(&self, edit: Edit) -> bool {
        let Some(tx) = &self.transaction else {
            return true;
        };
        if let Some(chosen) = tx.deferred.replay.get() {
            return edit == chosen;
        }
        let pilot = matches!(edit, Edit::Late(preservation::Family::ArgumentXForwarding));
        if self.policy.procedures() && edit==Edit::Placement {
            return tx.available();
        }
        if self.local_edit(edit) || tx.available() && (self.can_compete(edit) || pilot) {
            return true;
        }
        self.count("budget_denials", 1);
        self.event("proposal", || {
            serde_json::json!({"edit":format!("{edit:?}"),
            "outcome":"declined-before-expansion"})
        });
        false
    }

    pub(in crate::mir6502) fn permit(&self, make: impl FnOnce() -> Proposal) -> bool {
        self.transaction
            .as_ref()
            .is_none_or(|tx| tx.admit(make(), self))
    }
}
