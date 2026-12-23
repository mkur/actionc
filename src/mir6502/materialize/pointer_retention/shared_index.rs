//! Match the two byte indices at their actual uses, after physical placement.
use super::*;
use crate::mir6502::analysis::machine_values::MirMachineValue;
use crate::mir6502::ir::{MirBlock, MirParamLane};

const LENGTH: usize = 5;

pub(super) struct CopyWindow<'a> {
    pub(super) destination: &'a MirMem,
    pub(super) source: &'a MirMem,
    index: &'a MirMem,
}

fn pointer(value: &MirValue) -> Option<&MirMem> {
    let MirValue::Word { lo, hi } = value else {
        return None;
    };
    let (MirValue::PointerCell(lo), MirValue::PointerCell(hi)) = (&**lo, &**hi) else {
        return None;
    };
    (matches!(
        lo,
        MirMem::Param { offset: 0, .. } | MirMem::Local { offset: 0, .. }
    ) && *hi == offset_mem(lo, 1))
    .then_some(lo)
}

fn window(ops: &[MirOp]) -> Option<CopyWindow<'_>> {
    let [
        MirOp::MaterializeIndexedAddress {
            consumer: DEST_POINTER_PAIR,
            base: destination,
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 1,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(index),
            width: MirWidth::Byte,
        },
        MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            base: source,
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 1,
        },
        MirOp::LoadIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        },
        MirOp::StoreIndirect {
            consumer: DEST_POINTER_PAIR,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
    ] = ops
    else {
        return None;
    };
    Some(CopyWindow {
        destination: pointer(destination)?,
        source: pointer(source)?,
        index,
    })
}

// A direct store records A = cell on first entry. On a counted backedge
// the reload and flags-only compare must establish that same relation.
pub(super) fn capture<'a>(
    r: &MirRoutine,
    b: &'a MirBlock,
    i: usize,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
) -> Option<CopyWindow<'a>> {
    let matched = window(b.ops.get(i..i + LENGTH)?)?;
    let index = matched.index;
    let address = map.address(r.id, index)?;
    if !matches!(index, MirMem::Local { .. } | MirMem::Param { .. })
        || (u16::from(DEST_POINTER_SCRATCH_LO)..=u16::from(POINTER_SCRATCH_HI)).contains(&address)
        || !map.execution_disjoint(address)
        || !(map.ordinary(r.id, index)
            || matches!(r.frame.object_lane(index, 0), Some(MirParamLane::ZeroPage(slot))
                if u16::from(slot.0) == address && r.frame.fixed_zero_page.contains(&slot)))
    {
        return None;
    }
    let before = c.point(MirSite::Op {
        block: b.id,
        op_index: i,
    });
    matches!(c.accumulator_value_at(before),
        MirProof::Proven(MirMachineValue::DirectMem(cell)) if &cell == index)
    .then_some(matched)
}

pub(super) fn has_candidate(r: &MirRoutine) -> bool {
    r.blocks
        .iter()
        .any(|b| b.ops.windows(LENGTH).any(|ops| window(ops).is_some()))
}

