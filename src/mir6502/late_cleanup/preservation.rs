//! Compilation-local witnesses, independent of tracing and speculative trials.
mod summaries;
mod pointer;
mod snapshot;
use snapshot::Snapshot;
mod records;
pub(in crate::mir6502) mod validation;
#[cfg(test)]
pub(in crate::mir6502) mod fixed;
#[cfg(test)]
mod standalone;
use crate::mir6502::analysis::{address_ranges::MirAddressRanges, record_bases::MirPhysicalMemory};
use crate::mir6502::{Mir6502Config, MirDiagnostic, ir::*, materialize, trace::Trace};
use std::collections::BTreeSet;

/// Closed inventory of semantic decisions after core allocation. Adding a new
/// family requires an explicit preservation validator at this boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mir6502) enum Family {
    RecordBases,
    RegisterCopies,
    PointerRetention,
    PointerPromotion,
    ArgumentStaging,
    PointerBytePlusOne,
    PointerLoadSharing,
    ArgumentXForwarding,
    WordLoadSharing,
    ConstantSelection,
    RowAddress,
    SArgs,
    CheckedRanges,
}

#[derive(Clone)]
struct SelectedDecision {
    record: Option<records::Record>,
    identity: Option<validation::Identity>,
    family: Family,
    before: Snapshot,
    selected: Snapshot,
    routines: BTreeSet<RoutineId>,
}

#[derive(Clone)]
pub(in crate::mir6502) struct Preservation {
    pub(in crate::mir6502) counters: super::super::analysis::counted_loops::rotated::CounterHomes,
    enabled: bool,
    history: Option<validation::History>,
    deferred: Option<pointer::Deferred>,
    core: Option<Snapshot>,
    untracked: bool,
    decisions: Vec<SelectedDecision>,
    bundles: Vec<summaries::Bundle>,
}

impl Preservation {
    pub fn new(enabled: bool) -> Self {
        Self {
            counters: Default::default(),
            enabled,
            history: None,
            deferred: None,
            core: None,
            untracked: false,
            decisions: Vec::new(),
            bundles: Vec::new(),
        }
    }

    pub fn begin(&mut self, core: &MirProgram) {
        if self.enabled {
            self.core = Some(self.freeze(core));
        }
    }

    pub(in crate::mir6502) fn selected(&self) -> Option<&MirProgram> {
        self.latest().map(|s| &**s)
    }

    pub(in crate::mir6502) fn range_input(&self) -> Option<&MirProgram> {
        self.decisions.iter().find(|d| d.family == Family::CheckedRanges).map(|d| &*d.before)
    }

    pub fn covers(&self, program: &MirProgram) -> bool {
        self.selected() == Some(program)
    }

    /// A later edit can move a physical observation of an earlier winner.
    /// Keep the old owner until every witness has seen this exact layout.
    pub fn select_late(
        &mut self,
        config: &Mir6502Config,
        trace: &Trace,
        family: Family,
        before: crate::mir6502::pre_emission::LateProgram,
        select: impl FnOnce(crate::mir6502::pre_emission::LateProgram)
            -> Result<crate::mir6502::pre_emission::LateProgram, Vec<MirDiagnostic>>,
    ) -> Result<crate::mir6502::pre_emission::LateProgram, Vec<MirDiagnostic>> {
        use crate::mir6502::{emit, selection::transaction::Edit};
        if !trace.policy.regional() {
            return self.select(family, before, select);
        }
        self.enabled = true;
        let t = trace.for_edit(Edit::Late(family));
        let started = t.counting().then(std::time::Instant::now);
        let mut staged = records::Updates::default();
        let mut outcome = "unchanged";
        let defer = self.defer_for(family);
        let mut winning_map = None;
        let result = self.select_with_history(family, before, |input, history| {
            #[cfg(test)]
            if defer.is_some() { t.inject_failure("pointer-untracked")?; }
            if defer.is_some() && history.untracked { return Err(Self::retry_pointer()); }
            let previous = history.selected().expect("tracked late input");
            let trial = select(input)?;
            if trial.program() == previous {
                return Ok(trial);
            }
            let view = trial.view();
            let measurement = emit::cleanup_plan(&view, &history.references(previous), &t);
            #[cfg(test)]
            if defer.is_some() { t.inject_failure("pointer-missing-map")?; }
            if defer.is_some() && measurement.is_err() {
                return Err(Self::retry_pointer());
            }
            let valid = measurement.is_ok_and(|(summary, _)| {
                let mut memory = summary.physical_memory;
                memory.protect_execution_ranges(summary.source_ranges.into_iter()
                    .map(|r| (r.start, r.end)).collect());
                if t.callee_first() {
                    t.count("callee_first_late_checks", 1);
                    if !crate::mir6502::parameter_homes::initial::preserves_bindings(
                        previous, trial.program(), &memory, trial.origin(), &t,
                    ) {
                        t.count("callee_first_late_rejections", 1);
                        return false;
                    }
                }
                let checks = defer.map_or(pointer::Checks::All, pointer::Checks::Except);
                match history.check_scope(&memory, None, config, trial.origin(), &t, checks) {
                    Ok(updates) => {
                        staged = updates;
                        if defer.is_some() { winning_map = Some(memory); }
                        true
                    }
                    Err(_) => false,
                }
            });
            if !valid {
                outcome = "invalidated";
                t.count("regional_invalidations", 1);
                return Ok(trial.proposal(previous.clone()));
            }
            outcome = "accepted";
            Ok(trial)
        })?;
        // This history belongs to the proposal until the enclosing
        // transaction accepts it. Never write into a sibling's prefix.
        staged.publish(self);
        if let Some(memory) = winning_map {
            self.deferred.as_mut().unwrap().memory = Some(Box::new(memory));
        }
        if let Some(started) = started {
            let micros = started.elapsed().as_micros() as usize;
            t.event("procedure-late", || serde_json::json!({
                "family":format!("{family:?}"), "outcome":outcome, "micros":micros
            }));
        }
        t.retain_measurement(result.program());
        #[cfg(test)]
        if outcome == "accepted" && t.in_pointer_trial() {
            t.inject_failure("pointer-first")?;
        }
        Ok(result)
    }

