//! Separately costed final family. Bounds never leak into generic retention.
use super::*;
use crate::mir6502::MirRoutineAbi;
use crate::mir6502::analysis::{address_ranges::MirAddressRanges, sites::MirRoutineGeneration};
use crate::mir6502::rewrite::{driver::apply_compound_region, plan::MirCompoundRegionPlan};

/// Cheap admission before cloning source MIR or running numeric analysis.
/// This tests only a target shape; it supplies no semantic range assumption.
pub(in crate::mir6502) fn has_candidate(program: &MirProgram) -> bool {
    program
        .routines
        .iter()
        .filter(|r| r.abi == MirRoutineAbi::Action)
        .any(|r| {
            r.blocks.iter().any(|b| {
                let Some(i) = b.ops.len().checked_sub(9) else {
                    return false;
                };
                i > 0
                    && matches!(b.terminator, MirTerminator::Return)
                    && matches!(
                        b.ops[i - 1],
                        MirOp::Call {
                            target: MirCallTarget::Routine(_),
                            ..
                        }
                    )
                    && record_bases::setup_pair(&b.ops[i..i + 4]).is_some()
                    && record_bases::setup_pair(&b.ops[i + 4..i + 8]).is_some()
                    && matches!(
                        b.ops[i + 8],
                        MirOp::IndirectByteCompound {
                            op: MirBinaryOp::Add,
                            offset: 0,
                            ..
                        }
                    )
            })
        })
}

fn apply_ranges(
    baseline: &MirProgram,
    source: &RewriteInput<'_>,
    map: &MirPhysicalMemory,
    ranges: &MirAddressRanges<'_>,
) -> Option<(MirProgram, BTreeSet<RoutineId>)> {
    let proofs = source.program();
    let calls = CallWrites::from_input(source, map)
        .with_bounded_machine_calls(proofs)
        .with_range_inputs(baseline, ranges);
    let known = source.summaries();
    let mut proposed = baseline.clone();
    let mut affected = BTreeSet::new();
    for r in &mut proposed.routines {
        // Only unchanged baseline generations can consume source receipts.
        let selected=r.blocks.iter().find_map(|b| {
            let index=b.ops.len().checked_sub(9)?;
            let MirOp::Call { target:MirCallTarget::Routine(id),.. }=b.ops.get(index.checked_sub(1)?)? else { return None; };
            ranges.homes_for_call(r,*id,MirRoutineGeneration::initial())?;
            let (point,_)=ranges.for_call(r,*id,MirRoutineGeneration::initial())?;
            if point.site!=(MirSite::Op {block:b.id,op_index:index-1}) { return None; }
            let snapshot=crate::mir6502::analysis::posthome::PostHomeAnalysisSnapshot::new_with_known_callees(r,MirRoutineGeneration::initial(),known).ok()?;
            let c=PostHomeRewriteContext::new(&snapshot);
            c.bounded_compound_region(c.point(MirSite::Op {block:b.id,op_index:index}),map,&calls)
        });
        if let Some(proof) = selected {
            let plan = MirCompoundRegionPlan { proof };
            if !apply_compound_region(r, MirRoutineGeneration::initial(), known, map, &plan) {
                return None;
            }
            affected.insert(r.id);
        }
    }
    Some((proposed, affected))
}

#[allow(dead_code)]
fn profitable(
    baseline: &MirProgram,
    proposed: &MirProgram,
    affected: &BTreeSet<RoutineId>,
    origin: u16,
) -> bool {
    profitable_traced(
        &PreEmission::new(baseline, origin), &PreEmission::new(proposed, origin),
        affected, &crate::mir6502::trace::Trace::disabled(),
    )
}

fn profitable_traced(
    baseline: &PreEmission<'_>,
    proposed: &PreEmission<'_>,
    affected: &BTreeSet<RoutineId>,
    trace: &crate::mir6502::trace::Trace,
) -> bool {
    match (
        address_values::Cost::measure_input(baseline, trace),
        address_values::Cost::measure_input(proposed, trace),
    ) {
        (Some(old), Some(new)) => {
            new.bytes < old.bytes && affected.iter().all(|id| new.does_not_grow(&old, *id))
        }
        _ => false,
    }
}

