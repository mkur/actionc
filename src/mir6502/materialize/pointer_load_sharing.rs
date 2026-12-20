//! Share two ordinary pointer reads within one fully restored machine window.
use super::*;
use crate::mir6502::{PreEmission, RewriteInput};
use crate::mir6502::analysis::{
    pointer_load_sharing as facts, record_bases::MirPhysicalMemory, sites::MirSite,
};
use crate::mir6502::rewrite::{
    context::{MirExitStateChange, PostHomeRewriteContext},
    plan::MirPostHomeRewritePlan,
    posthome::structural_plan,
};

fn discover(
    r: &super::super::ir::MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    memory: &MirPhysicalMemory,
    ids: &BTreeMap<MirBlockId, Vec<usize>>,
    seen: &mut BTreeSet<(MirSite, &'static str)>,
) -> Vec<MirPostHomeRewritePlan> {
    for b in &r.blocks {
        for (i, ops) in b.ops.windows(facts::WINDOW).enumerate() {
            if facts::shape(ops).is_err() {
                continue;
            }
            let key = MirSite::Op {
                block: b.id,
                op_index: ids[&b.id][i],
            };
            seen.insert((key, "pointer-load-sharing-candidate"));
            let proof = match c.pointer_load_sharing(
                c.point(MirSite::Op {
                    block: b.id,
                    op_index: i,
                }),
                memory,
            ) {
                Ok(proof) => proof,
                Err(reason) => {
                    let stat = match reason {
                        facts::Blocker::Storage => "pointer-load-sharing-blocked-storage",
                        facts::Blocker::Placement => "pointer-load-sharing-blocked-placement",
                        facts::Blocker::Overlap => "pointer-load-sharing-blocked-overlap",
                        _ => "pointer-load-sharing-blocked-shape",
                    };
                    seen.insert((key, stat));
                    continue;
                }
            };
            if let Some(mut plan) = structural_plan(
                r,
                c,
                b.id,
                i..i + facts::WINDOW,
                facts::replacement(ops).unwrap(),
                MirExitStateChange::default(),
                "pointer-load-sharing-selected",
                42,
            ) {
                plan.witness = Some(
                    crate::mir6502::rewrite::plan::MirPostHomeWitness::PointerLoadSharing(proof),
                );
                return vec![plan];
            }
            seen.insert((key, "pointer-load-sharing-blocked-region-proof"));
        }
    }
    vec![]
}

fn has_candidate(p: &MirProgram) -> bool {
    p.routines.iter().flat_map(|r| &r.blocks).any(|b| {
        b.ops
            .windows(facts::WINDOW)
            .any(|ops| facts::shape(ops).is_ok())
    })
}

#[allow(dead_code)]
fn apply(
    baseline: &MirProgram,
    memory: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    apply_traced(&RewriteInput::new(baseline), memory, eligible, &crate::mir6502::trace::Trace::disabled())
}

fn apply_traced(
    source: &RewriteInput<'_>,
    memory: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
    trace: &crate::mir6502::trace::Trace,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    let baseline = source.program();
    let callees = source.summaries();
    let mut proposed = baseline.clone();
    let mut stats = MirPeepholeStats::with_trace(trace);
    let mut affected = BTreeSet::new();
    for r in &mut proposed.routines {
        if eligible.is_some_and(|ids| !ids.contains(&r.id))
            || !r.blocks.iter().any(|b| {
                b.ops
                    .windows(facts::WINDOW)
                    .any(|ops| facts::shape(ops).is_ok())
            })
        {
            continue;
        }
        let mut ids = r
            .blocks
            .iter()
            .map(|b| (b.id, (0..b.ops.len()).collect::<Vec<_>>()))
            .collect::<BTreeMap<_, _>>();
        let mut seen = BTreeSet::new();
        let rounds = r.blocks.iter().map(|b| b.ops.len()).sum::<usize>() + 1;
        let result = MirPostHomeRewriteDriver::with_max_rounds(rounds).with_trace(trace)
            .run_fixed_point_with_physical_memory(r, callees, memory, |r, c| {
                let plans = discover(r, c, memory, &ids, &mut seen);
                // Keep the original first-load identity across index shifts so a
                // previously blocked neighbor is not counted again after motion.
                for p in &plans {
                    let positions = ids.get_mut(&p.block).unwrap();
                    let old = positions[p.range.clone()].to_vec();
                    positions.splice(
                        p.range.clone(),
                        [0, 7, 1, 2, 3, 9, 4, 5, 10].map(|i| old[i]),
                    );
                }
                plans
            })
            .ok()?;
        for (_, stat) in seen {
            stats.record(r.id, stat);
        }
        if result.applied > 0 {
            affected.insert(r.id);
        }
        record_prehome_rewrite_result(r.id, result, &mut stats);
    }
    Some((proposed, stats, affected))
}

fn exit_facts_preserved(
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
        && [MirReg::X, MirReg::Y]
            .iter()
            .all(|&r| !a.preserves_register(r) || b.preserves_register(r))
}
#[allow(dead_code)]
fn image_size(p: &MirProgram, origin: u16, runtime: crate::runtime::Runtime) -> Option<usize> {
    PreEmission::new(p, origin).image_size(runtime, &crate::mir6502::trace::Trace::disabled())
}

#[allow(dead_code)]
pub(in crate::mir6502) fn select_costed(
    baseline: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    select_costed_traced(baseline, config, origin, runtime, &crate::mir6502::trace::Trace::disabled())
}

pub(in crate::mir6502) fn select_costed_traced(
    baseline: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    trace.run("pointer_load_sharing", |trace| {
        trace.snapshot("attempt-input", &baseline);

        if !has_candidate(&baseline) {
            return Ok(baseline);
        }
        let original = PreEmission::new(&baseline, origin);
        let Some(memory) =
            register_copies::physical_memory_input(&original, &baseline, trace)
        else {
            return Ok(baseline);
        };
        let source = RewriteInput::new(&baseline);
        let Some((mut proposed, mut stats, affected)) =
            apply_traced(&source, &memory, None, trace)
        else {
            return Ok(baseline);
        };
        if affected.is_empty() {
            maybe_report_peepholes(&baseline, &stats, config);
            return Ok(baseline);
        }
        let trial = PreEmission::new(&proposed, origin);
        let old = address_values::Cost::measure_input(&original, trace);
        let cost = address_values::Cost::measure_input(&trial, trace);
        let callees = source.summaries();
        let proposal = RewriteInput::new(&proposed);
        let exits_before_filter = proposal.summaries();
        // Keep the original decline reason even if a routine is restored.
        let declined_exits: BTreeSet<_> = affected.iter().copied()
            .filter(|&id| !exit_facts_preserved(callees, exits_before_filter, id))
            .collect();
        let mut accepted = affected
            .iter()
            .copied()
            .filter(|&id| {
                old.as_ref()
                    .zip(cost.as_ref())
                    .is_some_and(|(a, b)| b.does_not_grow(a, id))
                    && !declined_exits.contains(&id)
            })
            .collect::<BTreeSet<_>>();
        let (candidate, proposal) = if accepted == affected {
            (trial, proposal)
        } else {
            for r in &mut proposed.routines {
                if affected.contains(&r.id) && !accepted.contains(&r.id) {
                    *r = baseline
                        .routines
                        .iter()
                        .find(|old| old.id == r.id)
                        .unwrap()
                        .clone();
                }
            }
            (PreEmission::new(&proposed, origin), RewriteInput::new(&proposed))
        };
        if !accepted.is_empty() {
            let replay =
                register_copies::physical_memory_input(&candidate, &baseline, trace)
                    .and_then(|m| apply_traced(&source, &m, Some(&accepted), trace))
                    .is_some_and(|(p, _, _)| p == proposed);
            let final_callees = proposal.summaries();
            let good = replay
                && candidate.verify().is_ok()
                && baseline
                    .routines
                    .iter()
                    .zip(&proposed.routines)
                    .all(|(a, b)| {
                        a.frame == b.frame && exit_facts_preserved(callees, final_callees, a.id)
                    })
                && old
                    .as_ref()
                    .zip(address_values::Cost::measure_input(&candidate, trace))
                    .is_some_and(|(a, b)| {
                        b.bytes <= a.bytes && accepted.iter().all(|&id| b.does_not_grow(a, id))
                    })
                && original.image_size(runtime, trace)
                    .zip(candidate.image_size(runtime, trace))
                    .is_some_and(|(a, b)| b < a);
            if !good {
                accepted.clear();
            }
        }
        trace.decision("pointer_load_sharing", affected.iter().copied(), |id| {
            accepted.contains(&id)
        });
        for id in affected {
            let stat = if accepted.contains(&id) {
                "pointer-load-sharing-applied"
            } else if declined_exits.contains(&id) {
                "pointer-load-sharing-declined-callee-exit"
            } else {
                "pointer-load-sharing-declined-final-proof-or-cost"
            };
            stats.record_many(
                id,
                stat,
                stats.count_for(id, "pointer-load-sharing-selected"),
            );
        }
        let result = if accepted.is_empty() {
            baseline
        } else {
            proposed
        };
        maybe_report_peepholes(&result, &stats, config);
        Ok(result)
    })
}

#[cfg(test)]
#[path = "pointer_load_sharing_tests.rs"]
mod tests;

pub(in crate::mir6502) fn replay_selected(
    before: &MirProgram, selected: &MirProgram, map: &MirPhysicalMemory,
    eligible: &BTreeSet<RoutineId>, trace: &crate::mir6502::trace::Trace,
) -> bool {
    apply_traced(&RewriteInput::new(before), map, Some(eligible), trace).is_some_and(|(p, _, _)| p == *selected)
}
