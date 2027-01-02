use super::offset_mem;
use crate::mir6502::ir::{
    MirAddr, MirAddressConsumer, MirCallTarget, MirFixedZpSlot, MirFrame, MirMem,
    MirMemoryEffect, MirMemoryRegionKind, MirOp, MirPointerPair, MirProgram, MirRoutine, MirValue,
    MirZpAllocation, RoutineId,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn reserve_pointer_scratch_slots(program: &mut MirProgram) {
    for routine in &mut program.routines {
        if !routine_uses_deref(routine) {
            continue;
        }

        if !routine
            .frame
            .fixed_zero_page
            .contains(&MirFixedZpSlot(super::POINTER_SCRATCH_LO))
        {
            routine
                .frame
                .fixed_zero_page
                .push(MirFixedZpSlot(super::POINTER_SCRATCH_LO));
        }
        if !routine
            .frame
            .fixed_zero_page
            .contains(&MirFixedZpSlot(super::POINTER_SCRATCH_HI))
        {
            routine
                .frame
                .fixed_zero_page
                .push(MirFixedZpSlot(super::POINTER_SCRATCH_HI));
        }
        if routine_uses_address_advance(routine)
            && !routine
                .frame
                .fixed_zero_page
                .contains(&MirFixedZpSlot(super::POINTER_INDEX_SCRATCH_LO))
        {
            routine
                .frame
                .fixed_zero_page
                .push(MirFixedZpSlot(super::POINTER_INDEX_SCRATCH_LO));
        }
        if routine_uses_address_advance(routine)
            && !routine
                .frame
                .fixed_zero_page
                .contains(&MirFixedZpSlot(super::POINTER_INDEX_SCRATCH_HI))
        {
            routine
                .frame
                .fixed_zero_page
                .push(MirFixedZpSlot(super::POINTER_INDEX_SCRATCH_HI));
        }
    }
}

fn routine_uses_deref(routine: &MirRoutine) -> bool {
    routine.blocks.iter().any(|block| {
        block.ops.iter().any(|op| match op {
            MirOp::ComputeAddress { .. } => true,
            MirOp::Load { src, .. } | MirOp::Store { dst: src, .. } => addr_contains_deref(src),
            MirOp::CopyBytes {
                source,
                destination,
                ..
            } => {
                addr_requires_pointer_scratch(source) || addr_requires_pointer_scratch(destination)
            }
            MirOp::PackedRealCopy {
                source,
                destination,
                ..
            } => addr_contains_deref(source) || addr_contains_deref(destination),
            MirOp::LoadIndirect { .. }
            | MirOp::StoreIndirect { .. }
            | MirOp::CopyIndirectWord { .. }
            | MirOp::CopyDirectWordToIndirect { .. }
            | MirOp::CopyIndirectBytesToFixedZp { .. }
            | MirOp::AbsoluteWordSubToIndirect { .. }
            | MirOp::OffsetPointerByIndirectByte { .. }
            | MirOp::OffsetPointerByIndirectBytePlusOne { .. }
            | MirOp::IndirectByteCompound { .. }
            | MirOp::IndirectWordCompound { .. } => true,
            MirOp::MaterializeAddress { .. }
            | MirOp::MaterializeIndexedAddress { .. }
            | MirOp::AdvanceAddress { .. } => true,
            MirOp::LoadImm { .. }
            | MirOp::Move { .. }
            | MirOp::Extend { .. }
            | MirOp::Truncate { .. }
            | MirOp::Unary { .. }
            | MirOp::Binary { .. }
            | MirOp::Compare { .. }
            | MirOp::CompareDirectIndexedBytes { .. }
            | MirOp::CompareIndirectBytes { .. }
            | MirOp::CompareIndirectWords { .. }
            | MirOp::PackedRealCompare { .. }
            | MirOp::Call { .. }
            | MirOp::RuntimeHelper { .. }
            | MirOp::SArgsCapture { .. }
            | MirOp::ReadVolatileByte { .. }
            | MirOp::WriteVolatileByte { .. }
            | MirOp::Barrier { .. }
            | MirOp::LeaAddr { .. }
            | MirOp::UpdateMem { .. }
            | MirOp::UpdateReg { .. }
            | MirOp::UpdateIndexedMem { .. }
            | MirOp::AddByteToWordMem { .. }
            | MirOp::SubByteFromWordMem { .. }
            | MirOp::MachineBlock { .. } => false,
            MirOp::BinaryDirectIndexedByte {
                source: crate::mir6502::ir::MirByteIndexedSource::FixedIndirectY { .. },
                ..
            } => true,
            MirOp::BinaryDirectIndexedByte { .. } => false,
        })
    })
}

fn routine_uses_address_advance(routine: &MirRoutine) -> bool {
    routine.blocks.iter().any(|block| {
        block.ops.iter().any(|op| match op {
            MirOp::AdvanceAddress { .. }
            | MirOp::MaterializeIndexedAddress { scale: 3, .. } => true,
            MirOp::CopyBytes {
                source,
                destination,
                ..
            } => {
                addr_requires_address_advance(source) || addr_requires_address_advance(destination)
            }
            _ => false,
        })
    })
}

fn addr_requires_pointer_scratch(addr: &MirAddr) -> bool {
    matches!(
        addr,
        MirAddr::ComputedIndex { .. }
            | MirAddr::PointerCell { .. }
            | MirAddr::PointerIndex { .. }
            | MirAddr::Deref { .. }
    )
}

fn addr_requires_address_advance(addr: &MirAddr) -> bool {
    matches!(
        addr,
        MirAddr::ComputedIndex { .. } | MirAddr::PointerIndex { .. }
    )
}

fn addr_contains_deref(addr: &MirAddr) -> bool {
    matches!(addr, MirAddr::Deref { .. })
}

pub(super) fn reserve_used_fixed_zero_page_slots(routine: &mut MirRoutine) {
    let mut slots = routine.frame.fixed_zero_page.clone();
    for block in &routine.blocks {
        for op in &block.ops {
            collect_op_fixed_zero_page(op, &mut slots);
        }
    }
    routine.frame.fixed_zero_page = slots;
}

fn collect_op_fixed_zero_page(op: &MirOp, slots: &mut Vec<MirFixedZpSlot>) {
    match op {
        MirOp::ReadVolatileByte { source: mem }
        | MirOp::WriteVolatileByte { destination: mem, .. }
        | MirOp::Load {
            src: MirAddr::Direct(mem),
            ..
        } => collect_mem_fixed_zero_page(mem, slots),
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            ..
        } => collect_mem_fixed_zero_page(mem, slots),
        MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY { zp },
            ..
        }
        | MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { zp },
            ..
        } => collect_consumer_fixed_zero_page(
            MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
            slots,
        ),
        MirOp::BinaryDirectIndexedByte {
            source: crate::mir6502::ir::MirByteIndexedSource::Absolute { base, .. },
            ..
        } => collect_mem_fixed_zero_page(base, slots),
        MirOp::BinaryDirectIndexedByte {
            source: crate::mir6502::ir::MirByteIndexedSource::FixedIndirectY { zp },
            ..
        } => collect_consumer_fixed_zero_page(
            MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
            slots,
        ),
        MirOp::UpdateMem { mem, .. } | MirOp::UpdateIndexedMem { base: mem, .. } => {
            collect_mem_fixed_zero_page(mem, slots)
        }
        MirOp::AddByteToWordMem { mem, value, .. } | MirOp::SubByteFromWordMem { mem, value } => {
            collect_mem_fixed_zero_page(mem, slots);
            collect_value_fixed_zero_page(value, slots);
        }
        MirOp::OffsetPointerByIndirectByte { dst, source, .. }
        | MirOp::OffsetPointerByIndirectBytePlusOne { dst, source, .. } => {
            collect_mem_fixed_zero_page(dst, slots);
            if matches!(op, MirOp::OffsetPointerByIndirectBytePlusOne { .. }) {
                collect_mem_fixed_zero_page(&offset_mem(dst, 1), slots);
            }
            collect_consumer_fixed_zero_page(*source, slots);
        }
        MirOp::MaterializeAddress { consumer, value } => {
            collect_consumer_fixed_zero_page(*consumer, slots);
            collect_value_fixed_zero_page(value, slots);
        }
        MirOp::AdvanceAddress {
            consumer, index, ..
        } => {
            collect_consumer_fixed_zero_page(*consumer, slots);
            collect_value_fixed_zero_page(index, slots);
            collect_fixed_zero_page_slot(MirFixedZpSlot(super::POINTER_SCRATCH_LO), slots);
            collect_fixed_zero_page_slot(MirFixedZpSlot(super::POINTER_SCRATCH_HI), slots);
            collect_fixed_zero_page_slot(MirFixedZpSlot(super::POINTER_INDEX_SCRATCH_LO), slots);
            collect_fixed_zero_page_slot(MirFixedZpSlot(super::POINTER_INDEX_SCRATCH_HI), slots);
        }
        MirOp::LoadIndirect { consumer, .. } => collect_consumer_fixed_zero_page(*consumer, slots),
        MirOp::StoreIndirect { consumer, src, .. } => {
            collect_consumer_fixed_zero_page(*consumer, slots);
            collect_value_fixed_zero_page(src, slots);
        }
        MirOp::CopyIndirectWord {
            source,
            destination,
            ..
        } => {
            collect_consumer_fixed_zero_page(*source, slots);
            collect_consumer_fixed_zero_page(*destination, slots);
        }
        MirOp::CopyDirectWordToIndirect {
            source,
            destination,
            ..
        } => {
            collect_mem_fixed_zero_page(source, slots);
            collect_consumer_fixed_zero_page(*destination, slots);
        }
        MirOp::CopyIndirectBytesToFixedZp {
            source,
            destinations,
            ..
        } => {
            collect_consumer_fixed_zero_page(*source, slots);
            for destination in destinations {
                collect_fixed_zero_page_slot(*destination, slots);
            }
        }
        MirOp::AbsoluteWordSubToIndirect {
            rhs, destination, ..
        } => {
            collect_mem_fixed_zero_page(rhs, slots);
            collect_consumer_fixed_zero_page(*destination, slots);
        }
        MirOp::IndirectByteCompound { target, source, .. } => {
            collect_consumer_fixed_zero_page(*target, slots);
            collect_consumer_fixed_zero_page(*source, slots);
        }
        MirOp::IndirectWordCompound { target, source, .. } => {
            collect_consumer_fixed_zero_page(*target, slots);
            collect_consumer_fixed_zero_page(*source, slots);
            collect_fixed_zero_page_slot(MirFixedZpSlot(0xAE), slots);
            collect_fixed_zero_page_slot(MirFixedZpSlot(0xAF), slots);
        }
        MirOp::CompareIndirectBytes { left, right, .. }
        | MirOp::CompareIndirectWords { left, right, .. } => {
            collect_consumer_fixed_zero_page(*left, slots);
            collect_consumer_fixed_zero_page(*right, slots);
        }
        MirOp::PackedRealCompare { .. } => {
            for slot in 0xD4..=0xD9 {
                collect_fixed_zero_page_slot(MirFixedZpSlot(slot), slots);
            }
            for slot in 0xE0..=0xE5 {
                collect_fixed_zero_page_slot(MirFixedZpSlot(slot), slots);
            }
        }
        MirOp::PackedRealCopy {
            source,
            destination,
            source_offset,
            destination_offset,
            ..
        } => {
            collect_packed_real_addr_fixed_zero_page(source, *source_offset, slots);
            collect_packed_real_addr_fixed_zero_page(destination, *destination_offset, slots);
        }
        MirOp::Move { src, .. } => collect_value_fixed_zero_page(src, slots),
        MirOp::Call {
            target,
            args,
            effects,
            ..
        } => {
            collect_call_target_fixed_zero_page(target, slots);
            for arg in args {
                collect_value_fixed_zero_page(&arg.value, slots);
            }
            collect_effect_fixed_zero_page(&effects.memory_reads, slots);
            collect_effect_fixed_zero_page(&effects.memory_writes, slots);
        }
        MirOp::RuntimeHelper { effects, .. } | MirOp::SArgsCapture { effects, .. }
        | MirOp::Barrier { effects }
        | MirOp::MachineBlock { effects, .. } => {
            collect_effect_fixed_zero_page(&effects.memory_reads, slots);
            collect_effect_fixed_zero_page(&effects.memory_writes, slots);
        }
        MirOp::Compare { left, right, .. } | MirOp::Binary { left, right, .. } => {
            collect_value_fixed_zero_page(left, slots);
            collect_value_fixed_zero_page(right, slots);
        }
        _ => {}
    }
}

