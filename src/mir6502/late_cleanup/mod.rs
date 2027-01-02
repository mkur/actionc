//! Terminal store/producer cleanup and preservation of selected late decisions.
pub(super) mod preservation;
mod branching;
mod byte;
mod indirect_stores;
mod caller_captures;
mod entry;
mod direct_parameters;
mod producers;
mod scoped;
pub(in crate::mir6502) mod row_reads;
pub(in crate::mir6502) use scoped::MaskedReads;
use super::parameter_homes::InvocationHomes;
mod pruning;
mod register_reuse;
pub(super) use register_reuse::guarded_word_input;

use super::{
    LateProgram, Mir6502Config, MirDiagnostic, PreEmission, RewriteInput,
    analysis::{
        address_ranges::MirAddressRanges,
        effects::classify_op,
        known_callees::{MirKnownCalleeSummaries, MirKnownMemoryReads, MirKnownMemoryWrites,
            machine_storage_observations},
        record_bases::MirPhysicalMemory,
        storage_ownership::{StorageOwnership, StorageRole},
    },
    emit,
    ir::*,
    materialize::peepholes,
    rewrite::driver::MirPostHomeRewriteDriver,
    trace::Trace,
};
use preservation::{Family, Preservation};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq)]
enum Declined {
    NoDeadStores,
    NoDeadDefinitions,
    UntrackedDecision,
    Analysis,
    ObservableAlias,
    InvalidChange,
    Verification,
    CalleeContract,
    CandidateEmission,
    DeletionReplay,
    EarlierDecision(Family),
    Cost,
}

struct Measurement {
    storage_layout: Option<emit::MirStorageLayoutProof>,
    memory: MirPhysicalMemory,
    image_bytes: usize,
    instruction_bytes: BTreeMap<RoutineId, usize>,
}

/// One converged layout supplies every placement/cost consumer. There are no
/// separate physical-map or load-image probes hidden inside the transaction.
fn measure(
    program: &MirProgram,
    references: &[&MirProgram],
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Result<Measurement, Vec<MirDiagnostic>> {
    measure_input(&PreEmission::new(program, origin), references, runtime, trace)
}

fn measure_input(
    input: &PreEmission<'_>,
    references: &[&MirProgram],
    _runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Result<Measurement, Vec<MirDiagnostic>> {
    let t = trace.child("emission-request", "late-cleanup-cost-and-layout");
    let (summary, image_bytes) = if trace.planned {
        emit::cleanup_plan(input, references, &t)?
    } else {
        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(input.origin());
        let summary = emit::emit_input(input, &mut emitter, true, references, &t)?;
        let emission = emitter.finish_with_relocations().map_err(|errors| {
            errors
                .into_iter()
                .map(|e| MirDiagnostic {
                    routine: None,
                    block: None,
                    message: e.message,
                })
                .collect::<Vec<_>>()
        })?;
        (summary, crate::codegen::load_file_len(emission.bytes.len()) + emission.additional.encoded_len())
    };

    let mut memory = summary.physical_memory.clone();
    memory.protect_execution_ranges(
        summary
            .source_ranges
            .iter()
            .map(|r| (r.start, r.end))
            .collect(),
    );
    let mut instruction_bytes = BTreeMap::new();
    for (id, _, range) in &summary.block_ranges {
        *instruction_bytes.entry(*id).or_default() += range.len();
    }
    let storage_layout = summary.storage_layout.clone();
    Ok(Measurement {
        storage_layout,
        memory,
        instruction_bytes,
        image_bytes,
    })
}

/// Both terminal transactions accept only measured packaged savings. Routine
/// instruction changes remain diagnostic; local growth can yield a net saving.
fn improves_cost(old: &Measurement, new: &Measurement) -> bool {
    new.image_bytes < old.image_bytes
}

fn observable_reads(program: &MirProgram, memory: &MirPhysicalMemory) -> Vec<(Option<u16>, u16)> {
    read_aliases(program, memory, false)
}

pub(in crate::mir6502) struct PointerReads {
    capture_body: Option<RoutineId>,
    sites: Vec<ReadObservation>,
    other: Vec<(Option<u16>, u16)>,
    unresolved_buffer_read: bool,
}

impl PointerReads {
    pub(in crate::mir6502) fn ranges(&self) -> impl Iterator<Item=(Option<u16>, u16)> + '_ {
        self.sites.iter().map(|r| (r.address, r.bytes)).chain(self.other.iter().copied())
    }
}

/// Preserve individual read sites for rewrites which consume a named local.
pub(super) fn scratch_read_aliases(
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    trace: &Trace,
) -> PointerReads {
    let (mut reads, capture_bytes) = pointer_reads(program, memory, trace);
    if capture_bytes > 3 {
        reads.other.push((Some(0xa3), capture_bytes - 3));
    }
    reads
}

// Keep the known incoming argument range separate only for consumers
// which can prove the lifetime of those bytes at every incoming call.
fn pointer_reads(
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    trace: &Trace,
) -> (PointerReads, u16) {
    use super::runtime_contracts::observations::{Consumer, Observations};
    let coverage = Observations::collect(program, Consumer::PointerReads, trace);
    let (sites, unresolved_buffer_read) = collect_reads(program, memory, true, coverage.capture_body);
    let mut reads = Vec::new();
    if coverage.unknown_capture {
        reads.push((None, 1));
    } else if coverage.capture_bytes != 0 {
        reads.push((Some(0x100), 0x100));
    }
    for routine in &program.routines {
        for block in &routine.blocks {
            let effects = super::analysis::effects::classify_terminator(&block.terminator);
            reads.extend(effects.memory.reads.iter().map(|mem| (memory.address(routine.id, mem), 1)));
        }
    }
    reads.extend(
        super::analysis::known_callees::native_numeric_observations(program)
            .into_iter()
            .map(|(address, bytes)| (Some(address), bytes)),
    );
    let aliases = PointerReads {
        sites,
        other: reads,
        capture_body: coverage.capture_body,
        unresolved_buffer_read,
    };
    (aliases, coverage.capture_bytes)
}

// A decoded operand has a known owner but no individual MIR site.
// Buffer spans, unavailable inventories and transitive summaries cannot
// establish that the access belongs to a specific instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObservationOrigin {
    Operation(super::analysis::sites::MirSite),
    MachineOperand,
    Unscoped,
}

