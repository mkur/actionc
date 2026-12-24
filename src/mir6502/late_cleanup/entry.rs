//! Canonical incoming registers and their saved bytes at a concrete use.
use super::*;
use crate::mir6502::{
    abi,
    analysis::{
        cfg::MirCfg,
        machine_values::{MirMachineMemoryMap, MirMachineValue, MirMachineValueAvailability},
        param_availability::{MirParamHomeByte, MirParamRegisterAvailability},
        sites::MirSite,
        storage_ownership::ObjectAddressControl,
    },
};

#[derive(Debug, Clone)]
pub(super) struct Capture {
    pub(super) index: usize,
    pub(super) reg: MirReg,
    pub(super) mem: MirMem,
    pub(super) slot: MirFixedZpSlot,
}

// Direct capture expands the fourth byte's memory-to-memory copy through A.
pub(super) fn prologue(
    r: &MirRoutine,
    addresses: &ObjectAddressControl<'_>,
) -> Option<(usize, Vec<Capture>)> {
    let mut ops = r.blocks.first()?.ops.iter().enumerate();
    let mut captures = vec![];
    let mut count = 0;
    for op in abi::direct_param_capture(r) {
        let MirOp::Store {
            dst: MirAddr::Direct(ref mem),
            ref src,
            ..
        } = op
        else {
            return None;
        };
        if !addresses.compiler_controls_address(r.id, mem) {
            return None;
        }
        let (index, actual) = ops.next()?;
        count += 1;
        if let MirValue::PointerCell(src) = src {
            if actual
                != &(MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(src.clone()),
                    width: MirWidth::Byte,
                })
                || ops.next()?.1
                    != &(MirOp::Store {
                        dst: MirAddr::Direct(mem.clone()),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    })
            {
                return None;
            }
            count += 1;
        } else if actual != &op {
            return None;
        } else if let MirValue::Def(MirDef::Reg(reg)) = src
            && let Some(MirParamLane::ZeroPage(slot)) = r.frame.object_lane(mem, 0)
        {
            captures.push(Capture {
                index,
                reg: *reg,
                mem: mem.clone(),
                slot,
            });
        }
    }
    Some((count, captures))
}

pub(super) struct RegisterFacts<'a> {
    owner: RoutineId,
    memory: &'a MirPhysicalMemory,
    params: MirParamRegisterAvailability,
    values: MirMachineValueAvailability,
}

impl<'a> RegisterFacts<'a> {
    pub(super) fn new(r: &MirRoutine, cfg: &MirCfg, memory: &'a MirPhysicalMemory) -> Self {
        let params = MirParamRegisterAvailability::analyze(r, cfg);
        let map = MirMachineMemoryMap::from_routine(r, |m| memory.address(r.id, m));
        // The consumers stop before the first call.
        let values = MirMachineValueAvailability::analyze_with_known_callees_and_memory_map(
            r,
            cfg,
            &MirKnownCalleeSummaries::default(),
            &map,
        );
        Self {
            owner: r.id,
            memory,
            params,
            values,
        }
    }

    pub(super) fn available(&self, c: &Capture, site: MirSite) -> bool {
        let address = u16::from(c.slot.0);
        self.memory.address(self.owner, &c.mem) == Some(address)
            && self.memory.execution_disjoint(address)
            && MirParamHomeByte::from_mem(&c.mem)
                .is_some_and(|home| self.params.register_at(home, site) == Ok(Some(c.reg)))
            && matches!(self.values.register_at(site,c.reg), Ok(Some(MirMachineValue::DirectMem(ref mem))) if mem==&c.mem)
    }
}

// Edits use indices only within a single immutable input. Repeat discovery
// against the final placement, including the target bodies, on replay.
pub(super) type Edits = BTreeMap<(RoutineId, MirBlockId), BTreeSet<usize>>;

pub(super) fn erase(p: &mut MirProgram, edits: &Edits) {
    for r in &mut p.routines {
        for b in &mut r.blocks {
            let Some(indices) = edits.get(&(r.id, b.id)) else {
                continue;
            };
            erase_block(b, indices);
        }
    }
}

