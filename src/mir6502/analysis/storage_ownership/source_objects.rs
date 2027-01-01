//! Logical source-object exposure, independent of working-home placement.
//! Physical observations remain separate obligations against actual layout.
use super::*;
use crate::nir::LocalId;

pub(in crate::mir6502) struct ObjectAddressControl<'a> {
    source: &'a MirProgram,
    unbounded_alias: bool,
    exposed: BTreeMap<RoutineId, Vec<MirMem>>,
    machine_owners: BTreeSet<RoutineId>,
    reviewed_blocks: BTreeSet<(RoutineId, MirMachineBlockId)>,
}

impl<'a> ObjectAddressControl<'a> {
    pub fn new(source: &'a MirProgram) -> Self {
        Self::collect(source, false)
    }

    pub fn for_home_placement(source: &'a MirProgram) -> Self {
        Self::collect(source, true)
    }

    fn collect(source: &'a MirProgram, relocate_frame: bool) -> Self {
        let mut exposed: BTreeMap<RoutineId, Vec<MirMem>> = BTreeMap::new();
        let mut machine_owners = BTreeSet::new();
        let mut reviewed_blocks = BTreeSet::new();
        let mut unbounded_alias = false;
        for r in &source.routines {
            let cells = exposed.entry(r.id).or_default();
            if !visit_local_alias_storage(&r.frame, |id| cells.push(MirMem::Local { id, offset: 0 })) {
                unbounded_alias = true;
            }
            for block in &r.blocks {
                cells.extend(classify_terminator(&block.terminator).memory.address_references);
                for op in &block.ops {
                    // The entry descriptor follows the whole frame during placement.
                    // Other consumers still observe its address as usual.
                    if relocate_frame && matches!(op, MirOp::SArgsCapture { .. })
                        && r.blocks.first().and_then(|b| b.ops.first()).is_some_and(|entry| std::ptr::eq(entry, op))
                        && crate::mir6502::runtime_contracts::canonical_sargs_capture(r, op) {
                        continue;
                    }
                    cells.extend(classify_op(op).memory.address_references);
                    if relocate_frame && let MirOp::MachineBlock { id, effects } = op
                        && effects.opaque && r.frame.block_reviews.contains_key(id)
                        && let Some(machine) = source.machine_blocks.iter().find(|m| m.id == *id)
                        && let Some(access) = crate::mir6502::analysis::known_callees::reviewed_block(r, machine)
                    {
                        cells.extend(access.direct.reads.into_iter().chain(access.direct.writes).map(|obs| obs.address.base));
                        reviewed_blocks.insert((r.id, *id));
                        continue;
                    }
                    // Raw machine operands can name a source home without a
                    // typed address use. Keep the existing owning-body guard.
                    if matches!(op, MirOp::MachineBlock { .. } | MirOp::SArgsCapture { .. }) {
                        machine_owners.insert(r.id);
                    }
                }
            }
        }
        let mut image = |image: &MirDataImage| {
            for relocation in &image.relocations {
                let (owner, mem) = match relocation.target {
                    MirDataRelocationTarget::Param { routine, id } =>
                        (routine, MirMem::Param { id, offset: 0 }),
                    MirDataRelocationTarget::Local { routine, id } =>
                        (routine, MirMem::Local { id, offset: 0 }),
                    _ => continue,
                };
                exposed.entry(owner).or_default().push(mem);
            }
        };
        for s in &source.statics { image(&s.image); }
        for g in &source.globals {
            match &g.init {
                Some(MirGlobalInit::Placed { image: data, .. } | MirGlobalInit::Bytes { image: data, .. }) => image(data),
                Some(MirGlobalInit::Descriptor { backing, .. }) => image(&backing.image),
                _ => {}
            }
        }
        for s in source.routines.iter().flat_map(|r| r.frame.params.iter().chain(&r.frame.locals)) {
            match &s.init {
                Some(MirStorageInit::Bytes { image: data, .. }) => image(data),
                Some(MirStorageInit::Descriptor { backing, .. }) => image(&backing.image),
                _ => {}
            }
        }
        Self { source, unbounded_alias, exposed, machine_owners, reviewed_blocks }
    }

