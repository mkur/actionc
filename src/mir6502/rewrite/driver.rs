#![allow(dead_code)] // Production matcher migration begins in the next slice.

use std::collections::{BTreeMap, BTreeSet};

use crate::mir6502::analysis::effects::{
    MirFlagSet, MirHomeByte, MirMemoryRange, MirTempAccess, classify_op,
};
use crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries;
use crate::mir6502::analysis::machine_values::MirMachineMemoryMap;
use crate::mir6502::analysis::posthome::PostHomeAnalysisSnapshot;
use crate::mir6502::analysis::prehome::PreHomeAnalysisSnapshot;
use crate::mir6502::analysis::sites::{MirRoutineGeneration, MirSite};
use crate::mir6502::analysis::use_def::{MirDefSite, MirTempLane};
use crate::mir6502::ir::{
    MirAddr, MirAddressConsumer, MirBlockId, MirCond, MirFixedZpSlot, MirMem, MirOp,
    MirPointerPair, MirReg, MirRegisterSet, MirRoutine, MirTerminator, MirValue, MirWidth,
};
use crate::mir6502::rewrite::context::{
    MirBlockedRewriteSite, MirProof, PostHomeRewriteContext, PreHomeRewriteContext,
};
use crate::mir6502::rewrite::plan::{
    MirEffectDelta, MirFactClass, MirPostHomeRewritePlan, MirRewritePlan,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum MirRewriteError {
    InvalidCfg,
    StalePlan {
        expected: MirRoutineGeneration,
        actual: MirRoutineGeneration,
    },
    UnknownBlock(MirBlockId),
    InvalidRange {
        block: MirBlockId,
        start: usize,
        end: usize,
        op_count: usize,
    },
    InvalidDeclaration {
        stat: &'static str,
        message: String,
    },
    DidNotConverge {
        max_rounds: usize,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirRewriteRunResult {
    pub rounds: usize,
    pub analysis_builds: usize,
    pub candidates: usize,
    pub applied: usize,
    pub overlap_rejections: usize,
    pub applied_by_stat: BTreeMap<&'static str, usize>,
    pub blocked: usize,
    pub blocked_by_reason: BTreeMap<&'static str, usize>,
    pub blocked_by_stat: BTreeMap<&'static str, usize>,
    pub blocked_sites: Vec<MirBlockedRewriteSite>,
    pub estimated_bytes_saved: usize,
    pub estimated_cycles_saved: usize,
    pub converged: bool,
}

impl MirRewriteRunResult {
    fn record_blocked_site(&mut self, site: MirBlockedRewriteSite) {
        if self.blocked_sites.contains(&site) {
            return;
        }
        self.blocked += 1;
        *self.blocked_by_reason.entry(site.reason).or_default() += 1;
        *self.blocked_by_stat.entry(site.stat).or_default() += 1;
        self.blocked_sites.push(site);
    }
}

#[derive(Debug, Clone)]
pub(in crate::mir6502) struct MirPreHomeRewriteDriver {
    trace: crate::mir6502::trace::Trace,
    trace_active: bool,
    trace_family: &'static str,
    generation: MirRoutineGeneration,
    max_rounds: usize,
}

impl Default for MirPreHomeRewriteDriver {
    fn default() -> Self {
        Self {
            trace: crate::mir6502::trace::Trace::disabled(),
            trace_active: false,
            trace_family: "local-rewrite",
            generation: MirRoutineGeneration::initial(),
            max_rounds: 32,
        }
    }
}

impl MirPreHomeRewriteDriver {
    pub(in crate::mir6502) fn with_trace_named(
        mut self,
        trace: &crate::mir6502::trace::Trace,
        family: &'static str,
    ) -> Self {
        self.trace = trace.clone();
        self.trace_family = family;
        self
    }

    pub(in crate::mir6502) fn with_trace(mut self, trace: &crate::mir6502::trace::Trace) -> Self {
        self.trace = trace.clone();
        self
    }

    pub(in crate::mir6502) fn generation(&self) -> MirRoutineGeneration {
        self.generation
    }

    pub(in crate::mir6502) fn with_max_rounds(max_rounds: usize) -> Self {
        Self {
            max_rounds,
            ..Self::default()
        }
    }

    pub(in crate::mir6502) fn run_fixed_point<Discover>(
        &mut self,
        routine: &mut MirRoutine,
        discover: Discover,
    ) -> Result<MirRewriteRunResult, MirRewriteError>
    where
        Discover: FnMut(&MirRoutine, &PreHomeRewriteContext<'_, '_>) -> Vec<MirRewritePlan>,
    {
        self.run_fixed_point_by_key(routine, discover, |routine| {
            routine
                .blocks
                .iter()
                .map(|block| block.ops.len())
                .sum::<usize>()
        })
    }

    pub(in crate::mir6502) fn run_fixed_point_by_key<Discover, Metric, Key>(
        &mut self,
        routine: &mut MirRoutine,
        mut discover: Discover,
        mut metric: Metric,
    ) -> Result<MirRewriteRunResult, MirRewriteError>
    where
        Discover: FnMut(&MirRoutine, &PreHomeRewriteContext<'_, '_>) -> Vec<MirRewritePlan>,
        Metric: FnMut(&MirRoutine) -> Key,
        Key: Ord,
    {
        let parent = self.trace.clone();
        let was_active = self.trace_active;
        let invocation = parent.child("rewrite-driver", self.trace_family);
        self.trace = invocation.clone();
        self.trace_active = true;
        let result = (|| {
            let mut result = MirRewriteRunResult::default();
            for _ in 0..self.max_rounds {
                result.rounds += 1;
                let _layout_round = self.trace.layout_round(routine.id, self.generation.number().into());
                let snapshot = PreHomeAnalysisSnapshot::new(routine, self.generation)
                    .map_err(|_| MirRewriteError::InvalidCfg)?;
                self.trace
                    .driver_round(routine, self.generation, "pre-home");
                result.analysis_builds += 1;
                self.trace.count("rewrite_analysis_builds", 1);
                let context = PreHomeRewriteContext::new(&snapshot);
                let plans = discover(routine, &context);
                for plan in &plans {
                    self.trace.prehome_plan(routine, plan, "candidate");
                }
                if self.trace.counting() {
                    self.trace.count("rewrite_scans", 1);
                    self.trace.count("rewrite_proposals", plans.len());
                    self.trace.count("rewrite_unchanged_scans", usize::from(plans.is_empty()));
                }
                result.candidates += plans.len();
                drop(snapshot);
                if plans.is_empty() {
                    result.converged = true;
                    return Ok(result);
                }

                let before = metric(routine);
                let batch = self.apply_batch(routine, plans)?;
                result.overlap_rejections += batch.overlap_rejections;
                result.estimated_bytes_saved += batch.estimated_bytes_saved;
                result.estimated_cycles_saved += batch.estimated_cycles_saved;
                result.applied += batch.applied.len();
                for stat in batch.applied {
                    *result.applied_by_stat.entry(stat).or_default() += 1;
                }
                for (stat, count) in batch.observations {
                    *result.applied_by_stat.entry(stat).or_default() += count;
                }
                let after = metric(routine);
                if after >= before {
                    return Err(MirRewriteError::InvalidDeclaration {
                        stat: "pre-home-fixed-point",
                        message: "rewrite batch did not reduce its declared metric".to_string(),
                    });
                }
            }
            Err(MirRewriteError::DidNotConverge {
                max_rounds: self.max_rounds,
            })
        })();
        self.trace = parent;
        self.trace_active = was_active;
        invocation.event("attempt-end", ||serde_json::json!({"scope":"rewrite-driver",
            "status":if result.is_ok(){"completed"}else{"failed"},
            "work":result.as_ref().ok().map(|r: &MirRewriteRunResult|serde_json::json!({"rounds":r.rounds,"analysis_builds":r.analysis_builds,"candidates":r.candidates,"applied":r.applied,"overlap_rejections":r.overlap_rejections}))}));
        result
    }

    pub(in crate::mir6502) fn apply_batch(
        &mut self,
        routine: &mut MirRoutine,
        plans: Vec<MirRewritePlan>,
    ) -> Result<MirAppliedBatch, MirRewriteError> {
        if self.trace_active {
            return self.apply_batch_impl(routine, plans);
        }
        let parent = self.trace.clone();
        let invocation = parent.child("rewrite-driver", "pre-home-batch");
        self.trace = invocation.clone();
        let _layout_round = self.trace.layout_round(routine.id, self.generation.number().into());
        self.trace.driver_round(routine, self.generation, "pre-home");
        let result = self.apply_batch_impl(routine, plans);
        self.trace = parent;
        invocation.event("attempt-end", ||serde_json::json!({"scope":"rewrite-driver","status":if result.is_ok(){"completed"}else{"failed"}}));
        result
    }

    pub(in crate::mir6502) fn apply_batch_impl(
        &mut self,
        routine: &mut MirRoutine,
        plans: Vec<MirRewritePlan>,
    ) -> Result<MirAppliedBatch, MirRewriteError> {
        for plan in &plans {
            validate_plan(routine, self.generation, plan)?;
        }
        let candidates = plans.len();
        let selected = select_non_overlapping_traced(routine, plans, &self.trace);
        let overlap_rejections = candidates.saturating_sub(selected.len());
        let estimated_bytes_saved = selected
            .iter()
            .map(|plan| usize::from(plan.estimated_byte_saving))
            .sum();
        let estimated_cycles_saved = selected
            .iter()
            .map(|plan| usize::from(plan.estimated_cycle_saving))
            .sum();
        let mut by_block = BTreeMap::<MirBlockId, Vec<MirRewritePlan>>::new();
        for plan in selected {
            by_block.entry(plan.block).or_default().push(plan);
        }
        let mut applied = Vec::new();
        let mut observations = BTreeMap::new();
        for (block, mut plans) in by_block {
            let block_index = routine
                .blocks
                .iter()
                .position(|candidate| candidate.id == block)
                .expect("validated rewrite block");
            plans.sort_by_key(|plan| std::cmp::Reverse(plan.range.start));
            for plan in plans {
                self.trace.prehome_plan(routine, &plan, "applied");
                for (stat, count) in &plan.observations {
                    *observations.entry(*stat).or_default() += *count;
                }
                let block = &mut routine.blocks[block_index];
                let range = plan.range.clone();
                let replacement_len = plan.replacement.len();
                block.ops.splice(range.clone(), plan.replacement);
                shift_fused_compare_producer_after_splice(
                    block.id,
                    &mut block.terminator,
                    &range,
                    replacement_len,
                );
                applied.push(plan.stat);
            }
        }
        if !applied.is_empty() {
            self.generation = self.generation.next();
        }
        Ok(MirAppliedBatch {
            applied,
            overlap_rejections,
            observations,
            estimated_bytes_saved,
            estimated_cycles_saved,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirAppliedBatch {
    pub applied: Vec<&'static str>,
    pub overlap_rejections: usize,
    pub observations: BTreeMap<&'static str, usize>,
    pub estimated_bytes_saved: usize,
    pub estimated_cycles_saved: usize,
}

/// Routine-level transactional driver for physical-home rewrites. A snapshot
/// is rebuilt after every applied batch, so no liveness or availability fact
/// can be reused with shifted operation indices.
#[derive(Debug, Clone)]
pub(in crate::mir6502) struct MirPostHomeRewriteDriver {
    trace: crate::mir6502::trace::Trace,
    trace_active: bool,
    trace_family: &'static str,
    generation: MirRoutineGeneration,
    max_rounds: usize,
}

impl Default for MirPostHomeRewriteDriver {
    fn default() -> Self {
        Self {
            trace: crate::mir6502::trace::Trace::disabled(),
            trace_active: false,
            trace_family: "local-rewrite",
            generation: MirRoutineGeneration::initial(),
            max_rounds: 32,
        }
    }
}

impl MirPostHomeRewriteDriver {
    pub(in crate::mir6502) fn with_trace_named(
        mut self,
        trace: &crate::mir6502::trace::Trace,
        family: &'static str,
    ) -> Self {
        self.trace = trace.clone();
        self.trace_family = family;
        self
    }

    pub(in crate::mir6502) fn with_trace(mut self, trace: &crate::mir6502::trace::Trace) -> Self {
        self.trace = trace.clone();
        self
    }

    pub(in crate::mir6502) fn generation(&self) -> MirRoutineGeneration {
        self.generation
    }

    pub(in crate::mir6502) fn with_max_rounds(max_rounds: usize) -> Self {
        Self {
            max_rounds,
            ..Self::default()
        }
    }

    pub(in crate::mir6502) fn run_fixed_point<Discover>(
        &mut self,
        routine: &mut MirRoutine,
        discover: Discover,
    ) -> Result<MirRewriteRunResult, MirRewriteError>
    where
        Discover:
            FnMut(&MirRoutine, &PostHomeRewriteContext<'_, '_>) -> Vec<MirPostHomeRewritePlan>,
    {
        self.run_fixed_point_with_known_callees(
            routine,
            &MirKnownCalleeSummaries::default(),
            discover,
        )
    }

    pub(in crate::mir6502) fn run_fixed_point_with_known_callees<Discover>(
        &mut self,
        routine: &mut MirRoutine,
        known_callees: &MirKnownCalleeSummaries,
        discover: Discover,
    ) -> Result<MirRewriteRunResult, MirRewriteError>
    where
        Discover:
            FnMut(&MirRoutine, &PostHomeRewriteContext<'_, '_>) -> Vec<MirPostHomeRewritePlan>,
    {
        self.run_fixed_point_with_memory_map(routine, known_callees,
            |_| MirMachineMemoryMap::default(), discover)
    }

    /// Layout-aware clients rebuild the physical map with each immutable
    /// snapshot. Existing clients retain their conservative empty-map policy.
    pub(in crate::mir6502) fn run_fixed_point_with_memory_map<Discover, MemoryMap>(
        &mut self,
        routine: &mut MirRoutine,
        known_callees: &MirKnownCalleeSummaries,
        memory_map: MemoryMap,
        discover: Discover,
    ) -> Result<MirRewriteRunResult, MirRewriteError>
    where
        Discover: FnMut(&MirRoutine, &PostHomeRewriteContext<'_, '_>) -> Vec<MirPostHomeRewritePlan>,
        MemoryMap: FnMut(&MirRoutine) -> MirMachineMemoryMap,
    {
        self.run_fixed_point_with_maps(routine, known_callees, memory_map, None, discover)
    }

    pub(in crate::mir6502) fn run_fixed_point_with_physical_memory<Discover>(
        &mut self,
        routine: &mut MirRoutine,
        known_callees: &MirKnownCalleeSummaries,
        memory: &crate::mir6502::analysis::record_bases::MirPhysicalMemory,
        discover: Discover,
    ) -> Result<MirRewriteRunResult, MirRewriteError>
    where
        Discover: FnMut(&MirRoutine, &PostHomeRewriteContext<'_, '_>) -> Vec<MirPostHomeRewritePlan>,
    {
        self.run_fixed_point_with_maps(routine, known_callees,
            |r| MirMachineMemoryMap::from_routine(r, |mem| memory.address(r.id, mem)),
            Some(memory), discover)
    }

    fn run_fixed_point_with_maps<Discover, MemoryMap>(
        &mut self,
        routine: &mut MirRoutine,
        known_callees: &MirKnownCalleeSummaries,
        mut memory_map: MemoryMap,
        physical_memory: Option<&crate::mir6502::analysis::record_bases::MirPhysicalMemory>,
        mut discover: Discover,
    ) -> Result<MirRewriteRunResult, MirRewriteError>
    where
        Discover: FnMut(&MirRoutine, &PostHomeRewriteContext<'_, '_>) -> Vec<MirPostHomeRewritePlan>,
        MemoryMap: FnMut(&MirRoutine) -> MirMachineMemoryMap,
    {
        let parent = self.trace.clone();
        let was_active = self.trace_active;
        let invocation = parent.child("rewrite-driver", self.trace_family);
        self.trace = invocation.clone();
        self.trace_active = true;
        let result = (|| {
            let mut result = MirRewriteRunResult::default();
            for _ in 0..self.max_rounds {
                result.rounds += 1;
                let _layout_round = self.trace.layout_round(routine.id, self.generation.number().into());
                let map = memory_map(routine);
                let snapshot = PostHomeAnalysisSnapshot::new_with_known_callees_and_memory_map(
                    routine,
                    self.generation,
                    known_callees,
                    &map,
                )
                .map_err(|_| MirRewriteError::InvalidCfg)?;
                self.trace
                    .driver_round(routine, self.generation, "post-home");
                result.analysis_builds += 1;
                self.trace.count("rewrite_analysis_builds", 1);
                let context = PostHomeRewriteContext::new(&snapshot).with_trace(&self.trace);
                let plans = discover(routine, &context);
                for plan in &plans {
                    self.trace.posthome_plan(routine, plan, "candidate");
                }
                if self.trace.counting() {
                    self.trace.count("rewrite_scans", 1);
                    self.trace.count("rewrite_proposals", plans.len());
                    self.trace.count("rewrite_unchanged_scans", usize::from(plans.is_empty()));
                }
                result.candidates += plans.len();
                for site in context.take_blocked_sites() {
                    result.record_blocked_site(site);
                }
                for plan in &plans {
                    validate_posthome_plan(routine, self.generation, &context, plan, physical_memory)?;
                }
                drop(snapshot);
                if plans.is_empty() {
                    result.converged = true;
                    return Ok(result);
                }

                let candidates = plans.len();
                let selected = select_non_overlapping_posthome_traced(routine, plans, &self.trace);
                result.overlap_rejections += candidates.saturating_sub(selected.len());
                result.estimated_bytes_saved += selected
                    .iter()
                    .map(|plan| usize::from(plan.estimated_byte_saving))
                    .sum::<usize>();
                result.estimated_cycles_saved += selected
                    .iter()
                    .map(|plan| usize::from(plan.estimated_cycle_saving))
                    .sum::<usize>();
                let mut by_block = BTreeMap::<MirBlockId, Vec<MirPostHomeRewritePlan>>::new();
                for plan in selected {
                    by_block.entry(plan.block).or_default().push(plan);
                }
                let mut applied_this_round = 0usize;
                for (block, mut plans) in by_block {
                    let block_index = routine
                        .blocks
                        .iter()
                        .position(|candidate| candidate.id == block)
                        .expect("validated post-home rewrite block");
                    plans.sort_by_key(|plan| std::cmp::Reverse(plan.range.start));
                    for plan in plans {
                        self.trace.posthome_plan(routine, &plan, "applied");
                        for (stat, count) in &plan.observations {
                            *result.applied_by_stat.entry(*stat).or_default() += *count;
                        }
                        let block = &mut routine.blocks[block_index];
                        let range = plan.range;
                        let replacement_len = plan.replacement.len();
                        block.ops.splice(range.clone(), plan.replacement);
                        shift_fused_compare_producer_after_splice(
                            block.id,
                            &mut block.terminator,
                            &range,
                            replacement_len,
                        );
                        *result.applied_by_stat.entry(plan.stat).or_default() += 1;
                        result.applied += 1;
                        applied_this_round += 1;
                    }
                }
                if applied_this_round == 0 {
                    return Err(MirRewriteError::InvalidDeclaration {
                        stat: "post-home-fixed-point",
                        message: "non-empty candidate set selected no rewrite".to_string(),
                    });
                }
                self.generation = self.generation.next();
            }
            Err(MirRewriteError::DidNotConverge {
                max_rounds: self.max_rounds,
            })
        })();
        self.trace = parent;
        self.trace_active = was_active;
        invocation.event("attempt-end", ||serde_json::json!({"scope":"rewrite-driver",
            "status":if result.is_ok(){"completed"}else{"failed"},
            "work":result.as_ref().ok().map(|r: &MirRewriteRunResult|serde_json::json!({"rounds":r.rounds,"analysis_builds":r.analysis_builds,"candidates":r.candidates,"applied":r.applied,"overlap_rejections":r.overlap_rejections}))}));
        result
    }
}

/// Filter stores by their original sites. Count positions in the compacted
/// block separately so each deletion shifts the live producer exactly once.
pub(in crate::mir6502) fn remove_stores(
    block: &mut crate::mir6502::ir::MirBlock,
    mut remove: impl FnMut(usize, &MirOp) -> bool,
) {
    let mut original = 0;
    let mut kept = 0;
    block.ops.retain(|op| {
        let drop = matches!(op, MirOp::Store { .. }) && remove(original, op);
        original += 1;
        if drop {
            shift_fused_compare_producer_after_splice(
                block.id, &mut block.terminator, &(kept..kept + 1), 0,
            );
        } else {
            kept += 1;
        }
        !drop
    });
}

/// Rebase a surviving compare after editing earlier operations in its block.
/// A rewrite that replaces the compare itself must supply the new condition.
pub(in crate::mir6502) fn shift_fused_compare_producer_after_splice(
    block: MirBlockId,
    terminator: &mut MirTerminator,
    range: &std::ops::Range<usize>,
    replacement_len: usize,
) {
    let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        ..
    } = terminator
    else {
        return;
    };
    if producer.block == block && producer.op_index >= range.end {
        producer.op_index = producer
            .op_index
            .saturating_sub(range.len())
            .saturating_add(replacement_len);
    }
}

#[allow(dead_code)]
fn select_non_overlapping_posthome(
    routine: &MirRoutine,
    plans: Vec<MirPostHomeRewritePlan>,
) -> Vec<MirPostHomeRewritePlan> {
    select_non_overlapping_posthome_traced(
        routine,
        plans,
        &crate::mir6502::trace::Trace::disabled(),
    )
}

fn select_non_overlapping_posthome_traced(
    routine: &MirRoutine,
    mut plans: Vec<MirPostHomeRewritePlan>,
    trace: &crate::mir6502::trace::Trace,
) -> Vec<MirPostHomeRewritePlan> {
    let block_order = routine
        .blocks
        .iter()
        .enumerate()
        .map(|(index, block)| (block.id, index))
        .collect::<BTreeMap<_, _>>();
    plans.sort_by_key(|plan| {
        (
            plan.family_priority,
            std::cmp::Reverse(plan.estimated_byte_saving),
            std::cmp::Reverse(plan.estimated_cycle_saving),
            std::cmp::Reverse(plan.range.len()),
            block_order[&plan.block],
            plan.range.start,
        )
    });
    let mut occupied = BTreeMap::<MirBlockId, Vec<std::ops::Range<usize>>>::new();
    let mut selected = Vec::new();
    for plan in plans {
        let overlaps = occupied.get(&plan.block).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|range| ranges_overlap(range, &plan.range))
        });
        if overlaps {
            trace.posthome_plan(routine, &plan, "overlap-rejected");
        }
        if !overlaps {
            occupied
                .entry(plan.block)
                .or_default()
                .push(plan.range.clone());
            selected.push(plan);
        }
    }
    selected
}

fn validate_posthome_plan(
    routine: &MirRoutine,
    generation: MirRoutineGeneration,
    context: &PostHomeRewriteContext<'_, '_>,
    plan: &MirPostHomeRewritePlan,
    physical_memory: Option<&crate::mir6502::analysis::record_bases::MirPhysicalMemory>,
) -> Result<(), MirRewriteError> {
    if plan.generation != generation {
        return Err(MirRewriteError::StalePlan {
            expected: generation,
            actual: plan.generation,
        });
    }
    let Some(block) = routine.blocks.iter().find(|block| block.id == plan.block) else {
        return Err(MirRewriteError::UnknownBlock(plan.block));
    };
    if plan.range.start >= plan.range.end || plan.range.end > block.ops.len() {
        return Err(MirRewriteError::InvalidRange {
            block: plan.block,
            start: plan.range.start,
            end: plan.range.end,
            op_count: block.ops.len(),
        });
    }
    if plan.range.len() != plan.replacement.len()
        && !(plan.change_set.invalidates(MirFactClass::HomeLiveness)
            && plan.change_set.invalidates(MirFactClass::MachineLiveness)
            && plan.change_set.invalidates(MirFactClass::ParamAvailability)
            && plan.change_set.invalidates(MirFactClass::MemoryEffects))
    {
        return Err(MirRewriteError::InvalidDeclaration {
            stat: plan.stat,
            message: "operation-count change omitted post-home invalidations".to_string(),
        });
    }

    let original = &block.ops[plan.range.clone()];
    let ordered_indices = matches!(&plan.witness,
        Some(super::plan::MirPostHomeWitness::OrderedIndexStores(proof))
            if proof.matches(routine, original, plan));
    if !ordered_indices && !preserves_volatile_accesses(original, &plan.replacement) {
        return Err(MirRewriteError::InvalidDeclaration {
            stat: plan.stat,
            message: "post-home rewrite crosses a volatile access".into(),
        });
    }
    let point=MirSite::Op {block:plan.block,op_index:plan.range.start};
    let pointer_shape=crate::mir6502::analysis::pointer_load_sharing::replacement(original).as_deref()==Some(plan.replacement.as_slice());
    let word_shape=crate::mir6502::analysis::word_load_sharing::replacement(original).as_deref()==Some(plan.replacement.as_slice());
    let x_shape=crate::mir6502::analysis::argument_x_forwarding::shape(routine,point).ok().is_some_and(|s|
        s.range()==plan.range&&crate::mir6502::analysis::argument_x_forwarding::replacement(routine,&s).as_deref()==Some(plan.replacement.as_slice()));
    let valid=match (&plan.witness,physical_memory) {
        (Some(super::plan::MirPostHomeWitness::OrderedIndexStores(_)),_) => ordered_indices,
        (Some(super::plan::MirPostHomeWitness::WordLoadSharing(p)),Some(m))=>
            p.point.site==point&&crate::mir6502::analysis::word_load_sharing::validate(p,routine,generation,m,original,&plan.replacement),
        (Some(super::plan::MirPostHomeWitness::PointerLoadSharing(p)),Some(m))=>
            p.point.site==point&&crate::mir6502::analysis::pointer_load_sharing::validate(p,routine,generation,m,original,&plan.replacement),
        (Some(super::plan::MirPostHomeWitness::ArgumentXForwarding(p)),Some(m))=>
            p.point.site==point&&crate::mir6502::analysis::argument_x_forwarding::validate(p,routine,context,m,plan.range.clone(),&plan.replacement),
        (None,_)=>!pointer_shape&&!x_shape&&!word_shape,
        _=>false,
    };
    if !valid {return Err(MirRewriteError::InvalidDeclaration {stat:plan.stat,message:"post-home rewrite lost its typed physical or machine-state witness".into()});}

    let mut removed_homes = super::posthome::removed_home_definitions(
        plan.block,
        &plan.range,
        &block.ops,
        &plan.replacement,
    );
    if plan.replacement.iter().any(|op| matches!(op, MirOp::OffsetPointerByIndirectBytePlusOne { .. }))
        && (crate::mir6502::analysis::pointer_byte_plus_one::entry_read_homes(
            &block.ops[plan.range.clone()],&plan.replacement).is_none()
            || context.pointer_byte_plus_one(context.point(MirSite::Op {
                block:plan.block,op_index:plan.range.start,
            })).is_err()) {
        return Err(MirRewriteError::InvalidDeclaration { stat:plan.stat,
            message:"pointer byte plus one lost its ordered-read or machine-state proof".into() });
    }
    // Value-redundancy plans can preserve exit values without declaring a dead
    // definition. Still derive disappearing writes independently so a missing
    // declaration cannot bypass the replacement's internal dependency check.
    removed_homes.extend(plan.removed_homes.iter().copied());
    super::posthome::replacement_home_dependencies(
        &block.ops[plan.range.clone()],
        &removed_homes,
        &plan.replacement,
    )
    .map_err(|blocker| MirRewriteError::InvalidDeclaration {
        stat: plan.stat,
        message: format!("replacement depends on removed home definition: {blocker:?}"),
    })?;

    let end = context.point(MirSite::Op {
        block: plan.block,
        op_index: plan.range.end - 1,
    });
    let mut declared = BTreeSet::new();
    for removed in &plan.removed_homes {
        if removed.store.block() != plan.block
            || !matches!(removed.store, MirSite::Op { op_index, .. } if plan.range.contains(&op_index))
        {
            return Err(MirRewriteError::InvalidDeclaration {
                stat: plan.stat,
                message: format!("removed home store is outside rewrite range: {removed:?}"),
            });
        }
        if !declared.insert(*removed) {
            return Err(MirRewriteError::InvalidDeclaration {
                stat: plan.stat,
                message: format!("duplicate removed home definition: {removed:?}"),
            });
        }
        let MirSite::Op { op_index, .. } = removed.store else {
            unreachable!("checked operation site")
        };
        let effects = classify_op(&block.ops[op_index]);
        if !effects.homes.definite_writes.contains(&removed.home)
            && !effects.addresses.pair_writes.contains(&removed.home)
        {
            return Err(MirRewriteError::InvalidDeclaration {
                stat: plan.stat,
                message: format!("declared store does not write its home: {removed:?}"),
            });
        }
        if !matches!(
            context.home_definition_dead_after(removed.home, context.point(removed.store), end,),
            MirProof::Proven(())
        ) {
            return Err(MirRewriteError::InvalidDeclaration {
                stat: plan.stat,
                message: format!("removed home definition is live: {removed:?}"),
            });
        }
    }
    if !matches!(
        context.exit_state_change_is_unobservable(&plan.exit_state_change, end),
        MirProof::Proven(())
    ) {
        return Err(MirRewriteError::InvalidDeclaration {
            stat: plan.stat,
            message: "declared exit-state change is observable".to_string(),
        });
    }
    Ok(())
}

#[allow(dead_code)]
fn select_non_overlapping(routine: &MirRoutine, plans: Vec<MirRewritePlan>) -> Vec<MirRewritePlan> {
    select_non_overlapping_traced(routine, plans, &crate::mir6502::trace::Trace::disabled())
}

fn select_non_overlapping_traced(
    routine: &MirRoutine,
    mut plans: Vec<MirRewritePlan>,
    trace: &crate::mir6502::trace::Trace,
) -> Vec<MirRewritePlan> {
    let block_order = routine
        .blocks
        .iter()
        .enumerate()
        .map(|(index, block)| (block.id, index))
        .collect::<BTreeMap<_, _>>();
    plans.sort_by_key(|plan| {
        (
            plan.family_priority,
            std::cmp::Reverse(plan.estimated_byte_saving),
            std::cmp::Reverse(plan.estimated_cycle_saving),
            std::cmp::Reverse(plan.range.len()),
            block_order[&plan.block],
            plan.range.start,
        )
    });
    let mut occupied = BTreeMap::<MirBlockId, Vec<std::ops::Range<usize>>>::new();
    let mut selected = Vec::new();
    for plan in plans {
        let overlaps = occupied.get(&plan.block).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|range| ranges_overlap(range, &plan.range))
        });
        if overlaps {
            trace.prehome_plan(routine, &plan, "overlap-rejected");
        }
        if overlaps {
            continue;
        }
        occupied
            .entry(plan.block)
            .or_default()
            .push(plan.range.clone());
        selected.push(plan);
    }
    selected
}