pub(super) fn erase_block(b: &mut MirBlock, indices: &BTreeSet<usize>) {
    if let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        ..
    } = &mut b.terminator
    {
        producer.op_index -= indices.range(..producer.op_index).count();
    }
    for &i in indices.iter().rev() {
        b.ops.remove(i);
    }
}

// Keep the address reserved. Only a store with a proved forwarded consumer
// is eligible. All other reads (including surviving reloads) are observers.
pub(super) type Stores = BTreeMap<u8, Vec<(RoutineId, MirBlockId, usize)>>;

pub(super) struct CaptureProof {
    pub(super) event: &'static str,
    pub(super) overwritten: fn(&row_reads::RowReads<'_>, RoutineId, u8) -> Result<(), &'static str>,
}

impl CaptureProof {
    pub(super) fn check_stores(
        &self,
        p: &MirProgram,
        stores: &Stores,
        memory: &MirPhysicalMemory,
        trace: &Trace,
    ) -> BTreeSet<(RoutineId, u8)> {
        let aliases = scratch_read_aliases(p, memory, trace);
        let rows = row_reads::RowReads::new(p, memory, &aliases);
        let mut blocked = BTreeSet::new();
        for (&byte, sites) in stores {
            let owners = sites.iter().map(|(owner, _, _)| *owner).collect();
            let decision = crate::mir6502::sargs::unobserved_capture(&rows, byte, owners);
            let private = decision.is_err() && crate::mir6502::sargs::private_capture(&rows, byte);
            for &(owner, _, _) in sites {
                let local = match decision {
                    Ok(()) => Ok(()),
                    Err(_) if !private => Err("private-home"),
                    Err(_) => (self.overwritten)(&rows, owner, byte),
                };
                let outcome = match (decision, local) {
                    (Ok(()), _) => "unobserved",
                    (Err(_), Ok(())) => "overwritten",
                    (Err(reason), Err(_)) => {
                        blocked.insert((owner, byte));
                        reason
                    }
                };
                trace.event(self.event, || {
                    serde_json::json!({
                        "byte": byte, "owner": owner.0, "outcome": outcome,
                        "global_refusal": decision.err(), "local_refusal": local.err(),
                        "private": decision.is_ok() || private, "unexposed": rows.unexposed(byte.into())
                    })
                });
            }
        }
        blocked
    }

    fn remove_stores(p: &mut MirProgram, stores: &Stores) {
        let mut edits = Edits::new();
        for &(id, b, i) in stores.values().flatten() {
            edits.entry((id, b)).or_default().insert(i);
        }
        erase(p, &edits);
    }

    pub(super) fn prune_captures(
        &self,
        program: &mut MirProgram,
        mut stores: Stores,
        memory: &MirPhysicalMemory,
        trace: &Trace,
    ) -> Stores {
        if stores.is_empty() {
            return Stores::new();
        }
        // The edits so far preserve register capture indices. Rebuild the
        // exact subset once if a store was refused.
        let mut candidate = program.clone();
        Self::remove_stores(&mut candidate, &stores);
        let blocked = self.check_stores(&candidate, &stores, memory, trace);
        if !blocked.is_empty() {
            stores.retain(|byte, sites| {
                sites.retain(|(owner, _, _)| !blocked.contains(&(*owner, *byte)));
                !sites.is_empty()
            });
            if stores.is_empty() {
                return Stores::new();
            }
            candidate.clone_from(program);
            Self::remove_stores(&mut candidate, &stores);
            if !self
                .check_stores(&candidate, &stores, memory, trace)
                .is_empty()
            {
                return Stores::new();
            }
        }
        *program = candidate;
        stores
    }
}
pub(super) fn owns_byte(
    r: &MirRoutine,
    mem: &MirMem,
    slot: MirFixedZpSlot,
    records: &[crate::mir6502::analysis::record_bases::SourceStorage],
) -> bool {
    use crate::mir6502::analysis::record_bases::SourceObject;
    let MirMem::Param { id, offset } = *mem else {
        return false;
    };
    let byte = u16::from(slot.0);
    records.iter().any(|o| {
        matches!(o.object, SourceObject::Routine { owner, base: MirStorageBase::Param(param), .. }
                    if owner == r.id && param == id)
            && o.address.checked_add(offset) == Some(byte)
            && o.contains(byte)
    })
}