fn collect_effect_fixed_zero_page(effect: &MirMemoryEffect, slots: &mut Vec<MirFixedZpSlot>) {
    let MirMemoryEffect::Regions(regions) = effect else {
        return;
    };
    for region in regions
        .iter()
        .filter(|region| region.kind == MirMemoryRegionKind::ZeroPage)
    {
        let end = region.offset.saturating_add(region.size).min(0x100);
        for address in region.offset.min(0x100)..end {
            collect_fixed_zero_page_slot(MirFixedZpSlot(address as u8), slots);
        }
    }
}

fn collect_packed_real_addr_fixed_zero_page(
    addr: &MirAddr,
    base_offset: u16,
    slots: &mut Vec<MirFixedZpSlot>,
) {
    match addr {
        MirAddr::Direct(MirMem::FixedZeroPage(slot)) => {
            for lane in 0..6u16 {
                collect_fixed_zero_page_slot(
                    MirFixedZpSlot(
                        slot.0
                            .saturating_add(base_offset.saturating_add(lane) as u8),
                    ),
                    slots,
                );
            }
        }
        MirAddr::FixedIndirectIndexedY { zp } => collect_consumer_fixed_zero_page(
            MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: *zp }),
            slots,
        ),
        MirAddr::PointerCell { ptr, .. } | MirAddr::PointerIndex { ptr, .. } => {
            collect_mem_fixed_zero_page(ptr, slots)
        }
        MirAddr::ComputedIndex { base, index, .. } => {
            collect_value_fixed_zero_page(base, slots);
            collect_value_fixed_zero_page(index, slots);
        }
        MirAddr::Deref { ptr, .. } => collect_value_fixed_zero_page(ptr, slots),
        _ => {}
    }
}

