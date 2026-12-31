//! Reconstruct an already rotated loop from the current CFG. These facts
//! cannot be fed back into the selector which rotates head-tested loops.
use super::*;
use crate::mir6502::{
    analysis::{
        effects::MirHomeByte, record_bases::MirPhysicalMemory,
        storage_ownership::ObjectAddressControl,
    },
    ir::*,
};
use std::{collections::BTreeMap, sync::Arc};

pub(in crate::mir6502) mod masked;

#[cfg_attr(test, derive(PartialEq))]
#[derive(Default, Clone)]
pub(in crate::mir6502) struct CounterHomes {
    bytes: Arc<BTreeMap<(RoutineId, MirMem), MirStorageId>>,
    runtime: crate::runtime::Runtime,
}

fn byte(slot: &MirStorageSlot) -> Option<MirMem> {
    if slot.storage_size != 1
        || slot.scalar_width != Some(MirWidth::Byte)
        || slot.storage != MirStorageClass::Scalar
        || !slot.mutable
        || slot.purpose != MirStoragePurpose::Storage
        || slot.init.is_some()
    {
        return None;
    }
    match slot.base {
        MirStorageBase::Local(id) => Some(MirMem::Local { id, offset: 0 }),
        MirStorageBase::Param(id) => Some(MirMem::Param { id, offset: 0 }),
        _ => None,
    }
}

impl CounterHomes {
    // Capture exposure before lowering can erase address references.
    pub(in crate::mir6502) fn collect(p: &MirProgram) -> Self {
        let control = ObjectAddressControl::new(p);
        let mut homes = BTreeMap::new();
        for r in &p.routines {
            for s in r.frame.locals.iter().chain(&r.frame.params) {
                if let Some(mem) = byte(s)
                    && control.compiler_controls_address(r.id, &mem)
                {
                    homes.insert((r.id, mem), s.id);
                }
            }
        }
        Self { bytes: Arc::new(homes), ..Self::default() }
    }

    pub(in crate::mir6502) fn for_runtime(mut self, runtime: crate::runtime::Runtime) -> Self {
        self.runtime = runtime;
        self
    }

    pub(in crate::mir6502) fn address(
        &self,
        r: &MirRoutine,
        mem: &MirMem,
        map: &MirPhysicalMemory,
    ) -> Option<u16> {
        let id = self.bytes.get(&(r.id, mem.clone()))?;
        let slot = r
            .frame
            .locals
            .iter()
            .chain(&r.frame.params)
            .find(|s| s.id == *id && byte(s).as_ref() == Some(mem))?;
        let addr = map.address(r.id, mem)?;
        if slot.offset != 0 || !map.execution_disjoint(addr) {
            return None;
        }
        if let Some(MirParamLane::ZeroPage(zp)) = r.frame.object_lane(mem, 0) {
            if addr != u16::from(zp.0) || !r.frame.fixed_zero_page.contains(&zp) {
                return None;
            }
        } else if !map.ordinary(r.id, mem) {
            return None;
        }
        Some(addr)
    }
}

/// All sites are relative to one immutable routine. The preheader's last
/// store, latch's last update and test ops 0/1 are exact, verified sites.
#[derive(Debug)]
pub(in crate::mir6502) struct RotatedLoop {
    pub preheader: MirBlockId,
    pub body: MirBlockId,
    pub latch: MirBlockId,
    pub arms: Option<[MirBlockId; 2]>,
    pub test: MirBlockId,
    pub exit: MirBlockId,
    pub induction: MirMem,
    pub initial: u8,
    pub bound: u8,
}

