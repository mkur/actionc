//! Search owns the policy and the lifetime of trials. Fixed evaluation can
//! prepare and verify an input, but has no route back into search.
use super::{
    Mir6502Config, MirDiagnostic, MirPhase, MirProgram, materialize, phase_diagnostics,
    preparation, runtime, trace::Trace, verify,
};
use crate::runtime::Runtime;

type Result = std::result::Result<preparation::PreparedProgram, Vec<MirDiagnostic>>;

pub(super) mod transaction;
pub(super) mod planning;
pub(super) mod graph;
pub(super) mod revisions;
pub(super) mod persistent;
mod region;
mod procedure;
mod ordered;
mod inventory;
mod work;
mod interface;
mod dependencies;
mod deferred;
use transaction::{Edit, Proposal};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Family {
    Inline,
    Motion,
    Comparison,
    Call,
    Address,
    Copy,
    Scalar,
    Captured,
}

impl Family {
    pub const ORDER: [Self; 7] = [
        Self::Motion,
        Self::Comparison,
        Self::Call,
        Self::Address,
        Self::Copy,
        Self::Scalar,
        Self::Captured,
    ];

    fn enabled(self, config: &Mir6502Config) -> bool {
        match self {
            Self::Inline => false,
            Self::Motion => config.enable_peepholes && config.enable_captured_bound_motion,
            Self::Comparison => config.enable_peepholes && config.enable_comparison_loop_pointers,
            Self::Call => config.enable_peepholes && config.enable_call_predicate_arguments,
            Self::Address => {
                config.enable_peepholes
                    && config.enable_address_values
                    && config.enable_indexed_address_values
            }
            Self::Copy => config.enable_peepholes && config.enable_copy_value_forwarding,
            Self::Scalar => {
                config.enable_peepholes
                    && (config.enable_argument_capture_forwarding
                        || config.enable_pattern_binding_forwarding)
            }
            Self::Captured => config.enable_peepholes && config.enable_captured_byte_comparisons,
        }
    }

    // Scheduling is independent of the settings that reach lowering.
    // An accepted strategy can leave a bit on after its visit is over.
    fn configure(self, settings: &mut Mir6502Config, requested: Option<&Mir6502Config>) {
        match self {
            Self::Inline => {}
            Self::Motion => settings.enable_captured_bound_motion = requested.is_some(),
            Self::Comparison => settings.enable_comparison_loop_pointers = requested.is_some(),
            Self::Call => {
                settings.enable_call_predicate_arguments = requested.is_some();
                settings.enable_call_predicate_abi =
                    requested.is_some_and(|c| c.enable_call_predicate_abi);
            }
            Self::Address => settings.enable_indexed_address_values = requested.is_some(),
            Self::Captured => settings.enable_captured_byte_comparisons = requested.is_some(),
            Self::Copy => settings.enable_copy_value_forwarding = requested.is_some(),
            Self::Scalar => {
                settings.enable_argument_capture_forwarding =
                    requested.is_some_and(|c| c.enable_argument_capture_forwarding);
                settings.enable_pattern_binding_forwarding =
                    requested.is_some_and(|c| c.enable_pattern_binding_forwarding);
            }
        }
    }

    fn select(
        self,
        driver: &Driver,
        program: MirProgram,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        report: bool,
        trace: &Trace,
    ) -> Result {
        let select = match self {
            Self::Inline => unreachable!("inlining needs the original census"),
            Self::Motion => materialize::loop_motion::materialize_costed_traced,
            Self::Comparison => materialize::comparison_loops::materialize_costed_traced,
            Self::Call => materialize::call_predicates::materialize_costed_traced,
            Self::Address => materialize::address_values::materialize_costed_traced,
            Self::Copy => materialize::copy_values::materialize_costed_traced,
            Self::Scalar => materialize::scalar_captures::materialize_costed_traced,
            Self::Captured => materialize::captured_comparisons::materialize_costed_traced,
        };
        select(driver, program, config, origin, runtime, report, trace)
    }
}

pub(super) const BOUNDED: bool = true;
pub(super) const REUSE: bool = true;

use super::{materialize::address_values::Cost, preparation::PreparedProgram};
use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
};

/// Source, lowering settings and measurement always belong to one result.
/// Only fixed evaluations carry these fields. Nested trials remain unchanged.
#[derive(Debug)]
pub(super) struct Choice {
    pub(super) source: MirProgram,
    settings: Mir6502Config,
    origin: u16,
    cost: OnceCell<Cost>,
    report: String,
}

