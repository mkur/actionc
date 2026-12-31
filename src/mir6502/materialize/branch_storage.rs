//! Storage needed by the last compare and its branch in the scheduled body.
//! The selector still owns the rewrite after structural cleanup.
use super::*;
use crate::mir6502::{
    analysis::{effects::MirHomeByte, sites::MirSite, use_def::MirTempUseDefIndex},
    ir::{MirBlock, MirRoutine},
};

fn candidate(block: &MirBlock) -> Option<MirTempId> {
    let MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(temp))),
        ..
    } = &block.terminator
    else {
        return None;
    };
    let op @ MirOp::Compare {
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(_) | MirValue::PointerCell(_),
        ..
    } = block.ops.last()?
    else {
        return None;
    };
    temps::compare_temp_branch_plan(op, *temp)?;
    Some(*temp)
}

/// Sites are valid only until the first edit to this routine.
pub(in crate::mir6502) fn eligible(r: &MirRoutine, enabled: bool) -> BTreeSet<MirSite> {
    if !enabled {
        return BTreeSet::new();
    }
    let index = std::cell::LazyCell::new(|| {
        // A logical branch use projects onto the same spill as a load would.
        // Look only at explicit physical reads (including address operands).
        let mut reads = BTreeSet::new();
        let uses = MirTempUseDefIndex::observing_homes(r, |homes| {
            for home in &homes.reads {
                if let MirHomeByte::Spill { id, .. } = home {
                    reads.insert(*id);
                }
            }
        });
        (uses, reads)
    });
    r.blocks
        .iter()
        .filter_map(|b| {
            let temp = candidate(b)?;
            let spill = MirSpillId(temp.0.checked_mul(2)?);
            if !r.frame.spills.contains(&spill) {
                return None;
            }
            let site = MirSite::Op {
                block: b.id,
                op_index: b.ops.len() - 1,
            };
            let (uses, reads) = &*index;
            if reads.contains(&spill)
                || !uses.definitions_of_temp(temp).map(|d| d.site).eq([site])
                || !uses
                    .uses_of_temp(temp)
                    .iter()
                    .map(|u| u.site)
                    .eq([MirSite::Terminator { block: b.id }])
            {
                return None;
            }
            Some(site)
        })
        .collect()
}