#[derive(Debug)]
struct ReadObservation {
    owner: RoutineId,
    origin: ObservationOrigin,
    mem: Option<MirMem>,
    address: Option<u16>,
    bytes: u16,
}

impl ReadObservation {
    fn site(&self) -> Option<super::analysis::sites::MirSite> {
        match self.origin {
            ObservationOrigin::Operation(site) => Some(site),
            ObservationOrigin::MachineOperand | ObservationOrigin::Unscoped => None,
        }
    }
}

fn read_aliases(program: &MirProgram, memory: &MirPhysicalMemory, scratch_lifetimes: bool) -> Vec<(Option<u16>, u16)> {
    read_observations(program, memory, scratch_lifetimes).into_iter()
        .map(|r| (r.address, r.bytes)).collect()
}

fn read_observations(
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    scratch_lifetimes: bool,
) -> Vec<ReadObservation> {
    collect_reads(program, memory, scratch_lifetimes, None).0
}

fn collect_reads(
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    scratch_lifetimes: bool,
    capture_body: Option<RoutineId>,
) -> (Vec<ReadObservation>, bool) {
    let ownership = StorageOwnership::new(program);
    let mut reads = Vec::new();
    for r in &program.routines {
        for (site, op) in r.blocks.iter().flat_map(|b| b.ops.iter().enumerate().map(move |(op_index, op)|
            (super::analysis::sites::MirSite::Op { block: b.id, op_index }, op))) {
            let effects = classify_op(op);
            if scratch_lifetimes {
                for home in effects.addresses.pair_reads {
                    if let super::analysis::effects::MirHomeByte::FixedZeroPage(slot) = home
                        && ownership.role(r.id, &MirMem::FixedZeroPage(slot))
                            != StorageRole::PointerScratch
                    {
                        reads.push(ReadObservation { owner: r.id, origin: ObservationOrigin::Operation(site), mem: Some(MirMem::FixedZeroPage(slot)), address: Some(u16::from(slot.0)), bytes: 1 });
                    }
                }
                match effects.memory.structured_reads {
                    MirMemoryEffect::Regions(regions) => {
                        for region in regions {
                            if matches!(
                                region.kind,
                                MirMemoryRegionKind::ZeroPage | MirMemoryRegionKind::AbsoluteRange
                            ) {
                                reads.push(ReadObservation { owner: r.id, origin: ObservationOrigin::Operation(site), mem: None, address: Some(region.offset), bytes: region.size });
                            } else if region.kind == MirMemoryRegionKind::Stack {
                                reads.push(ReadObservation { owner: r.id, origin: ObservationOrigin::Operation(site), mem: None, address: Some(0x100), bytes: 0x100 });
                            }
                        }
                    }
                    // Unknown source-memory effects do not expose non-escaping
                    // compiler homes. Preserve the shared home-analysis policy.
                    MirMemoryEffect::None | MirMemoryEffect::Unknown | MirMemoryEffect::All => {}
                }
            }
            for read in effects.memory.direct_reads {
                let pointer_scratch_read = scratch_lifetimes
                    && matches!(read.base, MirMem::FixedZeroPage(slot) if (0..read.bytes).all(|offset| {
                        u16::from(slot.0).checked_add(offset).filter(|&a| a < 0x100).is_some_and(|a| {
                            ownership.role(r.id, &MirMem::FixedZeroPage(MirFixedZpSlot(a as u8))) == StorageRole::PointerScratch
                                && memory.source_storage_disjoint(a)
                        })
                    }));
                if !matches!(read.base, MirMem::Spill { .. } | MirMem::ZeroPage(_))
                    && !pointer_scratch_read
                {
                    reads.push(ReadObservation { owner: r.id, origin: ObservationOrigin::Operation(site), address: memory.address(r.id, &read.base), mem: Some(read.base), bytes: read.bytes });
                }
            }
        }
    }
    // Assembly's explicit operands remain observations even when its complete
    // read footprint is unknown (or no exit summary can be established).
    let (machine, unresolved) = collect_machine_observations(program, memory, false, capture_body);
    reads.extend(machine);
    // Scratch lifetimes use site-specific reads and explicit machine operands.
    // Only the whole-program alias inventory adds transitive callee reads.
    if scratch_lifetimes {
        return (reads, unresolved);
    }
    let callees = MirKnownCalleeSummaries::analyze_for_rewriting(program);
    for r in &program.routines {
        if !r.blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op, MirOp::MachineBlock { .. }))
            && let Some(summary) = callees.get(r.id)
            && let MirKnownMemoryReads::Exact(cells) = summary.reads()
        {
            for cell in cells {
                if matches!(cell, MirMem::Absolute(_) | MirMem::FixedZeroPage(_)) {
                    reads.push(ReadObservation { owner: r.id, origin: ObservationOrigin::Unscoped, address: memory.address(r.id, cell), mem: Some(cell.clone()), bytes: 1 });
                }
            }
        }
    }
    (reads, unresolved)
}

