use super::*;
use crate::mir6502::analysis::{
    cfg::MirCfg,
    effects::{MirHomeByte, MirOpKind},
    record_bases::retention::CallWrites,
    sites::MirSite,
    storage_ownership::{POINTER_SCRATCH_HI, POINTER_SCRATCH_LO},
};

impl MaskedReads<'_> {
    /// Can an invocation observe another invocation's ordinary pointer?
    /// This does not authorize removal of any store. The owner must also
    /// prove exactly which address operands consume each definition.
    pub(in crate::mir6502) fn pointer_readers_are_local(&self, calls: &CallWrites) -> bool {
        // Source storage overlap is always a veto here. There is no need
        // to certify any parameter or local as private to an invocation.
        let abi = InvocationHomes::abi_lanes(self.source);
        let mut readers = BTreeMap::<RoutineId, BTreeSet<(MirSite, MirFixedZpSlot)>>::new();
        for lane in [POINTER_SCRATCH_LO, POINTER_SCRATCH_HI] {
            let addr = u16::from(lane);
            let slot = MirFixedZpSlot(lane);
            if abi.contains(&slot)
                || !self.memory.execution_disjoint(addr)
                || !self.memory.source_storage_disjoint(addr)
                || self.unclassified_read(addr)
            {
                return false;
            }
            for read in &self.reads.sites {
                if read
                    .address
                    .is_some_and(|a| addr.wrapping_sub(a) >= read.bytes)
                {
                    continue;
                }
                let Some(site @ MirSite::Op { .. }) = read.site() else {
                    return false;
                };
                if read.bytes != 1
                    || read.address != Some(addr)
                    || read.mem != Some(MirMem::FixedZeroPage(slot))
                {
                    return false;
                }
                readers.entry(read.owner).or_default().insert((site, slot));
            }
        }
        readers.into_iter().all(|(id, sites)| {
            self.source
                .routines
                .iter()
                .find(|r| r.id == id)
                .is_some_and(|r| supplied_locally(r, sites, calls, self.memory))
        })
    }
}

/// A read needs an explicit definition on every path since entry or the
/// last barrier. Walk each requested block input once per lane. A cycle
/// cannot manufacture a definition because the entry path is also visited.
fn supplied_locally(
    r: &MirRoutine,
    sites: BTreeSet<(MirSite, MirFixedZpSlot)>,
    calls: &CallWrites,
    map: &MirPhysicalMemory,
) -> bool {
    let Ok(cfg) = MirCfg::from_routine(r) else {
        return false;
    };
    let mut pending = Vec::new();
    for (site, slot) in sites {
        let MirSite::Op { block, op_index } = site else {
            return false;
        };
        let Some(index) = cfg.block_index(block) else {
            return false;
        };
        let Some(op) = r.blocks[index].ops.get(op_index) else {
            return false;
        };
        let effects = classify_op(op);
        let home = MirHomeByte::FixedZeroPage(slot);
        if !cfg.reachable().contains(&block)
            || !r.frame.fixed_zero_page.contains(&slot)
            || !(effects.addresses.pair_reads.contains(&home)
                || effects.homes.reads.contains(&home))
        {
            return false;
        }
        pending.push((block, op_index, slot));
    }
    let mut visited = BTreeSet::new();
    'path: while let Some((id, end, slot)) = pending.pop() {
        let home = MirHomeByte::FixedZeroPage(slot);
        let block = &r.blocks[cfg.block_index(id).unwrap()];
        for op in block.ops[..end].iter().rev() {
            let effects = classify_op(op);
            // Some readers retain a pair across a proven non-writing
            // call. Use the same physical summary (including argument
            // writes) as retention, never just the call annotation.
            if let MirOp::Call { .. } = op
                && calls
                    .for_call(op, r.id, map)
                    .is_some_and(|writes| !writes.contains(&u16::from(slot.0)))
            {
                continue;
            }
            if matches!(
                effects.kind,
                MirOpKind::Call
                    | MirOpKind::RuntimeHelper
                    | MirOpKind::Barrier
                    | MirOpKind::MachineBlock
            ) {
                return false;
            }
            if effects.homes.definite_writes.contains(&home)
                || effects.addresses.pair_writes.contains(&home)
            {
                continue 'path;
            }
            if effects.homes.writes.contains(&home) || effects.homes.unknown_writes {
                return false;
            }
        }
        if Some(id) == cfg.entry() || cfg.predecessors(id).is_empty() {
            return false;
        }
        if visited.insert((id, slot)) {
            for &pred in cfg.predecessors(id) {
                let b = &r.blocks[cfg.block_index(pred).unwrap()];
                if !matches!(
                    b.terminator,
                    MirTerminator::Branch { .. } | MirTerminator::Jump(_)
                ) {
                    return false;
                }
                pending.push((pred, b.ops.len(), slot));
            }
        }
    }
    true
}
