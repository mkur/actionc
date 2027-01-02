//! Final-layout obligations for the native pointee exception. Existing residence
//! rules still govern scratch and ABI traffic; numeric source observations must
//! not silently disappear when an inline object moves to a resident home.
use super::*;
use crate::mir6502::trace::Trace;
use crate::mir6502::analysis::{
    effects::{classify_op, classify_terminator},
    known_callees::{fixed_storage_address, machine_storage_observations},
    record_bases::{MirPhysicalMemory, SourceBinding, SourceObject, SourceStorage},
};

// Lowering may replace a computed array address with an absolute indexed
// operand. Only an inline array keeps that ordinary storage identity.
pub(super) fn inline_array_base(r: &MirRoutine, base: &MirMem) -> bool {
    let MirMem::Local { id, offset } = *base else { return false };
    r.frame.inline_local(id) && r.frame.locals.iter().any(|slot| {
        slot.base == MirStorageBase::Local(id)
            && slot.storage == MirStorageClass::Array
            && offset < slot.storage_size
    })
}

fn needs_proof(p: &MirProgram, r: &MirRoutine) -> bool {
    r.frame.local_homes.iter().flatten().any(|b| matches!(b.home, MirLocalHome::PersistentZeroPage(_)))
        || (!r.frame.resident_bytes().is_empty() && needs_observation_proof(p, r))
}

pub(super) fn needs_observation_proof(p: &MirProgram, r: &MirRoutine) -> bool {
    // A caller inherits the layout obligation for numeric observations in a descendant.
    // A verified terminal argument handoff ends the input lifetime at entry to
    // the target. Its ABI scratch may coincide with those argument lanes.
    let survives_reviewed_call = r.frame.parameter_handoff.is_none();
    let mut pending = vec![r.id];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) { continue; }
        let Some(r) = p.routines.iter().find(|r| r.id == id) else { continue; };
        // Even a completely opaque reviewed leaf can name a writable argument.
        // This only requests layout verification. The normal contract query
        // still authenticates the review before it grants preservation.
        // Explicit numeric operands in an inline review protect the previous
        // inline address as well as the new ZP address, even for read-only blocks.
        if !r.frame.block_reviews.is_empty() { return true; }
        if survives_reviewed_call && r.frame.callee_review.as_ref().is_some_and(|review| review.facts.buffers.iter().any(|b| b.write)) {
            return true;
        }
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            use super::super::runtime_contracts::library;
            if indirect_subtraction::writes_home_pointee(r, op) || library::may_write_buffer(op)
                || library::has_cio_entry(p, op)
                || library::reviewed_memory_routine(p, op).is_some()
                || library::reviewed_string_routine(p, op).is_some()
                || library::reviewed_decimal_routine(p, op).is_some()
                || library::reviewed_native_decimal(op)
            {
                return true;
            }
            if let MirOp::Call { target: MirCallTarget::Routine(id), .. } = op { pending.push(*id); }
        }
    }
    false
}

fn buffer_ranges(p: &MirProgram, memory: Option<&MirPhysicalMemory>) -> Vec<(u16, u16)> {
    use crate::mir6502::analysis::known_callees::{native_numeric_observations_with_layout, numeric_buffer_observations};
    let mut ranges: Vec<_> = numeric_buffer_observations(p)
        .into_iter().map(|(_, address, size, _)| (address, size)).collect();
    ranges.extend(native_numeric_observations_with_layout(p, memory));
    ranges
}

pub(super) fn pool_overlap(ranges: &[(u16, u16)]) -> BTreeSet<u8> {
    (0..=u8::MAX).filter(|&byte| ranges.iter().any(|&(start, bytes)|
        u16::from(byte).wrapping_sub(start) < bytes)).collect()
}

/// Reserve every known operand, even in a routine unrelated to the borrower.
/// A missing decode still disqualifies homes that need a complete inventory.
pub(super) fn observed_ranges(
    p: &MirProgram, trace: &Trace, fpp_callers: Option<&mut BTreeSet<RoutineId>>,
) -> (Vec<(u16, u16)>, Option<UnresolvedObservation>) {
    let mut ranges = buffer_ranges(p, None);
    let missing = collect_non_buffer_ranges(p, None, false, Some(trace), &mut ranges, fpp_callers).err();
    (ranges, missing)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(in crate::mir6502) struct UnresolvedObservation {
    routine: String,
    routine_id: u32,
    block: String,
    machine_block: u32,
    stage: &'static str,
    operand: Option<String>,
}

impl UnresolvedObservation {
    pub(super) fn diagnostics(self) -> Vec<MirDiagnostic> {
        vec![MirDiagnostic {
            routine: Some(self.routine),
            block: Some(self.block),
            message: format!(
                "source-object physical observation: unresolved explicit operand in machine block m{} (owner r{}, stage {}, operand {:?})",
                self.machine_block, self.routine_id, self.stage, self.operand
            ),
        }]
    }
}

fn records<'a>(
    p: &MirProgram,
    m: &'a MirPhysicalMemory,
) -> Result<Vec<&'a SourceStorage>, Vec<MirDiagnostic>> {
    if !p.routines.iter().any(|r| needs_proof(p, r)) {
        return Ok(vec![]);
    }
    let inventory = m
        .source_storage()
        .ok_or_else(|| error("missing source-storage inventory"))?;
    let mut result = Vec::new();
    for r in p.routines.iter().filter(|r| needs_proof(p, r)) {
        for (mem, _) in r.frame.resident_bytes() {
            let base = match mem {
                MirMem::Param { id, .. } => MirStorageBase::Param(id),
                MirMem::Local { id, .. } => MirStorageBase::Local(id),
                _ => return Err(error("invalid resident object")),
            };
            let record = inventory
                .iter()
                .find(|s| {
                    matches!(&s.object,
                SourceObject::Routine { owner, base: b, .. } if *owner == r.id && *b == base)
                        && s.offset == 0
                })
                .ok_or_else(|| error("missing resident placement"))?;
            if !result.contains(&record) {
                result.push(record);
            }
        }
    }
    Ok(result)
}