impl PreparedProgram {
    /// Removing stores can invalidate physical observations even when their
    /// homes survive. A failed stronger refinement preserves this guard.
    pub fn adopt_refinement(&mut self, candidate: Self) {
        if self.choice.is_some() {
            *self = candidate.guard_checkpoint(true);
        } else {
            // Preserve the reference driver's exact checkpoint comparison.
            **self = candidate.into_program();
        }
    }

    pub fn measure(&self, origin: u16, trace: &Trace) -> Option<Cost> {
        let Some(choice) = self.choice.as_ref().filter(|c| c.origin == origin) else {
            return Cost::measure_traced(self, origin, trace);
        };
        if let Some(cost) = choice.cost.get() {
            trace.work("winner_cost_reuses");
            return Some(cost.clone());
        }
        let cost = Cost::measure_traced(self, origin, trace)?;
        let _ = choice.cost.set(cost.clone());
        Some(cost)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Refinement {
    Stores,
    Homes,
    Payloads,
    Observations,
    Pointers,
}

type Witness = Box<dyn Fn(&MirProgram, &MirProgram) -> bool>;

#[derive(Default)]
pub(super) struct Driver {
    witnesses: std::cell::RefCell<Vec<Witness>>,
    winner: Option<Box<PreparedProgram>>,
    pending_scalar: Option<Mir6502Config>,
    attempts: Cell<usize>,
    refinements: std::cell::RefCell<std::collections::BTreeSet<Refinement>>,
    reuse: bool,
    seed: std::cell::RefCell<materialize::prefix::Seed>,
}

impl Driver {
    pub fn new(reuse: bool) -> Self {
        Self {
            reuse,
            ..Self::default()
        }
    }

    pub fn is_bounded(&self) -> bool {
        self.winner.is_some()
    }

    // Register only after the family's final acceptance gate. Never transfer
    // these obligations into a placement continuation.
    pub fn protect(&self, witness: impl Fn(&MirProgram, &MirProgram) -> bool + 'static) {
        if self.is_bounded() {
            self.witnesses.borrow_mut().push(Box::new(witness));
        }
    }

    pub fn inline_winner(&self, selected: &PreparedProgram) {
        if self.is_bounded() {
            self.seed.replace(selected.prefix.clone());
        }
    }

    fn fixed(
        &self,
        source: MirProgram,
        settings: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        trace: &Trace,
    ) -> Result {
        let mut trial =
            materialize::prefix::Trial::new(runtime, self.seed.borrow().clone(), self.reuse);
        let reporting = materialize::stats::reporting_enabled(settings);
        let (result, report) = materialize::stats::capture(reporting, || {
            evaluate(
                &mut trial,
                source.clone(),
                settings,
                origin,
                runtime,
                reporting,
                trace,
            )
        });
        let mut prepared = result?;
        if self
            .witnesses
            .borrow()
            .iter()
            .any(|check| !check(&source, &prepared))
        {
            trace.count("selection_stale_witness", 1);
            return Err(vec![MirDiagnostic::routine(
                "<selection>",
                "trial invalidated an earlier placement proof",
            )]);
        }
        prepared.identify(trace, origin);
        prepared.prefix = trial.finish();
        prepared.choice = Some(Rc::new(Choice {
            source,
            settings: settings.clone(),
            origin,
            cost: OnceCell::new(),
            report,
        }));
        if trace.retrying() {
            super::emit::plan::freeze(&prepared, origin, trace)?;
        }
        Ok(prepared)
    }

    pub fn bounded(
        mut self,
        families: &[Family],
        census: Option<super::analysis::leaf_routines::LeafCensus>,
        program: MirProgram,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        trace: &Trace,
    ) -> Result {
        if trace.policy.procedures() {
            verify::verify_program(&program, MirPhase::PreMaterialization)?;
            let plan = procedure::Plan::collect(&program,
                families.contains(&Family::Captured) && Family::Captured.enabled(config));
            trace.count("procedure_planned_routines", plan.order().count());
            trace.count("procedure_planned_captures", plan.captures.len());
            trace.count("procedure_declared_bytes", plan.reserved.len());
            trace.transaction.as_ref().unwrap().schedule.replace(plan);
        }
        let mut program = program;
        let mut census = census;
        if trace.ordered() && let Some(leaves) = census.take() {
            materialize::inlining::plan::apply(&mut program, leaves, config, origin, trace)?;
        }
        let mut ordinary = config.clone();
        for &family in families {
            if family.enabled(config) {
                family.configure(&mut ordinary, None);
            }
        }
        if trace.ordered() {
            ordered::prepare(&mut program, families, config, &mut ordinary, origin, trace)?;
            trace.transaction.as_ref().unwrap().schedule.borrow_mut().refresh(&program);
        }
        let mut selected = self.fixed(
            program,
            &ordinary,
            origin,
            runtime,
            &trace.for_core("core_entry_baseline"),
        )?;
        if trace.transaction.is_some() {
            super::emit::plan::freeze(&selected, origin, trace)?;
        }
        if trace.ordered() {
            trace.retain_groups(&selected, false);
            materialize::stats::publish(&selected.choice.as_ref().unwrap().report);
            return Ok(selected);
        }
        if let Some(census) = census {
            self.seed.replace(selected.prefix.clone());
            let input = selected.choice.as_ref().unwrap().source.clone();
            self.winner = Some(Box::new(selected));
            selected = materialize::inlining::materialize_traced(
                &self, input, census, &ordinary, origin, runtime, trace,
            )?;
        }
        // An indirect copy expansion can erase the named-read proof needed by
        // scalar captures. In that case the two batches compete at the same
        // baseline. Each still owns exactly one slot and its normal checks.
        let mut competing_copy: Option<(PreparedProgram, String, Vec<Witness>)> = None;
        for (index, &family) in families.iter().enumerate() {
            if !family.enabled(config) {
                continue;
            }
            trace.discovered(Edit::Core(family));
            if !trace.may_try(Edit::Core(family)) {
                continue;
            }
            self.seed.replace(selected.prefix.clone());
            self.attempts.set(0);
            let conflict = family == Family::Copy
                && families.get(index + 1) == Some(&Family::Scalar)
                && Family::Scalar.enabled(config);
            self.pending_scalar = (trace.transaction.is_some() && conflict).then(|| config.clone());
            let may_compete = trace.transaction.is_none() && conflict;
            let prior = self.witnesses.borrow().len();
            let choice = selected.choice.as_ref().unwrap();
            let input = choice.source.clone();
            let mut visit = choice.settings.clone();
            family.configure(&mut visit, Some(config));
            let guarded = selected.guarded;
            self.winner = Some(Box::new(selected));
            let capture = (may_compete || competing_copy.is_some())
                && materialize::stats::reporting_enabled(config);
            let (result, report) = materialize::stats::capture(capture, || {
                family.select(&self, input, &visit, origin, runtime, true, trace)
            });
            selected = match result {
                Ok(p) => {
                    // Cell elision may rely on observations in other routines.
                    // Without a complete replay rule freeze the affected bodies
                    // and layout for the rest of this schedule.
                    if p.guarded && matches!(family, Family::Copy | Family::Scalar) {
                        let before = &self
                            .winner
                            .as_ref()
                            .unwrap()
                            .choice
                            .as_ref()
                            .unwrap()
                            .source;
                        let after = &p.choice.as_ref().unwrap().source;
                        let owners: Vec<_> = after
                            .routines
                            .iter()
                            .zip(&before.routines)
                            .filter(|(r, old)| r != old)
                            .map(|(r, _)| r.clone())
                            .collect();
                        let layout = materialize::MaterializeLayout::new(&p, origin);
                        self.protect(move |source, image| {
                            layout == materialize::MaterializeLayout::new(image, origin)
                                && owners.iter().all(|r| source.routines.contains(r))
                        });
                    }
                    p.guard_checkpoint(guarded)
                }
                Err(_) if self.attempts.get() > 0 => *self.winner.take().unwrap(),
                Err(errors) => return Err(errors),
            };
            if trace.policy.regional() {
                trace.for_edit(Edit::Core(family)).retain_measurement(&selected);
            }
            if may_compete
                && self.winner.as_ref().is_some_and(|baseline| {
                    let before = baseline.choice.as_ref().unwrap();
                    let after = selected.choice.as_ref().unwrap();
                    !Rc::ptr_eq(before, after)
                        && materialize::scalar_captures::loses_store_elision(
                            &before.source,
                            &after.source,
                            config,
                        )
                })
            {
                let proofs = self.witnesses.borrow_mut().split_off(prior);
                competing_copy = Some((selected, report, proofs));
                selected = *self.winner.take().unwrap();
                continue;
            }
            if let Some((copy, copy_report, proofs)) = competing_copy.take() {
                let keep_copy = copy
                    .measure(origin, trace)
                    .zip(selected.measure(origin, trace))
                    .is_some_and(|(a, b)| a.no_larger_than(&b));
                trace.count("copy_scalar_competitions", 1);
                trace.event(
                    "copy-scalar-choice",
                    || serde_json::json!({"copy":keep_copy}),
                );
                if keep_copy {
                    self.witnesses.borrow_mut().truncate(prior);
                    self.witnesses.borrow_mut().extend(proofs);
                    selected = copy;
                    materialize::stats::publish(&copy_report);
                    continue;
                }
            }
            materialize::stats::publish(&report);
        }
        trace.retain_groups(&selected, !self.witnesses.borrow().is_empty());
        materialize::stats::publish(&selected.choice.as_ref().unwrap().report);
        Ok(selected)
    }

    pub fn refine(
        &self,
        slot: Refinement,
        program: MirProgram,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        report: bool,
        trace: &Trace,
    ) -> Result {
        let family = match slot {
            Refinement::Stores | Refinement::Homes | Refinement::Payloads => Family::Copy,
            Refinement::Observations | Refinement::Pointers => Family::Scalar,
        };
        if !self.is_bounded() {
            return self.after(family, program, config, origin, runtime, report, trace);
        }
        self.authorize(family, &program, trace)?;
        assert!(
            self.refinements.borrow_mut().insert(slot),
            "duplicate refinement {slot:?}"
        );
        trace.count("selection_batches", 1);
        trace.event(
            "selection-refinement",
            || serde_json::json!({"slot":format!("{slot:?}")}),
        );
        let mut settings = config.clone();
        family.configure(&mut settings, None);
        if trace.policy.regional() && !trace.retrying() {
            return self.regional(family, program, &settings, origin, runtime, trace);
        }
        self.fixed(
            program,
            &settings,
            origin,
            runtime,
            &trace.for_core("core_entry_family"),
        )
    }

    fn authorize(&self, family: Family, program: &MirProgram, trace: &Trace)
        -> std::result::Result<(), Vec<MirDiagnostic>>
    {
        if let Some(c) = self.winner.as_ref().and_then(|w| w.choice.as_ref()) {
            trace.observe_change(Edit::Core(family), &c.source, program);
        }
        let Some(_) = &trace.transaction else { return Ok(()) };
        let previous = &self.winner.as_ref().unwrap().choice.as_ref().unwrap().source;
        // A later scalar pass cannot reclaim a named-read proof once an
        // indirect copy destroys it. Keep the common reference intact.
        if self.pending_scalar.as_ref().is_some_and(|cfg|
            materialize::scalar_captures::loses_store_elision(previous, program, cfg))
        {
            trace.count("local_conflicts", 1);
            trace.skipped("copy_values", "pending-scalar-needs-named-reads");
            return Err(vec![MirDiagnostic::routine("<selection>", "conflicting scalar capture")]);
        }
        if trace.policy.regional() {
            return Ok(());
        }
        // Allocation, actual callee entry and helper inventory are still
        // unknown at this boundary. Only the exact winner can be reused.
        trace.count("local_unknown", 1);
        if trace.permit(|| {
            Proposal::new(Edit::Core(family), previous, program)
        }) {
            Ok(())
        } else {
            Err(vec![MirDiagnostic::routine("<selection>", "complete comparison unavailable")])
        }
    }

    pub fn after(
        &self,
        family: Family,
        program: MirProgram,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        report: bool,
        trace: &Trace,
    ) -> Result {
        if let Some(winner) = &self.winner {
            let choice = winner.choice.as_ref().unwrap();
            if choice.settings == *config && choice.source == program {
                trace.work("selection_winner_reuses");
                return Ok((**winner).clone());
            }
            if family == Family::Inline {
                verify::verify_program(&program, MirPhase::PreMaterialization)?;
                self.authorize(family, &program, trace)?;
                return self.fixed(
                    program,
                    config,
                    origin,
                    runtime,
                    &trace.for_core("core_entry_inline"),
                );
            }
            let attempt = self.attempts.get();
            let reason = match attempt {
                0 => {
                    trace.count("selection_batches", 1);
                    "core_entry_family"
                }
                1 => {
                    trace.work("selection_restorations");
                    "core_entry_restore"
                }
                _ => unreachable!("a batch can only restore one subset"),
            };
            self.attempts.set(attempt + 1);
            verify::verify_program(&program, MirPhase::PreMaterialization)?;
            self.authorize(family, &program, trace)?;
            if trace.policy.regional() && !trace.retrying() {
                return self.regional(family, program, config, origin, runtime, trace);
            }
            return self.fixed(program, config, origin, runtime, &trace.for_core(reason));
        }
        // Each nested selector owns its speculative replacements. Its first
        // complete result is the baseline for that selector's siblings.
        let seed = self.seed.borrow().clone();
        let prepared = if let Some(next) = Family::ORDER
            .into_iter()
            .find(|f| *f > family && f.enabled(config))
        {
            let child = Self {
                reuse: self.reuse,
                seed: seed.into(),
                ..Self::default()
            };
            next.select(&child, program, config, origin, runtime, report, trace)?
        } else {
            let mut trial = materialize::prefix::Trial::new(runtime, seed, self.reuse);
            let mut prepared =
                evaluate(&mut trial, program, config, origin, runtime, report, trace)?;
            prepared.prefix = trial.finish();
            prepared
        };
        if self.reuse && self.seed.borrow().is_none() {
            self.seed.replace(prepared.prefix.clone());
        }
        Ok(prepared)
    }
}

fn evaluate(
    trial: &mut materialize::prefix::Trial,
    program: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: Runtime,
    report: bool,
    trace: &Trace,
) -> Result {
    trace.run("core-with-helpers", |trace| {
        let (mut materialized, input) =
            materialize::materialize_prepared(trial, program, config, origin, report, trace)
                .map_err(|diagnostics| phase_diagnostics("materialization", diagnostics))?;
        verify::verify_before_helper_resolution(
            &materialized,
            MirPhase::PostMaterialization,
            origin,
        )
        .map_err(|diagnostics| phase_diagnostics("post-materialization", diagnostics))?;
        runtime::resolve_helpers(&mut materialized, runtime)
            .map_err(|diagnostics| phase_diagnostics("runtime resolution", diagnostics))?;
        verify::verify_program_at_origin(&materialized, MirPhase::PostMaterialization, origin)
            .map_err(|diagnostics| phase_diagnostics("resolved residence", diagnostics))?;
        trace.snapshot("helper-resolution", &materialized);
        Ok(preparation::PreparedProgram::new(materialized, input))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::analysis::loop_motion::tests::program;
    use crate::mir6502::trace::Mir6502Trace;

    #[test]
    fn unchanged_call_loses_its_proof_if_a_parameter_moves_into_zero_page() {
        use crate::mir6502::{MirFixedZpSlot, MirParamBinding, MirParamHome, MirStorageBase};
        let source = crate::mir6502::analysis::call_predicates::tests::program();
        let runtime = Runtime::ActionCart;
        let trace = Trace::disabled();
        let mut driver = Driver::new(true);
        let config = Mir6502Config::optimized();
        let mut off = config.clone();
        Family::Call.configure(&mut off, None);
        let ordinary = driver
            .fixed(source.clone(), &off, 0x3000, runtime, &trace)
            .unwrap();
        driver.winner = Some(Box::new(ordinary));
        let winner = Family::Call
            .select(&driver, source, &config, 0x3000, runtime, false, &trace)
            .unwrap();
        assert!(winner.guarded);
        let accepted = &winner.choice.as_ref().unwrap().source;
        let valid = |image: &MirProgram| {
            driver
                .witnesses
                .borrow()
                .iter()
                .all(|proof| proof(accepted, image))
        };
        assert!(valid(&winner));
        let mut moved = (*winner).clone();
        let frame = &mut moved
            .routines
            .iter_mut()
            .find(|r| r.name == "Forward")
            .unwrap()
            .frame;
        frame.parameter_homes = Some(
            frame
                .params
                .iter()
                .enumerate()
                .map(|(i, slot)| {
                    let MirStorageBase::Param(param) = slot.base else {
                        panic!()
                    };
                    MirParamBinding {
                        param,
                        home: MirParamHome::ZeroPage(MirFixedZpSlot(0x84 + 2 * i as u8)),
                    }
                })
                .collect(),
        );
        assert!(!valid(&moved));
        assert!(valid(&winner));
    }

    #[test]
    fn expanding_a_copy_must_not_hide_named_reads_from_pending_argument_captures() {
        for (plain, copy_wins) in [
            ("", true),
            ("PROC Plain() result=Make(number,42) RETURN", false),
        ] {
            let input = program(&format!(
                "TYPE Pair=[CARD first BYTE second]
             Pair result
             CARD number
             CARD FUNC Change()
               number=999
             RETURN(7)
             Pair FUNC Make(CARD n BYTE b)
               Pair item
               item.first=n item.second=b
             RETURN(item)
             {plain}
             PROC Nested()
               result=Make(number,Change())
             RETURN
             PROC Main()
             RETURN",
            ));
            let mut cfg = Mir6502Config::optimized();
            cfg.enable_scalar_capture_call_elision = false;
            cfg.enable_scalar_capture_pointer_elision = false;
            let run = |families: &[Family]| {
                let session = Mir6502Trace::default();
                let selected = Driver::new(true)
                    .bounded(
                        families,
                        None,
                        input.clone(),
                        &cfg,
                        0x3000,
                        Runtime::ActionCart,
                        &session.context(),
                    )
                    .unwrap();
                let bytes = crate::mir6502::PreEmission::new(&selected, 0x3000)
                    .measure(&Trace::disabled())
                    .unwrap()
                    .bytes();
                (bytes, session.manifest()["work"].clone())
            };
            let (copy, ordinary) = run(&[Family::Copy]);
            let (both, prioritized) = run(&[Family::Copy, Family::Scalar]);
            if copy_wins {
                assert_eq!(both, copy);
            } else {
                assert!(both < copy, "{both} vs {copy}");
            }
            assert_eq!(prioritized["copy_scalar_competitions"], 1);
            assert!(ordinary.get("copy_scalar_competitions").is_none());
            assert_eq!(prioritized["materializations"], 3);
        }
    }

    #[test]
    fn four_nonempty_batches_cost_five_runs_independent_of_site_count() {
        for extra in [
            "",
            "PROC More(BYTE POINTER q) IF index<=q^ THEN result=8 ELSE result=3 FI RETURN",
        ] {
            let input = program(&format!(
                "MODULE
                TYPE Maybe=VARIANT [NONE SOME [CARD value]]
                CARD answer
                BYTE index=$E0,result=$0680
                CARD FUNC Count(CARD bound)
                  CARD ordinal
                  LET CARD capacity=bound
                  ordinal=0
                  WHILE ordinal<(capacity RSH 3) DO ordinal==+1 OD
                RETURN(ordinal)
                PROC Keep(BYTE POINTER p)
                  IF index<=p^ THEN result=17 ELSE result=29 FI
                RETURN
                {extra}
                Maybe FUNC Make(CARD n BYTE flag)
                  IF n=0 THEN RETURN(Maybe.NONE) FI
                RETURN(Maybe.SOME(n))
                PROC Main()
                  Keep($2000) answer=Count(answer)
                  LET sample=Make(CARD(@Main),result)
                  CASE sample OF
                  WHEN Maybe.SOME(value) THEN answer=value
                  WHEN Maybe.NONE THEN answer=0
                  ESAC
                RETURN"
            ));
            let mut cfg = Mir6502Config::optimized();
            cfg.enable_constructor_store_elision = false;
            cfg.enable_scalar_capture_call_elision = false;
            cfg.enable_scalar_capture_pointer_elision = false;
            let families = [
                Family::Motion,
                Family::Copy,
                Family::Scalar,
                Family::Captured,
            ];
            let session = Mir6502Trace::default();
            let selected = Driver::new(true)
                .bounded(
                    &families,
                    None,
                    input,
                    &cfg,
                    0x3000,
                    Runtime::ActionCart,
                    &session.context(),
                )
                .unwrap();
            let work = &session.manifest()["work"];
            assert_eq!(work["selection_batches"], 4, "{work}");
            assert_eq!(work["materializations"], 5);
            assert!(selected.guarded && selected.checkpoint().is_none());
            let decisions: Vec<_> = session
                .events()
                .iter()
                .filter(|e| e.kind == "selection")
                .map(|e| e.data["stage"].as_str().unwrap().to_owned())
                .collect();
            for name in [
                "loop_motion",
                "copy_values",
                "scalar_captures",
                "captured_comparisons",
            ] {
                assert_eq!(decisions.iter().filter(|stage| *stage == name).count(), 1);
            }
        }
    }
}

#[cfg(test)]
pub(super) mod transaction_tests;

#[cfg(test)]
pub(super) mod fixed;

#[cfg(test)]
pub(super) mod early;
