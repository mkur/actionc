pub(super) mod plan;
mod sargs;
use std::collections::{HashMap, HashSet};

use crate::asm6502::InlineAsmRelocationKind;
use crate::codegen::tracked_emitter::TrackedEmitter;
use crate::codegen::{
    Absolute, AbsoluteX, CodegenAddressSpace, CodegenMachineBlockAnalysis, CodegenRelocationKind,
    CodegenRoutineEffect, CodegenRoutineParam, CodegenRoutineSignature, CodegenSourceRange,
    CodegenSourceRangeKind, CodegenStorageSymbol, CodegenSymbolKind, CodegenSymbolScope, Immediate,
    IndirectIndexedY, RoutineAddress, RoutineRange, SkippedRange, ZeroPage, ZeroPageX, opcode,
};
use crate::nir::{LocalId, ParamId, SymbolId};
use crate::source::{Span, source_char_byte};

use super::diagnostics::MirDiagnostic;
use super::ir::{
    MirAddr, MirAddressConsumer, MirBinaryOp, MirBlock, MirBlockId, MirByteIndexedSource,
    MirCallTarget, MirCarryIn, MirCompareOp, MirCond, MirCondDest, MirDataImage, MirDataRelocation,
    MirDataRelocationKind, MirDataRelocationTarget, MirDef, MirEdge, MirEffects, MirFixedZpSlot,
    MirFlagTest, MirGlobalBacking, MirGlobalInit, MirInlineAsmTarget, MirMachineAtom,
    MirMachineByteSelector, MirMachineItem, MirMem, MirOp, MirPointerPair, MirProgram,
    MirReg, MirRoutine, MirRuntimeHelperTarget, MirSpillId, MirStorageBase, MirStorageClass,
    MirStorageId, MirStorageInit, MirStorageSlot, MirTerminator, MirUnaryOp, MirUpdateOp, MirValue,
    MirWidth, MirZpSlot, RoutineId,
};
use super::PreEmission;
use super::analysis::record_bases::MirPhysicalMemory;
use super::trace::Trace;

const SYNTHETIC_SPAN: Span = Span { start: 0, end: 0 };
const ADDRESS_INDEX_SCRATCH_LO: u8 = 0xAE;
const ADDRESS_INDEX_SCRATCH_HI: u8 = 0xAF;

/// Cost the actual emitted blocks and ordinary declared objects without another
/// emission. Register and ZP parameter bindings consume no ordinary data bytes.
pub(super) fn routine_costs(mir: &MirProgram, summary: &MirEmissionSummary) -> std::collections::BTreeMap<RoutineId, usize> {
    let mut costs = std::collections::BTreeMap::new();
    for r in &mir.routines {
        let homes = r.frame.params.iter().chain(&r.frame.locals).filter(|s| match s.base {
            MirStorageBase::Param(id) => r.frame.inline_parameter(id),
            MirStorageBase::Local(id) => r.frame.inline_local(id),
            _ => false,
        }).map(|s| usize::from(slot_size(s))).sum::<usize>() + r.frame.spills.len();
        costs.insert(r.id, homes);
    }
    for (r, _, range) in &summary.block_ranges { *costs.entry(*r).or_default() += range.len(); }
    costs
}

#[derive(Debug, Default, Clone)]
pub(super) struct MirEmissionSummary {
    replay: Option<Vec<(RoutineId, MirBlockId, Option<usize>, usize, usize, bool)>>,
    pub occupied_end: Option<u32>,
    pub outline_sites: super::outline::Sites,
    pub sharing: Option<super::outline::Operations>,
    pub calls: super::outline::CallLayout,
    pub physical_memory: super::analysis::record_bases::MirPhysicalMemory,
    pub storage_layout: Option<MirStorageLayoutProof>,
    /// Final instruction ranges, after layout and branch relaxation. Internal
    /// proof consumers use IDs, never listing labels or source names.
    pub block_ranges: Vec<(RoutineId, MirBlockId, std::ops::Range<usize>)>,
    /// Parallel to block_ranges for a physical emission. None denotes a tail call.
    pub terminators: Vec<Option<usize>>,
    pub routine_addresses: Vec<RoutineAddress>,
    pub routine_ranges: Vec<RoutineRange>,
    pub routine_signatures: Vec<CodegenRoutineSignature>,
    pub storage_symbols: Vec<CodegenStorageSymbol>,
    pub skipped_ranges: Vec<SkippedRange>,
    pub source_ranges: Vec<CodegenSourceRange>,
    pub routine_effects: Vec<CodegenRoutineEffect>,
    pub machine_blocks: Vec<CodegenMachineBlockAnalysis>,
}

#[allow(dead_code)]
pub(super) fn emit_program(
    mir: &MirProgram,
    origin: u16,
    emitter: &mut TrackedEmitter,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_program_traced(mir, origin, emitter, &crate::mir6502::trace::Trace::disabled())
}

pub(super) fn emit_program_traced(
    mir: &MirProgram,
    origin: u16,
    emitter: &mut TrackedEmitter,
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_program_with_physical_memory_traced(mir, origin, emitter, false, trace)
}

#[allow(dead_code)]
pub(super) fn emit_program_with_physical_memory(
    mir: &MirProgram,
    origin: u16,
    emitter: &mut TrackedEmitter,
    physical_memory: bool,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_program_with_physical_memory_traced(mir, origin, emitter, physical_memory, &crate::mir6502::trace::Trace::disabled())
}

pub(super) fn emit_program_with_physical_memory_traced(
    mir: &MirProgram,
    origin: u16,
    emitter: &mut TrackedEmitter,
    physical_memory: bool,
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_program_with_physical_references_traced(mir, origin, emitter, physical_memory, mir, trace)
}

/// Resolve proof identities from an unchanged reference program in the actual
/// emitted layout. Removed scratch reads still need addresses during replay;
/// the reference operations do not contribute bytes or placement decisions.
#[allow(dead_code)]
pub(super) fn emit_program_with_physical_references(
    mir: &MirProgram,
    origin: u16,
    emitter: &mut TrackedEmitter,
    physical_memory: bool,
    references: &MirProgram,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_program_with_physical_references_traced(mir, origin, emitter, physical_memory, references, &crate::mir6502::trace::Trace::disabled())
}

pub(super) fn emit_program_with_physical_references_traced(
    mir: &MirProgram,
    origin: u16,
    emitter: &mut TrackedEmitter,
    physical_memory: bool,
    references: &MirProgram,
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_program_with_reference_programs_traced(mir, origin, emitter, physical_memory, &[references], trace)
}

pub(super) fn emit_program_with_reference_programs_traced(
    mir: &MirProgram,
    origin: u16,
    emitter: &mut TrackedEmitter,
    physical_memory: bool,
    references: &[&MirProgram],
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_input(&PreEmission::new(mir, origin), emitter, physical_memory, references, trace)
}

pub(super) fn emit_input(
    input: &PreEmission<'_>,
    emitter: &mut TrackedEmitter,
    physical_memory: bool,
    references: &[&MirProgram],
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    let view = if physical_memory { View::Physical(references, false) } else { View::Plain };
    emit_with_layout(input, emitter, view, trace, None, None).map(|(summary, _)| summary)
}

pub(super) fn cleanup_plan(
    input: &PreEmission<'_>, references: &[&MirProgram], trace: &Trace,
) -> Result<(MirEmissionSummary, usize), Vec<MirDiagnostic>> {
    trace.work("cleanup_plan_measurements");
    trace.authorize_measurement(input)?;
    let (mut forms, summary, _) = plan::link(input, View::Physical(references, false), trace, None, None)?;
    forms.checked_relocations().map_err(patch_errors)?;
    Ok((summary, input.program().load_file_len(forms.position())))
}

enum View<'a> {
    Plain,
    Physical(&'a [&'a MirProgram], bool),
    Selector,
}

/// Owned facts from one successful selector emission. Only a view of the
/// original input can use them to resolve addresses.
pub(super) struct SelectorMeasurement {
    layout: MirObjectLayout,
    machine_ranges: MirPhysicalMemory,
    execution_ranges: Vec<(u16, u16)>,
    bytes: usize,
    block_ranges: Vec<(RoutineId, MirBlockId, std::ops::Range<usize>)>,
}

pub(super) struct MeasuredInput<'a> {
    mir: &'a MirProgram,
    origin: u16,
    facts: &'a SelectorMeasurement,
}

impl PreEmission<'_> {
    pub(super) fn measure(&self, trace: &Trace) -> Option<MeasuredInput<'_>> {
        Some(MeasuredInput {
            mir: self.program(),
            origin: self.origin(),
            facts: self.measurement(trace)?,
        })
    }
}

impl MeasuredInput<'_> {
    pub fn bytes(&self) -> usize {
        self.facts.bytes
    }

    pub fn block_ranges(&self) -> &[(RoutineId, MirBlockId, std::ops::Range<usize>)] {
        &self.facts.block_ranges
    }

    pub fn physical_memory(&self, references: &[&MirProgram], trace: &Trace) -> MirPhysicalMemory {
        // Removed accesses must be resolved afresh against this placement.
        let mut memory = self.facts.machine_ranges.clone();
        populate_physical_memory(
            &mut memory, self.mir, self.origin, &self.facts.layout, references, trace,
        );
        memory
    }

    pub fn protected_memory(&self, references: &[&MirProgram], trace: &Trace) -> MirPhysicalMemory {
        let mut memory = self.physical_memory(references, trace);
        memory.protect_execution_ranges(self.facts.execution_ranges.clone());
        memory
    }
}

pub(super) fn measure_selector(
    input: &PreEmission<'_>,
    trace: &Trace,
) -> Option<SelectorMeasurement> {
    let (summary, layout, bytes) = if trace.planned {
        trace.work("selector_plan_measurements");
        trace.authorize_measurement(input).ok()?;
        let (mut forms, summary, layout) = plan::link(input, View::Selector, trace, None, None).ok()?;
        forms.checked_relocations().ok()?;
        (summary, layout, forms.position())
    } else {
        let mut emitter = TrackedEmitter::with_origin(input.origin());
        let (summary, layout) = emit_with_layout(input, &mut emitter, View::Selector, trace, None, None).ok()?;
        (summary, layout, emitter.finish_with_relocations().ok()?.bytes.len())
    };
    Some(SelectorMeasurement {
        layout,
        machine_ranges: summary.physical_memory,
        execution_ranges: summary.source_ranges.into_iter().map(|r| (r.start, r.end)).collect(),
        block_ranges: summary.block_ranges,
        bytes,
    })
}

fn populate_physical_memory(
    memory: &mut MirPhysicalMemory,
    mir: &MirProgram,
    origin: u16,
    layout: &MirObjectLayout,
    references: &[&MirProgram],
    trace: &Trace,
) {
    trace.count("source_storage_inventory_builds", 1);
    memory.protect_source_storage(source_storage_ranges(mir, layout));
    memory.program_image = Some(origin..layout.plan.runtime_high_water(origin));
    // Data allocations come from actual placement, independently of any
    // pointer type. Numeric pointers into code or foreign RAM are not
    // certificates for retaining memory-dependent machine facts.
    for global in &mir.globals {
        if let Some(MirStoragePlacement::Absolute { address, size, .. }) =
            layout.globals.get(&global.id)
        {
            memory.global(
                global.id,
                *address,
                *size,
                matches!(global.backing, MirGlobalBacking::Ordinary { .. }),
            );
        }
        if matches!(global.backing, MirGlobalBacking::Ordinary { .. }) {
            if let Some(MirStoragePlacement::Absolute { address, size, .. }) =
                layout.globals.get(&global.id)
            {
                memory.own_data(*address, *size);
            }
        }
    }
    for routine in &mir.routines {
        for slot in routine.frame.params.iter().chain(&routine.frame.locals) {
            if let MirStorageBase::Param(id) = slot.base
                && matches!(routine.frame.parameter_home(id), Some(crate::mir6502::ir::MirParamHome::Lanes(_)))
            {
                for lane in routine.frame.parameter_lanes(id).into_iter().flatten() {
                    if let crate::mir6502::ir::MirParamLane::ZeroPage(slot) = lane {
                        memory.own_data(u16::from(slot.0), 1);
                    }
                }
                continue;
            }
            let mem = match slot.base {
                MirStorageBase::Param(id) => Some(MirMem::Param { id, offset: 0 }),
                MirStorageBase::Local(id) => Some(MirMem::Local { id, offset: 0 }),
                _ => None,
            };
            if let Some(address) = mem
                .and_then(|mem| layout.direct_mem(routine.id, &mem))
                .map(resolved_mem_address)
            {
                memory.own_data(address, slot.storage_size);
            }
        }
    }
    for routine in references.iter().flat_map(|p| &p.routines) {
        for op in routine.blocks.iter().flat_map(|b| &b.ops) {
            let effects = super::analysis::effects::classify_op(op);
            for mem in effects
                .memory
                .direct_references
                .iter()
                .chain(effects.memory.direct_reads.iter().map(|r| &r.base))
                .chain(effects.memory.direct_writes.iter().map(|r| &r.base))
            {
                if let Some(resolved) = layout.direct_mem(routine.id, mem) {
                    let ordinary = match mem {
                        MirMem::Global { id, .. } => {
                            mir.globals.iter().find(|g| g.id == *id).is_some_and(|g| {
                                matches!(g.backing, MirGlobalBacking::Ordinary { .. })
                            })
                        }
                        MirMem::Static { .. }
                        | MirMem::Spill { .. }
                        | MirMem::ZeroPage(_) => true,
                        MirMem::Param { id, .. } => routine.frame.params.iter().any(
                            |s| matches!(s.base, MirStorageBase::Param(p) if p == *id),
                        ),
                        MirMem::Local { id, .. } => routine.frame.locals.iter().any(
                            |s| matches!(s.base, MirStorageBase::Local(p) if p == *id),
                        ),
                        MirMem::Absolute(_) | MirMem::FixedZeroPage(_) => false,
                    };
                    memory.insert(
                        routine.id,
                        mem.clone(),
                        resolved_mem_address(resolved),
                        ordinary,
                    );
                }
            }
        }
    }
}

pub(super) fn emit_sharing(
    input: &PreEmission<'_>,
    emitter: &mut TrackedEmitter,
    references: &[&MirProgram],
    trace: &Trace,
    plan: Option<&std::sync::Arc<super::outline::Plan>>,
    branches: Option<&std::sync::Arc<super::branch_sharing::Plan>>,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    emit_with_layout(input, emitter, View::Physical(references, plan.is_some() || branches.is_none()), trace, plan, branches)
        .map(|(summary, _)| summary)
}

pub(super) fn patch_errors(errors: Vec<crate::diagnostic::Diagnostic>) -> Vec<MirDiagnostic> {
    errors.into_iter().map(|d| MirDiagnostic {
        routine: None, block: None, message: d.message,
    }).collect()
}

pub(super) fn encode_checked(
    stream: TrackedEmitter, mir: &MirProgram, request: &Trace,
) -> Result<crate::codegen::FinalizedEmission, Vec<MirDiagnostic>> {
    if let Some(tx) = &request.transaction {
        tx.encode()?;
    }
    let trace = request.child("emission", "encode-resolved-forms");
    trace.count("emission_invocations", 1);
    record_walk(&trace, mir, "byte_encodings");
    let result = stream.finish_with_relocations().map_err(patch_errors);
    trace.event("attempt-end", || serde_json::json!({"scope":"emission",
        "status": if result.is_ok() {"completed"} else {"failed"}}));
    result
}

fn emit_with_layout(
    input: &PreEmission<'_>,
    emitter: &mut TrackedEmitter,
    view: View<'_>,
    trace: &Trace,
    outline: Option<&std::sync::Arc<super::outline::Plan>>,
    branches: Option<&std::sync::Arc<super::branch_sharing::Plan>>,
) -> Result<(MirEmissionSummary, MirObjectLayout), Vec<MirDiagnostic>> {
    if trace.planned {
        let (forms, summary, layout) = plan::link(input, view, trace, outline, branches)?;
        *emitter = forms;
        if input.program().globals.iter().any(|g| matches!(g.init, Some(MirGlobalInit::Placed { .. }))) {
            let mut ctx = MirEmitContext::with_layout(input.program(), input.origin(), layout, Default::default());
            emit_placed_images(&mut ctx, emitter)?;
            return Ok((summary, ctx.layout));
        }
        return Ok((summary, layout));
    }
    let mir = input.program();
    let origin = input.origin();
    let invocation = trace.child("emission", "layout-and-emission");
    let trace = &invocation;
    trace.count("emission_invocations", 1);

    let result = (|| {
        input.verify()?;
        trace.work("layout_solves");
        let mut layout_diagnostics = Vec::new();
        let inline_probe = MirObjectLayout::new(mir, origin, Some(origin), &mut layout_diagnostics);
        let mut deferred_base = inline_probe.storage_end;
        let mut layout = inline_probe;
        let mut routine_code_size = 0;
        let mut branch_plan = MirBranchRelaxationPlan::default();
        let mut converged = false;
        for _ in 0..16 {
            trace.work("layout_iterations");
            let mut iteration_diagnostics = Vec::new();
            let mut candidate =
                MirObjectLayout::new(mir, origin, Some(deferred_base), &mut iteration_diagnostics);
            candidate.outline = outline.cloned();
            candidate.branches = branches.cloned();
            let (emitted_size, candidate_branch_plan) = emitted_size_for_layout_traced(
                mir,
                origin,
                candidate.clone(),
                &mut iteration_diagnostics,
                trace,
            );
            let storage_size = candidate.storage_end.saturating_sub(origin);
            let candidate_code_size = emitted_size.saturating_sub(storage_size);
            let next_deferred_base = candidate.storage_end.saturating_add(candidate_code_size);
            layout = candidate;
            routine_code_size = candidate_code_size;
            branch_plan = candidate_branch_plan;
            if next_deferred_base <= deferred_base {
                layout_diagnostics.append(&mut iteration_diagnostics);
                converged = true;
                break;
            }
            deferred_base = next_deferred_base;
        }
        if !converged {
            trace.work("layout_iteration_limit");
            layout_diagnostics.push(MirDiagnostic {
                routine: None,
                block: None,
                message: "MIR layout did not converge while placing deferred storage".to_string(),
            });
        }
        layout
            .plan
            .push(MirSegmentKind::Code, layout.storage_end, routine_code_size);
        let mut ctx = MirEmitContext::with_layout(mir, origin, layout, branch_plan);
        ctx.summary.occupied_end = ctx.layout.plan.checked_end(origin);
        if trace.final_artifact() {
            ctx.trace = trace.clone();
            trace_final_layout(&ctx);
        }
        if let View::Physical(references, sharing) = view {
            ctx.summary.sharing = sharing.then(Default::default);
            ctx.summary.storage_layout = Some(MirStorageLayoutProof::from_layout(&ctx.layout));
            populate_physical_memory(
                &mut ctx.summary.physical_memory, mir, origin, &ctx.layout, references, trace,
            );
        }
        ctx.record_machine_blocks = !matches!(view, View::Plain);
        ctx.diagnostics.append(&mut layout_diagnostics);
        record_walk(trace, mir, "byte_encodings");
        emit_storage(&mut ctx, emitter);
        for routine in &mir.routines {
            emit_routine(&mut ctx, routine, emitter);
        }
        emit_outline(&mut ctx, emitter);
        emit_placed_images(&mut ctx, emitter)?;
        if ctx.diagnostics.is_empty() {
            Ok((ctx.summary, ctx.layout))
        } else {
            Err(ctx.diagnostics)
        }
    })();
    trace.event("attempt-end", ||serde_json::json!({"scope":"emission","status":if result.is_ok(){"completed"}else{"failed"}}));
    result
}

#[allow(dead_code)]
fn emitted_size_for_layout(
    mir: &MirProgram,
    origin: u16,
    layout: MirObjectLayout,
    diagnostics: &mut Vec<MirDiagnostic>,
) -> (u16, MirBranchRelaxationPlan) {
    emitted_size_for_layout_traced(mir, origin, layout, diagnostics, &crate::mir6502::trace::Trace::disabled())
}

fn emitted_size_for_layout_traced(
    mir: &MirProgram,
    origin: u16,
    layout: MirObjectLayout,
    diagnostics: &mut Vec<MirDiagnostic>,
    trace: &crate::mir6502::trace::Trace,
) -> (u16, MirBranchRelaxationPlan) {
    let mut branch_plan = MirBranchRelaxationPlan::default();
    let branch_count = mir
        .routines
        .iter()
        .flat_map(|routine| &routine.blocks)
        .filter(|block| matches!(block.terminator, MirTerminator::Branch { .. }))
        .count();

    for _ in 0..=branch_count.saturating_mul(2) {
        trace.work("relaxation_iterations");
        let (emitted_size, measurements, mut probe_diagnostics) = emission_probe_for_layout_traced(
            mir,
            origin,
            layout.clone(),
            branch_plan.clone(),
            trace,
        );
        if extend_branch_relaxation_plan(mir, &measurements, &mut branch_plan) {
            continue;
        }
        if let Some(target) = find_self_enabling_branch_relaxation_traced(
            mir,
            origin,
            &layout,
            &measurements,
            &branch_plan,
            trace,
        ) {
            branch_plan.direct_targets.insert(target);
            continue;
        }
        diagnostics.append(&mut probe_diagnostics);
        return (emitted_size, branch_plan);
    }

    diagnostics.push(MirDiagnostic {
        routine: None,
        block: None,
        message: "MIR forward-branch relaxation did not converge".to_string(),
    });
    trace.work("relaxation_limit_fallbacks");
    let (emitted_size, _, mut probe_diagnostics) =
        emission_probe_for_layout_traced(mir, origin, layout, branch_plan.clone(), trace);
    diagnostics.append(&mut probe_diagnostics);
    (emitted_size, branch_plan)
}

#[allow(dead_code)]
fn emission_probe_for_layout(
    mir: &MirProgram,
    origin: u16,
    layout: MirObjectLayout,
    branch_plan: MirBranchRelaxationPlan,
) -> (u16, MirEmissionMeasurements, Vec<MirDiagnostic>) {
    emission_probe_for_layout_traced(mir, origin, layout, branch_plan, &crate::mir6502::trace::Trace::disabled())
}

/// Both loops visit every routine and every basic block, even when
/// diagnostics accumulate. Count code regions at block granularity.
fn record_walk(trace: &Trace, mir: &MirProgram, site: &'static str) {
    if !trace.counting() {
        return;
    }
    let regions = mir.routines.iter().map(|r| r.blocks.len()).sum::<usize>();
    trace.count(site, 1);
    trace.count("code_regions_visited", regions);
    trace.event("work", || serde_json::json!({"site":site,"regions":regions}));
}

fn emission_probe_for_layout_traced(
    mir: &MirProgram,
    origin: u16,
    layout: MirObjectLayout,
    branch_plan: MirBranchRelaxationPlan,
    trace: &crate::mir6502::trace::Trace,
) -> (u16, MirEmissionMeasurements, Vec<MirDiagnostic>) {
    trace.count("inner_emission_probes", 1);
    record_walk(trace, mir, "sizing_walks");
    let mut ctx = MirEmitContext::with_layout(mir, origin, layout, branch_plan);
    let mut emitter = TrackedEmitter::with_origin(origin);
    emit_storage(&mut ctx, &mut emitter);
    for routine in &mir.routines {
        emit_routine(&mut ctx, routine, &mut emitter);
    }
    emit_outline(&mut ctx, &mut emitter);
    (emitter.position() as u16, ctx.measurements, ctx.diagnostics)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct MirBranchRelaxationPlan {
    direct_targets: HashSet<(RoutineId, MirBlockId, MirBlockId)>,
}

impl MirBranchRelaxationPlan {
    fn contains(&self, routine: RoutineId, block: MirBlockId, target: MirBlockId) -> bool {
        self.direct_targets.contains(&(routine, block, target))
    }
}

#[derive(Debug, Default)]
struct MirEmissionMeasurements {
    block_positions: HashMap<(RoutineId, MirBlockId), usize>,
    branch_positions: HashMap<(RoutineId, MirBlockId), usize>,
}

fn extend_branch_relaxation_plan(
    mir: &MirProgram,
    measurements: &MirEmissionMeasurements,
    plan: &mut MirBranchRelaxationPlan,
) -> bool {
    let mut changed = false;
    for routine in &mir.routines {
        for block in &routine.blocks {
            let MirTerminator::Branch {
                cond,
                then_edge,
                else_edge,
            } = &block.terminator
            else {
                continue;
            };
            let Some(&branch_position) = measurements.branch_positions.get(&(routine.id, block.id))
            else {
                continue;
            };
            let then_block = then_edge.target;
            let else_block = else_edge.target;
            let Some(&then_position) = measurements.block_positions.get(&(routine.id, then_block))
            else {
                continue;
            };
            let Some(&else_position) = measurements.block_positions.get(&(routine.id, else_block))
            else {
                continue;
            };

            let then_fits = measured_branch_target_fits(
                cond,
                then_block,
                then_block,
                else_block,
                branch_position,
                then_position,
            );
            if then_fits {
                changed |= plan
                    .direct_targets
                    .insert((routine.id, block.id, then_block));
            }
            if else_block != then_block
                && measured_branch_target_fits(
                    cond,
                    else_block,
                    then_block,
                    else_block,
                    branch_position,
                    else_position,
                )
            {
                changed |= plan
                    .direct_targets
                    .insert((routine.id, block.id, else_block));
            }
        }
    }
    changed
}

#[allow(dead_code)]
fn find_self_enabling_branch_relaxation(
    mir: &MirProgram,
    origin: u16,
    layout: &MirObjectLayout,
    measurements: &MirEmissionMeasurements,
    plan: &MirBranchRelaxationPlan,
) -> Option<(RoutineId, MirBlockId, MirBlockId)> {
    find_self_enabling_branch_relaxation_traced(mir, origin, layout, measurements, plan, &crate::mir6502::trace::Trace::disabled())
}

fn find_self_enabling_branch_relaxation_traced(
    mir: &MirProgram,
    origin: u16,
    layout: &MirObjectLayout,
    measurements: &MirEmissionMeasurements,
    plan: &MirBranchRelaxationPlan,
    trace: &crate::mir6502::trace::Trace,
) -> Option<(RoutineId, MirBlockId, MirBlockId)> {
    self_enabling_target(mir, measurements, plan, |trial| {
        emission_probe_for_layout_traced(mir, origin, layout.clone(), trial, trace).1
    })
}

fn self_enabling_target(
    mir: &MirProgram,
    measurements: &MirEmissionMeasurements,
    plan: &MirBranchRelaxationPlan,
    mut probe: impl FnMut(MirBranchRelaxationPlan) -> MirEmissionMeasurements,
) -> Option<(RoutineId, MirBlockId, MirBlockId)> {
    const MAX_SELF_RELAXATION_SAVING: isize = 3;

    for routine in &mir.routines {
        for block in &routine.blocks {
            let MirTerminator::Branch {
                cond,
                then_edge,
                else_edge,
            } = &block.terminator
            else {
                continue;
            };
            let Some(&branch_position) = measurements.branch_positions.get(&(routine.id, block.id))
            else {
                continue;
            };
            let then_block = then_edge.target;
            let else_block = else_edge.target;
            for (is_then_target, target) in [(true, then_block), (false, else_block)] {
                let key = (routine.id, block.id, target);
                if plan.direct_targets.contains(&key) || !is_then_target && target == then_block {
                    continue;
                }
                let Some(&target_position) =
                    measurements.block_positions.get(&(routine.id, target))
                else {
                    continue;
                };
                let latest_branch_position =
                    if matches!(cond, MirCond::AnyFlagTest(_)) && target == else_block {
                        branch_position.saturating_add(2)
                    } else {
                        branch_position
                    };
                let offset = target_position as isize - (latest_branch_position as isize + 2);
                if !(128..=127 + MAX_SELF_RELAXATION_SAVING).contains(&offset) {
                    continue;
                }

                let mut trial_plan = plan.clone();
                trial_plan.direct_targets.insert(key);
                let trial_measurements = probe(trial_plan);
                let Some(&trial_branch_position) = trial_measurements
                    .branch_positions
                    .get(&(routine.id, block.id))
                else {
                    continue;
                };
                let Some(&trial_target_position) = trial_measurements
                    .block_positions
                    .get(&(routine.id, target))
                else {
                    continue;
                };
                if measured_branch_target_fits(
                    cond,
                    target,
                    then_block,
                    else_block,
                    trial_branch_position,
                    trial_target_position,
                ) {
                    return Some(key);
                }
            }
        }
    }
    None
}

fn measured_branch_target_fits(
    cond: &MirCond,
    target: MirBlockId,
    then_block: MirBlockId,
    else_block: MirBlockId,
    branch_position: usize,
    target_position: usize,
) -> bool {
    if matches!(cond, MirCond::AnyFlagTest(_)) && target == then_block {
        branch_offset_fits(branch_position, target_position)
            && branch_offset_fits(branch_position.saturating_add(2), target_position)
    } else {
        let branch_position = if matches!(cond, MirCond::AnyFlagTest(_)) && target == else_block {
            branch_position.saturating_add(2)
        } else {
            branch_position
        };
        branch_offset_fits(branch_position, target_position)
    }
}

struct MirEmitContext<'a> {
    origin: u16,
    layout: MirObjectLayout,
    diagnostics: Vec<MirDiagnostic>,
    summary: MirEmissionSummary,
    mir: &'a MirProgram,
    bodies: std::vec::IntoIter<plan::Body>,
    operation_ranges: Option<Vec<(usize, usize, bool)>>,
    indirect_call_counter: u32,
    branch_plan: MirBranchRelaxationPlan,
    measurements: MirEmissionMeasurements,
    record_machine_blocks: bool,
    scaled_y_offset: Option<u16>,
    outlined_call: Option<String>,
    trace: crate::mir6502::trace::Trace,
}

impl<'a> MirEmitContext<'a> {
    // A scaled address is established inside its routine. The next routine
    // in the image has its own entry state, even when both use Y indexing.
    fn begin_routine(&mut self) {
        self.scaled_y_offset = None;
    }

    fn op_range(&mut self, r: RoutineId, b: MirBlockId, op: Option<usize>, start: usize, end: usize, tail: bool) {
        if let Some(v) = &mut self.operation_ranges {
            debug_assert_eq!(op, Some(v.len()));
            v.push((start, end, tail));
        } else if let Some(ranges) = &mut self.summary.replay {
            ranges.push((r, b, op, start, end, tail));
        } else {
            self.trace.emitted_range(r, b, op, start, end, tail);
        }
    }

    fn with_layout(
        mir: &'a MirProgram,
        origin: u16,
        layout: MirObjectLayout,
        branch_plan: MirBranchRelaxationPlan,
    ) -> Self {
        let summary = MirEmissionSummary {
            storage_symbols: layout.storage_symbols(mir),
            skipped_ranges: layout.plan.skipped_ranges(),
            ..MirEmissionSummary::default()
        };
        Self {
            origin,
            layout,
            diagnostics: Vec::new(),
            summary,
            mir,
            bodies: Default::default(),
            operation_ranges: None,
            indirect_call_counter: 0,
            branch_plan,
            measurements: MirEmissionMeasurements::default(),
            record_machine_blocks: false,
            scaled_y_offset: None,
            outlined_call: None,
            trace: crate::mir6502::trace::Trace::disabled(),
        }
    }
}

#[derive(Debug, Default, Clone)]
struct MirObjectLayout {
    branches: Option<std::sync::Arc<super::branch_sharing::Plan>>,
    outline: Option<std::sync::Arc<super::outline::Plan>>,
    globals: HashMap<SymbolId, MirStoragePlacement>,
    statics: HashMap<SymbolId, MirStoragePlacement>,
    routine_storage: HashMap<RoutineId, MirRoutineStorageLayout>,
    routine_labels: HashMap<RoutineId, String>,
    block_labels: HashMap<(RoutineId, MirBlockId), String>,
    storage_names: HashMap<String, MirMachineSymbol>,
    storage_value_names: HashMap<String, u16>,
    routine_names: HashMap<String, RoutineId>,
    storage_items: Vec<MirStorageItem>,
    plan: MirLayoutPlan,
    storage_end: u16,
}