// Prove the page at the access. The low byte can change on each iteration.
// Including a possible carry, both the effective and preliminary reads
// must stay in the RAM window [page, page + 510]. A repeated copy cannot
// invalidate its own high byte. The source pair always resides in ZP.
fn safe_page(
    r: &MirRoutine,
    cfg: &MirCfg,
    b: &MirBlock,
    i: usize,
    high: MirMem,
    map: &MirPhysicalMemory,
) -> Option<()> {
    let address = map.address(r.id, &high)?;
    if !cfg.reachable().contains(&b.id) {
        return None;
    }
    // Scan a prefix on first visit, and the suffix on a backedge. Once
    // visited, a block's predecessors need only be checked once.
    let mut pending = vec![(b.id, i)];
    let mut seen = BTreeSet::new();
    'path: while let Some((id, end)) = pending.pop() {
        if !seen.insert((id, end)) {
            continue;
        }
        let block = &r.blocks[cfg.block_index(id)?];
        for n in (0..end).rev() {
            if id == b.id && (i..i + LENGTH).contains(&n) {
                continue;
            }
            match &block.ops[n] {
                MirOp::LoadImm {
                    width: MirWidth::Byte,
                    ..
                } => (),
                MirOp::Load {
                    src: MirAddr::Direct(cell),
                    width: MirWidth::Byte,
                    ..
                } if map.address(r.id, cell)? < 0x100 || map.ordinary(r.id, cell) => (),
                MirOp::Compare {
                    dst: crate::mir6502::ir::MirCondDest::Flags,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(_) | MirValue::ConstU16(_),
                    width: MirWidth::Byte,
                    signed: false,
                    ..
                } => (),
                MirOp::UpdateMem {
                    mem,
                    op: MirUpdateOp::Inc,
                    width: MirWidth::Byte,
                } if map.address(r.id, mem)? != address
                    && (map.address(r.id, mem)? < 0x100 || map.ordinary(r.id, mem)) =>
                {
                    ()
                }
                MirOp::Store {
                    dst: MirAddr::Direct(cell),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                } => {
                    let target = map.address(r.id, cell)?;
                    if target != address {
                        if !(target < 0x100 || map.ordinary(r.id, cell)) {
                            return None;
                        }
                        continue;
                    }
                    let MirOp::LoadImm {
                        dst: MirDef::Reg(MirReg::A),
                        value,
                        width: MirWidth::Byte,
                    } = block.ops.get(n.checked_sub(1)?)?
                    else {
                        return None;
                    };
                    let page = u16::from(u8::try_from(*value).ok()?) << 8;
                    if *cell != high
                        || address.wrapping_sub(page) < 511
                        || !map.retention_ram_range(page, u32::from(page) + 511)
                    {
                        return None;
                    }
                    continue 'path;
                }
                _ => return None,
            }
        }
        // Never infer an incoming parameter value from a caller inventory.
        if cfg.entry() == Some(id) || cfg.predecessors(id).is_empty() {
            return None;
        }
        for &pred in cfg.predecessors(id) {
            let from = &r.blocks[cfg.block_index(pred)?];
            match &from.terminator {
                MirTerminator::Jump(edge) if edge.args.is_empty() => (),
                MirTerminator::Branch {
                    cond:
                        MirCond::FlagTest(_) | MirCond::AnyFlagTest(_) | MirCond::FusedCompare { .. },
                    then_edge,
                    else_edge,
                } if then_edge.args.is_empty() && else_edge.args.is_empty() => (),
                _ => return None,
            }
            pending.push((pred, from.ops.len()));
        }
    }
    Some(())
}

/// A missing binding or stale ID cannot authorize a different bus sequence.
/// A known physical origin retains its page obligation in both layouts.
pub(super) fn native_base(r: &MirRoutine, low: &MirMem, map: &MirPhysicalMemory) -> Option<bool> {
    let base = match *low {
        MirMem::Param { id, offset: 0 } => MirStorageBase::Param(id),
        MirMem::Local { id, offset: 0 } => MirStorageBase::Local(id),
        _ => return None,
    };
    let cell = r
        .frame
        .params
        .iter()
        .chain(&r.frame.locals)
        .find(|s| s.base == base)?;
    let fact = r
        .frame
        .indexed_bases
        .iter()
        .find(|f| f.owner == r.id && f.storage == cell.id && f.base == cell.base)?;
    if !fact
        .pages
        .iter()
        .all(|&a| map.retention_ram_range(a, u32::from(a) + 511))
    {
        return None;
    }
    Some(!fact.exposed)
}