    pub fn select<P: std::borrow::Borrow<MirProgram>>(
        &mut self,
        family: Family,
        before: P,
        select: impl FnOnce(P) -> Result<P, Vec<MirDiagnostic>>,
    ) -> Result<P, Vec<MirDiagnostic>> {
        self.select_with_history(family, before, |input, _| select(input))
    }

    pub fn select_with_history<P: std::borrow::Borrow<MirProgram>>(
        &mut self,
        family: Family,
        before: P,
        select: impl FnOnce(P, &Self) -> Result<P, Vec<MirDiagnostic>>,
    ) -> Result<P, Vec<MirDiagnostic>> {
        if !self.enabled {
            return select(before, self);
        }
        if self.core.is_none() {
            self.begin(before.borrow());
        }
        if !self.covers(before.borrow()) {
            self.untracked = true;
        }
        let witness = match self.latest() {
            Some(s @ Snapshot::Shared(_)) => s.clone(),
            _ => self.freeze(before.borrow()),
        };
        let selected = select(before, self)?;
        let program = selected.borrow();
        if &*witness != program {
            let routines = if family == Family::SArgs {
                // Capture can retire one helper. Never pair shifted neighbors.
                let current = program.routines.iter().map(|r| (r.id, r))
                    .collect::<std::collections::BTreeMap<_, _>>();
                witness.routines.iter().filter(|r| current.get(&r.id) != Some(r))
                    .map(|r| r.id).collect()
            } else {
                witness.routines.iter().zip(&program.routines)
                    .filter_map(|(a, b)| (a != b).then_some(a.id)).collect()
            };
            let identity = self.history.as_ref().filter(|_| !self.untracked).map(|h| {
                h.admit(family, self.decisions.last().and_then(|d| d.identity))
            });
            self.decisions.push(SelectedDecision {
                record: None,
                identity,
                family,
                before: witness,
                selected: self.freeze(program),
                routines,
            });
        }
        Ok(selected)
    }

    /// Removed references still need addresses, but never contribute placement
    /// or executable operations. All frames are retained by the late pipeline.
    pub fn references<'a>(&'a self, baseline: &'a MirProgram) -> Vec<&'a MirProgram> {
        std::iter::once(baseline)
            .chain(self.decisions.iter().flat_map(|d| [&*d.before, &*d.selected]))
            .collect()
    }

    pub fn captures_preserved(&self, current: &MirProgram, memory: &MirPhysicalMemory, config: &Mir6502Config) -> bool {
        !self.decisions.iter().any(|d| d.family == Family::SArgs)
            || crate::mir6502::sargs::current(current, memory, config)
    }

    #[track_caller]
    pub fn validate(
        &self,
        memory: &MirPhysicalMemory,
        ranges: Option<&MirAddressRanges<'_>>,
        config: &Mir6502Config,
        origin: u16,
        trace: &Trace,
    ) -> Result<(), Family> {
        self.check(memory, ranges, config, origin, trace).map(drop)
    }

    #[track_caller]
    fn check(
        &self,
        memory: &MirPhysicalMemory,
        ranges: Option<&MirAddressRanges<'_>>,
        config: &Mir6502Config,
        origin: u16,
        trace: &Trace,
    ) -> Result<records::Updates, Family> {
        self.check_scope(memory, ranges, config, origin, trace, pointer::Checks::All)
    }