fn machine_observations(
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    writes: bool,
) -> Vec<ReadObservation> {
    collect_machine_observations(program, memory, writes, None).0
}

fn collect_machine_observations(
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    writes: bool,
    capture_body: Option<RoutineId>,
) -> (Vec<ReadObservation>, bool) {
    let mut observations = Vec::new();
    let mut unresolved = false;
    // Unknown pointees do not expose every private home. Retain the
    // uncertainty separately for consumers that need a physical bound.
    super::analysis::known_callees::visit_reviewed_buffers(program, |owner, address, bytes, write| {
        if write != writes {
            return;
        }
        if address.is_none() {
            unresolved = true;
            return;
        }
        observations.push(ReadObservation {
            owner,
            origin: ObservationOrigin::Unscoped,
            mem: None,
            address,
            bytes,
        });
    });
    for routine in &program.routines {
        if !writes && Some(routine.id) == capture_body {
            continue;
        }
        for op in routine.blocks.iter().flat_map(|b| &b.ops) {
            let MirOp::MachineBlock { id, .. } = op else { continue };
            let inventory = program.machine_blocks.iter().find(|m| m.id == *id)
                .and_then(|m| machine_storage_observations(m, routine, program));
            let Some(inventory) = inventory else {
                // An undecodable explicit operand is still a physical observer.
                observations.push(ReadObservation {
                    owner: routine.id, origin: ObservationOrigin::Unscoped, mem: None, address: None, bytes: 1,
                });
                continue;
            };
            for access in if writes { inventory.writes } else { inventory.reads } {
                if let Some(ranges) = access.resolve(program, routine.id, Some(memory)) {
                    // Include the full physical extent, even beyond the named object.
                    for range in ranges {
                        observations.push(ReadObservation { owner: routine.id, origin: ObservationOrigin::MachineOperand,
                            address: memory.address(routine.id, &range.base),
                            mem: Some(range.base), bytes: range.bytes });
                    }
                } else {
                    observations.push(ReadObservation {
                        owner: routine.id, origin: ObservationOrigin::Unscoped, mem: None, address: None, bytes: 1,
                    });
                }
            }
        }
    }
    (observations, unresolved)
}

