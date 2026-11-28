mod param_capture;
pub(super) use param_capture::direct_param_capture;

use crate::nir::{NirMemoryAccess, NirMemoryRegionKind, NirStorageId};

use super::ir::{
    MirArgHome, MirFixedZpSlot, MirMemoryEffect, MirMemoryRegion, MirMemoryRegionKind, MirReg,
    MirRegisterSet, MirWidth,
};

/// Project a verified source value into the direct Action ABI. Extent alone
/// never turns an aggregate into an integer or an unsupported pointer into a word.
pub(super) fn direct_value_abi(ty: &crate::nir::NirType) -> Option<super::ir::MirDirectParamAbi> {
    use super::ir::{MirAbiIntegerWidth as Width, MirDirectParamAbi};
    let bytes = ty.width?.get();
    if let Some(integer) = ty.kind.integer() {
        let width = match integer.bits { 8 => Width::Byte, 16 => Width::Word, 32 => Width::Long, _ => return None };
        (bytes == u32::from(width.bytes())).then_some(MirDirectParamAbi::Scalar(width))
    } else if matches!(ty.kind, crate::nir::NirTypeKind::Pointer { address_space, .. }
        if address_space == crate::target::TargetLayout::DATA_ADDRESS_SPACE) && bytes == 2 {
        Some(MirDirectParamAbi::Pointer)
    } else { None }
}

/// Returns the one canonical Action ABI home for an argument at `offset`.
///
/// Argument bytes zero through two live only in A, X, and Y. The fixed
/// zero-page argument area starts at byte offset three in $A3; there are no
/// caller-side $A0-$A2 mirrors, including for current-location routines.
pub(super) fn action_arg_home(offset: u16, width: MirWidth) -> MirArgHome {
    match width {
        MirWidth::Byte => action_arg_byte_home(offset),
        MirWidth::Word => {
            let lo = action_arg_byte_home(offset);
            let hi = action_arg_byte_home(offset.saturating_add(1));
            match (&lo, &hi) {
                (MirArgHome::Reg(lo), MirArgHome::Reg(hi)) => {
                    MirArgHome::RegisterPair { lo: *lo, hi: *hi }
                }
                _ => MirArgHome::BytePair {
                    lo: Box::new(lo),
                    hi: Box::new(hi),
                },
            }
        }
    }
}

/// Normalize the physical scalar subset shared by parameter working bindings
/// and outgoing canonical requirements. This does not allocate ABI mirrors.
pub(super) fn physical_lanes(home: &MirArgHome, width: MirWidth) -> Option<Vec<super::ir::MirParamLane>> {
    use super::ir::MirParamLane;
    let lanes = match (home, width) {
        (MirArgHome::Reg(reg), MirWidth::Byte) => vec![MirParamLane::Reg(*reg)],
        (MirArgHome::FixedZeroPage(slot), _) => super::ir::MirParamHome::ZeroPage(*slot).lanes(action_arg_width_bytes(width))?,
        (MirArgHome::RegisterPair { lo, hi }, MirWidth::Word) => vec![MirParamLane::Reg(*lo), MirParamLane::Reg(*hi)],
        (MirArgHome::BytePair { lo, hi }, MirWidth::Word) => {
            let mut lanes = physical_lanes(lo, MirWidth::Byte)?;
            lanes.extend(physical_lanes(hi, MirWidth::Byte)?);
            lanes
        }
        _ => return None,
    };
    super::ir::MirParamHome::Lanes(lanes).lanes(action_arg_width_bytes(width))
}

/// The ABI's incoming byte stream must fit in the existing ZP argument area.
pub(super) fn argument_lanes(bytes: u16) -> Option<Vec<super::ir::MirParamLane>> {
    if bytes > 96 { return None; }
    (0..bytes).map(|offset| physical_lanes(&action_arg_home(offset, MirWidth::Byte), MirWidth::Byte)
        .and_then(|v| v.first().copied())).collect()
}