fn error(reason: &str) -> Vec<MirDiagnostic> {
    vec![MirDiagnostic {
        routine: None,
        block: None,
        message: format!("source-object physical observation: {reason}"),
    }]
}

pub(in crate::mir6502) fn verify(
    p: &MirProgram,
    memory: &MirPhysicalMemory,
) -> Result<(), Vec<MirDiagnostic>> {
    fixed_sharing::replay(p, &[(p,memory)])?;
    for routine in &p.routines {
        if indirect_subtraction::needs_proof(routine)
            && !routine.frame.resident_bytes().is_empty()
            && !indirect_subtraction::proven(p, memory, routine)
        {
            return Err(error("unproven indirect subtraction destination in the selected layout"));
        }
    }
    if p.routines.iter().all(|r| r.frame.resident_bytes().is_empty()) {
        return Ok(());
    }
    let mut observations = buffer_ranges(p, Some(memory));
    verify_buffer_addresses(memory, None, &observations)?;
    let objects = records(p, memory)?;
    if objects.is_empty() {
        return Ok(());
    }
    observations.extend(named_ranges(p, memory)?);
    for object in objects {
        check_selected(p, object, memory, &observations)?;
    }
    Ok(())
}

// Only this image assigns addresses. Retained operations may have gone away
// during cleanup, so resolve both views in the same complete inventory.
pub(super) fn verify_initial(
    retained: &MirProgram, output: &MirProgram, memory: &MirPhysicalMemory, scheduled: bool,
) -> Result<(), Vec<MirDiagnostic>> {
    let sources = [(retained, memory), (output, memory)];
    let mut fpp_callers = BTreeSet::new();
    let mut ranges = collect_named_observations(&sources, scheduled.then_some(&mut fpp_callers))?;
    let inventory = memory.source_storage().ok_or_else(|| error("missing chosen storage inventory"))?;
    let addresses = sources.map(|(p, _)| ObjectAddressControl::for_home_placement(p));
    for r in &output.routines {
        for (mem, slot) in r.frame.resident_bytes() {
            if !addresses.iter().all(|a| a.compiler_controls_address(r.id, &mem)) {
                return Err(error("retained source exposure"));
            }
            if memory.assembly_address(r.id, &mem) != Some(u16::from(slot.0)) {
                return Err(error(&format!("unresolved resident byte in {:?} {mem:?}", r.id)));
            }
        }
        for byte in zero_page::scratch_bytes(r) {
            if fpp_callers.contains(&r.id) && MirAtariFppService::workspace().any(|b| b == byte) {
                return Err(error("scratch overlaps the routine's floating-point workspace"));
            }
            if ranges.iter().any(|&(start, n)| u16::from(byte).wrapping_sub(start) < n) {
                return Err(error("scratch overlaps an explicit access"));
            }
        }
    }
    // Named homes retain the entire workspace exclusion, even outside FPP callers.
    if !fpp_callers.is_empty() {
        ranges.push((MirAtariFppService::WORKSPACE_START, MirAtariFppService::WORKSPACE_SIZE));
    }
    for object in inventory {
        if matches!(object.binding,
            Some(SourceBinding::Parameter(MirParamHome::ZeroPage(_) | MirParamHome::Lanes(_)))
            | Some(SourceBinding::Local(MirLocalHome::ZeroPage(_) | MirLocalHome::PersistentZeroPage(_))))
        {
            check_selected(output, object, memory, &ranges)?;
        }
    }
    Ok(())
}

// A numeric observer can see a different inline object after leaf placement.
// If the combined move already conflicts with its entering layout, preserve
// the staged comparison. Final relocation still checks both complete images.
pub(super) fn check_entering_homes(
    selected: &SelectedPlacement,
    proposal: &MirProgram,
) -> Result<(), Vec<MirDiagnostic>> {
    let old = &selected.executable;
    let objects = records(proposal, &old.memory)?;
    if objects.is_empty() {
        return Ok(());
    }
    let mut observations = Vec::new();
    for p in [&selected.input, &old.program] {
        observations.extend(buffer_ranges(p, Some(&old.memory)));
        observations.extend(named_ranges(p, &old.memory)?);
    }
    for object in objects {
        check(object, &old.memory, &observations)?;
    }
    Ok(())
}

pub(in crate::mir6502) fn verify_relocation(
    old: &super::super::preparation::Executable,
    new: &super::super::preparation::Executable,
    old_input: &MirProgram,
    new_input: &MirProgram,
) -> Result<(), Vec<MirDiagnostic>> {
    fixed_sharing::replay(new_input, &[(old_input, &old.memory), (&old.program, &old.memory),
        (new_input, &new.memory), (&new.program, &new.memory)])?;
    // Retained inputs are resolved only in the executable produced from them.
    let sources = [(old_input, &old.memory), (new_input, &new.memory),
        (&old.program, &old.memory), (&new.program, &new.memory)];
    let mut observations: Vec<_> = sources.iter().flat_map(|(p, memory)| buffer_ranges(p, Some(memory))).collect();
    verify_buffer_addresses(&new.memory, Some((old, &new.program)), &observations)?;
    for routine in old.program.routines.iter().filter(|r| indirect_subtraction::needs_proof(r)) {
        if new.program.routines.iter().any(|r| r.id == routine.id && !r.frame.resident_bytes().is_empty())
            && !indirect_subtraction::proven(&old.program, &old.memory, routine)
        {
            return Err(error("unproven indirect subtraction destination in the previous layout"));
        }
    }
    let objects = records(&new.program, &new.memory)?;
    let removed = removed_inline_parameters(old_input, new_input, &old.memory)?;
    if objects.is_empty() && removed.is_empty() {
        return Ok(());
    }
    for (p, memory) in sources {
        observations.extend(named_ranges(p, memory)?);
    }
    for object in removed {
        check(object, &old.memory, &observations)?;
    }
    let addresses: Vec<_> = sources.iter().map(|(p, _)| ObjectAddressControl::for_home_placement(p)).collect();
    for object in objects {
        let previous = old
            .memory
            .source_storage()
            .and_then(|s| {
                s.iter()
                    .find(|s| s.object == object.object && s.offset == object.offset)
            })
            .ok_or_else(|| error("missing previous placement"))?;
        if previous.binding == object.binding {
            continue;
        }
        let SourceObject::Routine {
            owner, ref base, ..
        } = object.object
        else {
            unreachable!()
        };
        let mem = match *base {
            MirStorageBase::Param(id) => MirMem::Param { id, offset: 0 },
            MirStorageBase::Local(id) => MirMem::Local { id, offset: 0 },
            _ => return Err(error("nonordinary resident object")),
        };
        if !addresses
            .iter()
            .all(|a| a.compiler_controls_address(owner, &mem))
        {
            return Err(error("retained source exposure"));
        }
        check(previous, &old.memory, &observations)?;
        check_selected(&new.program, object, &new.memory, &observations)?;
    }
    Ok(())
}

