//! Only a current private home can explain a source overlap. Even then,
//! every read needs a separate proof for the incoming physical byte.
use super::*;
use crate::mir6502::{
    analysis::{
        effects::{MirHomeByte, classify_posthome_op},
        known_callees::MirCalleeEntryStage,
        record_bases::{MirPhysicalMemory, SourceBinding, SourceObject},
        storage_ownership::ObjectAddressControl,
    },
    late_cleanup::row_reads::RowReads,
    parameter_homes, runtime_contracts,
};

pub(super) fn private_homes(
    p: &MirProgram,
    map: &MirPhysicalMemory,
    lanes: &[u16],
) -> Result<(), &'static str> {
    let addresses = ObjectAddressControl::new(p);
    let mut checked = BTreeSet::new();
    let mut calls = parameter_homes::ResidenceCalls::at_origin(
        p,
        MirCalleeEntryStage::ActualEntry,
        map.program_image.as_ref().map_or(0, |image| image.start),
    );
    for o in map.source_storage().ok_or("missing-storage")? {
        if !lanes.iter().any(|&a| o.contains(a)) {
            continue;
        }
        let SourceObject::Routine {
            owner,
            slot,
            ref base,
        } = o.object
        else {
            return Err("source-storage");
        };
        let r = p
            .routines
            .iter()
            .find(|r| r.id == owner)
            .ok_or("home-owner")?;
        let declaration = r
            .frame
            .params
            .iter()
            .chain(&r.frame.locals)
            .find(|s| s.id == slot && &s.base == base)
            .ok_or("home-slot")?;
        let start = match (base, &o.binding) {
            (
                MirStorageBase::Param(id),
                Some(SourceBinding::Parameter(home @ MirParamHome::ZeroPage(start))),
            ) if r.frame.parameter_home(*id) == Some(home) => start,
            (
                MirStorageBase::Local(id),
                Some(SourceBinding::Local(home @ MirLocalHome::ZeroPage(start))),
            ) if r.frame.local_home(*id) == Some(home) => start,
            _ => return Err("home-binding"),
        };
        if o.offset != 0 || o.bytes != declaration.storage_size || o.address != u16::from(start.0) {
            return Err("home-extent");
        }
        if checked.insert(owner)
            && (!parameter_homes::verify_bindings(r).is_empty()
                || !parameter_homes::verify_storage_with_address_control(
                    p,
                    r,
                    MirCalleeEntryStage::ActualEntry,
                    &addresses,
                )
                .is_empty()
                || !parameter_homes::verify_residence(r, Some(&mut calls), Some(&addresses))
                    .is_empty())
        {
            return Err("private-home");
        }
    }
    Ok(())
}

// The reviewed MoveBlock entry stages A, X and Y before its first
// source read. Check the actual prefix, including the selected ROM bank.
pub(super) fn stores_before_buffer(op: &MirOp) -> bool {
    const PREFIX: [u8; 6] = [0x85, 0xa0, 0x86, 0xa1, 0x84, 0xa2];
    let MirOp::Call { abi, .. } = op else {
        return false;
    };
    let Some(binding) = &abi.library else {
        return false;
    };
    if binding.kind != Some(MirLibraryRoutine::MoveBlock) {
        return false;
    }
    let Some(body) = &binding.implementation else {
        return false;
    };
    match body.target {
        MirRuntimeHelperTarget::KnownAbsolute(a) => {
            crate::callee6502::sys_graphics::cart_matches(a, &PREFIX)
        }
        MirRuntimeHelperTarget::Routine(id) => {
            let Some(MirOp::MachineBlock { id, .. }) = body
                .routines
                .iter()
                .find(|r| r.id == id)
                .and_then(|r| r.blocks.first())
                .and_then(|b| b.ops.first())
            else {
                return false;
            };
            body.machines.iter().find(|m| m.id == *id).is_some_and(|m| {
                let mut rest = PREFIX.as_slice();
                for item in &m.items {
                    let head = match item {
                        MirMachineItem::Byte(v) => rest.strip_prefix(&[*v]),
                        MirMachineItem::Word(v) => rest.strip_prefix(&v.to_le_bytes()),
                        _ => None,
                    };
                    let Some(next) = head else {
                        return false;
                    };
                    if next.is_empty() {
                        return true;
                    }
                    rest = next;
                }
                false
            })
        }
        _ => false,
    }
}