#[cfg(test)]
fn apply(baseline: &MirProgram, memory: Option<&MirPhysicalMemory>, remove_producers: bool, trace: &Trace) -> Result<MirProgram, Declined> {
    apply_with_observations(&RewriteInput::new(baseline), memory, remove_producers, trace, None)
}

fn apply_with_observations(
    source: &RewriteInput<'_>,
    memory: Option<&MirPhysicalMemory>,
    remove_producers: bool,
    trace: &Trace,
    facts: Option<&InvocationHomes<'_>>,
) -> Result<MirProgram, Declined> {
    let baseline = source.program();
    if facts.is_some_and(|f| !f.is_current(baseline)) { return Err(Declined::Analysis); }
    let known = source.summaries();
    let ownership = StorageOwnership::new(baseline);
    let reads = memory
        .map(|m| read_observations(baseline, m, true))
        .unwrap_or_default();
    if let (Some(facts), Some(memory)) = (facts, memory) {
        scoped::trace_rejections(baseline, &ownership, facts, memory, trace);
    }
    let mut proposed = baseline.clone();
    for r in &mut proposed.routines {
        if !r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            scoped::private_store(&ownership, facts, r.id, op, memory).is_some()
                || (remove_producers && producers::pure_register(op, r.id, memory).is_some())
        }) {
            continue;
        }
        let rounds = r.blocks.iter().map(|b| b.ops.len()).sum::<usize>() + 1;
        MirPostHomeRewriteDriver::with_max_rounds(rounds)
            .with_trace(trace)
            .run_fixed_point_with_known_callees(r, known, |r, c| {
                let mut plans =
                    peepholes::discover_dead_scratch_stores_matching(r, c, |op| scoped::private_store(&ownership, facts, r.id, op, memory).is_some())
                        .into_iter()
                        .filter(|plan| {
                            let Some(memory) = memory else {
                                return true;
                            };
                            let block = r.blocks.iter().find(|b| b.id == plan.block).unwrap();
                            let home = scoped::private_store(
                                &ownership, facts, r.id, &block.ops[plan.range.start], Some(memory),
                            )
                            .unwrap();
                            let Some(address) = memory.address(r.id, &home) else {
                                return false;
                            };
                            let reason =
                                if reads.iter().any(|read| scoped::blocks_read(read, r.id, address, memory, facts)) {
                                    Some("physical-read-alias")
                                } else {
                                    None
                                };
                            if let Some(reason) = reason {
                                trace.event("late-cleanup-store-retained", || serde_json::json!({
                                "routine": r.id.0, "block": plan.block.0, "op": plan.range.start,
                                "address": address, "reason": reason,
                                "readers": reads.iter().filter(|read| scoped::blocks_read(read, r.id, address, memory, facts))
                                    .map(|read| format!("{read:?}")).collect::<Vec<_>>(),
                            }));
                            }
                            reason.is_none()
                        })
                        .collect::<Vec<_>>();
                if remove_producers {
                    plans.extend(peepholes::discover_dead_register_writes_with_purity(
                        r,
                        c,
                        |op| producers::pure_register(op, r.id, memory),
                    ));
                }
                plans
            })
            .map_err(|_| Declined::Analysis)?;
    }
    Ok(proposed)
}

