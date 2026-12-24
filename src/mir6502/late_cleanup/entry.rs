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