fn removed_inline_parameters<'a>(
    old: &MirProgram,
    new: &MirProgram,
    memory: &'a MirPhysicalMemory,
) -> Result<Vec<&'a SourceStorage>, Vec<MirDiagnostic>> {
    let mut removed = Vec::new();
    for routine in &new.routines {
        for slot in &routine.frame.params {
            let MirStorageBase::ParamAbiOnly(id) = slot.base else { continue };
            let base = MirStorageBase::Param(id);
            if !old.routines.iter().any(|r| {
                r.id == routine.id && r.frame.params.iter().any(|s| s.base == base)
            }) {
                continue;
            }
            let object = SourceObject::Routine { owner: routine.id, slot: slot.id, base };
            let previous = memory.source_storage()
                .and_then(|storage| storage.iter().find(|s| s.object == object))
                .ok_or_else(|| error("missing inline placement for ABI-only parameter"))?;
            removed.push(previous);
        }
    }
    Ok(removed)
}

// A numeric pointer can observe both an old inline object and a proposed
// resident byte, even when the lifetime ends before an ABI scratch write.
fn verify_buffer_addresses(
    memory: &MirPhysicalMemory, relocation: Option<(&Executable, &MirProgram)>, ranges: &[(u16, u16)],
) -> Result<(), Vec<MirDiagnostic>> {
    if ranges.is_empty() { return Ok(()); }
    let overlaps = |s: &SourceStorage| ranges.iter().any(|&(base, size)|
        (0..s.bytes).any(|i| s.address.wrapping_add(i).wrapping_sub(base) < size));
    let inventory = memory.source_storage().ok_or_else(|| error("missing resident storage inventory"))?;
    if inventory.iter().any(|s| matches!(s.binding,
        Some(SourceBinding::Parameter(MirParamHome::ZeroPage(_) | MirParamHome::Lanes(_)))
        | Some(SourceBinding::Local(MirLocalHome::ZeroPage(_) | MirLocalHome::PersistentZeroPage(_))))
        && overlaps(s))
    {
        return Err(error("numeric buffer observation overlaps a proposed home"));
    }

    // An old inline parameter can disappear entirely in a register handoff.
    // Look up its binding by identity even when it has no new memory range.
    let Some((old, new)) = relocation else { return Ok(()); };
    let previous = old.memory.source_storage().ok_or_else(|| error("missing previous storage inventory"))?;
    for storage in previous {
        let SourceObject::Routine { owner, ref base, .. } = storage.object else { continue; };
        if !overlaps(storage) { continue; }
        let before = old.program.routines.iter().find(|r| r.id == owner);
        let after = new.routines.iter().find(|r| r.id == owner);
        let (Some(before), Some(after)) = (before, after) else { continue; };
        let moved = match *base {
            MirStorageBase::Param(id) => before.frame.parameter_home(id) != after.frame.parameter_home(id),
            MirStorageBase::Local(id) => before.frame.local_home(id) != after.frame.local_home(id),
            _ => false,
        };
        if moved {
            return Err(error(&format!(
                "numeric observation overlaps an old home: {:?} at ${:04X} ({} bytes)",
                storage.object, storage.address, storage.bytes
            )));
        }
    }
    Ok(())
}

pub(super) fn resolve_sources(sources: &[(&MirProgram, &MirPhysicalMemory)]) -> Result<Vec<(u16, u16)>, Vec<MirDiagnostic>> {
    let mut observations = Vec::new();
    for (p, memory) in sources {
        observations.extend(numeric_observations(p, Some(memory)).map_err(UnresolvedObservation::diagnostics)?);
    }
    Ok(observations)
}

fn check_selected(
    p: &MirProgram,
    object: &SourceStorage,
    memory: &MirPhysicalMemory,
    observations: &[(u16, u16)],
) -> Result<(), Vec<MirDiagnostic>> {
    let mut shared = BTreeSet::new();
    if let SourceObject::Routine {
        owner,
        base: MirStorageBase::Param(id),
        ..
    } = object.object
        && let Some(r) = p.routines.iter().find(|r| r.id == owner)
    {
        for (mem, slot) in &r.frame.shared_fixed_parameter_lanes {
            if matches!(mem, MirMem::Param { id: param, .. } if *param == id) {
                shared.insert(u16::from(slot.0));
            }
        }
    }
    check_except(object, memory, observations, &shared)
}

/// Only for named homes whose setup, call lifetime and return clobbers
/// have passed residence verification in their own linked image.
pub(in crate::mir6502) fn named_observations(
    sources: &[(&MirProgram, &MirPhysicalMemory)],
) -> Result<Vec<(u16, u16)>, Vec<MirDiagnostic>> {
    collect_named_observations(sources, None)
}

fn collect_named_observations(
    sources: &[(&MirProgram, &MirPhysicalMemory)], mut fpp_callers: Option<&mut BTreeSet<RoutineId>>,
) -> Result<Vec<(u16, u16)>, Vec<MirDiagnostic>> {
    let mut ranges = Vec::new();
    for &(p, memory) in sources {
        ranges.extend(buffer_ranges(p, Some(memory)));
        collect_non_buffer_ranges(p, Some(memory), false, Some(&Trace::disabled()), &mut ranges,
            fpp_callers.as_deref_mut()).map_err(UnresolvedObservation::diagnostics)?;
    }
    Ok(ranges)
}