    #[track_caller]
    fn check_scope(
        &self,
        memory: &MirPhysicalMemory,
        ranges: Option<&MirAddressRanges<'_>>,
        config: &Mir6502Config,
        origin: u16,
        trace: &Trace,
        checks: pointer::Checks,
    ) -> Result<records::Updates, Family> {
        let mut context = records::Context::new(memory, origin);
        let mut staged = records::Updates::default();
        for (position, d) in self.decisions.iter().enumerate() {
            match checks {
                pointer::Checks::Except(id) if d.identity == Some(id) && d.family == Family::PointerRetention => {
                    trace.count("pointer_deferred_checks", 1);
                    trace.event("pointer-deferred", || serde_json::json!({"family":"PointerRetention"}));
                    continue;
                }
                pointer::Checks::Only(id) if d.identity != Some(id) => continue,
                _ => {}
            }
            let t = trace.child("preservation-replay", "selected-late-decision");
            t.event(
                "preservation-family",
                || serde_json::json!({"family": format!("{:?}", d.family)}),
            );
            let start = self.history.as_ref().and_then(validation::History::start);
            let probe = self.lookup(d, trace, &mut context);
            let elapsed = || start.map_or(0, |t| t.elapsed().as_micros());
            let lookup = elapsed();
            let mut observed = None;
            let valid = if probe == records::Probe::Hit {
                true
            } else if d.family == Family::RegisterCopies
                && matches!(probe, records::Probe::Cold | records::Probe::Changed | records::Probe::Shadow)
                && self.history.as_ref().is_some_and(|h| h.request.reads)
            {
                use materialize::register_copies::{audit_replay, recorded_replay};
                t.work("late_cleanup_preservation_replays");
                let (valid, inputs) = recorded_replay(&d.before, &d.selected, memory, origin, &t);
                if self.history.as_ref().unwrap().request.mode == validation::Mode::Shadow {
                    let (fresh, reads) = audit_replay(&d.before, &d.selected, memory, origin, &Trace::disabled());
                    assert!(fresh == valid && reads == inputs, "uncovered register copy read");
                    if probe == records::Probe::Shadow {
                        let records::Evidence::Reads { inputs: previous, .. } =
                            &d.record.as_ref().unwrap().evidence else { unreachable!() };
                        assert!(reads == **previous, "stale register copy read");
                    }
                }
                observed = Some(records::Evidence::Reads { origin, inputs: std::sync::Arc::new(inputs) });
                valid
            } else {
                self.replay(d, memory, ranges, config, origin, &t, &mut staged.bundles)
            };
            #[cfg(test)]
            let valid = valid && (d.family != Family::PointerRetention || t.inject_failure("pointer-failed").is_ok());
            if probe == records::Probe::Shadow {
                assert!(valid, "stale {:?} proof at decision {position}", d.family);
            }
            let replay = elapsed().saturating_sub(lookup);
            let mut bytes = 0;
            if valid && matches!(probe, records::Probe::Cold | records::Probe::Changed) {
                let evidence = observed.unwrap_or_else(|| context.capture(d.family));
                if start.is_some() { bytes = evidence.bytes(); }
                staged.proofs.push((position, records::Record {
                    evidence,
                    owner: self.history.as_ref().unwrap().request.clone(),
                    identity: d.identity.unwrap(),
                }));
            }
            #[cfg(test)]
            self.observe(position, d, memory, ranges, config, origin, valid);
            if let Some(history) = &self.history {
                history.checked(std::panic::Location::caller(), trace, position, d.family, probe, valid,
                    lookup, replay, elapsed().saturating_sub(lookup + replay), bytes);
            }
            t.event("attempt-end", || serde_json::json!({
                "stage": "preservation-replay", "status": if valid { "returned" } else { "failed" },
                "returned_snapshot": null,
            }));
            if !valid {
                return Err(d.family);
            }
        }
        Ok(staged)
    }