pub(super) fn parameter_bytes(parameters: &[super::ir::MirDirectParamAbi]) -> Option<u16> {
    parameters.iter().try_fold(0u16, |n, p| n.checked_add(p.width().bytes()))
}

/// Pre-expansion operands may omit whole trailing arguments under existing
/// source rules. A prefix cannot end halfway through a logical LONG.
pub(super) fn complete_parameter_prefix(parameters: &[super::ir::MirDirectParamAbi], widths: &[MirWidth]) -> bool {
    let mut end = 0;
    if widths.is_empty() { return true; }
    for parameter in parameters {
        let transfers = parameter.width().transfers();
        if widths.get(end..end + transfers.len()) != Some(transfers) { return false; }
        end += transfers.len();
        if end == widths.len() { return true; }
    }
    false
}

pub(super) fn direct_parameter_frame_matches(routine: &super::ir::MirRoutine) -> bool {
    use super::ir::{MirDirectParamAbi, MirStorageBase, MirStorageClass};
    let Some(parameters) = &routine.frame.direct_parameter_abi else { return false; };
    parameters.len() == routine.frame.params.len() && parameters.iter().zip(&routine.frame.params).all(|(parameter, slot)| {
        let storage = match parameter {
            MirDirectParamAbi::Scalar(_) => slot.storage == MirStorageClass::Scalar,
            MirDirectParamAbi::Pointer => matches!(slot.storage, MirStorageClass::Scalar | MirStorageClass::Array),
        };
        storage && slot.scalar_width == parameter.width().machine_width()
            && slot.storage_size == parameter.width().bytes() && slot.offset == 0 && slot.init.is_none()
            && matches!(slot.base, MirStorageBase::Param(_) | MirStorageBase::ParamAbiOnly(_))
    })
}

/// Validate each physical call boundary, including repeated sites to a cached
/// callee. Word operands before expansion and byte operands after expansion
/// must project to the same complete byte stream.
pub(super) fn canonical_call_lanes(
    callee: &super::ir::MirRoutine, args: &[super::ir::MirCallArg],
) -> Result<Vec<super::ir::MirParamLane>, &'static str> {
    let signature = callee.frame.direct_parameter_abi.as_ref().ok_or("unknown residence ABI")?;
    canonical_argument_lanes(signature, args)
}

pub(super) fn canonical_argument_lanes(
    signature: &[super::ir::MirDirectParamAbi], args: &[super::ir::MirCallArg],
) -> Result<Vec<super::ir::MirParamLane>, &'static str> {
    let expected = argument_lanes(parameter_bytes(signature).ok_or("unsupported residence ABI")?)
        .ok_or("unsupported residence ABI")?;
    let supplied: Option<Vec<_>> = args.iter().map(|arg| physical_lanes(&arg.home, arg.width)).collect();
    let supplied: Vec<_> = supplied.ok_or("unsupported residence argument")?.into_iter().flatten().collect();
    if supplied.len() != expected.len() { return Err("mismatched residence arguments"); }
    if supplied != expected { return Err("noncanonical residence arguments"); }
    Ok(supplied)
}

pub(super) const fn action_arg_width_bytes(width: MirWidth) -> u16 {
    match width {
        MirWidth::Byte => 1,
        MirWidth::Word => 2,
    }
}

/// Canonical byte homes for the supported direct Action result contract.
/// These are memory return slots, independent of incoming A/X/Y arguments.
pub(super) fn direct_result_slots(result: super::ir::MirDirectResultAbi) -> &'static [u8] {
    match result.width() {
        None => &[],
        Some(super::ir::MirAbiIntegerWidth::Byte) => &[0xa0],
        Some(super::ir::MirAbiIntegerWidth::Word) => &[0xa0, 0xa1],
        Some(super::ir::MirAbiIntegerWidth::Long) => &[0xa0, 0xa1, 0xa2, 0xa3],
    }
}

