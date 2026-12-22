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