fn collect_consumer_fixed_zero_page(consumer: MirAddressConsumer, slots: &mut Vec<MirFixedZpSlot>) {
    match consumer.pointer_pair() {
        MirPointerPair::Fixed { lo } => {
            collect_fixed_zero_page_slot(lo, slots);
            collect_fixed_zero_page_slot(MirFixedZpSlot(lo.0.saturating_add(1)), slots);
        }
        MirPointerPair::Virtual(_) => {}
    }
}

fn collect_call_target_fixed_zero_page(target: &MirCallTarget, slots: &mut Vec<MirFixedZpSlot>) {
    if let MirCallTarget::Indirect { target, .. } = target {
        collect_value_fixed_zero_page(target, slots);
    }
}

fn collect_value_fixed_zero_page(value: &MirValue, slots: &mut Vec<MirFixedZpSlot>) {
    match value {
        MirValue::PointerCell(mem) => collect_mem_fixed_zero_page(mem, slots),
        MirValue::Word { lo, hi } => {
            collect_value_fixed_zero_page(lo, slots);
            collect_value_fixed_zero_page(hi, slots);
        }
        _ => {}
    }
}

fn collect_mem_fixed_zero_page(mem: &MirMem, slots: &mut Vec<MirFixedZpSlot>) {
    if let MirMem::FixedZeroPage(slot) = mem {
        collect_fixed_zero_page_slot(*slot, slots);
    }
}