/// Validate retained result evidence at each physical call boundary. Unknown
/// target typing grants no output definition; a known conflict rejects proof.
pub(super) fn validate_direct_call_result(
    callee: &super::ir::MirRoutine, call: &super::ir::MirOp,
) -> Result<(), &'static str> {
    use super::ir::{MirOp, MirResultHome};
    let MirOp::Call { abi, result, additional_results, .. } = call else {
        return Err("not a direct call result");
    };
    let Some(contract) = callee.direct_result_abi else { return Ok(()); };
    let slots = direct_result_slots(contract);
    let transfers = contract.width().map(|w| w.transfers()).unwrap_or(&[]);
    let address = |home: &MirResultHome| match home {
        MirResultHome::ReturnSlot { offset } => 0xa0u16.checked_add(*offset),
        MirResultHome::FixedZeroPage(slot) => Some(u16::from(slot.0)),
        MirResultHome::Absolute(address) => Some(*address),
        _ => None,
    };
    let wide = transfers.len() == 2;
    if abi.additional_results.len() != usize::from(wide)
        || (wide && (abi.result.as_ref().and_then(address) != Some(0xa0)
            || address(&abi.additional_results[0].home) != Some(0xa2)
            || abi.additional_results[0].width != MirWidth::Word))
        || abi.result.as_ref().is_some_and(|home| address(home).is_none()
            || address(home) != slots.first().map(|s| u16::from(*s)))
        || result.as_ref().is_some_and(|r| abi.result.is_none()
            || transfers.first() != Some(&r.width) || address(&r.home) != Some(0xa0))
        || additional_results.len() > usize::from(wide)
        || additional_results.iter().any(|r| !wide || r.width != MirWidth::Word || address(&r.home) != Some(0xa2))
    {
        return Err("mismatched direct result ABI");
    }
    Ok(())
}

fn action_arg_byte_home(offset: u16) -> MirArgHome {
    match offset {
        0 => MirArgHome::Reg(MirReg::A),
        1 => MirArgHome::Reg(MirReg::X),
        2 => MirArgHome::Reg(MirReg::Y),
        _ => MirArgHome::FixedZeroPage(MirFixedZpSlot(
            u8::try_from(0x00A0u16.saturating_add(offset)).unwrap_or(u8::MAX),
        )),
    }
}

/// Registers that the 6502 Action calling convention leaves volatile.
pub(super) const fn action_call_clobbers() -> MirRegisterSet {
    MirRegisterSet {
        a: true,
        x: true,
        y: true,
        flags: true,
        sp: false,
    }
}

/// An opaque inline machine block can alter any 6502 processor state.
pub(super) const fn opaque_machine_clobbers() -> MirRegisterSet {
    MirRegisterSet {
        a: true,
        x: true,
        y: true,
        flags: true,
        sp: true,
    }
}