pub(super) fn collect(
    rows: &RowReads<'_>,
    providers: &BTreeSet<RoutineId>,
    lanes: &[u16],
) -> Result<Vec<Read>, Refusal> {
    let p = rows.program;
    let map = rows.memory;
    private_homes(p, map, lanes)?;
    let mut reads = Vec::new();
    for &a in lanes {
        if !rows.unexposed(a) {
            return Err("physical-exposure".into());
        }
        for (owner, site, operand) in rows.lane_sites(a) {
            if providers.contains(&owner) {
                continue;
            }
            let read = Read {
                owner,
                site,
                byte: a as u8,
            };
            let r = p
                .routines
                .iter()
                .find(|r| r.id == owner)
                .ok_or("missing-owner")?;
            let Some(MirSite::Op { block, op_index }) = site else {
                return Err(read.refuse("unknown-region"));
            };
            let op = r
                .blocks
                .iter()
                .find(|b| b.id == block)
                .and_then(|b| b.ops.get(op_index))
                .ok_or("missing-site")?;
            // Helper effects also list internal workspace. The invocation
            // below supplies the exact incoming lanes of the bound helper.
            if matches!(op, MirOp::RuntimeHelper { .. }) {
                continue;
            }
            let covered = match operand {
                Some((MirMem::FixedZeroPage(_), _)) => true,
                Some((m @ (MirMem::Local { .. } | MirMem::Param { .. }), delta)) => {
                    r.frame.object_lane(m, delta)
                        == Some(MirParamLane::ZeroPage(MirFixedZpSlot(read.byte)))
                }
                _ => false,
            };
            if !covered || matches!(op, MirOp::ReadVolatileByte { .. }) {
                return Err(read.refuse("explicit-read"));
            }
            reads.push(read);
        }
    }
    for r in &p.routines {
        if providers.contains(&r.id) {
            continue;
        }
        let owner = r.id;
        let values = std::cell::LazyCell::new(|| runtime_contracts::buffers::argument_values(p, r));
        for block in &r.blocks {
            for (op_index, op) in block.ops.iter().enumerate() {
                let site = MirSite::Op {
                    block: block.id,
                    op_index,
                };
                let read = |byte| Read {
                    owner,
                    site: Some(site),
                    byte,
                };
                if let MirOp::UpdateIndexedMem { base, .. } = op
                    && !map.ordinary(owner, base)
                    && lanes.iter().any(|a| {
                        map.address(owner, base)
                            .is_none_or(|b| a.wrapping_sub(b) < 256)
                    })
                {
                    return Err("indexed-read".into());
                }
                if !matches!(
                    op,
                    MirOp::RuntimeHelper { .. } | MirOp::Call { .. } | MirOp::SArgsCapture { .. }
                ) {
                    continue;
                }
                let effects = classify_posthome_op(op);
                for &a in lanes {
                    if effects
                        .homes
                        .reads
                        .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(a as u8)))
                    {
                        reads.push(read(a as u8));
                    }
                }
                if let Some(call) = runtime_contracts::invocation(p, r, op) {
                    for buffer in call.buffers.iter().filter(|b| !b.write) {
                        let (base, n) = buffer.project(p, op, values.as_ref().map(|v| (v, site)));
                        if n == 0 {
                            continue;
                        }
                        if let Some(a) = lanes
                            .iter()
                            .copied()
                            .find(|a| base.is_none_or(|b| a.wrapping_sub(b) < n))
                            && !(LANES.contains(&a) && stores_before_buffer(op))
                        {
                            return Err(read(a as u8).refuse("caller-buffer"));
                        }
                    }
                }
            }
        }
        let result = r.direct_result_abi.ok_or("unknown-result")?;
        for &byte in crate::mir6502::abi::direct_result_slots(result) {
            if lanes.contains(&u16::from(byte)) {
                reads.push(Read {
                    owner,
                    site: None,
                    byte,
                });
            }
        }
    }
    Ok(reads)
}