fn collect_fixed_zero_page_slot(slot: MirFixedZpSlot, slots: &mut Vec<MirFixedZpSlot>) {
    if !slots.contains(&slot) {
        slots.push(slot);
    }
}

pub(super) fn allocate_zero_page_slots(program: &mut MirProgram, source_zero_page: &[MirFixedZpSlot]) {
    for routine in &mut program.routines {
        assign_scratch(&mut routine.frame, source_zero_page);
    }
}

pub(super) fn assign_scratch(frame: &mut MirFrame, source_zero_page: &[MirFixedZpSlot]) {
    let mut available = free_scratch_bytes(frame, source_zero_page, &[]);
    for slot in &frame.virtual_zero_page {
        if frame
            .zero_page_allocations
            .iter()
            .any(|allocation| allocation.slot == *slot)
        {
            continue;
        }
        let Some(start) = available.next() else { break };
        frame.zero_page_allocations.push(MirZpAllocation {
            slot: *slot,
            start: MirFixedZpSlot(start),
            size: 1,
        });
    }
}

/// Only these additional bytes were advertised to callers during scheduling.
/// An unscheduled routine has no entry. An empty mask forbids new local spills.
#[derive(Default)]
pub(in crate::mir6502) struct SpillReservations(BTreeMap<RoutineId, u16>);

