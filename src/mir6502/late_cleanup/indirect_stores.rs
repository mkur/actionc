//! Keep a captured base in compiler scratch and use Y for a byte displacement.
use super::*;
use crate::mir6502::analysis::{
    sites::{MirProgramPoint, MirRoutineGeneration, MirSite},
    storage_ownership::{DEST_POINTER_SCRATCH_LO, POINTER_SCRATCH_LO},
};
use MirReg::{A, Y};
use MirWidth::Byte;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Scalar {
        cell: MirMem,
        mask: Option<u8>,
    },
    Indexed {
        index: MirMem,
        steps: i8,
        table: MirMem,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Window {
    owner: RoutineId,
    capture: usize,
    advance: usize,
    store: MirProgramPoint,
    lo: MirFixedZpSlot,
    base: MirMem,
    index: MirMem,
    source: Source,
}

fn direct(op: &MirOp, reg: MirReg) -> Option<&MirMem> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(r),
            src: MirAddr::Direct(m),
            width: Byte,
        } if *r == reg => Some(m),
        _ => None,
    }
}

fn lane(m: &MirMem, offset: u16) -> Option<MirMem> {
    Some(match *m {
        MirMem::Param { id, offset: 0 } => MirMem::Param { id, offset },
        MirMem::Local { id, offset: 0 } => MirMem::Local { id, offset },
        MirMem::Global { id, offset: 0 } => MirMem::Global { id, offset },
        _ => return None,
    })
}

fn capture_store(slot: u8) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
        src: MirValue::Def(MirDef::Reg(A)),
        width: Byte,
    }
}

// Require adjacent operations. A block edge can enter before the capture only.
fn window(
    owner: RoutineId,
    b: &MirBlock,
    i: usize,
    generation: MirRoutineGeneration,
) -> Option<Window> {
    let ops = &b.ops;
    let MirOp::AdvanceAddress {
        consumer,
        index: MirValue::Def(MirDef::Reg(A)),
        scale: 1,
    } = ops.get(i)?
    else {
        return None;
    };
    let MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }) = consumer else {
        return None;
    };
    if !matches!(lo.0, DEST_POINTER_SCRATCH_LO | POINTER_SCRATCH_LO) {
        return None;
    }
    let capture = i.checked_sub(5)?;
    let base = direct(&ops[capture], A)?;
    if ops[capture + 1] != capture_store(lo.0)
        || direct(&ops[capture + 2], A)? != &lane(base, 1)?
        || ops[capture + 3] != capture_store(lo.0 + 1)
    {
        return None;
    }
    let index = lane(direct(&ops[i - 1], A)?, 0)?;
    let mut end = i + 2;
    let source = if let Some(cell) = direct(ops.get(i + 1)?, A) {
        let mask = if let MirOp::Binary {
            op: MirBinaryOp::And,
            dst: MirDef::Reg(A),
            left: MirValue::Def(MirDef::Reg(A)),
            right: MirValue::ConstU8(mask),
            width: Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        } = ops.get(end)?
        {
            end += 1;
            Some(*mask)
        } else {
            None
        };
        Source::Scalar {
            cell: lane(cell, 0)?,
            mask,
        }
    } else {
        let index = lane(direct(ops.get(i + 1)?, Y)?, 0)?;
        let mut steps = 0i8;
        while let MirOp::UpdateReg { op, reg: Y } = ops.get(end)? {
            let delta = match op {
                MirUpdateOp::Inc => 1,
                MirUpdateOp::Dec => -1,
                _ => return None,
            };
            if steps.abs() == 3 || steps * delta < 0 {
                return None;
            }
            steps += delta;
            end += 1;
        }
        let MirOp::Load {
            dst: MirDef::Reg(A),
            src: MirAddr::AbsoluteIndexedY { base: table },
            width: Byte,
        } = ops.get(end)?
        else {
            return None;
        };
        end += 1;
        Source::Indexed {
            index,
            steps,
            table: table.clone(),
        }
    };
    if !matches!(ops.get(end)?,MirOp::StoreIndirect{consumer:c,src:MirValue::Def(MirDef::Reg(A)),offset:0} if consumer==c)
    {
        return None;
    }
    Some(Window {
        owner,
        capture,
        advance: i,
        store: MirProgramPoint {
            generation,
            site: MirSite::Op {
                block: b.id,
                op_index: end,
            },
        },
        lo: *lo,
        base: base.clone(),
        index,
        source,
    })
}

#[cfg(test)]
mod tests;

fn binding<'a>(r: &'a MirRoutine, b: &MirBlock, w: &Window) -> Option<&'a MirIndirectByteStore> {
    if r.id != w.owner
        || w.store.site.block() != b.id
        || b.ops
            .iter()
            .filter(|op| matches!(op, MirOp::StoreIndirect { .. }))
            .count()
            != 1
    {
        return None;
    }
    let mut facts = r
        .frame
        .indirect_byte_stores
        .iter()
        .filter(|f| f.owner == r.id && f.block == b.id);
    let fact = facts.next()?;
    (facts.next().is_none() && w.base == fact.base && w.index == fact.index).then_some(fact)
}
