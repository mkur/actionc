//! Final code/home/image and physical-placement gate for predicate arguments.
#[cfg(test)]
use super::address_values::Cost;
use super::*;
use crate::mir6502::analysis::call_predicates::{
    ArgumentSnapshot, physical_source, predicate_call,
};
use crate::mir6502::analysis::prehome::PreHomeAnalysisSnapshot;
use crate::mir6502::analysis::sites::{MirRoutineGeneration, MirSite};
use crate::mir6502::ir::MirRoutine;
use crate::mir6502::rewrite::context::PreHomeRewriteContext;
use std::collections::{BTreeMap, BTreeSet};

type Proofs = BTreeMap<RoutineId, Vec<(ArgumentSnapshot, MirOp)>>;

fn snapshots(
    selected: &mut MirProgram,
    layout: &MaterializeLayout,
    trace: &crate::mir6502::trace::Trace,
) -> Result<Proofs, Vec<MirDiagnostic>> {
    let mut proofs = BTreeMap::<RoutineId, Vec<(ArgumentSnapshot, MirOp)>>::new();
    for routine in &mut selected.routines {
        let snapshot = PreHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
            .map_err(|e| {
            vec![MirDiagnostic::routine(
                &routine.name,
                format!("argument snapshot CFG: {e:?}"),
            )]
        })?;
        let context = PreHomeRewriteContext::new(&snapshot);
        let mut facts = Vec::new();
        for b in &routine.blocks {
            for (i, op) in b.ops.iter().enumerate() {
                let site = MirSite::Op {
                    block: b.id,
                    op_index: i,
                };
                if let Some((_, predicate)) = predicate_call(routine, &context, site) {
                    for a in 0..predicate {
                        if let Ok(fact) =
                            context.argument_snapshot(routine, context.point(site), a, layout)
                        {
                            facts.push((fact, op.clone()));
                        }
                    }
                }
            }
        }
        if facts.is_empty() {
            continue;
        }
        let result = MirPreHomeRewriteDriver::default()
            .with_trace(trace)
            .run_fixed_point(routine, |r, c| {
                crate::mir6502::rewrite::call_predicates::discover_argument_snapshots(
                    r, c, layout,
                )
            })
            .map_err(|e| {
                vec![MirDiagnostic::routine(
                    &routine.name,
                    format!("argument snapshot transaction: {e:?}"),
                )]
            })?;
        if result.applied > 0 {
            proofs.insert(routine.id, facts);
        }
    }
    Ok(proofs)
}

// Each accepted snapshot avoids staging the same argument across a predicate.
// The ABI check applies again once final physical homes are known.
pub(in crate::mir6502) fn plan(
    p: &mut MirProgram, origin: u16, trace: &crate::mir6502::trace::Trace,
    checks: &crate::mir6502::selection::transaction::StructuralChecks,
) -> Result<usize, Vec<MirDiagnostic>> {
    let layout = MaterializeLayout::new(p, origin);
    let proofs = snapshots(p, &layout, trace)?;
    let count = proofs.len();
    if count > 0 {
        checks.retain(move |image| {
            let layout = MaterializeLayout::new(image, origin);
            proofs.iter().all(|(id, facts)| {
                image.routines.iter().find(|r| r.id == *id).is_some_and(|r| {
                    facts.iter().all(|(fact, call)| {
                        physical_source(r, &layout, &fact.source, fact.width, call)
                    })
                })
            })
        });
    }
    Ok(count)
}

#[allow(dead_code)]
pub(in crate::mir6502) fn materialize_costed(
    original: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    report: bool,
) -> Result<crate::mir6502::preparation::PreparedProgram, Vec<MirDiagnostic>> {
    materialize_costed_traced(&crate::mir6502::selection::Driver::default(), original, config, origin, runtime, report, &crate::mir6502::trace::Trace::disabled())
}