impl SpillReservations {
    pub(in crate::mir6502) fn reserve(
        &mut self,
        routine: &MirRoutine,
        source: &[MirFixedZpSlot],
        count: usize,
        subtree: &mut BTreeSet<u8>,
    ) {
        let mut mask = 0;
        for byte in spill_reservations(&routine.frame, source, count) {
            mask |= 1 << (byte - 0xe0);
            subtree.insert(byte);
        }
        self.0.insert(routine.id, mask);
    }

    pub(super) fn available(
        &self,
        routine: &MirRoutine,
        source: &[MirFixedZpSlot],
    ) -> impl Iterator<Item = u8> + use<> {
        let mask = self.0.get(&routine.id).copied().unwrap_or(u16::MAX);
        free_scratch_bytes(&routine.frame, source, &[])
            .filter(move |&byte| mask & (1 << (byte - 0xe0)) != 0)
    }
}

pub(super) fn spill_reservations(
    frame: &MirFrame, source: &[MirFixedZpSlot], remaining_spills: usize,
) -> impl Iterator<Item = u8> + use<> {
    free_scratch_bytes(frame, source, &[]).take(remaining_spills)
}

fn free_scratch_bytes(
    frame: &MirFrame,
    source: &[MirFixedZpSlot],
    additional: &[MirFixedZpSlot],
) -> impl Iterator<Item = u8> + use<> {
    let mut used = [false; 256];
    for fixed in source.iter().chain(&frame.fixed_zero_page).chain(additional) {
        used[usize::from(fixed.0)] = true;
    }
    for allocation in &frame.zero_page_allocations {
        mark_zp_range(&mut used, allocation.start.0, allocation.size);
    }
    (0xe0..=0xef).filter(move |&byte| !used[usize::from(byte)])
}

/// Core coloring assigns one first-free byte per virtual scratch slot. When a
/// new source home occupies an old scratch byte, callers must allow room for
/// the replacement as well. Only physical bytes travel up the call graph.
pub(in crate::mir6502) fn displaced_scratch_bytes(
    input: &MirProgram,
    selected: &MirFrame,
    proposed: &MirFrame,
    source: Option<&[MirFixedZpSlot]>,
) -> Vec<u8> {
    let named = &proposed.named_zp_reservations;
    let mut displaced = 0;
    let mut replacements = Vec::new();
    for allocation in &selected.zero_page_allocations {
        if allocation.size != 1 || selected.fixed_zero_page.contains(&allocation.start) {
            continue;
        }
        if named.contains(&allocation.start) {
            displaced += 1;
        } else if displaced != 0 {
            // Moving the first virtual slot shifts subsequent slots too.
            // A later slot whose only store vanished during cleanup can
            // now receive a live write from an earlier slot. Its old write
            // summary alone cannot protect a caller live across this call.
            replacements.push(allocation.start.0);
        }
    }
    if displaced != 0 {
        let ordinary;
        let slots = match source {
            Some(bytes) => bytes,
            None => {
                ordinary = source_zero_page_slots(input);
                &ordinary
            }
        };
        replacements.extend(free_scratch_bytes(selected, slots, named).take(displaced));
    }
    replacements
}