pub(in crate::mir6502) fn recognize(
    r: &MirRoutine,
    cfg: &MirCfg,
    test: &MirBlock,
) -> Option<RotatedLoop> {
    let (induction, compare) = header_compare(test)?;
    let (MirCountDirection::Ascending, body, exit, bound, false) =
        compare_loop_edges(test, compare)?
    else {
        return None;
    };
    if !matches!(
        test.ops[1],
        MirOp::Compare {
            dst: MirCondDest::Flags,
            ..
        }
    ) || !test.params.is_empty()
        || cfg.entry() == Some(exit)
        || cfg.entry() == Some(body)
        || cfg.entry() == Some(test.id)
        || !cfg.reachable().contains(&body)
        || cfg.predecessors(exit) != &BTreeSet::from([test.id])
        || cfg.predecessors(body).len() != 2
        || cfg.predecessors(test.id).len() != 1
    {
        return None;
    }
    let preheader = *cfg.predecessors(body).iter().find(|&&id| id != test.id)?;
    let latch = *cfg.predecessors(test.id).first()?;
    let mut ids = BTreeSet::from([preheader, body, test.id, exit]);
    if ids.len() != 4 || !block_by_id(r, body)?.params.is_empty() {
        return None;
    }
    // A diamond has no side entrances or side exits. Both arms rejoin
    // immediately before the unique increment and the same test.
    let arms = if latch == body {
        None
    } else {
        let MirTerminator::Branch {
            cond: MirCond::FusedCompare { producer, .. },
            then_edge,
            else_edge,
        } = &block_by_id(r, body)?.terminator
        else {
            return None;
        };
        let arms = [then_edge.target, else_edge.target];
        if !ids.insert(latch)
            || cfg.entry() == Some(latch)
            || !then_edge.args.is_empty()
            || !else_edge.args.is_empty()
            || producer.block != body
            || producer.op_index.checked_add(1)? != block_by_id(r, body)?.ops.len()
            || !matches!(
                block_by_id(r, body)?.ops.get(producer.op_index),
                Some(MirOp::Compare {
                    dst: MirCondDest::Flags,
                    ..
                })
            )
            || cfg.predecessors(latch) != &BTreeSet::from(arms)
        {
            return None;
        }
        for arm in arms {
            let b = block_by_id(r, arm)?;
            if !ids.insert(arm)
                || cfg.entry() == Some(arm)
                || !b.params.is_empty()
                || cfg.predecessors(arm) != &BTreeSet::from([body])
                || b.terminator != MirTerminator::Jump(MirEdge::plain(latch))
            {
                return None;
            }
        }
        Some(arms)
    };
    let update = block_by_id(r, latch)?;
    if !update.params.is_empty()
        || latch_update(update, test.id, &induction)? != (MirCountDirection::Ascending, 1)
    {
        return None;
    }
    let initial = byte_constant(&preheader_initial(
        block_by_id(r, preheader)?,
        body,
        &induction,
    )?)?;
    if initial >= bound {
        return None;
    }
    let prefix = arms.into_iter().flat_map(|[a, b]| [body, a, b]);
    for op in prefix
        .flat_map(|id| &block_by_id(r, id).unwrap().ops)
        .chain(&update.ops[..update.ops.len() - 1])
    {
        let memory = classify_op(op).memory;
        if memory.definitely_writes(&induction)
            || memory.address_references.contains(&induction)
            || matches!(
                op,
                MirOp::Call { .. }
                    | MirOp::MachineBlock { .. }
                    | MirOp::RuntimeHelper { .. }
                    | MirOp::Barrier { .. }
                    | MirOp::ReadVolatileByte { .. }
                    | MirOp::WriteVolatileByte { .. }
                    | MirOp::SArgsCapture { .. }
            )
        {
            return None;
        }
    }
    Some(RotatedLoop {
        preheader,
        body,
        latch,
        arms,
        test: test.id,
        exit,
        induction,
        initial: initial as u8,
        bound: bound as u8,
    })
}

/// Only for operations with modeled effects. Ordinary pointees do not
/// expose a compiler-chosen counter, but their address operands still can.
pub(in crate::mir6502) fn disjoint(
    op: &MirOp,
    owner: RoutineId,
    addr: u16,
    map: &MirPhysicalMemory,
) -> bool {
    if let MirOp::Load {
        src: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base },
        ..
    } | MirOp::BinaryDirectIndexedByte {
        source: MirByteIndexedSource::Absolute { base, .. }, ..
    } = op
    {
        let Some(start) = map.address(owner, base) else {
            return false;
        };
        if start.checked_add(255).is_none() || addr.wrapping_sub(start) < 256 {
            return false;
        }
    }
    let effects = classify_op(op);
    let memory = &effects.memory;
    if memory.opaque || memory.ordered_access || !memory.address_references.is_empty() {
        return false;
    }
    if memory
        .direct_reads
        .iter()
        .chain(&memory.direct_writes)
        .any(|range| {
            map.address(owner, &range.base)
                .is_none_or(|base| addr.wrapping_sub(base) < range.bytes)
        })
    {
        return false;
    }
    let new_home = |h: &MirHomeByte| match *h {
        MirHomeByte::FixedZeroPage(slot) => Some(u16::from(slot.0)),
        MirHomeByte::VirtualZeroPage { slot, offset } => map
            .address(owner, &MirMem::ZeroPage(slot))?
            .checked_add(offset),
        MirHomeByte::Spill { id, offset } => map.address(owner, &MirMem::Spill { id, offset }),
    };
    effects
        .addresses
        .pair_reads
        .iter()
        .chain(&effects.addresses.pair_writes)
        .chain(&effects.homes.reads)
        .chain(&effects.homes.writes)
        .all(|home| new_home(home).is_some_and(|a| a != addr))
}