    pub fn reviewed_block(&self, owner: RoutineId, id: MirMachineBlockId) -> bool {
        self.reviewed_blocks.contains(&(owner, id))
    }

    pub fn is_current(&self, source: &MirProgram) -> bool {
        std::ptr::eq(self.source, source)
    }

    pub fn owns_routine(&self, routine: &MirRoutine) -> bool {
        self.source.routines.iter().any(|r| std::ptr::eq(r, routine))
    }

    /// This logical permission says nothing about initialization, deadness,
    /// ABI/scratch clobbers, or explicit numeric aliases in final placement.
    pub fn compiler_controls_address(&self, owner: RoutineId, object: &MirMem) -> bool {
        let Some(r) = self.source.routines.iter().find(|r| r.id == owner) else { return false; };
        let (base, offset) = match object {
            MirMem::Param { id, offset } => (MirStorageBase::Param(*id), *offset),
            MirMem::Local { id, offset } => (MirStorageBase::Local(*id), *offset),
            _ => return false,
        };
        let mut slots = r.frame.params.iter().chain(&r.frame.locals).filter(|s| s.base == base);
        let Some(slot) = slots.next() else { return false; };
        !self.unbounded_alias && slots.next().is_none() && slot.offset == 0 && offset < slot.storage_size
            && matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry)
            && !self.machine_owners.contains(&owner)
            && !self.exposed.get(&owner).is_some_and(|cells| cells.iter().any(|m| same_object(m, object)))
    }
}

/// Walk the original declaration order even when checking a proposed binding.
/// Removing any slot between the anchor and the end of a view can change which
/// byte an alias observes, including slots skipped by a positive alias offset.
pub(in crate::mir6502) fn visit_local_alias_storage(frame: &MirFrame, mut expose: impl FnMut(LocalId)) -> bool {
    if !frame.locals.iter().any(|s| matches!(s.base, MirStorageBase::LocalAlias { .. })) {
        return true;
    }
    let mut roots = BTreeMap::new();
    for (index, slot) in frame.locals.iter().enumerate() {
        match slot.base {
            MirStorageBase::Local(id) => { roots.insert(id, (index, 0u16)); }
            MirStorageBase::LocalAlias { id, target } => {
                let Some(&(root, target_offset)) = roots.get(&target) else { return false };
                let Some(offset) = target_offset.checked_add(slot.offset) else { return false };
                roots.insert(id, (root, offset));
                let mut extent = u32::from(offset) + u32::from(slot.logical_size(slot.storage_size));
                for (n, backing) in frame.locals[root..].iter().enumerate() {
                    let MirStorageBase::Local(local) = backing.base else { continue };
                    expose(local);
                    // A deferred array may be absent from the inline sequence.
                    // Its own logical bytes still back aliases rooted there.
                    if backing.is_deferred_array() && n != 0 { continue; }
                    extent = extent.saturating_sub(u32::from(backing.logical_size(backing.storage_size)));
                    if extent == 0 { break; }
                    if backing.is_deferred_array() { return false; }
                }
                if extent != 0 { return false; }
            }
            _ => {}
        }
    }
    true
}

/// An alias extending outside known local storage can observe another frame
/// or compiler spill. A home-placement trial may move either one.
pub(in crate::mir6502) fn local_aliases_bounded(program: &MirProgram) -> bool {
    program.routines.iter().all(|r| visit_local_alias_storage(&r.frame, |_| {}))
}

fn same_object(a: &MirMem, b: &MirMem) -> bool {
    match (a, b) {
        (MirMem::Param { id: a, .. }, MirMem::Param { id: b, .. }) => a == b,
        (MirMem::Local { id: a, .. }, MirMem::Local { id: b, .. }) => a == b,
        _ => false,
    }
}

#[cfg(test)]
#[path = "source_objects_tests.rs"]
mod tests;
