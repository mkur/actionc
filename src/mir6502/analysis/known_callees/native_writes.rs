//! Normal-return writes through native pointers. Only residence can use the
//! distinction between an ordinary pointee and the physical bytes of a caller.
use super::*;
mod reviewed_blocks;
pub(super) use reviewed_blocks::{ReviewedBuffer, reviewed_block_writes, reviewed_buffer, reviewed_buffer_range};
use reviewed_blocks::{reviewed_direct_writes, reviewed_write_may_redirect};
mod indexed_cells;
pub(super) use indexed_cells::IndexedWrites;
pub(super) use indexed_cells::dependent_routines as indexed_cell_writers;
use indexed_cells::invocation_writes;
use crate::mir6502::ir::{
    MirAddr, MirAddressConsumer, MirDef, MirParamLane, MirPointerPair, MirValue, MirWidth,
};

type IndirectAccess = (MirPointerPair, u16, u16, bool);

/// A selected indirect instruction either sets Y from its operand or uses the
/// live byte in Y. Keep the latter's full 256 possible offsets when necessary.
fn destination(op: &MirOp) -> Option<IndirectAccess> {
    let (consumer, offset, width) = match op {
        MirOp::StoreIndirect {
            consumer, offset, ..
        } => (*consumer, *offset, 1),
        MirOp::CopyIndirectWord {
            destination,
            destination_offset,
            ..
        }
        | MirOp::CopyDirectWordToIndirect {
            destination,
            destination_offset,
            ..
        }
        | MirOp::AbsoluteWordSubToIndirect {
            destination,
            destination_offset,
            ..
        } => (*destination, *destination_offset, 2),
        MirOp::IndirectWordCompound { target, offset, .. } => (*target, *offset, 2),
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { zp },
            width,
            ..
        } => {
            return Some((
                MirPointerPair::Fixed { lo: *zp },
                0,
                crate::mir6502::abi::action_arg_width_bytes(*width),
                true,
            ));
        }
        MirOp::Store {
            dst: MirAddr::IndirectIndexedY { zp },
            width,
            ..
        } => {
            return Some((
                MirPointerPair::Virtual(*zp),
                0,
                crate::mir6502::abi::action_arg_width_bytes(*width),
                true,
            ));
        }
        _ => return None,
    };
    match consumer {
        MirAddressConsumer::IndirectIndexedY(pair) => Some((pair, offset, width, false)),
        MirAddressConsumer::LiveIndirectIndexedY(pair) if offset == 0 => {
            Some((pair, offset, width, true))
        }
        _ => None,
    }
}

/// Selected pointer reads, including both operands of a comparison. The
/// address pair and live Y are sampled before the instruction executes.
fn indirect_sources(op: &MirOp) -> [Option<IndirectAccess>; 2] {
    use crate::mir6502::ir::MirByteIndexedSource;
    let read = |source: MirAddressConsumer, offset, bytes| {
        Some((source.pointer_pair(), offset, bytes, source.preserves_index_in_y()))
    };
    let first = match op {
        MirOp::Load { src: MirAddr::FixedIndirectIndexedY { zp }, width, .. } =>
            Some((MirPointerPair::Fixed { lo: *zp }, 0, crate::mir6502::abi::action_arg_width_bytes(*width), true)),
        MirOp::Load { src: MirAddr::IndirectIndexedY { zp }, width, .. } =>
            Some((MirPointerPair::Virtual(*zp), 0, crate::mir6502::abi::action_arg_width_bytes(*width), true)),
        MirOp::BinaryDirectIndexedByte { source: MirByteIndexedSource::FixedIndirectY { zp }, .. } =>
            Some((MirPointerPair::Fixed { lo: *zp }, 0, 1, true)),
        MirOp::LoadIndirect { consumer: source, offset, .. }
        | MirOp::OffsetPointerByIndirectByte { source, offset, .. }
        | MirOp::OffsetPointerByIndirectBytePlusOne { source, offset, .. } => read(*source, *offset, 1),
        MirOp::CopyIndirectWord { source, source_offset, .. } => read(*source, *source_offset, 2),
        MirOp::CopyIndirectBytesToFixedZp { source, source_offset, destinations } =>
            u16::try_from(destinations.len()).ok().and_then(|bytes| read(*source, *source_offset, bytes)),
        MirOp::IndirectByteCompound { source, target, offset, .. } =>
            return [read(*source, *offset, 1), read(*target, *offset, 1)],
        MirOp::IndirectWordCompound { source, offset, .. } => read(*source, *offset, 2),
        MirOp::CompareIndirectBytes { left, right, offset, .. } =>
            return [read(*left, *offset, 1), read(*right, *offset, 1)],
        MirOp::CompareIndirectWords { left, right, offset, .. } =>
            return [read(*left, *offset, 2), read(*right, *offset, 2)],
        _ => None,
    };
    [first, None]
}