#[derive(Debug, Default, Clone)]
struct MirLayoutPlan {
    allocations: Vec<MirAllocation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MirSegmentKind {
    LoadData,
    Code,
    DeferredData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MirAllocation {
    segment: MirSegmentKind,
    start: u16,
    len: u16,
}

impl MirLayoutPlan {
    fn push(&mut self, segment: MirSegmentKind, start: u16, len: u16) {
        if len == 0 {
            return;
        }
        self.allocations.push(MirAllocation {
            segment,
            start,
            len,
        });
    }

    fn skipped_ranges(&self) -> Vec<SkippedRange> {
        self.allocations
            .iter()
            .filter_map(|allocation| {
                (allocation.segment == MirSegmentKind::DeferredData).then_some(SkippedRange {
                    start: allocation.start,
                    len: allocation.len,
                })
            })
            .collect()
    }

    // Exclusive end. A byte at $FFFF is distinct from an overflowing range.
    fn checked_end(&self, origin: u16) -> Option<u32> {
        self.allocations.iter().try_fold(u32::from(origin), |end, item| {
            let next = u32::from(item.start) + u32::from(item.len);
            (next <= 0x10000).then_some(end.max(next))
        })
    }

    fn runtime_high_water(&self, fallback: u16) -> u16 {
        self.allocations
            .iter()
            .map(|allocation| allocation.start.saturating_add(allocation.len))
            .max()
            .unwrap_or(fallback)
    }
}

#[derive(Debug, Default, Clone)]
struct MirRoutineStorageLayout {
    params: HashMap<ParamId, MirStoragePlacement>,
    param_lanes: HashMap<(ParamId, u16), MirStoragePlacement>,
    locals: HashMap<LocalId, MirStoragePlacement>,
    spills: HashMap<super::ir::MirSpillId, MirStoragePlacement>,
    zero_page: HashMap<MirZpSlot, u8>,
    machine_symbols: HashMap<String, MirMachineSymbol>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MirStoragePlacement {
    ZeroPage { address: u16, size: u16 },
    Absolute {
        address: u16,
        size: u16,
        output_relative: bool,
    },
    Unresolved,
}

/// Typed final allocation certificate; debug names are not proof identities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MirStorageLayoutProof {
    // Raw object starts also cover descriptor backing data that is not exposed
    // through the logical descriptor-cell placement maps below.
    data: Vec<(Option<RoutineId>, MirStorageBase, u16)>,
    globals: HashMap<SymbolId, MirStoragePlacement>,
    statics: HashMap<SymbolId, MirStoragePlacement>,
    routines: HashMap<RoutineId, MirRoutineStorageProof>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MirRoutineStorageProof {
    params: HashMap<ParamId, MirStoragePlacement>,
    param_lanes: HashMap<(ParamId, u16), MirStoragePlacement>,
    locals: HashMap<LocalId, MirStoragePlacement>,
    spills: HashMap<MirSpillId, MirStoragePlacement>,
    zero_page: HashMap<MirZpSlot, u8>,
}

impl MirStorageLayoutProof {
    fn from_layout(layout: &MirObjectLayout) -> Self {
        Self {
            data: layout
                .storage_items
                .iter()
                .map(|item| match item {
                    MirStorageItem::Global { id, address } => {
                        (None, MirStorageBase::Global(*id), *address)
                    }
                    MirStorageItem::Static { id, address } => {
                        (None, MirStorageBase::Static(*id), *address)
                    }
                    MirStorageItem::RoutineSlot {
                        routine,
                        slot,
                        address,
                    } => (Some(*routine), slot.base.clone(), *address),
                })
                .collect(),
            globals: layout.globals.clone(),
            statics: layout.statics.clone(),
            routines: layout
                .routine_storage
                .iter()
                .map(|(&id, r)| {
                    (
                        id,
                        MirRoutineStorageProof {
                            params: r.params.clone(),
                            param_lanes: r.param_lanes.clone(),
                            locals: r.locals.clone(),
                            spills: r.spills.clone(),
                            zero_page: r.zero_page.clone(),
                        },
                    )
                })
                .collect(),
        }
    }

    /// Confirm a compiler-selected lane in the final layout. A source
    /// absolute at the same address does not establish a ZP placement.
    pub(super) fn zp_home(&self, owner: RoutineId, mem: &MirMem) -> Option<u8> {
        let r = self.routines.get(&owner)?;
        let (placement, offset) = match *mem {
            MirMem::Param { id, offset } => match r.param_lanes.get(&(id, offset)) {
                Some(p) => (p, 0),
                None => (r.params.get(&id)?, offset),
            },
            MirMem::Local { id, offset } => (r.locals.get(&id)?, offset),
            MirMem::Spill { id, offset } => (r.spills.get(&id)?, offset),
            MirMem::ZeroPage(slot) => return r.zero_page.get(&slot).copied(),
            _ => return None,
        };
        match *placement {
            MirStoragePlacement::ZeroPage { address, size } if offset < size => {
                u8::try_from(address.checked_add(offset)?).ok()
            }
            _ => None,
        }
    }

    pub(super) fn spill_address(&self, routine: RoutineId, spill: MirSpillId) -> Option<u16> {
        match self.routines.get(&routine)?.spills.get(&spill)? {
            MirStoragePlacement::Absolute {
                address,
                size: 1,
                output_relative: true,
            } => Some(*address),
            _ => None,
        }
    }

    /// Shortening code may slide the deferred area as a whole. Inline data,
    /// fixed cells, spills, register homes and descriptor backing stay put.
    pub(super) fn matches_after_code_resize(
        &self, other: &Self, origin: u16, old_len: usize, new_len: usize,
    ) -> bool {
        let old_end = usize::from(origin) + old_len;
        let new_end = usize::from(origin) + new_len;
        let mut expected = self.clone();
        let relocate = |placement: &mut MirStoragePlacement| {
            if let MirStoragePlacement::Absolute { address, output_relative: true, .. } = placement
                && let Some(offset) = usize::from(*address).checked_sub(old_end)
            {
                *address = u16::try_from(new_end + offset).ok()?;
            }
            Some(())
        };
        let mut deferred = expected.globals.values_mut().chain(
            expected.routines.values_mut().flat_map(|r| r.locals.values_mut().chain(r.params.values_mut()))
        );
        deferred.all(|p| relocate(p).is_some()) && &expected == other
    }

    pub(super) fn preserves_surviving_storage(
        &self,
        candidate: &Self,
        removed: &std::collections::BTreeMap<RoutineId, std::collections::BTreeSet<MirSpillId>>,
        moved: Option<(RoutineId, MirSpillId)>,
    ) -> bool {
        let mut expected = self.clone();
        expected.data.retain(|(owner, base, _)| {
            !matches!((owner, base), (Some(r), MirStorageBase::Spill(id)) if removed.get(r).is_some_and(|ids| ids.contains(id)))
        });
        for (id, r) in &mut expected.routines {
            if let Some(ids) = removed.get(id) {
                r.spills.retain(|id, _| !ids.contains(id));
            }
        }
        if let Some((owner, spill)) = moved {
            // Only the approved byte may change address, in both the logical
            // map and the actual data-item starts (including descriptor backing).
            if expected.spill_address(owner, spill).is_none() {
                return false;
            }
            let Some(address) = candidate.spill_address(owner, spill) else {
                return false;
            };
            let Some(routine) = expected.routines.get_mut(&owner) else {
                return false;
            };
            routine.spills.insert(
                spill,
                MirStoragePlacement::Absolute {
                    address,
                    size: 1,
                    output_relative: true,
                },
            );
            for (r, base, start) in &mut expected.data {
                if *r == Some(owner) && *base == MirStorageBase::Spill(spill) {
                    *start = address;
                }
            }
        }
        let resolved = |p: &Self| {
            p.globals
                .values()
                .chain(p.statics.values())
                .chain(p.routines.values().flat_map(|r| {
                    r.params
                        .values()
                        .chain(r.locals.values())
                        .chain(r.spills.values())
                }))
                .all(|p| matches!(p, MirStoragePlacement::Absolute { .. } | MirStoragePlacement::ZeroPage { .. }))
        };
        expected == *candidate && resolved(&expected)
    }
}

#[derive(Debug, Clone)]
enum MirStorageItem {
    Global {
        id: SymbolId,
        address: u16,
    },
    Static {
        id: SymbolId,
        address: u16,
    },
    RoutineSlot {
        routine: RoutineId,
        slot: MirStorageSlot,
        address: u16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedMem {
    Absolute(u16),
    OutputRelative(u16),
    ZeroPage(u8),
}

#[derive(Debug, Clone, Copy)]
enum ResolvedIndexedMem {
    AbsoluteX(u16),
    AbsoluteY(u16),
    OutputRelativeX(u16),
    OutputRelativeY(u16),
    ZeroPageX(u8),
    IndirectY(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedPackedRealAddr {
    Direct(ResolvedMem),
    IndirectY(u8),
}

#[derive(Debug, Clone)]
enum MirMachineSymbol {
    Absolute(u16),
    OutputRelative(u16),
    Label(String),
}

impl MirObjectLayout {
    fn new(
        mir: &MirProgram,
        origin: u16,
        deferred_base: Option<u16>,
        diagnostics: &mut Vec<MirDiagnostic>,
    ) -> Self {
        let mut layout = Self::default();
        let mut cursor = origin;
        let mut deferred_cursor = deferred_base.unwrap_or(origin);
        for global in &mir.globals {
            match global.backing {
                MirGlobalBacking::Absolute(address) => {
                    layout.globals.insert(
                        global.id,
                        MirStoragePlacement::Absolute {
                            address,
                            size: global.storage_size,
                            output_relative: false,
                        },
                    );
                    layout.storage_names.insert(
                        normalize_machine_name(&global.name),
                        MirMachineSymbol::Absolute(address),
                    );
                    if let Some(value) = machine_caret_global_value(global) {
                        layout
                            .storage_value_names
                            .insert(normalize_machine_name(&global.name), value);
                    }
                }
                MirGlobalBacking::Ordinary { .. } => {
                    let size = global_object_size(global.storage_size, global.init.as_ref());
                    let storage_address =
                        if deferred_base.is_some() && is_deferred_global_array(global, size) {
                            let address = deferred_cursor;
                            deferred_cursor = deferred_cursor.saturating_add(size);
                            layout
                                .plan
                                .push(MirSegmentKind::DeferredData, address, size);
                            address
                        } else {
                            let address = cursor;
                            layout.storage_items.push(MirStorageItem::Global {
                                id: global.id,
                                address,
                            });
                            cursor = cursor.saturating_add(size);
                            layout.plan.push(MirSegmentKind::LoadData, address, size);
                            address
                        };
                    let address = logical_global_address(global, storage_address);
                    let logical_size = global.logical_size(size);
                    layout.globals.insert(
                        global.id,
                        MirStoragePlacement::Absolute {
                            address,
                            size: logical_size,
                            output_relative: true,
                        },
                    );
                    let machine_address = global
                        .init
                        .as_ref()
                        .and_then(global_descriptor_backing_size)
                        .map_or(address, |_| storage_address);
                    layout.storage_names.insert(
                        normalize_machine_name(&global.name),
                        MirMachineSymbol::OutputRelative(machine_address),
                    );
                    if let Some(value) = machine_caret_global_value(global) {
                        layout
                            .storage_value_names
                            .insert(normalize_machine_name(&global.name), value);
                    }
                }
                MirGlobalBacking::Alias { target, offset } => {
                    if let Some(target_placement) = layout.globals.get(&target).copied()
                        && let Some(address) = placement_address(target_placement)
                    {
                        let address = address.saturating_add(offset);
                        let size = global.storage_size;
                        let output_relative = placement_is_output_relative(target_placement);
                        layout.globals.insert(
                            global.id,
                            MirStoragePlacement::Absolute {
                                address,
                                size,
                                output_relative,
                            },
                        );
                        layout.storage_names.insert(
                            normalize_machine_name(&global.name),
                            if output_relative {
                                MirMachineSymbol::OutputRelative(address)
                            } else {
                                MirMachineSymbol::Absolute(address)
                            },
                        );
                        if let Some(value) = machine_caret_global_value(global) {
                            layout
                                .storage_value_names
                                .insert(normalize_machine_name(&global.name), value);
                        }
                    } else {
                        diagnostics.push(MirDiagnostic {
                            routine: None,
                            block: None,
                            message: format!(
                                "global alias `{}` target g{} is unresolved",
                                global.name, target.0
                            ),
                        });
                        layout
                            .globals
                            .insert(global.id, MirStoragePlacement::Unresolved);
                    }
                }
            }
        }
        for static_data in &mir.statics {
            let size = static_data.image.bytes.len() as u16;
            layout.storage_items.push(MirStorageItem::Static {
                id: static_data.id,
                address: cursor,
            });
            layout.plan.push(MirSegmentKind::LoadData, cursor, size);
            layout.statics.insert(
                static_data.id,
                MirStoragePlacement::Absolute {
                    address: cursor,
                    size,
                    output_relative: true,
                },
            );
            layout.storage_names.insert(
                normalize_machine_name(&static_data.name),
                MirMachineSymbol::OutputRelative(cursor),
            );
            cursor = cursor.saturating_add(size);
        }
        for routine in &mir.routines {
            layout
                .routine_names
                .insert(normalize_machine_name(&routine.name), routine.id);
            layout
                .routine_labels
                .insert(routine.id, routine_label(routine.id));
            for block in &routine.blocks {
                layout
                    .block_labels
                    .insert((routine.id, block.id), block_label(routine.id, block.id));
            }
            let mut routine_layout = MirRoutineStorageLayout::default();
            for allocation in &routine.frame.zero_page_allocations {
                routine_layout
                    .zero_page
                    .insert(allocation.slot, allocation.start.0);
            }
            for param in &routine.frame.params {
                if let MirStorageBase::Param(id) = param.base
                    && routine.frame.parameter_homes.is_some()
                    && !routine.frame.inline_parameter(id)
                {
                    if let Some(crate::mir6502::ir::MirParamHome::ZeroPage(start)) = routine.frame.parameter_home(id) {
                        routine_layout.params.insert(id, MirStoragePlacement::ZeroPage {
                            address: u16::from(start.0), size: param.storage_size,
                        });
                    } else if let Some(lanes) = routine.frame.parameter_lanes(id) {
                        for (offset, lane) in lanes.into_iter().enumerate() {
                            if let crate::mir6502::ir::MirParamLane::ZeroPage(slot) = lane {
                                routine_layout.param_lanes.insert((id, offset as u16), MirStoragePlacement::ZeroPage { address: u16::from(slot.0), size: 1 });
                            }
                        }
                    }
                    continue;
                }
                if matches!(param.base, MirStorageBase::ParamAbiOnly(_)) {
                    continue;
                }
                place_routine_slot(
                    &mut routine_layout,
                    &mut layout.storage_items,
                    &mut layout.plan,
                    routine.id,
                    param,
                    &mut cursor,
                    &mut deferred_cursor,
                    deferred_base.is_some(),
                    diagnostics,
                );
            }
            for local in &routine.frame.locals {
                if let MirStorageBase::Local(id) = local.base
                    && routine.frame.local_homes.is_some() && !routine.frame.inline_local(id)
                {
                    if let Some(start) = routine.frame.local_home(id).and_then(crate::mir6502::ir::MirLocalHome::slot) {
                        routine_layout.locals.insert(id, MirStoragePlacement::ZeroPage {
                            address: u16::from(start.0), size: local.storage_size,
                        });
                    }
                    continue;
                }
                place_routine_slot(
                    &mut routine_layout,
                    &mut layout.storage_items,
                    &mut layout.plan,
                    routine.id,
                    local,
                    &mut cursor,
                    &mut deferred_cursor,
                    deferred_base.is_some(),
                    diagnostics,
                );
            }
            for spill in &routine.frame.spills {
                place_routine_slot(
                    &mut routine_layout,
                    &mut layout.storage_items,
                    &mut layout.plan,
                    routine.id,
                    &MirStorageSlot {
                        purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                        id: MirStorageId(spill.0),
                        name: None,
                        storage: MirStorageClass::Scalar,
                        storage_size: 1,
                        scalar_width: Some(MirWidth::Byte),
                        base: MirStorageBase::Spill(*spill),
                        offset: 0,
                        mutable: true,
                        init: None,
                    },
                    &mut cursor,
                    &mut deferred_cursor,
                    deferred_base.is_some(),
                    diagnostics,
                );
            }
            layout.routine_storage.insert(routine.id, routine_layout);
        }
        layout.storage_end = cursor;
        layout
    }

    fn direct_mem(&self, routine: RoutineId, mem: &MirMem) -> Option<ResolvedMem> {
        match mem {
            MirMem::Absolute(address) => Some(ResolvedMem::Absolute(*address)),
            MirMem::Global { id, offset } => {
                self.resolve_offset(self.globals.get(id).copied(), *offset)
            }
            MirMem::Static { id, offset } => {
                self.resolve_offset(self.statics.get(id).copied(), *offset)
            }
            MirMem::Local { id, offset } => {
                let storage = self.routine_storage.get(&routine)?;
                self.resolve_offset(storage.locals.get(id).copied(), *offset)
            }
            MirMem::Param { id, offset } => {
                let storage = self.routine_storage.get(&routine)?;
                if let Some(placement) = storage.param_lanes.get(&(*id, *offset)) {
                    self.resolve_offset(Some(*placement), 0)
                } else {
                    self.resolve_offset(storage.params.get(id).copied(), *offset)
                }
            }
            MirMem::Spill { id, offset } => {
                let storage = self.routine_storage.get(&routine)?;
                self.resolve_offset(storage.spills.get(id).copied(), *offset)
            }
            MirMem::ZeroPage(slot) => {
                let storage = self.routine_storage.get(&routine)?;
                let address = *storage.zero_page.get(slot)?;
                Some(ResolvedMem::ZeroPage(address))
            }
            MirMem::FixedZeroPage(MirFixedZpSlot(address)) => Some(ResolvedMem::ZeroPage(*address)),
        }
    }

    fn zero_page_slot(&self, routine: RoutineId, slot: MirZpSlot) -> Option<u8> {
        self.routine_storage
            .get(&routine)?
            .zero_page
            .get(&slot)
            .copied()
    }

    fn indexed_addr(&self, routine: RoutineId, addr: &MirAddr) -> Option<ResolvedIndexedMem> {
        match addr {
            MirAddr::AbsoluteIndexedX { base } => match self.direct_mem(routine, base)? {
                ResolvedMem::Absolute(address) => Some(ResolvedIndexedMem::AbsoluteX(address)),
                ResolvedMem::OutputRelative(address) => {
                    Some(ResolvedIndexedMem::OutputRelativeX(address))
                }
                ResolvedMem::ZeroPage(_) => None,
            },
            MirAddr::AbsoluteIndexedY { base } => match self.direct_mem(routine, base)? {
                ResolvedMem::Absolute(address) => Some(ResolvedIndexedMem::AbsoluteY(address)),
                ResolvedMem::OutputRelative(address) => {
                    Some(ResolvedIndexedMem::OutputRelativeY(address))
                }
                // The 6502 has no zero-page,Y form. A direct object that happens
                // to be placed in zero page is still addressable with absolute,Y.
                ResolvedMem::ZeroPage(address) => {
                    Some(ResolvedIndexedMem::AbsoluteY(u16::from(address)))
                }
            },
            MirAddr::ZeroPageIndexedX { base } => Some(ResolvedIndexedMem::ZeroPageX(
                self.zero_page_slot(routine, *base)?,
            )),
            MirAddr::IndirectIndexedY { zp } => Some(ResolvedIndexedMem::IndirectY(
                self.zero_page_slot(routine, *zp)?,
            )),
            MirAddr::FixedIndirectIndexedY { zp } => Some(ResolvedIndexedMem::IndirectY(zp.0)),
            _ => None,
        }
    }

    fn resolve_offset(
        &self,
        placement: Option<MirStoragePlacement>,
        offset: u16,
    ) -> Option<ResolvedMem> {
        match placement? {
            MirStoragePlacement::ZeroPage { address, size } => {
                (offset < size).then(|| address.checked_add(offset)).flatten()
                    .and_then(|address| u8::try_from(address).ok()).map(ResolvedMem::ZeroPage)
            }
            MirStoragePlacement::Absolute {
                address,
                size,
                output_relative,
            } => {
                if offset < size {
                    let address = address.saturating_add(offset);
                    Some(if output_relative {
                        ResolvedMem::OutputRelative(address)
                    } else {
                        ResolvedMem::Absolute(address)
                    })
                } else {
                    None
                }
            }
            MirStoragePlacement::Unresolved => None,
        }
    }

    fn static_address(&self, id: SymbolId) -> Option<Absolute> {
        placement_absolute(*self.statics.get(&id)?)
    }

    fn global_address(&self, id: crate::nir::SymbolId) -> Option<u16> {
        self.globals.get(&id).and_then(|placement| match placement {
            MirStoragePlacement::Absolute { address, .. } | MirStoragePlacement::ZeroPage { address, .. } => Some(*address),
            MirStoragePlacement::Unresolved => None,
        })
    }

    fn global_data_address(&self, mir: &MirProgram, id: SymbolId) -> Option<Absolute> {
        if let Some(global) = mir.globals.iter().find(|global| global.id == id) {
            if let Some(MirGlobalInit::Placed { address, .. }) = &global.init {
                return Some(Absolute::new(*address));
            }
            let placement = self.globals.get(&id).copied()?;
            let address = placement_address(placement)?;
            let address = global
                .init
                .as_ref()
                .and_then(global_descriptor_backing_size)
                .map_or(address, |backing_size| address.saturating_sub(backing_size));
            return Some(if placement_is_output_relative(placement) {
                Absolute::output_relative(address)
            } else {
                Absolute::new(address)
            });
        }
        self.static_address(id)
    }

    fn local_data_address(
        &self,
        mir: &MirProgram,
        routine_id: RoutineId,
        id: LocalId,
    ) -> Option<Absolute> {
        let routine = mir
            .routines
            .iter()
            .find(|routine| routine.id == routine_id)?;
        let slot = routine.frame.locals.iter().find(|slot| match slot.base {
            MirStorageBase::Local(candidate) | MirStorageBase::LocalAlias { id: candidate, .. } => {
                candidate == id
            }
            _ => false,
        })?;
        let placement = routine_slot_placement(self, routine_id, slot)?;
        let address = placement_address(placement)?;
        let address = slot
            .init
            .as_ref()
            .and_then(slot_descriptor_backing_size)
            .map_or(address, |backing_size| address.saturating_sub(backing_size));
        Some(if placement_is_output_relative(placement) {
            Absolute::output_relative(address)
        } else {
            Absolute::new(address)
        })
    }

    fn param_data_address(
        &self,
        mir: &MirProgram,
        routine_id: RoutineId,
        id: ParamId,
    ) -> Option<Absolute> {
        let routine = mir
            .routines
            .iter()
            .find(|routine| routine.id == routine_id)?;
        let slot = routine.frame.params.iter().find(
            |slot| matches!(slot.base, MirStorageBase::Param(candidate) if candidate == id),
        )?;
        placement_absolute(routine_slot_placement(self, routine_id, slot)?)
    }

    fn inline_asm_memory_address(
        &self,
        mir: &MirProgram,
        routine: RoutineId,
        mem: &MirMem,
    ) -> Option<Absolute> {
        match mem {
            MirMem::Global { id, offset } => {
                Some(self.global_data_address(mir, *id)?.offset(*offset))
            }
            MirMem::Static { id, offset } => Some(self.static_address(*id)?.offset(*offset)),
            MirMem::Local { id, offset } => {
                Some(self.local_data_address(mir, routine, *id)?.offset(*offset))
            }
            _ => self.direct_mem(routine, mem).map(|mem| match mem {
                ResolvedMem::Absolute(address) => Absolute::new(address),
                ResolvedMem::OutputRelative(address) => Absolute::output_relative(address),
                ResolvedMem::ZeroPage(address) => Absolute::new(u16::from(address)),
            }),
        }
    }

    fn routine_label(&self, routine: RoutineId) -> String {
        self.routine_labels
            .get(&routine)
            .cloned()
            .unwrap_or_else(|| routine_label(routine))
    }

    fn block_label(&self, routine: RoutineId, block: MirBlockId) -> String {
        self.block_labels
            .get(&(routine, block))
            .cloned()
            .unwrap_or_else(|| block_label(routine, block))
    }

    fn machine_symbol(&self, routine: RoutineId, name: &str) -> Option<MirMachineSymbol> {
        let normalized = normalize_machine_name(name);
        if let Some(symbol) = self
            .routine_storage
            .get(&routine)
            .and_then(|storage| storage.machine_symbols.get(&normalized))
            .cloned()
        {
            return Some(symbol);
        }
        if let Some(symbol) = self.storage_names.get(&normalized).cloned() {
            return Some(symbol);
        }
        self.routine_names
            .get(&normalized)
            .copied()
            .map(|routine| MirMachineSymbol::Label(self.routine_label(routine)))
    }

    fn machine_caret_symbol(&self, name: &str) -> Option<u16> {
        self.storage_value_names
            .get(&normalize_machine_name(name))
            .copied()
    }

    fn storage_symbols(&self, mir: &MirProgram) -> Vec<CodegenStorageSymbol> {
        let mut symbols = Vec::new();
        for global in &mir.globals {
            if let Some(symbol) = storage_symbol(
                global.name.clone(),
                CodegenSymbolScope::Global,
                CodegenSymbolKind::Storage,
                self.globals.get(&global.id).copied(),
            ) {
                symbols.push(symbol);
            }
        }
        for static_data in &mir.statics {
            if let Some(symbol) = storage_symbol(
                static_data.name.clone(),
                CodegenSymbolScope::Global,
                CodegenSymbolKind::Storage,
                self.statics.get(&static_data.id).copied(),
            ) {
                symbols.push(symbol);
            }
        }
        for routine in &mir.routines {
            for slot in routine
                .frame
                .params
                .iter()
                .chain(routine.frame.locals.iter())
            {
                push_routine_storage_symbol(self, routine, slot, &mut symbols);
            }
            for spill in &routine.frame.spills {
                let slot = MirStorageSlot {
                    purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                    id: MirStorageId(spill.0),
                    name: None,
                    storage: MirStorageClass::Scalar,
                    storage_size: 1,
                    scalar_width: Some(MirWidth::Byte),
                    base: MirStorageBase::Spill(*spill),
                    offset: 0,
                    mutable: true,
                    init: None,
                };
                push_routine_storage_symbol(self, routine, &slot, &mut symbols);
            }
        }
        symbols
    }
}

fn push_routine_storage_symbol(
    layout: &MirObjectLayout,
    routine: &MirRoutine,
    slot: &MirStorageSlot,
    symbols: &mut Vec<CodegenStorageSymbol>,
) {
    let name = routine_slot_name(slot);
    if let MirStorageBase::Param(id) = slot.base
        && matches!(routine.frame.parameter_home(id), Some(crate::mir6502::ir::MirParamHome::Lanes(_)))
    {
        for offset in 0..slot.storage_size {
            let placement = layout.routine_storage.get(&routine.id).and_then(|s| s.param_lanes.get(&(id, offset))).copied();
            if let Some(symbol) = storage_symbol(format!("{name}+{offset}"), CodegenSymbolScope::Routine(routine.name.clone()), CodegenSymbolKind::Parameter, placement) { symbols.push(symbol); }
        }
        return;
    }
    if let Some(symbol) = storage_symbol(
        name,
        CodegenSymbolScope::Routine(routine.name.clone()),
        match slot.base {
            MirStorageBase::Param(_) | MirStorageBase::ParamAbiOnly(_) => {
                CodegenSymbolKind::Parameter
            }
            _ => CodegenSymbolKind::Local,
        },
        routine_slot_placement(layout, routine.id, slot),
    ) {
        symbols.push(symbol);
    }
}

fn place_routine_slot(
    routine_layout: &mut MirRoutineStorageLayout,
    storage_items: &mut Vec<MirStorageItem>,
    plan: &mut MirLayoutPlan,
    routine: RoutineId,
    slot: &MirStorageSlot,
    cursor: &mut u16,
    deferred_cursor: &mut u16,
    defer_large_slots: bool,
    diagnostics: &mut Vec<MirDiagnostic>,
) {
    let placement = match slot.base {
        MirStorageBase::Absolute(address) => MirStoragePlacement::Absolute {
            address: address.saturating_add(slot.offset),
            size: slot_size(slot),
            output_relative: false,
        },
        MirStorageBase::ParamAbiOnly(_) => MirStoragePlacement::Unresolved,
        MirStorageBase::LocalAlias { target, .. } => {
            if let Some(target) = routine_layout.locals.get(&target).copied()
                && let Some(address) = placement_address(target)
            {
                MirStoragePlacement::Absolute {
                    address: address.saturating_add(slot.offset),
                    size: slot.logical_size(slot.storage_size),
                    output_relative: placement_is_output_relative(target),
                }
            } else {
                MirStoragePlacement::Unresolved
            }
        }
        MirStorageBase::Param(_) | MirStorageBase::Local(_) => {
            let size = slot_size(slot);
            let storage_address = if defer_large_slots && slot.is_deferred_array() {
                let address = *deferred_cursor;
                *deferred_cursor = deferred_cursor.saturating_add(size);
                plan.push(MirSegmentKind::DeferredData, address, size);
                address
            } else {
                let address = *cursor;
                *cursor = cursor.saturating_add(size);
                storage_items.push(MirStorageItem::RoutineSlot {
                    routine,
                    slot: slot.clone(),
                    address,
                });
                plan.push(MirSegmentKind::LoadData, address, size);
                address
            };
            MirStoragePlacement::Absolute {
                address: logical_slot_address(slot, storage_address),
                size: slot.logical_size(size),
                output_relative: true,
            }
        }
        MirStorageBase::Spill(id) => {
            let address = *cursor;
            let size = slot_size(slot);
            *cursor = cursor.saturating_add(size);
            storage_items.push(MirStorageItem::RoutineSlot {
                routine,
                slot: slot.clone(),
                address,
            });
            plan.push(MirSegmentKind::LoadData, address, size);
            routine_layout.spills.insert(
                id,
                MirStoragePlacement::Absolute {
                    address,
                    size,
                    output_relative: true,
                },
            );
            MirStoragePlacement::Absolute {
                address,
                size,
                output_relative: true,
            }
        }
        MirStorageBase::Global(_) | MirStorageBase::Static(_) => {
            diagnostics.push(MirDiagnostic {
                routine: Some(format!("r{}", routine.0)),
                block: None,
                message: "routine slot aliases global/static storage; emission layout does not duplicate it".to_string(),
            });
            MirStoragePlacement::Unresolved
        }
    };
    match slot.base {
        MirStorageBase::Param(id) => {
            routine_layout.params.insert(id, placement);
        }
        MirStorageBase::ParamAbiOnly(_) => {}
        MirStorageBase::Local(id) => {
            routine_layout.locals.insert(id, placement);
        }
        MirStorageBase::LocalAlias { id, .. } => {
            routine_layout.locals.insert(id, placement);
        }
        MirStorageBase::Spill(_) => {}
        _ => {}
    }
    if let Some(name) = &slot.name
        && let Some(symbol) = fixed_machine_alias(slot)
            .map(MirMachineSymbol::Absolute)
            .or_else(|| placement_machine_symbol(placement))
    {
        routine_layout
            .machine_symbols
            .insert(normalize_machine_name(name), symbol);
    }
}

fn placement_address(placement: MirStoragePlacement) -> Option<u16> {
    match placement {
        MirStoragePlacement::Absolute { address, .. } | MirStoragePlacement::ZeroPage { address, .. } => Some(address),
        MirStoragePlacement::Unresolved => None,
    }
}

fn placement_is_output_relative(placement: MirStoragePlacement) -> bool {
    matches!(
        placement,
        MirStoragePlacement::Absolute {
            output_relative: true,
            ..
        }
    )
}

fn placement_machine_symbol(placement: MirStoragePlacement) -> Option<MirMachineSymbol> {
    let address = placement_address(placement)?;
    Some(if placement_is_output_relative(placement) {
        MirMachineSymbol::OutputRelative(address)
    } else {
        MirMachineSymbol::Absolute(address)
    })
}

fn placement_absolute(placement: MirStoragePlacement) -> Option<Absolute> {
    let address = placement_address(placement)?;
    Some(if placement_is_output_relative(placement) {
        Absolute::output_relative(address)
    } else {
        Absolute::new(address)
    })
}

fn logical_global_address(global: &super::ir::MirGlobal, storage_address: u16) -> u16 {
    global
        .init
        .as_ref()
        .and_then(global_descriptor_backing_size)
        .map_or(storage_address, |backing_size| {
            storage_address.saturating_add(backing_size)
        })
}

fn logical_slot_address(slot: &MirStorageSlot, storage_address: u16) -> u16 {
    slot.init
        .as_ref()
        .and_then(slot_descriptor_backing_size)
        .map_or(storage_address, |backing_size| {
            storage_address.saturating_add(backing_size)
        })
}

fn global_descriptor_backing_size(init: &MirGlobalInit) -> Option<u16> {
    match init {
        MirGlobalInit::Descriptor { backing, .. } => {
            Some((backing.image.bytes.len() as u16).saturating_add(backing.zero_fill))
        }
        _ => None,
    }
}

fn slot_descriptor_backing_size(init: &MirStorageInit) -> Option<u16> {
    match init {
        MirStorageInit::Descriptor { backing, .. } => {
            Some((backing.image.bytes.len() as u16).saturating_add(backing.zero_fill))
        }
        _ => None,
    }
}

fn fixed_machine_alias(slot: &MirStorageSlot) -> Option<u16> {
    if !matches!(
        slot.base,
        MirStorageBase::Local(_) | MirStorageBase::LocalAlias { .. }
    ) {
        return None;
    }
    let Some(MirStorageInit::Bytes {
        image, zero_fill, ..
    }) = &slot.init
    else {
        return None;
    };
    if *zero_fill != 0 || !image.relocations.is_empty() {
        return None;
    }
    match slot.scalar_width {
        Some(MirWidth::Byte) => image.bytes.first().copied().map(u16::from),
        Some(MirWidth::Word) if image.bytes.len() >= 2 => {
            Some(u16::from_le_bytes([image.bytes[0], image.bytes[1]]))
        }
        Some(MirWidth::Word) | None => None,
    }
}

fn is_deferred_global_array(global: &super::ir::MirGlobal, size: u16) -> bool {
    if !matches!(global.backing, MirGlobalBacking::Ordinary { .. }) {
        return false;
    }
    let (array, mutable, uninitialized) = match &global.init {
        Some(MirGlobalInit::ZeroFill { array, mutable, .. }) => (array.as_ref(), *mutable, true),
        Some(MirGlobalInit::Bytes {
            image,
            zero_fill,
            mutable,
            array,
            ..
        }) => (
            array.as_ref(),
            *mutable,
            image.bytes.is_empty() && *zero_fill > 0,
        ),
        _ => return false,
    };
    let Some(array) = array else {
        return false;
    };
    if !mutable
        || !uninitialized
        || array.pointer_backed
        || array.length.is_none()
        || array.address_initializer.is_some()
    {
        return false;
    }

    match array.elem_size {
        0 => false,
        1 => size > 0x0100,
        _ => true,
    }
}

fn machine_caret_global_value(global: &super::ir::MirGlobal) -> Option<u16> {
    let MirGlobalInit::Bytes { image, .. } = global.init.as_ref()? else {
        return None;
    };
    if !image.relocations.is_empty() {
        return None;
    }
    let [low, high, ..] = image.bytes.as_slice() else {
        return None;
    };
    Some(u16::from_le_bytes([*low, *high]))
}

fn emit_storage(ctx: &mut MirEmitContext<'_>, emitter: &mut TrackedEmitter) {
    for item in ctx.layout.storage_items.clone() {
        match item {
            MirStorageItem::Global { id, address } => {
                bind_data_label(ctx, emitter, global_label(id), address);
                let Some(global) = ctx.mir.globals.iter().find(|global| global.id == id) else {
                    unsupported_message(
                        None,
                        None,
                        "global layout references missing global",
                        &mut ctx.diagnostics,
                    );
                    continue;
                };
                emit_global_storage(ctx, global, emitter);
                record_runtime_storage_range(ctx, &global.name, address, emitter);
            }
            MirStorageItem::Static { id, address } => {
                bind_data_label(ctx, emitter, static_label(id), address);
                let Some(static_data) = ctx
                    .mir
                    .statics
                    .iter()
                    .find(|static_data| static_data.id == id)
                else {
                    unsupported_message(
                        None,
                        None,
                        "static layout references missing static",
                        &mut ctx.diagnostics,
                    );
                    continue;
                };
                emit_data_image(ctx, &static_data.image, emitter);
                record_runtime_storage_range(ctx, &static_data.name, address, emitter);
            }
            MirStorageItem::RoutineSlot {
                routine,
                slot,
                address,
            } => {
                bind_data_label(ctx, emitter, routine_slot_label(routine, &slot), address);
                emit_storage_init(ctx, slot.init.as_ref(), slot_size(&slot), emitter);
                if let Some(owner) = ctx.mir.routines.iter().find(|owner| owner.id == routine) {
                    record_runtime_storage_range(ctx, &owner.name, address, emitter);
                }
            }
        }
    }
}

fn record_runtime_storage_range(
    ctx: &mut MirEmitContext<'_>,
    owner: &str,
    start: u16,
    emitter: &TrackedEmitter,
) {
    if crate::codegen::is_embedded_runtime_symbol(owner) {
        ctx.summary.source_ranges.push(CodegenSourceRange {
            kind: CodegenSourceRangeKind::StorageInitializer,
            name: Some(owner.to_string()),
            source_span: SYNTHETIC_SPAN,
            start,
            end: current_address(ctx, emitter),
        });
    }
}

fn bind_data_label(
    ctx: &mut MirEmitContext<'_>,
    emitter: &mut TrackedEmitter,
    label: String,
    address: u16,
) {
    let expected = ctx.origin.saturating_add(emitter.position() as u16);
    if expected != address {
        unsupported_message(
            None,
            None,
            &format!(
                "object layout/data cursor mismatch for {label}: expected ${address:04X}, current ${expected:04X}"
            ),
            &mut ctx.diagnostics,
        );
    }
    if let Err(diagnostic) = emitter.bind_label(label, SYNTHETIC_SPAN) {
        ctx.diagnostics.push(MirDiagnostic {
            routine: None,
            block: None,
            message: diagnostic.message,
        });
    }
}

fn emit_placed_images(ctx: &mut MirEmitContext<'_>, primary: &mut TrackedEmitter) -> Result<(), Vec<MirDiagnostic>> {
    for global in &ctx.mir.globals {
        if let Some(MirGlobalInit::Placed { image, address, .. }) = &global.init {
            let mut record = TrackedEmitter::with_origin(ctx.origin);
            emit_data_image(ctx, image, &mut record);
            primary.attach_segment(global.name.clone(), *address, record).map_err(patch_errors)?;
        }
    }
    if ctx.diagnostics.is_empty() { Ok(()) } else { Err(std::mem::take(&mut ctx.diagnostics)) }
}

fn emit_global_storage(
    ctx: &mut MirEmitContext<'_>,
    global: &super::ir::MirGlobal,
    emitter: &mut TrackedEmitter,
) {
    emit_storage_init(ctx, global.init.as_ref(), global.storage_size, emitter);
}

fn emit_storage_init(
    ctx: &mut MirEmitContext<'_>,
    init: Option<&impl StorageInitView>,
    storage_size: u16,
    emitter: &mut TrackedEmitter,
) {
    match init {
        Some(init) => {
            let start = emitter.position();
            init.emit(ctx, emitter);
            let emitted = emitter.position().saturating_sub(start) as u16;
            if emitted < storage_size {
                emitter.emit_zeroes(storage_size - emitted);
            }
        }
        None => emitter.emit_zeroes(storage_size),
    }
}

fn emit_data_image(
    ctx: &mut MirEmitContext<'_>,
    image: &MirDataImage,
    emitter: &mut TrackedEmitter,
) {
    let mut relocations = image.relocations.iter().collect::<Vec<_>>();
    relocations.sort_by_key(|relocation| relocation.offset);
    let mut cursor = 0usize;
    for relocation in relocations {
        let offset = usize::from(relocation.offset);
        if offset < cursor || offset > image.bytes.len() {
            unsupported_message(
                None,
                None,
                "MIR data relocation is outside or overlaps the data image",
                &mut ctx.diagnostics,
            );
            continue;
        }
        for byte in &image.bytes[cursor..offset] {
            emitter.emit_u8(*byte);
        }
        emit_data_relocation(ctx, relocation, emitter);
        cursor = offset.saturating_add(usize::from(relocation.kind.width()));
    }
    if cursor > image.bytes.len() {
        unsupported_message(
            None,
            None,
            "MIR data relocation extends beyond the data image",
            &mut ctx.diagnostics,
        );
        return;
    }
    for byte in &image.bytes[cursor..] {
        emitter.emit_u8(*byte);
    }
}

fn emit_data_relocation(
    ctx: &mut MirEmitContext<'_>,
    relocation: &MirDataRelocation,
    emitter: &mut TrackedEmitter,
) {
    if let MirDataRelocationTarget::Routine(routine) = relocation.target {
        let label = ctx.layout.routine_label(routine);
        match relocation.kind {
            MirDataRelocationKind::Low8 => {
                emitter.emit_u8_label_low_offset(label, relocation.addend, relocation.span)
            }
            MirDataRelocationKind::High8 => {
                emitter.emit_u8_label_high_offset(label, relocation.addend, relocation.span)
            }
            MirDataRelocationKind::Word16 => {
                emitter.emit_u16_label_offset(label, relocation.addend, relocation.span)
            }
        }
        return;
    }

    let target = match relocation.target {
        MirDataRelocationTarget::Static(id) => ctx.layout.static_address(id),
        MirDataRelocationTarget::Global(id) => ctx.layout.global_data_address(ctx.mir, id),
        MirDataRelocationTarget::Local { routine, id } => {
            ctx.layout.local_data_address(ctx.mir, routine, id)
        }
        MirDataRelocationTarget::Param { routine, id } => {
            ctx.layout.param_data_address(ctx.mir, routine, id)
        }
        MirDataRelocationTarget::Absolute(address) => Some(Absolute::new(address)),
        MirDataRelocationTarget::Routine(_) => unreachable!("routine handled above"),
    };
    let value = target
        .map(Absolute::address)
        .map(i32::from)
        .and_then(|address| address.checked_add(relocation.addend))
        .and_then(|address| u16::try_from(address).ok());
    let Some(value) = value else {
        unsupported_message(
            None,
            None,
            "MIR data relocation target is unresolved or outside the 16-bit address space",
            &mut ctx.diagnostics,
        );
        emitter.emit_zeroes(relocation.kind.width());
        return;
    };
    let target = target.expect("resolved MIR data relocation target");
    if target.is_output_relative() {
        let kind = match relocation.kind {
            MirDataRelocationKind::Low8 => CodegenRelocationKind::Low8,
            MirDataRelocationKind::High8 => CodegenRelocationKind::High8,
            MirDataRelocationKind::Word16 => CodegenRelocationKind::Word16,
        };
        if emitter
            .emit_output_relative(target.address(), relocation.addend, kind)
            .is_err()
        {
            unsupported_message(
                None,
                None,
                "MIR data relocation target is outside the 16-bit address space",
                &mut ctx.diagnostics,
            );
            emitter.emit_zeroes(kind.width());
        }
    } else {
        emitter.record_fixed_target(target.address(), relocation.addend, match relocation.kind {
            MirDataRelocationKind::Low8 => CodegenRelocationKind::Low8,
            MirDataRelocationKind::High8 => CodegenRelocationKind::High8,
            MirDataRelocationKind::Word16 => CodegenRelocationKind::Word16,
        });
        match relocation.kind {
            MirDataRelocationKind::Low8 => emitter.emit_u8(value as u8),
            MirDataRelocationKind::High8 => emitter.emit_u8((value >> 8) as u8),
            MirDataRelocationKind::Word16 => emitter.emit_u16_le(value),
        }
    }
}

trait StorageInitView {
    fn emit(&self, ctx: &mut MirEmitContext<'_>, emitter: &mut TrackedEmitter);
    fn object_size(&self, storage_size: u16) -> u16;
}

impl StorageInitView for MirGlobalInit {
    fn emit(&self, ctx: &mut MirEmitContext<'_>, emitter: &mut TrackedEmitter) {
        match self {
            MirGlobalInit::Bytes {
                image, zero_fill, ..
            } => {
                emit_data_image(ctx, image, emitter);
                emitter.emit_zeroes(*zero_fill);
            }
            MirGlobalInit::Placed { address, descriptor, .. } => {
                if *descriptor {
                    for _ in 0..2 {
                        emitter.record_fixed_target(*address, 0, CodegenRelocationKind::Word16);
                        emitter.emit_u16_le(*address);
                    }
                }
            }
            MirGlobalInit::ZeroFill { bytes, .. } => emitter.emit_zeroes(*bytes),
            MirGlobalInit::ProgramEndWord { .. } => {
                let _ = emitter.emit_output_relative(
                    ctx.layout.plan.runtime_high_water(ctx.origin),
                    0,
                    CodegenRelocationKind::Word16,
                );
            }
            MirGlobalInit::Descriptor {
                backing,
                descriptor_size,
                size_word,
                ..
            } => {
                emit_data_image(ctx, &backing.image, emitter);
                emitter.emit_zeroes(backing.zero_fill);
                let backing_size =
                    (backing.image.bytes.len() as u16).saturating_add(backing.zero_fill);
                let backing_address = ctx
                    .origin
                    .saturating_add(emitter.position() as u16)
                    .saturating_sub(backing_size);
                let _ =
                    emitter.emit_output_relative(backing_address, 0, CodegenRelocationKind::Word16);
                if *descriptor_size >= 4 {
                    emitter.emit_u16_le(size_word.unwrap_or(backing_size));
                }
                if *descriptor_size > 4 {
                    emitter.emit_zeroes(descriptor_size.saturating_sub(4));
                }
            }
            MirGlobalInit::RoutineAddress {
                routine,
                descriptor_size,
                size_word,
                ..
            } => {
                emitter.emit_u16_label(ctx.layout.routine_label(*routine), SYNTHETIC_SPAN);
                if *descriptor_size >= 4 {
                    if let Some(size_word) = size_word {
                        emitter.emit_u16_le(*size_word);
                    } else {
                        emitter.emit_u16_label(ctx.layout.routine_label(*routine), SYNTHETIC_SPAN);
                    }
                }
                if *descriptor_size > 4 {
                    emitter.emit_zeroes(descriptor_size.saturating_sub(4));
                }
            }
        }
    }

    fn object_size(&self, storage_size: u16) -> u16 {
        match self {
            MirGlobalInit::Bytes {
                image, zero_fill, ..
            } => (image.bytes.len() as u16)
                .saturating_add(*zero_fill)
                .max(storage_size),
            MirGlobalInit::Placed { .. } => storage_size,
            MirGlobalInit::ZeroFill { bytes, .. } => (*bytes).max(storage_size),
            MirGlobalInit::ProgramEndWord { .. } => 2.max(storage_size),
            MirGlobalInit::Descriptor {
                backing,
                descriptor_size,
                ..
            } => (backing.image.bytes.len() as u16)
                .saturating_add(backing.zero_fill)
                .saturating_add(*descriptor_size)
                .max(storage_size),
            MirGlobalInit::RoutineAddress {
                descriptor_size, ..
            } => (*descriptor_size).max(storage_size),
        }
    }
}

impl StorageInitView for MirStorageInit {
    fn emit(&self, ctx: &mut MirEmitContext<'_>, emitter: &mut TrackedEmitter) {
        match self {
            MirStorageInit::Bytes {
                image, zero_fill, ..
            } => {
                emit_data_image(ctx, image, emitter);
                emitter.emit_zeroes(*zero_fill);
            }
            MirStorageInit::ZeroFill { bytes, .. } => emitter.emit_zeroes(*bytes),
            MirStorageInit::Descriptor {
                backing,
                descriptor_size,
                size_word,
                ..
            } => {
                emit_data_image(ctx, &backing.image, emitter);
                emitter.emit_zeroes(backing.zero_fill);
                let backing_size =
                    (backing.image.bytes.len() as u16).saturating_add(backing.zero_fill);
                let backing_address = ctx
                    .origin
                    .saturating_add(emitter.position() as u16)
                    .saturating_sub(backing_size);
                let _ =
                    emitter.emit_output_relative(backing_address, 0, CodegenRelocationKind::Word16);
                if *descriptor_size >= 4 {
                    emitter.emit_u16_le(size_word.unwrap_or(backing_size));
                }
                if *descriptor_size > 4 {
                    emitter.emit_zeroes(descriptor_size.saturating_sub(4));
                }
            }
            MirStorageInit::RoutineAddress {
                routine,
                descriptor_size,
                size_word,
                ..
            } => {
                emitter.emit_u16_label(ctx.layout.routine_label(*routine), SYNTHETIC_SPAN);
                if *descriptor_size >= 4 {
                    emitter.emit_u16_le(size_word.unwrap_or(0));
                }
                if *descriptor_size > 4 {
                    emitter.emit_zeroes(descriptor_size.saturating_sub(4));
                }
            }
        }
    }

    fn object_size(&self, storage_size: u16) -> u16 {
        match self {
            MirStorageInit::Bytes {
                image, zero_fill, ..
            } => (image.bytes.len() as u16)
                .saturating_add(*zero_fill)
                .max(storage_size),
            MirStorageInit::ZeroFill { bytes, .. } => (*bytes).max(storage_size),
            MirStorageInit::Descriptor {
                backing,
                descriptor_size,
                ..
            } => (backing.image.bytes.len() as u16)
                .saturating_add(backing.zero_fill)
                .saturating_add(*descriptor_size)
                .max(storage_size),
            MirStorageInit::RoutineAddress {
                descriptor_size, ..
            } => (*descriptor_size).max(storage_size),
        }
    }
}

/// Observe the final traversal's own layout, including unreferenced declarations.
fn trace_final_layout(ctx: &MirEmitContext<'_>) {
    use crate::mir6502::trace::homes;
    let trace = &ctx.trace;
    trace.event("final-layout", || {
        serde_json::json!({"snapshot":trace.final_snapshot(),"origin":ctx.origin,
        "occupied_end":ctx.summary.occupied_end,
        "authority":"final emission; artifact completion is recorded separately",
        "storage_symbols":ctx.summary.storage_symbols.iter().map(|s|serde_json::json!({"name":s.name,"scope":format!("{:?}",s.scope),"kind":format!("{:?}",s.kind),"address":s.address,"bytes":s.size})).collect::<Vec<_>>()})
    });
    for r in &ctx.mir.routines {
        if !trace.wants(r.id) {
            continue;
        }
        let mut memories = std::collections::BTreeMap::new();
        let mut add = |mem: MirMem, bytes: u16| {
            memories
                .entry(homes::memory(r.id, &mem))
                .or_insert((mem, bytes));
        };
        for s in r.frame.params.iter().chain(&r.frame.locals) {
            if let MirStorageBase::Param(id) = s.base
                && matches!(r.frame.parameter_home(id), Some(crate::mir6502::ir::MirParamHome::Lanes(_)))
            {
                for offset in 0..s.storage_size {
                    if r.frame.parameter_byte_has_memory(id, offset) {
                        add(MirMem::Param { id, offset }, 1);
                    }
                }
                continue;
            }
            let mem = match s.base {
                MirStorageBase::Param(id) | MirStorageBase::ParamAbiOnly(id) => MirMem::Param {
                    id,
                    offset: s.offset,
                },
                MirStorageBase::Local(id) | MirStorageBase::LocalAlias { id, .. } => {
                    MirMem::Local {
                        id,
                        offset: s.offset,
                    }
                }
                MirStorageBase::Spill(id) => MirMem::Spill {
                    id,
                    offset: s.offset,
                },
                MirStorageBase::Global(id) => MirMem::Global {
                    id,
                    offset: s.offset,
                },
                MirStorageBase::Static(id) => MirMem::Static {
                    id,
                    offset: s.offset,
                },
                MirStorageBase::Absolute(a) => MirMem::Absolute(a.wrapping_add(s.offset)),
            };
            add(mem, s.storage_size);
        }
        for id in &r.frame.spills {
            add(MirMem::Spill { id: *id, offset: 0 }, 1);
        }
        for id in &r.frame.virtual_zero_page {
            add(
                MirMem::ZeroPage(*id),
                r.frame
                    .zero_page_allocations
                    .iter()
                    .find(|a| a.slot == *id)
                    .map_or(1, |a| u16::from(a.size)),
            );
        }
        for id in &r.frame.fixed_zero_page {
            add(MirMem::FixedZeroPage(*id), 1);
        }
        for b in &r.blocks {
            let effects = b
                .ops
                .iter()
                .map(|op| super::analysis::effects::classify_op(op).memory)
                .chain(std::iter::once(
                    super::analysis::effects::classify_terminator(&b.terminator).memory,
                ));
            for e in effects {
                for a in e.direct_reads.iter().chain(&e.direct_writes) {
                    add(a.base.clone(), a.bytes);
                }
                for mem in e.direct_references {
                    add(mem, 1);
                }
            }
        }
        for (home, (mem, bytes)) in memories {
            trace.event("final-home", ||serde_json::json!({"snapshot":trace.final_snapshot(),"routine":r.id.0,
                "home":home,"bytes":bytes,"address":ctx.layout.direct_mem(r.id,&mem).map(resolved_mem_address)}));
        }
    }
}

fn select_prologue(mir: &MirProgram, routine: &MirRoutine, emitter: &mut TrackedEmitter) {
    if routine.abi == super::MirRoutineAbi::ProgramEntry {
        // The loop's back edge targets the block label below this entry prologue.
        for (slot, value) in super::parameter_homes::persistent::initializers(mir) {
            emitter.emit_lda_imm(value);
            emitter.emit_sta_zero_page(crate::codegen::ZeroPage::new(slot));
        }
    }
}

fn emit_routine(ctx: &mut MirEmitContext<'_>, routine: &MirRoutine, emitter: &mut TrackedEmitter) {
    ctx.begin_routine();
    let range_start = current_address(ctx, emitter);
    let routine_label = ctx.layout.routine_label(routine.id);
    bind_label(ctx, emitter, routine.id, None, routine_label);
    let routine_start = current_address(ctx, emitter);
    let physical = ctx.summary.storage_layout.is_some();
    if physical {
        ctx.summary.calls.entries.insert(routine.id, emitter.position());
    }
    let collect = ctx.summary.sharing.is_some() && super::outline::candidate(routine);
    let record_calls = collect || (physical && routine.blocks.iter().any(|b|
        (0..b.ops.len()).any(|i| super::outline::Recipe::at(&b.ops, i).is_some())));
    ctx.summary.routine_addresses.push(RoutineAddress {
        name: routine.name.clone(),
        address: routine_start,
    });
    ctx.summary
        .routine_signatures
        .push(mir_routine_signature(routine));
    select_prologue(ctx.mir, routine, emitter);
    for (index, block) in routine.blocks.iter().enumerate() {
        let block_start = emitter.position();
        ctx.measurements
            .block_positions
            .insert((routine.id, block.id), emitter.position());
        bind_label(
            ctx,
            emitter,
            routine.id,
            Some(block.id),
            ctx.layout.block_label(routine.id, block.id),
        );
        let tail_call = is_tail_call(routine, block);
        let redirected = if let Some(selected) = ctx.bodies.next() {
            selected.link(ctx, routine, block, emitter, tail_call, collect, record_calls)
        } else {
            select_body(ctx, routine, block, emitter, tail_call, collect, record_calls)
        };
        let start = emitter.position();
        let next_block = routine.blocks.get(index + 1).map(|block| block.id);
        if !tail_call && redirected.is_none() {
            emit_terminator(
                ctx,
                routine,
                block.id,
                next_block,
                &block.terminator,
                emitter,
            );
        }
        ctx.op_range(
            routine.id,
            block.id,
            None,
            start,
            emitter.position(),
            tail_call,
        );
        if ctx.summary.storage_layout.is_some() {
            ctx.summary.terminators.push((!tail_call).then_some(redirected.unwrap_or(start)));
        }
        ctx.summary
            .block_ranges
            .push((routine.id, block.id, block_start..emitter.position()));
    }
    record_routine_end(ctx, routine, range_start, current_address(ctx, emitter));
}

// The ordinary writer and the form recorder share every opcode choice,
// including multi-operation recipes and indirect-call trampolines.
fn select_body(
    ctx: &mut MirEmitContext<'_>, routine: &MirRoutine, block: &MirBlock,
    emitter: &mut TrackedEmitter, tail_call: bool, collect: bool, record_calls: bool,
) -> Option<usize> {
    let physical = ctx.summary.storage_layout.is_some();
    let mut redirected = None;
    let mut consumed = 0;
    for (op_index, op) in block.ops.iter().enumerate() {
        if op_index < consumed {
            continue;
        }
        let start = emitter.position();
        if let Some(plan) = &ctx.layout.outline {
            use super::outline::Transfer;
            let key = (routine.id, block.id, op_index);
            match plan.transfer(routine, block, op_index) {
                Err(reason) => {
                    unsupported(ctx, routine.id, block.id, reason);
                    return None;
                }
                Ok(Some(Transfer::Anchor(label))) => {
                    bind_label(ctx, emitter, routine.id, Some(block.id), label);
                    ctx.scaled_y_offset = None;
                }
                Ok(Some(Transfer::Redirect { label, count, tail })) => {
                    if tail {
                        emitter.emit_jmp_label(label, SYNTHETIC_SPAN);
                        redirected = Some(start);
                    } else {
                        emitter.emit_jsr_label(label, SYNTHETIC_SPAN);
                    }
                    ctx.scaled_y_offset = None;
                    let end = emitter.position();
                    if let Some(sites) = &mut ctx.summary.sharing {
                        sites.insert(key, start..end);
                    }
                    consumed = op_index + count;
                    for i in op_index..consumed {
                        let from = if i == op_index { start } else { end };
                        ctx.op_range(routine.id, block.id, Some(i), from, end, false);
                    }
                    continue;
                }
                Ok(None) => {}
            }
        }
        if tail_call
            && op_index + 1 == block.ops.len()
            && emit_tail_call(ctx, routine.id, block.id, op, emitter)
        {
            ctx.op_range(
                routine.id,
                block.id,
                Some(op_index),
                start,
                emitter.position(),
                true,
            );
            continue;
        }
        if let Some(plan) = &ctx.layout.outline {
            ctx.outlined_call = match plan.binding(&(routine.id, block.id, op_index), &block.ops) {
                Ok(body) => body.map(|b| b.label.clone()),
                Err(reason) => {
                    unsupported(ctx, routine.id, block.id, reason);
                    return None;
                }
            };
        }
        // The complete four-op window belongs to one site. Keep one
        // trace event per original operation, including empty ranges.
        if (physical || ctx.outlined_call.is_some())
            && matches!(op, MirOp::Load { .. })
            && let Some(recipe) = super::outline::Recipe::at(&block.ops, op_index)
            && recipe.kind == super::outline::Pattern::Copy
        {
            consumed = op_index + recipe.kind.operations();
            let label = ctx.outlined_call.take();
            for index in op_index..consumed {
                let before = emitter.position();
                if let Some(target) = &label {
                    if index == op_index {
                        emitter.emit_jsr_label(target, SYNTHETIC_SPAN);
                        ctx.scaled_y_offset = None;
                    }
                } else {
                    emit_op(ctx, routine.id, block.id, &block.ops[index], emitter);
                }
                ctx.op_range(
                    routine.id, block.id, Some(index), before, emitter.position(), false,
                );
            }
            if physical {
                ctx.summary.outline_sites.insert(
                    (routine.id, block.id, op_index),
                    super::outline::Extent::copy(start..emitter.position()),
                );
            }
            continue;
        }
        emit_op(ctx, routine.id, block.id, op, emitter);
        if collect && emitter.position() > start && super::outline::scalar(op)
            && let Some(sites) = &mut ctx.summary.sharing
        {
            sites.insert((routine.id, block.id, op_index), start..emitter.position());
        }
        if record_calls && let MirOp::Call {target: MirCallTarget::Routine(target), ..} = op {
            ctx.summary.calls.direct.insert(
                (routine.id, block.id, op_index), (*target, start..emitter.position()),
            );
        }
        if physical && matches!(op, MirOp::MaterializeIndexedAddress {
            consumer: MirAddressConsumer::ScaledIndirectIndexedY(_), scale: 2, ..
        }) {
            ctx.summary.outline_sites.insert(
                (routine.id, block.id, op_index),
                super::outline::Extent::indexed(start..emitter.position(), ctx.outlined_call.is_some()),
            );
        }
        ctx.op_range(
            routine.id,
            block.id,
            Some(op_index),
            start,
            emitter.position(),
            false,
        );
    }
    redirected
}

fn record_routine_end(ctx: &mut MirEmitContext<'_>, routine: &MirRoutine, range_start: u16, end: u16) {
    ctx.summary.routine_ranges.push(RoutineRange {
        name: routine.name.clone(),
        start: range_start,
        end,
    });
    ctx.summary.source_ranges.push(CodegenSourceRange {
        kind: CodegenSourceRangeKind::Routine,
        name: Some(routine.name.clone()),
        source_span: SYNTHETIC_SPAN,
        start: range_start,
        end,
    });
    if let Some(summary) = effect_summary(&routine.effects) {
        ctx.summary.routine_effects.push(CodegenRoutineEffect {
            routine: routine.name.clone(),
            summary,
        });
    }
}

pub(super) fn is_tail_call(routine: &MirRoutine, block: &MirBlock) -> bool {
    block.ops.last().is_some_and(is_tail_call_op) && block_exits_via_return(routine, block)
}

fn block_exits_via_return(routine: &MirRoutine, block: &MirBlock) -> bool {
    match &block.terminator {
        MirTerminator::Return | MirTerminator::Exit => true,
        MirTerminator::Jump(edge) => edge_is_pure_return(routine, edge),
        _ => false,
    }
}

fn edge_is_pure_return(routine: &MirRoutine, edge: &MirEdge) -> bool {
    edge.args.is_empty() && block_is_pure_return(routine, edge.target)
}

fn block_is_pure_return(routine: &MirRoutine, target: MirBlockId) -> bool {
    routine
        .blocks
        .iter()
        .find(|block| block.id == target)
        .is_some_and(|block| {
            block.params.is_empty()
                && block.ops.is_empty()
                && matches!(
                    block.terminator,
                    MirTerminator::Return | MirTerminator::Exit
                )
        })
}

fn emit_jump_or_return(
    ctx: &mut MirEmitContext<'_>,
    routine: &MirRoutine,
    block: MirBlockId,
    edge: &MirEdge,
    emitter: &mut TrackedEmitter,
) {
    if edge_is_pure_return(routine, edge) {
        emitter.emit_rts();
    } else {
        if let Some(label) = ctx.layout.branches.as_ref()
            .and_then(|plan| plan.label((routine.id, block), edge.target))
        {
            bind_label(ctx, emitter, routine.id, Some(block), label);
        }
        emitter.emit_jmp_label(
            ctx.layout.block_label(routine.id, edge.target),
            SYNTHETIC_SPAN,
        );
    }
}

fn mir_routine_signature(routine: &MirRoutine) -> CodegenRoutineSignature {
    CodegenRoutineSignature {
        inline_parameter_capture: matches!(
            routine.blocks.first().and_then(|block| block.ops.first()),
            Some(MirOp::SArgsCapture { generated: Some(_), .. })
        ),
        name: routine.name.clone(),
        // Final output supplies source callable facts by stable routine ID.
        // A generated/MIR-only routine has no inferred source return type.
        kind: "UNKNOWN".to_string(),
        params: routine
            .frame
            .params
            .iter()
            .map(|param| CodegenRoutineParam {
                name: param
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("p{}", param.id.0)),
                type_name: param
                    .scalar_width
                    .map(mir_width_trace_name)
                    .unwrap_or("STORAGE")
                    .to_string(),
                width: param
                    .scalar_width
                    .map(mir_width_bytes)
                    .unwrap_or(param.storage_size),
            })
            .collect(),
        return_type: None,
        return_width: None,
    }
}

fn mir_width_trace_name(width: MirWidth) -> &'static str {
    match width {
        MirWidth::Byte => "BYTE",
        MirWidth::Word => "WORD",
    }
}

fn mir_width_bytes(width: MirWidth) -> u16 {
    match width {
        MirWidth::Byte => 1,
        MirWidth::Word => 2,
    }
}

fn bind_label(
    ctx: &mut MirEmitContext<'_>,
    emitter: &mut TrackedEmitter,
    routine: RoutineId,
    block: Option<MirBlockId>,
    label: String,
) {
    if let Err(diagnostic) = emitter.bind_label(label, SYNTHETIC_SPAN) {
        ctx.diagnostics.push(MirDiagnostic {
            routine: Some(format!("r{}", routine.0)),
            block: block.map(|block| format!("b{}", block.0)),
            message: diagnostic.message,
        });
    }
}

fn emit_op(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: &MirOp,
    emitter: &mut TrackedEmitter,
) {
    match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value,
            width: MirWidth::Byte,
        } => emitter.emit_lda_imm((*value & 0x00FF) as u8),
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value,
            width: MirWidth::Byte,
        } => emitter.emit_ldx_imm((*value & 0x00FF) as u8),
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::Y),
            value,
            width: MirWidth::Byte,
        } => emitter.emit_ldy_imm((*value & 0x00FF) as u8),
        MirOp::LeaAddr {
            dst,
            target,
            width: MirWidth::Word,
        } => {
            let Some(address) = ctx
                .layout
                .direct_mem(routine, target)
                .map(resolved_mem_absolute)
            else {
                unsupported(ctx, routine, block, "lea target is not emit-ready");
                return;
            };
            emit_address_to_def(ctx, routine, block, dst, address, emitter);
        }
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(src),
            width: MirWidth::Byte,
        } => match ctx.layout.direct_mem(routine, src) {
            Some(mem) => emit_lda_mem(mem, emitter),
            None => unsupported(ctx, routine, block, "load source is not emit-ready"),
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(src),
            width: MirWidth::Byte,
        } => match ctx.layout.direct_mem(routine, src) {
            Some(mem) => emit_ldx_mem(mem, emitter),
            None => unsupported(ctx, routine, block, "load source is not emit-ready"),
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(src),
            width: MirWidth::Byte,
        } => match ctx.layout.direct_mem(routine, src) {
            Some(mem) => emit_ldy_mem(mem, emitter),
            None => unsupported(ctx, routine, block, "load source is not emit-ready"),
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::AbsoluteIndexedY { base },
            width: MirWidth::Byte,
        } => match ctx.layout.direct_mem(routine, base) {
            Some(mem) => emitter.emit_ldx_abs_y(resolved_mem_absolute(mem)),
            None => unsupported(ctx, routine, block, "LDX indexed source is not emit-ready"),
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::AbsoluteIndexedX { base },
            width: MirWidth::Byte,
        } => match ctx.layout.direct_mem(routine, base) {
            Some(mem) => emitter.emit_ldy_abs_x(AbsoluteX::from_absolute(resolved_mem_absolute(mem))),
            None => unsupported(ctx, routine, block, "LDY indexed source is not emit-ready"),
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } => match ctx.layout.indexed_addr(routine, src) {
            Some(mem) => emit_lda_indexed(mem, emitter),
            None => unsupported(ctx, routine, block, "indexed load source is not emit-ready"),
        },
        MirOp::Store {
            dst: MirAddr::Direct(dst),
            src,
            width: MirWidth::Byte,
        } => {
            let Some(mem) = ctx.layout.direct_mem(routine, dst) else {
                unsupported(ctx, routine, block, "store destination is not emit-ready");
                return;
            };
            if matches!(src, MirValue::Def(MirDef::Reg(MirReg::X))) {
                emit_stx_mem(mem, emitter);
                return;
            }
            if matches!(src, MirValue::Def(MirDef::Reg(MirReg::Y))) {
                emit_sty_mem(mem, emitter);
                return;
            }
            if !emit_value_to_a(ctx, routine, block, src, emitter) {
                unsupported(ctx, routine, block, "store source is not emit-ready");
                return;
            }
            emit_sta_mem(mem, emitter);
        }
        MirOp::Store {
            dst,
            src,
            width: MirWidth::Byte,
        } => {
            let Some(mem) = ctx.layout.indexed_addr(routine, dst) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indexed store destination is not emit-ready",
                );
                return;
            };
            if !emit_value_to_a(ctx, routine, block, src, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indexed store source is not emit-ready",
                );
                return;
            }
            emit_sta_indexed(mem, emitter);
        }
        MirOp::UpdateMem {
            op,
            mem,
            width: MirWidth::Byte,
        } => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => emit_update_mem(*op, mem, emitter),
            None => unsupported(
                ctx,
                routine,
                block,
                "memory update target is not emit-ready",
            ),
        },
        MirOp::UpdateReg { op, reg } => match (op, reg) {
            (MirUpdateOp::Inc, MirReg::X) => emitter.emit_inx(),
            (MirUpdateOp::Dec, MirReg::X) => emitter.emit_dex(),
            (MirUpdateOp::Inc, MirReg::Y) => emitter.emit_iny(),
            (MirUpdateOp::Dec, MirReg::Y) => emitter.emit_dey(),
            _ => unsupported(ctx, routine, block, "register update requires INC/DEC on X or Y"),
        },
        MirOp::UpdateIndexedMem { op, base } => match ctx.layout.direct_mem(routine, base) {
            Some(ResolvedMem::Absolute(address)) => match op {
                MirUpdateOp::Inc => emitter.emit_inc_absolute_x(AbsoluteX::new(address)),
                MirUpdateOp::Dec => emitter.emit_dec_absolute_x(AbsoluteX::new(address)),
                _ => unsupported(ctx, routine, block, "indexed update requires INC/DEC"),
            },
            Some(ResolvedMem::OutputRelative(address)) => {
                let address = AbsoluteX::from_absolute(Absolute::output_relative(address));
                match op {
                    MirUpdateOp::Inc => emitter.emit_inc_absolute_x(address),
                    MirUpdateOp::Dec => emitter.emit_dec_absolute_x(address),
                    _ => unsupported(ctx, routine, block, "indexed update requires INC/DEC"),
                }
            }
            _ => unsupported(
                ctx,
                routine,
                block,
                "indexed memory update target is not emit-ready",
            ),
        },
        MirOp::UpdateMem {
            op: MirUpdateOp::Inc,
            mem,
            width: MirWidth::Word,
        } => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => emit_word_inc_mem(ctx, routine, block, mem, emitter),
            None => unsupported(
                ctx,
                routine,
                block,
                "word memory update target is not emit-ready",
            ),
        },
        MirOp::UpdateMem {
            op: MirUpdateOp::Dec,
            mem,
            width: MirWidth::Word,
        } => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => emit_word_dec_mem(ctx, routine, block, mem, emitter),
            None => unsupported(
                ctx,
                routine,
                block,
                "word memory update target is not emit-ready",
            ),
        },
        MirOp::AddByteToWordMem { mem, value, low } => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => {
                emit_byte_to_word_mem(ctx, routine, block, MirBinaryOp::Add, mem, *low, value, emitter)
            }
            None => unsupported(
                ctx,
                routine,
                block,
                "add-byte word target is not emit-ready",
            ),
        },
        MirOp::SubByteFromWordMem { mem, value } => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => {
                emit_byte_to_word_mem(ctx, routine, block, MirBinaryOp::Sub, mem, super::MirWordLowInput::Memory, value, emitter)
            }
            None => unsupported(
                ctx,
                routine,
                block,
                "sub-byte word target is not emit-ready",
            ),
        },
        MirOp::OffsetPointerByIndirectByte {
            op,
            dst,
            source,
            offset,
        } => {
            let Some(dst) = ctx.layout.direct_mem(routine, dst) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "pointer indirect-byte offset destination is not emit-ready",
                );
                return;
            };
            let Some(source_slot) = resolve_pointer_consumer_slot(ctx, routine, source) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "pointer indirect-byte offset source is not placed",
                );
                return;
            };
            if source.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "pointer indirect-byte offset cannot preserve an index in Y",
                );
                return;
            }
            emit_offset_pointer_by_indirect_byte(*op, dst, source_slot, *offset, emitter);
        }
        MirOp::OffsetPointerByIndirectBytePlusOne { dst, source, offset } => {
            if let (MirMem::FixedZeroPage(dst), MirPointerPair::Fixed { lo }) = (dst, source.pointer_pair())
                && super::analysis::pointer_byte_plus_one::valid_pairs(*dst,*source,*offset) {
                emit_pointer_byte_plus_one(ctx,routine,block,dst.0,lo.0,*offset as u8,emitter);
            } else {
                unsupported(ctx,routine,block,"pointer byte plus one operands are not emit-ready");
            }
        }
        MirOp::CopyIndirectWord {
            source,
            destination,
            source_offset,
            destination_offset,
        } => {
            let Some(source_slot) = resolve_pointer_consumer_slot(ctx, routine, source) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect word-copy source is not placed",
                );
                return;
            };
            let Some(destination_slot) = resolve_pointer_consumer_slot(ctx, routine, destination)
            else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect word-copy destination is not placed",
                );
                return;
            };
            if source.uses_paged_y()
                || destination.preserves_index_in_y()
                || !emit_copy_indirect_word(
                    ctx,
                    *source,
                    source_slot,
                    destination_slot,
                    *source_offset,
                    *destination_offset,
                    emitter,
                )
            {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect word-copy addressing state is not emit-ready",
                );
            }
        }
        MirOp::CopyDirectWordToIndirect {
            source,
            destination,
            destination_offset,
        } => {
            let Some(source) = ctx.layout.direct_mem(routine, source) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "direct-to-indirect word-copy source is not emit-ready",
                );
                return;
            };
            let Some(destination_slot) = resolve_pointer_consumer_slot(ctx, routine, destination)
            else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "direct-to-indirect word-copy destination is not placed",
                );
                return;
            };
            if destination.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "direct-to-indirect word-copy cannot preserve an index in Y",
                );
                return;
            }
            emit_copy_direct_word_to_indirect(
                source,
                destination_slot,
                *destination_offset,
                emitter,
            );
        }
        MirOp::CopyIndirectBytesToFixedZp {
            source,
            source_offset,
            destinations,
        } => {
            let Some(source_slot) = resolve_pointer_consumer_slot(ctx, routine, source) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect-to-fixed-ZP byte-copy source is not placed",
                );
                return;
            };
            if source.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect-to-fixed-ZP byte-copy cannot preserve an index in Y",
                );
                return;
            }
            emit_copy_indirect_bytes_to_fixed_zp(
                source_slot,
                *source_offset,
                destinations,
                emitter,
            );
        }
        MirOp::AbsoluteWordSubToIndirect {
            source,
            rhs,
            destination,
            destination_offset,
        } => {
            let Some(source) = ctx.layout.direct_mem(routine, source) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "absolute word subtraction source is not emit-ready",
                );
                return;
            };
            let Some(rhs) = ctx.layout.direct_mem(routine, rhs) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "absolute word subtraction RHS is not emit-ready",
                );
                return;
            };
            let Some(destination_slot) = resolve_pointer_consumer_slot(ctx, routine, destination)
            else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "absolute word subtraction destination is not placed",
                );
                return;
            };
            if destination.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "absolute word subtraction cannot preserve an index in Y",
                );
                return;
            }
            emit_absolute_word_sub_to_indirect(
                source,
                rhs,
                destination_slot,
                *destination_offset,
                emitter,
            );
        }
        MirOp::MaterializeAddress { consumer, value } => {
            if consumer.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "plain address materialization cannot preserve an index in Y",
                );
                return;
            }
            let Some(pointer_slot) = resolve_pointer_consumer_slot(ctx, routine, consumer) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "materialize address consumer is not placed",
                );
                return;
            };
            let Some((lo, hi)) = split_value_as_word(ctx, value) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "materialize address value is not emit-ready",
                );
                return;
            };
            if !emit_value_to_a(ctx, routine, block, &lo, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "materialize address low byte is not emit-ready",
                );
                return;
            }
            emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
            if !emit_value_to_a(ctx, routine, block, &hi, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "materialize address high byte is not emit-ready",
                );
                return;
            }
            emit_sta_mem(
                ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
                emitter,
            );
        }
        MirOp::MaterializeIndexedAddress {
            consumer,
            base,
            index,
            scale,
        } => {
            let Some(pointer_slot) = resolve_pointer_consumer_slot(ctx, routine, consumer) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indexed address consumer is not placed",
                );
                return;
            };
            let Some((base_lo, base_hi)) = split_value_as_word(ctx, base) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indexed address base is not emit-ready",
                );
                return;
            };
            if *scale == 3 {
                if !emit_byte_triple_plus_base_to_pointer(
                    ctx, routine, block, index, &base_lo, &base_hi, pointer_slot, emitter,
                ) {
                    unsupported(ctx, routine, block, "scale-three address is not emit-ready");
                }
                return;
            }
            if !matches!(*scale, 1 | 2) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "only byte and word indexed address materialization is supported",
                );
                return;
            }
            if consumer.uses_paged_y() {
                if *scale != 1
                    || !emit_paged_y_index_plus_base_to_pointer(
                        ctx,
                        routine,
                        block,
                        index,
                        &base_lo,
                        &base_hi,
                        pointer_slot,
                        emitter,
                    )
                {
                    unsupported(
                        ctx,
                        routine,
                        block,
                        "paged-Y byte address is not emit-ready",
                    );
                }
                return;
            }
            if consumer.uses_scaled_y() {
                if *scale != 2
                    || !emit_scaled_y_index_plus_base_to_pointer(
                        ctx,
                        routine,
                        block,
                        index,
                        &base_lo,
                        &base_hi,
                        pointer_slot,
                        emitter,
                    )
                {
                    unsupported(
                        ctx,
                        routine,
                        block,
                        "scaled-Y word address is not emit-ready",
                    );
                }
                return;
            }
            if emit_scaled_index_plus_base_to_pointer(
                ctx,
                routine,
                block,
                index,
                *scale,
                &base_lo,
                &base_hi,
                pointer_slot,
                emitter,
            ) {
                return;
            }
            if !emit_scaled_index_to_scratch(ctx, routine, block, index, *scale, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indexed address index is not emit-ready",
                );
                return;
            }
            emitter.emit_clc();
            emit_lda_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_LO), emitter);
            if !emit_adc_value_to_a(ctx, routine, block, &base_lo, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indexed address low base is not emit-ready",
                );
                return;
            }
            emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
            emit_lda_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_HI), emitter);
            if !emit_adc_value_to_a(ctx, routine, block, &base_hi, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indexed address high base is not emit-ready",
                );
                return;
            }
            emit_sta_mem(
                ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
                emitter,
            );
        }
        MirOp::AdvanceAddress {
            consumer,
            index,
            scale,
        } => {
            if consumer.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "address advance cannot preserve an index in Y",
                );
                return;
            }
            let Some(pointer_slot) = resolve_pointer_consumer_slot(ctx, routine, consumer) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "address advance consumer is not placed",
                );
                return;
            };
            if emit_scaled_index_advance_pointer(
                ctx,
                routine,
                block,
                index,
                *scale,
                pointer_slot,
                emitter,
            ) {
                return;
            }
            if !emit_scaled_index_to_scratch(ctx, routine, block, index, *scale, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "address advance index is not emit-ready",
                );
                return;
            }

            emitter.emit_clc();
            emit_lda_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
            emitter.emit_adc_zero_page(ZeroPage::new(ADDRESS_INDEX_SCRATCH_LO));
            emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
            emit_lda_mem(
                ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
                emitter,
            );
            emitter.emit_adc_zero_page(ZeroPage::new(ADDRESS_INDEX_SCRATCH_HI));
            emit_sta_mem(
                ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
                emitter,
            );
        }
        MirOp::LoadIndirect {
            consumer,
            dst: MirDef::Reg(MirReg::A),
            offset,
        } => {
            let Some(pointer_slot) = resolve_pointer_consumer_slot(ctx, routine, consumer) else {
                unsupported(ctx, routine, block, "indirect load consumer is not placed");
                return;
            };
            if !emit_lda_indirect(ctx, *consumer, pointer_slot, *offset, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect load lost its retained Y-index state",
                );
            }
        }
        MirOp::LoadIndirect {
            dst: _,
            consumer: _,
            offset: _,
        } => {
            unsupported(
                ctx,
                routine,
                block,
                "load destination must be A for indirect load",
            );
        }
        MirOp::StoreIndirect {
            consumer,
            src,
            offset,
        } => {
            let Some(pointer_slot) = resolve_pointer_consumer_slot(ctx, routine, consumer) else {
                unsupported(ctx, routine, block, "indirect store consumer is not placed");
                return;
            };
            if !emit_value_to_a(ctx, routine, block, src, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect store source is not emit-ready",
                );
                return;
            }
            if !emit_sta_indirect(ctx, *consumer, pointer_slot, *offset, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect store lost its retained Y-index state",
                );
            }
        }
        MirOp::IndirectByteCompound {
            op,
            target,
            source,
            offset,
        } => {
            if target.preserves_index_in_y() || source.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect compound cannot preserve an index in Y",
                );
                return;
            }
            let Some(target_slot) = resolve_pointer_consumer_slot(ctx, routine, target) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect compound target is not placed",
                );
                return;
            };
            let Some(source_slot) = resolve_pointer_consumer_slot(ctx, routine, source) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect compound source is not placed",
                );
                return;
            };
            emit_indirect_byte_compound(*op, target_slot, source_slot, *offset, emitter);
        }
        MirOp::IndirectWordCompound {
            op,
            target,
            source,
            offset,
        } => {
            if target.preserves_index_in_y() || source.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect word compound cannot preserve an index in Y",
                );
                return;
            }
            let Some(target_slot) = resolve_pointer_consumer_slot(ctx, routine, target) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect word compound target is not placed",
                );
                return;
            };
            let Some(source_slot) = resolve_pointer_consumer_slot(ctx, routine, source) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect word compound source is not placed",
                );
                return;
            };
            emit_indirect_word_compound(*op, target_slot, source_slot, *offset, emitter);
        }
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } => {
            if !emit_value_to_a(ctx, routine, block, src, emitter) {
                unsupported(ctx, routine, block, "move source is not emit-ready");
            }
        }
        MirOp::Move {
            dst: MirDef::Reg(MirReg::X),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => emitter.emit_tax(),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => emitter.emit_tay(),
        MirOp::Move {
            dst: MirDef::Reg(reg @ (MirReg::X | MirReg::Y)),
            src,
            width: MirWidth::Byte,
        } if const_u8(src).is_some() => {
            let value = const_u8(src).expect("checked byte constant");
            match reg {
                MirReg::X => emitter.emit_ldx_imm(value),
                MirReg::Y => emitter.emit_ldy_imm(value),
                MirReg::A => unreachable!("A is handled above"),
            }
        }
        MirOp::Move {
            dst: MirDef::Reg(reg @ (MirReg::X | MirReg::Y)),
            src: MirValue::StorageAddrByte { mem, byte },
            width: MirWidth::Byte,
        } if *byte <= 1 => {
            let Some(address) = ctx
                .layout
                .direct_mem(routine, mem)
                .map(resolved_mem_absolute)
            else {
                unsupported(ctx, routine, block, "storage address value is not placed");
                return;
            };
            match reg {
                MirReg::X => {
                    emitter.emit_ldx_immediate(Immediate::from_absolute(address), u16::from(*byte))
                }
                MirReg::Y => {
                    emitter.emit_ldy_immediate(Immediate::from_absolute(address), u16::from(*byte))
                }
                MirReg::A => unreachable!("A is handled above"),
            }
        }
        MirOp::Move {
            dst: MirDef::Reg(reg @ (MirReg::X | MirReg::Y)),
            src: MirValue::RoutineAddrByte { id, byte },
            width: MirWidth::Byte,
        } if *byte <= 1 => {
            match reg {
                MirReg::X => emitter.emit_u8(opcode::LDX_IMM),
                MirReg::Y => emitter.emit_u8(opcode::LDY_IMM),
                MirReg::A => unreachable!("A is handled above"),
            }
            emit_routine_address_byte(ctx, *id, *byte, emitter);
        }
        MirOp::Unary {
            op: MirUnaryOp::SignMask,
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } => {
            if !emit_value_to_a(ctx, routine, block, src, emitter) {
                unsupported(ctx, routine, block, "sign-mask source is not emit-ready");
                return;
            }
            // Ordinary MIR arithmetic runs with decimal mode clear.
            emitter.emit_asl_a();
            emitter.emit_lda_imm(0);
            emitter.emit_sbc_imm(0);
            emitter.emit_eor_imm(0xFF);
        }
        MirOp::Unary {
            op: MirUnaryOp::Neg,
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } => {
            if !emit_value_to_a(ctx, routine, block, src, emitter) {
                unsupported(ctx, routine, block, "unary neg source is not emit-ready");
                return;
            }
            emitter.emit_eor_imm(0xFF);
            emitter.emit_clc();
            emitter.emit_adc_imm(0x01);
        }
        MirOp::Unary {
            op: MirUnaryOp::BitNot,
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } => {
            if !emit_value_to_a(ctx, routine, block, src, emitter) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "unary bit-not source is not emit-ready",
                );
                return;
            }
            emitter.emit_eor_imm(0xFF);
        }
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left,
            right,
            width: MirWidth::Byte,
            carry_in,
            ..
        } => {
            if !emit_value_to_a(ctx, routine, block, left, emitter) {
                unsupported(ctx, routine, block, "binary left source is not emit-ready");
                return;
            }
            emit_carry(*carry_in, *op, emitter);
            if let Some(right) = const_u8(right) {
                emit_binary_imm(ctx, routine, block, *op, right, *carry_in, emitter);
            } else if let (MirBinaryOp::Or, MirValue::RoutineAddrByte { id, byte }) = (op, right)
                && *byte <= 1
            {
                // Word zero tests OR the two lanes. Both must relocate
                // with the routine, including when its low byte is zero.
                emitter.emit_u8(opcode::ORA_IMM);
                emit_routine_address_byte(ctx, *id, *byte, emitter);
            } else if let MirValue::PointerCell(mem) = right {
                match ctx.layout.direct_mem(routine, mem) {
                    Some(mem) => emit_binary_mem(ctx, routine, block, *op, mem, emitter),
                    None => unsupported(ctx, routine, block, "binary right source is not placed"),
                }
            } else {
                unsupported(ctx, routine, block, "binary right source is not emit-ready");
            }
        }
        MirOp::BinaryDirectIndexedByte {
            op,
            source,
            carry_in,
            ..
        } => {
            emit_carry(*carry_in, *op, emitter);
            match source {
                MirByteIndexedSource::Absolute { base, index } => {
                    let Some(source) = ctx.layout.direct_mem(routine, base) else {
                        unsupported(
                            ctx,
                            routine,
                            block,
                            "direct indexed binary source is not placed",
                        );
                        return;
                    };
                    emit_binary_direct_indexed_byte(
                        ctx, routine, block, *op, source, *index, emitter,
                    );
                }
                MirByteIndexedSource::FixedIndirectY { zp } => {
                    let operand = IndirectIndexedY::new(ZeroPage::new(zp.0));
                    match op {
                        MirBinaryOp::Add => emitter.emit_adc_indirect_indexed_y(operand),
                        MirBinaryOp::Sub => emitter.emit_sbc_indirect_indexed_y(operand),
                        MirBinaryOp::Or => emitter.emit_ora_indirect_indexed_y(operand),
                        MirBinaryOp::Xor => emitter.emit_eor_indirect_indexed_y(operand),
                        _ => unsupported(
                            ctx,
                            routine,
                            block,
                            "unsupported fixed indirect indexed byte operation",
                        ),
                    }
                }
            }
        }
        MirOp::Compare {
            dst,
            op,
            left,
            right,
            width: MirWidth::Byte,
            signed,
        } => {
            emit_compare(ctx, routine, block, dst, *op, left, right, *signed, emitter);
        }
        MirOp::CompareDirectIndexedBytes {
            dst: MirCondDest::Flags,
            left,
            right,
            index,
            signed: false,
            ..
        } => {
            let Some(left) = ctx.layout.direct_mem(routine, left) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "left direct indexed compare operand is not placed",
                );
                return;
            };
            let Some(right) = ctx.layout.direct_mem(routine, right) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "right direct indexed compare operand is not placed",
                );
                return;
            };
            emit_direct_indexed_byte_compare(left, right, *index, emitter);
        }
        MirOp::CompareIndirectBytes {
            dst: MirCondDest::Flags,
            left,
            right,
            offset,
            signed: false,
            ..
        } => {
            let live=left.uses_live_y() && right.uses_live_y() && *offset==0;
            if !live && (left.preserves_index_in_y() || right.preserves_index_in_y()) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect byte compare cannot preserve an index in Y",
                );
                return;
            }
            let Some(left_slot) = resolve_pointer_consumer_slot(ctx, routine, left) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "left indirect compare operand is not placed",
                );
                return;
            };
            let Some(right_slot) = resolve_pointer_consumer_slot(ctx, routine, right) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "right indirect compare operand is not placed",
                );
                return;
            };
            if live {
                emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(left_slot)));
                emitter.emit_cmp_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(right_slot)));
            } else {
                emit_indirect_byte_compare(left_slot, right_slot, *offset, emitter);
            }
        }
        MirOp::CompareIndirectWords {
            dst: MirCondDest::Flags,
            left,
            right,
            offset,
            signed: false,
            ..
        } => {
            if left.preserves_index_in_y() || right.preserves_index_in_y() {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect word compare cannot preserve an index in Y",
                );
                return;
            }
            let Some(left_slot) = resolve_pointer_consumer_slot(ctx, routine, left) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "left indirect word compare operand is not placed",
                );
                return;
            };
            let Some(right_slot) = resolve_pointer_consumer_slot(ctx, routine, right) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "right indirect word compare operand is not placed",
                );
                return;
            };
            emit_indirect_word_compare(left_slot, right_slot, *offset, emitter);
        }
        MirOp::PackedRealCompare { op } => {
            emit_packed_real_compare(ctx, routine, block, *op, emitter);
        }
        MirOp::PackedRealCopy {
            source,
            destination,
            source_offset,
            destination_offset,
            negate,
        } => emit_packed_real_copy(
            ctx,
            routine,
            block,
            source,
            destination,
            *source_offset,
            *destination_offset,
            *negate,
            emitter,
        ),
        MirOp::Call { target, .. } => emit_call(ctx, routine, block, target, emitter),
        MirOp::SArgsCapture { first_param, byte_count, generated, .. } => {
            // The descriptor copies a contiguous frame; validate actual layout too.
            let target_mem = MirMem::Param { id: *first_param, offset: 0 };
            let start = ctx.layout.direct_mem(routine, &target_mem).map(resolved_mem_address);
            let frame = ctx.mir.routines.iter().find(|r| r.id == routine).map(|r| &r.frame);
            let contiguous = frame.is_some_and(|frame| {
                let mut offset = 0u16;
                frame.params.iter().all(|slot| {
                    let MirStorageBase::Param(id) = slot.base else { return false; };
                    let actual = ctx.layout.direct_mem(routine, &MirMem::Param { id, offset: 0 }).map(resolved_mem_address);
                    let expected = start.and_then(|start| start.checked_add(offset));
                    offset = offset.saturating_add(slot.storage_size);
                    actual.is_some() && actual == expected
                }) && offset == *byte_count
            });
            if !contiguous || !(1..=256).contains(byte_count) {
                unsupported(ctx, routine, block, "SArgs capture frame is not contiguous");
                return;
            }
            if let Some(copy) = generated {
                sargs::inline(ctx, emitter, routine, block, *first_param, *byte_count, copy);
                return;
            }
            // Emit the helper and its descriptor atomically; this is never a tail call.
            let helper = MirOp::RuntimeHelper {
                factor: None,
                helper: super::ir::MirRuntimeHelper::SArgs,
                args: super::materialize::helper_args(&super::ir::MirRuntimeHelper::SArgs),
                result: None, additional_results: Vec::new(),
                effects: super::materialize::helper_effects(&super::ir::MirRuntimeHelper::SArgs),
            };
            emit_op(ctx, routine, block, &helper, emitter);
            let target = MirInlineAsmTarget::Memory(MirMem::Param { id: *first_param, offset: 0 });
            // Preserve the two byte relocations used by the original descriptor.
            for kind in [InlineAsmRelocationKind::Low8, InlineAsmRelocationKind::High8] {
                emit_inline_asm_relocation(ctx, routine, block, 0, kind, &target, 0, false, SYNTHETIC_SPAN, emitter);
            }
            emitter.emit_u8((byte_count - 1) as u8);
        }
        MirOp::RuntimeHelper { helper, .. } => {
            let Some(decl) = ctx
                .mir
                .runtime_helpers
                .iter()
                .find(|decl| decl.helper == *helper)
            else {
                unsupported(ctx, routine, block, "runtime helper target is not declared");
                return;
            };
            match &decl.target {
                MirRuntimeHelperTarget::KnownAbsolute(address) => emitter.emit_jsr_abs(*address),
                MirRuntimeHelperTarget::Routine(target) => {
                    emitter.emit_jsr_label(ctx.layout.routine_label(*target), SYNTHETIC_SPAN)
                }
                MirRuntimeHelperTarget::Deferred => {
                    unsupported(ctx, routine, block, "runtime helper target is deferred")
                }
            }
        }
        MirOp::ReadVolatileByte { source } => match ctx.layout.direct_mem(routine, source) {
            Some(mem) => {
                emitter.compiler_barrier();
                emit_lda_mem(mem, emitter);
                emitter.compiler_barrier();
            }
            None => unsupported(ctx, routine, block, "volatile read source is not emit-ready"),
        },
        MirOp::WriteVolatileByte { destination, source } => match ctx.layout.direct_mem(routine, destination) {
            Some(mem) => {
                emitter.compiler_barrier();
                match source {
                    MirReg::A => emit_sta_mem(mem, emitter),
                    MirReg::X => emit_stx_mem(mem, emitter),
                    MirReg::Y => emit_sty_mem(mem, emitter),
                }
                emitter.compiler_barrier();
            }
            None => unsupported(ctx, routine, block, "volatile write destination is not emit-ready"),
        },
        MirOp::Barrier { .. } => emitter.compiler_barrier(),
        MirOp::MachineBlock { id, .. } => {
            let Some(machine_block) = ctx.mir.machine_blocks.iter().find(|item| item.id == *id)
            else {
                unsupported(ctx, routine, block, "machine block payload is missing");
                return;
            };
            let address = current_address(ctx, emitter);
            for item in &machine_block.items {
                emit_machine_item(ctx, routine, block, address, item, emitter);
            }
            let end = current_address(ctx, emitter);
            if ctx.record_machine_blocks {
                ctx.summary.physical_memory.record_machine_block(routine, *id, address..end);
            }
            ctx.summary
                .machine_blocks
                .push(CodegenMachineBlockAnalysis {
                    routine: ctx
                        .mir
                        .routines
                        .iter()
                        .find(|candidate| candidate.id == routine)
                        .map(|routine| routine.name.clone()),
                    source_span: machine_block.source_span.unwrap_or(SYNTHETIC_SPAN),
                    address,
                    trusted: true,
                    summary: format!("{} structured item(s)", machine_block.items.len()),
                });
            ctx.summary.source_ranges.push(CodegenSourceRange {
                kind: if machine_block.items.iter().any(|item| {
                    matches!(item, MirMachineItem::StringLiteral(_) | MirMachineItem::CharLiteral(_))
                }) {
                    CodegenSourceRangeKind::MachineData
                } else {
                    CodegenSourceRangeKind::MachineBlock
                },
                name: Some(format!("m{}", id.0)),
                source_span: machine_block.source_span.unwrap_or(SYNTHETIC_SPAN),
                start: address,
                end,
            });
        }
        _ => unsupported(
            ctx,
            routine,
            block,
            "op is not supported by MIR6502 emission",
        ),
    }
}