fn ranges_overlap(left: &std::ops::Range<usize>, right: &std::ops::Range<usize>) -> bool {
    left.start < right.end && right.start < left.end
}

fn validate_plan(
    routine: &MirRoutine,
    generation: MirRoutineGeneration,
    plan: &MirRewritePlan,
) -> Result<(), MirRewriteError> {
    if plan.generation != generation {
        return Err(MirRewriteError::StalePlan {
            expected: generation,
            actual: plan.generation,
        });
    }
    let Some(block) = routine.blocks.iter().find(|block| block.id == plan.block) else {
        return Err(MirRewriteError::UnknownBlock(plan.block));
    };
    if plan.range.start >= plan.range.end || plan.range.end > block.ops.len() {
        return Err(MirRewriteError::InvalidRange {
            block: plan.block,
            start: plan.range.start,
            end: plan.range.end,
            op_count: block.ops.len(),
        });
    }
    if plan.range.len() != plan.replacement.len()
        && !(plan.change_set.invalidates(MirFactClass::TempUseDef)
            && plan
                .change_set
                .invalidates(MirFactClass::ReachingDefinitions)
            && plan.change_set.invalidates(MirFactClass::TempLiveness))
    {
        return Err(MirRewriteError::InvalidDeclaration {
            stat: plan.stat,
            message: "operation-count change omitted site-indexed invalidations".to_string(),
        });
    }
    validate_removed_definitions(block.id, &block.ops[plan.range.clone()], plan)?;
    if !effect_delta_is_valid_with_widths(
        &block.ops[plan.range.clone()],
        &plan.replacement,
        plan.exit_effect_delta,
        &crate::mir6502::materialize::collect_routine_temp_widths(routine),
        Some(&routine.frame),
    ) {
        return Err(MirRewriteError::InvalidDeclaration {
            stat: plan.stat,
            message: "replacement effects do not match the declared delta".to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
fn effect_delta_is_valid(original: &[MirOp], replacement: &[MirOp], delta: MirEffectDelta) -> bool {
    effect_delta_is_valid_with_widths(original, replacement, delta, &BTreeMap::new(), None)
}

/// Effect projections aggregate ordinary reads and writes. An ordered bus
/// access may appear in unchanged context, but the rewrite must stay on one
/// side of it.
fn preserves_volatile_accesses(original: &[MirOp], replacement: &[MirOp]) -> bool {
    let ordered = |op: &MirOp| matches!(op, MirOp::ReadVolatileByte { .. } | MirOp::WriteVolatileByte { .. });
    if !original.iter().chain(replacement).any(ordered) {
        return true;
    }
    let prefix = original.iter().zip(replacement).take_while(|(a, b)| a == b).count();
    let (original, replacement) = (&original[prefix..], &replacement[prefix..]);
    let suffix = original.iter().rev().zip(replacement.iter().rev()).take_while(|(a, b)| a == b).count();
    !original[..original.len() - suffix].iter()
        .chain(&replacement[..replacement.len() - suffix])
        .any(ordered)
}

fn effect_delta_is_valid_with_widths(original: &[MirOp], replacement: &[MirOp], delta: MirEffectDelta,
    widths: &BTreeMap<crate::mir6502::ir::MirTempId, MirWidth>,
    frame: Option<&crate::mir6502::ir::MirFrame>) -> bool {
    if !preserves_volatile_accesses(original, replacement) {
        return false;
    }
    let original_ops = original;
    let replacement_ops = replacement;
    if matches!(delta, MirEffectDelta::DeferredPredicateArguments) {
        return crate::mir6502::rewrite::call_predicates::snapshot_delta_is_justified(original, replacement);
    }
    if matches!(delta, MirEffectDelta::ForwardedKnownPointerLocal) {
        return known_pointer_local_forward_is_justified(original, replacement);
    }
    if matches!(delta, MirEffectDelta::MaterializedRetainedPointerField) {
        return crate::mir6502::materialize::address_values::retained_pointer_field_is_justified(original, replacement, widths);
    }
    if matches!(
        delta,
        MirEffectDelta::MaterializedCallArguments | MirEffectDelta::ForwardedCallResultStore { .. }
    ) && !calls_and_effects_are_preserved(original, replacement)
    {
        return false;
    }
    if matches!(delta, MirEffectDelta::MaterializedCallArguments) {
        return calls_and_effects_are_preserved(original, replacement);
    }
    let mut original = observable_effects(original);
    let mut replacement = observable_effects(replacement);
    match delta {
        MirEffectDelta::ForwardedKnownPointerLocal => unreachable!("checked before projection"),
        MirEffectDelta::MaterializedRetainedPointerField => unreachable!("checked before projection"),
        MirEffectDelta::Unchanged => same_possible_effects(original, replacement),
        MirEffectDelta::DeferredPredicateArguments => unreachable!("checked before projection"),
        MirEffectDelta::SelectedResultRegister(register) => {
            if !register_is_set(replacement.register_writes, register) {
                return false;
            }
            clear_register(&mut original.register_reads, register);
            clear_register(&mut original.register_writes, register);
            clear_register(&mut original.register_clobbers, register);
            clear_register(&mut replacement.register_reads, register);
            clear_register(&mut replacement.register_writes, register);
            clear_register(&mut replacement.register_clobbers, register);
            same_possible_effects(original, replacement)
        }
        MirEffectDelta::ForwardedReturnSlot { base, width } => {
            let bytes = match width {
                crate::mir6502::ir::MirWidth::Byte => 1,
                crate::mir6502::ir::MirWidth::Word => 2,
            };
            for offset in 0..bytes {
                let slot = crate::mir6502::ir::MirFixedZpSlot(base.0.saturating_add(offset as u8));
                original
                    .home_reads
                    .insert(crate::mir6502::analysis::effects::MirHomeByte::FixedZeroPage(slot));
                original.memory_reads.push(format!("fixed-zp:{}", slot.0));
            }
            original.memory_reads.sort();
            same_possible_effects(original, replacement)
        }
        MirEffectDelta::MaterializedCallArguments => unreachable!("handled before projection"),
        MirEffectDelta::ForwardedCallResultStore {
            base,
            width,
            selected_arg_register,
        } => {
            add_fixed_home_reads(&mut original, base, width);
            if let Some(register) = selected_arg_register {
                if !register_is_set(replacement.register_reads, register)
                    || !register_is_set(replacement.register_writes, register)
                {
                    return false;
                }
                clear_register(&mut original.register_reads, register);
                clear_register(&mut original.register_writes, register);
                clear_register(&mut original.register_clobbers, register);
                clear_register(&mut replacement.register_reads, register);
                clear_register(&mut replacement.register_writes, register);
                clear_register(&mut replacement.register_clobbers, register);
                // Selecting a byte load into a real 6502 register also makes
                // its transient Z/N writes explicit. The immediately
                // following preserved call clobbers those flags before the
                // rewritten window exits.
                original.flag_writes = MirFlagSet::default();
                replacement.flag_writes = MirFlagSet::default();
            }
            same_possible_effects(original, replacement)
        }
        MirEffectDelta::MaterializedStoreConsumer
        | MirEffectDelta::MaterializedRuntimeHelperStoreConsumer
        | MirEffectDelta::MaterializedPointerConsumer
        | MirEffectDelta::MaterializedIndexConsumer => {
            let materialized_pointer = matches!(delta, MirEffectDelta::MaterializedPointerConsumer);
            let materialized_helper = matches!(
                delta,
                MirEffectDelta::MaterializedRuntimeHelperStoreConsumer
            );
            if materialized_pointer && !pointer_source_is_preserved(original_ops, replacement_ops, frame) {
                return false;
            }
            if matches!(delta, MirEffectDelta::MaterializedIndexConsumer)
                && !indexed_address_reads_are_justified(original_ops, replacement_ops)
            {
                return false;
            }
            if materialized_helper
                && !runtime_helper_source_is_preserved(original_ops, replacement_ops, widths)
            {
                return false;
            }
            if materialized_helper {
                strip_runtime_helper_projection(&mut replacement, replacement_ops);
            }
            clear_machine_effects(&mut original);
            clear_machine_effects(&mut replacement);
            // Storage-address byte operands name a home without reading its
            // contents. Direct memory reads and writes remain checked below;
            // the duplicated home projection is therefore intentionally
            // removed for this target-selection delta.
            original.home_reads.clear();
            original.home_writes.clear();
            replacement.home_reads.clear();
            replacement.home_writes.clear();
            strip_materialized_consumer_projection(&mut original, original_ops);
            strip_materialized_consumer_projection(&mut replacement, replacement_ops);
            if materialized_pointer {
                strip_pointer_producer_projection(&mut original, original_ops);
                strip_pointer_producer_projection(&mut replacement, replacement_ops);
            }
            // A selector may avoid reading lanes which do not contribute to
            // the stored value (for example, the high lane of a word that is
            // immediately truncated). It may not introduce a new data read,
            // except for reloading a location written in the original
            // transaction. Absolute reads remain observable and therefore
            // cannot be dropped.
            if original.memory_reads.iter().any(|read| {
                read.starts_with("absolute:") && !replacement.memory_reads.contains(read)
            }) {
                return false;
            }
            for read in &replacement.memory_reads {
                if !original.memory_reads.contains(read) && original.memory_writes.contains(read) {
                    original.memory_reads.push(read.clone());
                }
            }
            original.memory_reads.sort();
            if replacement
                .memory_reads
                .iter()
                .any(|read| !original.memory_reads.contains(read))
            {
                return false;
            }
            original.memory_reads = replacement.memory_reads.clone();
            same_possible_effects(original, replacement)
        }
    }
}

/// Preserve all operations and the complete source-pointer write. The only
/// changed operation accesses the identical known field without reloading that
/// nonvolatile local. Calls and even one-lane writes invalidate the proof.
fn known_pointer_local_forward_is_justified(original: &[MirOp], replacement: &[MirOp]) -> bool {
    if original.len() != replacement.len() || original.is_empty()
        || original[..original.len()-1] != replacement[..replacement.len()-1] { return false; }
    let (cell,offset)=match original.last().unwrap() {
        MirOp::Load {src:MirAddr::PointerCell {ptr,offset},..}
        | MirOp::Store {dst:MirAddr::PointerCell {ptr,offset},..}=>(ptr,*offset),
        _=>return false,
    };
    let block=crate::mir6502::ir::MirBlock {id:MirBlockId(0),label:String::new(),params:vec![],ops:original.to_vec(),terminator:MirTerminator::Return};
    let end=original.len()-1;
    let Ok((store,src))=crate::mir6502::analysis::address_values::local_pointer_store(&block,end,cell) else {return false;};
    let Some((base,_))=super::address_values::known_storage(&block,&src,store) else {return false;};
    let Some(target)=super::address_values::offset_known_storage(&base,offset) else {return false;};
    let mut expected=original[end].clone();
    match &mut expected {
        MirOp::Load {src,..}=>*src=MirAddr::Direct(target),
        MirOp::Store {dst,..}=>*dst=MirAddr::Direct(target),
        _=>unreachable!(),
    }
    &expected==replacement.last().unwrap()
}

/// Check address-input reads BEFORE projecting away address setup. In particular,
/// GlobalAddr/StaticAddr/StorageAddrByte do not authorize reading their contents.
/// Index loads and pointer producers may be folded into the setup, and private
/// scratch may be reloaded after it has been written in the replacement window.
/// This is a read-provenance check, not a proof of complete address equivalence.
fn indexed_address_reads_are_justified(original: &[MirOp], replacement: &[MirOp]) -> bool {
    let original_effects = observable_effects(original);
    let mut available = original_effects
        .memory_reads
        .into_iter()
        .chain(original_effects.memory_writes)
        .collect::<BTreeSet<_>>();
    for op in replacement {
        let mut reads = BTreeSet::new();
        match op {
            MirOp::MaterializeAddress { value, .. } => {
                collect_value_pointer_reads(value, &mut reads);
            }
            MirOp::MaterializeIndexedAddress { base, index, .. } => {
                collect_value_pointer_reads(base, &mut reads);
                collect_value_pointer_reads(index, &mut reads);
            }
            MirOp::AdvanceAddress { index, .. } => {
                collect_value_pointer_reads(index, &mut reads);
            }
            _ => {}
        }
        if !reads.is_subset(&available) {
            return false;
        }
        available.extend(
            classify_op(op)
                .memory
                .direct_writes
                .iter()
                .flat_map(range_byte_keys)
                .filter(|key| is_private_pointer_scratch(key)),
        );
    }
    true
}

fn runtime_helper_source_is_preserved(original: &[MirOp], replacement: &[MirOp],
    widths: &BTreeMap<crate::mir6502::ir::MirTempId, MirWidth>) -> bool {
    let [MirOp::Binary { op, width, left, right, .. }, MirOp::Store { .. }] = original else {
        return false;
    };
    use crate::mir6502::{byte_products::factors, ir::MirRuntimeHelper};
    let mut helpers = replacement.iter().enumerate().filter_map(|(i, op)| match op {
        MirOp::RuntimeHelper { helper, factor, .. } => Some((i, *helper, *factor)),
        _ => None,
    });
    let Some((at, helper, factor)) = helpers.next() else { return false };
    if helpers.next().is_some() || !factors::valid(helper, factor) { return false; }
    let base = if let MirRuntimeHelper::MulByteShiftAdd { shift } = helper {
        let Some((value, expected)) = factors::arguments(left, right, shift) else { return false };
        let low = match value { MirValue::Word { lo, .. } => lo.as_ref(), _ => value };
        if factor != Some(expected)
            || !matches!(&replacement[..at], [MirOp::Move { dst: crate::mir6502::MirDef::Reg(MirReg::A), src, width: MirWidth::Byte }, count]
                if src == low && factors::immediate(count, MirReg::X) == Some(expected.count))
        {
            return false;
        }
        MirRuntimeHelper::MulByte
    } else { helper };
    crate::mir6502::materialize::helper_implements_binary(base, *op, *width, left, right, widths)
}

fn strip_runtime_helper_projection(effects: &mut ObservableEffects, ops: &[MirOp]) {
    let helpers = ops
        .iter()
        .filter_map(|op| match op {
            MirOp::RuntimeHelper { helper, .. } => {
                Some(crate::mir6502::materialize::helper_return_effects(helper))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let scratch = helpers
        .iter()
        .flat_map(|effects| [&effects.memory_reads, &effects.memory_writes])
        .filter_map(|effect| match effect {
            crate::mir6502::ir::MirMemoryEffect::Regions(regions) => Some(regions),
            crate::mir6502::ir::MirMemoryEffect::None
            | crate::mir6502::ir::MirMemoryEffect::Unknown
            | crate::mir6502::ir::MirMemoryEffect::All => None,
        })
        .flatten()
        .filter(|region| region.kind == crate::mir6502::ir::MirMemoryRegionKind::ZeroPage)
        .flat_map(|region| {
            (region.offset..region.offset.saturating_add(region.size))
                .map(|address| format!("fixed-zp:{address}"))
        })
        .collect::<BTreeSet<_>>();
    // Strip only the private scratch projection. Unknown Error-handler effects
    // must match the original operation and survive rewrite validation.
    effects
        .memory_reads
        .retain(|key| !key.starts_with("structured:Regions") && !scratch.contains(key));
    effects
        .memory_writes
        .retain(|key| !key.starts_with("structured:Regions") && !scratch.contains(key));
}

fn pointer_source_is_preserved(
    original: &[MirOp],
    replacement: &[MirOp],
    frame: Option<&crate::mir6502::ir::MirFrame>,
) -> bool {
    let sources = original
        .iter()
        .filter_map(|op| match op {
            MirOp::Load {
                dst: crate::mir6502::ir::MirDef::VTemp(_),
                src: MirAddr::Direct(mem),
                width: MirWidth::Word,
            } => Some(mem),
            MirOp::Load {
                src: MirAddr::PointerIndex { ptr, .. },
                ..
            } => Some(ptr),
            _ => None,
        })
        .collect::<Vec<_>>();
    if sources.is_empty() {
        return false;
    }
    let expected_sources = sources
        .iter()
        .map(|source| {
            (0..2)
                .map(|offset| pointer_source_byte_key(source, offset, frame))
                .collect::<BTreeSet<_>>()
        })
        .collect::<Vec<_>>();

    let has_indexed_materialization = replacement
        .iter()
        .any(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. }));
    let materializations = replacement
        .iter()
        .filter_map(|op| match op {
            MirOp::MaterializeAddress { consumer, value } => {
                let mut inputs = BTreeSet::new();
                collect_pointer_source_reads(value, frame, &mut inputs);
                Some((*consumer, inputs))
            }
            MirOp::MaterializeIndexedAddress {
                consumer,
                base,
                index,
                ..
            } => {
                let mut inputs = BTreeSet::new();
                collect_pointer_source_reads(base, frame, &mut inputs);
                collect_pointer_source_reads(index, frame, &mut inputs);
                Some((*consumer, inputs))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let access_consumers = replacement
        .iter()
        .flat_map(|op| match op {
            MirOp::CompareIndirectBytes { left, right, .. }
            | MirOp::CompareIndirectWords { left, right, .. } => vec![*left, *right],
            MirOp::LoadIndirect { consumer, .. } | MirOp::StoreIndirect { consumer, .. } => {
                vec![*consumer]
            }
            MirOp::OffsetPointerByIndirectByte { source, .. }
            | MirOp::OffsetPointerByIndirectBytePlusOne { source, .. } => vec![*source],
            MirOp::CopyIndirectWord {
                source,
                destination,
                ..
            } => vec![*source, *destination],
            _ => Vec::new(),
        })
        .fold(Vec::new(), |mut consumers, consumer| {
            if !consumers.contains(&consumer) {
                consumers.push(consumer);
            }
            consumers
        });
    if access_consumers.is_empty() {
        return false;
    }

    // A consumer may read an explicitly resident pair instead of staging it.
    // Every consumer must still obtain exactly one original pointer source;
    // materialized inputs and resident pairs use the same binding projection.
    let has_resident_object = sources.iter().any(|source| frame.and_then(|f| f.object_pointer_pair(source)).is_some());
    if has_resident_object
        && !has_indexed_materialization
        && materializations
            .iter()
            .enumerate()
            .all(|(i, (consumer, _))| {
                access_consumers.contains(consumer)
                    && materializations[..i]
                        .iter()
                        .all(|(prior, _)| prior != consumer)
            })
    {
        let inputs = access_consumers
            .iter()
            .map(|consumer| {
                materializations
                    .iter()
                    .find(|(c, _)| c == consumer)
                    .map(|(_, inputs)| inputs.clone())
                    .unwrap_or_else(|| {
                        let mut keys = BTreeSet::new();
                        collect_consumer_keys(*consumer, &mut keys);
                        keys
                    })
            })
            .collect::<Vec<_>>();
        let expected = expected_sources
            .iter()
            .map(|keys| {
                keys.iter()
                    .map(|key| canonical_zero_page_key(key))
                    .collect::<BTreeSet<_>>()
            })
            .collect::<Vec<_>>();
        if inputs.len() == expected.len()
            && inputs.iter().all(|input| expected.contains(input))
            && expected.iter().all(|input| inputs.contains(input))
        {
            return true;
        }
    }

    if materializations.len() == expected_sources.len()
        && materializations.len() == access_consumers.len()
    {
        let materialized_consumers = materializations
            .iter()
            .map(|(consumer, _)| *consumer)
            .collect::<Vec<_>>();
        let materialized_inputs = materializations
            .iter()
            .map(|(_, inputs)| inputs.clone())
            .collect::<Vec<_>>();
        if materialized_consumers
            .iter()
            .all(|consumer| access_consumers.contains(consumer))
            && access_consumers
                .iter()
                .all(|consumer| materialized_consumers.contains(consumer))
            && expected_sources
                .iter()
                .all(|expected| materialized_inputs.contains(expected))
            && materialized_inputs
                .iter()
                .all(|inputs| expected_sources.contains(inputs))
        {
            return true;
        }
    }
    if has_indexed_materialization && materializations.len() == access_consumers.len() {
        let materialized_consumers = materializations
            .iter()
            .map(|(consumer, _)| *consumer)
            .collect::<Vec<_>>();
        let expected_inputs = expected_sources
            .iter()
            .flat_map(|inputs| inputs.iter().cloned())
            .collect::<BTreeSet<_>>();
        let materialized_inputs = materializations
            .iter()
            .flat_map(|(_, inputs)| inputs.iter().cloned())
            .collect::<BTreeSet<_>>();
        if materialized_consumers
            .iter()
            .all(|consumer| access_consumers.contains(consumer))
            && access_consumers
                .iter()
                .all(|consumer| materialized_consumers.contains(consumer))
            && materialized_inputs == expected_inputs
        {
            return true;
        }
    }

    let [source] = sources.as_slice() else {
        return false;
    };
    let [selected_consumer] = access_consumers.as_slice() else {
        return false;
    };
    if !materializations.is_empty() {
        return false;
    }
    let expected = &expected_sources[0];

    let mut selected = BTreeSet::new();
    collect_consumer_keys(*selected_consumer, &mut selected);
    let exact_direct_home = expected
        .iter()
        .map(|key| canonical_zero_page_key(key))
        .collect::<BTreeSet<_>>()
        == selected
            .iter()
            .map(|key| canonical_zero_page_key(key))
            .collect::<BTreeSet<_>>();
    if exact_direct_home {
        return true;
    }

    // A bound source object has an authoritative home. It must match exactly;
    // the legacy layout-selection allowance below cannot override it.
    if frame.is_some_and(|frame| frame.has_object_binding(source))
    {
        return false;
    }
    let source_can_have_a_selected_layout_home = matches!(
        source,
        MirMem::Static { .. }
            | MirMem::Global { .. }
            | MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
    );
    let selected_is_direct_zero_page = !selected.is_empty()
        && selected
            .iter()
            .all(|key| key.starts_with("fixed-zp:") || key.starts_with("zp:"));
    let selected_uses_private_staging = selected.iter().any(|key| {
        key.strip_prefix("fixed-zp:")
            .and_then(|slot| slot.parse::<u8>().ok())
            .is_some_and(|slot| (0xAC..=0xAF).contains(&slot))
    });
    source_can_have_a_selected_layout_home
        && selected_is_direct_zero_page
        && !selected_uses_private_staging
}

// Resolve only explicit source-object bindings. Ordinary layout selection remains
// unchanged; no historical address or inferred scratch ownership is introduced.
fn pointer_source_byte_key(
    mem: &MirMem,
    delta: u16,
    frame: Option<&crate::mir6502::ir::MirFrame>,
) -> String {
    if let Some(crate::mir6502::ir::MirParamLane::ZeroPage(slot)) =
        frame.and_then(|frame| frame.object_lane(mem, delta))
    {
        return format!("fixed-zp:{}", slot.0);
    }
    memory_byte_key(mem, delta)
}

fn collect_pointer_source_reads(
    value: &MirValue,
    frame: Option<&crate::mir6502::ir::MirFrame>,
    reads: &mut BTreeSet<String>,
) {
    match value {
        MirValue::PointerCell(mem) => {
            reads.insert(pointer_source_byte_key(mem, 0, frame));
        }
        MirValue::Word { lo, hi } => {
            collect_pointer_source_reads(lo, frame, reads);
            collect_pointer_source_reads(hi, frame, reads);
        }
        _ => {}
    }
}

fn canonical_zero_page_key(key: &str) -> String {
    key.strip_prefix("absolute:")
        .and_then(|address| address.parse::<u16>().ok())
        .filter(|address| *address <= u8::MAX as u16)
        .map_or_else(|| key.to_string(), |address| format!("fixed-zp:{address}"))
}

fn strip_pointer_producer_projection(effects: &mut ObservableEffects, ops: &[MirOp]) {
    let pointer_loads = ops
        .iter()
        .filter_map(|op| match op {
            MirOp::Load {
                dst: crate::mir6502::ir::MirDef::VTemp(_),
                src: MirAddr::Direct(mem),
                width: MirWidth::Word,
            } => Some(mem),
            _ => None,
        })
        .flat_map(|mem| (0..2).map(move |offset| memory_byte_key(mem, offset)))
        .collect::<BTreeSet<_>>();
    effects
        .memory_reads
        .retain(|key| !pointer_loads.contains(key));
}

fn is_private_pointer_scratch(key: &str) -> bool {
    key.strip_prefix("fixed-zp:")
        .and_then(|value| value.parse::<u8>().ok())
        .is_some_and(|slot| (0xAC..=0xAF).contains(&slot))
}

fn strip_materialized_consumer_projection(effects: &mut ObservableEffects, ops: &[MirOp]) {
    effects
        .memory_reads
        .retain(|key| !is_private_pointer_scratch(key));
    effects
        .memory_writes
        .retain(|key| !is_private_pointer_scratch(key));

    let (address_reads, address_writes) = store_materialization_address_keys(ops);
    effects
        .memory_reads
        .retain(|key| !address_reads.contains(key));
    effects
        .memory_writes
        .retain(|key| !address_writes.contains(key));
}

fn store_materialization_address_keys(ops: &[MirOp]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut reads = BTreeSet::new();
    let mut writes = BTreeSet::new();
    for op in ops {
        match op {
            MirOp::Load { src, .. } | MirOp::Store { dst: src, .. } => {
                collect_addr_carrier_reads(src, &mut reads);
            }
            MirOp::CompareDirectIndexedBytes { left, right, .. } => {
                reads.insert(memory_byte_key(left, 0));
                reads.insert(memory_byte_key(right, 0));
            }
            MirOp::MaterializeAddress { consumer, value } => {
                collect_value_pointer_reads(value, &mut reads);
                collect_consumer_keys(*consumer, &mut writes);
            }
            MirOp::MaterializeIndexedAddress {
                consumer,
                base,
                index,
                ..
            } => {
                collect_consumer_keys(*consumer, &mut writes);
                collect_value_pointer_reads(base, &mut reads);
                collect_value_pointer_reads(index, &mut reads);
            }
            MirOp::AdvanceAddress { consumer, .. } => {
                collect_consumer_keys(*consumer, &mut reads);
                collect_consumer_keys(*consumer, &mut writes);
            }
            MirOp::CompareIndirectBytes { left, right, .. }
            | MirOp::CompareIndirectWords { left, right, .. } => {
                collect_consumer_keys(*left, &mut reads);
                collect_consumer_keys(*right, &mut reads);
            }
            MirOp::LoadIndirect { consumer, .. } | MirOp::StoreIndirect { consumer, .. } => {
                collect_consumer_keys(*consumer, &mut reads);
            }
            MirOp::OffsetPointerByIndirectByte { dst, source, .. }
            | MirOp::OffsetPointerByIndirectBytePlusOne { dst, source, .. } => {
                collect_consumer_keys(*source, &mut reads);
                collect_mem_range_keys(dst, 2, &mut writes);
            }
            MirOp::CopyIndirectWord {
                source,
                destination,
                ..
            } => {
                collect_consumer_keys(*source, &mut reads);
                collect_consumer_keys(*destination, &mut reads);
            }
            MirOp::IndirectByteCompound { target, source, .. } => {
                collect_consumer_keys(*target, &mut reads);
                collect_consumer_keys(*source, &mut reads);
                collect_consumer_keys(*target, &mut writes);
            }
            MirOp::IndirectWordCompound { target, source, .. } => {
                collect_consumer_keys(*target, &mut reads);
                collect_consumer_keys(*source, &mut reads);
                collect_consumer_keys(*target, &mut writes);
            }
            _ => {}
        }
    }
    (reads, writes)
}

fn collect_addr_carrier_reads(addr: &MirAddr, reads: &mut BTreeSet<String>) {
    match addr {
        MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base } => {
            reads.insert(memory_byte_key(base, 0));
        }
        MirAddr::PointerCell { ptr, .. } | MirAddr::PointerIndex { ptr, .. } => {
            collect_mem_range_keys(ptr, 2, reads);
        }
        MirAddr::ComputedIndex { base, .. } | MirAddr::Deref { ptr: base, .. } => {
            collect_value_pointer_reads(base, reads);
        }
        MirAddr::IndirectIndexedY { zp } => {
            collect_consumer_keys(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(*zp)),
                reads,
            );
        }
        MirAddr::FixedIndirectIndexedY { zp } => {
            collect_consumer_keys(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
                reads,
            );
        }
        MirAddr::Direct(_) | MirAddr::Label(_) | MirAddr::ZeroPageIndexedX { .. } => {}
    }
}

fn collect_value_pointer_reads(value: &MirValue, reads: &mut BTreeSet<String>) {
    match value {
        MirValue::PointerCell(mem) => {
            reads.insert(memory_byte_key(mem, 0));
        }
        MirValue::Word { lo, hi } => {
            collect_value_pointer_reads(lo, reads);
            collect_value_pointer_reads(hi, reads);
        }
        _ => {}
    }
}

fn collect_consumer_keys(consumer: MirAddressConsumer, keys: &mut BTreeSet<String>) {
    match consumer.pointer_pair() {
        MirPointerPair::Virtual(lo) => {
            keys.insert(memory_byte_key(&MirMem::ZeroPage(lo), 0));
            keys.insert(memory_byte_key(&MirMem::ZeroPage(lo), 1));
        }
        MirPointerPair::Fixed { lo } => {
            keys.insert(memory_byte_key(&MirMem::FixedZeroPage(lo), 0));
            keys.insert(memory_byte_key(&MirMem::FixedZeroPage(lo), 1));
        }
    }
}

fn collect_mem_range_keys(mem: &MirMem, bytes: u16, keys: &mut BTreeSet<String>) {
    for offset in 0..bytes {
        keys.insert(memory_byte_key(mem, offset));
    }
}

fn clear_machine_effects(effects: &mut ObservableEffects) {
    effects.register_reads = MirRegisterSet::default();
    effects.register_writes = MirRegisterSet::default();
    effects.register_clobbers = MirRegisterSet::default();
    effects.flag_reads = MirFlagSet::default();
    effects.flag_writes = MirFlagSet::default();
    effects.flag_clobbers = MirFlagSet::default();
}

fn add_fixed_home_reads(effects: &mut ObservableEffects, base: MirFixedZpSlot, width: MirWidth) {
    let bytes = match width {
        MirWidth::Byte => 1,
        MirWidth::Word => 2,
    };
    for offset in 0..bytes {
        let slot = MirFixedZpSlot(base.0.saturating_add(offset as u8));
        effects.home_reads.insert(MirHomeByte::FixedZeroPage(slot));
        effects.memory_reads.push(format!("fixed-zp:{}", slot.0));
    }
    effects.memory_reads.sort();
}

fn calls_and_effects_are_preserved(original: &[MirOp], replacement: &[MirOp]) -> bool {
    let original_calls = original
        .iter()
        .filter_map(call_effect_identity)
        .collect::<Vec<_>>();
    let replacement_calls = replacement
        .iter()
        .filter_map(call_effect_identity)
        .collect::<Vec<_>>();
    !original_calls.is_empty() && original_calls == replacement_calls
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MirCallTargetIdentity {
    Routine(crate::mir6502::ir::RoutineId),
    Indirect(crate::mir6502::ir::MirWidth),
    Builtin { name: String, address: Option<u16> },
    Runtime { name: String, address: Option<u16> },
    AtariFpp(crate::mir6502::ir::MirAtariFppService),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MirCallEffectIdentity {
    target: MirCallTargetIdentity,
    clobbers: MirRegisterSet,
    preserves: MirRegisterSet,
    effects: crate::mir6502::ir::MirEffects,
}

fn call_effect_identity(op: &MirOp) -> Option<MirCallEffectIdentity> {
    let MirOp::Call {
        target,
        abi,
        effects,
        ..
    } = op
    else {
        return None;
    };
    let target = match target {
        crate::mir6502::ir::MirCallTarget::Routine(routine) => {
            MirCallTargetIdentity::Routine(*routine)
        }
        crate::mir6502::ir::MirCallTarget::Indirect { width, .. } => {
            MirCallTargetIdentity::Indirect(*width)
        }
        crate::mir6502::ir::MirCallTarget::Builtin { name, address } => {
            MirCallTargetIdentity::Builtin {
                name: name.clone(),
                address: *address,
            }
        }
        crate::mir6502::ir::MirCallTarget::Runtime { name, address } => {
            MirCallTargetIdentity::Runtime {
                name: name.clone(),
                address: *address,
            }
        }
        crate::mir6502::ir::MirCallTarget::AtariFpp(service) => {
            MirCallTargetIdentity::AtariFpp(*service)
        }
    };
    Some(MirCallEffectIdentity {
        target,
        clobbers: abi.clobbers,
        preserves: abi.preserves,
        effects: effects.clone(),
    })
}

fn register_is_set(registers: MirRegisterSet, register: MirReg) -> bool {
    match register {
        MirReg::A => registers.a,
        MirReg::X => registers.x,
        MirReg::Y => registers.y,
    }
}

fn clear_register(registers: &mut MirRegisterSet, register: MirReg) {
    match register {
        MirReg::A => registers.a = false,
        MirReg::X => registers.x = false,
        MirReg::Y => registers.y = false,
    }
}

fn validate_removed_definitions(
    block: MirBlockId,
    original: &[MirOp],
    plan: &MirRewritePlan,
) -> Result<(), MirRewriteError> {
    let replacement_lanes = collect_definition_lanes(&plan.replacement);
    let mut expected = BTreeSet::new();
    for (relative_index, op) in original.iter().enumerate() {
        let site = MirSite::Op {
            block,
            op_index: plan.range.start + relative_index,
        };
        for lane in collect_definition_lanes(std::slice::from_ref(op)) {
            if !replacement_lanes.contains(&lane) {
                expected.insert(MirDefSite { site, lane });
            }
        }
    }
    let declared = plan
        .removed_defs
        .iter()
        .map(|removed| removed.definition)
        .collect::<BTreeSet<_>>();
    if declared != expected {
        return Err(MirRewriteError::InvalidDeclaration {
            stat: plan.stat,
            message: format!(
                "removed definitions differ: expected {expected:?}, declared {declared:?}"
            ),
        });
    }
    Ok(())
}

fn collect_definition_lanes(ops: &[MirOp]) -> BTreeSet<MirTempLane> {
    ops.iter()
        .flat_map(|op| classify_op(op).logical.temp_defs)
        .flat_map(|access| match access {
            MirTempAccess::Exact { temp, byte } => vec![MirTempLane { temp, byte }],
            MirTempAccess::Full(temp) => {
                vec![MirTempLane { temp, byte: 0 }, MirTempLane { temp, byte: 1 }]
            }
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ObservableEffects {
    home_reads: BTreeSet<MirHomeByte>,
    home_writes: BTreeSet<MirHomeByte>,
    memory_reads: Vec<String>,
    memory_writes: Vec<String>,
    indirect_reads: bool,
    indirect_writes: bool,
    opaque: bool,
    register_reads: MirRegisterSet,
    register_writes: MirRegisterSet,
    register_clobbers: MirRegisterSet,
    flag_reads: MirFlagSet,
    flag_writes: MirFlagSet,
    flag_clobbers: MirFlagSet,
}

/// Effect preservation compares possible changes. Selection may refine a
/// possible write into a guaranteed definition without introducing a new
/// observable effect. Keep definitions until selected-result checks above have
/// independently required them; never substitute a may-write for that proof.
fn same_possible_effects(mut original: ObservableEffects, mut replacement: ObservableEffects) -> bool {
    for effects in [&mut original, &mut replacement] {
        effects.register_writes = MirRegisterSet::default();
        effects.flag_writes = MirFlagSet::default();
    }
    original == replacement
}

fn observable_effects(ops: &[MirOp]) -> ObservableEffects {
    let mut out = ObservableEffects::default();
    for op in ops {
        let effects = classify_op(op);
        out.home_reads.extend(effects.homes.reads);
        out.home_writes.extend(effects.homes.writes);
        if let MirOp::Call { target, args, .. } = op {
            // The classifier records a per-operation may-read footprint.
            // A call can read the same byte through several operands, so that
            // footprint alone loses the multiplicity of folded producer loads.
            // Preserve each operand read in the transaction's effect multiset.
            if let crate::mir6502::ir::MirCallTarget::Indirect { target, .. } = target {
                append_value_read_keys(target, &mut out.memory_reads);
            }
            for arg in args {
                append_value_read_keys(&arg.value, &mut out.memory_reads);
            }
        } else {
            out.memory_reads
                .extend(effects.memory.direct_reads.iter().flat_map(range_byte_keys));
        }
        out.memory_writes.extend(
            effects
                .memory
                .direct_writes
                .iter()
                .flat_map(range_byte_keys),
        );
        if !matches!(
            effects.memory.structured_reads,
            crate::mir6502::ir::MirMemoryEffect::None
        ) {
            out.memory_reads
                .push(format!("structured:{:?}", effects.memory.structured_reads));
        }
        if !matches!(
            effects.memory.structured_writes,
            crate::mir6502::ir::MirMemoryEffect::None
        ) {
            out.memory_writes
                .push(format!("structured:{:?}", effects.memory.structured_writes));
        }
        out.indirect_reads |= effects.memory.indirect_reads;
        out.indirect_writes |= effects.memory.indirect_writes;
        out.opaque |= effects.memory.opaque;
        merge_registers(&mut out.register_reads, effects.machine.register_reads);
        merge_registers(&mut out.register_writes, effects.machine.register_writes);
        merge_registers(
            &mut out.register_clobbers,
            effects.machine.possible_register_writes(),
        );
        merge_flags(&mut out.flag_reads, effects.machine.flag_reads);
        merge_flags(&mut out.flag_writes, effects.machine.flag_writes);
        merge_flags(&mut out.flag_clobbers, effects.machine.possible_flag_writes());
    }
    out.memory_reads.sort();
    out.memory_writes.sort();
    out
}

fn range_byte_keys(range: &MirMemoryRange) -> Vec<String> {
    (0..range.bytes)
        .map(|offset| memory_byte_key(&range.base, offset))
        .collect()
}

fn append_value_read_keys(value: &crate::mir6502::ir::MirValue, reads: &mut Vec<String>) {
    use crate::mir6502::ir::MirValue;
    match value {
        MirValue::PointerCell(mem) => reads.push(memory_byte_key(mem, 0)),
        MirValue::Word { lo, hi } => {
            append_value_read_keys(lo, reads);
            append_value_read_keys(hi, reads);
        }
        MirValue::Def(_)
        | MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => {}
    }
}

fn memory_byte_key(mem: &MirMem, delta: u16) -> String {
    match mem {
        MirMem::Absolute(address) => format!("absolute:{}", address.saturating_add(delta)),
        MirMem::Static { id, offset } => {
            format!("static:{id:?}:{}", offset.saturating_add(delta))
        }
        MirMem::Global { id, offset } => {
            format!("global:{id:?}:{}", offset.saturating_add(delta))
        }
        MirMem::Local { id, offset } => {
            format!("local:{id:?}:{}", offset.saturating_add(delta))
        }
        MirMem::Param { id, offset } => {
            format!("param:{id:?}:{}", offset.saturating_add(delta))
        }
        MirMem::Spill { id, offset } => {
            format!("spill:{id:?}:{}", offset.saturating_add(delta))
        }
        MirMem::ZeroPage(slot) => format!("zp:{slot:?}"),
        MirMem::FixedZeroPage(slot) => format!("fixed-zp:{}", slot.0.saturating_add(delta as u8)),
    }
}

fn merge_registers(into: &mut MirRegisterSet, other: MirRegisterSet) {
    into.a |= other.a;
    into.x |= other.x;
    into.y |= other.y;
    into.flags |= other.flags;
    into.sp |= other.sp;
}

fn merge_flags(into: &mut MirFlagSet, other: MirFlagSet) {
    into.c |= other.c;
    into.z |= other.z;
    into.n |= other.n;
    into.v |= other.v;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::analysis::sites::MirSite;
    use crate::mir6502::analysis::use_def::MirTempLane;
    use crate::mir6502::ir::{
        MirAddr, MirBlock, MirDef, MirEffects, MirFrame, MirMem, MirRoutineAbi, MirSpillId,
        MirTempId, MirTerminator, MirValue, MirWidth, RoutineId,
    };
    use crate::mir6502::rewrite::context::MirExitStateChange;
    use crate::mir6502::rewrite::plan::{
        MirChangeSet, MirEffectDelta, MirPostHomeRewritePlan, MirRemovedDefinition,
    };

    #[test]
    fn call_producer_effects_preserve_repeated_operand_read_counts() {
        use crate::mir6502::ir::{MirArgHome, MirCallAbi, MirCallArg, MirCallTarget, MirReg};
        for width in [MirWidth::Byte, MirWidth::Word] {
            let source = MirMem::Absolute(0x0600);
            let homes = match width {
                MirWidth::Byte => vec![MirArgHome::Reg(MirReg::A), MirArgHome::Reg(MirReg::X)],
                MirWidth::Word => vec![
                    MirArgHome::RegisterPair {
                        lo: MirReg::A,
                        hi: MirReg::X,
                    },
                    MirArgHome::BytePair {
                        lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                        hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3))),
                    },
                ],
            };
            let args = (0..2)
                .map(|index| MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(index))),
                    width,
                    home: homes[index as usize].clone(),
                })
                .collect();
            let mut original = (0..2)
                .map(|index| MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(index)),
                    src: MirAddr::Direct(source.clone()),
                    width,
                })
                .collect::<Vec<_>>();
            original.push(MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Runtime {
                    name: "Entry".into(),
                    address: Some(0x04CB),
                },
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: homes,
                    result: None,
                    clobbers: Default::default(),
                    preserves: Default::default(),
                },
                args,
                result: None,
                effects: MirEffects::default(),
            });
            let candidate =
                crate::mir6502::materialize::analyzed_call_arg_producer_candidate(&original, 0)
                    .expect("two independent loads into call arguments");
            let replacement = vec![candidate.replacement];
            assert!(effect_delta_is_valid(
                &original,
                &replacement,
                MirEffectDelta::Unchanged
            ));

            if width == MirWidth::Word {
                let mut indirect_original = original.clone();
                let MirOp::Call {
                    target, args, abi, ..
                } = indirect_original.last_mut().unwrap()
                else {
                    unreachable!()
                };
                *target = MirCallTarget::Indirect {
                    target: args.remove(1).value,
                    width,
                };
                abi.params.pop();
                let indirect = crate::mir6502::materialize::analyzed_call_arg_producer_candidate(
                    &indirect_original,
                    0,
                )
                .expect("indirect target and argument share a source");
                assert!(effect_delta_is_valid(
                    &indirect_original,
                    &[indirect.replacement],
                    MirEffectDelta::Unchanged
                ));
            }

            let mut missing_read = replacement.clone();
            let MirOp::Call { args, .. } = &mut missing_read[0] else {
                unreachable!()
            };
            args[0].value = MirValue::ConstU8(0);
            assert!(!effect_delta_is_valid(
                &original,
                &missing_read,
                MirEffectDelta::Unchanged
            ));

            let mut extra_read = replacement.clone();
            let MirOp::Call { args, .. } = &mut extra_read[0] else {
                unreachable!()
            };
            args.push(args[0].clone());
            assert!(!effect_delta_is_valid(
                &original,
                &extra_read,
                MirEffectDelta::Unchanged
            ));

            let mut changed_effects = replacement;
            let MirOp::Call { effects, .. } = &mut changed_effects[0] else {
                unreachable!()
            };
            effects.memory_writes = crate::mir6502::ir::MirMemoryEffect::Unknown;
            assert!(!effect_delta_is_valid(
                &original,
                &changed_effects,
                MirEffectDelta::Unchanged
            ));
        }
    }

    fn pointer_word(mem: &MirMem) -> MirValue {
        let hi = match mem {
            MirMem::Global { id, offset } => MirMem::Global {
                id: *id,
                offset: offset + 1,
            },
            MirMem::Static { id, offset } => MirMem::Static {
                id: *id,
                offset: offset + 1,
            },
            MirMem::Absolute(address) => MirMem::Absolute(address + 1),
            _ => panic!("unsupported test pointer"),
        };
        MirValue::Word {
            lo: Box::new(MirValue::PointerCell(mem.clone())),
            hi: Box::new(MirValue::PointerCell(hi)),
        }
    }

    fn indexed_store_window(dst: MirAddr) -> Vec<MirOp> {
        vec![
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(1)),
                src: MirAddr::Direct(MirMem::Global {
                    id: crate::nir::SymbolId(20),
                    offset: 0,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst,
                src: MirValue::ConstU16(0xBEEF),
                width: MirWidth::Word,
            },
        ]
    }

    fn indexed_store_replacement(base: MirValue) -> Vec<MirOp> {
        let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        vec![
            MirOp::MaterializeIndexedAddress {
                consumer,
                base,
                index: MirValue::PointerCell(MirMem::Global {
                    id: crate::nir::SymbolId(20),
                    offset: 0,
                }),
                scale: 2,
            },
            MirOp::StoreIndirect {
                consumer,
                src: MirValue::ConstU8(0xEF),
                offset: 0,
            },
            MirOp::StoreIndirect {
                consumer,
                src: MirValue::ConstU8(0xBE),
                offset: 1,
            },
        ]
    }

    #[test]
    fn indexed_rewrite_rejects_backing_address_as_pointer_contents() {
        let id = crate::nir::SymbolId(17);
        for (base, mem) in [
            (MirValue::GlobalAddr(id), MirMem::Global { id, offset: 0 }),
            (MirValue::StaticAddr(id), MirMem::Static { id, offset: 0 }),
            (MirValue::ConstU16(0x4900), MirMem::Absolute(0x4900)),
            (
                MirValue::Word {
                    lo: Box::new(MirValue::StorageAddrByte {
                        mem: MirMem::Global { id, offset: 0 },
                        byte: 0,
                    }),
                    hi: Box::new(MirValue::StorageAddrByte {
                        mem: MirMem::Global { id, offset: 0 },
                        byte: 1,
                    }),
                },
                MirMem::Global { id, offset: 0 },
            ),
        ] {
            let original = indexed_store_window(MirAddr::ComputedIndex {
                base: base.clone(),
                index: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                elem_size: 2,
                offset: 0,
            });
            assert!(effect_delta_is_valid(
                &original,
                &indexed_store_replacement(base),
                MirEffectDelta::MaterializedIndexConsumer
            ));
            // This is the former dynamic word-store miscompile. Its indirect
            // stores look identical after address-carrier effect projection.
            assert!(!effect_delta_is_valid(
                &original,
                &indexed_store_replacement(pointer_word(&mem)),
                MirEffectDelta::MaterializedIndexConsumer
            ));
        }
    }

    #[test]
    fn indexed_rewrite_keeps_legitimate_descriptor_and_index_reads() {
        let ptr = MirMem::Global {
            id: crate::nir::SymbolId(17),
            offset: 0,
        };
        let original = indexed_store_window(MirAddr::PointerIndex {
            ptr: ptr.clone(),
            index: MirValue::Def(MirDef::VTemp(MirTempId(1))),
            elem_size: 2,
            offset: 0,
        });
        let mut replacement = indexed_store_replacement(pointer_word(&ptr));
        assert!(effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedIndexConsumer
        ));
        if let MirOp::MaterializeIndexedAddress { index, .. } = &mut replacement[0] {
            *index = MirValue::PointerCell(MirMem::Global {
                id: crate::nir::SymbolId(21),
                offset: 0,
            });
        }
        assert!(!effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedIndexConsumer
        ));
        replacement = indexed_store_replacement(pointer_word(&MirMem::Global {
            id: crate::nir::SymbolId(18),
            offset: 0,
        }));
        assert!(!effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedIndexConsumer
        ));
    }

    #[test]
    fn indexed_address_scratch_requires_a_prior_write() {
        let source = MirOp::MaterializeAddress {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xAE),
            }),
            value: MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
        };
        let stage = MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
            src: MirValue::ConstU8(0),
            width: MirWidth::Byte,
        };
        assert!(!indexed_address_reads_are_justified(
            &[],
            std::slice::from_ref(&source)
        ));
        assert!(indexed_address_reads_are_justified(
            &[],
            &[stage.clone(), source.clone()]
        ));
        assert!(!indexed_address_reads_are_justified(&[], &[source, stage]));
    }

    fn routine(op: MirOp) -> MirRoutine {
        MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "driver".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: vec![op],
                terminator: MirTerminator::Return,
            }],
            effects: MirEffects::default(),
        }
    }

    fn load(value: u16) -> MirOp {
        MirOp::LoadImm {
            dst: MirDef::VTemp(MirTempId(1)),
            value,
            width: MirWidth::Byte,
        }
    }

    #[test]
    fn store_filter_uses_original_sites_and_shifts_only_the_surviving_compare() {
        use crate::mir6502::ir::{MirCompareOp, MirCondDest, MirEdge, MirFlagTest, MirOpRef};
        let store = |address| MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(address)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        };
        let compare = MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(7),
            width: MirWidth::Byte,
            signed: false,
        };
        let id = MirBlockId(7);
        let branch = |op_index| MirTerminator::Branch {
            cond: MirCond::FusedCompare {
                producer: MirOpRef { block: id, op_index },
                flag_test: MirFlagTest::CSet,
            },
            then_edge: MirEdge::plain(MirBlockId(8)),
            else_edge: MirEdge::plain(MirBlockId(9)),
        };
        let mut block = MirBlock {
            id,
            label: "test".into(),
            params: Vec::new(),
            ops: vec![store(1), store(2), store(3), compare.clone(), store(4)],
            terminator: branch(3),
        };
        remove_stores(&mut block, |index, _| matches!(index, 0 | 2 | 4));
        assert_eq!(block.ops, vec![store(2), compare]);
        assert_eq!(block.terminator, branch(1));
    }

    #[test]
    fn operation_splices_keep_later_fused_compare_references_aligned() {
        let block = MirBlockId(7);
        let mut terminator = MirTerminator::Branch {
            cond: MirCond::FusedCompare {
                producer: crate::mir6502::ir::MirOpRef { block, op_index: 4 },
                flag_test: crate::mir6502::ir::MirFlagTest::ZSet,
            },
            then_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(8)),
            else_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(9)),
        };

        shift_fused_compare_producer_after_splice(block, &mut terminator, &(1..3), 1);

        assert!(matches!(
            terminator,
            MirTerminator::Branch {
                cond: MirCond::FusedCompare {
                    producer: crate::mir6502::ir::MirOpRef { op_index: 3, .. },
                    ..
                },
                ..
            }
        ));
    }

    fn spill_store(id: u32) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill {
                id: MirSpillId(id),
                offset: 0,
            }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    }

    fn spill_load(id: u32) -> MirOp {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Spill {
                id: MirSpillId(id),
                offset: 0,
            }),
            width: MirWidth::Byte,
        }
    }

    fn replacement_plan(stat: &'static str, saving: u16, replacement: MirOp) -> MirRewritePlan {
        MirRewritePlan {
            generation: MirRoutineGeneration::initial(),
            block: MirBlockId(0),
            range: 0..1,
            replacement: vec![replacement],
            removed_defs: Vec::new(),
            exit_effect_delta: MirEffectDelta::Unchanged,
            change_set: MirChangeSet::default(),
            stat,
            observations: Vec::new(),
            family_priority: 0,
            estimated_byte_saving: saving,
            estimated_cycle_saving: 0,
        }
    }

    fn discover_posthome_canonical_load(
        routine: &MirRoutine,
        context: &PostHomeRewriteContext<'_, '_>,
    ) -> Vec<MirPostHomeRewritePlan> {
        if !matches!(
            routine.blocks[0].ops.first(),
            Some(MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 1,
                width: MirWidth::Byte,
            })
        ) {
            return Vec::new();
        }
        vec![MirPostHomeRewritePlan {
            witness: None,
            generation: context.generation(),
            block: MirBlockId(0),
            range: 0..1,
            replacement: vec![MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            }],
            removed_homes: Vec::new(),
            exit_state_change: MirExitStateChange {
                registers: MirRegisterSet {
                    a: true,
                    ..MirRegisterSet::default()
                },
                flags: MirFlagSet {
                    z: true,
                    n: true,
                    ..MirFlagSet::default()
                },
                ..MirExitStateChange::default()
            },
            change_set: MirChangeSet::posthome_operation_change(),
            stat: "canonical-load",
            observations: Vec::new(),
            family_priority: 0,
            estimated_byte_saving: 1,
            estimated_cycle_saving: 1,
        }]
    }

    #[test]
    fn overlap_resolution_prefers_more_profitable_candidate_deterministically() {
        let mut routine = routine(load(1));
        let plans = vec![
            replacement_plan("small", 1, load(2)),
            replacement_plan("large", 2, load(3)),
        ];
        let batch = MirPreHomeRewriteDriver::default()
            .apply_batch(&mut routine, plans)
            .unwrap();
        assert_eq!(batch.applied, vec!["large"]);
        assert_eq!(batch.overlap_rejections, 1);
        assert_eq!(batch.estimated_bytes_saved, 2);
        assert_eq!(batch.estimated_cycles_saved, 0);
        assert!(matches!(
            routine.blocks[0].ops[0],
            MirOp::LoadImm { value: 3, .. }
        ));
    }

    #[test]
    fn posthome_fixed_point_is_idempotent_and_deterministic() {
        let input = routine(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 1,
            width: MirWidth::Byte,
        });
        let mut left = input.clone();
        let mut right = input;
        let left_result = MirPostHomeRewriteDriver::default()
            .run_fixed_point(&mut left, discover_posthome_canonical_load)
            .unwrap();
        let right_result = MirPostHomeRewriteDriver::default()
            .run_fixed_point(&mut right, discover_posthome_canonical_load)
            .unwrap();
        assert_eq!(left_result, right_result);
        assert_eq!(left, right);
        assert_eq!((left_result.applied, left_result.rounds), (1, 2));
        assert_eq!(left_result.estimated_bytes_saved, 1);
        assert_eq!(left_result.estimated_cycles_saved, 1);

        let stable = left.clone();
        let second = MirPostHomeRewriteDriver::default()
            .run_fixed_point(&mut left, discover_posthome_canonical_load)
            .unwrap();
        assert_eq!(left, stable);
        assert_eq!((second.applied, second.rounds), (0, 1));
        assert_eq!(second.estimated_bytes_saved, 0);
        assert_eq!(second.estimated_cycles_saved, 0);
    }

    #[test]
    fn posthome_fixed_point_reports_stable_proof_blockers() {
        let mut input = routine(spill_store(0));
        input.blocks[0].ops.push(spill_load(0));

        let result = MirPostHomeRewriteDriver::default()
            .run_fixed_point(&mut input, |routine, context| {
                crate::mir6502::rewrite::posthome::structural_plan(
                    routine,
                    context,
                    MirBlockId(0),
                    0..1,
                    Vec::new(),
                    MirExitStateChange::default(),
                    "remove-live-store",
                    0,
                )
                .into_iter()
                .collect()
            })
            .unwrap();

        assert!(result.converged);
        assert_eq!(result.blocked, 1);
        assert_eq!(result.blocked_by_reason["home-definition-live"], 1);
        assert_eq!(result.blocked_by_stat["remove-live-store"], 1);
        assert_eq!(result.blocked_sites[0].block, MirBlockId(0));
        assert_eq!(result.blocked_sites[0].op_index, 0);
    }

    #[test]
    fn posthome_validation_rechecks_replacement_dependencies_and_declarations() {
        let input = routine(spill_store(0));
        let generation = MirRoutineGeneration::initial();
        let snapshot = PostHomeAnalysisSnapshot::new(&input, generation).unwrap();
        let context = PostHomeRewriteContext::new(&snapshot);
        let plan = super::super::posthome::structural_plan(
            &input,
            &context,
            MirBlockId(0),
            0..1,
            Vec::new(),
            MirExitStateChange::default(),
            "remove-store",
            0,
        )
        .unwrap();
        let mut missing = plan.clone();
        missing.removed_homes.clear();
        missing.replacement.push(spill_load(0));
        assert!(
            matches!(validate_posthome_plan(&input, generation, &context, &missing, None),
            Err(MirRewriteError::InvalidDeclaration { message, .. }) if message.contains("replacement depends"))
        );
        let mut dependent = plan;
        dependent.replacement.push(spill_load(0));
        assert!(
            matches!(validate_posthome_plan(&input, generation, &context, &dependent, None),
            Err(MirRewriteError::InvalidDeclaration { message, .. }) if message.contains("replacement depends"))
        );
    }

    #[test]
    fn posthome_iteration_limit_is_reported_not_silently_accepted() {
        let mut candidate = routine(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 1,
            width: MirWidth::Byte,
        });
        let error = MirPostHomeRewriteDriver::with_max_rounds(1)
            .run_fixed_point(&mut candidate, discover_posthome_canonical_load)
            .unwrap_err();
        assert_eq!(error, MirRewriteError::DidNotConverge { max_rounds: 1 });
    }

    #[test]
    fn validation_rejects_missing_site_indexed_invalidations() {
        let definition = MirDefSite {
            site: MirSite::Op {
                block: MirBlockId(0),
                op_index: 0,
            },
            lane: MirTempLane {
                temp: MirTempId(1),
                byte: 0,
            },
        };
        let removal = MirRewritePlan {
            generation: MirRoutineGeneration::initial(),
            block: MirBlockId(0),
            range: 0..1,
            replacement: Vec::new(),
            removed_defs: vec![MirRemovedDefinition { definition }],
            exit_effect_delta: MirEffectDelta::Unchanged,
            change_set: MirChangeSet::default(),
            stat: "invalid",
            observations: Vec::new(),
            family_priority: 0,
            estimated_byte_saving: 1,
            estimated_cycle_saving: 1,
        };
        assert!(matches!(
            MirPreHomeRewriteDriver::default().apply_batch(&mut routine(load(1)), vec![removal]),
            Err(MirRewriteError::InvalidDeclaration { .. })
        ));
    }

    #[test]
    fn effect_deltas_preserve_volatile_read_count_kind_and_order() {
        let source = MirMem::Absolute(0xd20f);
        let read = MirOp::ReadVolatileByte { source: source.clone() };
        let load = MirOp::Load {
            dst: MirDef::Reg(MirReg::A), src: MirAddr::Direct(source), width: MirWidth::Byte,
        };
        let store = MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0xd200)), src: MirValue::ConstU8(0), width: MirWidth::Byte,
        };
        let one_read = std::slice::from_ref(&read);
        let delta = MirEffectDelta::Unchanged;
        assert!(!effect_delta_is_valid(one_read, &[], delta));
        assert!(!effect_delta_is_valid(one_read, &[read.clone(), read.clone()], delta));
        assert!(!effect_delta_is_valid(one_read, &[load], delta));
        assert!(!effect_delta_is_valid(&[read.clone(), store.clone()], &[store, read.clone()], delta));
        assert!(effect_delta_is_valid(one_read, one_read, delta));
    }

    #[test]
    fn effect_deltas_preserve_volatile_store_count_kind_and_order() {
        let destination = MirMem::Absolute(0x4d);
        let ordered = MirOp::WriteVolatileByte { destination: destination.clone(), source: MirReg::A };
        let store = MirOp::Store {
            dst: MirAddr::Direct(destination),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        };
        let one_store = std::slice::from_ref(&ordered);
        let delta = MirEffectDelta::Unchanged;
        assert!(!effect_delta_is_valid(one_store, &[], delta));
        assert!(!effect_delta_is_valid(one_store, &[ordered.clone(), ordered.clone()], delta));
        assert!(!effect_delta_is_valid(one_store, &[store.clone()], delta));
        assert!(!effect_delta_is_valid(&[store.clone(), ordered.clone()], &[ordered.clone(), store], delta));
        assert!(effect_delta_is_valid(one_store, one_store, delta));
    }

    #[test]
    fn validation_rejects_undeclared_observable_effect_change() {
        let mut routine = routine(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
            src: MirValue::ConstU8(1),
            width: MirWidth::Byte,
        });
        let plan = MirRewritePlan {
            generation: MirRoutineGeneration::initial(),
            block: MirBlockId(0),
            range: 0..1,
            replacement: Vec::new(),
            removed_defs: Vec::new(),
            exit_effect_delta: MirEffectDelta::Unchanged,
            change_set: MirChangeSet::prehome_operation_change(),
            stat: "invalid-effects",
            observations: Vec::new(),
            family_priority: 0,
            estimated_byte_saving: 1,
            estimated_cycle_saving: 1,
        };
        assert!(matches!(
            MirPreHomeRewriteDriver::default().apply_batch(&mut routine, vec![plan]),
            Err(MirRewriteError::InvalidDeclaration { .. })
        ));
    }

    #[test]
    fn store_selection_delta_allows_dead_nonvolatile_load_lanes() {
        let source = MirMem::FixedZeroPage(MirFixedZpSlot(0x90));
        let destination = MirMem::FixedZeroPage(MirFixedZpSlot(0x92));
        let original = vec![
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(1)),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Word,
            },
            MirOp::Truncate {
                dst: MirDef::VTemp(MirTempId(2)),
                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                from_width: MirWidth::Word,
                to_width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(destination.clone()),
                src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                width: MirWidth::Byte,
            },
        ];
        let replacement = vec![
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::PointerCell(source),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(destination),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ];

        assert!(effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedStoreConsumer,
        ));
    }

    #[test]
    fn store_selection_delta_keeps_absolute_loads_observable() {
        let original = vec![MirOp::Load {
            dst: MirDef::VTemp(MirTempId(1)),
            src: MirAddr::Direct(MirMem::Absolute(0xD000)),
            width: MirWidth::Word,
        }];
        let replacement = vec![MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Absolute(0xD000)),
            width: MirWidth::Byte,
        }];

        assert!(!effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedStoreConsumer,
        ));
    }

    #[test]
    fn store_selection_delta_abstracts_address_carrier_homes() {
        let original = vec![MirOp::Store {
            dst: MirAddr::Deref {
                ptr: MirValue::Word {
                    lo: Box::new(MirValue::PointerCell(MirMem::FixedZeroPage(
                        MirFixedZpSlot(0x90),
                    ))),
                    hi: Box::new(MirValue::PointerCell(MirMem::FixedZeroPage(
                        MirFixedZpSlot(0x91),
                    ))),
                },
                offset: 0,
            },
            src: MirValue::ConstU8(1),
            width: MirWidth::Byte,
        }];
        let replacement = vec![MirOp::StoreIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xE4),
            }),
            src: MirValue::ConstU8(1),
            offset: 0,
        }];

        assert!(effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedStoreConsumer,
        ));
    }

    #[test]
    fn pointer_selection_delta_rejects_an_uninitialized_address_consumer() {
        let original = vec![
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(1)),
                src: MirAddr::Direct(MirMem::Absolute(0x4000)),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(2)),
                src: MirAddr::Deref {
                    ptr: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ];
        let replacement = vec![MirOp::LoadIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xAC),
            }),
            dst: MirDef::VTemp(MirTempId(2)),
            offset: 0,
        }];

        assert!(!effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedPointerConsumer,
        ));
    }

    fn word_parameter(id: u32) -> crate::mir6502::ir::MirStorageSlot {
        use crate::mir6502::ir::*;
        MirStorageSlot {
            purpose: MirStoragePurpose::Storage,
            id: MirStorageId(id), name: None, storage: MirStorageClass::Scalar,
            storage_size: 2, scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::Param(crate::nir::ParamId(id)), offset: 0,
            mutable: false, init: None,
        }
    }

    #[test]
    fn resident_pointer_consumer_requires_the_exact_bound_pair() {
        use crate::mir6502::ir::{MirFrame, MirParamBinding, MirParamHome};
        let id = crate::nir::ParamId(0);
        let original = vec![
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(1)),
                src: MirAddr::Direct(MirMem::Param { id, offset: 0 }),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(2)),
                src: MirAddr::Deref {
                    ptr: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ];
        for base in [0xa0, 0xa2, 0xaa, 0xae, 0xe2] {
            let frame = MirFrame {
                params: vec![word_parameter(0)],
                fixed_zero_page: vec![MirFixedZpSlot(base), MirFixedZpSlot(base + 1)],
                parameter_homes: Some(vec![MirParamBinding {
                    param: id,
                    home: MirParamHome::ZeroPage(MirFixedZpSlot(base)),
                }]),
                ..Default::default()
            };
            for selected in [base, base + 1, 0xac] {
                let replacement = vec![MirOp::LoadIndirect {
                    consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(selected),
                    }),
                    dst: MirDef::VTemp(MirTempId(2)),
                    offset: 0,
                }];
                assert_eq!(
                    effect_delta_is_valid_with_widths(
                        &original,
                        &replacement,
                        MirEffectDelta::MaterializedPointerConsumer,
                        &BTreeMap::new(),
                        Some(&frame),
                    ),
                    selected == base,
                    "bound {base:02x}, selected {selected:02x}"
                );
            }
        }
    }

    #[test]
    fn pointer_selection_delta_accepts_two_preserved_sources_and_consumers() {
        let first_mem = MirMem::Param {
            id: crate::nir::ParamId(0),
            offset: 0,
        };
        let second_mem = MirMem::Param {
            id: crate::nir::ParamId(1),
            offset: 0,
        };
        let first_pointer = MirDef::VTemp(MirTempId(1));
        let second_pointer = MirDef::VTemp(MirTempId(3));
        let original = vec![
            MirOp::Load {
                dst: first_pointer.clone(),
                src: MirAddr::Direct(first_mem.clone()),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(2)),
                src: MirAddr::Deref {
                    ptr: MirValue::Def(first_pointer),
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: second_pointer.clone(),
                src: MirAddr::Direct(second_mem.clone()),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(4)),
                src: MirAddr::Deref {
                    ptr: MirValue::Def(second_pointer),
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: crate::mir6502::ir::MirCondDest::Temp(MirTempId(5)),
                op: crate::mir6502::ir::MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                right: MirValue::Def(MirDef::VTemp(MirTempId(4))),
                width: MirWidth::Byte,
                signed: false,
            },
        ];
        let first = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAE),
        });
        let second = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        let pointer_value_from_mem = |mem: &MirMem| MirValue::Word {
            lo: Box::new(MirValue::PointerCell(mem.clone())),
            hi: Box::new(MirValue::PointerCell(match mem {
                MirMem::Param { id, offset } => MirMem::Param {
                    id: *id,
                    offset: offset + 1,
                },
                _ => unreachable!("test uses parameter homes"),
            })),
        };
        let replacement = vec![
            MirOp::MaterializeAddress {
                consumer: first,
                value: pointer_value_from_mem(&first_mem),
            },
            MirOp::MaterializeAddress {
                consumer: second,
                value: pointer_value_from_mem(&second_mem),
            },
            MirOp::CompareIndirectBytes {
                dst: crate::mir6502::ir::MirCondDest::Temp(MirTempId(5)),
                op: crate::mir6502::ir::MirCompareOp::Eq,
                left: first,
                right: second,
                offset: 0,
                signed: false,
            },
        ];

        assert!(effect_delta_is_valid(
            &original,
            &replacement,
            MirEffectDelta::MaterializedPointerConsumer,
        ));
        use crate::mir6502::ir::{MirFrame, MirParamBinding, MirParamHome};
        for (left, right) in [(0xa0, 0xa2), (0xaa, 0xae)] {
            let frame = MirFrame {
                params: vec![word_parameter(0), word_parameter(1)],
                fixed_zero_page: [left, left + 1, right, right + 1].map(MirFixedZpSlot).to_vec(),
                parameter_homes: Some(vec![
                    MirParamBinding { param: crate::nir::ParamId(0), home: MirParamHome::ZeroPage(MirFixedZpSlot(left)) },
                    MirParamBinding { param: crate::nir::ParamId(1), home: MirParamHome::ZeroPage(MirFixedZpSlot(right)) },
                ]),
                ..Default::default()
            };
            let mut resident = vec![replacement.last().unwrap().clone()];
            let MirOp::CompareIndirectBytes { left: a, right: b, .. } = &mut resident[0] else { unreachable!() };
            *a = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(left) });
            *b = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(right) });
            assert!(effect_delta_is_valid_with_widths(&original, &resident,
                MirEffectDelta::MaterializedPointerConsumer, &BTreeMap::new(), Some(&frame)));
            let MirOp::CompareIndirectBytes { right: b, .. } = &mut resident[0] else { unreachable!() };
            *b = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(right+1) });
            assert!(!effect_delta_is_valid_with_widths(&original, &resident,
                MirEffectDelta::MaterializedPointerConsumer, &BTreeMap::new(), Some(&frame)));
        }

    }

    #[test]
    fn explicit_metric_allows_terminating_same_count_rewrites() {
        let mut routine = routine(MirOp::LoadImm {
            dst: MirDef::VTemp(MirTempId(1)),
            value: 1,
            width: MirWidth::Byte,
        });
        let result = MirPreHomeRewriteDriver::default()
            .run_fixed_point_by_key(
                &mut routine,
                |routine, context| {
                    let MirOp::LoadImm {
                        dst,
                        value: 1,
                        width,
                    } = &routine.blocks[0].ops[0]
                    else {
                        return Vec::new();
                    };
                    vec![MirRewritePlan {
                        generation: context.generation(),
                        block: MirBlockId(0),
                        range: 0..1,
                        replacement: vec![MirOp::LoadImm {
                            dst: dst.clone(),
                            value: 0,
                            width: *width,
                        }],
                        removed_defs: Vec::new(),
                        exit_effect_delta: MirEffectDelta::Unchanged,
                        change_set: MirChangeSet::prehome_operation_change(),
                        stat: "same-count",
                        observations: Vec::new(),
                        family_priority: 1,
                        estimated_byte_saving: 1,
                        estimated_cycle_saving: 0,
                    }]
                },
                |routine| {
                    usize::from(matches!(
                        routine.blocks[0].ops[0],
                        MirOp::LoadImm { value: 1, .. }
                    ))
                },
            )
            .unwrap();
        assert_eq!((result.applied, result.rounds), (1, 2));
        assert!(result.converged);
    }
}

