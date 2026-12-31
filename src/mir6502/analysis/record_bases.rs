//! Complete resident base facts with final physical aliases, not record types.
use super::{
    effects::classify_op,
    sites::{MirRoutineGeneration, MirSite},
};
use crate::mir6502::ir::*;
use std::collections::{BTreeMap, BTreeSet};

pub(in crate::mir6502) mod retention;

/// Declaration identity survives physical placement, including aliases and
/// duplicate addresses. Protection remains conservative unless a consumer has
/// a separate, current invocation proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum SourceObject {
    Global(crate::nir::SymbolId),
    Static(crate::nir::SymbolId),
    Routine { owner: RoutineId, slot: MirStorageId, base: MirStorageBase },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum SourceBinding {
    Parameter(MirParamHome),
    Local(MirLocalHome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct SourceStorage {
    pub object: SourceObject,
    pub binding: Option<SourceBinding>,
    pub offset: u16,
    pub address: u16,
    pub bytes: u16,
}

impl SourceStorage {
    pub fn contains(&self, address: u16) -> bool {
        address.wrapping_sub(self.address) < self.bytes
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirPhysicalMemory {
    entries: Vec<(RoutineId, MirMem, u16, bool)>,
    owned_data: Vec<(u16, u16)>,
    globals: BTreeMap<crate::nir::SymbolId, (u16, u16, bool)>,
    machine_blocks: BTreeMap<(RoutineId, MirMachineBlockId), Vec<std::ops::Range<u16>>>,
    execution_ranges: Option<Vec<(u16, u16)>>,
    /// The emitted program interval through its deferred storage and SET relocations.
    pub(in crate::mir6502) program_image: Option<std::ops::Range<u16>>,
    source_storage: Option<Vec<SourceStorage>>,
    // Proof-only identities after declaration pruning; never physical addresses.
    retired_private: std::collections::BTreeSet<(RoutineId, MirSpillId)>,
}
impl MirPhysicalMemory {
    /// Diagnostic payload estimate. Excludes allocator and tree node overhead.
    pub(in crate::mir6502) fn proof_payload_bytes(&self) -> usize {
        use std::mem::size_of_val;
        size_of_val(self) + size_of_val(self.entries.as_slice()) + size_of_val(self.owned_data.as_slice())
            + self.globals.iter().map(|(k,v)| size_of_val(k)+size_of_val(v)).sum::<usize>()
            + self.machine_blocks.iter().map(|(k,v)| size_of_val(k)+size_of_val(v.as_slice())).sum::<usize>()
            + self.execution_ranges.as_deref().map_or(0, size_of_val)
            + self.source_storage.as_deref().map_or(0, size_of_val)
            + self.retired_private.iter().map(size_of_val).sum::<usize>()
    }

    /// Block order may reorder first encounters of the same memory operands.
    /// All addresses, observation flags and protected intervals must agree.
    pub(in crate::mir6502) fn same_layout(&self, other: &Self) -> bool {
        self.program_image == other.program_image
            && self.machine_blocks == other.machine_blocks
            && self.owned_data == other.owned_data
            && self.globals == other.globals
            && self.execution_ranges == other.execution_ranges
            && self.source_storage == other.source_storage
            && self.retired_private == other.retired_private
            && self.entries.len() == other.entries.len()
            && self.entries.iter().collect::<BTreeSet<_>>() == other.entries.iter().collect()
    }

    pub(in crate::mir6502) fn no_direct_observer(&self, range: std::ops::Range<u16>) -> bool {
        self.source_storage.as_ref().is_some_and(|objects| objects.iter().all(|obj| {
            !range.contains(&obj.address) && !obj.contains(range.start)
        })) && self.entries.iter().all(|(_, _, address, _)| !range.contains(address))
    }


    pub(in crate::mir6502) fn record_machine_block(
        &mut self,
        owner: RoutineId,
        block: MirMachineBlockId,
        range: std::ops::Range<u16>,
    ) {
        self.machine_blocks.entry((owner, block)).or_default().push(range);
    }

    pub(in crate::mir6502) fn machine_block_byte(
        &self,
        owner: RoutineId,
        block: MirMachineBlockId,
        offset: u16,
    ) -> Option<Vec<u16>> {
        self.machine_blocks.get(&(owner, block))?.iter().map(|range| {
            let address = range.start.checked_add(offset)?;
            range.contains(&address).then_some(address)
        }).collect()
    }
    /// The pruning transaction must first prove this deleted byte unexposed,
    /// unobserved and absent from the candidate. Missing placement alone is not
    /// such a certificate. Only symbolic value replay consumes this fact.
    pub(in crate::mir6502) fn retire_private_spill(&mut self, owner: RoutineId, id: MirSpillId) -> bool {
        if self.address(owner, &MirMem::Spill { id, offset: 0 }).is_some() {
            return false;
        }
        self.retired_private.insert((owner, id));
        true
    }
    fn retired_home(&self, owner: RoutineId, mem: &MirMem) -> Option<(RoutineId, MirSpillId)> {
        match mem {
            MirMem::Spill { id, offset: 0 } if self.retired_private.contains(&(owner, *id)) => {
                Some((owner, *id))
            }
            _ => None,
        }
    }
    /// All declared source objects, including unused declarations, aliases and
    /// descriptor backing. An incomplete inventory grants no ownership proof.
    pub(in crate::mir6502) fn protect_source_storage(&mut self, ranges: Option<Vec<SourceStorage>>) {
        self.source_storage = ranges;
    }
    pub(in crate::mir6502) fn source_storage_disjoint(&self, address: u16) -> bool {
        self.source_storage.as_ref().is_some_and(|ranges| {
            ranges
                .iter()
                .all(|object| !object.contains(address))
        })
    }
    pub(in crate::mir6502) fn source_storage(&self) -> Option<&[SourceStorage]> {
        self.source_storage.as_deref()
    }
    pub(in crate::mir6502) fn protect_execution_ranges(&mut self, ranges: Vec<(u16, u16)>) {
        self.execution_ranges = ranges
            .iter()
            .all(|(start, end)| start <= end)
            .then_some(ranges);
    }
    /// A retention-only physical RAM query. It grants no object ownership or
    /// capacity, and keeps the tail outside a source arena in the footprint.
    pub(in crate::mir6502) fn retention_ram_range(&self, start: u16, end: u32) -> bool {
        u32::from(start) < end
            && start >= 0x400
            && end <= 0x8000
            && self.execution_ranges.as_ref().is_some_and(|ranges| {
                !ranges
                    .iter()
                    .any(|&(a, b)| u32::from(start) < u32::from(b) && u32::from(a) < end)
            })
    }
    pub(in crate::mir6502) fn execution_disjoint(&self, address: u16) -> bool {
        self.execution_range_disjoint(address, address)
    }
    /// Inclusive access bounds against half-open executable ranges.
    pub(in crate::mir6502) fn execution_range_disjoint(&self, first: u16, last: u16) -> bool {
        first <= last && self.execution_ranges.as_ref().is_some_and(|ranges| {
            !ranges.iter().any(|&(a, b)| a < b && a <= last && first < b)
        })
    }
    pub(in crate::mir6502) fn global(
        &mut self,
        id: crate::nir::SymbolId,
        address: u16,
        size: u16,
        ordinary: bool,
    ) {
        self.globals.insert(id, (address, size, ordinary));
    }
    pub(in crate::mir6502) fn contains_ordinary_global_range(
        &self, mem: &MirMem, address: u16, bytes: u16,
    ) -> bool {
        let MirMem::Global { id, offset } = *mem else { return false; };
        self.globals.get(&id).is_some_and(|&(start, size, ordinary)| {
            ordinary && start.checked_add(offset) == Some(address)
                && offset.checked_add(bytes).is_some_and(|end| end <= size)
        })
    }
    pub(in crate::mir6502) fn own_data(&mut self, address: u16, bytes: u16) {
        if bytes > 0 && !self.owned_data.contains(&(address, bytes)) {
            self.owned_data.push((address, bytes));
        }
    }
    pub(in crate::mir6502) fn contains_write(&self, address: u16, bytes: u16) -> bool {
        // The initial proof uses RAM common to both Atari execution profiles;
        // cartridge and hardware windows cannot certify mutable data.
        (0..bytes).all(|n| (0x400..0x8000).contains(&address.wrapping_add(n)))
            && self.owned_data.iter().any(|(start, size)| {
                u32::from(address.wrapping_sub(*start)) + u32::from(bytes) <= u32::from(*size)
            })
    }
    pub(in crate::mir6502) fn insert(
        &mut self,
        routine: RoutineId,
        mem: MirMem,
        address: u16,
        ordinary: bool,
    ) {
        if !self
            .entries
            .iter()
            .any(|(r, m, _, _)| *r == routine && *m == mem)
        {
            self.entries.push((routine, mem, address, ordinary));
        }
    }
    pub(in crate::mir6502) fn address(&self, routine: RoutineId, mem: &MirMem) -> Option<u16> {
        match mem {
            MirMem::FixedZeroPage(s) => Some(u16::from(s.0)),
            MirMem::Absolute(a) => Some(*a),
            MirMem::Global { id, offset } if self.globals.contains_key(id) => self
                .globals
                .get(id)
                .and_then(|(base, size, _)| (*offset <= *size).then(|| base.wrapping_add(*offset))),
            _ => self
                .entries
                .iter()
                .find_map(|(r, m, a, _)| (*r == routine && m == mem).then_some(*a)),
        }
    }
    /// Source assembler symbols address their declared data, including descriptor
    /// backing. This differs from a normal load of the descriptor's pointer cell.
    pub(in crate::mir6502) fn assembly_address(&self, owner: RoutineId, mem: &MirMem) -> Option<u16> {
        let offset = match mem {
            MirMem::Global { offset, .. } | MirMem::Static { offset, .. }
            | MirMem::Param { offset, .. } | MirMem::Local { offset, .. } => *offset,
            _ => return self.address(owner, mem),
        };
        let mut candidates = self.source_storage()?.iter().filter(|record| match (&record.object, mem) {
            (SourceObject::Global(a), MirMem::Global { id: b, .. })
            | (SourceObject::Static(a), MirMem::Static { id: b, .. }) => a == b,
            (SourceObject::Routine { owner: a, base, .. }, MirMem::Param { id, .. }) =>
                *a == owner && *base == MirStorageBase::Param(*id),
            (SourceObject::Routine { owner: a, base, .. }, MirMem::Local { id, .. }) =>
                *a == owner && matches!(base, MirStorageBase::Local(b) | MirStorageBase::LocalAlias { id: b, .. } if b == id),
            _ => false,
        }).filter_map(|record| {
            let lane = if matches!(record.binding, Some(SourceBinding::Parameter(MirParamHome::Lanes(_)))) {
                offset.checked_sub(record.offset)?
            } else { offset };
            (lane < record.bytes).then_some(())?;
            record.address.checked_add(lane)
        });
        let address = candidates.next()?;
        candidates.next().is_none().then_some(address)
    }

    pub(in crate::mir6502) fn ordinary(&self, routine: RoutineId, mem: &MirMem) -> bool {
        if let MirMem::Global { id, offset } = mem
            && let Some((address, size, true)) = self.globals.get(id)
        {
            return *offset < *size && (0x400..0x8000).contains(&address.wrapping_add(*offset));
        }
        self.entries.iter().any(|(r, m, a, normal)| {
            *r == routine
                && m == mem
                && *normal
                && ((0x400..0x8000).contains(a)
                    || (*a < 0x100 && matches!(m, MirMem::ZeroPage(_) | MirMem::Spill { .. })))
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct RecordBaseOptions {
    pub writes: bool,
    pub parameter_origins: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ByteValue {
    Constant(u8),
    Memory(u16),
}
impl ByteValue {
    fn affected(self, start: u16, bytes: u16) -> bool {
        matches!(self, Self::Memory(address) if address.wrapping_sub(start)<bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct RecordBaseProof {
    pub routine: RoutineId,
    pub generation: MirRoutineGeneration,
    pub site: MirSite,
    pub pair: u8,
    values: [ByteValue; 2],
    definitions: [usize; 2],
    pub options: RecordBaseOptions,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct State {
    registers: [Option<ByteValue>; 3],
    pairs: BTreeMap<u8, (ByteValue, usize)>,
    cells: BTreeMap<u16, ByteValue>,
    // Retain known origins only; an unknown store creates no invented address
    // or identity. Physical writes invalidate captured origins as usual.
    private_cells: BTreeMap<(RoutineId, MirSpillId), ByteValue>,
}
fn reg(reg: MirReg) -> usize {
    match reg {
        MirReg::A => 0,
        MirReg::X => 1,
        MirReg::Y => 2,
    }
}
fn pair_slot(slot: u8) -> bool {
    (0xAA..=0xAF).contains(&slot)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Observation {
    Local,
    Resident,
    SetupPrefix,
}

// Only a setup query may keep existing origins across this read. The
// operand never acquires an ordinary-memory identity. The emitter uses
// the incoming A and a direct ADC or SBC, with optional carry setup.
fn reads_zp_byte_in_a(
    op: &MirOp,
    effect: &super::effects::MirOpEffectSummary,
    memory: &MirPhysicalMemory,
) -> bool {
    let MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(mem @ MirMem::Global { id, offset }),
        width: MirWidth::Byte,
        carry_in: Some(carry),
        ..
    } = op
    else {
        return false;
    };
    if !matches!(
        (op, carry),
        (MirBinaryOp::Add, MirCarryIn::Clear | MirCarryIn::FromPrevious)
            | (MirBinaryOp::Sub, MirCarryIn::Set | MirCarryIn::FromPrevious)
    ) {
        return false;
    }
    let Some(&(base, size, _)) = memory.globals.get(id) else {
        return false;
    };
    let m = &effect.memory;
    *offset < size
        && base.checked_add(*offset).is_some_and(|a| a < 256)
        && matches!(m.direct_reads.as_slice(), [read] if read.bytes == 1 && read.base == *mem)
        && !m.blocks_motion()
        && !m.opaque
        && !m.indirect_reads
        && !m.indirect_writes
        && !m.may_write_any
        && m.direct_writes.is_empty()
        && matches!(m.structured_reads, MirMemoryEffect::None)
        && matches!(m.structured_writes, MirMemoryEffect::None)
        && effect.addresses.pair_writes.is_empty()
        && effect.homes.writes.is_empty()
        && !effect.homes.unknown_writes
}

impl State {
    fn value(
        &self,
        value: &MirValue,
        routine: RoutineId,
        memory: &MirPhysicalMemory,
        options: RecordBaseOptions,
    ) -> Option<ByteValue> {
        match value {
            MirValue::ConstU8(v) => Some(ByteValue::Constant(*v)),
            MirValue::ConstU16(v) if *v <= 255 => Some(ByteValue::Constant(*v as u8)),
            MirValue::Def(MirDef::Reg(r)) => self.registers[reg(*r)],
            MirValue::StorageAddrByte { mem, byte } if *byte <= 1 => memory
                .address(routine, mem)
                .map(|a| ByteValue::Constant(a.to_le_bytes()[*byte as usize])),
            MirValue::PointerCell(mem) => {
                if let Some(home) = memory.retired_home(routine, mem) {
                    return self.private_cells.get(&home).copied();
                }
                if !memory.ordinary(routine, mem) {
                    return None;
                }
                let address = memory.address(routine, mem)?;
                // Entry parameters start unknown. Only completed stores in
                // this block establish bounded origins; ABI-private homes
                // do not certify a closed set of callers or entries.
                if !matches!(mem, MirMem::Param { .. }) || options.parameter_origins {
                    if let Some(v) = self.cells.get(&address) {
                        return Some(*v);
                    }
                }
                Some(ByteValue::Memory(address))
            }
            _ => None,
        }
    }
    fn write(&mut self, address: u16, bytes: u16) {
        self.pairs.retain(|slot, (value, _)| {
            u16::from(*slot).wrapping_sub(address) >= bytes && !value.affected(address, bytes)
        });
        self.cells.retain(|cell, value| {
            cell.wrapping_sub(address) >= bytes && !value.affected(address, bytes)
        });
        self.private_cells.retain(|_, value| !value.affected(address, bytes));
        for value in &mut self.registers {
            if value.is_some_and(|v| v.affected(address, bytes)) {
                *value = None;
            }
        }
    }
    fn observe(
        &mut self,
        op: &MirOp,
        index: usize,
        routine: RoutineId,
        memory: &MirPhysicalMemory,
        options: RecordBaseOptions,
    ) {
        self.observe_with(op, index, routine, memory, options, Observation::Local);
    }

    fn observe_with(
        &mut self,
        op: &MirOp,
        index: usize,
        routine: RoutineId,
        memory: &MirPhysicalMemory,
        options: RecordBaseOptions,
        observation: Observation,
    ) {
        if let MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(source)),
            width: MirWidth::Byte,
        } = op
            && let Some(home) = memory.retired_home(routine, mem)
        {
            self.private_cells.remove(&home);
            if let Some(value) = self.registers[reg(*source)] {
                self.private_cells.insert(home, value);
            }
            return;
        }
        let effect = classify_op(op);
        // A physical/absolute-backed input can hide behind a param/local ID
        // or a store's RHS. Its read is a barrier independently of the named
        // destination. Fixed compiler carriers are handled by exact effects.
        if effect.memory.direct_reads.iter().any(|range| {
            !matches!(range.base, MirMem::FixedZeroPage(_))
                && !memory.ordinary(routine, &range.base)
                && !(range.bytes == 1 && memory.retired_home(routine, &range.base).is_some())
        }) && !(observation == Observation::SetupPrefix && reads_zp_byte_in_a(op, &effect, memory))
        {
            *self = Self::default();
        }
        let result = match op {
            MirOp::Load {
                dst: MirDef::Reg(r),
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            } => {
                if !memory.ordinary(routine, mem) && memory.retired_home(routine, mem).is_none() {
                    *self = Self::default();
                }
                Some((
                    *r,
                    self.value(
                        &MirValue::PointerCell(mem.clone()),
                        routine,
                        memory,
                        options,
                    ),
                ))
            }
            MirOp::Move {
                dst: MirDef::Reg(r),
                src,
                width: MirWidth::Byte,
            } => Some((*r, self.value(src, routine, memory, options))),
            MirOp::LoadImm {
                dst: MirDef::Reg(r),
                value,
                width: MirWidth::Byte,
            } => Some((*r, Some(ByteValue::Constant(*value as u8)))),
            _ => None,
        };
        let stored = match op {
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                src,
                width: MirWidth::Byte,
            } => memory
                .address(routine, mem)
                .map(|address| (address, self.value(src, routine, memory, options), src)),
            _ => None,
        };
        if let Some((address, value, source)) = stored {
            if matches!(op, MirOp::Store { dst:MirAddr::Direct(mem), .. }
                if !matches!(mem,MirMem::FixedZeroPage(_)) && !memory.ordinary(routine,mem))
            {
                *self = Self::default();
            } else {
                self.write(address, 1);
            }
            if let Some(value) = value {
                if pair_slot(address as u8) && address <= 255 {
                    self.pairs.insert(address as u8, (value, index));
                }
                self.cells.insert(address, value);
            }
            // A completed direct store establishes equality with its source
            // carrier even when the incoming argument byte was unknown.
            if let MirValue::Def(MirDef::Reg(r)) = source {
                self.registers[reg(*r)] = Some(value.unwrap_or(ByteValue::Memory(address)));
            }
        } else if let Some((lo, offset, width)) = match op {
            MirOp::StoreIndirect {
                consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
                offset,
                ..
            } => Some((*lo, *offset, 1)),
            MirOp::CopyDirectWordToIndirect {
                source,
                destination: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
                destination_offset,
            } if memory.ordinary(routine, source) => Some((*lo, *destination_offset, 2)),
            _ => None,
        } {
            let base = self
                .pairs
                .get(&lo.0)
                .zip(self.pairs.get(&lo.0.wrapping_add(1)))
                .and_then(|(low, high)| match (low.0, high.0) {
                    (ByteValue::Constant(l), ByteValue::Constant(h)) => {
                        Some(u16::from_le_bytes([l, h]))
                    }
                    _ => None,
                });
            if let Some(address) = base
                .filter(|_| options.writes)
                .map(|base| base.wrapping_add(offset))
                .filter(|a| memory.contains_write(*a, width))
            {
                self.write(address, width);
            } else {
                *self = Self::default();
            }
        } else if effect.memory.indirect_writes
            || effect.memory.opaque
            || effect.memory.may_write_any
            || matches!(
                op,
                MirOp::Call { .. }
                    | MirOp::RuntimeHelper { .. }
                    | MirOp::SArgsCapture { .. }
                    | MirOp::MachineBlock { .. }
                    | MirOp::ReadVolatileByte { .. }
                    | MirOp::WriteVolatileByte { .. }
                    | MirOp::Barrier { .. }
            )
        {
            *self = Self::default();
        } else {
            for range in &effect.memory.direct_writes {
                if !matches!(range.base, MirMem::FixedZeroPage(_))
                    && !memory.ordinary(routine, &range.base)
                {
                    *self = Self::default();
                    break;
                }
                if let Some(address) = memory.address(routine, &range.base) {
                    self.write(address, range.bytes);
                } else {
                    *self = Self::default();
                }
            }
        }
        // Implicit constructors and compound operations can clobber a pair
        // without presenting a scalar direct store in the operation stream.
        for home in &effect.addresses.pair_writes {
            if let super::effects::MirHomeByte::FixedZeroPage(slot) = home {
                if stored.is_none_or(|(address, _, _)| address != u16::from(slot.0)) {
                    self.write(u16::from(slot.0), 1);
                }
            }
        }
        for r in [MirReg::A, MirReg::X, MirReg::Y] {
            if effect.may_clobber_reg_compat(r) {
                self.registers[reg(r)] = None;
            }
        }
        if let Some((r, value)) = result {
            self.registers[reg(r)] = value;
        }
    }
}

pub(in crate::mir6502) fn load_source(op: &MirOp) -> Option<MirValue> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Some(MirValue::PointerCell(mem.clone())),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } if !matches!(src, MirValue::Def(_)) => Some(src.clone()),
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value,
            width: MirWidth::Byte,
        } => Some(MirValue::ConstU8(*value as u8)),
        _ => None,
    }
}
fn store_slot(op: &MirOp) -> Option<u8> {
    match op {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Some(slot.0),
        _ => None,
    }
}

pub(in crate::mir6502) fn setup_pair(window: &[MirOp]) -> Option<u8> {
    let [low, low_store, high, high_store] = window else {
        return None;
    };
    load_source(low)?;
    load_source(high)?;
    let pair = store_slot(low_store)?;
    ([0xAA, 0xAC, 0xAE].contains(&pair) && store_slot(high_store)? == pair + 1).then_some(pair)
}

pub(in crate::mir6502) fn prove(
    routine: &MirRoutine,
    generation: MirRoutineGeneration,
    site: MirSite,
    memory: &MirPhysicalMemory,
    options: RecordBaseOptions,
) -> Option<RecordBaseProof> {
    let MirSite::Op {
        block,
        op_index: index,
    } = site
    else {
        return None;
    };
    let block = routine.blocks.iter().find(|b| b.id == block)?;
    let window = block.ops.get(index..index.checked_add(4)?)?;
    let pair = setup_pair(window)?;
    let inputs = [load_source(&window[0])?, load_source(&window[2])?];
    for input in &inputs {
        if let MirValue::PointerCell(mem) = input {
            if !memory.ordinary(routine.id, mem) {
                return None;
            }
            let address = memory.address(routine.id, mem)?;
            if address == u16::from(pair) || address == u16::from(pair + 1) {
                return None;
            }
        }
    }
    let mut state = State::default();
    for (i, op) in block.ops[..index].iter().enumerate() {
        state.observe(op, i, routine.id, memory, options);
    }
    let values = [
        state.value(&inputs[0], routine.id, memory, options)?,
        state.value(&inputs[1], routine.id, memory, options)?,
    ];
    let low = state.pairs.get(&pair)?;
    let high = state.pairs.get(&(pair + 1))?;
    if [low.0, high.0] != values {
        return None;
    }
    Some(RecordBaseProof {
        routine: routine.id,
        generation,
        site,
        pair,
        values,
        definitions: [low.1, high.1],
        options,
    })
}

pub(in crate::mir6502) fn validate(
    proof: &RecordBaseProof,
    routine: &MirRoutine,
    generation: MirRoutineGeneration,
    memory: &MirPhysicalMemory,
) -> bool {
    proof.routine == routine.id
        && proof.generation == generation
        && prove(routine, generation, proof.site, memory, proof.options).as_ref() == Some(proof)
}

/// Rebuild the proof against relocated final data, never transplant old
/// numeric values into a new layout. The operation snapshot and defining sites
/// remain the same; the fresh proof must establish complete equality again.
pub(in crate::mir6502) fn validate_placement(
    proof: &RecordBaseProof,
    routine: &MirRoutine,
    memory: &MirPhysicalMemory,
) -> bool {
    proof.routine == routine.id
        && prove(routine, proof.generation, proof.site, memory, proof.options)
            .is_some_and(|fresh| fresh.pair == proof.pair && fresh.definitions == proof.definitions)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn load(mem: MirMem) -> MirOp {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }
    }
    fn store(mem: MirMem) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    }
    fn sources() -> [MirMem; 2] {
        [0, 1].map(|offset| MirMem::Param {
            id: crate::nir::ParamId(0),
            offset,
        })
    }
    fn setup() -> Vec<MirOp> {
        let [low, high] = sources();
        vec![
            load(low),
            store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
            load(high),
            store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAD))),
        ]
    }
    fn routine(ops: Vec<MirOp>) -> MirRoutine {
        MirRoutine {
            id: RoutineId(0),
            name: "Bases".into(),
            inline: Default::default(),
            direct_result_abi: None,
            scalar_signature: None,
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: vec![],
            effects: MirEffects::default(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "entry".into(),
                params: vec![],
                ops,
                terminator: MirTerminator::Return,
            }],
        }
    }
    fn memory() -> MirPhysicalMemory {
        let mut memory = MirPhysicalMemory::default();
        for (i, mem) in sources().into_iter().enumerate() {
            memory.insert(RoutineId(0), mem, 0x3000 + i as u16, true);
        }
        memory.own_data(0x6000, 32);
        memory
    }
    #[test]
    fn complete_pairs_survive_disjoint_stores_but_not_physical_aliases_or_partial_clobbers() {
        let local = MirMem::Local {
            id: crate::nir::LocalId(0),
            offset: 0,
        };
        let mut map = memory();
        map.insert(RoutineId(0), local.clone(), 0x4000, true);
        let mut ops = setup();
        ops.push(store(local.clone()));
        ops.extend(setup());
        let r = routine(ops);
        let generation = MirRoutineGeneration::initial();
        let site = MirSite::Op {
            block: MirBlockId(0),
            op_index: 5,
        };
        let proof = prove(&r, generation, site, &map, RecordBaseOptions::default()).unwrap();
        assert!(validate(&proof, &r, generation, &map));
        assert!(!validate(&proof, &r, generation.next(), &map));
        let mut changed = memory();
        changed.insert(RoutineId(0), local.clone(), 0x3001, true);
        assert!(!validate(&proof, &r, generation, &changed));
        assert!(!validate_placement(&proof, &r, &changed));
        let mut moved = MirPhysicalMemory::default();
        for (i, mem) in sources().into_iter().enumerate() {
            moved.insert(r.id, mem, 0x5000 + i as u16, true);
        }
        moved.insert(r.id, local.clone(), 0x4000, true);
        assert!(!validate(&proof, &r, generation, &moved));
        assert!(validate_placement(&proof, &r, &moved));
        let mut changed_r = r.clone();
        changed_r.blocks[0].ops[4] = MirOp::UpdateMem {
            op: MirUpdateOp::Inc,
            mem: MirMem::FixedZeroPage(MirFixedZpSlot(0xAD)),
            width: MirWidth::Byte,
        };
        assert!(
            prove(
                &changed_r,
                generation,
                site,
                &map,
                RecordBaseOptions::default()
            )
            .is_none()
        );
        let mut forged = proof.clone();
        forged.pair = 0xAA;
        assert!(!validate(&forged, &r, generation, &map));
    }
    #[test]
    fn only_proven_indirect_destinations_preserve_bases() {
        let write = MirOp::StoreIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xAC),
            }),
            src: MirValue::ConstU8(0),
            offset: 2,
        };
        let mut ops = setup();
        ops.push(write.clone());
        ops.extend(setup());
        let r = routine(ops);
        let site = MirSite::Op {
            block: MirBlockId(0),
            op_index: 5,
        };
        let generation = MirRoutineGeneration::initial();
        assert!(
            prove(
                &r,
                generation,
                site,
                &memory(),
                RecordBaseOptions {
                    writes: true,
                    parameter_origins: true
                }
            )
            .is_none()
        );
        let constant_setup = || {
            vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 0,
                    width: MirWidth::Byte,
                },
                store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 0x60,
                    width: MirWidth::Byte,
                },
                store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAD))),
            ]
        };
        let mut ops = constant_setup();
        ops.push(write);
        ops.extend(constant_setup());
        let r = routine(ops);
        assert!(
            prove(
                &r,
                generation,
                site,
                &memory(),
                RecordBaseOptions::default()
            )
            .is_none()
        );
        assert!(
            prove(
                &r,
                generation,
                site,
                &memory(),
                RecordBaseOptions {
                    writes: true,
                    parameter_origins: false
                }
            )
            .is_some()
        );
    }
    #[test]
    fn wrapped_write_ranges_include_each_byte_and_invalidate_both_dependencies() {
        let mut state = State::default();
        state.pairs.insert(0xAC, (ByteValue::Memory(0), 0));
        state.pairs.insert(0xAD, (ByteValue::Memory(0xFFFF), 1));
        state.write(0xFFFF, 2);
        assert!(state.pairs.is_empty());
        state.pairs.insert(0xAC, (ByteValue::Memory(0x3000), 0));
        state.pairs.insert(0xAD, (ByteValue::Memory(0x3001), 1));
        state.write(0x3002, 1);
        assert_eq!(state.pairs.len(), 2);
        state.write(0x3001, 1);
        assert_eq!(state.pairs.len(), 1);
    }
    #[test]
    fn data_ownership_excludes_code_foreign_ram_and_incomplete_word_footprints() {
        let mut map = MirPhysicalMemory::default();
        assert!(!map.contains_write(0x6000, 1));
        map.own_data(0x6000, 7);
        assert!(map.contains_write(0x6005, 2));
        assert!(!map.contains_write(0x6006, 2));
        assert!(!map.contains_write(0x6007, 1));
        map.own_data(0xFFFF, 2);
        assert!(!map.contains_write(0xFFFF, 2));
        map.own_data(0x8000, 7);
        assert!(!map.contains_write(0x8000, 1));
    }
    #[test]
    fn physical_aliases_share_addresses_without_claiming_ordinary_absolute_memory() {
        let mut map = MirPhysicalMemory::default();
        let id = RoutineId(0);
        let cell = MirMem::Param {
            id: crate::nir::ParamId(0),
            offset: 0,
        };
        map.insert(id, cell.clone(), 0x3000, true);
        assert_eq!(
            map.address(id, &cell),
            map.address(id, &MirMem::Absolute(0x3000))
        );
        assert!(map.ordinary(id, &cell));
        assert!(!map.ordinary(id, &MirMem::Absolute(0x3000)));
    }

    #[test]
    fn partial_parameter_assignment_does_not_bound_a_complete_address() {
        let mut state = State::default();
        let map = memory();
        let options = RecordBaseOptions {
            writes: true,
            parameter_origins: true,
        };
        let [low, high] = sources();
        state.observe(
            &MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            },
            0,
            RoutineId(0),
            &map,
            options,
        );
        state.observe(&store(low.clone()), 1, RoutineId(0), &map, options);
        assert_eq!(
            state.value(&MirValue::PointerCell(low), RoutineId(0), &map, options),
            Some(ByteValue::Constant(0))
        );
        assert_eq!(
            state.value(&MirValue::PointerCell(high), RoutineId(0), &map, options),
            Some(ByteValue::Memory(0x3001))
        );
    }

    #[test]
    fn explicit_barriers_hardware_and_implicit_pair_preparation_end_reuse() {
        let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        for barrier in [
            MirOp::Barrier {
                effects: MirEffects::default(),
            },
            MirOp::MachineBlock {
                id: MirMachineBlockId(0),
                effects: MirEffects::default(),
            },
            load(MirMem::Absolute(0xD20A)),
            MirOp::MaterializeAddress {
                consumer,
                value: MirValue::ConstU16(0x6000),
            },
            MirOp::AdvanceAddress {
                consumer,
                index: MirValue::ConstU8(1),
                scale: 1,
            },
        ] {
            let mut ops = setup();
            ops.push(barrier.clone());
            ops.extend(setup());
            assert!(
                prove(
                    &routine(ops),
                    MirRoutineGeneration::initial(),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 5
                    },
                    &memory(),
                    RecordBaseOptions {
                        writes: true,
                        parameter_origins: true
                    }
                )
                .is_none(),
                "{barrier:?}"
            );
        }
    }

    #[test]
    fn captured_bounded_base_survives_source_cell_mutation_but_fresh_read_does_not() {
        let [low, high] = sources();
        let local = [0, 1].map(|offset| MirMem::Local {
            id: crate::nir::LocalId(0),
            offset,
        });
        let immediate = |value| MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value,
            width: MirWidth::Byte,
        };
        let mut map = memory();
        for (i, mem) in local.iter().enumerate() {
            map.insert(RoutineId(0), mem.clone(), 0x4000 + i as u16, true);
        }
        let captured_setup = || {
            vec![
                load(local[0].clone()),
                store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
                load(local[1].clone()),
                store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAD))),
            ]
        };
        let mut ops = vec![
            immediate(0),
            store(low.clone()),
            immediate(0x60),
            store(high.clone()),
            load(low.clone()),
            store(local[0].clone()),
            load(high.clone()),
            store(local[1].clone()),
        ];
        ops.extend(captured_setup());
        ops.extend([immediate(0), store(low), immediate(0x61), store(high)]);
        ops.extend(captured_setup());
        let mut r = routine(ops);
        let options = RecordBaseOptions {
            writes: true,
            parameter_origins: true,
        };
        let site = MirSite::Op {
            block: MirBlockId(0),
            op_index: 16,
        };
        assert!(prove(&r, MirRoutineGeneration::initial(), site, &map, options).is_some());
        r.blocks[0].ops.splice(16..20, setup());
        assert!(prove(&r, MirRoutineGeneration::initial(), site, &map, options).is_none());
    }

    #[test]
    fn absolute_backed_named_reads_and_hardware_rhs_are_barriers() {
        let alias = MirMem::Local {
            id: crate::nir::LocalId(0),
            offset: 0,
        };
        let destination = MirMem::Local {
            id: crate::nir::LocalId(1),
            offset: 0,
        };
        let mut map = memory();
        map.insert(RoutineId(0), alias.clone(), 0xD20A, false);
        map.insert(RoutineId(0), destination.clone(), 0x4000, true);
        for op in [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::X),
                src: MirValue::PointerCell(alias.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(destination),
                src: MirValue::PointerCell(alias),
                width: MirWidth::Byte,
            },
        ] {
            let mut ops = setup();
            ops.push(op);
            ops.extend(setup());
            assert!(
                prove(
                    &routine(ops),
                    MirRoutineGeneration::initial(),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 5
                    },
                    &map,
                    RecordBaseOptions::default()
                )
                .is_none()
            );
        }
        let spill = MirMem::Spill {
            id: MirSpillId(0),
            offset: 0,
        };
        map.insert(RoutineId(0), spill.clone(), 0xD200, true);
        assert!(!map.ordinary(RoutineId(0), &spill));
    }
}