fn emit_machine_item(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    machine_origin: u16,
    item: &MirMachineItem,
    emitter: &mut TrackedEmitter,
) {
    match item {
        MirMachineItem::Byte(value) => emitter.emit_u8(*value),
        MirMachineItem::Word(value) => emitter.emit_u16_le(*value),
        MirMachineItem::StringLiteral(value) => {
            emit_machine_string_literal(ctx, routine, block, value, emitter);
        }
        MirMachineItem::CharLiteral(value) => {
            emit_machine_char_literal(ctx, routine, block, *value, emitter);
        }
        MirMachineItem::Name(name) => {
            emit_machine_name(ctx, routine, block, name, None, 0, name, emitter);
        }
        MirMachineItem::AddressExpr {
            selector,
            atom,
            offset,
            text,
            ..
        } => {
            emit_machine_address_expr(ctx, routine, block, *selector, atom, *offset, text, emitter)
        }
        MirMachineItem::AddressByte { high, name } => {
            match ctx.layout.machine_symbol(routine, name) {
                Some(MirMachineSymbol::Absolute(address)) => {
                    let byte = if *high {
                        (address >> 8) as u8
                    } else {
                        (address & 0x00FF) as u8
                    };
                    emitter.emit_u8(byte);
                }
                Some(MirMachineSymbol::OutputRelative(address)) => {
                    let kind = if *high {
                        CodegenRelocationKind::High8
                    } else {
                        CodegenRelocationKind::Low8
                    };
                    let _ = emitter.emit_output_relative(address, 0, kind);
                }
                Some(MirMachineSymbol::Label(label)) => {
                    if *high {
                        emitter.emit_u8_label_high(label, SYNTHETIC_SPAN);
                    } else {
                        emitter.emit_u8_label_low(label, SYNTHETIC_SPAN);
                    }
                }
                None => unsupported(
                    ctx,
                    routine,
                    block,
                    &format!("machine block reference `{name}` is not emit-ready"),
                ),
            }
        }
        MirMachineItem::Relocation {
            kind,
            target,
            addend,
            requires_zero_page,
            span,
            ..
        } => emit_inline_asm_relocation(
            ctx,
            routine,
            block,
            machine_origin,
            *kind,
            target,
            *addend,
            *requires_zero_page,
            *span,
            emitter,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_inline_asm_relocation(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    machine_origin: u16,
    kind: InlineAsmRelocationKind,
    target: &MirInlineAsmTarget,
    addend: i32,
    requires_zero_page: bool,
    span: Span,
    emitter: &mut TrackedEmitter,
) {
    let resolved = match target {
        MirInlineAsmTarget::Memory(mem) => {
            let Some(address) = ctx.layout.inline_asm_memory_address(ctx.mir, routine, mem) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "inline assembler storage is not emit-ready",
                );
                return;
            };
            Some(address)
        }
        MirInlineAsmTarget::Absolute(address) => Some(Absolute::new(*address)),
        MirInlineAsmTarget::InlineOffset(offset) => Some(Absolute::output_relative(
            machine_origin.wrapping_add(*offset),
        )),
        MirInlineAsmTarget::Routine(id) => {
            let label = ctx.layout.routine_label(*id);
            if requires_zero_page {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "inline assembler routine address cannot use zero-page encoding",
                );
                return;
            }
            match kind {
                InlineAsmRelocationKind::Absolute16 => {
                    emitter.emit_u16_label_offset(label, addend, span)
                }
                InlineAsmRelocationKind::Byte8 => {
                    unsupported(
                        ctx,
                        routine,
                        block,
                        "inline assembler one-byte constant cannot be a relocatable routine",
                    );
                }
                InlineAsmRelocationKind::Low8 => {
                    emitter.emit_u8_label_low_offset(label, addend, span)
                }
                InlineAsmRelocationKind::High8 => {
                    emitter.emit_u8_label_high_offset(label, addend, span)
                }
            }
            return;
        }
    };
    let Some(value) = resolved.and_then(|value| {
        let value = i32::from(value.address()).checked_add(addend)?;
        u16::try_from(value).ok()
    }) else {
        unsupported(
            ctx,
            routine,
            block,
            "inline assembler relocation is outside the 16-bit address space",
        );
        return;
    };
    if requires_zero_page && value > 0xff {
        unsupported(
            ctx,
            routine,
            block,
            &format!(
                "inline assembler `.z`/indirect operand resolved to non-zero-page address ${value:04X}"
            ),
        );
        return;
    }
    if kind == InlineAsmRelocationKind::Byte8 && value > 0xff {
        unsupported(
            ctx,
            routine,
            block,
            &format!("inline assembler immediate constant `{value}` does not fit in one byte"),
        );
        return;
    }
    let resolved = resolved.expect("resolved inline assembly relocation target");
    if resolved.is_output_relative() {
        let kind = match kind {
            InlineAsmRelocationKind::Absolute16 => CodegenRelocationKind::Word16,
            InlineAsmRelocationKind::Byte8 => CodegenRelocationKind::Address8,
            InlineAsmRelocationKind::Low8 => CodegenRelocationKind::Low8,
            InlineAsmRelocationKind::High8 => CodegenRelocationKind::High8,
        };
        let _ = emitter.emit_output_relative(resolved.address(), addend, kind);
    } else {
        match kind {
            InlineAsmRelocationKind::Absolute16 => emitter.emit_u16_le(value),
            InlineAsmRelocationKind::Byte8 | InlineAsmRelocationKind::Low8 => {
                emitter.emit_u8(value as u8)
            }
            InlineAsmRelocationKind::High8 => emitter.emit_u8((value >> 8) as u8),
        }
    }
}