pub(in crate::mir6502) fn materialize_costed_traced(
    driver: &crate::mir6502::selection::Driver,
    original: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    report: bool,
    trace: &crate::mir6502::trace::Trace,
) -> Result<crate::mir6502::preparation::PreparedProgram, Vec<MirDiagnostic>> {
    let mut guarded = false;
    let result = trace.run("call_predicates", |trace| {
        trace.snapshot("attempt-input", &original);

        let layout = MaterializeLayout::new(&original, origin);
        let mut selected = original.clone();
        let proofs = snapshots(&mut selected, &layout, trace)?;
        let mut off = config.clone();
        off.enable_call_predicate_arguments = false;
        off.enable_call_predicate_abi = false;
        if proofs.is_empty() {
            return trace.run("fallback-or-selected-replay", |trace| driver.after(crate::mir6502::selection::Family::Call,
                original, &off, origin, runtime, report, trace,
            ));
        }
        let baseline = trace.run("baseline-materialization", |trace| driver.after(crate::mir6502::selection::Family::Call,
            original.clone(),
            &off,
            origin,
            runtime,
            false,
            trace,
        ))?;
        let mut trial = trace.run("candidate-materialization", |trace| driver.after(crate::mir6502::selection::Family::Call,
            selected.clone(),
            config,
            origin,
            runtime,
            false,
            trace,
        ))?;
        let baseline_cost = baseline.measure(origin, trace);
        let trial_cost = trial.measure(origin, trace);
        let placed = MaterializeLayout::new(&trial, origin);
        let mut accepted = BTreeSet::new();
        for (id, facts) in &proofs {
            let r = trial.routines.iter().find(|r| r.id == *id).unwrap();
            if facts
                .iter()
                .all(|(fact, call)| physical_source(r, &placed, &fact.source, fact.width, call))
                && baseline_cost
                    .as_ref()
                    .and_then(|c| c.routine(*id))
                    .zip(trial_cost.as_ref().and_then(|c| c.routine(*id)))
                    .is_some_and(|(old, new)| new <= old)
            {
                accepted.insert(*id);
            }
        }
        if accepted.len() != proofs.len() && !accepted.is_empty() {
            for r in &mut selected.routines {
                if proofs.contains_key(&r.id) && !accepted.contains(&r.id) {
                    *r = original
                        .routines
                        .iter()
                        .find(|old| old.id == r.id)
                        .unwrap()
                        .clone();
                }
            }
            trial = trace.run("candidate-materialization", |trace| driver.after(crate::mir6502::selection::Family::Call,
                selected.clone(),
                config,
                origin,
                runtime,
                false,
                trace,
            ))?;
        }
        // Reconfirm after rollback: placement and relaxed branches may have moved.
        let placed = MaterializeLayout::new(&trial, origin);
        let final_cost = trial.measure(origin, trace);
        if !baseline_cost
            .as_ref()
            .zip(final_cost.as_ref())
            .is_some_and(|(old, new)| new.bytes <= old.bytes)
            || accepted.iter().any(|id| {
                let r = trial.routines.iter().find(|r| r.id == *id).unwrap();
                !proofs[id]
                    .iter()
                    .all(|(fact, call)| physical_source(r, &placed, &fact.source, fact.width, call))
                    || !baseline_cost
                        .as_ref()
                        .and_then(|c| c.routine(*id))
                        .zip(final_cost.as_ref().and_then(|c| c.routine(*id)))
                        .is_some_and(|(old, new)| new <= old)
            })
        {
            accepted.clear();
        }
        guarded = !accepted.is_empty();
        if guarded && driver.is_bounded() {
            let mut proofs = proofs.clone();
            proofs.retain(|id, _| accepted.contains(id));
            let owners: Vec<_> = selected.routines.iter().filter(|r| accepted.contains(&r.id)).cloned().collect();
            driver.protect(move |source, image| {
                let placed = MaterializeLayout::new(image, origin);
                owners.iter().all(|owner| source.routines.contains(owner)
                    && image.routines.iter().find(|r| r.id == owner.id).is_some_and(|r|
                        proofs[&owner.id].iter().all(|(fact, call)|
                            physical_source(r, &placed, &fact.source, fact.width, call))))
            });
        }
        trace.decision("call_predicates", proofs.keys().copied(), |id| {
            accepted.contains(&id)
        });
        if report {
            let mut stats = MirPeepholeStats::with_trace(trace);
            for id in proofs.keys() {
                stats.record(
                    *id,
                    if accepted.contains(id) {
                        "call-predicate-applied"
                    } else {
                        "call-predicate-declined"
                    },
                );
            }
            maybe_report_peepholes(&original, &stats, config);
            if !driver.is_bounded() && stats::reporting_enabled(config) {
                return trace.run("selected-reporting-replay", |trace| driver.after(crate::mir6502::selection::Family::Call,
                    if accepted.is_empty() {
                        original
                    } else {
                        selected
                    },
                    if accepted.is_empty() { &off } else { config },
                    origin,
                    runtime,
                    true,
                    trace,
                ));
            }
        }
        Ok(if accepted.is_empty() { baseline } else { trial })
    });
    result.map(|p| p.guard_checkpoint(guarded))
}