struct CleanupCandidate {
    program: MirProgram,
    deletions: MirProgram,
    reuse: register_reuse::ReuseStats,
    byte: byte::Edits,
    stores: indirect_stores::Edits,
    forwarded: branching::Changes,
    direct: direct_parameters::Changes,
    captures: caller_captures::Decisions,
}

// Each cleanup step owns a different mutable candidate. Reuse only the
// frozen source's plain exits, after checking the actual body at this step.
#[track_caller]
fn cleanup_summaries(source: Option<&RewriteInput<'_>>, program: &MirProgram) -> MirKnownCalleeSummaries {
    if let Some(input) = source {
        return input.summaries().rewrite_after(input.program(), program);
    }
    MirKnownCalleeSummaries::analyze_for_rewriting(program)
}

fn apply_traced(
    source: &RewriteInput<'_>,
    memory: Option<&MirPhysicalMemory>,
    config: &Mir6502Config,
    trace: &Trace,
    purpose: &'static str,
    facts: Option<&InvocationHomes<'_>>,
) -> Result<CleanupCandidate, Declined> {
    let t = trace.child("late-cleanup-analysis", purpose);
    if matches!(purpose, "final-placement-deletion-replay" | "outlined-layout-replay") {
        t.work("cleanup_proof_replays");
    }
    let result = apply_with_observations(
        source,
        memory,
        config.enable_late_dead_register_cleanup,
        &t,
        facts,
    ).and_then(|deletions| {
        let previous = (trace.rewrite_mode() == crate::mir6502::selection::revisions::Mode::Incremental)
            .then_some(source);
        let mut program = deletions.clone();
        let mut reuse = if config.enable_late_register_reuse {
            register_reuse::apply(previous, &mut program, memory, &t)?
        } else { register_reuse::ReuseStats::default() };
        if register_reuse::values::enabled(config) {
            reuse.edits = register_reuse::values::apply(&mut program, memory, &t)?;
            if !reuse.edits.is_empty() {
                t.event("register-reuse-applied", || serde_json::json!({
                    "stage":purpose, "sites":reuse.edits.iter().map(|e|e.description()).collect::<Vec<_>>(),
                }));
            }
        }
        let byte = byte::apply(previous, &mut program, config, &t)?;
        let stores = match memory {
            Some(m) => indirect_stores::apply(previous, &mut program, m, config, &t)?,
            None => indirect_stores::Edits::default(),
        };
        let direct = match memory {
            Some(m) if config.enable_direct_parameter_byte_consumption =>
                direct_parameters::consume(&mut program, m, config.enable_scoped_storage_observation, &t),
            _ => direct_parameters::Changes::default(),
        };
        // Branching discovery sees the actual edited targets. If it changes
        // the program, also replay the earlier proof on that combined body.
        let forwarded = match memory {
            Some(m) if config.enable_branching_tail_call_forwarding =>
                branching::forward(&mut program, m, config, &t)?,
            _ => branching::Changes::default(),
        };
        if forwarded.reloads != 0 && let Some(map) = memory
            && !direct.preserved(&program, map, &t)
        {
            return Err(Declined::InvalidChange);
        }
        let captures = memory.map_or_else(Default::default, |map|
            caller_captures::prune(&mut program, map, &direct, &forwarded, &t));
        Ok(CleanupCandidate { program, deletions, reuse, byte, stores, forwarded, direct, captures })
    });
    t.event("attempt-end", || {
        serde_json::json!({
            "stage": "late-cleanup-analysis",
            "status": if result.is_ok() { "returned" } else { "failed" },
            "returned_snapshot": null,
        })
    });
    result
}

/// Check the complete allowed delta, including compare-producer index repair.
#[cfg(test)]
fn only_cleanup_deletions(before: &MirProgram, after: &MirProgram, remove_producers: bool, memory: Option<&MirPhysicalMemory>) -> bool {
    only_cleanup_deletions_with_observations(before, after, remove_producers, memory, None)
}