#[test]
fn provider_displacement_includes_reused_scratch_after_the_first_collision() {
    use crate::mir6502::ir::MirZpSlot;
    let program = MirProgram {
        globals: vec![], routines: vec![], statics: vec![], machine_blocks: vec![],
        runtime_helpers: vec![],
    };
    let mut selected = MirFrame::default();
    for (slot, start) in [0xe0, 0xe1, 0xe2].into_iter().enumerate() {
        selected.zero_page_allocations.push(MirZpAllocation {
            slot: MirZpSlot(slot as u32), start: MirFixedZpSlot(start), size: 1,
        });
    }
    let mut proposed = MirFrame::default();
    let affected = |p: &MirFrame| displaced_scratch_bytes(&program, &selected, p, None);
    assert!(affected(&proposed).is_empty());
    proposed.reserve_named_lane(MirFixedZpSlot(0xe1));
    assert_eq!(affected(&proposed), [0xe2, 0xe3]);
    proposed.reserve_named_lane(MirFixedZpSlot(0xe0));
    assert_eq!(affected(&proposed), [0xe2, 0xe3, 0xe4]);
}

/// Resolve virtual address-consumer pairs after zero-page allocation. Virtual
/// memory homes retain their logical identities for layout, while an
/// emitter-ready address consumer names the selected physical pair.
pub(super) fn resolve_virtual_address_consumers(program: &mut MirProgram) {
    for routine in &mut program.routines {
        let allocations = routine
            .frame
            .zero_page_allocations
            .iter()
            .map(|allocation| (allocation.slot, allocation.start))
            .collect::<BTreeMap<_, _>>();
        for block in &mut routine.blocks {
            for op in &mut block.ops {
                resolve_op_consumers(op, &allocations);
            }
        }
    }
}

fn resolve_op_consumers(
    op: &mut MirOp,
    allocations: &BTreeMap<crate::mir6502::ir::MirZpSlot, MirFixedZpSlot>,
) {
    match op {
        MirOp::MaterializeAddress { consumer, .. }
        | MirOp::MaterializeIndexedAddress { consumer, .. }
        | MirOp::AdvanceAddress { consumer, .. }
        | MirOp::LoadIndirect { consumer, .. }
        | MirOp::StoreIndirect { consumer, .. } => resolve_consumer(consumer, allocations),
        MirOp::OffsetPointerByIndirectByte { source, .. }
        | MirOp::OffsetPointerByIndirectBytePlusOne { source, .. }
        | MirOp::CopyIndirectBytesToFixedZp { source, .. } => resolve_consumer(source, allocations),
        MirOp::CopyIndirectWord {
            source,
            destination,
            ..
        }
        | MirOp::IndirectByteCompound {
            target: destination,
            source,
            ..
        }
        | MirOp::IndirectWordCompound {
            target: destination,
            source,
            ..
        } => {
            resolve_consumer(source, allocations);
            resolve_consumer(destination, allocations);
        }
        MirOp::CopyDirectWordToIndirect { destination, .. }
        | MirOp::AbsoluteWordSubToIndirect { destination, .. } => {
            resolve_consumer(destination, allocations)
        }
        MirOp::CompareIndirectBytes { left, right, .. }
        | MirOp::CompareIndirectWords { left, right, .. } => {
            resolve_consumer(left, allocations);
            resolve_consumer(right, allocations);
        }
        MirOp::LoadImm { .. }
        | MirOp::Load { .. }
        | MirOp::Store { .. }
        | MirOp::CopyBytes { .. }
        | MirOp::Move { .. }
        | MirOp::LeaAddr { .. }
        | MirOp::ComputeAddress { .. }
        | MirOp::Extend { .. }
        | MirOp::Truncate { .. }
        | MirOp::Unary { .. }
        | MirOp::Binary { .. }
        | MirOp::UpdateMem { .. }
        | MirOp::UpdateReg { .. }
        | MirOp::UpdateIndexedMem { .. }
        | MirOp::BinaryDirectIndexedByte { .. }
        | MirOp::AddByteToWordMem { .. }
        | MirOp::SubByteFromWordMem { .. }
        | MirOp::Compare { .. }
        | MirOp::CompareDirectIndexedBytes { .. }
        | MirOp::PackedRealCompare { .. }
        | MirOp::PackedRealCopy { .. }
        | MirOp::Call { .. }
        | MirOp::RuntimeHelper { .. }
        | MirOp::SArgsCapture { .. }
        | MirOp::ReadVolatileByte { .. }
        | MirOp::WriteVolatileByte { .. }
        | MirOp::Barrier { .. }
        | MirOp::MachineBlock { .. } => {}
    }
}

