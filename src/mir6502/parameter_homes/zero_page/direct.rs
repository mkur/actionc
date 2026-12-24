//! Preserve existing direct register homes while selecting memory homes.
use super::*;
use crate::mir6502::analysis::{
    cfg::MirCfg,
    effects::{MirMemoryEffects, classify_op, classify_terminator},
    param_availability::{MirParamHomeByte, MirParamRegisterAvailability},
    sites::MirSite,
};

pub(super) struct Parameter<'a> {
    pub(super) slot: &'a MirStorageSlot,
    pub(super) binding: MirParamBinding,
    pub(super) offset: u16,
    pub(super) promotable: bool,
}

pub(super) fn parameters<'a>(
    routine: &'a MirRoutine,
    selected: &MirRoutine,
    addresses: &ObjectAddressControl<'_>,
) -> Option<Vec<Parameter<'a>>> {
    if routine.id != selected.id || routine.frame.params.len() != selected.frame.params.len() {
        return None;
    }
    let mut params = Vec::new();
    let mut offset = 0;
    for (slot, previous) in routine.frame.params.iter().zip(&selected.frame.params) {
        let MirStorageBase::Param(id) = slot.base else {
            return None;
        };
        if !matches!(previous.base, MirStorageBase::Param(p) | MirStorageBase::ParamAbiOnly(p) if p == id)
            || slot.id != previous.id
            || slot.abi_byte_width() != previous.abi_byte_width()
        {
            return None;
        }
        let eligible = eligible_parameter(addresses, routine, slot);
        let (home, promotable) = if eligible && absent_parameter(routine, id) {
            (MirParamHome::Absent, false)
        } else if selected.frame.inline_parameter(id) {
            (MirParamHome::Inline, eligible)
        } else {
            let MirArgHome::Reg(reg) = crate::mir6502::abi::action_arg_home(offset, MirWidth::Byte)
            else {
                return None;
            };
            if !eligible
                || slot.scalar_width != Some(MirWidth::Byte)
                || routine.abi != MirRoutineAbi::Action
                || previous.base != MirStorageBase::ParamAbiOnly(id)
            {
                return None;
            }
            (MirParamHome::Registers(vec![reg]), false)
        };
        params.push(Parameter {
            slot,
            binding: MirParamBinding { param: id, home },
            offset,
            promotable,
        });
        offset += slot.abi_byte_width()?;
    }
    register_uses_are_available(routine, &params).then_some(params)
}

fn register_uses_are_available(routine: &MirRoutine, params: &[Parameter<'_>]) -> bool {
    let registers: Vec<_> = params
        .iter()
        .filter_map(|param| match &param.binding.home {
            MirParamHome::Registers(regs) if let [reg] = regs.as_slice() => {
                Some((param.binding.param, *reg))
            }
            _ => None,
        })
        .collect();
    if registers.is_empty() {
        return true;
    }

    let mut trial = routine.clone();
    trial.frame.parameter_homes = Some(params.iter().map(|param| param.binding.clone()).collect());
    let capture = crate::mir6502::abi::direct_param_capture(&trial);
    let Some(entry) = trial.blocks.first_mut() else {
        return false;
    };
    crate::mir6502::rewrite::driver::shift_fused_compare_producer_after_splice(
        entry.id, &mut entry.terminator, &(0..0), capture.len(),
    );
    entry.ops.splice(..0, capture);
    let Ok(cfg) = MirCfg::from_routine(&trial) else {
        return false;
    };
    let available = MirParamRegisterAvailability::analyze(&trial, &cfg);
    let references = |effects: MirMemoryEffects, id| {
        effects
            .direct_references
            .iter()
            .chain(effects.address_references.iter())
            .chain(
                effects
                    .direct_reads
                    .iter()
                    .chain(&effects.direct_writes)
                    .map(|range| &range.base),
            )
            .any(|mem| matches!(mem, MirMem::Param { id: param, .. } if *param == id))
    };
    for (id, reg) in registers {
        let home = MirParamHomeByte {
            param: id,
            offset: 0,
        };
        for block in &trial.blocks {
            for (op_index, op) in block.ops.iter().enumerate() {
                if !references(classify_op(op).memory, id) {
                    continue;
                }
                let site = MirSite::Op {
                    block: block.id,
                    op_index,
                };
                if !matches!(op, MirOp::Load {
                    src: MirAddr::Direct(MirMem::Param { id: param, offset: 0 }),
                    width: MirWidth::Byte,
                    ..
                } if *param == id)
                    || available.register_at(home, site) != Ok(Some(reg))
                {
                    return false;
                }
            }
            if references(classify_terminator(&block.terminator).memory, id) {
                return false;
            }
        }
    }
    true
}