fn emit_machine_string_literal(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    text: &str,
    emitter: &mut TrackedEmitter,
) {
    let literal_address = current_address(ctx, emitter);
    let char_count = text.chars().count();
    let Ok(length) = u8::try_from(char_count) else {
        unsupported(
            ctx,
            routine,
            block,
            &format!(
                "machine block string literal length {char_count} exceeds ACTION! string byte limit"
            ),
        );
        return;
    };
    let mut bytes = Vec::with_capacity(usize::from(length) + 1);
    bytes.push(length);
    for ch in text.chars() {
        let Some(byte) = source_char_byte(ch) else {
            unsupported(
                ctx,
                routine,
                block,
                &format!("machine block string literal contains non-encodable character {ch:?}"),
            );
            return;
        };
        bytes.push(byte);
    }
    for byte in bytes {
        emitter.emit_u8(byte);
    }
    let _ = emitter.emit_output_relative(literal_address, 0, CodegenRelocationKind::Word16);
}

fn emit_machine_char_literal(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    value: char,
    emitter: &mut TrackedEmitter,
) {
    let Some(byte) = source_char_byte(value) else {
        unsupported(
            ctx,
            routine,
            block,
            &format!("machine block char literal {value:?} is not encodable"),
        );
        return;
    };
    emitter.emit_u8(byte);
    emitter.emit_u8(0x9A);
}

