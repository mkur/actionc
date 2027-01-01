#![allow(dead_code)] // Later analysis slices consume the full typed summary.

mod list;

use list::EffectList;
use std::collections::BTreeSet;

use crate::mir6502::ir::{
    MirAddr, MirAddressConsumer, MirArgHome, MirBinaryOp, MirByteIndexedSource, MirCallTarget,
    MirCarryIn, MirCompareOp, MirCond, MirCondDest, MirDef, MirEffects, MirFixedZpSlot, MirFlag, MirFlagTest,
    MirMem, MirMemoryEffect, MirMemoryRegionKind, MirOp, MirPointerPair, MirReg, MirRegisterSet,
    MirResultHome, MirSpillId, MirTempId, MirTerminator, MirUnaryOp, MirUpdateOp, MirValue, MirWidth, MirZpSlot,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::mir6502) enum MirTempAccess {
    Full(MirTempId),
    Exact { temp: MirTempId, byte: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::mir6502) enum MirTempUseKind {
    Operand,
    Address,
    CallTarget,
    CallArgument,
    BranchCondition,
    EdgeArgument,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::mir6502) struct MirTempUse {
    pub access: MirTempAccess,
    pub kind: MirTempUseKind,
}

impl MirTempAccess {
    pub(in crate::mir6502) fn temp(self) -> MirTempId {
        match self {
            Self::Full(temp) | Self::Exact { temp, .. } => temp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::mir6502) enum MirHomeByte {
    Spill { id: MirSpillId, offset: u16 },
    VirtualZeroPage { slot: MirZpSlot, offset: u16 },
    FixedZeroPage(MirFixedZpSlot),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirFlagSet {
    pub c: bool,
    pub z: bool,
    pub n: bool,
    pub v: bool,
}

impl MirFlagSet {
    pub(in crate::mir6502) fn all() -> Self {
        Self {
            c: true,
            z: true,
            n: true,
            v: true,
        }
    }

    pub(in crate::mir6502) fn contains(self, flag: MirFlag) -> bool {
        match flag {
            MirFlag::C => self.c,
            MirFlag::Z => self.z,
            MirFlag::N => self.n,
            MirFlag::V => self.v,
        }
    }

    fn insert(&mut self, flag: MirFlag) {
        match flag {
            MirFlag::C => self.c = true,
            MirFlag::Z => self.z = true,
            MirFlag::N => self.n = true,
            MirFlag::V => self.v = true,
        }
    }

    pub(in crate::mir6502) fn any(self) -> bool {
        self.c || self.z || self.n || self.v
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mir6502) enum MirOpKind {
    LoadImm,
    ReadVolatileByte,
    WriteVolatileByte,
    Load,
    Store,
    CopyBytes,
    Move,
    LeaAddr,
    ComputeAddress,
    Extend,
    Truncate,
    Unary,
    Binary,
    UpdateMem,
    UpdateReg,
    UpdateIndexedMem,
    AddByteToWordMem,
    SubByteFromWordMem,
    OffsetPointerByIndirectByte,
    OffsetPointerByIndirectBytePlusOne,
    CopyIndirectWord,
    CopyDirectWordToIndirect,
    CopyIndirectBytesToFixedZp,
    AbsoluteWordSubToIndirect,
    Compare,
    CompareIndirectBytes,
    PackedRealCompare,
    PackedRealCopy,
    Call,
    RuntimeHelper,
    MaterializeAddress,
    MaterializeIndexedAddress,
    AdvanceAddress,
    LoadIndirect,
    StoreIndirect,
    IndirectByteCompound,
    IndirectWordCompound,
    Barrier,
    MachineBlock,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirLogicalEffects {
    pub temp_uses: Vec<MirTempAccess>,
    pub classified_temp_uses: Vec<MirTempUse>,
    pub temp_defs: Vec<MirTempAccess>,
    /// Legacy whole-temp definition shape used by the compatibility liveness
    /// domain. Exact lane definitions above remain the reaching-def truth.
    pub full_temp_defs_compat: BTreeSet<MirTempId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirHomeEffects {
    /// Direct home reads used by the current spill/home compatibility helpers.
    /// Address-consumer pair reads are recorded separately below.
    pub reads: BTreeSet<MirHomeByte>,
    /// Possible writes, including finite clobber annotations. Use these for
    /// invalidation and interference, never as liveness kills or initialization.
    pub writes: BTreeSet<MirHomeByte>,
    /// Guaranteed definitions, a subset of `writes`. Structured memory effects
    /// describe possible accesses and never populate this set.
    pub definite_writes: BTreeSet<MirHomeByte>,
    pub unknown_reads: bool,
    pub unknown_writes: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMemoryEffects {
    /// Exact storage identities referenced for either their contents or their
    /// address. Unlike `direct_reads`, taking a storage address is represented
    /// here without pretending that memory was read.
    pub direct_references: EffectList<MirMem>,
    /// Storage whose address is explicitly taken, independently of content
    /// reads/writes in the same operation and independently of transfer width.
    pub address_references: EffectList<MirMem>,
    pub direct_reads: EffectList<MirMemoryRange>,
    pub direct_writes: EffectList<MirMemoryRange>,
    pub structured_reads: MirMemoryEffect,
    pub structured_writes: MirMemoryEffect,
    pub indirect_reads: bool,
    pub indirect_writes: bool,
    pub opaque: bool,
    /// Point identities retained by the block-local compatibility queries.
    pub reads: EffectList<MirMem>,
    pub definite_writes: EffectList<MirMem>,
    /// A one-byte write executed only on the carry path.
    pub conditional_write: Option<MirMem>,
    pub may_write_any: bool,
    /// Aggregate uncertainty for ordering/both-direction barriers. A directional
    /// footprint must consult its own read/write fields instead.
    pub has_unknown_effects: bool,
    /// A bus access that must stay ordered even when its footprint is exact.
    pub ordered_access: bool,
    /// Compatibility view for the existing materialization helpers. Calls did
    /// not historically treat `opaque` alone as a memory effect, while
    /// barriers and machine blocks did.
    pub may_write_any_compat: bool,
    pub has_unknown_effects_compat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMemoryRange {
    pub base: MirMem,
    pub bytes: u16,
}

impl MirMemoryEffects {
    pub(in crate::mir6502) fn blocks_motion(&self) -> bool {
        self.ordered_access || self.has_unknown_effects
    }

    pub(in crate::mir6502) fn blocks_motion_compat(&self) -> bool {
        self.ordered_access || self.has_unknown_effects_compat
    }

    pub(in crate::mir6502) fn reads(&self, mem: &MirMem) -> bool {
        self.reads.iter().any(|read| read == mem)
    }

    pub(in crate::mir6502) fn definitely_writes(&self, mem: &MirMem) -> bool {
        self.definite_writes.iter().any(|write| write == mem)
    }

    pub(in crate::mir6502) fn may_write(&self, mem: &MirMem) -> bool {
        self.may_write_any || self.definitely_writes(mem) || self.conditional_write.as_ref() == Some(mem)
    }

    pub(in crate::mir6502) fn may_write_compat(&self, mem: &MirMem) -> bool {
        self.may_write_any_compat || self.definitely_writes(mem) || self.conditional_write.as_ref() == Some(mem)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMachineEffects {
    pub register_reads: MirRegisterSet,
    /// Guaranteed boundary definitions, never merely possible clobbers.
    pub register_writes: MirRegisterSet,
    pub register_clobbers: MirRegisterSet,
    pub conservative_register_clobbers: MirRegisterSet,
    pub flag_reads: MirFlagSet,
    /// Guaranteed boundary definitions; reads are applied before these kills.
    pub flag_writes: MirFlagSet,
    pub flag_clobbers: MirFlagSet,
    pub uses_previous_carry: bool,
    pub unknown_flag_or_a_effects: bool,
    pub opaque_flag_or_a_effects: bool,
}

impl MirMachineEffects {
    /// Possible changes invalidate values and constrain rewrites. This union
    /// must never be used as a guaranteed-definition/liveness-kill set.
    pub(in crate::mir6502) fn possible_register_writes(&self) -> MirRegisterSet {
        let mut writes = self.register_writes;
        merge_register_sets(&mut writes, self.register_clobbers);
        merge_register_sets(&mut writes, self.conservative_register_clobbers);
        writes
    }

    pub(in crate::mir6502) fn possible_flag_writes(&self) -> MirFlagSet {
        if self.unknown_flag_or_a_effects || self.opaque_flag_or_a_effects
            || self.register_clobbers.flags || self.conservative_register_clobbers.flags
        {
            return MirFlagSet::all();
        }
        MirFlagSet {
            c: self.flag_writes.c || self.flag_clobbers.c,
            z: self.flag_writes.z || self.flag_clobbers.z,
            n: self.flag_writes.n || self.flag_clobbers.n,
            v: self.flag_writes.v || self.flag_clobbers.v,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirAddressConsumerEffects {
    pub pair_reads: BTreeSet<MirHomeByte>,
    pub pair_writes: BTreeSet<MirHomeByte>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::mir6502) struct MirSpillByte {
    pub id: MirSpillId,
    pub offset: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct MirOpEffectSummary {
    pub kind: MirOpKind,
    pub logical: MirLogicalEffects,
    pub homes: MirHomeEffects,
    pub memory: MirMemoryEffects,
    pub machine: MirMachineEffects,
    pub addresses: MirAddressConsumerEffects,
    pub projected_spill_reads: BTreeSet<MirSpillId>,
    pub projected_spill_writes: BTreeSet<MirSpillId>,
    pub projected_spill_byte_reads: BTreeSet<MirSpillByte>,
    pub projected_spill_byte_writes: BTreeSet<MirSpillByte>,
    pub removable_when_results_dead: bool,
}

impl MirOpEffectSummary {
    fn new(kind: MirOpKind) -> Self {
        Self {
            kind,
            logical: MirLogicalEffects::default(),
            homes: MirHomeEffects::default(),
            memory: MirMemoryEffects::default(),
            machine: MirMachineEffects::default(),
            addresses: MirAddressConsumerEffects::default(),
            projected_spill_reads: BTreeSet::new(),
            projected_spill_writes: BTreeSet::new(),
            projected_spill_byte_reads: BTreeSet::new(),
            projected_spill_byte_writes: BTreeSet::new(),
            removable_when_results_dead: false,
        }
    }

    pub(in crate::mir6502) fn uses_temp(&self, temp: MirTempId) -> bool {
        self.logical
            .temp_uses
            .iter()
            .any(|access| access.temp() == temp)
    }

    pub(in crate::mir6502) fn temp_use_count(&self, temp: MirTempId) -> usize {
        self.logical
            .temp_uses
            .iter()
            .filter(|access| access.temp() == temp)
            .count()
    }

    pub(in crate::mir6502) fn reads_reg(&self, reg: MirReg) -> bool {
        register_set_contains(self.machine.register_reads, reg)
    }

    pub(in crate::mir6502) fn writes_reg(&self, reg: MirReg) -> bool {
        register_set_contains(self.machine.register_writes, reg)
    }

    pub(in crate::mir6502) fn may_clobber_reg_compat(&self, reg: MirReg) -> bool {
        register_set_contains(self.machine.possible_register_writes(), reg)
    }

    pub(in crate::mir6502) fn reads_spill_byte_compat(&self, id: MirSpillId, offset: u16) -> bool {
        self.projected_spill_byte_reads
            .contains(&MirSpillByte { id, offset })
    }

    pub(in crate::mir6502) fn writes_spill_byte_compat(&self, id: MirSpillId, offset: u16) -> bool {
        !matches!(
            self.kind,
            MirOpKind::Compare | MirOpKind::CompareIndirectBytes
        ) && self
            .projected_spill_byte_writes
            .contains(&MirSpillByte { id, offset })
    }

    pub(in crate::mir6502) fn may_read_unknown_spill_byte_compat(&self) -> bool {
        matches!(
            self.kind,
            MirOpKind::RuntimeHelper | MirOpKind::Barrier | MirOpKind::MachineBlock
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirTerminatorEffectSummary {
    pub logical: MirLogicalEffects,
    pub homes: MirHomeEffects,
    pub memory: MirMemoryEffects,
    pub machine: MirMachineEffects,
    pub projected_spill_reads: BTreeSet<MirSpillId>,
    pub projected_spill_byte_reads: BTreeSet<MirSpillByte>,
    pub consumes_flags_compat: bool,
}

pub(in crate::mir6502) fn classify_op(op: &MirOp) -> MirOpEffectSummary {
    let mut summary = MirOpEffectSummary::new(match op {
        MirOp::ReadVolatileByte { .. } => MirOpKind::ReadVolatileByte,
        MirOp::WriteVolatileByte { .. } => MirOpKind::WriteVolatileByte,
        MirOp::LoadImm { .. } => MirOpKind::LoadImm,
        MirOp::Load { .. } => MirOpKind::Load,
        MirOp::Store { .. } => MirOpKind::Store,
        MirOp::CopyBytes { .. } => MirOpKind::CopyBytes,
        MirOp::Move { .. } => MirOpKind::Move,
        MirOp::LeaAddr { .. } => MirOpKind::LeaAddr,
        MirOp::ComputeAddress { .. } => MirOpKind::ComputeAddress,
        MirOp::Extend { .. } => MirOpKind::Extend,
        MirOp::Truncate { .. } => MirOpKind::Truncate,
        MirOp::Unary { .. } => MirOpKind::Unary,
        MirOp::Binary { .. } | MirOp::BinaryDirectIndexedByte { .. } => MirOpKind::Binary,
        MirOp::UpdateMem { .. } => MirOpKind::UpdateMem,
        MirOp::UpdateReg { .. } => MirOpKind::UpdateReg,
        MirOp::UpdateIndexedMem { .. } => MirOpKind::UpdateIndexedMem,
        MirOp::AddByteToWordMem { .. } => MirOpKind::AddByteToWordMem,
        MirOp::SubByteFromWordMem { .. } => MirOpKind::SubByteFromWordMem,
        MirOp::OffsetPointerByIndirectByte { .. } => MirOpKind::OffsetPointerByIndirectByte,
        MirOp::OffsetPointerByIndirectBytePlusOne { .. } => MirOpKind::OffsetPointerByIndirectBytePlusOne,
        MirOp::CopyIndirectWord { .. } => MirOpKind::CopyIndirectWord,
        MirOp::CopyDirectWordToIndirect { .. } => MirOpKind::CopyDirectWordToIndirect,
        MirOp::CopyIndirectBytesToFixedZp { .. } => MirOpKind::CopyIndirectBytesToFixedZp,
        MirOp::AbsoluteWordSubToIndirect { .. } => MirOpKind::AbsoluteWordSubToIndirect,
        MirOp::Compare { .. } => MirOpKind::Compare,
        MirOp::CompareDirectIndexedBytes { .. }
        | MirOp::CompareIndirectBytes { .. }
        | MirOp::CompareIndirectWords { .. } => MirOpKind::CompareIndirectBytes,
        MirOp::PackedRealCompare { .. } => MirOpKind::PackedRealCompare,
        MirOp::PackedRealCopy { .. } => MirOpKind::PackedRealCopy,
        MirOp::Call { .. } => MirOpKind::Call,
        MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. } => MirOpKind::RuntimeHelper,
        MirOp::MaterializeAddress { .. } => MirOpKind::MaterializeAddress,
        MirOp::MaterializeIndexedAddress { .. } => MirOpKind::MaterializeIndexedAddress,
        MirOp::AdvanceAddress { .. } => MirOpKind::AdvanceAddress,
        MirOp::LoadIndirect { .. } => MirOpKind::LoadIndirect,
        MirOp::StoreIndirect { .. } => MirOpKind::StoreIndirect,
        MirOp::IndirectByteCompound { .. } => MirOpKind::IndirectByteCompound,
        MirOp::IndirectWordCompound { .. } => MirOpKind::IndirectWordCompound,
        MirOp::Barrier { .. } => MirOpKind::Barrier,
        MirOp::MachineBlock { .. } => MirOpKind::MachineBlock,
    });

    match op {
        MirOp::LoadImm { dst, width, value } => {
            record_def(dst, *width, &mut summary);
            if *width == MirWidth::Byte && *value <= 255 {
                mark_register_result_flags(dst, &mut summary);
            } else {
                possible_register_result(dst, &mut summary);
            }
            summary.removable_when_results_dead = true;
        }
        MirOp::ReadVolatileByte { source } => {
            // Motion and value reuse stop here. Directional callee summaries
            // consume the exact read and write sets independently.
            summary.memory.ordered_access = true;
            record_memory_range_read(source, MirWidth::Byte, &mut summary);
            record_def(&MirDef::Reg(MirReg::A), MirWidth::Byte, &mut summary);
            write_zn(&mut summary.machine.flag_writes);
        }
        MirOp::WriteVolatileByte { destination, source } => {
            summary.memory.ordered_access = true;
            // Legacy value queries also use may-write to invalidate cached
            // values. Keep that boundary separate from the physical footprint.
            summary.memory.may_write_any_compat = true;
            record_definite_memory_write(destination, &mut summary);
            set_register(&mut summary.machine.register_reads, *source);
        }
        MirOp::Load { dst, src, width } => {
            record_load_addr(src, *width, &mut summary);
            record_def(dst, *width, &mut summary);
            if *width == MirWidth::Byte {
                mark_register_result_flags(dst, &mut summary);
            } else {
                possible_register_result(dst, &mut summary);
            }
            summary.removable_when_results_dead = true;
        }
        MirOp::Store {
            dst, src, width, ..
        } => {
            record_store_addr(dst, *width, &mut summary);
            record_value(src, &mut summary);
        }
        MirOp::CopyBytes {
            destination,
            source,
            size,
            ..
        } => {
            record_aggregate_copy_read(source, *size, &mut summary);
            record_aggregate_copy_write(destination, *size, &mut summary);
        }
        MirOp::Move { dst, src, width } => {
            record_value(src, &mut summary);
            record_def(dst, *width, &mut summary);
            if matches!((dst, src), (MirDef::Reg(dst), MirValue::Def(MirDef::Reg(src))) if dst == src) {
                // Emission is a no-op, including its flag state.
                summary.machine.register_writes = MirRegisterSet::default();
            } else if *width == MirWidth::Byte && selected_byte_move(dst, src) {
                mark_register_result_flags(dst, &mut summary);
            } else {
                possible_register_result(dst, &mut summary);
            }
            summary.removable_when_results_dead = true;
        }
        MirOp::Unary { op, dst, src, width } => {
            record_value(src, &mut summary);
            record_def(dst, *width, &mut summary);
            let mut flags = MirFlagSet::default();
            write_zn(&mut flags);
            if matches!(op, MirUnaryOp::Neg | MirUnaryOp::SignMask) {
                flags.c = true;
                flags.v = true;
            }
            if *width == MirWidth::Byte && *dst == MirDef::Reg(MirReg::A)
                && selected_byte_value(src)
            {
                summary.machine.flag_writes = flags;
            } else {
                possible_register_result(dst, &mut summary);
                summary.machine.flag_clobbers = flags;
            }
            summary.removable_when_results_dead = true;
        }
        MirOp::ComputeAddress { dst, base, index, .. } => {
            record_value_as(base, MirTempUseKind::Address, &mut summary);
            if let Some(index) = index { record_value_as(index, MirTempUseKind::Address, &mut summary); }
            record_def(dst, MirWidth::Word, &mut summary);
            possible_register_result(dst, &mut summary);
            summary.machine.flag_clobbers = MirFlagSet::all();
            summary.removable_when_results_dead = true;
        }
        MirOp::LeaAddr { dst, target, width } => {
            record_home_reference(target, &mut summary);
            push_unique_mem(&mut summary.memory.address_references, target);
            record_def(dst, *width, &mut summary);
            possible_register_result(dst, &mut summary);
            summary.removable_when_results_dead = true;
        }
        MirOp::Extend {
            dst, src, to_width, ..
        }
        | MirOp::Truncate {
            dst, src, to_width, ..
        } => {
            record_value(src, &mut summary);
            record_def(dst, *to_width, &mut summary);
            possible_register_result(dst, &mut summary);
            summary.removable_when_results_dead = true;
        }
        MirOp::Binary {
            op,
            dst,
            left,
            right,
            width,
            carry_in,
            ..
        } => {
            record_value(left, &mut summary);
            record_value(right, &mut summary);
            record_def(dst, *width, &mut summary);
            summary.machine.uses_previous_carry =
                matches!(carry_in, Some(MirCarryIn::FromPrevious));
            let selected = *width == MirWidth::Byte
                && *dst == MirDef::Reg(MirReg::A) && selected_byte_value(left);
            let alu = matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub
                | MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor)
                && (byte_constant(right).is_some() || matches!(right, MirValue::PointerCell(_)))
                && (!matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub) || carry_in.is_some());
            let shift = matches!(op, MirBinaryOp::Lsh | MirBinaryOp::Rsh)
                && byte_constant(right).is_some_and(|count| count > 0);
            if selected && (alu || shift) {
                record_binary_flags(*op, &mut summary.machine.flag_writes);
            } else if selected && matches!(op, MirBinaryOp::Lsh | MirBinaryOp::Rsh)
                && byte_constant(right) == Some(0)
            {
                // Only evaluation of the left operand remains. A itself is
                // a no-op; another selected byte source establishes A and NZ.
                summary.machine.uses_previous_carry = false;
                if *left == MirValue::Def(MirDef::Reg(MirReg::A)) {
                    summary.machine.register_writes = MirRegisterSet::default();
                } else {
                    write_zn(&mut summary.machine.flag_writes);
                }
            } else {
                possible_register_result(dst, &mut summary);
                record_binary_flags(*op, &mut summary.machine.flag_clobbers);
            }
            if selected && alu && matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub) {
                summary.machine.uses_previous_carry = !matches!((op, carry_in),
                    (MirBinaryOp::Add, Some(MirCarryIn::Clear))
                    | (MirBinaryOp::Sub, Some(MirCarryIn::Set)));
            }
            summary.removable_when_results_dead = true;
            if matches!(
                op,
                MirBinaryOp::Div | MirBinaryOp::Mod | MirBinaryOp::UDiv | MirBinaryOp::UMod
            ) {
                // Zero can invoke Error, which observes arbitrary program
                // storage. Preserve that boundary before helper selection.
                apply_structured_effects(
                    &MirEffects {
                        memory_reads: MirMemoryEffect::Unknown,
                        memory_writes: MirMemoryEffect::Unknown,
                        may_call_os: true,
                        ..MirEffects::default()
                    },
                    false,
                    &mut summary,
                );
                summary.removable_when_results_dead = false;
            }
        }
        MirOp::BinaryDirectIndexedByte {
            op,
            source,
            carry_in,
            ..
        } => {
            set_register(&mut summary.machine.register_reads, MirReg::A);
            match source {
                MirByteIndexedSource::Absolute { base, index } => {
                    record_memory_read(base, &mut summary);
                    set_register(&mut summary.machine.register_reads, *index);
                }
                MirByteIndexedSource::FixedIndirectY { zp } => {
                    record_consumer_read(
                        MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
                        &mut summary,
                    );
                    set_register(&mut summary.machine.register_reads, MirReg::Y);
                    summary.memory.indirect_reads = true;
                }
            }
            set_register(&mut summary.machine.register_writes, MirReg::A);
            summary.machine.uses_previous_carry =
                matches!(carry_in, Some(MirCarryIn::FromPrevious));
            record_binary_flags(*op, &mut summary.machine.flag_writes);
        }
        MirOp::UpdateMem { op, mem, width } => {
            record_memory_range_read(mem, *width, &mut summary);
            record_definite_memory_range_write(mem, *width, &mut summary);
            write_zn(&mut summary.machine.flag_writes);
            if *width == MirWidth::Word && *op == MirUpdateOp::Dec {
                summary.machine.register_writes.a = true;
            }
            if matches!(op, MirUpdateOp::Asl | MirUpdateOp::Lsr | MirUpdateOp::Ror) {
                summary.machine.flag_writes.c = true;
                if *op == MirUpdateOp::Ror {
                    summary.machine.flag_reads.c = true;
                    summary.machine.uses_previous_carry = true;
                }
            }
        }
        MirOp::UpdateReg { reg, .. } => {
            set_register(&mut summary.machine.register_reads, *reg);
            set_register(&mut summary.machine.register_writes, *reg);
            write_zn(&mut summary.machine.flag_writes);
        }
        MirOp::UpdateIndexedMem { base, .. } => {
            let addr = MirAddr::AbsoluteIndexedX { base: base.clone() };
            record_load_addr(&addr, MirWidth::Byte, &mut summary);
            record_store_addr(&addr, MirWidth::Byte, &mut summary);
            set_register(&mut summary.machine.register_reads, MirReg::X);
            write_zn(&mut summary.machine.flag_writes);
        }
        MirOp::AddByteToWordMem { mem, value, .. } | MirOp::SubByteFromWordMem { mem, value } => {
            let high = offset_mem(mem, 1);
            let from_y = matches!(op, MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Y, ..
            });
            if from_y {
                set_register(&mut summary.machine.register_reads, MirReg::Y);
            } else {
                record_memory_read(mem, &mut summary);
            }
            record_memory_read(&high, &mut summary);
            record_value(value, &mut summary);
            record_definite_memory_write(mem, &mut summary);
            if from_y {
                // A proved Y input can only target a global. INC touches
                // its high byte only on carry. Retain the old high input.
                push_unique_range(&mut summary.memory.direct_writes, &high, 1);
                summary.memory.conditional_write = Some(high);
            } else {
                record_definite_memory_write(&high, &mut summary);
            }
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::OffsetPointerByIndirectByte {
            dst,
            source,
            offset,
            ..
        } | MirOp::OffsetPointerByIndirectBytePlusOne { dst, source, offset } => {
            let high = offset_mem(dst, 1);
            record_consumer_read(*source, &mut summary);
            record_indirect_y_access(*source, *offset, &mut summary);
            record_definite_memory_write(dst, &mut summary);
            record_definite_memory_write(&high, &mut summary);
            summary.memory.indirect_reads = true;
            summary.memory.has_unknown_effects = true;
            summary.machine.conservative_register_clobbers.a = true;
            if matches!(op, MirOp::OffsetPointerByIndirectBytePlusOne { .. }) {
                summary.machine.conservative_register_clobbers.x = true;
                // The selected operation's byte read precedes its first R
                // write and can observe any fixed incoming home. Preserve
                // the legacy forms' policy; the fusion has a typed prefix
                // certificate for this stricter home projection.
                summary.homes.unknown_reads = true;
            }
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::CopyIndirectWord {
            source,
            destination,
            source_offset,
            ..
        } => {
            record_consumer_read(*source, &mut summary);
            record_consumer_read(*destination, &mut summary);
            record_indirect_y_access(*source, *source_offset, &mut summary);
            summary.memory.indirect_reads = true;
            summary.memory.indirect_writes = true;
            summary.memory.may_write_any = true;
            summary.memory.has_unknown_effects = true;
            summary.memory.may_write_any_compat = true;
            summary.memory.has_unknown_effects_compat = true;
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.conservative_register_clobbers.x = true;
            summary.machine.conservative_register_clobbers.y = true;
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::CopyDirectWordToIndirect {
            source,
            destination,
            ..
        } => {
            record_memory_range_read(source, MirWidth::Word, &mut summary);
            push_unique_mem(&mut summary.memory.reads, &offset_mem(source, 1));
            record_consumer_read(*destination, &mut summary);
            summary.memory.indirect_writes = true;
            summary.memory.may_write_any = true;
            summary.memory.has_unknown_effects = true;
            summary.memory.may_write_any_compat = true;
            summary.memory.has_unknown_effects_compat = true;
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.conservative_register_clobbers.x = true;
            summary.machine.conservative_register_clobbers.y = true;
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::CopyIndirectBytesToFixedZp {
            source,
            source_offset,
            destinations,
        } => {
            record_consumer_read(*source, &mut summary);
            record_indirect_y_access(*source, *source_offset, &mut summary);
            summary.memory.indirect_reads = true;
            summary.memory.has_unknown_effects = true;
            for destination in destinations {
                record_definite_memory_write(&MirMem::FixedZeroPage(*destination), &mut summary);
            }
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.conservative_register_clobbers.y = true;
            summary.machine.flag_clobbers = MirFlagSet {
                z: true,
                n: true,
                ..MirFlagSet::default()
            };
        }
        MirOp::AbsoluteWordSubToIndirect {
            source,
            rhs,
            destination,
            ..
        } => {
            record_memory_range_read(source, MirWidth::Word, &mut summary);
            push_unique_mem(&mut summary.memory.reads, &offset_mem(source, 1));
            record_memory_range_read(rhs, MirWidth::Word, &mut summary);
            push_unique_mem(&mut summary.memory.reads, &offset_mem(rhs, 1));
            record_consumer_read(*destination, &mut summary);
            summary.memory.indirect_writes = true;
            summary.memory.may_write_any = true;
            summary.memory.has_unknown_effects = true;
            summary.memory.may_write_any_compat = true;
            summary.memory.has_unknown_effects_compat = true;
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.conservative_register_clobbers.x = true;
            summary.machine.conservative_register_clobbers.y = true;
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::Compare { dst, op, left, right, width, signed } => {
            record_value(left, &mut summary);
            record_value(right, &mut summary);
            match dst {
                MirCondDest::Temp(temp) => {
                    summary.logical.temp_defs.push(MirTempAccess::Exact {
                        temp: *temp,
                        byte: 0,
                    });
                    summary
                        .projected_spill_writes
                        .insert(projected_temp_spill(*temp, 0));
                    summary.projected_spill_byte_writes.insert(MirSpillByte {
                        id: projected_temp_spill(*temp, 0),
                        offset: 0,
                    });
                    // Materializing a Boolean compare result branches to load
                    // canonical 0/1 into A before storing the temp home.
                    summary.machine.conservative_register_clobbers.a = true;
                }
                MirCondDest::Flags => {}
            }
            let selected = *width == MirWidth::Byte && !signed && selected_byte_value(left)
                && (byte_constant(right).is_some() || matches!(right, MirValue::PointerCell(_)));
            if selected {
                write_zn(&mut summary.machine.flag_writes);
                if matches!(dst, MirCondDest::Temp(_)) {
                    // Boolean arms (including a folded constant) load 0/1.
                    summary.machine.register_writes.a = true;
                    summary.machine.flag_clobbers.c = true;
                } else {
                    // CPX supports immediate and direct operands. Comparing Y
                    // with memory still goes through TYA and CMP, defining A.
                    let index_compare = match left {
                        MirValue::Def(MirDef::Reg(MirReg::X)) => true,
                        MirValue::Def(MirDef::Reg(MirReg::Y)) => byte_constant(right).is_some(),
                        _ => false,
                    };
                    let omitted_zero_cmp = !index_compare && matches!(op, MirCompareOp::Eq | MirCompareOp::Ne)
                        && byte_constant(right) == Some(0);
                    summary.machine.flag_writes.c = !omitted_zero_cmp;
                    summary.machine.flag_clobbers.c = omitted_zero_cmp;
                    if !index_compare && *left != MirValue::Def(MirDef::Reg(MirReg::A)) {
                        summary.machine.register_writes.a = true;
                    }
                }
            } else {
                // Unselected word/Boolean recipes have logical results, not
                // a guaranteed physical comparison at this stage.
                summary.machine.conservative_register_clobbers.a = true;
                summary.machine.flag_clobbers = MirFlagSet {
                    c: true, z: true, n: true,
                    v: !matches!(op, MirCompareOp::Eq | MirCompareOp::Ne) && (*width != MirWidth::Byte || *signed),
                };
            }
            summary.removable_when_results_dead = matches!(dst, MirCondDest::Temp(_));
        }
        MirOp::CompareIndirectBytes {
            dst,
            left,
            right,
            offset,
            signed,
            ..
        }
        | MirOp::CompareIndirectWords {
            dst,
            left,
            right,
            offset,
            signed,
            ..
        } => {
            record_consumer_read(*left, &mut summary);
            record_consumer_read(*right, &mut summary);
            record_indirect_y_access(*left, *offset, &mut summary);
            summary.memory.indirect_reads = true;
            summary.memory.has_unknown_effects = true;
            set_register(&mut summary.machine.register_writes, MirReg::A);
            match dst {
                MirCondDest::Temp(temp) => {
                    summary.logical.temp_defs.push(MirTempAccess::Exact {
                        temp: *temp,
                        byte: 0,
                    });
                    summary
                        .projected_spill_writes
                        .insert(projected_temp_spill(*temp, 0));
                    summary.projected_spill_byte_writes.insert(MirSpillByte {
                        id: projected_temp_spill(*temp, 0),
                        offset: 0,
                    });
                }
                MirCondDest::Flags => {}
            }
            let word = matches!(op, MirOp::CompareIndirectWords { .. });
            let ordinary = matches!((left, right),
                (MirAddressConsumer::IndirectIndexedY(_), MirAddressConsumer::IndirectIndexedY(_)))
                && *offset <= if word { 254 } else { 255 };
            let live = !word && left.uses_live_y() && right.uses_live_y() && *offset == 0;
            if *dst == MirCondDest::Flags && !signed && (ordinary || live) {
                summary.machine.flag_writes.c = true;
                summary.machine.flag_writes.v = word;
                write_zn(&mut summary.machine.flag_writes);
            } else {
                summary.machine.register_writes = MirRegisterSet::default();
                summary.machine.conservative_register_clobbers.a = true;
                summary.machine.conservative_register_clobbers.y = true;
                summary.machine.flag_writes = MirFlagSet::default();
                summary.machine.flag_clobbers = MirFlagSet::all();
            }
            summary.removable_when_results_dead = matches!(dst, MirCondDest::Temp(_));
        }
        MirOp::CompareDirectIndexedBytes {
            dst,
            left,
            right,
            index,
            signed,
            ..
        } => {
            record_memory_read(left, &mut summary);
            record_memory_read(right, &mut summary);
            summary.memory.indirect_reads = true;
            set_register(&mut summary.machine.register_reads, *index);
            set_register(&mut summary.machine.register_writes, MirReg::A);
            match dst {
                MirCondDest::Temp(temp) => {
                    summary.logical.temp_defs.push(MirTempAccess::Exact {
                        temp: *temp,
                        byte: 0,
                    });
                    summary
                        .projected_spill_writes
                        .insert(projected_temp_spill(*temp, 0));
                    summary.projected_spill_byte_writes.insert(MirSpillByte {
                        id: projected_temp_spill(*temp, 0),
                        offset: 0,
                    });
                }
                MirCondDest::Flags => {}
            }
            if *dst == MirCondDest::Flags && !signed && matches!(index, MirReg::X | MirReg::Y) {
                summary.machine.flag_writes.c = true;
                write_zn(&mut summary.machine.flag_writes);
            } else {
                summary.machine.register_writes = MirRegisterSet::default();
                summary.machine.conservative_register_clobbers.a = true;
                summary.machine.flag_clobbers = MirFlagSet::all();
            }
            summary.removable_when_results_dead = matches!(dst, MirCondDest::Temp(_));
        }
        MirOp::PackedRealCompare { .. } => {
            for offset in 0..6 {
                record_memory_read(
                    &MirMem::FixedZeroPage(MirFixedZpSlot(0xD4 + offset)),
                    &mut summary,
                );
                record_memory_read(
                    &MirMem::FixedZeroPage(MirFixedZpSlot(0xE0 + offset)),
                    &mut summary,
                );
            }
            set_register(&mut summary.machine.register_writes, MirReg::A);
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.flag_clobbers.c = true;
            write_zn(&mut summary.machine.flag_writes);
        }
        MirOp::PackedRealCopy {
            source,
            destination,
            source_offset,
            destination_offset,
            negate,
        } => {
            record_packed_real_read(source, *source_offset, &mut summary);
            record_packed_real_write(destination, *destination_offset, &mut summary);
            if *negate {
                record_packed_real_read(destination, *destination_offset, &mut summary);
            }
            set_register(&mut summary.machine.register_writes, MirReg::A);
            summary.machine.conservative_register_clobbers.a = true;
            if matches!(source, MirAddr::Direct(_)) && matches!(destination, MirAddr::Direct(_)) {
                // The forward-overlap fallback is unrolled and preserves X.
                summary.machine.conservative_register_clobbers.x = true;
            } else {
                set_register(&mut summary.machine.register_writes, MirReg::Y);
                summary.machine.conservative_register_clobbers.y = true;
                summary.machine.flag_clobbers.c = true;
            }
            write_zn(&mut summary.machine.flag_writes);
        }
        MirOp::Call {
            target,
            abi,
            args,
            result,
            additional_results,
            effects,
            ..
        } => {
            record_call_target(target, &mut summary);
            for arg in args {
                record_value_as(&arg.value, MirTempUseKind::CallArgument, &mut summary);
            }
            for result in result.iter().chain(additional_results) {
                record_def(&result.dst, result.width, &mut summary);
            }
            apply_structured_effects(effects, false, &mut summary);
            let mut clobbers = effects.clobbers;
            merge_register_sets(&mut clobbers, abi.clobbers);
            merge_register_sets(&mut summary.machine.register_clobbers, clobbers);
            let mut preserves = effects.preserves;
            merge_register_sets(&mut preserves, abi.preserves);
            summary.machine.conservative_register_clobbers =
                incomplete_call_clobbers(clobbers, preserves);
            if clobbers.flags {
                summary.machine.flag_clobbers = MirFlagSet::all();
            }
            summary.machine.unknown_flag_or_a_effects = true;
        }
        MirOp::SArgsCapture { first_param, effects, .. } => {
            for arg in super::super::materialize::helper_args(&super::super::ir::MirRuntimeHelper::SArgs) {
                record_arg_home_read(&arg, &mut summary);
            }
            summary.memory.address_references.push(MirMem::Param { id: *first_param, offset: 0 });
            apply_structured_effects(effects, false, &mut summary);
            summary.machine.conservative_register_clobbers =
                incomplete_call_clobbers(effects.clobbers, effects.preserves);
            summary.machine.unknown_flag_or_a_effects = true;
        }
        MirOp::RuntimeHelper {
            helper,
            args,
            result,
            additional_results,
            effects,
            ..
        } => {
            for arg in args {
                record_arg_home_read(arg, &mut summary);
            }
            if let Some(home) = result {
                let width = crate::mir6502::runtime_contracts::signatures::primary_result(*helper)
                    .map_or(MirWidth::Byte, |r| r.width);
                record_typed_result_write(home, width, &mut summary);
            }
            for result in additional_results {
                record_typed_result_write(&result.home, result.width, &mut summary);
            }
            apply_structured_effects(effects, false, &mut summary);
            summary.machine.conservative_register_clobbers =
                incomplete_call_clobbers(effects.clobbers, effects.preserves);
            summary.machine.unknown_flag_or_a_effects = true;
        }
        MirOp::MaterializeAddress { consumer, value } => {
            record_value_as(value, MirTempUseKind::Address, &mut summary);
            record_consumer_write(*consumer, &mut summary);
        }
        MirOp::MaterializeIndexedAddress {
            consumer,
            base,
            index,
            scale,
        } => {
            record_consumer_write(*consumer, &mut summary);
            record_value_as(base, MirTempUseKind::Address, &mut summary);
            record_value_as(index, MirTempUseKind::Address, &mut summary);
            summary.machine.conservative_register_clobbers.a = true;
            if consumer.preserves_index_in_y() || *scale == 3 {
                set_register(&mut summary.machine.register_writes, MirReg::Y);
                summary.machine.conservative_register_clobbers.y = true;
            }
            if *scale == 3 {
                record_definite_memory_range_write(
                    &MirMem::FixedZeroPage(MirFixedZpSlot(0xAE)),
                    MirWidth::Byte,
                    &mut summary,
                );
            }
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::AdvanceAddress {
            consumer, index, ..
        } => {
            record_consumer_read(*consumer, &mut summary);
            record_consumer_write(*consumer, &mut summary);
            record_value_as(index, MirTempUseKind::Address, &mut summary);
        }
        MirOp::LoadIndirect {
            consumer,
            dst,
            offset,
        } => {
            record_consumer_read(*consumer, &mut summary);
            record_indirect_y_access(*consumer, *offset, &mut summary);
            record_def(dst, MirWidth::Byte, &mut summary);
            mark_register_result_flags(dst, &mut summary);
            summary.memory.indirect_reads = true;
            summary.memory.has_unknown_effects = true;
        }
        MirOp::StoreIndirect {
            consumer,
            src,
            offset,
        } => {
            record_consumer_read(*consumer, &mut summary);
            record_indirect_y_access(*consumer, *offset, &mut summary);
            record_value(src, &mut summary);
            summary.memory.indirect_writes = true;
            summary.memory.may_write_any = true;
            summary.memory.has_unknown_effects = true;
            summary.memory.may_write_any_compat = true;
            summary.memory.has_unknown_effects_compat = true;
        }
        MirOp::IndirectByteCompound { target, source, .. } => {
            record_consumer_read(*target, &mut summary);
            record_consumer_read(*source, &mut summary);
            record_consumer_write(*target, &mut summary);
            summary.memory.indirect_reads = true;
            summary.memory.indirect_writes = true;
            summary.memory.may_write_any = true;
            summary.memory.has_unknown_effects = true;
            summary.memory.may_write_any_compat = true;
            summary.memory.has_unknown_effects_compat = true;
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::IndirectWordCompound {
            target,
            source,
            offset,
            ..
        } => {
            record_consumer_read(*target, &mut summary);
            record_consumer_read(*source, &mut summary);
            record_consumer_write(*target, &mut summary);
            record_indirect_y_access(*target, *offset, &mut summary);
            record_definite_memory_write(
                &MirMem::FixedZeroPage(MirFixedZpSlot(0xAE)),
                &mut summary,
            );
            record_definite_memory_write(
                &MirMem::FixedZeroPage(MirFixedZpSlot(0xAF)),
                &mut summary,
            );
            summary.memory.indirect_reads = true;
            summary.memory.indirect_writes = true;
            summary.memory.may_write_any = true;
            summary.memory.has_unknown_effects = true;
            summary.memory.may_write_any_compat = true;
            summary.memory.has_unknown_effects_compat = true;
            summary.machine.conservative_register_clobbers.a = true;
            summary.machine.conservative_register_clobbers.y = true;
            summary.machine.flag_clobbers = MirFlagSet::all();
        }
        MirOp::Barrier { effects } => {
            apply_structured_effects(effects, true, &mut summary);
            summary.machine.conservative_register_clobbers = all_registers();
            summary.machine.opaque_flag_or_a_effects = true;
        }
        MirOp::MachineBlock { effects, .. } => {
            apply_structured_effects(effects, true, &mut summary);
            if effects.opaque {
                summary.machine.conservative_register_clobbers = all_registers();
                summary.machine.opaque_flag_or_a_effects = true;
            }
        }
    }

    summary.machine.flag_reads.c |= summary.machine.uses_previous_carry;
    summary
}

pub(in crate::mir6502) fn classify_terminator(
    terminator: &MirTerminator,
) -> MirTerminatorEffectSummary {
    let mut summary = MirTerminatorEffectSummary::default();
    match terminator {
        MirTerminator::Jump(edge) => {
            for arg in &edge.args {
                record_terminator_value(
                    &arg.value,
                    Some(arg.width),
                    MirTempUseKind::EdgeArgument,
                    &mut summary,
                );
            }
        }
        MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } => {
            match cond {
                MirCond::Deferred => {}
                MirCond::BoolValue(value) => record_terminator_value(
                    value,
                    None,
                    MirTempUseKind::BranchCondition,
                    &mut summary,
                ),
                MirCond::FlagTest(test) => record_flag_test(test, &mut summary.machine.flag_reads),
                MirCond::AnyFlagTest(tests) => {
                    for test in tests {
                        record_flag_test(test, &mut summary.machine.flag_reads);
                    }
                }
                MirCond::FusedCompare { flag_test, .. } => {
                    record_flag_test(flag_test, &mut summary.machine.flag_reads)
                }
            }
            summary.consumes_flags_compat =
                matches!(cond, MirCond::FlagTest(_) | MirCond::FusedCompare { .. });
            for edge in [then_edge, else_edge] {
                for arg in &edge.args {
                    record_terminator_value(
                        &arg.value,
                        Some(arg.width),
                        MirTempUseKind::EdgeArgument,
                        &mut summary,
                    );
                }
            }
        }
        MirTerminator::Return | MirTerminator::Exit | MirTerminator::Unreachable => {}
    }
    summary
}

pub(in crate::mir6502) fn classify_value(value: &MirValue) -> MirOpEffectSummary {
    let mut summary = MirOpEffectSummary::new(MirOpKind::Move);
    record_value(value, &mut summary);
    summary
}

pub(in crate::mir6502) fn count_call_target_temp_uses(
    target: &MirCallTarget,
    temp: MirTempId,
) -> usize {
    let mut summary = MirOpEffectSummary::new(MirOpKind::Call);
    record_call_target(target, &mut summary);
    summary.temp_use_count(temp)
}

fn record_terminator_value(
    value: &MirValue,
    width: Option<MirWidth>,
    kind: MirTempUseKind,
    summary: &mut MirTerminatorEffectSummary,
) {
    let value_summary = classify_typed_value(value, width);
    summary.logical.classified_temp_uses.extend(
        value_summary
            .logical
            .temp_uses
            .iter()
            .copied()
            .map(|access| MirTempUse { access, kind }),
    );
    summary
        .logical
        .temp_uses
        .extend(value_summary.logical.temp_uses);
    summary.homes.reads.extend(value_summary.homes.reads);
    summary.memory.reads.extend(value_summary.memory.reads);
    merge_register_sets(
        &mut summary.machine.register_reads,
        value_summary.machine.register_reads,
    );
    summary
        .projected_spill_reads
        .extend(value_summary.projected_spill_reads);
    summary
        .projected_spill_byte_reads
        .extend(value_summary.projected_spill_byte_reads);
}

fn classify_typed_value(value: &MirValue, width: Option<MirWidth>) -> MirOpEffectSummary {
    if matches!(width, Some(MirWidth::Byte))
        && let MirValue::Def(MirDef::VTemp(temp)) = value
    {
        let mut summary = MirOpEffectSummary::new(MirOpKind::Move);
        record_temp_use(
            MirTempAccess::Exact {
                temp: *temp,
                byte: 0,
            },
            MirTempUseKind::Operand,
            &mut summary,
        );
        summary
            .projected_spill_reads
            .insert(projected_temp_spill(*temp, 0));
        summary.projected_spill_byte_reads.insert(MirSpillByte {
            id: projected_temp_spill(*temp, 0),
            offset: 0,
        });
        summary
    } else {
        classify_value(value)
    }
}

fn record_value(value: &MirValue, summary: &mut MirOpEffectSummary) {
    record_value_as(value, MirTempUseKind::Operand, summary);
}

fn record_value_as(value: &MirValue, kind: MirTempUseKind, summary: &mut MirOpEffectSummary) {
    match value {
        MirValue::Def(MirDef::VTemp(temp)) => {
            record_temp_use(MirTempAccess::Full(*temp), kind, summary);
            summary
                .projected_spill_reads
                .insert(projected_temp_spill(*temp, 0));
            summary.projected_spill_byte_reads.insert(MirSpillByte {
                id: projected_temp_spill(*temp, 0),
                offset: 0,
            });
        }
        MirValue::Def(MirDef::VTempByte { id, byte }) => {
            record_temp_use(
                MirTempAccess::Exact {
                    temp: *id,
                    byte: *byte,
                },
                kind,
                summary,
            );
            if *byte <= 1 {
                summary
                    .projected_spill_reads
                    .insert(projected_temp_spill(*id, *byte));
                summary.projected_spill_byte_reads.insert(MirSpillByte {
                    id: projected_temp_spill(*id, *byte),
                    offset: 0,
                });
            }
        }
        MirValue::Def(MirDef::Reg(reg)) => set_register(&mut summary.machine.register_reads, *reg),
        MirValue::Word { lo, hi } => {
            record_value_as(lo, kind, summary);
            record_value_as(hi, kind, summary);
        }
        MirValue::PointerCell(mem) => record_memory_read(mem, summary),
        MirValue::StorageAddrByte { mem, .. } => {
            record_home_reference(mem, summary);
            push_unique_mem(&mut summary.memory.address_references, mem);
        }
        MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. } => {}
    }
}

fn record_temp_use(access: MirTempAccess, kind: MirTempUseKind, summary: &mut MirOpEffectSummary) {
    summary.logical.temp_uses.push(access);
    summary
        .logical
        .classified_temp_uses
        .push(MirTempUse { access, kind });
}

fn record_def(def: &MirDef, width: MirWidth, summary: &mut MirOpEffectSummary) {
    match def {
        MirDef::VTemp(temp) => {
            summary.logical.full_temp_defs_compat.insert(*temp);
            summary.logical.temp_defs.push(MirTempAccess::Exact {
                temp: *temp,
                byte: 0,
            });
            if width == MirWidth::Word {
                summary.logical.temp_defs.push(MirTempAccess::Exact {
                    temp: *temp,
                    byte: 1,
                });
            }
            summary
                .projected_spill_writes
                .insert(projected_temp_spill(*temp, 0));
            summary.projected_spill_byte_writes.insert(MirSpillByte {
                id: projected_temp_spill(*temp, 0),
                offset: 0,
            });
        }
        MirDef::VTempByte { id, byte } => {
            summary.logical.temp_defs.push(MirTempAccess::Exact {
                temp: *id,
                byte: *byte,
            });
            if *byte <= 1 {
                summary
                    .projected_spill_writes
                    .insert(projected_temp_spill(*id, *byte));
                summary.projected_spill_byte_writes.insert(MirSpillByte {
                    id: projected_temp_spill(*id, *byte),
                    offset: 0,
                });
            }
        }
        MirDef::Reg(reg) => set_register(&mut summary.machine.register_writes, *reg),
    }
}

fn record_packed_real_read(addr: &MirAddr, base_offset: u16, summary: &mut MirOpEffectSummary) {
    match addr {
        MirAddr::Direct(mem) => {
            for lane in 0..6 {
                record_memory_read(&offset_mem(mem, base_offset.saturating_add(lane)), summary);
            }
        }
        MirAddr::IndirectIndexedY { zp } => {
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(*zp)),
                summary,
            );
            summary.memory.indirect_reads = true;
        }
        MirAddr::FixedIndirectIndexedY { zp } => {
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
                summary,
            );
            summary.memory.indirect_reads = true;
        }
        _ => record_load_addr(addr, MirWidth::Byte, summary),
    }
}

fn record_aggregate_copy_read(addr: &MirAddr, size: u16, summary: &mut MirOpEffectSummary) {
    if let MirAddr::Direct(mem) = addr {
        for offset in 0..size {
            record_memory_read(&offset_mem(mem, offset), summary);
        }
    } else {
        record_load_addr(addr, MirWidth::Byte, summary);
    }
}

fn record_aggregate_copy_write(addr: &MirAddr, size: u16, summary: &mut MirOpEffectSummary) {
    if let MirAddr::Direct(mem) = addr {
        for offset in 0..size {
            record_definite_memory_write(&offset_mem(mem, offset), summary);
        }
    } else {
        record_store_addr(addr, MirWidth::Byte, summary);
    }
}

fn record_packed_real_write(addr: &MirAddr, base_offset: u16, summary: &mut MirOpEffectSummary) {
    match addr {
        MirAddr::Direct(mem) => {
            for lane in 0..6 {
                record_definite_memory_write(
                    &offset_mem(mem, base_offset.saturating_add(lane)),
                    summary,
                );
            }
        }
        MirAddr::IndirectIndexedY { zp } => {
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(*zp)),
                summary,
            );
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::FixedIndirectIndexedY { zp } => {
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
                summary,
            );
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        _ => record_store_addr(addr, MirWidth::Byte, summary),
    }
}

fn record_load_addr(addr: &MirAddr, width: MirWidth, summary: &mut MirOpEffectSummary) {
    match addr {
        MirAddr::Direct(mem) => record_memory_range_read(mem, width, summary),
        MirAddr::AbsoluteIndexedX { base: mem } => {
            set_register(&mut summary.machine.register_reads, MirReg::X);
            record_memory_read(mem, summary);
            summary.memory.indirect_reads = true;
        }
        MirAddr::AbsoluteIndexedY { base: mem } => {
            set_register(&mut summary.machine.register_reads, MirReg::Y);
            record_memory_read(mem, summary);
            summary.memory.indirect_reads = true;
        }
        MirAddr::PointerCell { ptr: mem, .. } => {
            record_memory_range_read(mem, MirWidth::Word, summary);
            summary.memory.indirect_reads = true;
        }
        MirAddr::ComputedIndex { base, index, .. } => {
            record_value_as(base, MirTempUseKind::Address, summary);
            record_value_as(index, MirTempUseKind::Address, summary);
            summary.memory.indirect_reads = true;
        }
        MirAddr::PointerIndex { ptr, index, .. } => {
            record_memory_range_read(ptr, MirWidth::Word, summary);
            record_value_as(index, MirTempUseKind::Address, summary);
            summary.memory.indirect_reads = true;
        }
        MirAddr::Deref { ptr, .. } => {
            record_value_as(ptr, MirTempUseKind::Address, summary);
            summary.memory.indirect_reads = true;
        }
        MirAddr::IndirectIndexedY { zp } => {
            set_register(&mut summary.machine.register_reads, MirReg::Y);
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(*zp)),
                summary,
            );
            summary.memory.indirect_reads = true;
        }
        MirAddr::FixedIndirectIndexedY { zp } => {
            set_register(&mut summary.machine.register_reads, MirReg::Y);
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
                summary,
            );
            summary.memory.indirect_reads = true;
        }
        MirAddr::ZeroPageIndexedX { .. } => {
            set_register(&mut summary.machine.register_reads, MirReg::X);
            summary.memory.indirect_reads = true;
        }
        MirAddr::Label(_) => {
            summary.memory.indirect_reads = true;
        }
    }
}

/// Only the ordinary pointee component can exclude a qualified hidden source
/// object. Numeric indexed destinations remain explicit ranges in the callee
/// summary and in the old and proposed layouts. The caller must still check
/// all home, pointer-pair and scratch writes.
/// This classification never narrows the operation's public memory summary.
pub(in crate::mir6502) fn writes_ordinary_pointee(op: &MirOp) -> bool {
    matches!(op,
        MirOp::Store { dst: MirAddr::Deref { .. } | MirAddr::PointerCell { .. }
            | MirAddr::PointerIndex { .. } | MirAddr::ComputedIndex { .. }
            | MirAddr::IndirectIndexedY { .. } | MirAddr::FixedIndirectIndexedY { .. }, .. }
        | MirOp::StoreIndirect { .. } | MirOp::CopyIndirectWord { .. }
        | MirOp::CopyDirectWordToIndirect { .. }
        | MirOp::IndirectWordCompound { .. })
        || matches!(op,
            MirOp::Store { dst: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base }, .. }
                if matches!(base, MirMem::Absolute(_) | MirMem::Global { .. } | MirMem::Static { .. }))
}

fn record_store_addr(addr: &MirAddr, width: MirWidth, summary: &mut MirOpEffectSummary) {
    match addr {
        MirAddr::Direct(mem) => record_definite_memory_range_write(mem, width, summary),
        MirAddr::PointerCell { ptr, .. } => {
            record_memory_range_read(ptr, MirWidth::Word, summary);
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::ComputedIndex { base, index, .. } => {
            record_value_as(base, MirTempUseKind::Address, summary);
            record_value_as(index, MirTempUseKind::Address, summary);
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::PointerIndex { ptr, index, .. } => {
            record_memory_range_read(ptr, MirWidth::Word, summary);
            record_value_as(index, MirTempUseKind::Address, summary);
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::Deref { ptr, .. } => {
            record_value_as(ptr, MirTempUseKind::Address, summary);
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::IndirectIndexedY { zp } => {
            set_register(&mut summary.machine.register_reads, MirReg::Y);
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(*zp)),
                summary,
            );
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::FixedIndirectIndexedY { zp } => {
            set_register(&mut summary.machine.register_reads, MirReg::Y);
            record_consumer_read(
                MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
                summary,
            );
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::ZeroPageIndexedX { .. } => {
            set_register(&mut summary.machine.register_reads, MirReg::X);
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::AbsoluteIndexedX { base } => {
            set_register(&mut summary.machine.register_reads, MirReg::X);
            record_home_reference(base, summary);
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::AbsoluteIndexedY { base } => {
            set_register(&mut summary.machine.register_reads, MirReg::Y);
            record_home_reference(base, summary);
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
        MirAddr::Label(_) => {
            summary.memory.indirect_writes = true;
            mark_may_write_any(summary);
        }
    }
}

fn record_call_target(target: &MirCallTarget, summary: &mut MirOpEffectSummary) {
    if let MirCallTarget::Indirect { target, .. } = target {
        record_value_as(target, MirTempUseKind::CallTarget, summary);
    }
}

fn record_memory_read(mem: &MirMem, summary: &mut MirOpEffectSummary) {
    push_unique_range(&mut summary.memory.direct_reads, mem, 1);
    push_unique_mem(&mut summary.memory.reads, mem);
    record_home_reference(mem, summary);
}

fn record_memory_range_read(mem: &MirMem, width: MirWidth, summary: &mut MirOpEffectSummary) {
    let bytes = width_bytes(width);
    push_unique_range(&mut summary.memory.direct_reads, mem, bytes);
    // Preserve the old point query while the routine-wide range query is being
    // introduced. Recipes needing both point identities add the high lane explicitly.
    push_unique_mem(&mut summary.memory.reads, mem);
    for offset in 0..bytes {
        record_home_reference(&offset_mem(mem, offset), summary);
        if let MirMem::ZeroPage(slot) = mem {
            summary.homes.reads.insert(MirHomeByte::VirtualZeroPage {
                slot: *slot,
                offset,
            });
        }
    }
}

fn record_home_reference(mem: &MirMem, summary: &mut MirOpEffectSummary) {
    push_unique_mem(&mut summary.memory.direct_references, mem);
    if let Some(home) = home_byte(mem) {
        summary.homes.reads.insert(home);
    }
    if let MirMem::Spill { id, offset } = mem {
        summary.projected_spill_reads.insert(*id);
        summary.projected_spill_byte_reads.insert(MirSpillByte {
            id: *id,
            offset: *offset,
        });
    }
}

fn record_definite_memory_write(mem: &MirMem, summary: &mut MirOpEffectSummary) {
    push_unique_range(&mut summary.memory.direct_writes, mem, 1);
    push_unique_mem(&mut summary.memory.definite_writes, mem);
    if let Some(home) = home_byte(mem) {
        summary.homes.writes.insert(home);
        summary.homes.definite_writes.insert(home);
    }
    if let MirMem::Spill { id, offset } = mem {
        summary.projected_spill_writes.insert(*id);
        summary.projected_spill_byte_writes.insert(MirSpillByte {
            id: *id,
            offset: *offset,
        });
    }
}

fn record_definite_memory_range_write(
    mem: &MirMem,
    width: MirWidth,
    summary: &mut MirOpEffectSummary,
) {
    let bytes = width_bytes(width);
    push_unique_range(&mut summary.memory.direct_writes, mem, bytes);
    push_unique_mem(&mut summary.memory.definite_writes, mem);
    for offset in 0..bytes {
        let lane = offset_mem(mem, offset);
        if let Some(home) = home_byte_at(mem, offset) {
            summary.homes.writes.insert(home);
            summary.homes.definite_writes.insert(home);
        }
        if let MirMem::Spill { id, offset } = lane {
            summary.projected_spill_writes.insert(id);
            summary
                .projected_spill_byte_writes
                .insert(MirSpillByte { id, offset });
        }
    }
}

fn record_consumer_read(consumer: MirAddressConsumer, summary: &mut MirOpEffectSummary) {
    // The pair-home projection is contiguous and cannot represent the NMOS
    // $FF/$00 fetch. Preserve uncertainty instead of publishing only $FF.
    if matches!(consumer.pointer_pair(), MirPointerPair::Fixed { lo: MirFixedZpSlot(0xff) }) {
        summary.homes.unknown_reads = true;
    }
    for (offset, mem) in consumer_mems(consumer).into_iter().enumerate() {
        push_unique_range(&mut summary.memory.direct_reads, &mem, 1);
        push_unique_mem(&mut summary.memory.reads, &mem);
        if let Some(home) = consumer_home_byte(&mem, offset as u16) {
            summary.addresses.pair_reads.insert(home);
        }
    }
}

fn record_consumer_write(consumer: MirAddressConsumer, summary: &mut MirOpEffectSummary) {
    for (offset, mem) in consumer_mems(consumer).into_iter().enumerate() {
        push_unique_range(&mut summary.memory.direct_writes, &mem, 1);
        if let Some(home) = consumer_home_byte(&mem, offset as u16) {
            summary.addresses.pair_writes.insert(home);
        }
    }
}

fn record_indirect_y_access(
    consumer: MirAddressConsumer,
    offset: u16,
    summary: &mut MirOpEffectSummary,
) {
    if !consumer.preserves_index_in_y() {
        set_register(&mut summary.machine.register_writes, MirReg::Y);
        write_zn(&mut summary.machine.flag_writes);
        return;
    }
    set_register(&mut summary.machine.register_reads, MirReg::Y);
    if offset == 1 {
        set_register(&mut summary.machine.register_writes, MirReg::Y);
        write_zn(&mut summary.machine.flag_writes);
    }
}

/// After argument setup, call homes contain the inputs consumed by the callee.
/// The retained argument values may be placeholders for already emitted stores.
/// Keep this separate from pre-materialization effects, where homes are targets.
pub(in crate::mir6502) fn classify_posthome_op(op: &MirOp) -> MirOpEffectSummary {
    let mut summary = classify_op(op);
    if let MirOp::Call { args, .. } = op {
        for arg in args {
            record_posthome_arg_read(&arg.home, arg.width, &mut summary);
        }
    }
    summary
}

fn record_posthome_arg_read(home: &MirArgHome, width: MirWidth, summary: &mut MirOpEffectSummary) {
    match home {
        MirArgHome::BytePair { lo, hi } => {
            record_posthome_arg_read(lo, MirWidth::Byte, summary);
            record_posthome_arg_read(hi, MirWidth::Byte, summary);
        }
        MirArgHome::ZeroPage(slot) => {
            record_memory_range_read(&MirMem::ZeroPage(*slot), width, summary);
        }
        MirArgHome::FixedZeroPage(slot) => {
            record_memory_range_read(&MirMem::FixedZeroPage(*slot), width, summary);
        }
        MirArgHome::Absolute(address) => {
            record_memory_range_read(&MirMem::Absolute(*address), width, summary);
            for offset in 0..width_bytes(width) {
                if let Ok(byte) = u8::try_from(address.wrapping_add(offset)) {
                    summary.homes.reads.insert(MirHomeByte::FixedZeroPage(MirFixedZpSlot(byte)));
                }
            }
        }
        home => record_arg_home_read(home, summary),
    }
}

fn record_arg_home_read(home: &MirArgHome, summary: &mut MirOpEffectSummary) {
    match home {
        MirArgHome::Reg(reg) => set_register(&mut summary.machine.register_reads, *reg),
        MirArgHome::RegisterPair { lo, hi } => {
            set_register(&mut summary.machine.register_reads, *lo);
            set_register(&mut summary.machine.register_reads, *hi);
        }
        MirArgHome::BytePair { lo, hi } => {
            record_arg_home_read(lo, summary);
            record_arg_home_read(hi, summary);
        }
        MirArgHome::ZeroPage(slot) => record_memory_read(&MirMem::ZeroPage(*slot), summary),
        MirArgHome::FixedZeroPage(slot) => {
            record_memory_read(&MirMem::FixedZeroPage(*slot), summary)
        }
        MirArgHome::Absolute(address) => record_memory_read(&MirMem::Absolute(*address), summary),
        MirArgHome::StackFrame { .. } => {
            // The helper stack base is resolved during emission, so this is not
            // an absolute address at MIR analysis time.
            summary.homes.unknown_reads = true;
            summary.memory.indirect_reads = true;
            summary.memory.has_unknown_effects = true;
        }
    }
}

fn record_typed_result_write(home: &MirResultHome, width: MirWidth, summary: &mut MirOpEffectSummary) {
    match home {
        MirResultHome::FixedZeroPage(slot) => record_definite_memory_range_write(&MirMem::FixedZeroPage(*slot), width, summary),
        MirResultHome::Absolute(address) => record_definite_memory_range_write(&MirMem::Absolute(*address), width, summary),
        MirResultHome::ZeroPage(slot) => record_definite_memory_range_write(&MirMem::ZeroPage(*slot), width, summary),
        _ => record_result_home_write(home, summary),
    }
}

fn record_result_home_write(home: &MirResultHome, summary: &mut MirOpEffectSummary) {
    match home {
        MirResultHome::Reg(reg) => set_register(&mut summary.machine.register_writes, *reg),
        MirResultHome::RegisterPair { lo, hi } => {
            set_register(&mut summary.machine.register_writes, *lo);
            set_register(&mut summary.machine.register_writes, *hi);
        }
        MirResultHome::ZeroPage(slot) => {
            record_definite_memory_write(&MirMem::ZeroPage(*slot), summary)
        }
        MirResultHome::FixedZeroPage(slot) => {
            record_definite_memory_write(&MirMem::FixedZeroPage(*slot), summary)
        }
        MirResultHome::Absolute(address) => {
            record_definite_memory_write(&MirMem::Absolute(*address), summary)
        }
        MirResultHome::ReturnSlot { .. } => {
            // The public return-slot base is assigned outside this operation.
            summary.homes.unknown_writes = true;
            summary.memory.indirect_writes = true;
            summary.memory.has_unknown_effects = true;
        }
    }
}

fn apply_structured_effects(
    effects: &MirEffects,
    opaque_is_memory_effect: bool,
    summary: &mut MirOpEffectSummary,
) {
    let has_unknown_reads = matches!(
        effects.memory_reads,
        MirMemoryEffect::Unknown | MirMemoryEffect::All
    );
    let has_unknown_writes = matches!(
        effects.memory_writes,
        MirMemoryEffect::Unknown | MirMemoryEffect::All
    );
    summary.memory.structured_reads = effects.memory_reads.clone();
    summary.memory.structured_writes = effects.memory_writes.clone();
    summary.memory.opaque = effects.opaque;
    summary.memory.indirect_reads |= effects.opaque || has_unknown_reads;
    summary.memory.indirect_writes |= effects.opaque || has_unknown_writes;
    summary.memory.has_unknown_effects = effects.opaque || has_unknown_reads || has_unknown_writes;
    summary.memory.may_write_any = effects.opaque || has_unknown_writes;
    summary.memory.has_unknown_effects_compat = (opaque_is_memory_effect && effects.opaque)
        || !matches!(effects.memory_reads, MirMemoryEffect::None)
        || !matches!(effects.memory_writes, MirMemoryEffect::None);
    summary.memory.may_write_any_compat = (opaque_is_memory_effect && effects.opaque)
        || !matches!(effects.memory_writes, MirMemoryEffect::None);
    summary.homes.unknown_reads =
        effects.opaque || structured_effect_may_alias_compiler_homes(&effects.memory_reads);
    summary.homes.unknown_writes =
        effects.opaque || structured_effect_may_alias_compiler_homes(&effects.memory_writes);
    record_structured_fixed_zp_homes(&effects.memory_reads, &mut summary.homes.reads);
    record_structured_fixed_zp_homes(&effects.memory_writes, &mut summary.homes.writes);
    merge_register_sets(&mut summary.machine.register_reads, effects.reads);
    if effects.reads.flags {
        summary.machine.flag_reads = MirFlagSet::all();
    }
    summary.machine.register_clobbers = effects.clobbers;
    if effects.clobbers.flags || effects.opaque {
        summary.machine.flag_clobbers = MirFlagSet::all();
    }
}

fn record_structured_fixed_zp_homes(effect: &MirMemoryEffect, homes: &mut BTreeSet<MirHomeByte>) {
    let MirMemoryEffect::Regions(regions) = effect else {
        return;
    };
    for region in regions
        .iter()
        .filter(|region| region.kind == MirMemoryRegionKind::ZeroPage)
    {
        let end = region.offset.saturating_add(region.size).min(0x100);
        for address in region.offset.min(0x100)..end {
            homes.insert(MirHomeByte::FixedZeroPage(MirFixedZpSlot(address as u8)));
        }
    }
}

fn structured_effect_may_alias_compiler_homes(effect: &MirMemoryEffect) -> bool {
    match effect {
        MirMemoryEffect::None => false,
        MirMemoryEffect::Unknown | MirMemoryEffect::All => true,
        // Named regions have stable identities. Zero-page regions are also
        // exact physical identities: their bytes are recorded as
        // `FixedZeroPage` homes above and reserved from virtual allocation.
        // Raw absolute ranges can still overlap laid-out globals or private
        // frame storage, so they retain the unknown-home fallback.
        MirMemoryEffect::Regions(regions) => regions
            .iter()
            .any(|region| region.kind == MirMemoryRegionKind::AbsoluteRange),
    }
}

fn mark_may_write_any(summary: &mut MirOpEffectSummary) {
    summary.memory.may_write_any = true;
    summary.memory.may_write_any_compat = true;
}

/// Emit-ready sources handled by emit_value_to_a; placement still owns the
/// actual address. Other forms need selection before physical guarantees.
fn selected_byte_value(value: &MirValue) -> bool {
    byte_constant(value).is_some() || matches!(value,
        MirValue::Def(MirDef::Reg(_)) | MirValue::PointerCell(_)
        | MirValue::StorageAddrByte { byte: 0 | 1, .. }
        | MirValue::RoutineAddrByte { byte: 0 | 1, .. })
}

fn byte_constant(value: &MirValue) -> Option<u8> {
    match value {
        MirValue::ConstU8(value) => Some(*value),
        MirValue::ConstU16(value) => u8::try_from(*value).ok(),
        _ => None,
    }
}

fn selected_byte_move(dst: &MirDef, src: &MirValue) -> bool {
    match dst {
        MirDef::Reg(MirReg::A) => selected_byte_value(src),
        MirDef::Reg(MirReg::X | MirReg::Y) => byte_constant(src).is_some() || matches!(src,
            MirValue::Def(MirDef::Reg(MirReg::A))
            | MirValue::StorageAddrByte { byte: 0 | 1, .. }
            | MirValue::RoutineAddrByte { byte: 0 | 1, .. }),
        _ => false,
    }
}

fn possible_register_result(dst: &MirDef, summary: &mut MirOpEffectSummary) {
    if let MirDef::Reg(reg) = dst {
        summary.machine.register_writes = MirRegisterSet::default();
        set_register(&mut summary.machine.conservative_register_clobbers, *reg);
        write_zn(&mut summary.machine.flag_clobbers);
    }
}

fn mark_register_result_flags(def: &MirDef, summary: &mut MirOpEffectSummary) {
    if matches!(def, MirDef::Reg(_)) {
        write_zn(&mut summary.machine.flag_writes);
    }
}

fn record_binary_flags(op: MirBinaryOp, flags: &mut MirFlagSet) {
    write_zn(flags);
    if matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub) {
        flags.c = true;
        flags.v = true;
    } else if matches!(op, MirBinaryOp::Lsh | MirBinaryOp::Rsh) {
        flags.c = true;
    }
}

fn record_flag_test(test: &MirFlagTest, flags: &mut MirFlagSet) {
    flags.insert(tested_flag(test));
}

pub(in crate::mir6502) fn tested_flag(test: &MirFlagTest) -> MirFlag {
    match test {
        MirFlagTest::CSet | MirFlagTest::CClear => MirFlag::C,
        MirFlagTest::ZSet | MirFlagTest::ZClear => MirFlag::Z,
        MirFlagTest::NSet | MirFlagTest::NClear => MirFlag::N,
        MirFlagTest::VSet | MirFlagTest::VClear => MirFlag::V,
    }
}

fn write_zn(flags: &mut MirFlagSet) {
    flags.z = true;
    flags.n = true;
}

fn home_byte(mem: &MirMem) -> Option<MirHomeByte> {
    match mem {
        MirMem::Spill { id, offset } => Some(MirHomeByte::Spill {
            id: *id,
            offset: *offset,
        }),
        MirMem::ZeroPage(slot) => Some(MirHomeByte::VirtualZeroPage {
            slot: *slot,
            offset: 0,
        }),
        MirMem::FixedZeroPage(slot) => Some(MirHomeByte::FixedZeroPage(*slot)),
        MirMem::Absolute(_)
        | MirMem::Static { .. }
        | MirMem::Global { .. }
        | MirMem::Local { .. }
        | MirMem::Param { .. } => None,
    }
}

fn home_byte_at(mem: &MirMem, offset: u16) -> Option<MirHomeByte> {
    match mem {
        MirMem::ZeroPage(slot) => Some(MirHomeByte::VirtualZeroPage {
            slot: *slot,
            offset,
        }),
        _ => home_byte(&offset_mem(mem, offset)),
    }
}

fn consumer_home_byte(mem: &MirMem, offset: u16) -> Option<MirHomeByte> {
    // Fixed pair memory operands already designate their individual bytes;
    // virtual pair operands share an allocation identity and need byte offsets.
    match mem {
        MirMem::ZeroPage(_) => home_byte_at(mem, offset),
        _ => home_byte(mem),
    }
}

fn consumer_mems(consumer: MirAddressConsumer) -> [MirMem; 2] {
    match consumer.pointer_pair() {
        MirPointerPair::Virtual(slot) => [MirMem::ZeroPage(slot), MirMem::ZeroPage(slot)],
        MirPointerPair::Fixed { lo } => [
            MirMem::FixedZeroPage(lo),
            MirMem::FixedZeroPage(MirFixedZpSlot(lo.0.saturating_add(1))),
        ],
    }
}

fn projected_temp_spill(temp: MirTempId, byte: u8) -> MirSpillId {
    MirSpillId(temp.0.saturating_mul(2).saturating_add(u32::from(byte)))
}

fn offset_mem(mem: &MirMem, delta: u16) -> MirMem {
    match mem {
        MirMem::Absolute(address) => MirMem::Absolute(address.saturating_add(delta)),
        MirMem::Static { id, offset } => MirMem::Static {
            id: *id,
            offset: offset.saturating_add(delta),
        },
        MirMem::Global { id, offset } => MirMem::Global {
            id: *id,
            offset: offset.saturating_add(delta),
        },
        MirMem::Local { id, offset } => MirMem::Local {
            id: *id,
            offset: offset.saturating_add(delta),
        },
        MirMem::Param { id, offset } => MirMem::Param {
            id: *id,
            offset: offset.saturating_add(delta),
        },
        MirMem::Spill { id, offset } => MirMem::Spill {
            id: *id,
            offset: offset.saturating_add(delta),
        },
        MirMem::ZeroPage(slot) => MirMem::ZeroPage(*slot),
        MirMem::FixedZeroPage(slot) => {
            MirMem::FixedZeroPage(MirFixedZpSlot(slot.0.saturating_add(delta as u8)))
        }
    }
}

fn push_unique_mem(mems: &mut EffectList<MirMem>, mem: &MirMem) {
    if !mems.iter().any(|existing| existing == mem) {
        mems.push(mem.clone());
    }
}

fn push_unique_range(ranges: &mut EffectList<MirMemoryRange>, base: &MirMem, bytes: u16) {
    let range = MirMemoryRange {
        base: base.clone(),
        bytes,
    };
    if !ranges.iter().any(|existing| existing == &range) {
        ranges.push(range);
    }
}

fn width_bytes(width: MirWidth) -> u16 {
    match width {
        MirWidth::Byte => 1,
        MirWidth::Word => 2,
    }
}

fn set_register(registers: &mut MirRegisterSet, reg: MirReg) {
    match reg {
        MirReg::A => registers.a = true,
        MirReg::X => registers.x = true,
        MirReg::Y => registers.y = true,
    }
}

fn register_set_contains(registers: MirRegisterSet, reg: MirReg) -> bool {
    match reg {
        MirReg::A => registers.a,
        MirReg::X => registers.x,
        MirReg::Y => registers.y,
    }
}

fn merge_register_sets(into: &mut MirRegisterSet, other: MirRegisterSet) {
    into.a |= other.a;
    into.x |= other.x;
    into.y |= other.y;
    into.flags |= other.flags;
    into.sp |= other.sp;
}

fn all_registers() -> MirRegisterSet {
    MirRegisterSet {
        a: true,
        x: true,
        y: true,
        flags: true,
        sp: true,
    }
}

fn incomplete_call_clobbers(clobbers: MirRegisterSet, preserves: MirRegisterSet) -> MirRegisterSet {
    MirRegisterSet {
        a: !clobbers.a && !preserves.a,
        x: !clobbers.x && !preserves.x,
        y: !clobbers.y && !preserves.y,
        flags: !clobbers.flags && !preserves.flags,
        // A call's transient stack use is balanced at its MIR boundary unless
        // the structured effects explicitly say that SP is clobbered.
        sp: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::{
        MirBlockId, MirCallAbi, MirCallArg, MirCallResult, MirCarryOut, MirCompareOp, MirEdge,
        MirEdgeArg, MirMachineBlockId, MirOpRef, MirRuntimeHelper, MirUnaryOp, MirUpdateOp,
        RoutineId,
    };

    #[test]
    fn possible_machine_changes_include_clobbers_without_claiming_definitions() {
        let mut effects = MirMachineEffects {
            register_writes: MirRegisterSet { a: true, ..Default::default() },
            register_clobbers: MirRegisterSet { x: true, ..Default::default() },
            conservative_register_clobbers: MirRegisterSet { y: true, ..Default::default() },
            flag_writes: MirFlagSet { z: true, n: true, ..Default::default() },
            flag_clobbers: MirFlagSet { c: true, ..Default::default() },
            ..Default::default()
        };
        let possible = effects.possible_register_writes();
        assert!(possible.a && possible.x && possible.y);
        assert!(!effects.register_writes.x && !effects.register_writes.y);
        assert_eq!(effects.possible_flag_writes(), MirFlagSet {
            c: true, z: true, n: true, v: false,
        });
        assert!(!effects.flag_writes.c);
        effects.unknown_flag_or_a_effects = true;
        assert_eq!(effects.possible_flag_writes(), MirFlagSet::all());
        let opaque = classify_op(&MirOp::Barrier { effects: MirEffects::default() });
        assert_eq!(opaque.machine.possible_flag_writes(), MirFlagSet::all());
        assert!(opaque.may_clobber_reg_compat(MirReg::A));
    }

    fn temp(id: u32) -> MirDef {
        MirDef::VTemp(MirTempId(id))
    }

    fn temp_value(id: u32) -> MirValue {
        MirValue::Def(temp(id))
    }

    fn spill(id: u32, offset: u16) -> MirMem {
        MirMem::Spill {
            id: MirSpillId(id),
            offset,
        }
    }

    fn consumer() -> MirAddressConsumer {
        MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0x90),
        })
    }

    fn opaque_effects() -> MirEffects {
        MirEffects {
            memory_reads: MirMemoryEffect::None,
            memory_writes: MirMemoryEffect::None,
            opaque: true,
            ..MirEffects::default()
        }
    }

    fn call_abi() -> MirCallAbi {
        MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        }
    }

    #[test]
    fn sign_mask_defines_flags_without_consuming_incoming_carry() {
        let effects = classify_op(&MirOp::Unary {
            op: crate::mir6502::ir::MirUnaryOp::SignMask,
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        assert_eq!(effects.machine.flag_writes, MirFlagSet::all());
        assert!(effects.machine.flag_writes.c);
        assert!(effects.machine.flag_writes.v);
        assert!(!effects.machine.uses_previous_carry);
    }

    #[test]
    fn every_operation_family_has_an_explicit_effect_classification() {
        let operations = vec![
            (
                MirOpKind::ComputeAddress,
                MirOp::ComputeAddress {
                    dst: temp(1), base: temp_value(2), index: Some(temp_value(3)),
                    elem_size: 256, offset: 38,
                },
            ),
            (
                MirOpKind::LoadImm,
                MirOp::LoadImm {
                    dst: temp(1),
                    value: 1,
                    width: MirWidth::Byte,
                },
            ),
            (
                MirOpKind::ReadVolatileByte,
                MirOp::ReadVolatileByte { source: MirMem::Absolute(0xd20f) },
            ),
            (
                MirOpKind::WriteVolatileByte,
                MirOp::WriteVolatileByte { destination: MirMem::Absolute(0x4d), source: MirReg::A },
            ),
            (
                MirOpKind::Load,
                MirOp::Load {
                    dst: temp(1),
                    src: MirAddr::Direct(spill(1, 0)),
                    width: MirWidth::Byte,
                },
            ),
            (
                MirOpKind::Store,
                MirOp::Store {
                    dst: MirAddr::Direct(spill(1, 0)),
                    src: temp_value(2),
                    width: MirWidth::Byte,
                },
            ),
            (
                MirOpKind::Move,
                MirOp::Move {
                    dst: temp(1),
                    src: temp_value(2),
                    width: MirWidth::Byte,
                },
            ),
            (
                MirOpKind::LeaAddr,
                MirOp::LeaAddr {
                    dst: temp(1),
                    target: MirMem::Absolute(0x4000),
                    width: MirWidth::Word,
                },
            ),
            (
                MirOpKind::Extend,
                MirOp::Extend {
                    dst: temp(1),
                    src: temp_value(2),
                    from_width: MirWidth::Byte,
                    to_width: MirWidth::Word,
                    signed: false,
                },
            ),
            (
                MirOpKind::Truncate,
                MirOp::Truncate {
                    dst: temp(1),
                    src: temp_value(2),
                    from_width: MirWidth::Word,
                    to_width: MirWidth::Byte,
                },
            ),
            (
                MirOpKind::Unary,
                MirOp::Unary {
                    op: MirUnaryOp::Neg,
                    dst: temp(1),
                    src: temp_value(2),
                    width: MirWidth::Byte,
                },
            ),
            (
                MirOpKind::Binary,
                MirOp::Binary {
                    op: MirBinaryOp::Add,
                    dst: temp(1),
                    left: temp_value(2),
                    right: MirValue::ConstU8(1),
                    width: MirWidth::Byte,
                    carry_in: Some(MirCarryIn::Clear),
                    carry_out: MirCarryOut::Ignore,
                },
            ),
            (
                MirOpKind::UpdateMem,
                MirOp::UpdateMem {
                    op: MirUpdateOp::Inc,
                    mem: spill(1, 0),
                    width: MirWidth::Byte,
                },
            ),
            (
                MirOpKind::UpdateIndexedMem,
                MirOp::UpdateIndexedMem {
                    op: MirUpdateOp::Inc,
                    base: MirMem::Absolute(0x4000),
                },
            ),
            (
                MirOpKind::AddByteToWordMem,
                MirOp::AddByteToWordMem {
                    low: crate::mir6502::MirWordLowInput::Memory,
                    mem: spill(1, 0),
                    value: temp_value(2),
                },
            ),
            (
                MirOpKind::SubByteFromWordMem,
                MirOp::SubByteFromWordMem {
                    mem: spill(1, 0),
                    value: temp_value(2),
                },
            ),
            (
                MirOpKind::Compare,
                MirOp::Compare {
                    dst: MirCondDest::Flags,
                    op: MirCompareOp::Eq,
                    left: temp_value(1),
                    right: MirValue::ConstU8(0),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ),
            (
                MirOpKind::CompareIndirectBytes,
                MirOp::CompareIndirectBytes {
                    dst: MirCondDest::Flags,
                    op: MirCompareOp::Eq,
                    left: consumer(),
                    right: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0x92),
                    }),
                    offset: 0,
                    signed: false,
                },
            ),
            (
                MirOpKind::PackedRealCompare,
                MirOp::PackedRealCompare {
                    op: MirCompareOp::Lt,
                },
            ),
            (
                MirOpKind::PackedRealCopy,
                MirOp::PackedRealCopy {
                    source: MirAddr::Direct(spill(1, 0)),
                    destination: MirAddr::Direct(spill(2, 0)),
                    source_offset: 0,
                    destination_offset: 0,
                    negate: false,
                },
            ),
            (
                MirOpKind::Call,
                MirOp::Call {
                    additional_results: Vec::new(),
                    target: MirCallTarget::Indirect {
                        target: temp_value(1),
                        width: MirWidth::Word,
                    },
                    abi: call_abi(),
                    args: vec![MirCallArg {
                        value: temp_value(2),
                        width: MirWidth::Byte,
                        home: MirArgHome::Reg(MirReg::A),
                    }],
                    result: Some(MirCallResult {
                        dst: MirDef::Reg(MirReg::A),
                        width: MirWidth::Byte,
                        home: MirResultHome::Reg(MirReg::A),
                    }),
                    effects: MirEffects::default(),
                },
            ),
            (
                MirOpKind::RuntimeHelper,
                MirOp::RuntimeHelper {
                    factor: None,
                    additional_results: Vec::new(),
                    helper: MirRuntimeHelper::Mul,
                    args: vec![MirArgHome::FixedZeroPage(MirFixedZpSlot(0x80))],
                    result: Some(MirResultHome::FixedZeroPage(MirFixedZpSlot(0x82))),
                    effects: MirEffects::default(),
                },
            ),
            (
                MirOpKind::MaterializeAddress,
                MirOp::MaterializeAddress {
                    consumer: consumer(),
                    value: temp_value(1),
                },
            ),
            (
                MirOpKind::MaterializeIndexedAddress,
                MirOp::MaterializeIndexedAddress {
                    consumer: consumer(),
                    base: temp_value(1),
                    index: temp_value(2),
                    scale: 2,
                },
            ),
            (
                MirOpKind::AdvanceAddress,
                MirOp::AdvanceAddress {
                    consumer: consumer(),
                    index: temp_value(1),
                    scale: 2,
                },
            ),
            (
                MirOpKind::LoadIndirect,
                MirOp::LoadIndirect {
                    consumer: consumer(),
                    dst: temp(1),
                    offset: 0,
                },
            ),
            (
                MirOpKind::StoreIndirect,
                MirOp::StoreIndirect {
                    consumer: consumer(),
                    src: temp_value(1),
                    offset: 0,
                },
            ),
            (
                MirOpKind::CopyDirectWordToIndirect,
                MirOp::CopyDirectWordToIndirect {
                    source: spill(1, 0),
                    destination: consumer(),
                    destination_offset: 0,
                },
            ),
            (
                MirOpKind::CopyIndirectBytesToFixedZp,
                MirOp::CopyIndirectBytesToFixedZp {
                    source: consumer(),
                    source_offset: 0,
                    destinations: vec![MirFixedZpSlot(0xA4), MirFixedZpSlot(0xA5)],
                },
            ),
            (
                MirOpKind::AbsoluteWordSubToIndirect,
                MirOp::AbsoluteWordSubToIndirect {
                    source: MirMem::Absolute(0x4000),
                    rhs: spill(1, 0),
                    destination: consumer(),
                    destination_offset: 0,
                },
            ),
            (
                MirOpKind::IndirectByteCompound,
                MirOp::IndirectByteCompound {
                    op: MirBinaryOp::Add,
                    target: consumer(),
                    source: consumer(),
                    offset: 0,
                },
            ),
            (
                MirOpKind::IndirectWordCompound,
                MirOp::IndirectWordCompound {
                    op: MirBinaryOp::Add,
                    target: consumer(),
                    source: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0x92),
                    }),
                    offset: 0,
                },
            ),
            (
                MirOpKind::Barrier,
                MirOp::Barrier {
                    effects: opaque_effects(),
                },
            ),
            (
                MirOpKind::MachineBlock,
                MirOp::MachineBlock {
                    id: MirMachineBlockId(1),
                    effects: opaque_effects(),
                },
            ),
        ];

        assert_eq!(operations.len(), 34);
        for (expected, operation) in operations {
            let base = classify_op(&operation);
            assert_eq!(base.kind, expected, "{operation:?}");
            assert_eq!(base, list::using_vectors(|| classify_op(&operation)));
            assert_eq!(
                classify_posthome_op(&operation),
                list::using_vectors(|| classify_posthome_op(&operation))
            );
        }
    }

    #[test]
    fn memory_ranges_preserve_overlaps_and_distinguish_widths() {
        let mut ranges = EffectList::default();
        for (addr, width) in [(0x4000, 2), (0x4000, 2), (0x4001, 1), (0x4000, 1), (0x4001, 1)] {
            push_unique_range(&mut ranges, &MirMem::Absolute(addr), width);
        }
        let expected = [(0x4000, 2), (0x4001, 1), (0x4000, 1)]
            .map(|(addr, bytes)| MirMemoryRange { base: MirMem::Absolute(addr), bytes });
        assert_eq!(ranges.as_slice(), expected);
        assert_eq!(ranges.into_iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn memory_effect_lists_preserve_first_occurrence_across_overflow() {
        let mut refs = EffectList::default();
        for n in [1, 1, 2, 1, 3, 2, 4, 4] {
            push_unique_mem(&mut refs, &MirMem::Absolute(n));
        }
        let expected = [1, 2, 3, 4].map(MirMem::Absolute);
        assert_eq!(refs.as_slice(), expected);
        assert_eq!(refs.clone().into_iter().collect::<Vec<_>>(), expected);

        let op = MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(0)),
            abi: call_abi(),
            args: [1, 2, 1, 3, 4, 5, 6].map(|slot| MirCallArg {
                home: MirArgHome::FixedZeroPage(MirFixedZpSlot(slot)),
                width: MirWidth::Word,
                value: MirValue::ConstU16(0),
            }).to_vec(),
            result: None,
            effects: MirEffects::default(),
        };
        let effects = classify_posthome_op(&op);
        assert!(effects.memory.reads.len() > 2);
        assert_eq!(effects, list::using_vectors(|| classify_posthome_op(&op)));
    }

    #[test]
    fn indexed_logic_reads_x_and_preserves_carry_and_overflow() {
        for op in [MirBinaryOp::And, MirBinaryOp::Or] {
            let effects = classify_op(&MirOp::BinaryDirectIndexedByte {
                op,
                source: MirByteIndexedSource::Absolute {
                    base: MirMem::Absolute(0x4000), index: MirReg::X,
                },
                carry_in: None, carry_out: MirCarryOut::Ignore,
            });
            assert_eq!(effects.memory.direct_reads.len(), 1);
            let m = effects.machine;
            assert!(m.register_reads.a && m.register_reads.x && !m.register_reads.y);
            assert!(m.register_writes.a && !m.register_writes.x && !m.register_writes.y);
            assert!(m.flag_writes.n && m.flag_writes.z);
            assert!(!m.uses_previous_carry && !m.flag_writes.c && !m.flag_writes.v);
        }
    }

    #[test]
    fn direct_indexed_byte_binary_reads_a_index_and_memory_and_writes_a_and_flags() {
        let source = MirMem::Global {
            id: crate::nir::SymbolId(3),
            offset: 31,
        };
        let effects = classify_op(&MirOp::BinaryDirectIndexedByte {
            op: MirBinaryOp::Add,
            source: MirByteIndexedSource::Absolute {
                base: source.clone(),
                index: MirReg::Y,
            },
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        });

        assert!(
            effects
                .memory
                .direct_reads
                .iter()
                .any(|range| { range.base == source && range.bytes == 1 })
        );
        assert!(effects.machine.register_reads.a);
        assert!(effects.machine.register_reads.y);
        assert!(effects.machine.register_writes.a);
        assert!(effects.machine.flag_writes.c);
        assert!(effects.machine.flag_writes.z);
        assert!(effects.machine.flag_writes.n);
        assert!(effects.machine.flag_writes.v);
    }

    #[test]
    fn fixed_indirect_byte_binary_reads_pointer_pair_y_and_unknown_memory() {
        let effects = classify_op(&MirOp::BinaryDirectIndexedByte {
            op: MirBinaryOp::Add,
            source: MirByteIndexedSource::FixedIndirectY {
                zp: MirFixedZpSlot(0xF0),
            },
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        });

        for slot in 0xF0..=0xF1 {
            assert!(
                effects
                    .addresses
                    .pair_reads
                    .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        assert!(effects.memory.indirect_reads);
        assert!(effects.machine.register_reads.a);
        assert!(effects.machine.register_reads.y);
        assert!(effects.machine.register_writes.a);
    }

    #[test]
    fn direct_to_indirect_word_copy_records_source_destination_and_machine_effects() {
        let source = spill(3, 0);
        let effects = classify_op(&MirOp::CopyDirectWordToIndirect {
            source: source.clone(),
            destination: consumer(),
            destination_offset: 2,
        });

        assert!(effects.memory.reads(&source));
        assert!(effects.memory.reads(&offset_mem(&source, 1)));
        for slot in 0x90..=0x91 {
            assert!(
                effects
                    .addresses
                    .pair_reads
                    .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        assert!(effects.memory.indirect_writes);
        assert!(effects.may_clobber_reg_compat(MirReg::A));
        assert!(effects.may_clobber_reg_compat(MirReg::X));
        assert!(effects.may_clobber_reg_compat(MirReg::Y));
        assert!(effects.machine.flag_clobbers == MirFlagSet::all());
    }

    #[test]
    fn indirect_byte_range_records_source_fixed_writes_and_exact_machine_effects() {
        let effects = classify_op(&MirOp::CopyIndirectBytesToFixedZp {
            source: consumer(),
            source_offset: 0,
            destinations: vec![MirFixedZpSlot(0xA4), MirFixedZpSlot(0xA5)],
        });

        assert!(effects.memory.indirect_reads);
        for slot in 0x90..=0x91 {
            assert!(
                effects
                    .addresses
                    .pair_reads
                    .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        for slot in 0xA4..=0xA5 {
            assert!(
                effects
                    .memory
                    .definitely_writes(&MirMem::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        assert!(effects.may_clobber_reg_compat(MirReg::A));
        assert!(effects.may_clobber_reg_compat(MirReg::Y));
        assert!(!effects.may_clobber_reg_compat(MirReg::X));
        assert!(effects.machine.flag_clobbers.z);
        assert!(effects.machine.flag_clobbers.n);
        assert!(!effects.machine.flag_clobbers.c);
        assert!(!effects.machine.flag_clobbers.v);
    }

    #[test]
    fn ordered_absolute_subtraction_records_all_reads_before_unknown_write() {
        let source = MirMem::Absolute(0x4000);
        let rhs = spill(3, 0);
        let effects = classify_op(&MirOp::AbsoluteWordSubToIndirect {
            source: source.clone(),
            rhs: rhs.clone(),
            destination: consumer(),
            destination_offset: 2,
        });

        for mem in [
            source.clone(),
            offset_mem(&source, 1),
            rhs.clone(),
            offset_mem(&rhs, 1),
        ] {
            assert!(effects.memory.reads(&mem), "missing read of {mem:?}");
        }
        assert!(effects.memory.indirect_writes);
        assert!(effects.memory.may_write_any);
        assert!(effects.may_clobber_reg_compat(MirReg::A));
        assert!(effects.may_clobber_reg_compat(MirReg::X));
        assert!(effects.may_clobber_reg_compat(MirReg::Y));
        assert_eq!(effects.machine.flag_clobbers, MirFlagSet::all());
    }

    #[test]
    fn direct_packed_real_copy_records_all_six_lanes_and_clobbers_x() {
        let source = spill(3, 4);
        let destination = spill(7, 2);
        let effects = classify_op(&MirOp::PackedRealCopy {
            source: MirAddr::Direct(source.clone()),
            destination: MirAddr::Direct(destination.clone()),
            source_offset: 0,
            destination_offset: 0,
            negate: true,
        });

        for lane in 0..6 {
            assert!(effects.memory.reads(&offset_mem(&source, lane)));
            assert!(
                effects
                    .memory
                    .definitely_writes(&offset_mem(&destination, lane))
            );
            assert!(effects.memory.reads(&offset_mem(&destination, lane)));
        }
        assert!(effects.may_clobber_reg_compat(MirReg::A));
        assert!(effects.may_clobber_reg_compat(MirReg::X));
        assert!(!effects.may_clobber_reg_compat(MirReg::Y));
        assert!(effects.machine.flag_writes.z);
        assert!(effects.machine.flag_writes.n);
        assert!(!effects.machine.flag_clobbers.c);
        assert!(!effects.machine.flag_clobbers.v);
    }

    #[test]
    fn indirect_packed_real_copy_preserves_x_and_clobbers_y() {
        let effects = classify_op(&MirOp::PackedRealCopy {
            source: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xAC),
            },
            destination: MirAddr::Direct(spill(7, 0)),
            source_offset: 0,
            destination_offset: 0,
            negate: false,
        });

        assert!(effects.may_clobber_reg_compat(MirReg::A));
        assert!(!effects.may_clobber_reg_compat(MirReg::X));
        assert!(effects.may_clobber_reg_compat(MirReg::Y));
        assert!(effects.memory.indirect_reads);
        assert!(effects.machine.flag_clobbers.c);
        assert!(!effects.machine.flag_clobbers.v);
    }

    #[test]
    fn indirect_word_compound_records_pointer_scratch_and_machine_effects() {
        let target = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAA),
        });
        let source = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        let effects = classify_op(&MirOp::IndirectWordCompound {
            op: MirBinaryOp::Add,
            target,
            source,
            offset: 7,
        });

        for slot in 0xAA..=0xAD {
            assert!(
                effects
                    .addresses
                    .pair_reads
                    .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        for slot in 0xAE..=0xAF {
            assert!(
                effects
                    .homes
                    .writes
                    .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)))
            );
            assert!(
                effects
                    .memory
                    .definitely_writes(&MirMem::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        assert!(effects.memory.indirect_reads);
        assert!(effects.memory.indirect_writes);
        assert!(effects.may_clobber_reg_compat(MirReg::A));
        assert!(effects.may_clobber_reg_compat(MirReg::Y));
        assert!(effects.machine.flag_clobbers.c);
        assert!(effects.machine.flag_clobbers.z);
        assert!(effects.machine.flag_clobbers.n);
    }

    #[test]
    fn dual_indirect_compare_records_both_pointer_reads_and_machine_clobbers() {
        let right = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0x92),
        });
        let effects = classify_op(&MirOp::CompareIndirectBytes {
            dst: MirCondDest::Temp(MirTempId(7)),
            op: MirCompareOp::Ne,
            left: consumer(),
            right,
            offset: 3,
            signed: false,
        });

        for slot in 0x90..=0x93 {
            assert!(
                effects
                    .addresses
                    .pair_reads
                    .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        assert!(effects.memory.indirect_reads);
        assert!(effects.memory.has_unknown_effects);
        assert!(!effects.writes_reg(MirReg::A));
        assert!(effects.machine.possible_register_writes().a);
        assert!(!effects.writes_reg(MirReg::Y));
        assert!(effects.machine.possible_register_writes().y);
        assert!(effects.machine.possible_flag_writes().c);
        assert!(effects.machine.possible_flag_writes().z);
        assert!(effects.machine.possible_flag_writes().n);
        assert!(
            effects
                .logical
                .temp_defs
                .iter()
                .any(|access| access.temp() == MirTempId(7))
        );
    }

    #[test]
    fn packed_real_compare_reads_both_fpp_operands_and_clobbers_a_and_flags() {
        let effects = classify_op(&MirOp::PackedRealCompare {
            op: MirCompareOp::Lt,
        });

        for slot in 0xD4..=0xD9 {
            assert!(
                effects
                    .memory
                    .reads(&MirMem::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        for slot in 0xE0..=0xE5 {
            assert!(
                effects
                    .memory
                    .reads(&MirMem::FixedZeroPage(MirFixedZpSlot(slot)))
            );
        }
        assert!(effects.writes_reg(MirReg::A));
        assert!(effects.machine.flag_writes.z);
        assert!(effects.machine.flag_writes.n);
        assert!(effects.machine.flag_clobbers.c);
        assert!(effects.memory.definite_writes.is_empty());
    }

    #[test]
    fn finite_may_writes_do_not_erase_explicit_helper_result_definitions() {
        use crate::mir6502::ir::{MirHelperResult, MirMemoryRegion};

        for memory_writes in [
            MirMemoryEffect::Regions(vec![MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage,
                offset: 0xc4,
                size: 4,
            }]),
            MirMemoryEffect::Unknown,
        ] {
            let effects = classify_op(&MirOp::RuntimeHelper {
                factor: None,
                helper: MirRuntimeHelper::Mul32,
                args: crate::mir6502::materialize::helper_args(&MirRuntimeHelper::Mul32),
                result: Some(MirResultHome::FixedZeroPage(MirFixedZpSlot(0xc4))),
                additional_results: vec![MirHelperResult {
                    home: MirResultHome::FixedZeroPage(MirFixedZpSlot(0xc6)),
                    width: MirWidth::Word,
                }],
                effects: MirEffects {
                    memory_writes: memory_writes.clone(),
                    ..MirEffects::default()
                },
            });
            assert_eq!(
                effects.homes.definite_writes,
                [0xc4, 0xc5, 0xc6, 0xc7]
                    .map(|slot| MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)))
                    .into_iter()
                    .collect()
            );
            assert!(
                effects
                    .homes
                    .definite_writes
                    .is_subset(&effects.homes.writes)
            );
            assert_eq!(effects.memory.structured_writes, memory_writes);
            if matches!(memory_writes, MirMemoryEffect::Unknown) {
                assert!(effects.homes.unknown_writes);
            } else {
                assert!(
                    effects
                        .homes
                        .writes
                        .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xc5)))
                );
            }
        }
    }

    #[test]
    fn fixed_volatile_read_has_exact_bus_and_machine_effects_even_if_dead() {
        let source = MirMem::Absolute(0xd20f);
        let effects = classify_op(&MirOp::ReadVolatileByte { source: source.clone() });
        assert_eq!(effects.memory.direct_reads.as_slice(), [MirMemoryRange { base: source, bytes: 1 }]);
        assert!(effects.memory.direct_writes.is_empty());
        assert!(!effects.memory.may_write_any);
        assert!(!effects.memory.opaque);
        assert!(!effects.memory.has_unknown_effects);
        assert!(effects.memory.blocks_motion());
        assert!(!effects.removable_when_results_dead);
        assert_eq!(effects.machine.register_writes, MirRegisterSet { a: true, ..Default::default() });
        assert_eq!(effects.machine.flag_writes, MirFlagSet { n: true, z: true, ..Default::default() });
    }

    #[test]
    fn fixed_volatile_store_has_one_write_and_keeps_its_ordering_boundary() {
        let destination = MirMem::Absolute(0x4d);
        let effects = classify_op(&MirOp::WriteVolatileByte { destination: destination.clone(), source: MirReg::A });
        assert_eq!(effects.memory.direct_writes.as_slice(), [MirMemoryRange { base: destination, bytes: 1 }]);
        assert!(effects.memory.direct_reads.is_empty());
        assert!(!effects.memory.may_write_any);
        assert!(!effects.memory.opaque);
        assert!(effects.memory.blocks_motion());
        assert!(effects.memory.may_write_compat(&MirMem::Absolute(0x600)));
        assert!(!effects.removable_when_results_dead);
        assert_eq!(effects.machine.register_reads, MirRegisterSet { a: true, ..Default::default() });
        assert_eq!(effects.machine.flag_writes, MirFlagSet::default());
    }

    #[test]
    fn ordered_absolute_stores_read_only_the_selected_register_and_preserve_flags() {
        for source in [MirReg::A, MirReg::X, MirReg::Y] {
            let effects = classify_op(&MirOp::WriteVolatileByte {
                destination: MirMem::Absolute(0x700),
                source,
            });
            for reg in [MirReg::A, MirReg::X, MirReg::Y] {
                assert_eq!(effects.reads_reg(reg), reg == source);
            }
            assert!(effects.memory.blocks_motion());
            assert!(effects.memory.may_write_compat(&MirMem::Absolute(0x600)));
            assert_eq!(effects.machine.register_writes, MirRegisterSet::default());
            assert_eq!(effects.machine.flag_writes, MirFlagSet::default());
        }
    }

    #[test]
    fn effects_distinguish_logical_homes_memory_and_machine_state() {
        let store = classify_op(&MirOp::Store {
            dst: MirAddr::Direct(spill(7, 3)),
            src: MirValue::Word {
                lo: Box::new(temp_value(4)),
                hi: Box::new(MirValue::Def(MirDef::Reg(MirReg::X))),
            },
            width: MirWidth::Word,
        });
        assert!(store.uses_temp(MirTempId(4)));
        assert!(store.reads_reg(MirReg::X));
        assert!(store.memory.definitely_writes(&spill(7, 3)));
        assert_eq!(
            store.memory.direct_writes.as_slice(),
            [MirMemoryRange {
                base: spill(7, 3),
                bytes: 2,
            }]
        );
        assert!(store.homes.writes.contains(&MirHomeByte::Spill {
            id: MirSpillId(7),
            offset: 3,
        }));
        assert!(store.homes.writes.contains(&MirHomeByte::Spill {
            id: MirSpillId(7),
            offset: 4,
        }));
        assert_eq!(store.homes.definite_writes, store.homes.writes);

        let indirect = classify_op(&MirOp::LoadIndirect {
            consumer: consumer(),
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        });
        assert_eq!(indirect.addresses.pair_reads.len(), 2);
        assert!(indirect.memory.indirect_reads);
        assert!(indirect.memory.has_unknown_effects);
        assert!(!indirect.memory.has_unknown_effects_compat);
        assert!(indirect.writes_reg(MirReg::A));
        assert!(indirect.writes_reg(MirReg::Y));
        assert!(indirect.machine.flag_writes.z);
        assert!(indirect.machine.flag_writes.n);
    }

    #[test]
    fn calls_and_machine_blocks_remain_conservative() {
        let call = classify_op(&MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: call_abi(),
            args: Vec::new(),
            result: None,
            effects: opaque_effects(),
        });
        assert!(call.memory.has_unknown_effects);
        assert!(!call.memory.has_unknown_effects_compat);
        assert!(call.may_clobber_reg_compat(MirReg::A));
        assert!(call.machine.flag_clobbers.any());

        let machine = classify_op(&MirOp::MachineBlock {
            id: MirMachineBlockId(1),
            effects: opaque_effects(),
        });
        assert!(machine.memory.has_unknown_effects_compat);
        assert!(machine.memory.may_write_any_compat);
        assert!(machine.may_clobber_reg_compat(MirReg::X));
        assert!(machine.machine.opaque_flag_or_a_effects);
    }

    #[test]
    fn structured_named_regions_do_not_alias_compiler_homes() {
        let named = classify_op(&MirOp::MachineBlock {
            id: MirMachineBlockId(1),
            effects: MirEffects {
                memory_reads: MirMemoryEffect::Regions(vec![crate::mir6502::MirMemoryRegion {
                    kind: MirMemoryRegionKind::Local(crate::nir::LocalId(0)),
                    offset: 0,
                    size: 2,
                }]),
                opaque: false,
                ..MirEffects::default()
            },
        });
        assert!(!named.homes.unknown_reads);

        let zero_page = classify_op(&MirOp::MachineBlock {
            id: MirMachineBlockId(2),
            effects: MirEffects {
                memory_reads: MirMemoryEffect::Regions(vec![crate::mir6502::MirMemoryRegion {
                    kind: MirMemoryRegionKind::ZeroPage,
                    offset: 0xAC,
                    size: 2,
                }]),
                opaque: false,
                ..MirEffects::default()
            },
        });
        assert!(!zero_page.homes.unknown_reads);
        assert!(!zero_page.memory.indirect_reads);
        assert!(!zero_page.memory.has_unknown_effects);
        assert!(
            zero_page
                .homes
                .reads
                .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAC)))
        );
        assert!(
            zero_page
                .homes
                .reads
                .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAD)))
        );

        let absolute = classify_op(&MirOp::MachineBlock {
            id: MirMachineBlockId(3),
            effects: MirEffects {
                memory_reads: MirMemoryEffect::Regions(vec![crate::mir6502::MirMemoryRegion {
                    kind: MirMemoryRegionKind::AbsoluteRange,
                    offset: 0x3000,
                    size: 2,
                }]),
                opaque: false,
                ..MirEffects::default()
            },
        });
        assert!(absolute.homes.unknown_reads);
        assert!(!absolute.memory.has_unknown_effects);
    }

    #[test]
    fn projects_exact_temp_spill_bytes_for_cfg_cleanup() {
        let temp = MirTempId(3);
        let spill = projected_temp_spill(temp, 1);
        let value = MirValue::Def(MirDef::VTempByte { id: temp, byte: 1 });
        let read = classify_op(&MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill {
                id: MirSpillId(99),
                offset: 0,
            }),
            src: value.clone(),
            width: MirWidth::Byte,
        });
        assert!(read.reads_spill_byte_compat(spill, 0));
        assert!(!read.reads_spill_byte_compat(spill, 1));

        let write = classify_op(&MirOp::LoadImm {
            dst: MirDef::VTempByte { id: temp, byte: 1 },
            value: 1,
            width: MirWidth::Byte,
        });
        assert!(write.writes_spill_byte_compat(spill, 0));

        let terminator = classify_terminator(&MirTerminator::Branch {
            cond: MirCond::BoolValue(value),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        });
        assert!(
            terminator
                .projected_spill_byte_reads
                .contains(&MirSpillByte {
                    id: spill,
                    offset: 0,
                })
        );
    }

    #[test]
    fn terminator_effects_cover_conditions_and_edge_arguments() {
        let edge = |target, value| MirEdge {
            target: MirBlockId(target),
            args: vec![MirEdgeArg {
                value,
                width: MirWidth::Byte,
            }],
        };
        let terminators = vec![
            MirTerminator::Jump(edge(1, temp_value(1))),
            MirTerminator::Branch {
                cond: MirCond::Deferred,
                then_edge: edge(1, temp_value(2)),
                else_edge: edge(2, MirValue::ConstU8(0)),
            },
            MirTerminator::Branch {
                cond: MirCond::BoolValue(temp_value(3)),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
            MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
            MirTerminator::Branch {
                cond: MirCond::AnyFlagTest([MirFlagTest::CSet, MirFlagTest::VSet]),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
            MirTerminator::Branch {
                cond: MirCond::FusedCompare {
                    producer: MirOpRef {
                        block: MirBlockId(0),
                        op_index: 0,
                    },
                    flag_test: MirFlagTest::NClear,
                },
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
            MirTerminator::Return,
            MirTerminator::Exit,
            MirTerminator::Unreachable,
        ];

        for terminator in &terminators {
            let _ = classify_terminator(terminator);
        }
        assert!(
            classify_terminator(&terminators[0])
                .logical
                .temp_uses
                .iter()
                .any(|access| access.temp() == MirTempId(1))
        );
        assert!(classify_terminator(&terminators[3]).consumes_flags_compat);
        let any_flags = classify_terminator(&terminators[4]);
        assert!(any_flags.machine.flag_reads.c);
        assert!(any_flags.machine.flag_reads.v);
        assert!(!any_flags.consumes_flags_compat);
        assert!(classify_terminator(&terminators[5]).consumes_flags_compat);
    }

    #[test]
    fn scaled_y_addressing_exposes_y_and_increment_effects() {
        let consumer = MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        let materialize = classify_op(&MirOp::MaterializeIndexedAddress {
            consumer,
            base: MirValue::ConstU16(0x4000),
            index: MirValue::ConstU8(3),
            scale: 2,
        });
        assert!(materialize.writes_reg(MirReg::Y));
        assert!(materialize.may_clobber_reg_compat(MirReg::Y));
        assert!(materialize.addresses.pair_reads.is_empty());
        assert_eq!(materialize.addresses.pair_writes.len(), 2);

        let low = classify_op(&MirOp::LoadIndirect {
            consumer,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        });
        assert!(low.reads_reg(MirReg::Y));
        assert!(!low.writes_reg(MirReg::Y));

        let high = classify_op(&MirOp::StoreIndirect {
            consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 1,
        });
        assert!(high.reads_reg(MirReg::Y));
        assert!(high.writes_reg(MirReg::Y));
        assert!(high.machine.flag_writes.z);
        assert!(high.machine.flag_writes.n);
    }

    #[test]
    fn byte_triple_address_exposes_y_and_reserved_scratch_clobbers() {
        let summary = classify_op(&MirOp::MaterializeIndexedAddress {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xAC),
            }),
            base: MirValue::ConstU16(0x50FF),
            index: MirValue::Def(MirDef::Reg(MirReg::Y)),
            scale: 3,
        });
        assert!(summary.reads_reg(MirReg::Y));
        assert!(summary.writes_reg(MirReg::Y));
        assert!(summary.may_clobber_reg_compat(MirReg::A));
        assert!(summary.may_clobber_reg_compat(MirReg::Y));
        assert!(!summary.may_clobber_reg_compat(MirReg::X));
        assert!(summary.machine.flag_clobbers.c);
        assert!(
            summary
                .homes
                .writes
                .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAE)))
        );
        assert!(
            !summary
                .homes
                .writes
                .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAF)))
        );
    }

    #[test]
    fn absolute_indexed_accesses_expose_their_index_register_inputs() {
        let load = classify_op(&MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::AbsoluteIndexedX {
                base: MirMem::Absolute(0x4000),
            },
            width: MirWidth::Byte,
        });
        assert!(load.reads_reg(MirReg::X));

        let update = classify_op(&MirOp::UpdateIndexedMem {
            op: MirUpdateOp::Inc,
            base: MirMem::Absolute(0x4000),
        });
        assert!(update.reads_reg(MirReg::X));
        assert!(update.machine.flag_writes.z);
        assert!(update.machine.flag_writes.n);
    }

    #[test]
    fn storage_address_values_expose_exact_storage_references() {
        let param = MirMem::Param {
            id: crate::nir::ParamId(3),
            offset: 0,
        };
        let lea = classify_op(&MirOp::LeaAddr {
            dst: MirDef::VTemp(MirTempId(0)),
            target: param.clone(),
            width: MirWidth::Word,
        });
        assert_eq!(lea.memory.direct_references.as_slice(), [param.clone()]);
        assert_eq!(lea.memory.address_references.as_slice(), [param.clone()]);
        assert!(lea.memory.direct_reads.is_empty());

        let address_byte = classify_op(&MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::StorageAddrByte {
                mem: param.clone(),
                byte: 0,
            },
            width: MirWidth::Byte,
        });
        assert_eq!(address_byte.memory.direct_references.as_slice(), [param.clone()]);
        assert_eq!(address_byte.memory.address_references.as_slice(), [param.clone()]);
        assert!(address_byte.memory.direct_reads.is_empty());
        let read = classify_op(&MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)), src: MirAddr::Direct(param.clone()), width: MirWidth::Word,
        });
        assert!(read.memory.address_references.is_empty());
        let combined = classify_op(&MirOp::Binary {
            op: MirBinaryOp::Add, dst: MirDef::VTemp(MirTempId(0)),
            left: MirValue::PointerCell(param.clone()), right: MirValue::StorageAddrByte { mem: param.clone(), byte: 1 },
            width: MirWidth::Byte, carry_in: None, carry_out: crate::mir6502::ir::MirCarryOut::Ignore,
        });
        assert_eq!(combined.memory.address_references.as_slice(), [param]);
        assert!(!combined.memory.direct_reads.is_empty());
    }
}

#[cfg(test)]
#[path = "machine_definitions_tests.rs"]
mod machine_definitions_tests;
