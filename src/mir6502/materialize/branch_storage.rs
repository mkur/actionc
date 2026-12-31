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
pub(in crate::mir6502) struct Plan {
    pub flags: BTreeSet<MirSite>,
    pub remaining_spills: usize,
}

pub(in crate::mir6502) fn plan(r: &MirRoutine, enabled: bool) -> Plan {
    let mut plan = Plan {
        flags: BTreeSet::new(),
        remaining_spills: r.frame.spills.len(),
    };
    if !enabled || r.frame.spills.is_empty() {
        return plan;
    }
    let index = std::cell::LazyCell::new(|| {
        // Logical results also project onto spills. Only physical accesses
        // (including address operands) can have a separate claim on the slot.
        let mut reads = BTreeSet::new();
        let mut writes = BTreeSet::new();
        let mut slots = BTreeSet::new();
        for &id in &r.frame.spills {
            if !slots.insert(id) {
                writes.insert(id); // Ambiguous frame entry. Keep both reservations.
            }
        }
        let uses = MirTempUseDefIndex::observing_homes(r, |homes| {
            for home in &homes.reads {
                if let MirHomeByte::Spill { id, .. } = home {
                    reads.insert(*id);
                }
            }
            for home in &homes.writes {
                if let MirHomeByte::Spill { id, .. } = home {
                    writes.insert(*id);
                }
            }
        });
        (uses, slots, reads, writes)
    });
    for b in &r.blocks {
        let Some(temp) = candidate(b) else { continue };
        let Some(id) = temp.0.checked_mul(2) else {
            continue;
        };
        let spill = MirSpillId(id);
        let site = MirSite::Op {
            block: b.id,
            op_index: b.ops.len() - 1,
        };
        let (uses, slots, reads, writes) = &*index;
        if !slots.contains(&spill)
            || reads.contains(&spill)
            || !uses.definitions_of_temp(temp).map(|d| d.site).eq([site])
            || !uses
                .uses_of_temp(temp)
                .iter()
                .map(|u| u.site)
                .eq([MirSite::Terminator { block: b.id }])
        {
            continue;
        }
        plan.flags.insert(site);
        // The unique definition and checked temp-to-spill mapping make this
        // a distinct slot. Another store can still need it after fusion.
        if !writes.contains(&spill) {
            plan.remaining_spills -= 1;
        }
    }
    plan
}

#[cfg(test)]
pub(in crate::mir6502) fn select_reference(r: &mut MirRoutine, enabled: bool) {
    let sites = plan(r, enabled).flags;
    let cfg = Mir6502Config::optimized();
    for b in &mut r.blocks {
        if let Some(op_index) = b.ops.len().checked_sub(1)
            && sites.contains(&MirSite::Op {
                block: b.id,
                op_index,
            })
        {
            b.terminator = materialize_terminator(b.id, &b.terminator, &b.ops, &cfg);
            materialize_fused_compare_dest(b.id, &b.terminator, &mut b.ops);
            assert!(matches!(
                b.ops[op_index],
                MirOp::Compare {
                    dst: MirCondDest::Flags,
                    ..
                }
            ));
        }
    }
}