fn emit_machine_address_expr(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    selector: Option<MirMachineByteSelector>,
    atom: &MirMachineAtom,
    offset: i32,
    text: &str,
    emitter: &mut TrackedEmitter,
) {
    match atom {
        MirMachineAtom::Number(value) => {
            let value = apply_machine_offset(*value, offset);
            emit_machine_resolved_value(emitter, value, selector);
        }
        MirMachineAtom::Name(name) => {
            emit_machine_name(ctx, routine, block, name, selector, offset, text, emitter)
        }
        MirMachineAtom::Current => {
            emit_machine_output_relative_value(
                emitter,
                current_address(ctx, emitter),
                offset,
                selector,
            );
        }
    }
}

fn emit_machine_name(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    name: &str,
    selector: Option<MirMachineByteSelector>,
    offset: i32,
    text: &str,
    emitter: &mut TrackedEmitter,
) {
    if machine_text_uses_caret(text) {
        if let Some(address) = ctx.layout.machine_caret_symbol(name) {
            let address = apply_machine_offset(address, offset);
            emit_machine_resolved_value(emitter, address, selector);
        } else {
            unsupported(
                ctx,
                routine,
                block,
                &format!(
                    "machine block item `{text}` cannot be resolved to a compile-time pointer value"
                ),
            );
        }
        return;
    }
    match ctx.layout.machine_symbol(routine, name) {
        Some(MirMachineSymbol::Absolute(address)) => {
            let address = apply_machine_offset(address, offset);
            emit_machine_resolved_value(emitter, address, selector);
        }
        Some(MirMachineSymbol::OutputRelative(address)) => {
            emit_machine_output_relative_value(emitter, address, offset, selector);
        }
        Some(MirMachineSymbol::Label(label)) => {
            emit_machine_label_value(emitter, label, selector, offset);
        }
        None if text == name => unsupported(
            ctx,
            routine,
            block,
            &format!("machine block reference `{name}` is not emit-ready"),
        ),
        None => unsupported(
            ctx,
            routine,
            block,
            &format!("machine block item `{text}` cannot be resolved to a compile-time address"),
        ),
    }
}

fn machine_text_uses_caret(text: &str) -> bool {
    text.contains('^')
}

fn apply_machine_offset(base: u16, offset: i32) -> u16 {
    base.wrapping_add(offset as u16)
}

fn emit_machine_output_relative_value(
    emitter: &mut TrackedEmitter,
    address: u16,
    offset: i32,
    selector: Option<MirMachineByteSelector>,
) {
    let kind = match selector {
        Some(MirMachineByteSelector::Low) => CodegenRelocationKind::Low8,
        Some(MirMachineByteSelector::High) => CodegenRelocationKind::High8,
        None => CodegenRelocationKind::Word16,
    };
    let _ = emitter.emit_output_relative(address, offset, kind);
}

fn emit_machine_resolved_value(
    emitter: &mut TrackedEmitter,
    value: u16,
    selector: Option<MirMachineByteSelector>,
) {
    match selector {
        Some(MirMachineByteSelector::Low) => emitter.emit_u8((value & 0x00FF) as u8),
        Some(MirMachineByteSelector::High) => emitter.emit_u8((value >> 8) as u8),
        None if value <= 0x00FF => emitter.emit_u8(value as u8),
        None => emitter.emit_u16_le(value),
    }
}

fn emit_machine_label_value(
    emitter: &mut TrackedEmitter,
    label: String,
    selector: Option<MirMachineByteSelector>,
    offset: i32,
) {
    match selector {
        Some(MirMachineByteSelector::Low) => {
            emitter.emit_u8_label_low_offset(label, offset, SYNTHETIC_SPAN)
        }
        Some(MirMachineByteSelector::High) => {
            emitter.emit_u8_label_high_offset(label, offset, SYNTHETIC_SPAN)
        }
        None => emitter.emit_u16_label_offset(label, offset, SYNTHETIC_SPAN),
    }
}

fn effect_summary(effects: &MirEffects) -> Option<String> {
    let mut parts = Vec::new();
    if effects.clobbers.a {
        parts.push("clobbers A".to_string());
    }
    if effects.clobbers.x {
        parts.push("clobbers X".to_string());
    }
    if effects.clobbers.y {
        parts.push("clobbers Y".to_string());
    }
    if effects.clobbers.flags {
        parts.push("clobbers flags".to_string());
    }
    if effects.clobbers.sp {
        parts.push("clobbers SP".to_string());
    }
    if effects.may_call_os {
        parts.push("may call OS".to_string());
    }
    if effects.opaque {
        parts.push("opaque".to_string());
    }
    if effects.stack_depth_delta.is_some() {
        parts.push("changes stack depth".to_string());
    }
    match (&effects.memory_reads, &effects.memory_writes) {
        (super::ir::MirMemoryEffect::None, super::ir::MirMemoryEffect::None) => {}
        (reads, writes) => parts.push(format!(
            "memory reads {}; writes {}",
            memory_effect_summary(reads),
            memory_effect_summary(writes)
        )),
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

fn memory_effect_summary(effect: &super::ir::MirMemoryEffect) -> &'static str {
    match effect {
        super::ir::MirMemoryEffect::None => "none",
        super::ir::MirMemoryEffect::Regions(_) => "regions",
        super::ir::MirMemoryEffect::Unknown => "unknown",
        super::ir::MirMemoryEffect::All => "all",
    }
}

fn emit_call(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    target: &MirCallTarget,
    emitter: &mut TrackedEmitter,
) {
    match target {
        MirCallTarget::Routine(target) => {
            emitter.emit_jsr_label(ctx.layout.routine_label(*target), SYNTHETIC_SPAN);
        }
        MirCallTarget::Builtin {
            address: Some(address),
            ..
        }
        | MirCallTarget::Runtime {
            address: Some(address),
            ..
        } => emitter.emit_jsr_abs(*address),
        MirCallTarget::AtariFpp(service) => {
            emitter.emit_jsr_abs(service.address());
            // Compatible FPP implementations do not agree on the returned
            // decimal flag. Re-establish the compiler's binary-mode invariant
            // before any generated ADC/SBC can execute.
            emitter.emit_cld();
        }
        MirCallTarget::Builtin {
            name,
            address: None,
        } => unsupported(
            ctx,
            routine,
            block,
            &format!("builtin call target `{name}` is not modeled by MIR6502"),
        ),
        MirCallTarget::Runtime {
            name,
            address: None,
        } => unsupported(
            ctx,
            routine,
            block,
            &format!("runtime call target `{name}` is unresolved"),
        ),
        MirCallTarget::Indirect { target, width } => {
            if !matches!(width, MirWidth::Word) {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect call target must be word-width",
                );
                return;
            }
            let Some(address) = indirect_call_target_address(ctx, routine, target) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "indirect call target home is not emit-ready",
                );
                return;
            };
            emit_indirect_call(ctx, address, emitter);
        }
    }
}

fn is_tail_call_op(op: &MirOp) -> bool {
    matches!(
        op,
        MirOp::Call {
            target: MirCallTarget::Routine(_)
                | MirCallTarget::Builtin { .. }
                | MirCallTarget::Runtime {
                    address: Some(_),
                    ..
                },
            ..
        } | MirOp::RuntimeHelper { .. }
    )
}

fn emit_tail_call(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: &MirOp,
    emitter: &mut TrackedEmitter,
) -> bool {
    match op {
        MirOp::Call { target, .. } => emit_tail_call_target(ctx, routine, block, target, emitter),
        MirOp::RuntimeHelper { helper, .. } => {
            let Some(decl) = ctx
                .mir
                .runtime_helpers
                .iter()
                .find(|decl| decl.helper == *helper)
            else {
                unsupported(ctx, routine, block, "runtime helper target is not declared");
                return true;
            };
            match &decl.target {
                MirRuntimeHelperTarget::KnownAbsolute(address) => emitter.emit_jmp_abs(*address),
                MirRuntimeHelperTarget::Routine(target) => {
                    emitter.emit_jmp_label(ctx.layout.routine_label(*target), SYNTHETIC_SPAN)
                }
                MirRuntimeHelperTarget::Deferred => {
                    unsupported(ctx, routine, block, "runtime helper target is deferred")
                }
            }
            true
        }
        _ => false,
    }
}

fn emit_tail_call_target(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    target: &MirCallTarget,
    emitter: &mut TrackedEmitter,
) -> bool {
    match target {
        MirCallTarget::Routine(target) => {
            emitter.emit_jmp_label(ctx.layout.routine_label(*target), SYNTHETIC_SPAN);
            true
        }
        MirCallTarget::Builtin {
            address: Some(address),
            ..
        }
        | MirCallTarget::Runtime {
            address: Some(address),
            ..
        } => {
            emitter.emit_jmp_abs(*address);
            true
        }
        // FPP calls are currently excluded by `is_tail_call_op` because the
        // post-call CLD prevents a tail JMP. Keep the fallback semantically
        // complete if that selector is broadened later.
        MirCallTarget::AtariFpp(service) => {
            emitter.emit_jsr_abs(service.address());
            emitter.emit_cld();
            emitter.emit_rts();
            true
        }
        MirCallTarget::Builtin {
            name,
            address: None,
        } => {
            unsupported(
                ctx,
                routine,
                block,
                &format!("builtin call target `{name}` is not modeled by MIR6502"),
            );
            true
        }
        MirCallTarget::Runtime {
            name,
            address: None,
        } => {
            unsupported(
                ctx,
                routine,
                block,
                &format!("runtime call target `{name}` is unresolved"),
            );
            true
        }
        MirCallTarget::Indirect { .. } => false,
    }
}

fn emit_indirect_call(ctx: &mut MirEmitContext<'_>, address: u16, emitter: &mut TrackedEmitter) {
    let trampoline = format!("__mir6502_indirect_trampoline_{}", ctx.indirect_call_counter);
    let after = format!("__mir6502_indirect_after_{}", ctx.indirect_call_counter);
    ctx.indirect_call_counter = ctx.indirect_call_counter.saturating_add(1);
    // Let JSR push the return address without overwriting the argument in A.
    // The trampoline tail-jumps through the already captured pointer.
    emitter.emit_jsr_label(trampoline.clone(), SYNTHETIC_SPAN);
    emitter.emit_jmp_label(after.clone(), SYNTHETIC_SPAN);
    if let Err(diagnostic) = emitter.bind_label(trampoline, SYNTHETIC_SPAN) {
        ctx.diagnostics.push(MirDiagnostic { routine: None, block: None, message: diagnostic.message });
    }
    emitter.emit_jmp_indirect(address);
    if let Err(diagnostic) = emitter.bind_label(after, SYNTHETIC_SPAN) {
        ctx.diagnostics.push(MirDiagnostic {
            routine: None,
            block: None,
            message: diagnostic.message,
        });
    }
}

fn indirect_call_target_address(
    ctx: &MirEmitContext<'_>,
    routine: RoutineId,
    target: &MirValue,
) -> Option<u16> {
    match target {
        MirValue::Word { lo, .. } => indirect_call_target_byte_address(ctx, routine, lo),
        _ => None,
    }
}

fn indirect_call_target_byte_address(
    ctx: &MirEmitContext<'_>,
    routine: RoutineId,
    value: &MirValue,
) -> Option<u16> {
    let MirValue::PointerCell(mem) = value else {
        return None;
    };
    match ctx.layout.direct_mem(routine, mem)? {
        ResolvedMem::Absolute(address) | ResolvedMem::OutputRelative(address) => Some(address),
        ResolvedMem::ZeroPage(address) => Some(address as u16),
    }
}

fn emit_terminator(
    ctx: &mut MirEmitContext<'_>,
    routine: &MirRoutine,
    block: MirBlockId,
    next_block: Option<MirBlockId>,
    terminator: &MirTerminator,
    emitter: &mut TrackedEmitter,
) {
    let routine_id = routine.id;
    match terminator {
        MirTerminator::Return | MirTerminator::Exit => emitter.emit_rts(),
        MirTerminator::Jump(target) => {
            if let Some(plan) = &ctx.layout.branches {
                match plan.carry_opcode((routine_id, block), target, next_block) {
                    Ok(Some(opcode)) => {
                        let label = ctx.layout.block_label(routine_id, target.target);
                        emitter.emit_branch_label(opcode, label, SYNTHETIC_SPAN);
                        return;
                    }
                    Err(reason) => {
                        unsupported(ctx, routine_id, block, reason);
                        return;
                    }
                    Ok(None) => {}
                }
            }
            if Some(target.target) != next_block {
                emit_jump_or_return(ctx, routine, block, target, emitter);
            }
        }
        MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } => {
            // The control has already been relaxed. Frozen edges use their
            // original identity in every layout probe and the final pass.
            if let Some(plan) = &ctx.layout.branches {
                match plan.redirect((routine_id, block), cond, then_edge, else_edge, next_block) {
                    Ok(Some(redirect)) => {
                        emitter.emit_branch_label(redirect.opcode, redirect.label, SYNTHETIC_SPAN);
                        if let Some(target) = redirect.remaining {
                            let edge = if target == then_edge.target { then_edge } else { else_edge };
                            emit_jump_or_return(ctx, routine, block, edge, emitter);
                        }
                        return;
                    }
                    Err(reason) => {
                        unsupported(ctx, routine_id, block, reason);
                        return;
                    }
                    Ok(None) => {}
                }
            }
            ctx.measurements
                .branch_positions
                .insert((routine_id, block), emitter.position());
            if emit_direct_branch_if_in_range(
                ctx, routine, block, cond, then_edge, else_edge, next_block, emitter,
            ) {
                return;
            }
            let Some(opcode) = inverted_branch_opcode(cond) else {
                unsupported(ctx, routine_id, block, "branch condition is not emit-ready");
                return;
            };
            let else_jump_label = format!("__mir6502_branch_else_{}_{}", routine_id.0, block.0);
            emitter.emit_branch_label(opcode, else_jump_label.clone(), SYNTHETIC_SPAN);
            emit_jump_or_return(ctx, routine, block, then_edge, emitter);
            bind_label(ctx, emitter, routine_id, Some(block), else_jump_label);
            emit_jump_or_return(ctx, routine, block, else_edge, emitter);
        }
        MirTerminator::Unreachable => {}
    }
}

fn emit_direct_branch_if_in_range(
    ctx: &mut MirEmitContext<'_>,
    routine: &MirRoutine,
    block: MirBlockId,
    cond: &MirCond,
    then_edge: &MirEdge,
    else_edge: &MirEdge,
    next_block: Option<MirBlockId>,
    emitter: &mut TrackedEmitter,
) -> bool {
    let routine_id = routine.id;
    let then_block = then_edge.target;
    let else_block = else_edge.target;
    if let MirCond::AnyFlagTest(tests) = cond {
        let Some(first_opcode) = branch_flag_opcode(tests[0].clone()) else {
            return false;
        };
        let Some(second_opcode) = branch_flag_opcode(tests[1].clone()) else {
            return false;
        };
        let then_is_in_range = branch_target_is_in_range(
            ctx,
            emitter,
            routine_id,
            block,
            then_block,
            next_block,
            emitter.position(),
        ) && branch_target_is_in_range(
            ctx,
            emitter,
            routine_id,
            block,
            then_block,
            next_block,
            emitter.position().saturating_add(2),
        );
        let else_is_in_range = branch_target_is_in_range(
            ctx,
            emitter,
            routine_id,
            block,
            else_block,
            next_block,
            emitter.position().saturating_add(2),
        );
        if Some(else_block) == next_block && then_is_in_range {
            let then_label = ctx.layout.block_label(routine_id, then_block);
            emitter.emit_branch_label(first_opcode, then_label.clone(), SYNTHETIC_SPAN);
            emitter.emit_branch_label(second_opcode, then_label, SYNTHETIC_SPAN);
        } else if Some(then_block) == next_block && else_is_in_range {
            let Some(inverted_second_opcode) = invert_branch_opcode(second_opcode) else {
                return false;
            };
            emitter.emit_branch_label(
                first_opcode,
                ctx.layout.block_label(routine_id, then_block),
                SYNTHETIC_SPAN,
            );
            emitter.emit_branch_label(
                inverted_second_opcode,
                ctx.layout.block_label(routine_id, else_block),
                SYNTHETIC_SPAN,
            );
        } else if then_is_in_range {
            let then_label = ctx.layout.block_label(routine_id, then_block);
            emitter.emit_branch_label(first_opcode, then_label.clone(), SYNTHETIC_SPAN);
            emitter.emit_branch_label(second_opcode, then_label, SYNTHETIC_SPAN);
            if Some(else_block) != next_block {
                emit_jump_or_return(ctx, routine, block, else_edge, emitter);
            }
        } else if else_is_in_range {
            let Some(inverted_second_opcode) = invert_branch_opcode(second_opcode) else {
                return false;
            };
            let then_jump_label = format!(
                "__mir6502_branch_then_{}_{}_{}",
                routine_id.0,
                then_block.0,
                emitter.position()
            );
            emitter.emit_branch_label(first_opcode, then_jump_label.clone(), SYNTHETIC_SPAN);
            emitter.emit_branch_label(
                inverted_second_opcode,
                ctx.layout.block_label(routine_id, else_block),
                SYNTHETIC_SPAN,
            );
            bind_label(ctx, emitter, routine_id, None, then_jump_label);
            if Some(then_block) != next_block {
                emit_jump_or_return(ctx, routine, block, then_edge, emitter);
            }
        } else {
            let then_jump_label = format!(
                "__mir6502_branch_then_{}_{}_{}",
                routine_id.0,
                then_block.0,
                emitter.position()
            );
            emitter.emit_branch_label(first_opcode, then_jump_label.clone(), SYNTHETIC_SPAN);
            emitter.emit_branch_label(second_opcode, then_jump_label.clone(), SYNTHETIC_SPAN);
            emit_jump_or_return(ctx, routine, block, else_edge, emitter);
            bind_label(ctx, emitter, routine_id, None, then_jump_label);
            emit_jump_or_return(ctx, routine, block, then_edge, emitter);
        }
        return true;
    }
    let then_is_in_range = branch_target_is_in_range(
        ctx,
        emitter,
        routine_id,
        block,
        then_block,
        next_block,
        emitter.position(),
    );
    let else_is_in_range = branch_target_is_in_range(
        ctx,
        emitter,
        routine_id,
        block,
        else_block,
        next_block,
        emitter.position(),
    );
    if Some(else_block) == next_block
        && then_is_in_range
        && let Some(opcode) = branch_cond_opcode(cond)
    {
        emitter.emit_branch_label(
            opcode,
            ctx.layout.block_label(routine_id, then_block),
            SYNTHETIC_SPAN,
        );
        return true;
    }
    if Some(then_block) == next_block
        && else_is_in_range
        && let Some(opcode) = inverted_branch_opcode(cond)
    {
        emitter.emit_branch_label(
            opcode,
            ctx.layout.block_label(routine_id, else_block),
            SYNTHETIC_SPAN,
        );
        return true;
    }
    if then_is_in_range && let Some(opcode) = branch_cond_opcode(cond) {
        emitter.emit_branch_label(
            opcode,
            ctx.layout.block_label(routine_id, then_block),
            SYNTHETIC_SPAN,
        );
        if Some(else_block) != next_block {
            emit_jump_or_return(ctx, routine, block, else_edge, emitter);
        }
        return true;
    }
    if else_is_in_range && let Some(opcode) = inverted_branch_opcode(cond) {
        emitter.emit_branch_label(
            opcode,
            ctx.layout.block_label(routine_id, else_block),
            SYNTHETIC_SPAN,
        );
        if Some(then_block) != next_block {
            emit_jump_or_return(ctx, routine, block, then_edge, emitter);
        }
        return true;
    }
    false
}

fn branch_target_is_in_range(
    ctx: &MirEmitContext<'_>,
    emitter: &TrackedEmitter,
    routine: RoutineId,
    block: MirBlockId,
    target: MirBlockId,
    next_block: Option<MirBlockId>,
    branch_position: usize,
) -> bool {
    if Some(target) == next_block {
        return true;
    }
    let label = ctx.layout.block_label(routine, target);
    emitter
        .label_position(&label)
        .is_some_and(|position| branch_offset_fits(branch_position, position))
        || ctx.branch_plan.contains(routine, block, target)
}

pub(super) fn invert_branch_opcode(opcode: u8) -> Option<u8> {
    match opcode {
        opcode::BEQ_REL => Some(opcode::BNE_REL),
        opcode::BNE_REL => Some(opcode::BEQ_REL),
        opcode::BCS_REL => Some(opcode::BCC_REL),
        opcode::BCC_REL => Some(opcode::BCS_REL),
        opcode::BMI_REL => Some(opcode::BPL_REL),
        opcode::BPL_REL => Some(opcode::BMI_REL),
        opcode::BVS_REL => Some(opcode::BVC_REL),
        opcode::BVC_REL => Some(opcode::BVS_REL),
        _ => None,
    }
}

fn branch_offset_fits(branch_position: usize, target_position: usize) -> bool {
    let base = branch_position as isize + 2;
    let offset = target_position as isize - base;
    (-128..=127).contains(&offset)
}

fn emit_routine_address_byte(
    ctx: &MirEmitContext<'_>,
    id: RoutineId,
    byte: u8,
    emitter: &mut TrackedEmitter,
) {
    let label = ctx.layout.routine_label(id);
    match byte {
        0 => emitter.emit_u8_label_low(label, SYNTHETIC_SPAN),
        1 => emitter.emit_u8_label_high(label, SYNTHETIC_SPAN),
        _ => unreachable!("routine addresses are two bytes"),
    }
}

fn emit_value_to_a(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    value: &MirValue,
    emitter: &mut TrackedEmitter,
) -> bool {
    match value {
        MirValue::ConstU8(value) => {
            emitter.emit_lda_imm(*value);
            true
        }
        MirValue::ConstU16(value) if *value <= 0x00FF => {
            emitter.emit_lda_imm(*value as u8);
            true
        }
        MirValue::RoutineAddrByte { id, byte } if *byte <= 1 => {
            emitter.emit_u8(opcode::LDA_IMM);
            emit_routine_address_byte(ctx, *id, *byte, emitter);
            true
        }
        MirValue::StorageAddrByte { mem, byte } if *byte <= 1 => {
            let Some(address) = ctx
                .layout
                .direct_mem(routine, mem)
                .map(resolved_mem_absolute)
            else {
                unsupported(ctx, routine, block, "storage address value is not placed");
                return false;
            };
            emitter.emit_lda_immediate(Immediate::from_absolute(address), u16::from(*byte));
            true
        }
        MirValue::Def(MirDef::Reg(MirReg::A)) => true,
        MirValue::Def(MirDef::Reg(MirReg::X)) => {
            emitter.emit_txa();
            true
        }
        MirValue::Def(MirDef::Reg(MirReg::Y)) => {
            emitter.emit_tya();
            true
        }
        MirValue::PointerCell(mem) => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => {
                emit_lda_mem(mem, emitter);
                true
            }
            None => {
                unsupported(ctx, routine, block, "value memory source is not placed");
                false
            }
        },
        _ => false,
    }
}

fn emit_carry(carry: Option<MirCarryIn>, op: MirBinaryOp, emitter: &mut TrackedEmitter) {
    match (carry, op) {
        (Some(MirCarryIn::Clear), MirBinaryOp::Add) => emitter.emit_clc(),
        (Some(MirCarryIn::Set), MirBinaryOp::Sub) => emitter.emit_sec(),
        _ => {}
    }
}