fn fixed_pair(routine: &MirRoutine, pair: MirPointerPair) -> Option<u8> {
    match pair {
        MirPointerPair::Fixed { lo } => Some(lo.0),
        MirPointerPair::Virtual(slot) => routine
            .frame
            .zero_page_allocations
            .iter()
            .find(|a| a.slot == slot && a.size >= 2)
            .map(|a| a.start.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CountWidth {
    Byte { zero_means_256: bool },
    Word,
}

/// A pending write is relative to the incoming ABI stream. The physical
/// carrier matters for a multibyte store which rereads its pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::mir6502) struct FormalWrite {
    argument: u16,
    offset: u16,
    bytes: u16,
    carrier: Option<u8>,
    excluded_bases: ExcludedBases,
    // Count and implementation scratch travel with a forwarded copy destination.
    count: Option<(u16, CountWidth)>,
    reviewed_copy: Option<RoutineId>,
    ram_destination: bool,
}

impl FormalWrite {
    pub(super) fn from_reviewed(
        buffer: &crate::mir6502::runtime_contracts::buffers::BufferAccess,
        owner: RoutineId,
    ) -> Option<Self> {
        use crate::mir6502::runtime_contracts::buffers::BufferExtent;
        if !buffer.write { return None; }
        let (bytes, count) = match buffer.extent {
            BufferExtent::Fixed(bytes) => (bytes, None),
            BufferExtent::ByteCount { argument_byte, zero_means_256 } =>
                (crate::callee6502::buffer_length(None, zero_means_256), Some((argument_byte, CountWidth::Byte { zero_means_256 }))),
            BufferExtent::Count { argument_byte } => (u16::MAX, Some((argument_byte, CountWidth::Word))),
            _ => return None,
        };
        Some(Self { argument: buffer.pointer_byte, offset: 0, bytes, carrier: None, excluded_bases: Default::default(),
            count, reviewed_copy: (bytes > 1).then_some(owner), ram_destination: false })
    }

    fn at_call(mut self, program: &MirProgram, routine: &MirRoutine, call: &MirOp,
        known: &MirKnownCalleeSummaries, values: &MirMachineValueAvailability, site: MirSite,
    ) -> Self {
        let Some((offset, width)) = self.count.take() else { return self; };
        let MirOp::Call { args, .. } = call else { return self; };
        let staged = args.iter().all(|a| a.width == MirWidth::Byte);
        let state = staged.then_some((values, site));
        use crate::mir6502::runtime_contracts::buffers::{argument_byte_value, argument_word};
        let count = match width {
            CountWidth::Word => argument_word(program, call, offset, state),
            CountWidth::Byte { zero_means_256 } => argument_byte_value(program, call, offset, MirWidth::Byte, state)
                .map(|n| crate::callee6502::buffer_length(Some(n), zero_means_256)),
        };
        if let Some(bytes) = count {
            self.bytes = bytes;
        } else if staged {
            let input = |i: u16| {
                let lanes = crate::mir6502::abi::argument_lanes(args.len().try_into().ok()?)?;
                let lane = *lanes.get(usize::from(i))?;
                match origin(TracePurpose::Preservation, program, routine, known, site, lane.into())? {
                    Origin::Input(n) => Some(n),
                    _ => None,
                }
            };
            if let Some(low) = input(offset)
                && (width != CountWidth::Word || offset.checked_add(1).and_then(input) == low.checked_add(1)) {
                self.count = Some((low, width));
            }
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Lane {
    Reg(MirReg),
    Cell(MirMem),
}

impl From<MirParamLane> for Lane {
    fn from(lane: MirParamLane) -> Self {
        match lane {
            MirParamLane::Reg(r) => Self::Reg(r),
            MirParamLane::ZeroPage(z) => Self::Cell(MirMem::FixedZeroPage(z)),
        }
    }
}

enum Origin {
    Constant(u8),
    DataCell(MirMem),
    DataByte { preparation: MirSite, offset: u16 },
    TableByte(split_tables::TableByte),
    Input(u16),
    Address(MirMem, u8),
}

fn physical_cell(
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    m: &MirMem,
) -> Option<MirMem> {
    let m = resolve_routine_private_zero_page(routine, m.clone())?;
    Some(
        match known
            .fixed_storage
            .address(&m)
            .and_then(|a| u8::try_from(a).ok())
        {
            Some(byte) => MirMem::FixedZeroPage(MirFixedZpSlot(byte)),
            None => m,
        },
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TracePurpose {
    Preservation,
    NumericObservation,
    ReviewedBuffer,
    IndexedCell,
}

/// Identify the prepared address behind a byte load. Two independently staged
/// bytes form a program-data word only when both use the same preparation.
fn loaded_byte(
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    block: &crate::mir6502::ir::MirBlock,
    before: usize,
    consumer: MirAddressConsumer,
    offset: u16,
) -> Option<Origin> {
    if !matches!(
        consumer,
        MirAddressConsumer::ScaledIndirectIndexedY(_) | MirAddressConsumer::IndirectIndexedY(_)
    ) {
        return None;
    }
    let lo = fixed_pair(routine, consumer.pointer_pair())?;
    for (index, op) in block.ops[..before].iter().enumerate().rev() {
        match op {
            MirOp::MaterializeIndexedAddress {
                consumer: prepared, ..
            }
            | MirOp::MaterializeAddress {
                consumer: prepared, ..
            } if *prepared == consumer => {
                return Some(Origin::DataByte {
                    preparation: MirSite::Op {
                        block: block.id,
                        op_index: index,
                    },
                    offset,
                });
            }
            // The selector defines these offsets relative to the prepared base,
            // including the Y adjustments emitted between scaled word lanes.
            MirOp::LoadIndirect {
                consumer: other,
                dst: MirDef::Reg(MirReg::A | MirReg::X),
                ..
            } if *other == consumer => continue,
            _ => {}
        }
        if matches!(op, MirOp::Call { .. } | MirOp::RuntimeHelper { .. })
            || (consumer.preserves_index_in_y()
                && classify_op(op).may_clobber_reg_compat(MirReg::Y))
        {
            return None;
        }
        let mut writes = MirKnownMemoryWrites::exact();
        summarize_op_writes(op, routine, known, &mut writes);
        if !writes.preserves_fixed_pair(MirFixedZpSlot(lo), &known.fixed_storage) {
            return None;
        }
    }
    None
}

/// Follow byte copies back to entry or a relocation. At a join, a loop, or
/// any other definition the incoming identity is unavailable.
fn origin(
    purpose: TracePurpose,
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    lane: Lane,
) -> Option<Origin> {
    origin_with_writes(purpose, program, routine, known, site, lane, &|_, _| None)
}

fn origin_with_writes(
    purpose: TracePurpose,
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    mut lane: Lane,
    indexed_write: &dyn Fn(MirSite, &MirMem) -> Option<bool>,
) -> Option<Origin> {
    let cfg = MirCfg::from_routine(routine).ok()?;
    let MirSite::Op {
        mut block,
        mut op_index,
    } = site
    else {
        return None;
    };
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(block) {
            return None;
        }
        let b = &routine.blocks[cfg.block_index(block)?];
        for (index, op) in b.ops.get(..op_index)?.iter().enumerate().rev() {
            // Implicit pushes may overwrite explicit stack addresses. Hardware
            // registers and banked ROM need not return the last byte stored.
            if purpose == TracePurpose::IndexedCell
                && let Lane::Cell(mem) = &lane
                && known.fixed_storage.address(mem)
                    .is_some_and(|a| (0x100..0x200).contains(&a) || a >= 0x8000)
            {
                return None;
            }
            let value = match (&lane, op) {
                (
                    Lane::Cell(cell),
                    MirOp::Store {
                        dst: MirAddr::Direct(dst),
                        src: MirValue::ConstU16(value),
                        width: MirWidth::Word,
                    },
                ) if matches!(purpose, TracePurpose::ReviewedBuffer | TracePurpose::IndexedCell) => {
                    if let Some(byte) = (0..2).find(|byte|
                        physical_cell(routine, known, &offset_mem(dst, *byte)).as_ref() == Some(cell)) {
                        return Some(Origin::Constant(value.to_le_bytes()[usize::from(byte)]));
                    }
                    None
                }
                (
                    Lane::Reg(r),
                    MirOp::LoadImm { dst: MirDef::Reg(dst), value, width: MirWidth::Byte },
                ) if r == dst && matches!(purpose, TracePurpose::ReviewedBuffer | TracePurpose::IndexedCell) => {
                    return u8::try_from(*value).ok().map(Origin::Constant);
                }
                (
                    Lane::Reg(r),
                    MirOp::LoadIndirect {
                        dst: MirDef::Reg(dst),
                        consumer,
                        offset,
                    },
                ) if r == dst => return loaded_byte(routine, known, b, index, *consumer, *offset),
                (
                    Lane::Reg(r),
                    MirOp::Load {
                        dst: MirDef::Reg(dst),
                        src: src @ (MirAddr::AbsoluteIndexedX { .. } | MirAddr::AbsoluteIndexedY { .. }),
                        width: MirWidth::Byte,
                    },
                ) if r == dst && purpose == TracePurpose::Preservation => {
                    return split_tables::TableByte::read(src, block, index).map(Origin::TableByte);
                }
                (
                    Lane::Cell(cell),
                    MirOp::Store {
                        dst: MirAddr::Direct(dst),
                        src,
                        width: MirWidth::Byte,
                    },
                ) if physical_cell(routine, known, dst).as_ref() == Some(cell) => Some(src),
                (
                    Lane::Reg(r),
                    MirOp::Move {
                        dst: MirDef::Reg(dst),
                        src,
                        width: MirWidth::Byte,
                    },
                ) if r == dst => Some(src),
                (
                    Lane::Reg(r),
                    MirOp::Load {
                        dst: MirDef::Reg(dst),
                        src: MirAddr::Direct(src),
                        width: MirWidth::Byte,
                    },
                ) if r == dst => {
                    lane = Lane::Cell(physical_cell(routine, known, src)?);
                    continue;
                }
                _ => None,
            };
            if let Some(value) = value {
                match value {
                    MirValue::Def(MirDef::Reg(r)) => lane = Lane::Reg(*r),
                    MirValue::PointerCell(mem) => {
                        lane = Lane::Cell(physical_cell(routine, known, mem)?)
                    }
                    MirValue::ConstU8(n) => return Some(Origin::Constant(*n)),
                    MirValue::StorageAddrByte { mem, byte } => {
                        return Some(Origin::Address(mem.clone(), *byte));
                    }
                    _ => return None,
                }
                continue;
            }
            // SArgs copies the input stream to the selected parameter cells.
            // Follow only the matched contract's ordered input/definition pair.
            if let (Lane::Cell(cell), MirOp::SArgsCapture { .. }) = (&lane, op) {
                let capture =
                    known.pending.get(&routine.id).copied().unwrap_or_default()
                        .capture(program, routine, op)?;
                let index = capture.definitions.iter().position(|m| m == cell)?;
                let lanes = crate::mir6502::abi::physical_lanes(
                    capture.inputs.get(index)?,
                    MirWidth::Byte,
                )?;
                let [input] = lanes.as_slice() else {
                    return None;
                };
                lane = (*input).into();
                continue;
            }
            match &lane {
                Lane::Reg(r) if classify_op(op).may_clobber_reg_compat(*r) => return None,
                Lane::Cell(cell) => {
                    if let Some(overlap) = indexed_write(MirSite::Op { block, op_index: index }, cell) {
                        if overlap { return None; }
                        continue;
                    }
                    let mut writes = MirKnownMemoryWrites::exact();
                    if matches!(purpose, TracePurpose::ReviewedBuffer | TracePurpose::IndexedCell)
                        && let Some(review) = block_reviews::reviewed_block_at(program, routine, op)
                    {
                        if review.buffers[1].is_some() {
                            return None;
                        }
                        writes = MirKnownMemoryWrites::Exact(reviewed_direct_writes(program, routine, &review)?);
                    } else {
                        if let MirOp::Call { target, .. } = op {
                            // The inventory records possible observations even if the
                            // intervening call could also have changed this byte.
                            if purpose == TracePurpose::NumericObservation {
                                continue;
                            }
                            if matches!(purpose, TracePurpose::ReviewedBuffer | TracePurpose::IndexedCell) {
                                // The layout replay uses the same local proof.
                                return None;
                            }
                            known.for_target(target)?;
                        }
                        summarize_op_writes(op, routine, known, &mut writes);
                    }
                    if purpose == TracePurpose::IndexedCell && known.fixed_storage.image_above_zp()
                        && let MirKnownMemoryWrites::Exact(bytes) = &writes
                    {
                        if indexed_cells::exact_may_change(program, &known.fixed_storage, bytes, cell) {
                            return None;
                        }
                        continue;
                    }
                    if writes.may_write_mem(cell, &known.fixed_storage) {
                        return None;
                    }
                    if purpose == TracePurpose::ReviewedBuffer
                        && let MirKnownMemoryWrites::Exact(bytes) = &writes
                        && known.fixed_storage.address(cell).is_none()
                        && bytes.iter().any(|m| known.fixed_storage.address(m).is_some_and(|a|
                            a >= 0x100 || !known.fixed_storage.image_above_zp()))
                    {
                        // An absolute store outside ZP can alias inline storage.
                        return None;
                    }
                }
                _ => {}
            }
        }
        let preds = cfg.predecessors(block);
        if Some(block) == cfg.entry() && preds.is_empty() {
            break;
        }
        if preds.len() != 1 {
            return None;
        }
        block = *preds.first()?;
        let pred = &routine.blocks[cfg.block_index(block)?];
        let effects = super::super::effects::classify_terminator(&pred.terminator);
        if matches!(lane, Lane::Reg(_))
            && effects.machine.possible_register_writes() != MirRegisterSet::default()
        {
            return None;
        }
        op_index = pred.ops.len();
    }
    if let Lane::Cell(mem @ (MirMem::Global { .. } | MirMem::Static { .. })) = lane {
        return Some(Origin::DataCell(mem));
    }
    let params = routine.frame.direct_parameter_abi.as_ref()?;
    let lanes = crate::mir6502::abi::argument_lanes(crate::mir6502::abi::parameter_bytes(params)?)?;
    if let Some(index) = lanes.into_iter().position(|l| Lane::from(l) == lane) {
        return Some(Origin::Input(index as u16));
    }
    if purpose == TracePurpose::IndexedCell
        && let Lane::Cell(mem @ (MirMem::Absolute(_) | MirMem::FixedZeroPage(_))) = lane
    {
        return Some(Origin::DataCell(mem));
    }
    None
}

enum Base {
    Numeric(u16),
    Formal(u16),
    Image(MirMem),
    Object,
}

fn paired_origin(
    purpose: TracePurpose,
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    lanes: [Lane; 2],
    offset: u16,
    bytes: u16,
) -> Option<Base> {
    let [l, h] = lanes;
    match (
        origin(purpose, program, routine, known, site, l)?,
        origin(purpose, program, routine, known, site, h)?,
    ) {
        (Origin::Constant(lo), Origin::Constant(hi)) => {
            Some(Base::Numeric(u16::from_le_bytes([lo, hi])))
        }
        (Origin::DataCell(lo), Origin::DataCell(hi)) if offset_mem(&lo, 1) == hi && lo != hi => {
            Some(Base::Object)
        }
        (
            Origin::DataByte {
                preparation: l,
                offset: lo,
            },
            Origin::DataByte {
                preparation: h,
                offset: hi,
            },
        ) if l == h && lo.checked_add(1) == Some(hi) => Some(Base::Object),
        (Origin::Input(l), Origin::Input(h)) if h == l + 1 => {
            let mut start = 0;
            for param in routine.frame.direct_parameter_abi.as_ref()? {
                if start == l && param.width().bytes() == 2 {
                    return Some(Base::Formal(l));
                }
                start += param.width().bytes();
            }
            None
        }
        (Origin::Address(m, 0), Origin::Address(other, 1)) if m == other => {
            address_base(program, routine, &known.fixed_storage, &m, offset, bytes)
        }
        _ => None,
    }
}

fn address_base(
    program: &MirProgram,
    routine: &MirRoutine,
    fixed: &MirFixedStorage,
    m: &MirMem,
    offset: u16,
    bytes: u16,
) -> Option<Base> {
    if let Some(base) = fixed_storage_address(program, m) {
        return Some(Base::Numeric(base));
    }
    let pointer = super::super::bounded_pointers::Pointer::named(program, routine, m)?;
    if !pointer.add(offset)?.covers(bytes) { return None; }
    let in_image = match *m {
        MirMem::Local { id, .. } => routine.frame.inline_local(id),
        MirMem::Param { id, .. } => routine.frame.inline_parameter(id),
        MirMem::Static { .. } => true,
        MirMem::Global { id, .. } => program.globals.iter().any(|g| g.id == id
            && matches!(g.backing, MirGlobalBacking::Ordinary { .. })),
        _ => false,
    };
    if in_image && fixed.image_above_zp() { Some(Base::Image(m.clone())) } else { Some(Base::Object) }
}

/// Before ABI staging a whole pointer operand is authoritative. In particular,
/// a retained @local is a relocation defined by LEA, independent of A and X.
fn retained_base(
    program: &MirProgram,
    routine: &MirRoutine,
    fixed: &MirFixedStorage,
    site: MirSite,
    value: &MirValue,
    write: FormalWrite,
) -> Option<Base> {
    use super::super::use_def::local_word_temp_definition;
    let mem = match value {
        MirValue::ConstU8(n) => return Some(Base::Numeric(u16::from(*n))),
        MirValue::ConstU16(n) => return Some(Base::Numeric(*n)),
        MirValue::GlobalAddr(id) => MirMem::Global { id: *id, offset: 0 },
        MirValue::StaticAddr(id) => MirMem::Static { id: *id, offset: 0 },
        MirValue::Def(MirDef::VTemp(temp)) => {
            let (definition_site, op) = local_word_temp_definition(routine, site, *temp)?;
            match op {
                MirOp::LeaAddr {
                    target,
                    width: MirWidth::Word,
                    ..
                } => target.clone(),
                MirOp::Load {
                    src: MirAddr::Direct(MirMem::Param { id, offset: 0 }),
                    width: MirWidth::Word,
                    ..
                } => {
                    let MirSite::Op { block, op_index } = definition_site else { return None; };
                    // Retained parameter storage denotes its incoming value only
                    // before any reachable write. This bounded case starts in
                    // the entry block and stops at the first possible alias.
                    let cfg = MirCfg::from_routine(routine).ok()?;
                    if cfg.entry() != Some(block) || !cfg.predecessors(block).is_empty() {
                        return None;
                    }
                    let b = &routine.blocks[cfg.block_index(block)?];

                    if b.ops[..op_index].iter().any(|op| {
                        let e = classify_op(op);
                        e.memory.may_write_any
                            || e.memory.opaque
                            || matches!(op, MirOp::Call { .. })
                            || e.memory
                                .direct_writes
                                .iter()
                                .any(|r| matches!(r.base,MirMem::Param{id:other,..} if other==*id))
                    }) {
                        return None;
                    }
                    let index = routine
                        .frame
                        .params
                        .iter()
                        .position(|p| p.base == MirStorageBase::Param(*id))?;
                    let params = routine.frame.direct_parameter_abi.as_ref()?;
                    if params.get(index)?.width().bytes() != 2 {
                        return None;
                    }
                    return Some(Base::Formal(crate::mir6502::abi::parameter_bytes(
                        params.get(..index)?,
                    )?));
                }
                MirOp::Load {
                    src:
                        MirAddr::Direct(MirMem::Global { .. } | MirMem::Static { .. })
                        | MirAddr::ComputedIndex { .. }
                        | MirAddr::PointerIndex { .. }
                        | MirAddr::PointerCell { .. }
                        | MirAddr::Deref { .. },
                    width: MirWidth::Word,
                    ..
                } => return Some(Base::Object),
                _ => return None,
            }
        }
        _ => return None,
    };
    address_base(program, routine, fixed, &mem, write.offset, write.bytes)
}

fn record_base(
    program: &MirProgram,
    base: Base,
    write: FormalWrite,
    numeric: &mut Vec<(u16, u16)>,
    pending: &mut BTreeSet<FormalWrite>,
) -> Option<()> {
    match base {
        Base::Numeric(base) => {
            if write.excluded_bases.contains(base) { return None; }
            let start = base.wrapping_add(write.offset);
            if write.bytes > 1 && let Some(owner) = write.reviewed_copy {
                let review = program.routines.iter().find(|r| r.id == owner)?.frame.callee_review.as_ref()?;
                for range in review.facts.reads.as_ref()?.iter().chain(review.facts.writes.as_ref()?) {
                    let base = match range.global {
                        Some(id) => fixed_storage_address(program, &MirMem::Global { id, offset: 0 })?,
                        None => 0,
                    };
                    let first = base.checked_add(range.start)?;
                    let last = base.checked_add(range.end)?;
                    if (first..=last).contains(&start) || first.wrapping_sub(start) < write.bytes {
                        return None;
                    }
                }
            }
            if write.bytes > 1
                && let Some(carrier) = write.carrier
                && [carrier, carrier.wrapping_add(1)]
                    .into_iter()
                    .any(|s| u16::from(s).wrapping_sub(start) < write.bytes)
            {
                return None;
            }
            if !numeric.contains(&(start, write.bytes)) {
                numeric.push((start, write.bytes));
            }
        }
        Base::Formal(argument) => {
            pending.insert(FormalWrite { argument, ..write });
        }
        Base::Object if write.excluded_bases != ExcludedBases::default() => return None,
        Base::Image(_) | Base::Object => {}
    }
    Some(())
}

impl MirKnownCalleeSummaries {
    pub(super) fn forwarded_sys_ram_writes(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        site: MirSite,
        call: &MirOp,
        origin: u16,
    ) -> Option<MirKnownMemoryWrites> {
        use crate::mir6502::runtime_contracts::library::residence;
        let (mut writes, offsets) = residence::ram_outputs(program, routine, site, call, origin)?;
        let MirOp::Call { args, .. } = call else { return None; };
        if !args.iter().all(|arg| arg.width == MirWidth::Byte && match (&arg.home, &arg.value) {
            (MirArgHome::Reg(dest), MirValue::Def(MirDef::Reg(src))) => dest == src,
            (MirArgHome::FixedZeroPage(_), _) => true,
            _ => false,
        }) {
            return None;
        }
        let MirKnownMemoryWrites::Pointee { numeric, formals, .. } = &mut writes else {
            return None;
        };
        let lanes = crate::mir6502::abi::argument_lanes(args.len().try_into().ok()?)?;
        for (offset, bytes) in offsets {
            let lo = usize::from(offset);
            let base = paired_origin(
                TracePurpose::Preservation, program, routine, self, site,
                [(*lanes.get(lo)?).into(), (*lanes.get(lo + 1)?).into()], 0, bytes,
            )?;
            if !self.valid_sys_ram_destination(&base, bytes) {
                return None;
            }
            let write = FormalWrite {
                argument: offset, offset: 0, bytes, carrier: None,
                excluded_bases: Default::default(), count: None, reviewed_copy: None,
                ram_destination: true,
            };
            record_base(program, base, write, numeric, formals)?;
        }
        Some(writes)
    }

    fn valid_sys_ram_destination(&self, base: &Base, bytes: u16) -> bool {
        match base {
            Base::Numeric(address) => crate::mir6502::runtime_contracts::library::residence::ram_destination(
                *address, bytes, self.fixed_storage.origin(),
            ).is_some(),
            Base::Formal(_) => true,
            Base::Image(_) | Base::Object => false,
        }
    }

    /// Recover a symbolic address when both argument lanes reach the
    /// call as the low and high bytes of the same relocation.
    pub(in crate::mir6502) fn staged_argument_relocation(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        site: MirSite,
        lo: MirParamLane,
        hi: MirParamLane,
    ) -> Option<MirMem> {
        let source = |lane: MirParamLane| {
            origin(
                TracePurpose::Preservation,
                program,
                routine,
                self,
                site,
                lane.into(),
            )
        };
        match (source(lo)?, source(hi)?) {
            (Origin::Address(lo, 0), Origin::Address(hi, 1)) if lo == hi => Some(lo),
            _ => None,
        }
    }

    pub(in crate::mir6502) fn writes_at_site(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        call: &MirOp,
        values: &MirMachineValueAvailability,
        site: MirSite,
    ) -> MirKnownMemoryWrites {
        self.try_writes_at_site(program, routine, call, values, site)
            .unwrap_or(MirKnownMemoryWrites::Unknown)
    }

    /// Keep the failed proof for home admission. Summary construction still
    /// treats every failed projection as an unknown write footprint.
    pub(in crate::mir6502) fn try_writes_at_site(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        call: &MirOp,
        values: &MirMachineValueAvailability,
        site: MirSite,
    ) -> Result<MirKnownMemoryWrites, &'static str> {
        let writes = self.project_formals(program, routine, call, values, site);
        if matches!(writes, Err(_) | Ok(MirKnownMemoryWrites::Unknown))
            && self.has_indexed_cell_writes(call)
        {
            return invocation_writes(program, self, routine, call, site);
        }
        writes
    }

    fn project_formals(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        call: &MirOp,
        values: &MirMachineValueAvailability,
        site: MirSite,
    ) -> Result<MirKnownMemoryWrites, &'static str> {
        let MirOp::Call {
            target: MirCallTarget::Routine(id),
            ..
        } = call
        else {
            return Err("unknown or indirect residence call");
        };
        let summary = self.get(*id).ok_or("missing residence callee summary")?;
        let callee = || program.routines.iter().find(|r| r.id == *id).ok_or("missing residence callee");
        let buffers = summary.reviewed_facts().filter(|f| f.buffers.iter().any(|b| b.write));
        let mut writes = if let Some(facts) = buffers {
            super::reviewed_buffers::residence_writes(callee()?, facts, call)
                .ok_or("unresolved reviewed buffer contract")?
        } else {
            summary.writes().clone()
        };
        let MirKnownMemoryWrites::Pointee {
            formals,
            numeric,
            ordinary,
            ..
        } = &mut writes
        else {
            return Ok(writes);
        };
        for write in std::mem::take(formals) {
            let write = write.at_call(program, routine, call, self, values, site);
            if write.bytes == 0 { continue; }
            let base = self.call_base(
                TracePurpose::Preservation,
                program,
                routine,
                call,
                values,
                site,
                write,
            ).ok_or(if buffers.is_some() {
                "unresolved reviewed buffer destination"
            } else {
                "unresolved residence write destination"
            })?;
            if write.ram_destination && !self.valid_sys_ram_destination(&base, write.bytes) {
                return Err("unproven SYS RAM write destination");
            }
            *ordinary |= matches!(base, Base::Object | Base::Image(_));
            record_base(program, base, write, numeric, formals)
                .ok_or("unproven residence write range or scratch overlap")?;
        }
        Ok(writes)
    }
    fn call_base(
        &self,
        purpose: TracePurpose,
        program: &MirProgram,
        routine: &MirRoutine,
        call: &MirOp,
        values: &MirMachineValueAvailability,
        site: MirSite,
        write: FormalWrite,
    ) -> Option<Base> {
        let MirOp::Call {
            target: MirCallTarget::Routine(id),
            args,
            ..
        } = call
        else {
            return None;
        };
        let callee = program.routines.iter().find(|r| r.id == *id)?;
        let lanes = crate::mir6502::abi::canonical_call_lanes(callee, args).ok()?;
        crate::mir6502::abi::validate_direct_call_result(callee, call).ok()?;

        self.call_argument_base(purpose, program, routine, call, values, site, write, &lanes)
    }

    fn call_argument_base(
        &self, purpose: TracePurpose, program: &MirProgram, routine: &MirRoutine, call: &MirOp,
        values: &MirMachineValueAvailability, site: MirSite, write: FormalWrite, lanes: &[MirParamLane],
    ) -> Option<Base> {
        let MirOp::Call { args, .. } = call else { return None };
        let n = usize::from(write.argument);
        let mut start = 0;
        let arg = args.iter().find(|arg| {
            let found = start == write.argument;
            start += crate::mir6502::abi::action_arg_width_bytes(arg.width);
            found
        })?;
        Some(if arg.width == MirWidth::Word {
            retained_base(program, routine, &self.fixed_storage, site, &arg.value, write)?
        } else {
            match crate::mir6502::runtime_contracts::buffers::argument_word(
                program,
                call,
                write.argument,
                Some((values, site)),
            ) {
                Some(base) => Base::Numeric(base),
                None => paired_origin(
                    purpose,
                    program,
                    routine,
                    self,
                    site,
                    [(*lanes.get(n)?).into(), (*lanes.get(n + 1)?).into()],
                    write.offset,
                    write.bytes,
                )?,
            }
        })
    }
}

/// A reviewed producer initialized both bytes of a source-owned pointer.
/// Intervening calls must preserve the pair. A scratch pair of unknown origin
/// cannot borrow the source-pointer exception.
fn reviewed_pointer(
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    lo: u8,
) -> bool {
    let Some(hi) = lo.checked_add(1) else {
        return false;
    };
    if !program.globals.iter().any(|g| {
        g.storage_size == 2
            && known.fixed_storage.address(&MirMem::Global {
                id: g.id,
                offset: 0,
            }) == Some(u16::from(lo))
    }) {
        return false;
    }
    let MirSite::Op { block, op_index } = site else {
        return false;
    };
    let Some(block) = routine.blocks.iter().find(|b| b.id == block) else {
        return false;
    };
    for op in block.ops[..op_index].iter().rev() {
        if let MirOp::Call { target, .. } = op {
            let Some(summary) = known.for_target(target) else {
                return false;
            };
            if summary.reviewed_facts().is_some_and(|f| {
                f.defines_on_return.contains(&lo) && f.defines_on_return.contains(&hi)
            }) {
                return true;
            }
            if !summary
                .writes()
                .preserves_fixed_pair(MirFixedZpSlot(lo), &known.fixed_storage)
            {
                return false;
            }
        } else {
            let mut writes = MirKnownMemoryWrites::exact();
            summarize_op_writes(op, routine, known, &mut writes);
            if !writes.preserves_fixed_pair(MirFixedZpSlot(lo), &known.fixed_storage) {
                return false;
            }
        }
    }
    false
}

fn store_base(
    purpose: TracePurpose,
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    values: &MirMachineValueAvailability,
    site: MirSite,
    op: &MirOp,
    formal: impl FnOnce() -> Option<EntryByte>,
) -> Option<(Base, FormalWrite)> {
    if let MirOp::Store { dst: addr, width, .. } = op {
        let indexed = match addr {
            MirAddr::AbsoluteIndexedX { base } => Some((base, MirReg::X)),
            MirAddr::AbsoluteIndexedY { base } => Some((base, MirReg::Y)),
            _ => None,
        };
        if let Some((mem, index)) = indexed {
            let index = values.register_at(site, index).ok()?.and_then(|v| match v {
                MirMachineValue::ConstU8(n) => Some(u16::from(n)), _ => None,
            });
            let base = if let Some(a) = fixed_storage_address(program, mem) { Base::Numeric(a) }
                else if super::super::bounded_pointers::Pointer::named(program, routine, mem).is_some() {
                    // The final-layout observation also checks indexed wrap into page zero.
                    Base::Object
                } else { return None };
            return Some((base, FormalWrite { argument: 0, offset: index.unwrap_or(0),
                bytes: crate::mir6502::abi::action_arg_width_bytes(*width) + if index.is_none() { 255 } else { 0 },
                carrier: None, excluded_bases: Default::default(), count: None, reviewed_copy: None, ram_destination: false }));
        }
    }
    let allow_split_table = matches!(op, MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY { .. }, width: MirWidth::Byte, ..
    });
    indirect_base(purpose, program, routine, known, values, site,
        destination(op)?, allow_split_table, formal)
}

fn indirect_base(
    purpose: TracePurpose,
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    values: &MirMachineValueAvailability,
    site: MirSite,
    (pair, mut offset, mut bytes, indexed): IndirectAccess,
    allow_split_table: bool,
    formal: impl FnOnce() -> Option<EntryByte>,
) -> Option<(Base, FormalWrite)> {
    let lo = fixed_pair(routine, pair)?;
    let hi = lo.wrapping_add(1);
    if indexed {
        if let Some(MirMachineValue::ConstU8(y)) = values.register_at(site, MirReg::Y).ok()? {
            offset = offset.wrapping_add(u16::from(y));
            if offset.checked_add(bytes)? > 256 {
                return None;
            }
        } else {
            bytes = bytes.checked_add(255)?;
        }
    }
    let byte = |slot| {
        values
            .fixed_zero_page_value_at(site, MirFixedZpSlot(slot))
            .ok()
            .flatten()
    };
    // Selected sequences load an eight-bit Y. Crossing its boundary in a
    // word store would require two separate intervals.
    if !indexed && offset.checked_add(bytes)? > 256 {
        return None;
    }
    let mut excluded_bases = ExcludedBases::default();
    let base = match (byte(lo), byte(hi)) {
        (Some(MirMachineValue::ConstU8(l)), Some(MirMachineValue::ConstU8(h))) => {
            Base::Numeric(u16::from_le_bytes([l, h]))
        }
        _ if reviewed_pointer(program, routine, known, site, lo) => Base::Object,
        _ if purpose == TracePurpose::Preservation
            && allow_split_table
            && split_tables::is_program_word(program, routine, known, site, [lo, hi]) =>
        {
            Base::Object
        }
        _ => paired_origin(
            purpose,
            program,
            routine,
            known,
            site,
            [lo, hi].map(|s| Lane::Cell(MirMem::FixedZeroPage(MirFixedZpSlot(s)))),
            offset,
            bytes,
        ).or_else(|| {
            let fact = formal()?;
            excluded_bases = fact.excluded;
            Some(Base::Formal(fact.index))
        })?,
    };
    Some((
        base,
        FormalWrite {
            argument: 0,
            offset,
            bytes,
            carrier: Some(lo),
            excluded_bases,
            count: None, reviewed_copy: None, ram_destination: false,
        },
    ))
}

pub(super) fn store(
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    values: &MirMachineValueAvailability,
    site: MirSite,
    op: &MirOp,
    formal: impl FnOnce(MirSite) -> Option<EntryByte>,
) -> Option<MirKnownMemoryWrites> {
    // This store's residence proof uses the invocation and both layouts.
    // A named mutable pointer cell alone cannot certify an ordinary pointee.
    if matches!(op, MirOp::AbsoluteWordSubToIndirect { .. }) {
        return None;
    }
    let mut numeric = Vec::new();
    let mut formals = BTreeSet::new();
    // A subscript into an ordinary image array is not a pointer argument.
    // Keep the actual pair/Y proof and physical effects, without requiring
    // the caller to bound the subscript just to protect a private home.
    let ordinary_array = match op {
        MirOp::StoreIndirect {
            consumer: consumer @ MirAddressConsumer::PagedIndirectIndexedY(_),
            offset: 0, ..
        } => {
            paged_index::setup(routine, known, site, *consumer)?;
            true
        }
        MirOp::StoreIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
            offset: 0, ..
        } => paged_index::retained_setup(program, routine, known, site, *lo).is_some(),
        _ => false,
    };
    if !ordinary_array {
        let (base, write) = store_base(
            TracePurpose::Preservation, program, routine, known, values, site, op, || formal(site),
        )?;
        record_base(program, base, write, &mut numeric, &mut formals)?;
    }
    let effects = classify_op(op);
    if effects.memory.opaque || !effects.logical.temp_defs.is_empty() {
        return None;
    }
    let mut writes = MirKnownMemoryWrites::Pointee {
        fixed: Vec::new(),
        numeric,
        formals,
        ordinary: true,
        caller_dependent: false,
        opaque_preserves: None,
    };
    record_physical_writes(routine, effects, &mut writes);
    Some(writes)
}

mod formal_origins;
mod paged_index;
mod split_tables;
pub(super) use formal_origins::formal_origins;
use formal_origins::{EntryByte, ExcludedBases};
mod observations;
pub(in crate::mir6502) use observations::{native_numeric_observations, native_numeric_observations_with_layout};

#[cfg(test)]
mod tests;