    fn replay(
        &self, d: &SelectedDecision, memory: &MirPhysicalMemory,
        ranges: Option<&MirAddressRanges<'_>>, config: &Mir6502Config, origin: u16, t: &Trace,
        pending: &mut Vec<summaries::Bundle>,
    ) -> bool {
        use Family::*;
        t.work("late_cleanup_preservation_replays");
        let (a, b, ids) = (&*d.before, &*d.selected, &d.routines);
        match d.family {
            RecordBases => materialize::record_bases::replay_selected(a, b, memory, config, t),
            RegisterCopies => {
                self.with_input(d, t, pending, |source|
                    materialize::register_copies::replay_selected(source, b, memory, origin, t)
                )
            }
            PointerRetention | PointerPromotion => self.with_input(d, t, pending, |source|
                materialize::pointer_retention::replay_input(
                    a, source, memory, config, d.family == PointerPromotion, &self.counters, t,
                )
            ),
            ArgumentStaging => {
                materialize::argument_staging::replay_selected(a, b, memory, ids, t)
            }
            PointerBytePlusOne => records::pointer_replay(d, t),
            PointerLoadSharing => {
                self.with_input(d, t, pending, |source|
                    materialize::pointer_load_sharing::replay_selected(source, b, memory, ids, t)
                )
            }
            ArgumentXForwarding => {
                materialize::argument_staging::x_forwarding::replay_selected(
                    a, b, memory, ids, config, t,
                )
            }
            WordLoadSharing => {
                self.with_input(d, t, pending, |source|
                    materialize::word_load_sharing::replay_selected(source, b, memory, ids, t)
                )
            }
            SArgs => crate::mir6502::sargs::replay(a, b, memory, config),
            RowAddress => crate::mir6502::row_address::replay(a, b, memory, config),
            ConstantSelection => materialize::constant_selection::replay(a, b, memory),
            CheckedRanges => ranges.is_some_and(|ranges| {
                materialize::pointer_retention::checked_ranges::replay_selected(
                    a, b, memory, ranges,
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::analysis::word_load_sharing::tests::{baseline, memory};
    use crate::mir6502::trace::{Mir6502Trace, TraceOptions};

    #[test]
    fn selected_replay_preserves_partial_selection_without_emission() {
        let before = baseline();
        let config = Mir6502Config::optimized();
        let mut selected = materialize::word_load_sharing::select_costed(
            before.clone(),
            &config,
            0x3000,
            crate::runtime::Runtime::ActionCart,
        )
        .unwrap();
        let changed = before
            .routines
            .iter()
            .zip(&selected.routines)
            .filter_map(|(a, b)| (a != b).then_some(a.id))
            .collect::<Vec<_>>();
        assert_eq!(changed.len(), 2);
        let restored = changed[0];
        *selected
            .routines
            .iter_mut()
            .find(|r| r.id == restored)
            .unwrap() = before
            .routines
            .iter()
            .find(|r| r.id == restored)
            .unwrap()
            .clone();
        let mut log = Preservation::new(true);
        let selected = log
            .select(Family::WordLoadSharing, before.clone(), |_| Ok(selected))
            .unwrap();
        assert_eq!(log.decisions.len(), 1);
        assert_eq!(log.decisions[0].routines.len(), 1);
        let session = Mir6502Trace::new(TraceOptions::default());
        assert_eq!(
            log.validate(&memory(&before), None, &config, 0x3000, &session.context()),
            Ok(())
        );
        assert!(session.manifest()["work"]["emission_invocations"].is_null());
        assert!(session.manifest()["work"]["materializations"].is_null());
        assert_eq!(
            log.validate(
                &MirPhysicalMemory::default(),
                None,
                &config,
                0x3000,
                &Trace::disabled()
            ),
            Err(Family::WordLoadSharing)
        );
        assert_eq!(log.references(&selected).len(), 3);
    }

    #[test]
    fn rejected_and_disabled_selections_keep_no_witnesses() {
        let before = baseline();
        for enabled in [false, true] {
            let mut log = Preservation::new(enabled);
            assert_eq!(
                log.select(Family::WordLoadSharing, before.clone(), Ok)
                    .unwrap(),
                before
            );
            assert!(log.decisions.is_empty());
        }
    }

    #[test]
    fn relational_replay_allows_movement_but_rejects_alias_and_code_overlap() {
        use crate::mir6502::analysis::word_load_sharing::{shape, tests::window};
        let before = baseline();
        let config = Mir6502Config::optimized();
        let selected = materialize::word_load_sharing::select_costed(
            before.clone(),
            &config,
            0x3000,
            crate::runtime::Runtime::ActionCart,
        )
        .unwrap();
        let r = before.routines.iter().find(|r| r.name == "Unlink").unwrap();
        let shape = shape(window(r)).unwrap();
        let MirMem::Global { id, offset: 0 } = shape.source[0] else {
            panic!("global source");
        };
        let mut map = memory(&before);
        let alias = map.address(r.id, &shape.first[0]).unwrap();
        let mut log = Preservation::new(true);
        log.select(Family::WordLoadSharing, before, |_| Ok(selected))
            .unwrap();
        map.global(id, 0x7000, 2, true);
        map.own_data(0x7000, 2);
        assert_eq!(
            log.validate(&map, None, &config, 0x3000, &Trace::disabled()),
            Ok(())
        );
        let mut overlap = map.clone();
        overlap.global(id, alias, 2, true);
        assert_eq!(
            log.validate(&overlap, None, &config, 0x3000, &Trace::disabled()),
            Err(Family::WordLoadSharing)
        );
        map.protect_execution_ranges(vec![(0x7000, 0x7002)]);
        assert_eq!(
            log.validate(&map, None, &config, 0x3000, &Trace::disabled()),
            Err(Family::WordLoadSharing)
        );
    }
}