fn emit_lda_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_lda_abs(address),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_lda_abs(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => emitter.emit_lda_zero_page(ZeroPage::new(address)),
    }
}

fn emit_adc_value_to_a(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    value: &MirValue,
    emitter: &mut TrackedEmitter,
) -> bool {
    match value {
        MirValue::ConstU8(value) => {
            emitter.emit_adc_imm(*value);
            true
        }
        MirValue::ConstU16(value) if *value <= 0x00FF => {
            emitter.emit_adc_imm(*value as u8);
            true
        }
        MirValue::StorageAddrByte { mem, byte } if *byte <= 1 => {
            let Some(address) = ctx
                .layout
                .direct_mem(routine, mem)
                .map(resolved_mem_absolute)
            else {
                unsupported(ctx, routine, block, "storage address value is not placed");
                return false;
            };
            emitter.emit_adc_immediate(Immediate::from_absolute(address), u16::from(*byte));
            true
        }
        MirValue::PointerCell(mem) => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => {
                emit_binary_mem(ctx, routine, block, MirBinaryOp::Add, mem, emitter);
                true
            }
            None => {
                unsupported(ctx, routine, block, "value memory source is not placed");
                false
            }
        },
        _ => false,
    }
}

fn emit_scaled_index_to_scratch(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    index: &MirValue,
    scale: u8,
    emitter: &mut TrackedEmitter,
) -> bool {
    let Some((index_lo, index_hi)) = split_index_value_as_word(ctx, index) else {
        return false;
    };
    if !emit_value_to_a(ctx, routine, block, &index_lo, emitter) {
        return false;
    }
    if scale == 2 {
        emitter.emit_asl_a();
    }
    emit_sta_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_LO), emitter);
    if !emit_value_to_a(ctx, routine, block, &index_hi, emitter) {
        return false;
    }
    if scale == 2 {
        emitter.emit_rol_a();
    }
    emit_sta_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_HI), emitter);
    true
}

fn emit_byte_triple_plus_base_to_pointer(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    index: &MirValue,
    base_lo: &MirValue,
    base_hi: &MirValue,
    pointer_slot: u8,
    emitter: &mut TrackedEmitter,
) -> bool {
    let Some((index_lo, index_hi)) = split_index_value_as_word(ctx, index) else {
        return false;
    };
    if !matches!(index_hi, MirValue::ConstU8(0) | MirValue::ConstU16(0))
        || !can_emit_value_to_a(ctx, routine, &index_lo)
        || !can_emit_adc_value_to_a(ctx, routine, base_lo)
        || !can_emit_adc_value_to_a(ctx, routine, base_hi)
    {
        return false;
    }
    // Y counts the carries in 2*i + i (0..765), then ADC carries the low
    // base addition into the high byte. Read the index exactly once, before
    // clobbering any scratch or registers that might carry it.
    emit_value_to_a(ctx, routine, block, &index_lo, emitter);
    emit_sta_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_LO), emitter);
    emitter.emit_ldy_imm(0);
    emitter.emit_asl_a();
    let doubled = format!(
        "__mir6502_triple_double_{}_{}_{}",
        routine.0,
        block.0,
        emitter.position()
    );
    emitter.emit_branch_label(opcode::BCC_REL, doubled.clone(), SYNTHETIC_SPAN);
    emitter.emit_iny();
    bind_label(ctx, emitter, routine, Some(block), doubled);
    emitter.emit_clc();
    emitter.emit_adc_zero_page(ZeroPage::new(ADDRESS_INDEX_SCRATCH_LO));
    let tripled = format!(
        "__mir6502_triple_sum_{}_{}_{}",
        routine.0,
        block.0,
        emitter.position()
    );
    emitter.emit_branch_label(opcode::BCC_REL, tripled.clone(), SYNTHETIC_SPAN);
    emitter.emit_iny();
    bind_label(ctx, emitter, routine, Some(block), tripled);
    emitter.emit_clc();
    emit_adc_value_to_a(ctx, routine, block, base_lo, emitter);
    emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
    emitter.emit_tya();
    emit_adc_value_to_a(ctx, routine, block, base_hi, emitter);
    emit_sta_mem(
        ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
        emitter,
    );
    true
}

fn emit_scaled_index_plus_base_to_pointer(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    index: &MirValue,
    scale: u8,
    base_lo: &MirValue,
    base_hi: &MirValue,
    pointer_slot: u8,
    emitter: &mut TrackedEmitter,
) -> bool {
    let constant_index = match index {
        MirValue::ConstU8(value) => Some(u16::from(*value)),
        MirValue::ConstU16(value) => Some(*value),
        _ => None,
    };
    // Constants have no evaluation effects. Add their complete scaled value
    // to the captured base directly, keeping an already available low byte in
    // A. The high byte must survive the low-byte computation and pointer store.
    let high_survives = match base_hi {
        MirValue::Def(MirDef::Reg(MirReg::A)) => false,
        MirValue::PointerCell(mem) => ctx
            .layout
            .direct_mem(routine, mem)
            .is_some_and(|mem| resolved_mem_absolute(mem).address() != u16::from(pointer_slot)),
        _ => true,
    };
    if let Some(index) = constant_index
        && high_survives
        && can_emit_value_to_a(ctx, routine, base_lo)
        && can_emit_value_to_a(ctx, routine, base_hi)
    {
        let displacement = index.wrapping_mul(u16::from(scale));
        emit_value_to_a(ctx, routine, block, base_lo, emitter);
        emitter.emit_clc();
        emitter.emit_adc_imm(displacement as u8);
        emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
        emit_value_to_a(ctx, routine, block, base_hi, emitter);
        emitter.emit_adc_imm((displacement >> 8) as u8);
        emit_sta_mem(
            ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
            emitter,
        );
        return true;
    }
    let Some((index_lo, index_hi)) = split_index_value_as_word(ctx, index) else {
        return false;
    };
    if !can_emit_value_to_a(ctx, routine, &index_lo)
        || !can_emit_value_to_a(ctx, routine, &index_hi)
        || !can_emit_adc_value_to_a(ctx, routine, base_lo)
        || !can_emit_adc_value_to_a(ctx, routine, base_hi)
    {
        return false;
    }

    emit_value_to_a(ctx, routine, block, &index_lo, emitter);
    if scale == 2 {
        emitter.emit_asl_a();
        emitter.emit_php();
    }
    emitter.emit_clc();
    emit_adc_value_to_a(ctx, routine, block, base_lo, emitter);
    emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
    emit_value_to_a(ctx, routine, block, &index_hi, emitter);
    if scale == 2 {
        emitter.emit_rol_a();
        emitter.emit_plp();
    }
    emit_adc_value_to_a(ctx, routine, block, base_hi, emitter);
    emit_sta_mem(
        ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
        emitter,
    );
    true
}

fn emit_paged_y_index_plus_base_to_pointer(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    index: &MirValue,
    base_lo: &MirValue,
    base_hi: &MirValue,
    pointer_slot: u8,
    emitter: &mut TrackedEmitter,
) -> bool {
    let Some((index_lo, index_hi)) = split_index_value_as_word(ctx, index) else {
        return false;
    };

    if matches!(base_lo, MirValue::ConstU8(0) | MirValue::ConstU16(0)) {
        if !can_emit_value_to_y(ctx, routine, &index_lo)
            || !can_emit_value_to_a(ctx, routine, base_hi)
            || !can_emit_adc_value_to_a(ctx, routine, &index_hi)
        {
            return false;
        }
        emit_value_to_y(ctx, routine, block, &index_lo, emitter);
        emit_value_to_a(ctx, routine, block, base_hi, emitter);
        emitter.emit_clc();
        emit_adc_value_to_a(ctx, routine, block, &index_hi, emitter);
    } else if matches!(index_lo, MirValue::Def(MirDef::Reg(MirReg::A)))
        && matches!(index_hi, MirValue::ConstU8(0) | MirValue::ConstU16(0))
    {
        // Consume the byte index before loading either base byte. Loading the
        // base first would destroy an index already carried in A. TAY retains
        // the effective low byte while the carry advances the base high byte.
        if !can_emit_adc_value_to_a(ctx, routine, base_lo)
            || matches!(base_hi, MirValue::Def(MirDef::Reg(MirReg::A | MirReg::Y)))
            || !can_emit_value_to_a(ctx, routine, base_hi)
        {
            return false;
        }
        emitter.emit_clc();
        emit_adc_value_to_a(ctx, routine, block, base_lo, emitter);
        emitter.emit_tay();
        emit_value_to_a(ctx, routine, block, base_hi, emitter);
        emitter.emit_adc_imm(0);
    } else {
        if !can_emit_value_to_a(ctx, routine, base_lo)
            || !can_emit_adc_value_to_a(ctx, routine, &index_lo)
            || !can_emit_value_to_a(ctx, routine, base_hi)
            || !can_emit_adc_value_to_a(ctx, routine, &index_hi)
        {
            return false;
        }
        emit_value_to_a(ctx, routine, block, base_lo, emitter);
        emitter.emit_clc();
        emit_adc_value_to_a(ctx, routine, block, &index_lo, emitter);
        emitter.emit_tay();
        emit_value_to_a(ctx, routine, block, base_hi, emitter);
        emit_adc_value_to_a(ctx, routine, block, &index_hi, emitter);
    }

    emit_sta_mem(
        ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
        emitter,
    );
    emitter.emit_lda_imm(0);
    emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
    ctx.scaled_y_offset = Some(0);
    true
}

fn emit_scaled_y_index_plus_base_to_pointer(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    index: &MirValue,
    base_lo: &MirValue,
    base_hi: &MirValue,
    pointer_slot: u8,
    emitter: &mut TrackedEmitter,
) -> bool {
    let Some((index_lo, index_hi)) = split_index_value_as_word(ctx, index) else {
        return false;
    };
    if !matches!(index_hi, MirValue::ConstU8(0) | MirValue::ConstU16(0))
        || !can_emit_value_to_a(ctx, routine, &index_lo)
        || !can_emit_scaled_y_base_byte(ctx, routine, base_lo)
        || !can_emit_scaled_y_base_byte(ctx, routine, base_hi)
    {
        return false;
    }

    emit_value_to_a(ctx, routine, block, &index_lo, emitter);
    if let Some(label) = &ctx.outlined_call {
        emitter.emit_jsr_label(label, SYNTHETIC_SPAN);
    } else if !emit_scaled_y_suffix(ctx, routine, block, base_lo, base_hi, pointer_slot, emitter) {
        return false;
    }
    ctx.scaled_y_offset = Some(0);
    true
}

fn emit_scaled_y_suffix(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    base_lo: &MirValue,
    base_hi: &MirValue,
    pointer_slot: u8,
    emitter: &mut TrackedEmitter,
) -> bool {
    emitter.emit_asl_a();
    emitter.emit_tay();
    emit_value_to_a(ctx, routine, block, base_lo, emitter);
    emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
    emit_value_to_a(ctx, routine, block, base_hi, emitter);
    emitter.emit_adc_imm(0);
    emit_sta_mem(
        ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
        emitter,
    );
    true
}

// Called by every relaxation probe and the final pass. No selection is
// performed here. The label is private and has no source ABI signature.
fn emit_outline(ctx: &mut MirEmitContext<'_>, emitter: &mut TrackedEmitter) {
    let Some(plan) = ctx.layout.outline.clone() else { return };
    for (label, (owner, block, first), count, callee) in plan.helpers() {
        let Some(ops) = ctx.mir.routines.iter().find(|r| r.id == owner)
            .and_then(|r| r.blocks.iter().find(|b| b.id == block))
            .and_then(|b| b.ops.get(first..first + count))
        else {
            unsupported(ctx, owner, block, "missing scalar helper");
            return;
        };
        bind_label(ctx, emitter, owner, None, label.to_owned());
        ctx.scaled_y_offset = None;
        let start = current_address(ctx, emitter);
        for op in ops {
            emit_op(ctx, owner, block, op, emitter);
        }
        if let Some(id) = callee {
            emitter.emit_jmp_label(ctx.layout.routine_label(id), SYNTHETIC_SPAN);
        } else {
            emitter.emit_rts();
        }
        ctx.summary.routine_addresses.push(RoutineAddress { name: label.to_owned(), address: start });
        ctx.summary.routine_ranges.push(RoutineRange {
            name: label.to_owned(), start, end: current_address(ctx, emitter),
        });
    }
    for body in &plan.bodies {
        let (owner, block, _) = body.first;
        let value = |offset| MirValue::PointerCell(MirMem::Global { id: body.recipe.id, offset });
        bind_label(ctx, emitter, owner, None, body.label.clone());
        let start = current_address(ctx, emitter);
        let emitted = match body.recipe.kind {
            super::outline::Pattern::Scale2 => {
                emit_scaled_y_suffix(ctx, owner, block, &value(0), &value(1), body.recipe.pair, emitter)
            }
            super::outline::Pattern::Copy => [0, 1].into_iter().all(|lane| {
                if !emit_value_to_a(ctx, owner, block, &value(lane), emitter) {
                    return false;
                }
                emit_sta_mem(ResolvedMem::ZeroPage(body.recipe.pair + lane as u8), emitter);
                true
            }),
        };
        if !emitted {
            unsupported(ctx, owner, block, "unplaced outlined address");
            return;
        }
        emitter.emit_rts();
        ctx.summary.routine_addresses.push(RoutineAddress { name: body.label.clone(), address: start });
        ctx.summary.routine_ranges.push(RoutineRange {
            name: body.label.clone(), start, end: current_address(ctx, emitter),
        });
    }
}

fn can_emit_scaled_y_base_byte(
    ctx: &MirEmitContext<'_>,
    routine: RoutineId,
    value: &MirValue,
) -> bool {
    !matches!(value, MirValue::Def(MirDef::Reg(MirReg::A | MirReg::Y)))
        && can_emit_value_to_a(ctx, routine, value)
}

fn emit_value_to_y(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    value: &MirValue,
    emitter: &mut TrackedEmitter,
) -> bool {
    match value {
        MirValue::ConstU8(value) => {
            emitter.emit_ldy_imm(*value);
            true
        }
        MirValue::ConstU16(value) if *value <= 0x00FF => {
            emitter.emit_ldy_imm(*value as u8);
            true
        }
        MirValue::RoutineAddrByte { id, byte } if *byte <= 1 => {
            emitter.emit_u8(opcode::LDY_IMM);
            emit_routine_address_byte(ctx, *id, *byte, emitter);
            true
        }
        MirValue::StorageAddrByte { mem, byte } if *byte <= 1 => {
            let Some(address) = ctx
                .layout
                .direct_mem(routine, mem)
                .map(resolved_mem_absolute)
            else {
                unsupported(ctx, routine, block, "storage address value is not placed");
                return false;
            };
            emitter.emit_ldy_immediate(Immediate::from_absolute(address), u16::from(*byte));
            true
        }
        MirValue::Def(MirDef::Reg(MirReg::A)) => {
            emitter.emit_tay();
            true
        }
        MirValue::Def(MirDef::Reg(MirReg::X)) => {
            emitter.emit_txa();
            emitter.emit_tay();
            true
        }
        MirValue::Def(MirDef::Reg(MirReg::Y)) => true,
        MirValue::PointerCell(mem) => match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => {
                emit_ldy_mem(mem, emitter);
                true
            }
            None => {
                unsupported(ctx, routine, block, "value memory source is not placed");
                false
            }
        },
        _ => false,
    }
}

fn can_emit_value_to_y(ctx: &MirEmitContext<'_>, routine: RoutineId, value: &MirValue) -> bool {
    match value {
        MirValue::ConstU8(_) | MirValue::ConstU16(0..=0x00FF) | MirValue::Def(MirDef::Reg(_)) => {
            true
        }
        MirValue::RoutineAddrByte { byte, .. } => *byte <= 1,
        MirValue::StorageAddrByte { mem, byte } => {
            *byte <= 1 && ctx.layout.direct_mem(routine, mem).is_some()
        }
        MirValue::PointerCell(mem) => ctx.layout.direct_mem(routine, mem).is_some(),
        _ => false,
    }
}

fn emit_scaled_index_advance_pointer(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    index: &MirValue,
    scale: u8,
    pointer_slot: u8,
    emitter: &mut TrackedEmitter,
) -> bool {
    if scale > 2 {
        if !emit_scaled_index_to_scratch(ctx, routine, block, index, 1, emitter) {
            return false;
        }
        let plan = constant_scale_plan(scale);
        if !constant_scale_plan_is_profitable(scale, &plan) {
            for _ in 0..scale {
                emit_index_scratch_add_to_pointer(pointer_slot, emitter);
            }
            return true;
        }
        for step in plan {
            match step {
                ConstantScaleStep::Shift => {
                    emitter.emit_asl_zero_page(ZeroPage::new(ADDRESS_INDEX_SCRATCH_LO));
                    emitter.emit_rol_zero_page(ZeroPage::new(ADDRESS_INDEX_SCRATCH_HI));
                }
                ConstantScaleStep::Add => {
                    emit_index_scratch_add_to_pointer(pointer_slot, emitter);
                }
            }
        }
        return true;
    }
    let Some((index_lo, index_hi)) = split_index_value_as_word(ctx, index) else {
        return false;
    };
    if !can_emit_value_to_a(ctx, routine, &index_lo)
        || !can_emit_value_to_a(ctx, routine, &index_hi)
    {
        return false;
    }

    emit_value_to_a(ctx, routine, block, &index_lo, emitter);
    if scale == 2 {
        emitter.emit_asl_a();
        emitter.emit_php();
    }
    emitter.emit_clc();
    emitter.emit_adc_zero_page(ZeroPage::new(pointer_slot));
    emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
    emit_value_to_a(ctx, routine, block, &index_hi, emitter);
    if scale == 2 {
        emitter.emit_rol_a();
        emitter.emit_plp();
    }
    emitter.emit_adc_zero_page(ZeroPage::new(pointer_slot.saturating_add(1)));
    emit_sta_mem(
        ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
        emitter,
    );
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConstantScaleStep {
    Shift,
    Add,
}

const WORD_POINTER_ADD_BYTES: usize = 13;
const WORD_SCRATCH_SHIFT_BYTES: usize = 4;
const WORD_POINTER_ADD_CYCLES: usize = 20;
const WORD_SCRATCH_SHIFT_CYCLES: usize = 10;

fn constant_scale_plan(scale: u8) -> Vec<ConstantScaleStep> {
    debug_assert!(scale > 2);
    let mut remaining = scale;
    let mut plan = Vec::new();
    loop {
        if remaining & 1 != 0 {
            plan.push(ConstantScaleStep::Add);
        }
        remaining >>= 1;
        if remaining == 0 {
            break;
        }
        plan.push(ConstantScaleStep::Shift);
    }
    plan
}

fn constant_scale_plan_is_profitable(scale: u8, plan: &[ConstantScaleStep]) -> bool {
    let (plan_bytes, plan_cycles) = plan.iter().fold((0usize, 0usize), |cost, step| {
        let step_cost = match step {
            ConstantScaleStep::Shift => (WORD_SCRATCH_SHIFT_BYTES, WORD_SCRATCH_SHIFT_CYCLES),
            ConstantScaleStep::Add => (WORD_POINTER_ADD_BYTES, WORD_POINTER_ADD_CYCLES),
        };
        (cost.0 + step_cost.0, cost.1 + step_cost.1)
    });
    plan_bytes < usize::from(scale) * WORD_POINTER_ADD_BYTES
        && plan_cycles < usize::from(scale) * WORD_POINTER_ADD_CYCLES
}

fn emit_index_scratch_add_to_pointer(pointer_slot: u8, emitter: &mut TrackedEmitter) {
    emitter.emit_clc();
    emit_lda_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
    emitter.emit_adc_zero_page(ZeroPage::new(ADDRESS_INDEX_SCRATCH_LO));
    emit_sta_mem(ResolvedMem::ZeroPage(pointer_slot), emitter);
    emit_lda_mem(
        ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
        emitter,
    );
    emitter.emit_adc_zero_page(ZeroPage::new(ADDRESS_INDEX_SCRATCH_HI));
    emit_sta_mem(
        ResolvedMem::ZeroPage(pointer_slot.saturating_add(1)),
        emitter,
    );
}

fn can_emit_value_to_a(ctx: &MirEmitContext<'_>, routine: RoutineId, value: &MirValue) -> bool {
    match value {
        MirValue::ConstU8(_)
        | MirValue::ConstU16(0..=0x00FF)
        | MirValue::Def(MirDef::Reg(MirReg::A))
        | MirValue::Def(MirDef::Reg(MirReg::X))
        | MirValue::Def(MirDef::Reg(MirReg::Y)) => true,
        MirValue::RoutineAddrByte { byte, .. } => *byte <= 1,
        MirValue::StorageAddrByte { mem, byte } => {
            *byte <= 1 && ctx.layout.direct_mem(routine, mem).is_some()
        }
        MirValue::PointerCell(mem) => ctx.layout.direct_mem(routine, mem).is_some(),
        _ => false,
    }
}

fn can_emit_adc_value_to_a(ctx: &MirEmitContext<'_>, routine: RoutineId, value: &MirValue) -> bool {
    match value {
        MirValue::ConstU8(_) | MirValue::ConstU16(0..=0x00FF) => true,
        MirValue::StorageAddrByte { mem, byte } => {
            *byte <= 1 && ctx.layout.direct_mem(routine, mem).is_some()
        }
        MirValue::PointerCell(mem) => ctx.layout.direct_mem(routine, mem).is_some(),
        _ => false,
    }
}

fn split_index_value_as_word(
    ctx: &MirEmitContext<'_>,
    value: &MirValue,
) -> Option<(MirValue, MirValue)> {
    split_value_as_word(ctx, value).or_else(|| match value {
        MirValue::PointerCell(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => Some((value.clone(), MirValue::ConstU8(0))),
        _ => None,
    })
}

fn resolved_mem_absolute(mem: ResolvedMem) -> Absolute {
    match mem {
        ResolvedMem::Absolute(address) => Absolute::new(address),
        ResolvedMem::OutputRelative(address) => Absolute::output_relative(address),
        ResolvedMem::ZeroPage(address) => Absolute::new(u16::from(address)),
    }
}

fn emit_address_to_def(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    dst: &MirDef,
    address: Absolute,
    emitter: &mut TrackedEmitter,
) {
    let immediate = Immediate::from_absolute(address);
    match dst {
        MirDef::VTemp(temp) => {
            emit_address_byte_to_spill(
                ctx,
                routine,
                block,
                MirSpillId(temp.0.saturating_mul(2)),
                immediate,
                0,
                emitter,
            );
            emit_address_byte_to_spill(
                ctx,
                routine,
                block,
                MirSpillId(temp.0.saturating_mul(2).saturating_add(1)),
                immediate,
                1,
                emitter,
            );
        }
        MirDef::VTempByte { id, byte } => {
            emit_address_byte_to_spill(
                ctx,
                routine,
                block,
                MirSpillId(id.0.saturating_mul(2).saturating_add(u32::from(*byte))),
                immediate,
                u16::from(*byte),
                emitter,
            );
        }
        MirDef::Reg(MirReg::A) => emitter.emit_lda_immediate(immediate, 0),
        MirDef::Reg(MirReg::X) => emitter.emit_ldx_immediate(immediate, 0),
        MirDef::Reg(MirReg::Y) => emitter.emit_ldy_immediate(immediate, 0),
    }
}

fn emit_address_byte_to_spill(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    spill: MirSpillId,
    immediate: Immediate,
    byte_index: u16,
    emitter: &mut TrackedEmitter,
) {
    let Some(mem) = ctx.layout.direct_mem(
        routine,
        &MirMem::Spill {
            id: spill,
            offset: 0,
        },
    ) else {
        unsupported(ctx, routine, block, "lea spill destination is not placed");
        return;
    };
    emitter.emit_lda_immediate(immediate, byte_index);
    emit_sta_mem(mem, emitter);
}

fn emit_ldx_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_ldx_abs(address),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_ldx_abs(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => emitter.emit_ldx_zero_page(ZeroPage::new(address)),
    }
}

fn emit_ldy_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_ldy_abs(address),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_ldy_abs(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => emitter.emit_ldy_zero_page(ZeroPage::new(address)),
    }
}

fn emit_sta_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_sta_absolute(Absolute::new(address)),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_sta_absolute(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => emitter.emit_sta_zero_page(ZeroPage::new(address)),
    }
}

fn emit_update_mem(op: MirUpdateOp, mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match (op, mem) {
        (MirUpdateOp::Inc, ResolvedMem::Absolute(address)) => {
            emitter.emit_inc_absolute(Absolute::new(address));
        }
        (MirUpdateOp::Inc, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_inc_absolute(Absolute::output_relative(address));
        }
        (MirUpdateOp::Inc, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_inc_zero_page(ZeroPage::new(address));
        }
        (MirUpdateOp::Dec, ResolvedMem::Absolute(address)) => {
            emitter.emit_dec_absolute(Absolute::new(address));
        }
        (MirUpdateOp::Dec, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_dec_absolute(Absolute::output_relative(address));
        }
        (MirUpdateOp::Dec, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_dec_zero_page(ZeroPage::new(address));
        }
        (MirUpdateOp::Asl, ResolvedMem::Absolute(address)) => {
            emitter.emit_asl_absolute(Absolute::new(address))
        }
        (MirUpdateOp::Asl, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_asl_absolute(Absolute::output_relative(address))
        }
        (MirUpdateOp::Asl, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_asl_zero_page(ZeroPage::new(address))
        }
        (MirUpdateOp::Lsr, ResolvedMem::Absolute(address)) => {
            emitter.emit_lsr_absolute(Absolute::new(address))
        }
        (MirUpdateOp::Lsr, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_lsr_absolute(Absolute::output_relative(address))
        }
        (MirUpdateOp::Lsr, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_lsr_zero_page(ZeroPage::new(address))
        }
        (MirUpdateOp::Ror, ResolvedMem::Absolute(address)) => {
            emitter.emit_ror_absolute(Absolute::new(address))
        }
        (MirUpdateOp::Ror, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_ror_absolute(Absolute::output_relative(address))
        }
        (MirUpdateOp::Ror, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_ror_zero_page(ZeroPage::new(address))
        }
    }
}

fn emit_word_inc_mem(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    mem: ResolvedMem,
    emitter: &mut TrackedEmitter,
) {
    let done = format!(
        "__mir6502_word_inc_done_{}_{}_{}",
        routine.0,
        block.0,
        emitter.position()
    );
    emit_update_mem(MirUpdateOp::Inc, mem, emitter);
    emitter.emit_branch_label(opcode::BNE_REL, done.clone(), SYNTHETIC_SPAN);
    emit_update_mem(MirUpdateOp::Inc, offset_resolved_mem(mem, 1), emitter);
    bind_label(ctx, emitter, routine, Some(block), done);
}

fn emit_word_dec_mem(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    mem: ResolvedMem,
    emitter: &mut TrackedEmitter,
) {
    let dec_low = format!(
        "__mir6502_word_dec_low_{}_{}_{}",
        routine.0,
        block.0,
        emitter.position()
    );
    emit_lda_mem(mem, emitter);
    emitter.emit_branch_label(opcode::BNE_REL, dec_low.clone(), SYNTHETIC_SPAN);
    emit_update_mem(MirUpdateOp::Dec, offset_resolved_mem(mem, 1), emitter);
    bind_label(ctx, emitter, routine, Some(block), dec_low);
    emit_update_mem(MirUpdateOp::Dec, mem, emitter);
}

fn emit_byte_to_word_mem(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: MirBinaryOp,
    mem: ResolvedMem,
    low: super::MirWordLowInput,
    value: &MirValue,
    emitter: &mut TrackedEmitter,
) {
    match low {
        super::MirWordLowInput::Memory => emit_lda_mem(mem, emitter),
        super::MirWordLowInput::Y => emitter.emit_tya(),
    }
    emit_carry(
        Some(match op {
            MirBinaryOp::Add => MirCarryIn::Clear,
            MirBinaryOp::Sub => MirCarryIn::Set,
            _ => unreachable!(),
        }),
        op,
        emitter,
    );
    if let Some(value) = const_u8(value) {
        emit_binary_imm(ctx, routine, block, op, value, None, emitter);
    } else if let MirValue::PointerCell(value_mem) = value {
        match ctx.layout.direct_mem(routine, value_mem) {
            Some(value_mem) => emit_binary_mem(ctx, routine, block, op, value_mem, emitter),
            None => {
                unsupported(ctx, routine, block, "byte word update source is not placed");
                return;
            }
        }
    } else {
        unsupported(
            ctx,
            routine,
            block,
            "byte word update source is not emit-ready",
        );
        return;
    }
    emit_sta_mem(mem, emitter);

    let done = format!(
        "__mir6502_word_{}_byte_done_{}_{}_{}",
        match op {
            MirBinaryOp::Add => "add",
            MirBinaryOp::Sub => "sub",
            _ => unreachable!(),
        },
        routine.0,
        block.0,
        emitter.position()
    );
    match op {
        MirBinaryOp::Add => {
            emitter.emit_branch_label(opcode::BCC_REL, done.clone(), SYNTHETIC_SPAN);
            emit_update_mem(MirUpdateOp::Inc, offset_resolved_mem(mem, 1), emitter);
        }
        MirBinaryOp::Sub => {
            emitter.emit_branch_label(opcode::BCS_REL, done.clone(), SYNTHETIC_SPAN);
            emit_update_mem(MirUpdateOp::Dec, offset_resolved_mem(mem, 1), emitter);
        }
        _ => unreachable!(),
    }
    bind_label(ctx, emitter, routine, Some(block), done);
}

fn emit_offset_pointer_by_indirect_byte(
    op: MirBinaryOp,
    dst: ResolvedMem,
    source_slot: u8,
    offset: u16,
    emitter: &mut TrackedEmitter,
) {
    emitter.emit_ldy_imm(offset as u8);
    emit_lda_mem(ResolvedMem::ZeroPage(source_slot), emitter);
    match op {
        MirBinaryOp::Add => {
            emitter.emit_clc();
            emitter.emit_adc_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source_slot)));
        }
        MirBinaryOp::Sub => {
            emitter.emit_sec();
            emitter.emit_sbc_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source_slot)));
        }
        _ => unreachable!("pointer indirect-byte offset only supports add and subtract"),
    }
    emit_sta_mem(dst, emitter);
    emit_lda_mem(
        ResolvedMem::ZeroPage(source_slot.saturating_add(1)),
        emitter,
    );
    match op {
        MirBinaryOp::Add => emitter.emit_adc_imm(0),
        MirBinaryOp::Sub => emitter.emit_sbc_imm(0),
        _ => unreachable!(),
    }
    emit_sta_mem(offset_resolved_mem(dst, 1), emitter);
}

fn emit_pointer_byte_plus_one(
    ctx: &mut MirEmitContext<'_>, routine: RoutineId, block: MirBlockId,
    dst: u8, source: u8, offset: u8, emitter: &mut TrackedEmitter,
) {
    let done=format!("__mir6502_pointer_byte_plus_one_{}_{}_{}",routine.0,block.0,emitter.position());
    emitter.emit_ldy_imm(offset);
    emitter.emit_lda_zero_page(ZeroPage::new(source));
    emitter.emit_clc();
    emitter.emit_adc_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source)));
    emitter.emit_tax();
    emitter.emit_lda_zero_page(ZeroPage::new(source+1));
    emitter.emit_adc_imm(0);
    emitter.emit_inx();
    emitter.emit_stx_zero_page(ZeroPage::new(dst));
    emitter.emit_sta_zero_page(ZeroPage::new(dst+1));
    emitter.emit_branch_label(opcode::BNE_REL,done.clone(),SYNTHETIC_SPAN);
    emitter.emit_inc_zero_page(ZeroPage::new(dst+1));
    bind_label(ctx,emitter,routine,Some(block),done);
}

