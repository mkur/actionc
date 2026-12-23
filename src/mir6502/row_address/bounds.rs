//! Finite backward search from a surviving multiply. Check incoming edges,
//! including the loop latch, against the currently placed row byte.
use super::window::{load, ordinary, store};
use super::*;
use crate::mir6502::analysis::{
    cfg::MirCfg, effects::classify_op, known_callees::MirKnownCalleeSummaries,
};
use std::collections::BTreeSet;

pub(super) fn imm(dst: MirDef, n: u8) -> MirOp {
    MirOp::LoadImm {
        dst,
        value: n.into(),
        width: BYTE,
    }
}
pub(super) fn transfer(dst: MirDef, src: MirDef) -> MirOp {
    MirOp::Move {
        dst,
        src: MirValue::Def(src),
        width: BYTE,
    }
}
pub(super) fn binary(op: MirBinaryOp, k: u8) -> MirOp {
    MirOp::Binary {
        op,
        dst: A,
        left: MirValue::Def(A),
        right: MirValue::ConstU8(k),
        width: BYTE,
        carry_in: match op {
            MirBinaryOp::Add => Some(MirCarryIn::Clear),
            MirBinaryOp::Sub => Some(MirCarryIn::Set),
            _ => None,
        },
        carry_out: MirCarryOut::Ignore,
    }
}