pub(in crate::mir6502) fn check(
    object: &SourceStorage,
    memory: &MirPhysicalMemory,
    observations: &[(u16, u16)],
) -> Result<(), Vec<MirDiagnostic>> {
    check_except(object, memory, observations, &BTreeSet::new())
}

fn check_except(object: &SourceStorage, memory: &MirPhysicalMemory, observations: &[(u16, u16)], shared: &BTreeSet<u16>) -> Result<(), Vec<MirDiagnostic>> {
    let overlaps =
        |address: u16, bytes: u16| (0..bytes).any(|i| object.contains(address.wrapping_add(i)));
    if let Some(&(base, size)) = observations.iter().find(|&&(a, n)| {
        (0..object.bytes).map(|i| object.address.wrapping_add(i)).any(|b| b.wrapping_sub(a) < n && !shared.contains(&b))
    }) {
        return Err(error(&format!(
            "numeric observation overlaps an old or proposed home: ${base:04X} ({size} bytes), {:?} at ${:04X} ({} bytes)",
            object.object, object.address, object.bytes
        )));
    }
    let Some(inventory) = memory.source_storage() else {
        return Err(error("missing source-storage inventory"));
    };
    if let Some(other) = inventory.iter().find(|other| {
        // Cross-invocation reuse and disjoint local lifetimes have already
        // passed residence verification. Fixed declarations still take precedence.
        let invocation_home = !matches!(object.binding, Some(SourceBinding::Local(MirLocalHome::PersistentZeroPage(_)))) && matches!(other.binding,
            Some(SourceBinding::Parameter(MirParamHome::ZeroPage(_) | MirParamHome::Lanes(_)))
            | Some(SourceBinding::Local(MirLocalHome::ZeroPage(_))))
            && matches!((&object.object, &other.object),
                (SourceObject::Routine { owner: a, base: first, .. }, SourceObject::Routine { owner: b, base: second, .. })
                    if a != b || (matches!(object.binding, Some(SourceBinding::Local(MirLocalHome::ZeroPage(_))))
                        && matches!((first, second), (MirStorageBase::Local(_), MirStorageBase::Local(_)))));
        other.object != object.object && !invocation_home && overlaps(other.address, other.bytes)
    }) { return Err(error(&format!("source declaration aliases an old or proposed home: {:?} at ${:04X}, {:?} at ${:04X}",
        other.object, other.address, object.object, object.address))); }
    Ok(())
}

/// Preserve explicit source operands, declared regions and decoded assembly.
/// Generated FixedZeroPage operands are checked by residence, not mistaken for
/// source exposure. Unknown pointee footprints are deliberately not numeric
/// observations; undecodable explicit machine operands still prevent a proof.
pub(super) fn numeric_observations(p: &MirProgram, memory: Option<&MirPhysicalMemory>) -> Result<Vec<(u16, u16)>, UnresolvedObservation> {
    observation_ranges(p, memory, false)
}

// The fixed-local proof accounts for ordinary numeric loads and stores by
// instruction site. Every other numeric observer remains a physical exclusion.
pub(super) fn observation_ranges(p: &MirProgram, memory: Option<&MirPhysicalMemory>, site_checked: bool) -> Result<Vec<(u16, u16)>, UnresolvedObservation> {
    let mut out = buffer_ranges(p, memory);
    out.extend(non_buffer_ranges(p, memory, site_checked, None)?);
    Ok(out)
}

// Only named homes have an independent residence proof for setup, entry
// reads and return clobbers. Spill, persistent and fixed-local proofs use
// observation_ranges and retain the decoded operands.
fn named_ranges(p: &MirProgram, memory: &MirPhysicalMemory) -> Result<Vec<(u16, u16)>, Vec<MirDiagnostic>> {
    non_buffer_ranges(p, Some(memory), false, Some(&Trace::disabled()))
        .map_err(UnresolvedObservation::diagnostics)
}

fn non_buffer_ranges(p: &MirProgram, memory: Option<&MirPhysicalMemory>, site_checked: bool, homes: Option<&Trace>) -> Result<Vec<(u16, u16)>, UnresolvedObservation> {
    let mut out = Vec::new();
    collect_non_buffer_ranges(p, memory, site_checked, homes, &mut out, None)?;
    Ok(out)
}