fn emit_copy_indirect_word(
    ctx: &mut MirEmitContext<'_>,
    source: MirAddressConsumer,
    source_slot: u8,
    destination_slot: u8,
    source_offset: u16,
    destination_offset: u16,
    emitter: &mut TrackedEmitter,
) -> bool {
    if !prepare_indirect_y(ctx, source, source_offset, emitter) {
        return false;
    }
    emit_copy_indirect_word_body(source_slot, destination_slot, destination_offset, emitter);
    ctx.scaled_y_offset = None;
    true
}

fn emit_copy_indirect_word_body(
    source_slot: u8,
    destination_slot: u8,
    destination_offset: u16,
    emitter: &mut TrackedEmitter,
) {
    emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source_slot)));
    emitter.emit_pha();
    emitter.emit_iny();
    emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source_slot)));
    emitter.emit_tax();
    emitter.emit_pla();
    emitter.emit_ldy_imm(destination_offset as u8);
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(destination_slot)));
    emitter.emit_txa();
    emitter.emit_iny();
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(destination_slot)));
}

fn emit_copy_direct_word_to_indirect(
    source: ResolvedMem,
    destination_slot: u8,
    destination_offset: u16,
    emitter: &mut TrackedEmitter,
) {
    emit_lda_mem(source, emitter);
    emitter.emit_tax();
    emit_lda_mem(offset_resolved_mem(source, 1), emitter);
    emitter.emit_pha();
    emitter.emit_txa();
    emitter.emit_ldy_imm(destination_offset as u8);
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(destination_slot)));
    emitter.emit_pla();
    emitter.emit_iny();
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(destination_slot)));
}

fn emit_copy_indirect_bytes_to_fixed_zp(
    source_slot: u8,
    source_offset: u16,
    destinations: &[MirFixedZpSlot],
    emitter: &mut TrackedEmitter,
) {
    emitter.emit_ldy_imm(source_offset as u8);
    for (index, _) in destinations.iter().enumerate() {
        if index != 0 {
            emitter.emit_iny();
        }
        emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source_slot)));
        emitter.emit_pha();
    }
    for destination in destinations.iter().rev() {
        emitter.emit_pla();
        emitter.emit_sta_zero_page(ZeroPage::new(destination.0));
    }
}

fn emit_absolute_word_sub_to_indirect(
    source: ResolvedMem,
    rhs: ResolvedMem,
    destination_slot: u8,
    destination_offset: u16,
    emitter: &mut TrackedEmitter,
) {
    emit_lda_mem(source, emitter);
    emitter.emit_sec();
    emit_sbc_resolved_mem(rhs, emitter);
    emitter.emit_pha();
    emit_lda_mem(offset_resolved_mem(source, 1), emitter);
    emit_sbc_resolved_mem(offset_resolved_mem(rhs, 1), emitter);
    emitter.emit_tax();
    emitter.emit_pla();
    emitter.emit_ldy_imm(destination_offset as u8);
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(destination_slot)));
    emitter.emit_txa();
    emitter.emit_iny();
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(destination_slot)));
}

fn emit_sbc_resolved_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_sbc_abs(address),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_sbc_abs(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => emitter.emit_sbc_zero_page(ZeroPage::new(address)),
    }
}

fn offset_resolved_mem(mem: ResolvedMem, offset: u16) -> ResolvedMem {
    match mem {
        ResolvedMem::Absolute(address) => ResolvedMem::Absolute(address.wrapping_add(offset)),
        ResolvedMem::OutputRelative(address) => {
            ResolvedMem::OutputRelative(address.wrapping_add(offset))
        }
        ResolvedMem::ZeroPage(address) => ResolvedMem::ZeroPage(address.wrapping_add(offset as u8)),
    }
}

fn resolved_mem_address(mem: ResolvedMem) -> u16 {
    match mem {
        ResolvedMem::Absolute(address) | ResolvedMem::OutputRelative(address) => address,
        ResolvedMem::ZeroPage(address) => u16::from(address),
    }
}

fn x_indexed_resolved_mem(mem: ResolvedMem, offset: u16) -> ResolvedIndexedMem {
    match mem {
        ResolvedMem::Absolute(address) => {
            ResolvedIndexedMem::AbsoluteX(address.wrapping_add(offset))
        }
        ResolvedMem::OutputRelative(address) => {
            ResolvedIndexedMem::OutputRelativeX(address.wrapping_add(offset))
        }
        ResolvedMem::ZeroPage(address) => {
            ResolvedIndexedMem::ZeroPageX(address.wrapping_add(offset as u8))
        }
    }
}

fn y_indexed_packed_real_addr(
    addr: ResolvedPackedRealAddr,
    offset: u16,
) -> (ResolvedIndexedMem, u8) {
    match addr {
        ResolvedPackedRealAddr::Direct(ResolvedMem::Absolute(address)) => (
            ResolvedIndexedMem::AbsoluteY(address.wrapping_add(offset)),
            0,
        ),
        ResolvedPackedRealAddr::Direct(ResolvedMem::OutputRelative(address)) => (
            ResolvedIndexedMem::OutputRelativeY(address.wrapping_add(offset)),
            0,
        ),
        ResolvedPackedRealAddr::Direct(ResolvedMem::ZeroPage(address)) => (
            ResolvedIndexedMem::AbsoluteY(u16::from(address.wrapping_add(offset as u8))),
            0,
        ),
        ResolvedPackedRealAddr::IndirectY(zp) => (ResolvedIndexedMem::IndirectY(zp), offset as u8),
    }
}

fn emit_stx_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_stx_absolute(Absolute::new(address)),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_stx_absolute(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => emitter.emit_stx_zero_page(ZeroPage::new(address)),
    }
}

fn emit_sty_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_sty_absolute(Absolute::new(address)),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_sty_absolute(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => emitter.emit_sty_zero_page(ZeroPage::new(address)),
    }
}

fn emit_lda_indexed(mem: ResolvedIndexedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedIndexedMem::AbsoluteX(address) => emitter.emit_lda_abs_x(address),
        ResolvedIndexedMem::AbsoluteY(address) => emitter.emit_lda_abs_y(address),
        ResolvedIndexedMem::OutputRelativeX(address) => {
            emitter.emit_lda_abs_x(AbsoluteX::from_absolute(Absolute::output_relative(address)))
        }
        ResolvedIndexedMem::OutputRelativeY(address) => {
            emitter.emit_lda_abs_y(Absolute::output_relative(address))
        }
        ResolvedIndexedMem::ZeroPageX(address) => {
            emitter.emit_lda_zero_page_x(ZeroPageX::new(address))
        }
        ResolvedIndexedMem::IndirectY(address) => {
            emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(address)))
        }
    }
}

fn emit_sta_indexed(mem: ResolvedIndexedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedIndexedMem::AbsoluteX(address) => emitter.emit_sta_abs_x(address),
        ResolvedIndexedMem::AbsoluteY(address) => emitter.emit_sta_abs_y(address),
        ResolvedIndexedMem::OutputRelativeX(address) => {
            emitter.emit_sta_abs_x(AbsoluteX::from_absolute(Absolute::output_relative(address)))
        }
        ResolvedIndexedMem::OutputRelativeY(address) => {
            emitter.emit_sta_abs_y(Absolute::output_relative(address))
        }
        ResolvedIndexedMem::ZeroPageX(address) => {
            emitter.emit_sta_zero_page_x(ZeroPageX::new(address))
        }
        ResolvedIndexedMem::IndirectY(address) => {
            emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(address)))
        }
    }
}

fn resolve_pointer_consumer_slot(
    ctx: &MirEmitContext<'_>,
    routine: RoutineId,
    consumer: &MirAddressConsumer,
) -> Option<u8> {
    match consumer.pointer_pair() {
        MirPointerPair::Fixed { lo } => Some(lo.0),
        MirPointerPair::Virtual(slot) => ctx.layout.zero_page_slot(routine, slot),
    }
}

fn emit_lda_indirect(
    ctx: &mut MirEmitContext<'_>,
    consumer: MirAddressConsumer,
    pointer_slot: u8,
    offset: u16,
    emitter: &mut TrackedEmitter,
) -> bool {
    if !prepare_indirect_y(ctx, consumer, offset, emitter) {
        return false;
    }
    emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(pointer_slot)));
    true
}

fn emit_sta_indirect(
    ctx: &mut MirEmitContext<'_>,
    consumer: MirAddressConsumer,
    pointer_slot: u8,
    offset: u16,
    emitter: &mut TrackedEmitter,
) -> bool {
    if !prepare_indirect_y(ctx, consumer, offset, emitter) {
        return false;
    }
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(pointer_slot)));
    true
}

fn prepare_indirect_y(
    ctx: &mut MirEmitContext<'_>,
    consumer: MirAddressConsumer,
    offset: u16,
    emitter: &mut TrackedEmitter,
) -> bool {
    if consumer.uses_live_y() {
        return offset == 0;
    }
    if consumer.uses_scaled_y() {
        let Some(current) = ctx.scaled_y_offset else {
            return false;
        };
        if offset > u16::from(u8::MAX) {
            return false;
        }
        if current < offset {
            for _ in current..offset {
                emitter.emit_iny();
            }
        } else {
            for _ in offset..current {
                emitter.emit_dey();
            }
        }
        ctx.scaled_y_offset = Some(offset);
    } else if consumer.uses_paged_y() {
        if ctx.scaled_y_offset != Some(0) || offset != 0 {
            return false;
        }
    } else {
        emitter.emit_ldy_imm(offset as u8);
        ctx.scaled_y_offset = None;
    }
    true
}

fn emit_indirect_byte_compound(
    op: MirBinaryOp,
    target_slot: u8,
    source_slot: u8,
    offset: u16,
    emitter: &mut TrackedEmitter,
) {
    emitter.emit_ldy_imm(offset as u8);
    emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(target_slot)));
    match op {
        MirBinaryOp::Add => {
            emitter.emit_clc();
            emitter.emit_adc_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source_slot)));
        }
        MirBinaryOp::Sub => {
            emitter.emit_sec();
            emitter.emit_sbc_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(source_slot)));
        }
        _ => unreachable!("indirect byte compound only supports add and subtract"),
    }
    emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(target_slot)));
}

fn emit_indirect_word_compound(
    op: MirBinaryOp,
    target_slot: u8,
    source_slot: u8,
    offset: u16,
    emitter: &mut TrackedEmitter,
) {
    assert_eq!(
        op,
        MirBinaryOp::Add,
        "indirect word compound currently supports addition"
    );
    let target = IndirectIndexedY::new(ZeroPage::new(target_slot));
    let source = IndirectIndexedY::new(ZeroPage::new(source_slot));

    emitter.emit_ldy_imm(offset as u8);
    emitter.emit_lda_indirect_indexed_y(target);
    emitter.emit_clc();
    emitter.emit_adc_indirect_indexed_y(source);
    emit_sta_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_LO), emitter);
    emitter.emit_iny();
    emitter.emit_lda_indirect_indexed_y(target);
    emitter.emit_adc_indirect_indexed_y(source);
    emit_sta_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_HI), emitter);

    emit_lda_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_LO), emitter);
    emitter.emit_dey();
    emitter.emit_sta_indirect_indexed_y(target);
    emit_lda_mem(ResolvedMem::ZeroPage(ADDRESS_INDEX_SCRATCH_HI), emitter);
    emitter.emit_iny();
    emitter.emit_sta_indirect_indexed_y(target);
}

fn emit_indirect_byte_compare(
    left_slot: u8,
    right_slot: u8,
    offset: u16,
    emitter: &mut TrackedEmitter,
) {
    emitter.emit_ldy_imm(offset as u8);
    emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(left_slot)));
    emitter.emit_cmp_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(right_slot)));
}

fn emit_direct_indexed_byte_compare(
    left: ResolvedMem,
    right: ResolvedMem,
    index: MirReg,
    emitter: &mut TrackedEmitter,
) {
    let absolute = |mem| match mem {
        ResolvedMem::Absolute(address) => Absolute::new(address),
        ResolvedMem::OutputRelative(address) => Absolute::output_relative(address),
        ResolvedMem::ZeroPage(address) => Absolute::new(u16::from(address)),
    };
    match index {
        MirReg::X => {
            emitter.emit_lda_abs_x(AbsoluteX::from_absolute(absolute(left)));
            emitter.emit_cmp_abs_x(absolute(right));
        }
        MirReg::Y => {
            emitter.emit_lda_abs_y(absolute(left));
            emitter.emit_cmp_abs_y(absolute(right));
        }
        MirReg::A => unreachable!("direct indexed compare requires X or Y"),
    }
}

fn emit_binary_direct_indexed_byte(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: MirBinaryOp,
    source: ResolvedMem,
    index: MirReg,
    emitter: &mut TrackedEmitter,
) {
    let absolute = resolved_mem_absolute(source);
    match (op, index) {
        (MirBinaryOp::Add, MirReg::X) => emitter.emit_adc_abs_x(AbsoluteX::from_absolute(absolute)),
        (MirBinaryOp::Add, MirReg::Y) => emitter.emit_adc_abs_y(absolute),
        (MirBinaryOp::And, MirReg::X) => emitter.emit_and_abs_x(AbsoluteX::from_absolute(absolute)),
        (MirBinaryOp::Or, MirReg::X) => emitter.emit_ora_abs_x(AbsoluteX::from_absolute(absolute)),
        _ => unsupported(ctx, routine, block, "unsupported absolute indexed byte operation"),
    }
}

fn emit_indirect_word_compare(
    left_slot: u8,
    right_slot: u8,
    offset: u16,
    emitter: &mut TrackedEmitter,
) {
    let left = IndirectIndexedY::new(ZeroPage::new(left_slot));
    let right = IndirectIndexedY::new(ZeroPage::new(right_slot));
    emitter.emit_ldy_imm(offset as u8);
    emitter.emit_lda_indirect_indexed_y(left);
    emitter.emit_cmp_indirect_indexed_y(right);
    emitter.emit_iny();
    emitter.emit_lda_indirect_indexed_y(left);
    emitter.emit_sbc_indirect_indexed_y(right);
}

fn split_value_as_word(ctx: &MirEmitContext<'_>, value: &MirValue) -> Option<(MirValue, MirValue)> {
    match value {
        MirValue::Word { lo, hi } => Some((lo.as_ref().clone(), hi.as_ref().clone())),
        MirValue::ConstU8(value) => Some((MirValue::ConstU8(*value), MirValue::ConstU8(0))),
        MirValue::ConstU16(value) => Some((
            MirValue::ConstU8((value & 0x00FF) as u8),
            MirValue::ConstU8((value >> 8) as u8),
        )),
        MirValue::StaticAddr(id) => ctx
            .layout
            .static_address(*id)
            .map(|_| split_storage_address(MirMem::Static { id: *id, offset: 0 })),
        MirValue::GlobalAddr(id) => ctx
            .layout
            .global_address(*id)
            .map(|_| split_storage_address(MirMem::Global { id: *id, offset: 0 })),
        MirValue::RoutineAddr(id) => Some(split_routine_address(*id)),
        MirValue::Def(def) => Some((MirValue::Def(def.clone()), MirValue::ConstU8(0))),
        _ => None,
    }
}

fn split_storage_address(mem: MirMem) -> (MirValue, MirValue) {
    // Keep the storage identity until immediate emission resolves placement.
    // Numeric bytes would lose low/high relocations for output-relative data.
    (
        MirValue::StorageAddrByte {
            mem: mem.clone(),
            byte: 0,
        },
        MirValue::StorageAddrByte { mem, byte: 1 },
    )
}

fn split_routine_address(id: RoutineId) -> (MirValue, MirValue) {
    (
        MirValue::RoutineAddrByte { id, byte: 0 },
        MirValue::RoutineAddrByte { id, byte: 1 },
    )
}

fn emit_binary_imm(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: MirBinaryOp,
    right: u8,
    carry_in: Option<MirCarryIn>,
    emitter: &mut TrackedEmitter,
) {
    match op {
        MirBinaryOp::Add => emitter.emit_adc_imm(right),
        MirBinaryOp::Sub => emitter.emit_sbc_imm(right),
        MirBinaryOp::And => emitter.emit_and_imm(right),
        MirBinaryOp::Or => emitter.emit_ora_imm(right),
        MirBinaryOp::Xor => emitter.emit_eor_imm(right),
        MirBinaryOp::Lsh => {
            for _ in 0..right {
                if matches!(carry_in, Some(MirCarryIn::FromPrevious)) {
                    emitter.emit_rol_a();
                } else {
                    emitter.emit_asl_a();
                }
            }
        }
        MirBinaryOp::Rsh => {
            for _ in 0..right {
                if matches!(carry_in, Some(MirCarryIn::FromPrevious)) {
                    emitter.emit_ror_a();
                } else {
                    emitter.emit_lsr_a();
                }
            }
        }
        _ => unsupported(ctx, routine, block, "binary op is not emit-ready"),
    }
}

fn emit_binary_mem(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: MirBinaryOp,
    mem: ResolvedMem,
    emitter: &mut TrackedEmitter,
) {
    match (op, mem) {
        (MirBinaryOp::Add, ResolvedMem::Absolute(address)) => emitter.emit_adc_abs(address),
        (MirBinaryOp::Add, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_adc_abs(Absolute::output_relative(address))
        }
        (MirBinaryOp::Add, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_adc_zero_page(crate::codegen::ZeroPage::new(address))
        }
        (MirBinaryOp::Sub, ResolvedMem::Absolute(address)) => emitter.emit_sbc_abs(address),
        (MirBinaryOp::Sub, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_sbc_abs(Absolute::output_relative(address))
        }
        (MirBinaryOp::Sub, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_sbc_zero_page(crate::codegen::ZeroPage::new(address))
        }
        (MirBinaryOp::And, ResolvedMem::Absolute(address)) => emitter.emit_and_abs(address),
        (MirBinaryOp::And, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_and_abs(Absolute::output_relative(address))
        }
        (MirBinaryOp::And, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_and_zero_page(crate::codegen::ZeroPage::new(address))
        }
        (MirBinaryOp::Or, ResolvedMem::Absolute(address)) => emitter.emit_ora_abs(address),
        (MirBinaryOp::Or, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_ora_abs(Absolute::output_relative(address))
        }
        (MirBinaryOp::Or, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_ora_zero_page(crate::codegen::ZeroPage::new(address))
        }
        (MirBinaryOp::Xor, ResolvedMem::Absolute(address)) => emitter.emit_eor_abs(address),
        (MirBinaryOp::Xor, ResolvedMem::OutputRelative(address)) => {
            emitter.emit_eor_abs(Absolute::output_relative(address))
        }
        (MirBinaryOp::Xor, ResolvedMem::ZeroPage(address)) => {
            emitter.emit_eor_zero_page(crate::codegen::ZeroPage::new(address))
        }
        _ => unsupported(ctx, routine, block, "binary op is not emit-ready"),
    }
}

fn emit_cmp_mem(mem: ResolvedMem, emitter: &mut TrackedEmitter) {
    match mem {
        ResolvedMem::Absolute(address) => emitter.emit_cmp_abs(address),
        ResolvedMem::OutputRelative(address) => {
            emitter.emit_cmp_abs(Absolute::output_relative(address))
        }
        ResolvedMem::ZeroPage(address) => {
            emitter.emit_cmp_zero_page(crate::codegen::ZeroPage::new(address))
        }
    }
}

fn emit_compare(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    dst: &MirCondDest,
    op: MirCompareOp,
    left: &MirValue,
    right: &MirValue,
    signed: bool,
    emitter: &mut TrackedEmitter,
) {
    match dst {
        MirCondDest::Flags => {
            if !signed
                && let (MirValue::Def(MirDef::Reg(MirReg::X)), MirValue::PointerCell(mem)) =
                    (left, right)
            {
                if let Some(mem) = ctx.layout.direct_mem(routine, mem) {
                    emitter.emit_cpx_abs(resolved_mem_absolute(mem));
                } else {
                    unsupported(ctx, routine, block, "compare right source is not placed");
                }
                return;
            }
            let _ = emit_compare_flags(ctx, routine, block, op, left, right, emitter);
        }
        MirCondDest::Temp(id) => {
            if signed {
                unsupported(ctx, routine, block, "signed compare temp is not emit-ready");
                return;
            }
            let dst_mem = MirMem::Spill {
                id: MirSpillId(id.0.saturating_mul(2)),
                offset: 0,
            };
            let Some(dst_mem) = ctx.layout.direct_mem(routine, &dst_mem) else {
                unsupported(
                    ctx,
                    routine,
                    block,
                    "compare temp destination is not placed",
                );
                return;
            };
            match compare_temp_plan(op, right) {
                Some(CompareTempPlan::Known(value)) => {
                    emitter.emit_lda_imm(u8::from(value));
                    emit_sta_mem(dst_mem, emitter);
                }
                Some(CompareTempPlan::Flags { test, right }) => {
                    let compare_op = compare_op_for_flag_test(&test);
                    if !emit_compare_flags(ctx, routine, block, compare_op, left, &right, emitter) {
                        return;
                    }
                    let Some(opcode) = branch_flag_opcode(test) else {
                        unsupported(ctx, routine, block, "compare flag test is not branchable");
                        return;
                    };
                    let base = format!(
                        "__mir6502_cmp_bool_{}_{}_{}",
                        routine.0,
                        block.0,
                        emitter.position()
                    );
                    let true_label = format!("{base}_true");
                    let done_label = format!("{base}_done");
                    emitter.emit_branch_label(opcode, true_label.clone(), SYNTHETIC_SPAN);
                    emitter.emit_lda_imm(0);
                    emitter.emit_jmp_label(done_label.clone(), SYNTHETIC_SPAN);
                    let _ = emitter.bind_label(true_label, SYNTHETIC_SPAN);
                    emitter.emit_lda_imm(1);
                    let _ = emitter.bind_label(done_label, SYNTHETIC_SPAN);
                    emit_sta_mem(dst_mem, emitter);
                }
                Some(CompareTempPlan::AnyFlags { tests, right }) => {
                    if !emit_compare_flags(
                        ctx,
                        routine,
                        block,
                        MirCompareOp::Eq,
                        left,
                        &right,
                        emitter,
                    ) {
                        return;
                    }
                    let Some(first_opcode) = branch_flag_opcode(tests[0].clone()) else {
                        unsupported(ctx, routine, block, "compare flag test is not branchable");
                        return;
                    };
                    let Some(second_opcode) = branch_flag_opcode(tests[1].clone()) else {
                        unsupported(ctx, routine, block, "compare flag test is not branchable");
                        return;
                    };
                    let base = format!(
                        "__mir6502_cmp_bool_{}_{}_{}",
                        routine.0,
                        block.0,
                        emitter.position()
                    );
                    let true_label = format!("{base}_true");
                    let done_label = format!("{base}_done");
                    emitter.emit_branch_label(first_opcode, true_label.clone(), SYNTHETIC_SPAN);
                    emitter.emit_branch_label(second_opcode, true_label.clone(), SYNTHETIC_SPAN);
                    emitter.emit_lda_imm(0);
                    emitter.emit_jmp_label(done_label.clone(), SYNTHETIC_SPAN);
                    let _ = emitter.bind_label(true_label, SYNTHETIC_SPAN);
                    emitter.emit_lda_imm(1);
                    let _ = emitter.bind_label(done_label, SYNTHETIC_SPAN);
                    emit_sta_mem(dst_mem, emitter);
                }
                None => unsupported(ctx, routine, block, "compare op is not emit-ready"),
            }
        }
    }
}

