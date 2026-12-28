//! Permissions to drop stores are independent of snapshot forwarding.
//! Site numbers refer only to the closed, already-forwarded routine.
use super::*;
use crate::mir6502::{
    analysis::{
        effects::{MirMemoryEffects, classify_terminator},
        private_cells,
        record_bases::{SourceBinding, SourceObject, SourceStorage},
        storage_ownership::ObjectAddressControl,
    },
    parameter_homes,
};

fn mentions(e: &MirMemoryEffects, id: LocalId) -> bool {
    let cell = |m: &MirMem| matches!(m,MirMem::Local{id:other,..} if *other==id);
    e.direct_references.iter().chain(&e.address_references).any(cell)
    || e.direct_reads.iter().chain(&e.direct_writes).any(|a|cell(&a.base))
    || [&e.structured_reads,&e.structured_writes].into_iter().any(|e|matches!(e,
        MirMemoryEffect::Regions(regions) if regions.iter().any(|a|a.kind==MirMemoryRegionKind::Local(id))))
}

/// Remove only dead, pure setup within a selected interval. In particular
/// preserve payload loads, all arithmetic and values live on outgoing edges.
fn setup(r: &MirRoutine, c: &Changes, removed: &mut BTreeSet<MirSite>) {
    let defs = MirTempUseDefIndex::from_routine(r);
    for &site in c.sites.iter().rev() {
        let MirSite::Op { block, op_index } = site else {
            continue;
        };
        let b = r.blocks.iter().find(|b| b.id == block).unwrap();
        let dst = match &b.ops[op_index] {
            MirOp::Load {
                src: MirAddr::Direct(MirMem::Local { id, offset: 0 }),
                dst,
                width: MirWidth::Word,
            } if c.cells.contains(id)
                && slot(r, *id).is_some_and(|s| s.scalar_width == Some(MirWidth::Word)) =>
            {
                dst
            }
            MirOp::LeaAddr {
                dst,
                width: MirWidth::Word,
                ..
            }
            | MirOp::Move {
                dst,
                src: MirValue::Def(MirDef::VTemp(_)),
                width: MirWidth::Word,
            } => dst,
            _ => continue,
        };
        if let MirDef::VTemp(t) = *dst
            && defs
                .uses_of_temp(t)
                .iter()
                .all(|u| removed.contains(&u.site))
        {
            removed.insert(site);
        }
    }
}

fn writes(
    r: &MirRoutine,
    c: &Changes,
    id: LocalId,
    removed: &BTreeSet<MirSite>,
) -> Option<Vec<MirSite>> {
    let s = slot(r, id)?;
    if s.init.is_some()
        || !s.mutable
        || !matches!(
            s.purpose,
            MirStoragePurpose::Storage | MirStoragePurpose::AggregateCapture
        )
    {
        return None;
    }
    let mut result = vec![];
    for b in &r.blocks {
        if mentions(&classify_terminator(&b.terminator).memory, id) {
            return None;
        }
        for (i, op) in b.ops.iter().enumerate() {
            let site = MirSite::Op {
                block: b.id,
                op_index: i,
            };
            if removed.contains(&site) || !mentions(&classify_op(op).memory, id) {
                continue;
            }
            let MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local { id: cell, offset }),
                src,
                width,
            } = op
            else {
                return None;
            };
            if *cell != id
                || !c.sites.contains(&site)
                || !matches!(
                    src,
                    MirValue::ConstU8(_)
                        | MirValue::ConstU16(_)
                        | MirValue::Def(MirDef::VTemp(_) | MirDef::VTempByte { .. })
                )
                || offset.checked_add(if *width == MirWidth::Word { 2 } else { 1 })?
                    > s.storage_size
            {
                return None;
            }
            result.push(site);
        }
    }
    Some(result)
}

pub(super) fn remove(p: &mut MirProgram, batch: &mut Batch) -> bool {
    for r in &p.routines {
        let Some(c) = batch.changes.get_mut(&r.id) else {
            continue;
        };
        if c.cells.is_empty()
            || r.frame.contains_source_asm
            || r.frame
                .locals
                .iter()
                .any(|s| matches!(s.base, MirStorageBase::LocalAlias { .. }))
            || private_cells::frame_exposed_in_data(p, r.id)
            || r.blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op, MirOp::MachineBlock { .. } | MirOp::SArgsCapture { .. }))
        {
            continue;
        }
        let mut removed = BTreeSet::new();
        // Removing the fill pointer save can make the address of the capture
        // dead. Recompute uses before considering the capture itself.
        for captures in [false, true] {
            setup(r, c, &mut removed);
            for &id in &c.cells {
                let Some(s) = slot(r, id) else { continue };
                if (s.purpose == MirStoragePurpose::AggregateCapture) != captures {
                    continue;
                }
                if let Some(stores) = writes(r, c, id, &removed)
                    && !stores.is_empty()
                {
                    c.protected.insert(id, (s.id, s.storage_size));
                    c.stores += stores.len();
                    removed.extend(stores);
                }
            }
        }
        if !c.protected.is_empty() {
            setup(r, c, &mut removed);
            c.erased = removed;
        }
    }
    for r in &mut p.routines {
        let Some(c) = batch.changes.get(&r.id) else {
            continue;
        };
        if c.erased.is_empty() {
            continue;
        }
        for b in &mut r.blocks {
            let mut i = 0;
            b.ops.retain(|_| {
                let keep = !c.erased.contains(&MirSite::Op {
                    block: b.id,
                    op_index: i,
                });
                i += 1;
                keep
            });
        }
    }
    let control = ObjectAddressControl::new(p);
    batch.changes.iter().all(|(&owner, c)| {
        c.protected
            .keys()
            .all(|&id| control.compiler_controls_address(owner, &MirMem::Local { id, offset: 0 }))
    })
}