fn prior<'a>(cfg: &MirCfg, r: &'a MirRoutine, id: MirBlockId) -> Option<&'a MirBlock> {
    let set = cfg.predecessors(id);
    if cfg.entry() == Some(id) || set.len() != 1 {
        return None;
    }
    r.blocks.get(cfg.block_index(*set.first()?)?)
}
fn branch(b: &MirBlock, test: MirFlagTest) -> Option<(MirBlockId, MirBlockId)> {
    let MirTerminator::Branch {
        cond: MirCond::FlagTest(t),
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    (*t == test && then_edge.target != else_edge.target)
        .then_some((then_edge.target, else_edge.target))
}

// Accept the complete signed compare diamond only. Both inputs to the
// subtract are still the captured parameter. The initial sign check
// excludes negative words even when their low byte looks like a valid row.
fn signed(
    r: &MirRoutine,
    cfg: &MirCfg,
    use_block: &MirBlock,
    row: &MirMem,
    map: &MirPhysicalMemory,
) -> Option<u8> {
    let MirMem::Param { id, offset: 0 } = *row else {
        return None;
    };
    let high = MirMem::Param { id, offset: 1 };
    if ordinary(r, &high, map)? == ordinary(r, row, map)? {
        return None;
    }
    let join = prior(cfg, r, use_block.id)?;
    if !join.ops.is_empty()
        || branch(join, MirFlagTest::NSet)?.0 != use_block.id
        || cfg.entry() == Some(join.id)
        || cfg.predecessors(join.id).len() != 2
    {
        return None;
    }
    let cmp = cfg
        .predecessors(join.id)
        .iter()
        .filter_map(|&id| r.blocks.get(cfg.block_index(id)?))
        .find(|b| branch(b, MirFlagTest::VSet).is_some())?;
    let (correct, unchanged) = branch(cmp, MirFlagTest::VSet)?;
    let flip = r.blocks.get(cfg.block_index(correct)?)?;
    if unchanged != join.id
        || prior(cfg, r, flip.id)?.id != cmp.id
        || !matches!(&flip.terminator,MirTerminator::Jump(e) if e.target==join.id)
        || flip.ops != [binary(MirBinaryOp::Xor, 128)]
    {
        return None;
    }
    let entry = prior(cfg, r, cmp.id)?;
    if cfg.entry() != Some(entry.id)
        || branch(entry, MirFlagTest::NSet)?.1 != cmp.id
        || entry.ops != [store(&high, X), store(row, A), transfer(A, X)]
    {
        return None;
    }
    let MirOp::Binary {
        right: MirValue::ConstU8(limit),
        ..
    } = *cmp.ops.get(1)?
    else {
        return None;
    };
    let mut lo = binary(MirBinaryOp::Sub, limit);
    let mut hi = binary(MirBinaryOp::Sub, 0);
    if let MirOp::Binary { carry_out, .. } = &mut lo {
        *carry_out = MirCarryOut::Produce;
    }
    if let MirOp::Binary { carry_in, .. } = &mut hi {
        *carry_in = Some(MirCarryIn::FromPrevious);
    }
    (cmp.ops == [load(A, row), lo, transfer(A, X), hi]).then_some(limit.checked_sub(1)?)
}

fn row_in_a(
    r: &MirRoutine,
    cfg: &MirCfg,
    b: &MirBlock,
    head: &[MirOp],
    row: &MirMem,
) -> Option<u8> {
    let head = if head.is_empty() {
        let pred = prior(cfg, r, b.id)?;
        let (MirOp::Compare { .. }, head) = pred.ops.split_last()? else {
            return None;
        };
        head
    } else {
        head
    };
    let (last, before) = head.split_last()?;
    if last == &load(A, row) {
        return Some(0);
    }
    if last != &store(row, A) {
        return None;
    }
    // An unsigned shift followed by an addition which cannot wrap supplies
    // a lower bound for the preceding-row access.
    if let [
        ..,
        shift,
        op @ MirOp::Binary {
            right: MirValue::ConstU8(k),
            ..
        },
    ] = before
        && *shift == binary(MirBinaryOp::Rsh, 1)
        && *op == binary(MirBinaryOp::Add, *k)
        && *k <= 128
    {
        return Some(*k);
    }
    Some(0)
}

fn guard(
    r: &MirRoutine,
    cfg: &MirCfg,
    b: &MirBlock,
    to: MirBlockId,
    row: &MirMem,
) -> Option<(u8, u8)> {
    let MirTerminator::Branch {
        cond,
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    let MirCond::FusedCompare {
        producer,
        flag_test,
    } = cond
    else {
        return None;
    };
    if then_edge.target == else_edge.target
        || producer.block != b.id
        || producer.op_index + 1 != b.ops.len()
        || !matches!((flag_test,to),(MirFlagTest::CClear,id) if id==then_edge.target)
            && !matches!((flag_test,to),(MirFlagTest::CSet,id) if id==else_edge.target)
    {
        return None;
    }
    let (
        MirOp::Compare {
            left: MirValue::Def(A),
            right: MirValue::ConstU8(n),
            width: BYTE,
            signed: false,
            op: MirCompareOp::Lt | MirCompareOp::Ge,
            ..
        },
        head,
    ) = b.ops.split_last()?
    else {
        return None;
    };
    Some((row_in_a(r, cfg, b, head, row)?, n.checked_sub(1)?))
}

fn byte_range(
    r: &MirRoutine,
    cfg: &MirCfg,
    uses: &MirBlock,
    p: &Product,
    addr: u16,
    map: &MirPhysicalMemory,
    calls: &MirKnownCalleeSummaries,
) -> Option<u8> {
    let mut pending = vec![uses.id];
    let mut seen = BTreeSet::new();
    let mut maximum = None;
    while let Some(to) = pending.pop() {
        if !seen.insert(to) {
            continue;
        }
        if cfg.entry() == Some(to) || cfg.predecessors(to).is_empty() {
            return None;
        }
        for &from in cfg.predecessors(to) {
            let b = r.blocks.get(cfg.block_index(from)?)?;
            if let Some((min, max)) = guard(r, cfg, b, to, &p.row)
                && min.checked_add_signed(p.adjustment).is_some()
            {
                let n = max.checked_add_signed(p.adjustment)?;
                maximum = Some(n.max(maximum.unwrap_or(0)));
                continue;
            }
            for op in &b.ops {
                match op {
                    MirOp::Call {
                        target: MirCallTarget::Routine(id),
                        ..
                    } if *id != r.id
                        && !calls
                            .get(*id)?
                            .writes()
                            .may_write_caller_private_byte(addr, calls.fixed_storage()) =>
                    {
                        continue;
                    }
                    MirOp::Call { .. }
                    | MirOp::MachineBlock { .. }
                    | MirOp::Barrier { .. }
                    | MirOp::SArgsCapture { .. } => return None,
                    _ => {}
                }
                let m = classify_op(op).memory;
                if m.indirect_writes
                    || m.opaque
                    || m.direct_writes.iter().any(|d| {
                        map.address(r.id, &d.base)
                            .is_none_or(|a| addr.wrapping_sub(a) < d.bytes)
                    })
                {
                    return None;
                }
                match m.structured_writes {
                    MirMemoryEffect::None => {}
                    MirMemoryEffect::Regions(ranges)
                        if ranges.iter().all(|d| {
                            matches!(
                                d.kind,
                                MirMemoryRegionKind::ZeroPage | MirMemoryRegionKind::AbsoluteRange
                            ) && addr.wrapping_sub(d.offset) >= d.size
                        }) => {}
                    _ => return None,
                }
            }
            pending.push(from);
        }
    }
    maximum
}

#[derive(Clone, Debug)]
pub(super) struct Bounded {
    pub row: MirMem,
    pub adjustment: i8,
    pub stride: u8,
    pub maximum: u8,
    pub start: usize,
}

pub(super) fn prove(
    r: &MirRoutine,
    b: &MirBlock,
    site: &window::Window<'_>,
    cfg: &MirCfg,
    map: &MirPhysicalMemory,
    calls: &MirKnownCalleeSummaries,
) -> Result<Bounded, &'static str> {
    let p = site.read.product.as_ref().ok_or("no-product")?;
    let addr = ordinary(r, &p.row, map).ok_or("row-home")?;
    let (helper, head) = b.ops[..site.start].split_last().ok_or("setup")?;
    // The setup must start at entry. Earlier stores in this block would
    // require a separate transfer proof from the incoming range.
    let maximum = match helper {
        MirOp::RuntimeHelper {
            helper: MirRuntimeHelper::MulByte,
            ..
        } if p.width == BYTE => {
            let mut prefix = vec![load(A, &p.row)];
            if p.adjustment != 0 {
                prefix.push(binary(
                    if p.adjustment == 1 {
                        MirBinaryOp::Add
                    } else {
                        MirBinaryOp::Sub
                    },
                    1,
                ));
            }
            prefix.push(imm(X, p.stride));
            if head != prefix
                && !(p.adjustment != 0
                    && head == &prefix[1..]
                    && prior(cfg, r, b.id)
                        .and_then(|pred| guard(r, cfg, pred, b.id, &p.row))
                        .is_some())
            {
                return Err("byte-setup");
            }
            byte_range(r, cfg, b, p, addr, map, calls).ok_or("byte-range")?
        }
        MirOp::RuntimeHelper {
            helper: MirRuntimeHelper::Mul,
            ..
        } if p.width == MirWidth::Word && p.adjustment == 0 => {
            let zp = |n| MirMem::FixedZeroPage(MirFixedZpSlot(n));
            if head
                != [
                    imm(A, p.stride),
                    store(&zp(0x84), A),
                    imm(A, 0),
                    store(&zp(0x85), A),
                    load(A, &p.row),
                ]
            {
                return Err("word-setup");
            }
            signed(r, cfg, b, &p.row, map).ok_or("signed-range")?
        }
        _ => return Err("product-width"),
    };
    Ok(Bounded {
        row: p.row.clone(),
        stride: p.stride,
        adjustment: p.adjustment,
        maximum,
        start: 0,
    })
}