fn resolve_consumer(
    consumer: &mut MirAddressConsumer,
    allocations: &BTreeMap<crate::mir6502::ir::MirZpSlot, MirFixedZpSlot>,
) {
    let MirPointerPair::Virtual(slot) = consumer.pointer_pair() else {
        return;
    };
    let Some(lo) = allocations.get(&slot).copied() else {
        return;
    };
    *consumer = match *consumer {
        MirAddressConsumer::LiveIndirectIndexedY(_) => {
            MirAddressConsumer::LiveIndirectIndexedY(MirPointerPair::Fixed { lo })
        }
        MirAddressConsumer::IndirectIndexedY(_) => {
            MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo })
        }
        MirAddressConsumer::PagedIndirectIndexedY(_) => {
            MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed { lo })
        }
        MirAddressConsumer::ScaledIndirectIndexedY(_) => {
            MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed { lo })
        }
    };
}

pub(super) fn source_zero_page_slots(program: &MirProgram) -> Vec<MirFixedZpSlot> {
    let mut bytes = program.declared_zero_page();
    bytes.extend(crate::mir6502::parameter_homes::persistent::slots(program));
    bytes.into_iter().map(MirFixedZpSlot).collect()
}

pub(super) fn mark_zp_range(used: &mut [bool; 256], start: u8, size: u8) {
    for offset in 0..size {
        used[start.wrapping_add(offset) as usize] = true;
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_program_pool_follows_the_retained_core() {
    use crate::mir6502::{self as mir, ir::MirZpSlot, trace::Trace};
    let n = mir::selection::transaction_tests::source(
        "CARD FUNC Scan(BYTE POINTER p) WHILE p^ DO p==+1 OD RETURN(p)
         CARD FUNC Hold(CARD keep) Scan(1536) RETURN(keep+1)
         PROC Legacy() CARD saved=$E1 [$A5 $E0 $85 $E4] RETURN
         PROC Main() Legacy() Hold(1) RETURN",
    );
    let cfg = mir::Mir6502Config { enable_small_leaf_inlining: false, ..mir::Mir6502Config::optimized() };
    let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
    let mut trace = Trace::with_counts(counts.clone());
    trace.initial_zp = true;
    let input = mir::lower_program(&n).unwrap();
    let mut trial = super::prefix::Trial::new(crate::runtime::Runtime::Standalone, None, false);
    let (expanded, retained) = super::materialize_prepared(
        &mut trial, input, &cfg, 0x3000, false, &trace,
    ).unwrap();
    let prepared = mir::preparation::PreparedProgram::new(expanded, retained);
    let cp = prepared.checkpoint().unwrap();
    let pool = cp.input.pool.as_ref().unwrap();
    let slots = pool.scratch.as_deref().unwrap();
    assert!([0xe0, 0xe1, 0xe2, 0xe4].into_iter().all(|b| pool.contains(b)));
    let mut scratch = cp.input.program.clone();
    scratch.routines[0].frame = MirFrame::default();
    scratch.routines[0].frame.virtual_zero_page.push(MirZpSlot(0));
    allocate_zero_page_slots(&mut scratch, slots);
    let frame = &scratch.routines[0].frame;
    assert_eq!(frame.zero_page_allocations[0].start.0, 0xe3);
    let mut proposed = frame.clone();
    proposed.reserve_named_lane(MirFixedZpSlot(0xe3));
    assert_eq!(displaced_scratch_bytes(&scratch, frame, &proposed, Some(slots)), [0xe5]);
    assert!(mir::parameter_homes::early::predict(&cp, &cfg, 0x3000).unwrap().is_some());
    assert_eq!(counts.borrow()["zp_program_scans"], 1);
}
