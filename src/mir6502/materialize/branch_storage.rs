//! Frame storage and potential block-local scratch in the scheduled body.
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

#[derive(Clone, Copy)]
pub(in crate::mir6502) struct SpillBudget {
    pub frame: usize,
    pub local: usize,
}

impl SpillBudget {
    pub(in crate::mir6502) fn full(r: &MirRoutine) -> Self {
        let frame = r.frame.spills.len();
        Self {
            frame,
            local: frame,
        }
    }
}

/// Sites are valid only until the first edit to this routine.
pub(in crate::mir6502) struct Plan {
    pub flags: BTreeSet<MirSite>,
    pub spills: SpillBudget,
}

#[derive(Default)]
struct Slot {
    read: bool,
    written: bool,
    defined: bool,
    duplicate: bool,
    first_block: Option<MirBlockId>,
    crosses_blocks: bool,
}

impl Slot {
    fn access(&mut self, site: MirSite) {
        let block = site.block();
        self.crosses_blocks |= *self.first_block.get_or_insert(block) != block;
    }
}

pub(in crate::mir6502) fn plan(r: &MirRoutine, enabled: bool) -> Plan {
    let mut plan = Plan {
        flags: BTreeSet::new(),
        spills: SpillBudget::full(r),
    };
    if !enabled
        || r.frame.spills.is_empty()
        || (r.blocks.len() <= 1 && !r.blocks.iter().any(|b| candidate(b).is_some()))
    {
        return plan;
    }
    let mut slots = BTreeMap::<MirSpillId, Slot>::new();
    for &id in &r.frame.spills {
        slots
            .entry(id)
            .and_modify(|s| s.duplicate = true)
            .or_default();
    }
    // Logical results also project onto spills. Only physical accesses can
    // have a separate claim on the slot. Possible writes block elimination
    // but do not establish a definition for a cross-block value.
    let uses = MirTempUseDefIndex::observing_homes(r, |site, homes| {
        for home in &homes.reads {
            if let MirHomeByte::Spill { id, .. } = home
                && let Some(slot) = slots.get_mut(id)
            {
                slot.read = true;
                slot.access(site);
            }
        }
        for home in &homes.writes {
            if let MirHomeByte::Spill { id, .. } = home
                && let Some(slot) = slots.get_mut(id)
            {
                slot.written = true;
                if homes.definite_writes.contains(home) {
                    slot.defined = true;
                    slot.access(site);
                }
            }
        }
    });
    // The local allocator requires a single block. Leave these cells in
    // the frame for ordinary storage or separate cross-block placement.
    plan.spills.local -= slots
        .values()
        .filter(|s| !s.duplicate && s.read && s.defined && s.crosses_blocks)
        .count();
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
        let Some(slot) = slots.get(&spill) else {
            continue;
        };
        if slot.read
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
        if !slot.written && !slot.duplicate {
            plan.spills.frame -= 1;
            plan.spills.local -= 1;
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
