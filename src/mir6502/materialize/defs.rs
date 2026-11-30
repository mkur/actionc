use crate::mir6502::ir::{MirDef, MirOp, MirTempId};

pub(super) fn split_def_as_temp(def: &MirDef) -> Option<MirTempId> {
    match def {
        MirDef::VTemp(id) => Some(*id),
        _ => None,
    }
}

pub(super) fn op_def(op: &MirOp) -> Option<&MirDef> {
    match op {
        MirOp::LoadImm { dst, .. }
        | MirOp::Load { dst, .. }
        | MirOp::Move { dst, .. }
        | MirOp::LeaAddr { dst, .. }
        | MirOp::ComputeAddress { dst, .. }
        | MirOp::Extend { dst, .. }
        | MirOp::Truncate { dst, .. }
        | MirOp::Unary { dst, .. }
        | MirOp::Binary { dst, .. }
        | MirOp::LoadIndirect { dst, .. } => Some(dst),
        MirOp::Call { result, additional_results, .. } => {
            additional_results.is_empty().then(|| result.as_ref().map(|r| &r.dst)).flatten()
        },
        MirOp::Store { .. }
        | MirOp::CopyBytes { .. }
        | MirOp::UpdateMem { .. }
        | MirOp::UpdateReg { .. }
        | MirOp::UpdateIndexedMem { .. }
        | MirOp::BinaryDirectIndexedByte { .. }
        | MirOp::AddByteToWordMem { .. }
        | MirOp::SubByteFromWordMem { .. }
        | MirOp::OffsetPointerByIndirectByte { .. }
        | MirOp::OffsetPointerByIndirectBytePlusOne { .. }
        | MirOp::Compare { .. }
        | MirOp::CompareDirectIndexedBytes { .. }
        | MirOp::CompareIndirectBytes { .. }
        | MirOp::CompareIndirectWords { .. }
        | MirOp::PackedRealCompare { .. }
        | MirOp::PackedRealCopy { .. }
        | MirOp::RuntimeHelper { .. }
        | MirOp::SArgsCapture { .. }
        | MirOp::MaterializeAddress { .. }
        | MirOp::MaterializeIndexedAddress { .. }
        | MirOp::AdvanceAddress { .. }
        | MirOp::StoreIndirect { .. }
        | MirOp::CopyIndirectWord { .. }
        | MirOp::CopyDirectWordToIndirect { .. }
        | MirOp::CopyIndirectBytesToFixedZp { .. }
        | MirOp::AbsoluteWordSubToIndirect { .. }
        | MirOp::IndirectByteCompound { .. }
        | MirOp::IndirectWordCompound { .. }
        | MirOp::ReadVolatileByte { .. }
        | MirOp::WriteVolatileByte { .. }
        | MirOp::Barrier { .. }
        | MirOp::MachineBlock { .. } => None,
    }
}
