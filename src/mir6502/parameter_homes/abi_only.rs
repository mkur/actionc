//! Remove unreferenced inline storage from entries that consume ABI registers
//! in literal machine blocks. The placement trial checks physical observations.
use super::super::analysis::{
    effects::{classify_op, classify_terminator},
    known_callees::is_literal_zero_page_register_capture,
    private_cells::frame_exposed_in_data,
};
use super::super::materialize::routine_references_param_storage;
use super::*;

pub(super) fn propose(input: &MirProgram, origin: u16) -> Option<MirProgram> {
    // All accepted machine operands are in zero page. At a zero-page image
    // origin they could instead address the compiled code or data.
    if origin < 0x100 {
        return None;
    }
    let candidates: BTreeSet<_> = input
        .routines
        .iter()
        .filter_map(|routine| can_drop_homes(input, routine).then_some(routine.id))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let mut proposal = input.clone();
    for routine in proposal
        .routines
        .iter_mut()
        .filter(|r| candidates.contains(&r.id))
    {
        for slot in &mut routine.frame.params {
            if let MirStorageBase::Param(id) = slot.base {
                slot.base = MirStorageBase::ParamAbiOnly(id);
            }
        }
    }
    Some(proposal)
}

fn can_drop_homes(program: &MirProgram, routine: &MirRoutine) -> bool {
    let frame = &routine.frame;
    if !matches!(routine.abi, MirRoutineAbi::ActionObservable)
        || frame.parameter_homes.is_some()
        || frame.params.is_empty()
        || frame.direct_parameter_abi.is_none()
        || frame
            .params
            .iter()
            .any(|slot| !matches!(slot.base, MirStorageBase::Param(_)) || slot.init.is_some())
        || frame
            .params
            .iter()
            .map(|slot| u32::from(slot.storage_size))
            .sum::<u32>()
            > u32::from(crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES)
        || routine_references_param_storage(routine)
        || frame_exposed_in_data(program, routine.id)
    {
        return false;
    }

    let mut found_capture = false;
    for block in &routine.blocks {
        let observes_frame =
            |mem: &MirMem| matches!(mem, MirMem::Param { .. } | MirMem::Local { .. });
        if classify_terminator(&block.terminator)
            .memory
            .address_references
            .iter()
            .any(observes_frame)
        {
            return false;
        }
        for op in &block.ops {
            if let MirOp::MachineBlock { id, .. } = op {
                if !program
                    .machine_blocks
                    .iter()
                    .find(|machine| machine.id == *id)
                    .is_some_and(is_literal_zero_page_register_capture)
                {
                    return false;
                }
                found_capture = true;
            } else if matches!(op, MirOp::Barrier { .. })
                || classify_op(op)
                    .memory
                    .address_references
                    .iter()
                    .any(observes_frame)
            {
                return false;
            }
        }
    }
    found_capture
}