fn collect_non_buffer_ranges(
    p: &MirProgram, memory: Option<&MirPhysicalMemory>, site_checked: bool,
    homes: Option<&Trace>, out: &mut Vec<(u16, u16)>,
    mut fpp_callers: Option<&mut BTreeSet<RoutineId>>,
) -> Result<(), UnresolvedObservation> {
    use crate::mir6502::analysis::sites::MirSite;
    use crate::mir6502::runtime_contracts::{buffers, library, library_invocation};
    let mut missing = None;
    use crate::mir6502::runtime_contracts::observations::{Consumer, Observations};
    let coverage = match homes {
        Some(trace) => Observations::collect(p, Consumer::NamedHomes, trace),
        None => Observations::collect(p, Consumer::CaptureOnly, &Trace::disabled()),
    };
    for r in &p.routines {
        if coverage.capture_body == Some(r.id) {
            continue;
        }
        let values = r.blocks.iter().flat_map(|b| &b.ops)
            .any(|op| library_invocation(p, op).is_some() || library::reviewed_memory_routine(p, op).is_some()
                || library::reviewed_string_routine(p, op).is_some()
                || library::reviewed_decimal_routine(p, op).is_some()
                || library::reviewed_native_decimal(op))
            .then(|| buffers::argument_values(p, r)).flatten();
        for b in &r.blocks {
            for (direct, memory) in b.ops.iter().filter_map(|op| {
                // A canonical FPP call has only implicit workspace operands.
                // Separate it before merging ranges so an explicit access to
                // the same address still excludes that byte everywhere.
                if let Some(callers) = &mut fpp_callers
                    && MirAtariFppService::from_canonical_call(op).is_some()
                {
                    callers.insert(r.id);
                    return None;
                }
                let direct = !matches!(op, MirOp::MachineBlock { .. } | MirOp::Call { .. }
                    | MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. } | MirOp::Barrier { .. });
                Some((direct, classify_op(op).memory))
            }).chain(std::iter::once((false, classify_terminator(&b.terminator).memory))) {
                for range in memory.direct_reads.iter().chain(&memory.direct_writes) {
                    if !(site_checked && direct && matches!(range.base, MirMem::Absolute(_))) && let Some(a) = numeric_base(p, &range.base) {
                        out.push((a, range.bytes));
                    }
                }
                for mem in &memory.address_references {
                    if let MirMem::Absolute(a) = mem {
                        out.push((*a, 1));
                    }
                }
                for effect in [&memory.structured_reads, &memory.structured_writes] {
                    if let MirMemoryEffect::Regions(regions) = effect {
                        for region in regions {
                            match region.kind {
                                MirMemoryRegionKind::AbsoluteRange
                                | MirMemoryRegionKind::ZeroPage => {
                                    out.push((region.offset, region.size))
                                }
                                MirMemoryRegionKind::Stack => {
                                    out.push((0x100u16.wrapping_add(region.offset), region.size))
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            for (op_index, op) in b.ops.iter().enumerate() {
                let site = values.as_ref().map(|v| (v, MirSite::Op { block: b.id, op_index }));
                if let Some(contract) = library_invocation(p, op) {
                    for buffer in &contract.buffers {
                        let (base, bytes) = buffer.project(p, op, site);
                        if let Some(base) = base && bytes != 0 {
                            // A block operation can change its own pointer or
                            // count, including an incoming lane it only reads.
                            // The original span then fails to bound later reads
                            // as well as writes. Apply this to both providers.
                            if buffer.write && matches!(buffer.extent, buffers::BufferExtent::Count { .. })
                                && (0xa0u16..=0xa5).any(|a| a.wrapping_sub(base) < bytes)
                            {
                                out.extend([(0, u16::MAX), (u16::MAX, 1)]);
                            } else {
                                out.push((base, bytes));
                            }
                        }
                    }
                }
                if let Some(routine) = library::reviewed_memory_routine(p, op)
                    && let Some(address) = buffers::argument_word(p, op, 0, site)
                {
                    let low_value = buffers::argument_byte_value(p, op, 2, MirWidth::Byte, site);
                    out.extend(routine.numeric_observations(address, low_value));
                }
                if let Some(routine) = library::reviewed_string_routine(p, op) {
                    out.extend(routine.numeric_observations(library::string_arguments(p, op, site)));
                }
                if let Some(decimal) = library::reviewed_decimal_routine(p, op) {
                    if !decimal.parses() {
                        out.extend(crate::callee6502::sys_decimal::FORMAT_WORKSPACE.iter()
                            .map(|&(start, end)| (start, end - start + 1)));
                    }
                    if let Some(address) = library::decimal_buffer(p, op, decimal, site) {
                        if decimal.may_retarget_destination(address) {
                            out.extend([(0, u16::MAX), (u16::MAX, 1)]);
                        } else {
                            out.push((address, decimal.buffer_bytes()));
                        }
                    }
                }
                out.extend(library::native_decimal_observations(p, r, op, site, memory));
                if let MirOp::Load {
                    src: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base },
                    width,
                    ..
                }
                | MirOp::Store {
                    dst: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base },
                    width,
                    ..
                } = op
                {
                    let bytes = 255 + crate::mir6502::abi::action_arg_width_bytes(*width);
                    if let Some(a) = numeric_base(p, base) {
                        out.push((a, bytes));
                    } else if (matches!(base, MirMem::Static { .. } | MirMem::Global { .. })
                        || inline_array_base(r, base))
                        && let Some(layout) = memory {
                        let a = layout.assembly_address(r.id, base).ok_or_else(|| UnresolvedObservation {
                            routine: r.name.clone(), routine_id: r.id.0, block: b.label.clone(),
                            machine_block: 0, stage: "indexed layout", operand: Some(format!("{base:?}")),
                        })?;
                        // An ordinary indexed access can reach physical ZP if its
                        // relocated base is in page zero or indexing wraps at $FFFF.
                        if a < 256 { out.push((a, bytes.min(256 - a))); }
                        let end = u32::from(a) + u32::from(bytes);
                        if end > 65536 { out.push((0, (end - 65536) as u16)); }
                    }
                }
                if let MirOp::MachineBlock { id, .. } = op {
                    let unresolved = || UnresolvedObservation {
                        routine: r.name.clone(),
                        routine_id: r.id.0,
                        block: b.label.clone(),
                        machine_block: id.0,
                        stage: "decode", operand: None,
                    };
                    let Some(inventory) = p.machine_blocks.iter().find(|m| m.id == *id)
                        .and_then(|machine| machine_storage_observations(machine, r, p))
                    else {
                        if memory.is_some() { return Err(unresolved()); }
                        missing.get_or_insert_with(unresolved);
                        continue;
                    };
                    if let Some(layout) = memory {
                        for offset in &inventory.inline_bytes {
                            let bytes = layout.machine_block_byte(r.id, *id, *offset)
                                .ok_or_else(|| UnresolvedObservation { stage: "inline code layout",
                                    operand: Some(format!("offset {offset:#06X}")), ..unresolved() })?;
                            out.extend(bytes.into_iter().map(|address| (address, 1)));
                        }
                    }
                    for (access, write) in inventory.reads.iter().map(|a| (a, false))
                        .chain(inventory.writes.iter().map(|a| (a, true)))
                    {
                        if let Some(ranges) = access.resolve(p, r.id, memory) {
                            // A matched inline review bounds each symbolic local operand
                            // within its pinned declaration. Its relocation follows that
                            // object. The declaration overlap check uses its own layout.
                            if r.frame.block_reviews.contains_key(id)
                                && matches!(access.address.base, MirMem::Local { .. }) {
                                continue;
                            }
                            for range in ranges {
                                let base = fixed_storage_address(p, &range.base).expect("resolved physical address");
                                if write && !inventory.inline_bytes.is_empty()
                                    && let Some(layout) = memory
                                    && patched_write_may_redirect(layout, base, range.bytes,
                                        access.ordinary_global_range(p).is_some_and(|object|
                                            layout.contains_ordinary_global_range(&object.base, base, range.bytes)))
                                {
                                    return Err(UnresolvedObservation { stage: "patched write layout",
                                        operand: Some(format!("{access:?}")), ..unresolved() });
                                }
                                if (0xa0..0xa4).contains(&base) {
                                    let private = matches!(access.address.base, MirMem::Absolute(_) | MirMem::FixedZeroPage(_))
                                        && coverage.invocation_byte(r.id, base, range.bytes);
                                    if let Some(trace) = homes {
                                        trace.event("runtime-operand", || serde_json::json!({
                                            "consumer":"NamedHomes", "routine":r.name, "machine":id.0,
                                            "address":base, "bytes":range.bytes, "write":write,
                                            "decision":if private { "check-call-lifetime" } else { "retain-physical-observer" },
                                        }));
                                    }
                                    if private { continue; }
                                }
                                out.push((base, range.bytes));
                            }
                        } else if memory.is_some() {
                            return Err(UnresolvedObservation { stage: "layout",
                                operand: Some(format!("{access:?}")), ..unresolved() });
                        }
                    }
                }
            }
        }
    }
    missing.map_or(Ok(()), Err)
}

fn patched_write_may_redirect(layout: &MirPhysicalMemory, base: u16, bytes: u16, owned_global: bool) -> bool {
    crate::callee6502::sys_cio::accesses_bank_controls(base, bytes)
        || layout.program_image.as_ref().is_none_or(|image| (0..bytes).any(|offset| {
            let byte = base.wrapping_add(offset);
            (0x100..0x200).contains(&byte) || (!owned_global && image.contains(&byte))
        }))
}

fn numeric_base(p: &MirProgram, mem: &MirMem) -> Option<u16> {
    match mem {
        MirMem::Absolute(_) | MirMem::Global { .. } => fixed_storage_address(p, mem),
        // Generated scratch traffic is checked by residence. Only the explicit
        // machine inventory above records FixedZeroPage as a source observer.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[atari_test::case]
    fn provider_named_homes_keep_buffers_and_independent_machine_observations() {
        use crate::mir6502::{Mir6502Config, lower_program, materialize_program_with_origin_and_runtime};
        use crate::runtime::Runtime;
        for (calls, expected) in [
            ("Poke($980,1) PokeC($982,2)", vec![]),
            ("PokeC($A0,$12A1)", vec![0xa0,0xa2]),
            ("Poke($A3,1)", vec![0xa3]),
            ("BYTE b b=Peek($A1)", vec![0xa1,0xa2]),
            ("MoveBlock($990,$980,3) SetBlock($940,2,7) Zero($960,7)", vec![]),
            ("MoveBlock($990,$980,3) MoveBlock($990,$A1,2)", vec![0xa1,0xa2]),
            ("Zero($960,7) SetBlock($A0,2,7)", vec![0xa0,0xa1,0xa2,0xa3]),
            ("MoveBlock($A4,$980,3)", vec![0xa0,0xa1,0xa2,0xa3]),
        ] {
            let source = format!("PROC Main() {calls} RETURN");
            let ast = crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
            let model = crate::semantic::analyze(&ast).unwrap();
            let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
            let nir = crate::nir::optimize_program(&nir).unwrap();
            for runtime in atari_test::runtimes!(Runtime) {
                let p = materialize_program_with_origin_and_runtime(
                    lower_program(&nir).unwrap(), &Mir6502Config::optimized(), 0x3000, runtime,
                ).unwrap();
                let (ranges, missing) = observed_ranges(&p, &Trace::disabled(), None);
                let named = pool_overlap(&ranges);
                assert!(missing.is_none());
                let found: Vec<_> = (0xa0..0xa4).filter(|x| named.contains(x)).collect();
                assert_eq!(found, expected, "{runtime:?} {calls}");
                if runtime == Runtime::Standalone {
                    let raw = pool_overlap(&numeric_observations(&p, None).unwrap());
                    assert!(raw.contains(&0xa0), "{calls}");
                }
            }
        }
    }

    #[atari_test::case]
    fn selected_sargs_only_exposes_argument_inputs_in_both_runtimes() {
        use crate::mir6502::{Mir6502Config, lower_program, materialize_program_with_origin_and_runtime};
        use crate::runtime::Runtime;

        let source = "PROC Capture(BYTE a,b,c,d,e) RETURN PROC Main() Capture(1,2,3,4,5) RETURN";
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model = crate::semantic::analyze(&ast).unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        for runtime in atari_test::runtimes!(Runtime) {
            let mut p = materialize_program_with_origin_and_runtime(
                lower_program(&nir).unwrap(), &Mir6502Config::default(), 0x3000, runtime,
            ).unwrap();
            let seen = numeric_observations(&p, None).unwrap();
            for address in [0x11, 0x04c1, 0x000a, 0x000b, 0xe4] {
                assert!(!seen.iter().any(|&(base, bytes)| (address as u16).wrapping_sub(base) < bytes));
            }
            let helper = p.runtime_helpers.iter_mut().find(|h| h.helper == MirRuntimeHelper::SArgs).unwrap();
            helper.binding = None;
            // Without the binding, the assembly inventory must include the
            // entire indexed $A0,Y range instead of just the five ABI lanes.
            assert!(numeric_observations(&p, None).unwrap().contains(&(0xa0, 256)));
        }
    }

    #[test]
    fn symbolic_observation_retained_sources_use_their_own_layouts_and_protect_old_and_new_homes() {
        let source = "PROC POINTER ptr\nPROC Probe=*()\nASM\n jmp (ptr)\nENDASM\nPROC Main() RETURN";
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model = crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern()).unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let p = crate::mir6502::lower_program(&nir).unwrap();
        let id = p.globals.iter().find(|g| g.name == "ptr").unwrap().id;
        let map = |address| {
            let mut m = MirPhysicalMemory::default();
            m.protect_source_storage(Some(vec![SourceStorage { object: SourceObject::Global(id),
                binding: None, offset: 0, address, bytes: 2 }]));
            m
        };
        let old = map(0x30ff);
        let new = map(0x4100);
        // A later cleanup may remove the operation; its retained input still observes it.
        let mut removed = p.clone();
        for r in &mut removed.routines { for b in &mut r.blocks {
            b.ops.retain(|op| !matches!(op, MirOp::MachineBlock { .. }));
        }}
        assert!(numeric_observations(&p, None).unwrap().is_empty()); // Decodable pending.
        assert!(numeric_observations(&removed, Some(&new)).unwrap().is_empty());
        let observed = resolve_sources(&[(&p, &old), (&p, &new), (&removed, &new)]).unwrap();
        assert_eq!(observed, [(0x30ff, 1), (0x3000, 1), (0x4100, 1), (0x4101, 1)]);
        for address in [0x30ff, 0x3000, 0x4100, 0x4101, 0xe4] {
            let object = SourceStorage { object: SourceObject::Routine { owner: RoutineId(99),
                slot: MirStorageId(0), base: MirStorageBase::Local(crate::nir::LocalId(0)) },
                binding: None, offset: 0, address, bytes: 1 };
            let mut m = MirPhysicalMemory::default();
            m.protect_source_storage(Some(vec![object.clone()]));
            assert_eq!(check(&object, &m, &observed).is_ok(), address == 0xe4);
        }
        let missing = MirPhysicalMemory::default();
        let errors = resolve_sources(&[(&p, &old), (&p, &missing)]).unwrap_err();
        assert!(errors[0].message.contains("stage layout"));
        assert!(errors[0].message.contains("PointerFetch"));
    }

    #[test]
    fn fixed_observation_alias_fetches_protect_both_lanes_without_observing_scratch() {
        let source = "BYTE POINTER ptr=$E4 BYTE POINTER link=ptr+2\nPROC Probe=*()\nASM\n lda (link),y\n rts\nENDASM\nPROC Main() RETURN";
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model = crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern()).unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let mut p = crate::mir6502::lower_program(&nir).unwrap();
        let ptr = p.globals.iter().find(|g| g.name == "ptr").unwrap().id;
        let link = p.globals.iter_mut().find(|g| g.name == "link").unwrap();
        link.backing = MirGlobalBacking::Alias { target: ptr, offset: 2 };
        p.routines.last_mut().unwrap().blocks[0].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xac))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte,
        });
        let observations = numeric_observations(&p, None).unwrap();
        assert!(observations.contains(&(0xe6, 1)));
        assert!(observations.contains(&(0xe7, 1)));
        assert!(!observations.contains(&(0xac, 1)));
        for address in [0xe6, 0xe7, 0x4000] {
            let record = SourceStorage {
                object: SourceObject::Routine { owner: RoutineId(99), slot: MirStorageId(0),
                    base: MirStorageBase::Local(crate::nir::LocalId(0)) },
                binding: None, offset: 0, address, bytes: 1,
            };
            let mut memory = MirPhysicalMemory::default();
            memory.protect_source_storage(Some(vec![record.clone()]));
            assert_eq!(check(&record, &memory, &observations).is_ok(), address == 0x4000);
        }
    }

    #[atari_test::case]
    fn standalone_initial_zp_resolves_indexed_inline_local_arrays() {
        let n = crate::mir6502::selection::transaction_tests::source(
            "BYTE k=$600 PROC Main() BYTE ARRAY data(16) data(k)=k RETURN",
        );
        let mut p = crate::mir6502::lower_program(&n).unwrap();
        let r = &mut p.routines[0];
        let slot = &r.frame.locals[0];
        let MirStorageBase::Local(id) = slot.base else { panic!() };
        let object = SourceObject::Routine { owner: r.id, slot: slot.id, base: slot.base.clone() };
        let base = MirMem::Local { id, offset: 0 };
        let store = |dst| MirOp::Store {
            dst, src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte,
        };
        let x = store(MirAddr::AbsoluteIndexedX { base: base.clone() });
        let y = store(MirAddr::AbsoluteIndexedY { base });
        assert!(indirect_subtraction::writes_home_pointee(r, &x));
        assert!(indirect_subtraction::writes_home_pointee(r, &y));
        assert!(classify_op(&y).memory.indirect_writes);
        r.blocks[0].ops = vec![x, y];
        let check_at = |address| {
            let mut memory = MirPhysicalMemory::default();
            memory.protect_source_storage(Some(vec![SourceStorage {
                object: object.clone(), binding: None, address, offset: 0, bytes: 16,
            }]));
            collect_named_observations(&[(&p, &memory)], None).unwrap()
        };
        assert!(!check_at(0x4000).contains(&(0, 0xe5)));
        assert!(check_at(0xffe5).contains(&(0, 0xe5)));
        assert!(check_at(0xe4).contains(&(0xe4, 28)));
        let r = &mut p.routines[0];
        r.frame.locals[0].storage = MirStorageClass::Scalar;
        assert!(!indirect_subtraction::writes_home_pointee(r, &r.blocks[0].ops[0]));
        r.frame.locals[0].storage = MirStorageClass::Array;
        r.frame.local_homes = Some(vec![MirLocalBinding {
            local: id, home: MirLocalHome::ZeroPage(MirFixedZpSlot(0xe0)),
        }]);
        assert!(!indirect_subtraction::writes_home_pointee(r, &r.blocks[0].ops[1]));
    }

    #[atari_test::case]
    fn standalone_initial_zp_resolves_retained_index_width_wrap_and_aliases() {
        let n = crate::mir6502::selection::transaction_tests::source(
            "BYTE ARRAY data(16) PROC Main() data(0)=1 RETURN",
        );
        let mut output = crate::mir6502::lower_program(&n).unwrap();
        let id = output.globals[0].id;
        let slot = MirZpSlot(0);
        output.routines[0].frame.virtual_zero_page.push(slot);
        output.routines[0].frame.zero_page_allocations.push(MirZpAllocation {
            slot, start: MirFixedZpSlot(0xe4), size: 1,
        });
        let mut retained = output.clone();
        let check_at = |address: Option<u16>, width| {
            let mut input = retained.clone();
            input.routines[0].blocks[0].ops.push(MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::AbsoluteIndexedY { base: MirMem::Global { id, offset: 0 } },
                width,
            });
            let mut memory = MirPhysicalMemory::default();
            memory.protect_source_storage(Some(address.into_iter().map(|address| SourceStorage {
                object: SourceObject::Global(id), binding: None, offset: 0, address, bytes: 16,
            }).collect()));
            verify_initial(&input, &output, &memory, true)
        };
        assert!(check_at(None, MirWidth::Byte).unwrap_err()[0].message.contains("indexed layout"));
        check_at(Some(0x4000), MirWidth::Word).unwrap();
        check_at(Some(0xffe4), MirWidth::Byte).unwrap();
        assert!(check_at(Some(0xffe4), MirWidth::Word).is_err());
        assert!(check_at(Some(0xe4), MirWidth::Byte).is_err());
        retained.globals[0].backing = MirGlobalBacking::Absolute(0xe4);
        let mut memory = MirPhysicalMemory::default();
        let fixed = SourceStorage {
            object: SourceObject::Global(id), binding: None, offset: 0, address: 0xe4, bytes: 2,
        };
        let resident = SourceStorage {
            object: SourceObject::Routine { owner: RoutineId(0), slot: MirStorageId(0),
                base: MirStorageBase::Local(crate::nir::LocalId(0)) },
            binding: Some(SourceBinding::Local(MirLocalHome::ZeroPage(MirFixedZpSlot(0xe5)))),
            address: 0xe5, bytes: 1, offset: 0,
        };
        memory.protect_source_storage(Some(vec![fixed, resident]));
        assert!(verify_buffer_addresses(&memory, None, &[(0xe4, 2)]).is_err());
        assert!(verify_initial(&retained, &output, &memory, true).is_err());
    }

    #[test]
    fn object_storage_physical_ranges_protect_old_and_new_lanes() {
        let old = SourceStorage {
            object: SourceObject::Routine {
                owner: RoutineId(0),
                slot: MirStorageId(0),
                base: MirStorageBase::Local(crate::nir::LocalId(0)),
            },
            binding: None,
            offset: 0,
            address: 0x4000,
            bytes: 2,
        };
        let mut new = old.clone();
        new.address = 0xe4;
        new.binding = Some(SourceBinding::Local(MirLocalHome::ZeroPage(
            MirFixedZpSlot(0xe4),
        )));
        for record in [old, new] {
            let mut memory = MirPhysicalMemory::default();
            memory.protect_source_storage(Some(vec![record.clone()]));
            check(&record, &memory, &[(0x6000, 256)]).unwrap();
            for lane in 0..2 {
                assert!(check(&record, &memory, &[(record.address + lane, 1)]).is_err());
            }
            assert!(check(&record, &memory, &[(record.address.wrapping_sub(255), 257)]).is_err());
        }
    }
}