fn copy_plan(
    r: &MirRoutine,
    b: &MirBlock,
    i: usize,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
    policy: Option<(&crate::mir6502::late_cleanup::MaskedReads<'_>, bool)>,
) -> Option<IndexedStorePlan> {
    let m = capture(r, b, i, c, map)?;
    let resident = |low: &MirMem| {
        let pair = direct::owned_pair(r, map, low, &offset_mem(low, 1))?;
        let ix = map.address(r.id, m.index)?;
        (ix.wrapping_sub(u16::from(pair.0)) >= 2
            && (pair.0..=pair.0 + 1).all(|x| {
                !(DEST_POINTER_SCRATCH_LO..=POINTER_SCRATCH_HI).contains(&x)
                    && map.execution_disjoint(u16::from(x))
            }))
        .then_some(pair)
    };
    let source = resident(m.source)?;
    let mut replacement = vec![MirOp::Move {
        dst: MirDef::Reg(MirReg::Y),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }];
    let destination = if let Some(pair) = resident(m.destination) {
        if m.source != m.destination && source.0.abs_diff(pair.0) < 2 {
            return None;
        }
        pair
    } else {
        // Keep both loads in the original window, before the source read.
        // Scratch will hold the base instead of the full effective address.
        let low = map.address(r.id, m.destination)?;
        for lane in 0..2 {
            let cell = offset_mem(m.destination, lane);
            let address = low.checked_add(lane)?;
            if !map.ordinary(r.id, &cell)
                || !map.execution_disjoint(address)
                || map.address(r.id, &cell)? != address
                || map.address(r.id, m.index)? == address
            {
                return None;
            }
            replacement.push(MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(cell),
                width: MirWidth::Byte,
            });
            replacement.push(MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    DEST_POINTER_SCRATCH_LO + lane as u8,
                ))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            });
        }
        MirFixedZpSlot(DEST_POINTER_SCRATCH_LO)
    };
    let mut native = false;
    if let Some((reads, private)) = policy {
        let dest_unexposed = native_base(r, m.destination, map)?;
        let src_unexposed = native_base(r, m.source, map)?;
        if destination.0 == DEST_POINTER_SCRATCH_LO {
            // The mixed path still changes the contents of the destination pair.
            if !private {
                return None;
            }
        } else {
            if !reads.can_remove_copy_setup(r.id, b.id, i, &b.ops[i..i + LENGTH]) {
                return None;
            }
            // The exact window contains no calls or writes between destination
            // capture and the ordinary source read except the removed scratch
            // setups. Both bases are disjoint from scratch and the index.
            // STA fetches the same destination, and re-fetches it next time.
            native = dest_unexposed && src_unexposed;
        }
    }
    if !native {
        safe_page(r, c.cfg(), b, i, offset_mem(m.destination, 1), map)?;
        safe_page(r, c.cfg(), b, i, offset_mem(m.source, 1), map)?;
    }
    let end = c.point(MirSite::Op {
        block: b.id,
        op_index: i + LENGTH - 1,
    });
    for pair in [DEFAULT_POINTER_PAIR, DEST_POINTER_PAIR] {
        if !matches!(c.pointer_pair_dead_after(pair, end), MirProof::Proven(())) {
            return None;
        }
    }
    let mut exit = MirExitStateChange::default();
    exit.flags = MirFlagSet::all();
    exit.registers.y = true;
    replacement.extend([
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::FixedIndirectIndexedY { zp: source },
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { zp: destination },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ]);
    if !matches!(
        c.exit_state_change_is_unobservable(&exit, end),
        MirProof::Proven(())
    ) {
        // Original final LDY #0 supplies both Y and N/Z. C and V from
        // the removed 16-bit addition still have to be dead.
        exit.registers.y = false;
        exit.flags.n = false;
        exit.flags.z = false;
        if !matches!(
            c.exit_state_change_is_unobservable(&exit, end),
            MirProof::Proven(())
        ) {
            return None;
        }
        replacement.push(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::Y),
            value: 0,
            width: MirWidth::Byte,
        });
    }
    Some(IndexedStorePlan {
        owner: r.id,
        generation: c.generation(),
        block: b.id,
        index: i,
        original: b.ops[i..i + LENGTH].to_vec(),
        replacement,
    })
}

pub(super) fn plan(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
    policy: Option<(&crate::mir6502::late_cleanup::MaskedReads<'_>, bool)>,
) -> Option<IndexedStorePlan> {
    for b in &r.blocks {
        for (i, _) in b.ops.windows(LENGTH).enumerate() {
            if let Some(plan) = copy_plan(r, b, i, c, map, policy) {
                return Some(plan);
            }
        }
    }
    None
}

// When full addresses must stay, both indirect consumers still request
// Y = 0. Keep the load's implicit LDY and the exact pair and bus accesses.
// Only N/Z from the store's redundant LDY can differ.
pub(super) fn reuse_zero(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
) -> Option<IndexedStorePlan> {
    let zn = MirFlagSet {
        n: true,
        z: true,
        ..MirFlagSet::default()
    };
    for b in &r.blocks {
        for (i, ops) in b.ops.windows(LENGTH).enumerate() {
            if capture(r, b, i, c, map).is_none() {
                continue;
            }
            let end = c.point(MirSite::Op {
                block: b.id,
                op_index: i + LENGTH - 1,
            });
            if !matches!(c.flags_dead_after(zn, end), MirProof::Proven(())) {
                continue;
            }
            let mut replacement = ops.to_vec();
            replacement[LENGTH - 1] = MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY {
                    zp: MirFixedZpSlot(DEST_POINTER_SCRATCH_LO),
                },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            };
            return Some(IndexedStorePlan {
                owner: r.id,
                generation: c.generation(),
                block: b.id,
                index: i,
                original: ops.to_vec(),
                replacement,
            });
        }
    }
    None
}