fn range(object: &SourceStorage, owner: RoutineId, local: LocalId, slot: MirStorageId) -> bool {
    object.object
        == SourceObject::Routine {
            owner,
            slot,
            base: MirStorageBase::Local(local),
        }
}

/// The control and proposal are private until the last layout decision.
/// Validate the actual two final images, including all placement, helper
/// and late changes. No intermediate address is carried into this proof.
pub(super) fn valid(
    original: &MirProgram,
    trial: &MirProgram,
    batch: &Batch,
    old: &Executable,
    new: &Executable,
) -> Result<(), &'static str> {
    if batch.changes.values().all(|c| c.protected.is_empty()) {
        return Ok(());
    }

    let observations = parameter_homes::resolve_sources(&[
        (original, &old.memory),
        (trial, &new.memory),
        (&old.program, &old.memory),
        (&new.program, &new.memory),
    ])
    .map_err(|_| "unknown-observer")?;
    if batch.changes.values().any(|c| !c.homes.is_empty()) {
        relocation(old, new, &observations)?;
    }
    for (&owner, c) in &batch.changes {
        for (&local, &(slot, size)) in &c.protected {
            for (image, removed) in [(old, false), (new, c.homes.contains(&local))] {
                let inventory = image.memory.source_storage().ok_or("missing-inventory")?;
                if removed {
                    if inventory.iter().any(|s| range(s, owner, local, slot)) {
                        return Err("unexpected-cell");
                    }
                    continue;
                }
                let record = inventory
                    .iter()
                    .find(|s| range(s, owner, local, slot))
                    .ok_or("missing-cell")?;
                // Named ZP lifetimes, scratch and ABI exclusions are checked by
                // verify_physical on both finalized images. Only that proof
                // permits overlap with another invocation's named binding.
                let resident = matches!(record.binding, Some(SourceBinding::Local(MirLocalHome::ZeroPage(start))) if u16::from(start.0)==record.address);
                if record.bytes != size
                    || record.offset != 0
                    || (!resident && record.address < 0x400)
                    || record.address.checked_add(size).is_none()
                {
                    return Err("untracked-cell-layout");
                }
                if observations
                    .iter()
                    .any(|&(a, n)| (0..size).any(|i| (record.address + i).wrapping_sub(a) < n))
                    || !resident
                        && inventory.iter().any(|other| {
                            other.object != record.object
                                && (0..size).any(|i| other.contains(record.address + i))
                        })
                {
                    return Err("observed-cell");
                }
            }
        }
    }
    Ok(())
}
/// Removing every write still leaves a declaration. Recheck all remaining
/// references on the rewritten program before compacting an ordinary frame.
pub(super) fn compact(p: &mut MirProgram, batch: &mut Batch) {
    let control = ObjectAddressControl::new(p);
    for r in &p.routines {
        let Some(c) = batch.changes.get_mut(&r.id) else {
            continue;
        };
        if r.frame.local_homes.is_some()
            || !r.frame.fixed_locals.is_empty()
            || r.frame
                .locals
                .iter()
                .any(|s| matches!(s.base, MirStorageBase::LocalAlias { .. }))
        {
            continue;
        }
        for (&id, &(key, size)) in &c.protected {
            let Some(s) = slot(r, id) else { continue };
            if s.id != key
                || s.storage_size != size
                || s.init.is_some()
                || !control.compiler_controls_address(r.id, &MirMem::Local { id, offset: 0 })
                || r.blocks.iter().any(|b| {
                    mentions(&classify_terminator(&b.terminator).memory, id)
                        || b.ops.iter().any(|op| mentions(&classify_op(op).memory, id))
                })
            {
                continue;
            }
            c.homes.insert(id);
        }
    }
    for r in &mut p.routines {
        if let Some(c) = batch.changes.get(&r.id) {
            r.frame
                .locals
                .retain(|s| !matches!(s.base,MirStorageBase::Local(id) if c.homes.contains(&id)));
        }
    }
}

fn observed(record: &SourceStorage, observations: &[(u16, u16)]) -> bool {
    observations
        .iter()
        .any(|&(a, n)| n > 0 && (record.contains(a) || record.address.wrapping_sub(a) < n))
}

fn relocation(
    old: &Executable,
    new: &Executable,
    observations: &[(u16, u16)],
) -> Result<(), &'static str> {
    let before = old.memory.source_storage().ok_or("missing-inventory")?;
    let after = new.memory.source_storage().ok_or("missing-inventory")?;
    for a in before {
        if let Some(b) = after
            .iter()
            .find(|b| b.object == a.object && b.offset == a.offset)
            && (a.address != b.address || a.bytes != b.bytes)
            && (observed(a, observations) || observed(b, observations))
        {
            return Err("observed-move");
        }
    }
    Ok(())
}