/// Each diamond is committed as a whole routine candidate. Every commit gets a
/// new generation and rebuilds the immutable CFG/use-def/liveness snapshot.
pub(super) fn carry_predicate_into_abi(
    routine: &mut MirRoutine,
    layout: &MaterializeLayout,
    stats: &mut MirPeepholeStats,
) -> Result<(), Vec<MirDiagnostic>> {
    let mut generation = MirRoutineGeneration::initial();
    loop {
        let snapshot = PreHomeAnalysisSnapshot::new(routine, generation).map_err(|e| {
            vec![MirDiagnostic::routine(
                &routine.name,
                format!("predicate ABI CFG: {e:?}"),
            )]
        })?;
        let context = PreHomeRewriteContext::new(&snapshot);
        let plan = routine.blocks.iter().find_map(|b| {
            b.ops.iter().enumerate().find_map(|(i, _)| {
                crate::mir6502::rewrite::predicate_abi::discover_predicate_abi(
                    routine,
                    &context,
                    context.point(MirSite::Op {
                        block: b.id,
                        op_index: i,
                    }),
                    layout,
                )
            })
        });
        let Some(plan) = plan else { return Ok(()) };
        if !crate::mir6502::rewrite::predicate_abi::apply_predicate_abi(routine, generation, plan) {
            return Err(vec![MirDiagnostic::routine(
                &routine.name,
                "predicate ABI transaction rejected",
            )]);
        }
        generation = generation.next();
        stats.record(routine.id, "call-predicate-abi-home");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_structural_predicate_preserves_physical_sources() {
        let mut p = crate::mir6502::analysis::call_predicates::tests::program();
        let checks = Default::default();
        let trace = crate::mir6502::trace::Trace::disabled();
        assert!(plan(&mut p, 0x3000, &trace, &checks).unwrap() > 0);
        checks.validate(&p).unwrap();
        assert_eq!(plan(&mut p, 0x3000, &trace, &checks).unwrap(), 0);
    }

    #[test]
    fn call_predicate_abi_selection_removes_all_argument_spills() {
        let p = crate::mir6502::analysis::call_predicates::tests::program();
        for runtime in [
            crate::runtime::Runtime::ActionCart,
            crate::runtime::Runtime::Standalone,
        ] {
            let mut on = Mir6502Config::optimized();
            on.enable_small_leaf_inlining = false;
            use crate::mir6502::selection::{Driver, Family};
            let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
            let trace = crate::mir6502::trace::Trace::with_counts(counts.clone());
            let fixed = Driver::new(true).bounded(&[Family::Motion, Family::Comparison,
                Family::Call, Family::Address, Family::Captured], None, p.clone(), &on, 0x3000, runtime, &trace).unwrap();
            assert!(fixed.guarded && fixed.checkpoint().is_none());
            assert!(fixed.routines.iter().find(|r| r.name == "Forward").unwrap().frame.spills.is_empty());
            assert_eq!(counts.borrow()["core_entry_baseline"], 1);
            let trial = crate::mir6502::materialize_program_with_origin_and_runtime(
                p.clone(),
                &on,
                0x3000,
                runtime,
            )
            .unwrap();
            let r = trial.routines.iter().find(|r| r.name == "Forward").unwrap();
            assert_eq!(r.frame.spills.len(), 0);
            assert_eq!(
                r.frame.params.iter().map(|p| p.storage_size).sum::<u16>(),
                5
            );
            let other = trial
                .routines
                .iter()
                .find(|r| r.name == "PredicateFirst")
                .unwrap();
            assert_eq!(
                other
                    .frame
                    .locals
                    .iter()
                    .map(|p| p.storage_size)
                    .sum::<u16>(),
                1
            );
        }
    }
    #[test]
    fn call_predicate_selection_removes_word_spills_with_bounded_final_cost() {
        let p = crate::mir6502::analysis::call_predicates::tests::program();
        let mut on = Mir6502Config::optimized();
        on.enable_small_leaf_inlining = false;
        on.enable_call_predicate_abi = false;
        let mut off = on.clone();
        off.enable_call_predicate_arguments = false;
        for runtime in [
            crate::runtime::Runtime::ActionCart,
            crate::runtime::Runtime::Standalone,
        ] {
            let baseline = crate::mir6502::materialize_program_with_origin_and_runtime(
                p.clone(),
                &off,
                0x3000,
                runtime,
            )
            .unwrap();
            let trial = crate::mir6502::materialize_program_with_origin_and_runtime(
                p.clone(),
                &on,
                0x3000,
                runtime,
            )
            .unwrap();
            let r = trial.routines.iter().find(|r| r.name == "Forward").unwrap();
            assert_eq!(r.frame.spills.len(), 1);
            assert_eq!(
                r.frame.params.iter().map(|p| p.storage_size).sum::<u16>(),
                5
            );
            let old = Cost::measure(&baseline, 0x3000).unwrap();
            let new = Cost::measure(&trial, 0x3000).unwrap();
            assert!(new.routine(r.id).unwrap() < old.routine(r.id).unwrap());
            assert!(new.bytes <= old.bytes);
        }
    }
}