/// Post-request diagnosis only. A map-dependent range or binding is not
/// evidence available to the predictor, even if the addresses happen to agree.
#[cfg(test)]
pub(super) fn obligations(selected: &SelectedPlacement, proposed: &MirProgram, bound: &Executable) -> serde_json::Value {
    let old = &selected.executable;
    let sources = [&*selected.input, &old.program];
    let ranges = |map| sources.iter().map(|p| buffer_ranges(p, map).len()).sum::<usize>();
    let full = sources.iter().map(|p| named_ranges(p, &old.memory).map(|v| v.len()))
        .collect::<Result<Vec<_>, _>>().ok();
    let moved = old.memory.source_storage().unwrap().iter().filter(|s| {
        let SourceObject::Routine { owner, ref base, .. } = s.object else { return false; };
        let before = old.program.routines.iter().find(|r| r.id == owner).unwrap();
        // The proposal precedes helper expansion. Compare both actual
        // routine inventories, as required by the placement size rule.
        let after = bound.program.routines.iter().find(|r| r.id == owner).unwrap();
        match *base {
            MirStorageBase::Param(id) => before.frame.parameter_home(id) != after.frame.parameter_home(id),
            MirStorageBase::Local(id) => before.frame.local_home(id) != after.frame.local_home(id),
            _ => false,
        }
    }).count();
    let mut missing = old.clone();
    missing.memory.protect_source_storage(None);
    let absent = verify_relocation(&missing, bound, &selected.input, proposed)
        .err().map(|d| d[0].message.clone());
    let origin = old.output.origin;
    let known = non_buffer_ranges(&selected.input, None, false, Some(&Trace::disabled()));
    let high = known.as_ref().ok().map(|ranges| ranges.iter().filter(|&&(base, size)|
        size > 0 && u32::from(base) + u32::from(size) > u32::from(origin)).count());
    let within = sources.iter().filter_map(|p| named_ranges(p, &old.memory).ok())
        .flatten().filter(|&(base, size)| old.memory.program_image.as_ref().is_some_and(|image|
            (0..size).any(|i| image.contains(&base.wrapping_add(i))))).count();
    serde_json::json!({
        "without_inventory":absent, "known_above_origin":high, "within_ordinary":within,
        "bound_records":records(&bound.program,&bound.memory).ok().map(|v|v.len()),
        "moved_records": moved, "named_ranges": full,
        "buffers_without_map":ranges(None), "buffers_with_map":ranges(Some(&old.memory)),
        "old_records":records(proposed,&old.memory).ok().map(|v|v.len()),
        "removed":removed_inline_parameters(&selected.input,proposed,&old.memory).ok().map(|v|v.len())
    })
}