fn only_cleanup_deletions_with_observations(
    before: &MirProgram,
    after: &MirProgram,
    remove_producers: bool,
    memory: Option<&MirPhysicalMemory>,
    facts: Option<&InvocationHomes<'_>>,
) -> bool {
    if facts.is_some_and(|f| !f.is_current(before)) { return false; }
    if before.routines.len() != after.routines.len() {
        return false;
    }
    let mut expected = before.clone();
    let ownership = StorageOwnership::new(before);
    for (a, b) in expected.routines.iter_mut().zip(&after.routines) {
        if a.blocks.len() != b.blocks.len() {
            return false;
        }
        for (old, new) in a.blocks.iter_mut().zip(&b.blocks) {
            if old == new {
                continue;
            }
            let mut retained = Vec::new();
            let mut indices = Vec::new();
            let mut next = 0;
            for op in &old.ops {
                indices.push(next);
                if new.ops.get(next) == Some(op) {
                    retained.push(op.clone());
                    next += 1;
                } else if scoped::private_store(&ownership, facts, a.id, op, memory).is_none()
                    && !(remove_producers && producers::pure_register(op, a.id, memory).is_some())
                {
                    return false;
                }
            }
            if next != new.ops.len() {
                return false;
            }
            old.ops = retained;
            if let MirTerminator::Branch {
                cond: MirCond::FusedCompare { producer, .. },
                ..
            } = &mut old.terminator
            {
                if producer.block != old.id {
                    return false;
                }
                let Some(index) = indices.get(producer.op_index) else {
                    return false;
                };
                producer.op_index = *index;
            }
        }
    }
    expected == *after
}

fn callee_contracts_preserved(source: &RewriteInput<'_>, after: &MirProgram) -> bool {
    let before = source.program();
    let ids = before.routines.iter().map(|r| r.id).collect();
    // Retain the plain baseline summaries for the final placement replay.
    let old = source.summaries().clone()
        .with_precise_entry_flags(before, &ids);
    let new = MirKnownCalleeSummaries::analyze_for_rewriting(after);
    old.contracts_preserved_by(after, &new).is_ok()
}

fn count_ops(program: &MirProgram) -> usize {
    program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .map(|b| b.ops.len())
        .sum()
}
fn count_stores(program: &MirProgram) -> usize {
    program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .filter(|op| matches!(op, MirOp::Store { .. }))
        .count()
}

#[cfg(test)]
pub(super) fn select(
    baseline: MirProgram,
    preservation: &Preservation,
    ranges: Option<&MirAddressRanges<'_>>,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    select_for_emission(
        LateProgram::new(baseline, origin), &mut preservation.clone(), ranges, config, runtime, trace,
    ).map(LateProgram::into_program)
}

pub(super) fn select_for_emission(
    baseline: LateProgram,
    preservation: &mut Preservation,
    ranges: Option<&MirAddressRanges<'_>>,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    if trace.policy.regional() {
        // Deleting an access never grants permission to retire its cell.
        // Frame compaction has a separate placement and proof obligation.
        let (selected, _, accepted) = select_definitions(
            baseline, preservation, ranges, config, runtime, trace,
        )?;
        if accepted { preservation.cleanup_accepted(trace); }
        trace.retain_measurement(selected.program());
        if config.enable_late_spill_pruning {
            trace.skipped("late-spill-pruning", "requires-frame-relocation");
        }
        return Ok(selected);
    }
    if !config.enable_late_spill_pruning || !preservation.covers(baseline.program()) {
        return select_definitions(
            baseline,
            preservation,
            ranges,
            config,
            runtime,
            trace,
        ).map(|(program, _, _)| program);
    }
    // Keep the original proof references alive without treating them as storage.
    let references = preservation.references(baseline.program());
    let (cleaned, skip, _) = select_definitions(
        baseline.proposal(baseline.program().clone()),
        preservation,
        ranges,
        config,
        runtime,
        trace,
    )?;
    if let Some(reason) = skip {
        trace.skipped("late-spill-pruning", reason);
        return Ok(cleaned);
    }
    // Pruning can edit the frame and returns raw MIR.
    let origin = cleaned.origin();
    pruning::select(
        cleaned.into_program(),
        &references,
        preservation,
        ranges,
        config,
        origin,
        runtime,
        trace,
    ).map(|program| LateProgram::new(program, origin))
}

