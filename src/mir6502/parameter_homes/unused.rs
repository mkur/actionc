//! Elide a direct parameter's capture when the pre-capture body never names
//! its cell. Rebuild the prologue from the full signature so later arguments
//! still arrive in their original lanes.
use super::super::analysis::effects::{classify_op, classify_terminator};
use super::*;
use crate::nir::ParamId;

fn unused(r: &MirRoutine) -> BTreeSet<ParamId> {
    let frame = &r.frame;
    if r.abi != MirRoutineAbi::Action
        || !super::super::abi::direct_parameter_frame_matches(r)
        || frame.callee_review.is_some()
        || frame.abi_inputs_only_review.is_some()
        || frame.parameter_handoff.is_some()
    {
        return BTreeSet::new();
    }
    let bytes = frame
        .params
        .iter()
        .map(|slot| u32::from(slot.storage_size))
        .sum::<u32>();
    if !(3..=u32::from(crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES)).contains(&bytes) {
        return BTreeSet::new();
    }
    let mut unused: BTreeSet<_> = frame
        .params
        .iter()
        .filter_map(|s| match s.base {
            MirStorageBase::Param(id) if s.init.is_none() && frame.parameter_home(id).is_none() => Some(id),
            _ => None,
        })
        .collect();
    for block in &r.blocks {
        for op in &block.ops {
            if matches!(op, MirOp::MachineBlock { .. } | MirOp::Barrier { .. }) {
                return BTreeSet::new();
            }
        }
        let effects = block
            .ops
            .iter()
            .map(|op| classify_op(op).memory)
            .chain(std::iter::once(classify_terminator(&block.terminator).memory));
        for effect in effects {
            for mem in effect.direct_references.iter()
                .chain(effect.direct_reads.iter().map(|range| &range.base))
                .chain(effect.direct_writes.iter().map(|range| &range.base))
            {
                if let MirMem::Param { id, .. } = mem {
                    unused.remove(id);
                }
            }
            for access in [
                &effect.structured_reads,
                &effect.structured_writes,
            ] {
                if let MirMemoryEffect::Regions(regions) = access {
                    for region in regions {
                        if let MirMemoryRegionKind::Param(id) = region.kind {
                            unused.remove(&id);
                        }
                    }
                }
            }
        }
        if unused.is_empty() {
            break;
        }
    }
    unused
}

pub(in crate::mir6502) fn may_elide(p: &MirProgram) -> bool {
    p.routines.iter().any(|r| !unused(r).is_empty())
}

// Check the original body before the entry stores introduce references to
// the cells. An existing set of bindings already owns the capture decision.
pub(super) fn elide<'a>(
    input: &MirProgram,
    index: usize,
    addresses: impl Fn() -> &'a ObjectAddressControl<'a>,
    proposal: &mut Option<MirProgram>,
) -> usize {
    let r = &input.routines[index];
    let frame = &proposal.as_ref().unwrap_or(input).routines[index].frame;
    if frame.parameter_homes.is_some() || frame.parameter_handoff.is_some() {
        return 0;
    }
    let mut count = 0;
    for id in unused(r) {
        if addresses().compiler_controls_address(r.id, &MirMem::Param { id, offset: 0 }) {
            let p = proposal.get_or_insert_with(|| input.clone());
            let slot = p.routines[index]
                .frame
                .params
                .iter_mut()
                .find(|s| s.base == MirStorageBase::Param(id))
                .unwrap();
            slot.base = MirStorageBase::ParamAbiOnly(id);
            count += 1;
        }
    }
    count
}

pub(super) fn propose(input: &MirProgram) -> Option<MirProgram> {
    let addresses = std::cell::LazyCell::new(|| ObjectAddressControl::for_home_placement(input));
    let mut proposal = None;
    for index in 0..input.routines.len() {
        elide(input, index, || &addresses, &mut proposal);
    }
    proposal
}