fn resolve_packed_real_addr(
    ctx: &MirEmitContext<'_>,
    routine: RoutineId,
    addr: &MirAddr,
) -> Option<ResolvedPackedRealAddr> {
    match addr {
        MirAddr::Direct(mem) => ctx
            .layout
            .direct_mem(routine, mem)
            .map(ResolvedPackedRealAddr::Direct),
        MirAddr::IndirectIndexedY { .. } | MirAddr::FixedIndirectIndexedY { .. } => {
            match ctx.layout.indexed_addr(routine, addr)? {
                ResolvedIndexedMem::IndirectY(zp) => Some(ResolvedPackedRealAddr::IndirectY(zp)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn emit_packed_real_lane_load(
    addr: ResolvedPackedRealAddr,
    offset: u16,
    emitter: &mut TrackedEmitter,
) {
    match addr {
        ResolvedPackedRealAddr::Direct(mem) => {
            emit_lda_mem(offset_resolved_mem(mem, offset), emitter)
        }
        ResolvedPackedRealAddr::IndirectY(zp) => {
            emitter.emit_ldy_imm(offset as u8);
            emitter.emit_lda_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(zp)));
        }
    }
}

fn emit_packed_real_lane_store(
    addr: ResolvedPackedRealAddr,
    offset: u16,
    emitter: &mut TrackedEmitter,
) {
    match addr {
        ResolvedPackedRealAddr::Direct(mem) => {
            emit_sta_mem(offset_resolved_mem(mem, offset), emitter)
        }
        ResolvedPackedRealAddr::IndirectY(zp) => {
            emitter.emit_ldy_imm(offset as u8);
            emitter.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(zp)));
        }
    }
}

fn emit_packed_real_copy(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    source: &MirAddr,
    destination: &MirAddr,
    source_offset: u16,
    destination_offset: u16,
    negate: bool,
    emitter: &mut TrackedEmitter,
) {
    let Some(source) = resolve_packed_real_addr(ctx, routine, source) else {
        unsupported(
            ctx,
            routine,
            block,
            "packed REAL copy source is not emit-ready",
        );
        return;
    };
    let Some(destination) = resolve_packed_real_addr(ctx, routine, destination) else {
        unsupported(
            ctx,
            routine,
            block,
            "packed REAL copy destination is not emit-ready",
        );
        return;
    };
    if (matches!(source, ResolvedPackedRealAddr::IndirectY(_))
        && source_offset.saturating_add(5) > u16::from(u8::MAX))
        || (matches!(destination, ResolvedPackedRealAddr::IndirectY(_))
            && destination_offset.saturating_add(5) > u16::from(u8::MAX))
    {
        unsupported(
            ctx,
            routine,
            block,
            "packed REAL indirect copy offset exceeds the 6502 Y range",
        );
        return;
    }

    match (source, destination) {
        (ResolvedPackedRealAddr::Direct(source), ResolvedPackedRealAddr::Direct(destination)) => {
            let source_start = resolved_mem_address(source).wrapping_add(source_offset);
            let destination_start =
                resolved_mem_address(destination).wrapping_add(destination_offset);
            let requires_forward_copy = destination_start < source_start
                && destination_start.saturating_add(6) > source_start;
            if requires_forward_copy {
                // Explicit absolute aliases can overlap in this direction. It
                // is rare, so retain the simple unrolled fallback rather than
                // making every direct copy pay for a larger forward loop.
                for lane in 0..6 {
                    emit_lda_mem(
                        offset_resolved_mem(source, source_offset.saturating_add(lane)),
                        emitter,
                    );
                    emit_sta_mem(
                        offset_resolved_mem(destination, destination_offset.saturating_add(lane)),
                        emitter,
                    );
                }
            } else {
                // The descending loop is safe for distinct ranges, exact
                // self-copies, and rightward overlap. It is the compact normal
                // path for typed REAL objects.
                let loop_label = format!(
                    "__mir6502_packed_real_copy_{}_{}_{}",
                    routine.0,
                    block.0,
                    emitter.position()
                );
                let source = x_indexed_resolved_mem(source, source_offset);
                let destination = x_indexed_resolved_mem(destination, destination_offset);
                emitter.emit_ldx_imm(5);
                bind_label(ctx, emitter, routine, Some(block), loop_label.clone());
                emit_lda_indexed(source, emitter);
                emit_sta_indexed(destination, emitter);
                emitter.emit_dex();
                emitter.emit_branch_label(opcode::BPL_REL, loop_label, SYNTHETIC_SPAN);
            }
        }
        _ => {
            // An indirect endpoint may alias any storage at runtime. Stage the
            // complete source before the first write. Two compact Y-indexed
            // loops retain overlap safety without six unrolled lane copies or
            // six simultaneously live compiler homes.
            let base = format!(
                "__mir6502_packed_real_stack_copy_{}_{}_{}",
                routine.0,
                block.0,
                emitter.position()
            );
            let load_loop = format!("{base}_load");
            let store_loop = format!("{base}_store");
            let (source, source_index) = y_indexed_packed_real_addr(source, source_offset);
            let source_end = source_index.wrapping_add(6);
            emitter.emit_ldy_imm(source_index);
            bind_label(ctx, emitter, routine, Some(block), load_loop.clone());
            emit_lda_indexed(source, emitter);
            emitter.emit_pha();
            emitter.emit_iny();
            emitter.emit_cpy_imm(source_end);
            emitter.emit_branch_label(opcode::BNE_REL, load_loop, SYNTHETIC_SPAN);

            let (destination, destination_index) =
                y_indexed_packed_real_addr(destination, destination_offset);
            emitter.emit_ldy_imm(destination_index.wrapping_add(5));
            bind_label(ctx, emitter, routine, Some(block), store_loop.clone());
            emitter.emit_pla();
            emit_sta_indexed(destination, emitter);
            emitter.emit_dey();
            if destination_index == 0 {
                emitter.emit_branch_label(opcode::BPL_REL, store_loop, SYNTHETIC_SPAN);
            } else {
                emitter.emit_cpy_imm(destination_index.wrapping_sub(1));
                emitter.emit_branch_label(opcode::BNE_REL, store_loop, SYNTHETIC_SPAN);
            }
        }
    }

    if !negate {
        return;
    }

    let base = format!(
        "__mir6502_packed_real_neg_{}_{}_{}",
        routine.0,
        block.0,
        emitter.position()
    );
    let toggle = format!("{base}_toggle");
    let done = format!("{base}_done");

    emit_packed_real_lane_load(destination, destination_offset, emitter);
    emitter.emit_and_imm(0x7F);
    emitter.emit_branch_label(opcode::BNE_REL, toggle.clone(), SYNTHETIC_SPAN);
    for lane in 1..6 {
        emit_packed_real_lane_load(destination, destination_offset + lane, emitter);
        emitter.emit_branch_label(opcode::BNE_REL, toggle.clone(), SYNTHETIC_SPAN);
    }

    // Normalize either spelling of zero to the canonical all-positive form.
    emit_packed_real_lane_load(destination, destination_offset, emitter);
    emitter.emit_and_imm(0x7F);
    emit_packed_real_lane_store(destination, destination_offset, emitter);
    emitter.emit_jmp_label(done.clone(), SYNTHETIC_SPAN);

    bind_label(ctx, emitter, routine, Some(block), toggle);
    emit_packed_real_lane_load(destination, destination_offset, emitter);
    emitter.emit_eor_imm(0x80);
    emit_packed_real_lane_store(destination, destination_offset, emitter);
    bind_label(ctx, emitter, routine, Some(block), done);
}

fn emit_packed_real_compare(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: MirCompareOp,
    emitter: &mut TrackedEmitter,
) {
    const FR0: u8 = 0xD4;
    const FR1: u8 = 0xE0;

    let base = format!(
        "__mir6502_packed_real_cmp_{}_{}_{}",
        routine.0,
        block.0,
        emitter.position()
    );
    let same_sign = format!("{base}_same_sign");
    let raw_less = format!("{base}_raw_less");
    let raw_greater = format!("{base}_raw_greater");
    let result_true = format!("{base}_true");
    let result_false = format!("{base}_false");
    let less = if packed_real_relation_matches(op, -1) {
        result_true.clone()
    } else {
        result_false.clone()
    };
    let equal = if packed_real_relation_matches(op, 0) {
        result_true.clone()
    } else {
        result_false.clone()
    };
    let greater = if packed_real_relation_matches(op, 1) {
        result_true.clone()
    } else {
        result_false.clone()
    };
    let done = format!("{base}_done");

    // Differing signs determine the result without inspecting the magnitude.
    emitter.emit_lda_zero_page(ZeroPage::new(FR0));
    emitter.emit_eor_zero_page(ZeroPage::new(FR1));
    emitter.emit_branch_label(opcode::BPL_REL, same_sign.clone(), SYNTHETIC_SPAN);
    emitter.emit_lda_zero_page(ZeroPage::new(FR0));
    emitter.emit_branch_label(opcode::BMI_REL, less.clone(), SYNTHETIC_SPAN);
    emitter.emit_jmp_label(greater.clone(), SYNTHETIC_SPAN);

    // Equal-sign Atari REAL values are lexicographically ordered by their six
    // packed bytes. Negative values use the reverse relation.
    bind_label(ctx, emitter, routine, Some(block), same_sign);
    for offset in 0..6u8 {
        emitter.emit_lda_zero_page(ZeroPage::new(FR0 + offset));
        emitter.emit_cmp_zero_page(ZeroPage::new(FR1 + offset));
        emitter.emit_branch_label(opcode::BCC_REL, raw_less.clone(), SYNTHETIC_SPAN);
        emitter.emit_branch_label(opcode::BNE_REL, raw_greater.clone(), SYNTHETIC_SPAN);
    }
    emitter.emit_jmp_label(equal.clone(), SYNTHETIC_SPAN);

    bind_label(ctx, emitter, routine, Some(block), raw_less);
    emitter.emit_lda_zero_page(ZeroPage::new(FR0));
    emitter.emit_branch_label(opcode::BMI_REL, greater.clone(), SYNTHETIC_SPAN);
    emitter.emit_jmp_label(less.clone(), SYNTHETIC_SPAN);

    bind_label(ctx, emitter, routine, Some(block), raw_greater);
    emitter.emit_lda_zero_page(ZeroPage::new(FR0));
    emitter.emit_branch_label(opcode::BMI_REL, less.clone(), SYNTHETIC_SPAN);
    emitter.emit_jmp_label(greater.clone(), SYNTHETIC_SPAN);

    bind_label(ctx, emitter, routine, Some(block), result_true);
    emitter.emit_lda_imm(1);
    emitter.emit_jmp_label(done.clone(), SYNTHETIC_SPAN);
    bind_label(ctx, emitter, routine, Some(block), result_false);
    emitter.emit_lda_imm(0);
    bind_label(ctx, emitter, routine, Some(block), done);
}

fn packed_real_relation_matches(op: MirCompareOp, relation: i8) -> bool {
    match op {
        MirCompareOp::Eq => relation == 0,
        MirCompareOp::Ne => relation != 0,
        MirCompareOp::Lt => relation < 0,
        MirCompareOp::Le => relation <= 0,
        MirCompareOp::Gt => relation > 0,
        MirCompareOp::Ge => relation >= 0,
    }
}

fn emit_compare_flags(
    ctx: &mut MirEmitContext<'_>,
    routine: RoutineId,
    block: MirBlockId,
    op: MirCompareOp,
    left: &MirValue,
    right: &MirValue,
    emitter: &mut TrackedEmitter,
) -> bool {
    if let Some(right) = const_u8(right) {
        match left {
            MirValue::Def(MirDef::Reg(MirReg::X)) => {
                emitter.emit_cpx_imm(right);
                return true;
            }
            MirValue::Def(MirDef::Reg(MirReg::Y)) => {
                emitter.emit_cpy_imm(right);
                return true;
            }
            _ => {}
        }
    }
    if !emit_value_to_a(ctx, routine, block, left, emitter) {
        unsupported(ctx, routine, block, "compare left source is not emit-ready");
        return false;
    }
    if let Some(right) = const_u8(right) {
        if matches!(op, MirCompareOp::Eq | MirCompareOp::Ne) {
            emitter.emit_cmp_imm_for_z_branch(right);
        } else {
            emitter.emit_cmp_imm(right);
        }
        true
    } else if let MirValue::PointerCell(mem) = right {
        match ctx.layout.direct_mem(routine, mem) {
            Some(mem) => {
                emit_cmp_mem(mem, emitter);
                true
            }
            None => {
                unsupported(ctx, routine, block, "compare right source is not placed");
                false
            }
        }
    } else {
        unsupported(
            ctx,
            routine,
            block,
            "compare right source is not emit-ready",
        );
        false
    }
}

fn compare_op_for_flag_test(test: &MirFlagTest) -> MirCompareOp {
    match test {
        MirFlagTest::ZSet => MirCompareOp::Eq,
        MirFlagTest::ZClear => MirCompareOp::Ne,
        MirFlagTest::CSet => MirCompareOp::Ge,
        MirFlagTest::CClear => MirCompareOp::Lt,
        _ => MirCompareOp::Eq,
    }
}

enum CompareTempPlan {
    Flags {
        test: MirFlagTest,
        right: MirValue,
    },
    AnyFlags {
        tests: [MirFlagTest; 2],
        right: MirValue,
    },
    Known(bool),
}

fn compare_temp_plan(op: MirCompareOp, right: &MirValue) -> Option<CompareTempPlan> {
    match op {
        MirCompareOp::Eq => Some(CompareTempPlan::Flags {
            test: MirFlagTest::ZSet,
            right: right.clone(),
        }),
        MirCompareOp::Ne => Some(CompareTempPlan::Flags {
            test: MirFlagTest::ZClear,
            right: right.clone(),
        }),
        MirCompareOp::Lt => Some(CompareTempPlan::Flags {
            test: MirFlagTest::CClear,
            right: right.clone(),
        }),
        MirCompareOp::Ge => Some(CompareTempPlan::Flags {
            test: MirFlagTest::CSet,
            right: right.clone(),
        }),
        MirCompareOp::Le => {
            if let Some(value) = const_u8(right) {
                value
                    .checked_add(1)
                    .map_or(Some(CompareTempPlan::Known(true)), |next| {
                        Some(CompareTempPlan::Flags {
                            test: MirFlagTest::CClear,
                            right: MirValue::ConstU8(next),
                        })
                    })
            } else {
                Some(CompareTempPlan::AnyFlags {
                    tests: [MirFlagTest::CClear, MirFlagTest::ZSet],
                    right: right.clone(),
                })
            }
        }
        MirCompareOp::Gt => {
            let value = const_u8(right)?;
            value
                .checked_add(1)
                .map_or(Some(CompareTempPlan::Known(false)), |next| {
                    Some(CompareTempPlan::Flags {
                        test: MirFlagTest::CSet,
                        right: MirValue::ConstU8(next),
                    })
                })
        }
    }
}

fn inverted_branch_opcode(cond: &MirCond) -> Option<u8> {
    branch_flag_test(cond)
        .and_then(invert_branch_flag_test)
        .and_then(branch_flag_opcode)
}

pub(super) fn branch_cond_opcode(cond: &MirCond) -> Option<u8> {
    branch_flag_test(cond).and_then(branch_flag_opcode)
}

fn branch_flag_test(cond: &MirCond) -> Option<MirFlagTest> {
    match cond {
        MirCond::FlagTest(test)
        | MirCond::FusedCompare {
            flag_test: test, ..
        } => Some(test.clone()),
        MirCond::Deferred | MirCond::BoolValue(_) | MirCond::AnyFlagTest(_) => None,
    }
}

fn branch_flag_opcode(test: MirFlagTest) -> Option<u8> {
    match test {
        MirFlagTest::ZSet => Some(opcode::BEQ_REL),
        MirFlagTest::ZClear => Some(opcode::BNE_REL),
        MirFlagTest::CSet => Some(opcode::BCS_REL),
        MirFlagTest::CClear => Some(opcode::BCC_REL),
        MirFlagTest::NSet => Some(opcode::BMI_REL),
        MirFlagTest::NClear => Some(opcode::BPL_REL),
        MirFlagTest::VSet => Some(opcode::BVS_REL),
        MirFlagTest::VClear => Some(opcode::BVC_REL),
    }
}

fn invert_branch_flag_test(test: MirFlagTest) -> Option<MirFlagTest> {
    match test {
        MirFlagTest::ZSet => Some(MirFlagTest::ZClear),
        MirFlagTest::ZClear => Some(MirFlagTest::ZSet),
        MirFlagTest::CSet => Some(MirFlagTest::CClear),
        MirFlagTest::CClear => Some(MirFlagTest::CSet),
        MirFlagTest::NSet => Some(MirFlagTest::NClear),
        MirFlagTest::NClear => Some(MirFlagTest::NSet),
        MirFlagTest::VSet => Some(MirFlagTest::VClear),
        MirFlagTest::VClear => Some(MirFlagTest::VSet),
    }
}

fn const_u8(value: &MirValue) -> Option<u8> {
    match value {
        MirValue::ConstU8(value) => Some(*value),
        MirValue::ConstU16(value) if *value <= 0x00FF => Some(*value as u8),
        _ => None,
    }
}

fn global_object_size(storage_size: u16, init: Option<&MirGlobalInit>) -> u16 {
    init.map_or(storage_size, |init| init.object_size(storage_size))
}

fn slot_size(slot: &MirStorageSlot) -> u16 {
    slot.init.as_ref().map_or(slot.storage_size, |init| {
        init.object_size(slot.storage_size)
    })
}

fn current_address(ctx: &MirEmitContext<'_>, emitter: &TrackedEmitter) -> u16 {
    ctx.origin.saturating_add(emitter.position() as u16)
}

fn storage_symbol(
    name: String,
    scope: CodegenSymbolScope,
    kind: CodegenSymbolKind,
    placement: Option<MirStoragePlacement>,
) -> Option<CodegenStorageSymbol> {
    match placement? {
        MirStoragePlacement::Absolute { address, size, .. } | MirStoragePlacement::ZeroPage { address, size } => Some(CodegenStorageSymbol {
            name,
            scope,
            kind,
            address,
            size,
            address_space: CodegenAddressSpace::Absolute,
            pointee_size: None,
            array: None,
            signed: false,
        }),
        MirStoragePlacement::Unresolved => None,
    }
}

/// Publish declared storage from authoritative placement, independently of
/// whether a current instruction still references its first byte.
fn source_storage_ranges(mir: &MirProgram, layout: &MirObjectLayout) -> Option<Vec<super::analysis::record_bases::SourceStorage>> {
    use super::analysis::record_bases::{SourceBinding, SourceObject, SourceStorage};
    let mut ranges = Vec::new();
    let mut add = |object, binding, offset, placement: MirStoragePlacement, backing: u16| -> Option<()> {
        let (MirStoragePlacement::Absolute { address, size, .. } | MirStoragePlacement::ZeroPage { address, size }) = placement else {
            return None;
        };
        ranges.push(SourceStorage { object, binding, offset,
            address: address.checked_sub(backing)?, bytes: size.checked_add(backing)? });
        Some(())
    };
    for g in &mir.globals {
        add(SourceObject::Global(g.id), None, 0, *layout.globals.get(&g.id)?,
            g.init.as_ref().and_then(global_descriptor_backing_size).unwrap_or(0))?;
    }
    for s in &mir.statics {
        add(SourceObject::Static(s.id), None, 0, *layout.statics.get(&s.id)?, 0)?;
    }
    for r in &mir.routines {
        for s in r.frame.params.iter().chain(&r.frame.locals) {
            let object = SourceObject::Routine { owner: r.id, slot: s.id, base: s.base.clone() };
            let binding = match s.base {
                MirStorageBase::Param(id) => r.frame.parameter_home(id).cloned().map(SourceBinding::Parameter),
                MirStorageBase::Local(id) => r.frame.local_home(id).cloned().map(SourceBinding::Local),
                _ => None,
            };
            if let MirStorageBase::Param(id) = s.base
                && matches!(r.frame.parameter_home(id), Some(crate::mir6502::ir::MirParamHome::Lanes(_)))
            {
                for offset in 0..s.storage_size {
                    if let Some(placement) = layout.routine_storage.get(&r.id)?.param_lanes.get(&(id, offset)) {
                        add(object.clone(), binding.clone(), offset, *placement, 0)?;
                    }
                }
                continue;
            }
            if let MirStorageBase::Param(id) = s.base
                && !r.frame.parameter_has_memory(id) { continue; }
            if !matches!(s.base, MirStorageBase::ParamAbiOnly(_)) {
                add(object, binding, s.offset, routine_slot_placement(layout, r.id, s)?,
                    s.init.as_ref().and_then(slot_descriptor_backing_size).unwrap_or(0))?;
            }
        }
    }
    Some(ranges)
}

fn routine_slot_placement(
    layout: &MirObjectLayout,
    routine: RoutineId,
    slot: &MirStorageSlot,
) -> Option<MirStoragePlacement> {
    let storage = layout.routine_storage.get(&routine)?;
    match slot.base {
        MirStorageBase::Param(id) => storage.params.get(&id).copied(),
        MirStorageBase::ParamAbiOnly(_) => None,
        MirStorageBase::Local(id) => storage.locals.get(&id).copied(),
        MirStorageBase::LocalAlias { id, .. } => storage.locals.get(&id).copied(),
        MirStorageBase::Spill(id) => storage.spills.get(&id).copied(),
        MirStorageBase::Absolute(address) => Some(MirStoragePlacement::Absolute {
            address: address.saturating_add(slot.offset),
            size: slot_size(slot),
            output_relative: false,
        }),
        MirStorageBase::Global(id) => layout.globals.get(&id).copied(),
        MirStorageBase::Static(id) => layout.statics.get(&id).copied(),
    }
}

fn routine_slot_name(slot: &MirStorageSlot) -> String {
    if let Some(name) = &slot.name {
        return name.clone();
    }
    match slot.base {
        MirStorageBase::Param(id) | MirStorageBase::ParamAbiOnly(id) => {
            format!("p{}", id.0)
        }
        MirStorageBase::Local(id) => format!("l{}", id.0),
        MirStorageBase::LocalAlias { id, .. } => format!("l{}", id.0),
        MirStorageBase::Spill(id) => format!("spill{}", id.0),
        MirStorageBase::Global(id) => format!("g{}", id.0),
        MirStorageBase::Static(id) => format!("s{}", id.0),
        MirStorageBase::Absolute(address) => format!("abs_{address:04X}"),
    }
}

fn global_label(id: SymbolId) -> String {
    format!("mir6502:global:{}", id.0)
}

fn static_label(id: SymbolId) -> String {
    format!("mir6502:static:{}", id.0)
}

fn routine_slot_label(routine: RoutineId, slot: &MirStorageSlot) -> String {
    let identity = match slot.base {
        MirStorageBase::Param(id) | MirStorageBase::ParamAbiOnly(id) => format!("p{}", id.0),
        MirStorageBase::Local(id) | MirStorageBase::LocalAlias { id, .. } => {
            format!("l{}", id.0)
        }
        MirStorageBase::Spill(id) => format!("spill{}", id.0),
        MirStorageBase::Global(id) => format!("g{}", id.0),
        MirStorageBase::Static(id) => format!("s{}", id.0),
        MirStorageBase::Absolute(address) => format!("abs_{address:04X}"),
    };
    format!("mir6502:r{}:slot:{identity}", routine.0)
}

fn routine_label(routine: RoutineId) -> String {
    format!("mir6502:r{}:entry", routine.0)
}

fn block_label(routine: RoutineId, block: MirBlockId) -> String {
    format!("mir6502:r{}:b{}", routine.0, block.0)
}

fn normalize_machine_name(name: &str) -> String {
    name.chars()
        .filter(|ch| !matches!(ch, '_' | '-' | ' '))
        .flat_map(char::to_uppercase)
        .collect()
}

fn unsupported(ctx: &mut MirEmitContext<'_>, routine: RoutineId, block: MirBlockId, message: &str) {
    unsupported_message(
        Some(format!("r{}", routine.0)),
        Some(format!("b{}", block.0)),
        message,
        &mut ctx.diagnostics,
    );
}

fn unsupported_message(
    routine: Option<String>,
    block: Option<String>,
    message: &str,
    diagnostics: &mut Vec<MirDiagnostic>,
) {
    diagnostics.push(MirDiagnostic {
        routine,
        block,
        message: message.to_string(),
    });
}

#[cfg(test)]
#[path = "relocation_tests.rs"]
mod relocation_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn induction_carrier_primitives_emit_native_x_opcodes() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emitter.emit_inx();
        emitter.emit_cpx_imm(0xfe);
        emitter.emit_cmp_abs_x(Absolute::new(0x4000));

        assert_eq!(
            emitter.finish().expect("carrier sequence emits"),
            [
                opcode::INX,
                opcode::CPX_IMM,
                0xfe,
                opcode::CMP_ABS_X,
                0x00,
                0x40
            ]
        );
    }

    #[test]
    fn direct_cpx_preserves_a_and_keeps_relocatable_operands_wide() {
        use crate::mir6502::analysis::effects::classify_op;

        let mir = MirProgram {
            statics: vec![], globals: vec![], routines: vec![],
            machine_blocks: vec![], runtime_helpers: vec![],
        };
        let mut ctx = MirEmitContext::with_layout(
            &mir, 0x3000, MirObjectLayout::default(), MirBranchRelaxationPlan::default(),
        );
        let mut emitter = TrackedEmitter::with_origin(0x3000);
        let left = MirValue::Def(MirDef::Reg(MirReg::X));
        for address in [0x00ff, 0x0100] {
            let right = MirValue::PointerCell(MirMem::Absolute(address));
            let effects = classify_op(&MirOp::Compare {
                dst: MirCondDest::Flags,
                left: left.clone(),
                right: right.clone(),
                op: MirCompareOp::Ge,
                width: MirWidth::Byte,
                signed: false,
            });
            assert!(effects.reads_reg(MirReg::X));
            assert!(!effects.may_clobber_reg_compat(MirReg::A));
            assert!(!effects.may_clobber_reg_compat(MirReg::X));
            let flags = effects.machine.flag_writes;
            assert!(flags.n && flags.z && flags.c && !flags.v);
            emit_compare(
                &mut ctx, RoutineId(0), MirBlockId(0), &MirCondDest::Flags,
                MirCompareOp::Ge, &left, &right, false, &mut emitter,
            );
        }
        emitter.emit_cpx_abs(Absolute::output_relative(0x3010));
        let out = emitter.finish_with_relocations().unwrap();
        assert!(ctx.diagnostics.is_empty());
        assert_eq!(out.bytes, [0xe4, 0xff, 0xec, 0, 1, 0xec, 0x10, 0x30]);
        assert_eq!(out.relocations.len(), 1);
        assert_eq!(out.relocations[0].value_offset, 6);
        assert_eq!(out.relocations[0].kind, CodegenRelocationKind::Word16);
    }

    #[test]
    fn cross_index_loads_keep_absolute_width_and_relocation() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);
        emitter.emit_ldx_abs_y(Absolute::new(0xfe));
        emitter.emit_ldy_abs_x(AbsoluteX::from_absolute(Absolute::output_relative(0x30ff)));
        emitter.emit_ldx_abs_y(Absolute::output_relative(0x3070));
        let out = emitter.finish_with_relocations().unwrap();
        assert_eq!(out.bytes, [0xbe, 0xfe, 0, 0xbc, 0xff, 0x30, 0xbe, 0x70, 0x30]);
        assert_eq!(out.relocations.len(), 2);
        for (r, offset) in out.relocations.iter().zip([4, 7]) {
            assert_eq!(r.value_offset, offset);
            assert_eq!(r.kind, CodegenRelocationKind::Word16);
        }
    }

    #[test]
    fn indexed_logic_keeps_absolute_width_and_relocation() {
        let mir = MirProgram {
            statics: vec![], globals: vec![], routines: vec![],
            machine_blocks: vec![], runtime_helpers: vec![],
        };
        let mut ctx = MirEmitContext::with_layout(
            &mir, 0x3000, MirObjectLayout::default(), MirBranchRelaxationPlan::default(),
        );
        let mut emitter = TrackedEmitter::with_origin(0x3000);
        for (op, source) in [
            (MirBinaryOp::And, ResolvedMem::ZeroPage(0xfe)),
            (MirBinaryOp::Or, ResolvedMem::OutputRelative(0x3010)),
        ] {
            emit_carry(None, op, &mut emitter);
            emit_binary_direct_indexed_byte(
                &mut ctx, RoutineId(0), MirBlockId(0), op, source, MirReg::X, &mut emitter,
            );
        }
        let out = emitter.finish_with_relocations().unwrap();
        assert!(ctx.diagnostics.is_empty());
        assert_eq!(out.bytes, [0x3d, 0xfe, 0, 0x1d, 0x10, 0x30]);
        assert_eq!(out.relocations.len(), 1);
        assert_eq!(out.relocations[0].value_offset, 4);
        assert_eq!(out.relocations[0].kind, CodegenRelocationKind::Word16);
    }

    #[test]
    fn byte_shift_with_previous_carry_emits_accumulator_rotate() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: Vec::new(),
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };
        let mut ctx = MirEmitContext::with_layout(
            &mir,
            0x3000,
            MirObjectLayout::default(),
            MirBranchRelaxationPlan::default(),
        );
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_binary_imm(
            &mut ctx,
            RoutineId(0),
            MirBlockId(0),
            MirBinaryOp::Lsh,
            1,
            Some(MirCarryIn::FromPrevious),
            &mut emitter,
        );
        emit_binary_imm(
            &mut ctx,
            RoutineId(0),
            MirBlockId(0),
            MirBinaryOp::Rsh,
            1,
            Some(MirCarryIn::FromPrevious),
            &mut emitter,
        );

        assert_eq!(
            emitter.finish().expect("rotate sequence emits"),
            [opcode::ROL_A, opcode::ROR_A]
        );
        assert!(ctx.diagnostics.is_empty());
    }

    #[test]
    fn packed_real_relation_mapping_covers_all_compare_predicates() {
        let cases = [
            (MirCompareOp::Eq, [false, true, false]),
            (MirCompareOp::Ne, [true, false, true]),
            (MirCompareOp::Lt, [true, false, false]),
            (MirCompareOp::Le, [true, true, false]),
            (MirCompareOp::Gt, [false, false, true]),
            (MirCompareOp::Ge, [false, true, true]),
        ];

        for (op, expected) in cases {
            assert_eq!(
                [
                    packed_real_relation_matches(op, -1),
                    packed_real_relation_matches(op, 0),
                    packed_real_relation_matches(op, 1),
                ],
                expected,
                "{op:?}"
            );
        }
    }

    #[test]
    fn initialized_array_machine_symbol_names_its_data_backing() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: vec![super::super::ir::MirGlobal {
                id: SymbolId(0),
                name: "TABLE".to_string(),
                kind: "card array".to_string(),
                width: Some(MirWidth::Word),
                storage_size: 2,
                backing: MirGlobalBacking::Ordinary { offset: 0 },
                init: Some(MirGlobalInit::Descriptor {
                    backing: super::super::ir::MirDataBacking {
                        owner: SymbolId(0),
                        image: MirDataImage {
                            bytes: vec![0x34, 0x12],
                            relocations: Vec::new(),
                        },
                        zero_fill: 0,
                        section: "test.backing".to_string(),
                    },
                    descriptor_size: 2,
                    size_word: None,
                    mutable: true,
                    section: "test.descriptor".to_string(),
                }),
            }],
            routines: Vec::new(),
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };
        let mut diagnostics = Vec::new();

        let layout = MirObjectLayout::new(&mir, 0x3000, None, &mut diagnostics);

        assert!(diagnostics.is_empty());
        assert!(matches!(
            layout.machine_symbol(RoutineId(0), "TABLE"),
            Some(MirMachineSymbol::OutputRelative(0x3000))
        ));
        assert_eq!(layout.global_address(SymbolId(0)), Some(0x3002));
        assert_eq!(
            layout.inline_asm_memory_address(
                &mir,
                RoutineId(0),
                &MirMem::Global {
                    id: SymbolId(0),
                    offset: 0,
                },
            ),
            Some(Absolute::output_relative(0x3000))
        );
    }

    #[test]
    fn dual_indirect_byte_compare_emits_one_shared_y_offset() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_indirect_byte_compare(0xAE, 0xAC, 3, &mut emitter);

        assert_eq!(
            emitter.finish().expect("comparison sequence emits"),
            [opcode::LDY_IMM, 3, 0xB1, 0xAE, 0xD1, 0xAC]
        );
    }

    #[test]
    fn pointer_indirect_byte_offset_emits_one_carry_chain() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_offset_pointer_by_indirect_byte(
            MirBinaryOp::Add,
            ResolvedMem::ZeroPage(0xAC),
            0xAE,
            3,
            &mut emitter,
        );

        assert_eq!(
            emitter.finish().expect("pointer offset sequence emits"),
            [
                opcode::LDY_IMM,
                3,
                opcode::LDA_ZP,
                0xAE,
                opcode::CLC,
                opcode::ADC_IZY,
                0xAE,
                opcode::STA_ZP,
                0xAC,
                opcode::LDA_ZP,
                0xAF,
                opcode::ADC_IMM,
                0,
                opcode::STA_ZP,
                0xAD,
            ]
        );
    }

    #[test]
    fn indirect_word_copy_reads_both_bytes_before_writing_destination() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_copy_indirect_word_body(0xAC, 0xAA, 3, &mut emitter);

        assert_eq!(
            emitter.finish().expect("word-copy sequence emits"),
            [
                opcode::LDA_IZY,
                0xAC,
                opcode::PHA,
                opcode::INY,
                opcode::LDA_IZY,
                0xAC,
                opcode::TAX,
                opcode::PLA,
                opcode::LDY_IMM,
                3,
                opcode::STA_IZY,
                0xAA,
                opcode::TXA,
                opcode::INY,
                opcode::STA_IZY,
                0xAA,
            ]
        );
    }

    #[test]
    fn direct_to_indirect_word_copy_reads_both_bytes_before_writing_destination() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_copy_direct_word_to_indirect(ResolvedMem::Absolute(0x4000), 0xAC, 2, &mut emitter);

        assert_eq!(
            emitter.finish().expect("direct word-copy sequence emits"),
            [
                opcode::LDA_ABS,
                0x00,
                0x40,
                opcode::TAX,
                opcode::LDA_ABS,
                0x01,
                0x40,
                opcode::PHA,
                opcode::TXA,
                opcode::LDY_IMM,
                2,
                opcode::STA_IZY,
                0xAC,
                opcode::PLA,
                opcode::INY,
                opcode::STA_IZY,
                0xAC,
            ]
        );
    }

    #[test]
    fn absolute_word_subtraction_reads_all_operands_before_indirect_writes() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_absolute_word_sub_to_indirect(
            ResolvedMem::Absolute(0x4000),
            ResolvedMem::ZeroPage(0xE0),
            0xAC,
            2,
            &mut emitter,
        );

        assert_eq!(
            emitter
                .finish()
                .expect("ordered word-subtraction sequence emits"),
            [
                opcode::LDA_ABS,
                0x00,
                0x40,
                opcode::SEC,
                opcode::SBC_ZP,
                0xE0,
                opcode::PHA,
                opcode::LDA_ABS,
                0x01,
                0x40,
                opcode::SBC_ZP,
                0xE1,
                opcode::TAX,
                opcode::PLA,
                opcode::LDY_IMM,
                2,
                opcode::STA_IZY,
                0xAC,
                opcode::TXA,
                opcode::INY,
                opcode::STA_IZY,
                0xAC,
            ]
        );
    }

    #[test]
    fn indirect_byte_range_reads_every_byte_before_fixed_zp_writes() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_copy_indirect_bytes_to_fixed_zp(
            0xAC,
            0xFC,
            &[
                MirFixedZpSlot(0xA4),
                MirFixedZpSlot(0xA5),
                MirFixedZpSlot(0xA6),
                MirFixedZpSlot(0xA7),
            ],
            &mut emitter,
        );

        assert_eq!(
            emitter.finish().expect("bounded byte-copy sequence emits"),
            [
                opcode::LDY_IMM,
                0xFC,
                opcode::LDA_IZY,
                0xAC,
                opcode::PHA,
                opcode::INY,
                opcode::LDA_IZY,
                0xAC,
                opcode::PHA,
                opcode::INY,
                opcode::LDA_IZY,
                0xAC,
                opcode::PHA,
                opcode::INY,
                opcode::LDA_IZY,
                0xAC,
                opcode::PHA,
                opcode::PLA,
                opcode::STA_ZP,
                0xA7,
                opcode::PLA,
                opcode::STA_ZP,
                0xA6,
                opcode::PLA,
                opcode::STA_ZP,
                0xA5,
                opcode::PLA,
                opcode::STA_ZP,
                0xA4,
            ]
        );
    }

    #[test]
    fn indirect_word_compound_reads_both_lanes_before_target_writes() {
        let mut emitter = TrackedEmitter::with_origin(0x3000);

        emit_indirect_word_compound(MirBinaryOp::Add, 0xAA, 0xAC, 3, &mut emitter);

        assert_eq!(
            emitter.finish().expect("word-compound sequence emits"),
            [
                opcode::LDY_IMM,
                3,
                opcode::LDA_IZY,
                0xAA,
                opcode::CLC,
                opcode::ADC_IZY,
                0xAC,
                opcode::STA_ZP,
                0xAE,
                opcode::INY,
                opcode::LDA_IZY,
                0xAA,
                opcode::ADC_IZY,
                0xAC,
                opcode::STA_ZP,
                0xAF,
                opcode::LDA_ZP,
                0xAE,
                opcode::DEY,
                opcode::STA_IZY,
                0xAA,
                opcode::LDA_ZP,
                0xAF,
                opcode::INY,
                opcode::STA_IZY,
                0xAA,
            ]
        );
    }

    #[test]
    fn scale_twelve_uses_two_adds_and_three_shifts() {
        let plan = constant_scale_plan(12);
        assert_eq!(
            plan,
            [
                ConstantScaleStep::Shift,
                ConstantScaleStep::Shift,
                ConstantScaleStep::Add,
                ConstantScaleStep::Shift,
                ConstantScaleStep::Add,
            ]
        );
        assert!(constant_scale_plan_is_profitable(12, &plan));
    }

    #[test]
    fn constant_scale_plans_match_wrapping_word_multiplication() {
        for scale in [3u8, 4, 5, 7, 12, 16, 31, 64, 127, 255] {
            let plan = constant_scale_plan(scale);
            assert!(constant_scale_plan_is_profitable(scale, &plan));
            for index in 0..=u16::MAX {
                let mut shifted = index;
                let mut result = 0u16;
                for step in &plan {
                    match step {
                        ConstantScaleStep::Shift => shifted = shifted.wrapping_shl(1),
                        ConstantScaleStep::Add => result = result.wrapping_add(shifted),
                    }
                }
                let expected = index.wrapping_mul(u16::from(scale));
                assert_eq!(result, expected);
                for base in [0u16, 0x00ff, 0xff00, 0xffff] {
                    assert_eq!(base.wrapping_add(result), base.wrapping_add(expected));
                }
            }
        }
    }

    #[test]
    fn unprofitable_constant_scale_plan_keeps_the_fallback_available() {
        assert!(!constant_scale_plan_is_profitable(
            3,
            &[ConstantScaleStep::Shift; 10]
        ));
    }
}

#[cfg(test)]
#[test]
fn goal_extent_includes_deferred_storage_and_checks_overflow() {
    let mut plan = MirLayoutPlan::default();
    plan.push(MirSegmentKind::DeferredData, 0xff00, 256);
    plan.push(MirSegmentKind::Code, 0x4000, 27);
    assert_eq!(plan.checked_end(0x4000), Some(65536));
    plan.push(MirSegmentKind::DeferredData, 0xffff, 2);
    assert_eq!(plan.checked_end(0x4000), None);
}