#[allow(dead_code)]
pub(in crate::mir6502) fn select_costed(
    baseline: MirProgram,
    ranges: &MirAddressRanges<'_>,
    origin: u16,
    config: &Mir6502Config,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    select_costed_traced(
        LateProgram::new(baseline, origin), ranges, config, &crate::mir6502::trace::Trace::disabled(),
    ).map(LateProgram::into_program)
}

pub(in crate::mir6502) fn select_costed_traced(
    input: LateProgram,
    ranges: &MirAddressRanges<'_>,
    config: &Mir6502Config,
    trace: &crate::mir6502::trace::Trace,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    trace.run("pointer_retention/checked_ranges", |trace| {
        let baseline = input.program();
        trace.snapshot("attempt-input", baseline);

        let original = input.view();
        let Some(map) = memory_traced(&original, baseline, trace) else {
            return Ok(input);
        };
        let source = RewriteInput::new(baseline);
        let Some((proposed, affected)) = apply_ranges(baseline, &source, &map, ranges) else {
            return Ok(input);
        };
        if affected.is_empty() {
            return Ok(input);
        }
        let trial = input.proposal(proposed);
        let proposed = trial.program();
        let proposal = RewriteInput::new(proposed);
        let old = source.summaries();
        let new = proposal.summaries();
        let exits = baseline.routines.iter().all(|r| {
            let (Some(a), Some(b)) = (old.get(r.id), new.get(r.id)) else {
                return old.get(r.id).is_none();
            };
            (!old.accumulator_summary_is_observable(r.id) || a.accumulator() == b.accumulator())
                && (a.zn().is_none() || a.zn() == b.zn())
                && [MirReg::A, MirReg::X, MirReg::Y]
                    .into_iter()
                    .all(|v| !a.preserves_register(v) || b.preserves_register(v))
                && [0xAA, 0xAC, 0xAE].into_iter().all(|v| {
                    !a.preserves_fixed_pair(MirFixedZpSlot(v), old.fixed_storage())
                        || b.preserves_fixed_pair(MirFixedZpSlot(v), new.fixed_storage())
                })
        });
        let candidate = trial.view();
        let replay = memory_traced(&candidate, baseline, trace)
            .filter(|m| {
                !proposed.routines.iter().any(|r| matches!(r.blocks.first().and_then(|b| b.ops.first()),
                    Some(MirOp::SArgsCapture { generated: Some(_), .. })))
                    || crate::mir6502::sargs::current(proposed, m, config)
            })
            .and_then(|m| apply_ranges(baseline, &proposal, &m, ranges))
            .is_some_and(|(p, a)| &p == proposed && a == affected);
        let accepted = exits
            && replay
            && candidate.verify().is_ok()
            && baseline
                .routines
                .iter()
                .zip(&proposed.routines)
                .all(|(a, b)| a.frame == b.frame)
            && profitable_traced(&original, &candidate, &affected, trace);
        trace.decision(
            "pointer_retention/checked_ranges",
            affected.iter().copied(),
            |_| accepted,
        );
        let mut stats = MirPeepholeStats::with_trace(trace);
        for id in affected {
            stats.record(
                id,
                if accepted {
                    "pointer-retention-checked-compound"
                } else {
                    "pointer-retention-checked-declined-final-proof-or-cost"
                },
            );
        }
        maybe_report_peepholes(if accepted { proposed } else { baseline }, &stats, config);
        Ok(if accepted { trial } else { input })
    })
}

pub(in crate::mir6502) fn replay_selected(
    before: &MirProgram, selected: &MirProgram, map: &MirPhysicalMemory,
    ranges: &MirAddressRanges<'_>,
) -> bool {
    // Receipts remain bound to the immutable pre-T10 snapshot, never to cleanup's indices.
    apply_ranges(before, &RewriteInput::new(selected), map, ranges).is_some_and(|(p, _)| p == *selected)
}

#[cfg(test)]
mod qualification;