pub(super) fn mir_memory_effect(effect: &NirMemoryAccess) -> MirMemoryEffect {
    match effect {
        NirMemoryAccess::None => MirMemoryEffect::None,
        NirMemoryAccess::Regions(regions) => MirMemoryEffect::Regions(
            regions
                .iter()
                .map(|region| MirMemoryRegion {
                    kind: match region.kind {
                        NirMemoryRegionKind::Storage(NirStorageId::Local(id)) => {
                            MirMemoryRegionKind::Local(id)
                        }
                        NirMemoryRegionKind::Storage(NirStorageId::Param(id)) => {
                            MirMemoryRegionKind::Param(id)
                        }
                        NirMemoryRegionKind::Storage(NirStorageId::Global(id)) => {
                            MirMemoryRegionKind::Global(id)
                        }
                        NirMemoryRegionKind::Static(id) => MirMemoryRegionKind::Static(id),
                        NirMemoryRegionKind::AbsoluteRange(space)
                            if space == crate::target::TargetLayout::DATA_ADDRESS_SPACE
                                && region.offset.get().saturating_add(region.size.get())
                                    <= 0x100 =>
                        {
                            MirMemoryRegionKind::ZeroPage
                        }
                        NirMemoryRegionKind::AbsoluteRange(_) => MirMemoryRegionKind::AbsoluteRange,
                    },
                    offset: u16::try_from(region.offset)
                        .expect("verified Atari NIR effect offset fits in 16 bits"),
                    size: u16::try_from(region.size)
                        .expect("verified Atari NIR effect size fits in 16 bits"),
                })
                .collect(),
        ),
        NirMemoryAccess::Unknown => MirMemoryEffect::Unknown,
        NirMemoryAccess::All => MirMemoryEffect::All,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_argument_homes_use_registers_then_a3_and_later() {
        assert_eq!(
            action_arg_home(0, MirWidth::Byte),
            MirArgHome::Reg(MirReg::A)
        );
        assert_eq!(
            action_arg_home(1, MirWidth::Byte),
            MirArgHome::Reg(MirReg::X)
        );
        assert_eq!(
            action_arg_home(2, MirWidth::Byte),
            MirArgHome::Reg(MirReg::Y)
        );
        assert_eq!(
            action_arg_home(3, MirWidth::Byte),
            MirArgHome::FixedZeroPage(MirFixedZpSlot(0xa3))
        );
        assert_eq!(
            action_arg_home(0, MirWidth::Word),
            MirArgHome::RegisterPair {
                lo: MirReg::A,
                hi: MirReg::X,
            }
        );
        assert_eq!(
            action_arg_home(2, MirWidth::Word),
            MirArgHome::BytePair {
                lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xa3))),
            }
        );
    }

    #[test]
    fn action_calls_clobber_volatile_6502_state_but_preserve_stack_pointer() {
        assert_eq!(
            action_call_clobbers(),
            MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: true,
                sp: false,
            }
        );
    }

    #[test]
    fn opaque_machine_blocks_clobber_all_6502_processor_state() {
        assert_eq!(
            opaque_machine_clobbers(),
            MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: true,
                sp: true,
            }
        );
    }

    #[test]
    fn nir_memory_regions_retain_identity_offset_and_size_in_mir() {
        let effect = mir_memory_effect(&NirMemoryAccess::Regions(vec![
            crate::nir::NirMemoryRegion {
                kind: NirMemoryRegionKind::Storage(NirStorageId::Param(crate::nir::ParamId(4))),
                offset: crate::nir::ByteOffset::new(1),
                size: crate::nir::ByteSize::new(2),
            },
        ]));

        assert_eq!(
            effect,
            MirMemoryEffect::Regions(vec![MirMemoryRegion {
                kind: MirMemoryRegionKind::Param(crate::nir::ParamId(4)),
                offset: 1,
                size: 2,
            }])
        );
    }

    #[test]
    fn atari_backend_recognizes_page_zero_from_generic_absolute_ranges() {
        let effect = mir_memory_effect(&NirMemoryAccess::Regions(vec![
            crate::nir::NirMemoryRegion {
                kind: NirMemoryRegionKind::AbsoluteRange(
                    crate::target::TargetLayout::DATA_ADDRESS_SPACE,
                ),
                offset: crate::nir::ByteOffset::new(0xa0),
                size: crate::nir::ByteSize::new(4),
            },
            crate::nir::NirMemoryRegion {
                kind: NirMemoryRegionKind::AbsoluteRange(
                    crate::target::TargetLayout::DATA_ADDRESS_SPACE,
                ),
                offset: crate::nir::ByteOffset::new(0x100),
                size: crate::nir::ByteSize::ONE,
            },
        ]));

        let MirMemoryEffect::Regions(regions) = effect else {
            panic!("expected precise memory regions")
        };
        assert_eq!(regions[0].kind, MirMemoryRegionKind::ZeroPage);
        assert_eq!(regions[1].kind, MirMemoryRegionKind::AbsoluteRange);
    }
}

#[cfg(test)]
mod wide_tests;