/// Repeat only the chosen cleanup under the outlined layout. A different
/// frame inventory (including later spill compaction) needs its own proof.
pub(super) fn replay_cleanup(
    selected: &MirProgram, preservation: &Preservation, memory: &MirPhysicalMemory,
    config: &Mir6502Config, origin: u16, trace: &Trace,
) -> bool {
    let Some(baseline) = preservation.selected() else { return false };
    if baseline == selected { return true; }
    if !config.enable_late_private_store_cleanup
        || baseline.routines.iter().zip(&selected.routines).any(|(a,b)| a.frame != b.frame)
    {
        return false;
    }
    let references = preservation.references(baseline);
    let facts = (config.enable_scoped_storage_observation
        && baseline.routines.iter().any(|r| !r.frame.resident_bytes().is_empty()))
        .then(|| InvocationHomes::with_references_and_calls(
            baseline, &references, config.acyclic_call_homes_enabled(), origin,
        ));
    apply_traced(&RewriteInput::new(baseline), Some(memory), config, trace,
        "outlined-layout-replay", facts.as_ref()).is_ok_and(|c| c.program == *selected)
}

fn select_definitions(
    entering: LateProgram,
    preservation: &Preservation,
    ranges: Option<&MirAddressRanges<'_>>,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Result<(LateProgram, Option<&'static str>, bool), Vec<MirDiagnostic>> {
    let mut accepted = false;
    let mut skip_pruning = None;
    let program = trace.run("late-private-store-cleanup", |trace| {
        let origin = entering.origin();
        let baseline = entering.program();
        trace.snapshot("attempt-input", baseline);
        let remove_producers = config.enable_late_dead_register_cleanup;
        let reject = |reason: Declined| {
            trace.event("late-cleanup-result", || serde_json::json!({"accepted": false, "reason": format!("{reason:?}")}));
        };
        if !preservation.covers(baseline) {
            reject(Declined::UntrackedDecision);
            return Ok(entering);
        }
        // No cost emission for programs whose definitions are all still live.
        let source = RewriteInput::new(baseline);
        match apply_traced(&source, None, config, trace, "logical-discovery", None) {
            Ok(p) if p.program == *baseline && !indirect_stores::possible(&p.program, config)
                && !(config.enable_branching_tail_call_forwarding
                && branching::possible_in(&p.program, origin))
                && !(register_reuse::values::enabled(config)
                    && p.program.routines.iter().any(register_reuse::values::possible_physical))
                && !(config.enable_direct_parameter_byte_consumption
                    && p.program.routines.iter().any(direct_parameters::possible)) => {
                reject(if remove_producers { Declined::NoDeadDefinitions } else { Declined::NoDeadStores });
                return Ok(entering);
            }
            Err(reason) => { reject(reason); return Ok(entering); }
            _ => {}
        }
        let references = preservation.references(baseline);
        let facts = (config.enable_peepholes && config.enable_late_private_store_cleanup
            && config.enable_scoped_storage_observation
            && baseline.routines.iter().any(|r| !r.frame.resident_bytes().is_empty()))
            .then(|| {
                trace.count("storage_observation_snapshot_builds", 1);
                InvocationHomes::with_references_and_calls(baseline, &references, config.acyclic_call_homes_enabled(), origin)
            });
        let old = measure_input(&entering.view(), &references, runtime, trace)?;
        let CleanupCandidate { program: proposed, deletions, reuse, byte, stores, forwarded, direct, captures } = match apply_traced(&source, Some(&old.memory), config, trace, "physical-deletion", facts.as_ref()) {
            Ok(p) if p.program != *baseline => p,
            Ok(_) => { reject(Declined::ObservableAlias); return Ok(entering); }
            Err(reason) => { reject(reason); return Ok(entering); }
        };
        let proposal = entering.proposal(proposed);
        let proposed = proposal.program();
        trace.snapshot("proposed", proposed);
        let affected: BTreeSet<_> = baseline.routines.iter().zip(&proposed.routines)
            .filter_map(|(a, b)| (a != b).then_some(a.id)).collect();
        let checked = (|| {
            if !only_cleanup_deletions_with_observations(baseline, &deletions, remove_producers, Some(&old.memory), facts.as_ref()) { return Err(Declined::InvalidChange); }
            let candidate = proposal.view();
            if let Err(diagnostics) = candidate.verify() {
                trace.event("late-cleanup-verification", || serde_json::json!({"diagnostics": format!("{diagnostics:?}")}));
                return Err(Declined::Verification);
            }
            if !callee_contracts_preserved(&source, proposed) { return Err(Declined::CalleeContract); }
            let new = measure_input(&candidate, &references, runtime, trace).map_err(|_| Declined::CandidateEmission)?;
            let replay = apply_traced(&source, Some(&new.memory), config, trace, "final-placement-deletion-replay", facts.as_ref())?;
            if replay.program != *proposed || replay.captures != captures || replay.reuse.edits != reuse.edits || replay.byte != byte || replay.stores != stores { return Err(Declined::DeletionReplay); }
            drop(replay);
            preservation.validate(&new.memory, ranges, config, origin, trace).map_err(Declined::EarlierDecision)?;
            if !preservation.captures_preserved(proposed, &new.memory, config) {
                return Err(Declined::EarlierDecision(preservation::Family::SArgs));
            }
            #[cfg(test)]
            if trace.inject_failure("pointer-cleanup-reject").is_err() {
                return Err(Declined::Cost);
            }
            if !improves_cost(&old, &new) {
                return Err(Declined::Cost);
            }
            Ok(new)
        })();
        trace.decision("late-private-store-cleanup", affected.iter().copied(), |_| checked.is_ok());
        match checked {
            Ok(new) => {
                accepted = true;
                byte.accepted_trial(trace);
                stores.accepted_trial(trace);
                trace.event("late-cleanup-result", || serde_json::json!({
                    "removed_stores": count_stores(baseline) - count_stores(&deletions),
                    "removed_producers": count_ops(baseline) - count_ops(&deletions) - (count_stores(baseline) - count_stores(&deletions)),
                    "expanded_operations": reuse.expanded_operations,
                    "removed_reloads": reuse.removed_reloads,
                    "tail_reloads": forwarded.reloads, "tail_captures": forwarded.stores.values().map(Vec::len).sum::<usize>(),
                    "direct_register_bytes": direct.registers, "direct_fourth_bytes": direct.copies,
                    "caller_captures": captures.len(),
                    "direct_captures": direct.stores.values().map(Vec::len).sum::<usize>(),
                    "register_transfers": reuse.register_transfers,
                    "indexed_reuses": reuse.edits.len(),
                    "byte_comparisons": byte.comparisons.len(),
                    "byte_indices": byte.indices.len(),
                    "indirect_stores": stores.len(),
                    "accepted": true, "image_bytes_before": old.image_bytes, "image_bytes_after": new.image_bytes,
                    "instruction_bytes_before": old.instruction_bytes.values().sum::<usize>(),
                    "instruction_bytes_after": new.instruction_bytes.values().sum::<usize>(),
                    "routines": affected.iter().map(|id| id.0).collect::<Vec<_>>(),
                }));
                if forwarded.reloads > 0 || direct.registers > 0 || direct.copies > 0 {
                    skip_pruning = Some("tail-forwarding-layout");
                } else if stores.len() != 0 {
                    skip_pruning = Some("indirect-store-layout");
                } else if reuse.edits.iter().any(|e| e.placed()) {
                    skip_pruning = Some("register-reuse-layout");
                }
                if !reuse.edits.is_empty() {
                    trace.event("register-reuse-accepted", || serde_json::json!({
                        "program":crate::mir6502::trace::identity(&format!("{proposed:?}")),
                        "sites":reuse.edits.iter().map(|e|e.description()).collect::<Vec<_>>(),
                    }));
                }
                Ok(proposal)
            }
            Err(reason) => {
                let retry = reason == Declined::EarlierDecision(Family::PointerRetention)
                    && preservation.pending_pointer();
                reject(reason);
                if retry { return Err(Preservation::retry_pointer()); }
                Ok(entering)
            }
        }
    })?;
    Ok((program, skip_pruning, accepted))
}

#[cfg(test)]
mod tests;