/// A representation-changing region has its own sealed proof contract. Generic
/// post-home plans continue to reject dependencies on removed definitions.
pub(in crate::mir6502) fn apply_compound_region(
    routine: &mut MirRoutine, generation: MirRoutineGeneration,
    known: &MirKnownCalleeSummaries,
    memory: &crate::mir6502::analysis::record_bases::MirPhysicalMemory,
    plan: &super::plan::MirCompoundRegionPlan,
) -> bool {
    let map=MirMachineMemoryMap::from_routine(routine,|m|memory.address(routine.id,m));
    let Ok(snapshot)=PostHomeAnalysisSnapshot::new_with_known_callees_and_memory_map(routine,generation,known,&map) else { return false; };
    let context=PostHomeRewriteContext::new(&snapshot);
    if !plan.proof.validate(routine,&context,memory) { return false; }
    let MirSite::Op {block,op_index}=plan.proof.point().site else { return false; };
    drop(snapshot);
    let Some(b)=routine.blocks.iter_mut().find(|b|b.id==block) else { return false; };
    let Some(end)=op_index.checked_add(plan.proof.original().len()) else { return false; };
    if b.ops.get(op_index..end)!=Some(plan.proof.original()) { return false; }
    b.ops.splice(op_index..end,plan.proof.replacement().iter().cloned());
    true
}
