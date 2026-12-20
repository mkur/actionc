//! Selected indexed accesses whose base is loaded from a mutable pointer cell.
use super::*;

mod calls;
pub(in crate::mir6502::analysis::known_callees) use calls::{
    dependent_routines, invocation_observations, invocation_writes, observation_targets,
};

#[derive(Clone)]
enum Byte {
    Constant(u8),
    Address(RoutineId, MirMem, u8),
    BoundedArgument {
        owner: RoutineId,
        argument: u16,
        lane: u8,
        max: u16,
    },
}

type Entry<'a> = dyn Fn(Origin) -> Option<Byte> + 'a;

#[derive(Clone)]
struct Span {
    base: MirMem,
    bytes: u16,
    single_index: bool,
}

impl Span {
    fn numeric(&self, fixed: &MirFixedStorage) -> Option<(u16, u16)> {
        Some((fixed.address(&self.base)?, self.bytes))
    }

    fn may_change(&self, program: &MirProgram, cell: &MirMem, fixed: &MirFixedStorage) -> bool {
        match (fixed.address(&self.base), fixed.address(cell)) {
            (Some(start), Some(address)) => address.wrapping_sub(start) < self.bytes,
            (None, Some(address)) => fixed.image_may_include(address),
            (Some(start), None) => {
                (0..self.bytes).any(|i| fixed.image_may_include(start.wrapping_add(i)))
            }
            (None, None) => (0..self.bytes).any(|i| {
                canonical_image_byte(program, &offset_mem(&self.base, i))
                    .zip(canonical_image_byte(program, cell))
                    .is_none_or(|(a, b)| a == b)
            }),
        }
    }

    fn footprint(&self, fixed: &MirFixedStorage) -> MirKnownMemoryWrites {
        let address = fixed.address(&self.base);
        if address.is_some() || !self.single_index {
            return MirKnownMemoryWrites::Pointee {
                fixed: Vec::new(),
                numeric: address.map(|a| (a, self.bytes)).into_iter().collect(),
                formals: BTreeSet::new(),
                ordinary: address.is_none(),
                caller_dependent: false,
                opaque_preserves: None,
            };
        }
        MirKnownMemoryWrites::Exact((0..self.bytes).map(|i| offset_mem(&self.base, i)).collect())
    }
}

/// Only a bounded access can establish that a later reload still sees
/// an earlier value. An ordinary subscript alone protects private homes.
enum Projection {
    Bounded(Span),
    Ordinary,
}

/// Previously proved writes in this body. A later reload can follow an older
/// definition only if each intervening write spares the byte it reloads.
#[derive(Default)]
pub(in crate::mir6502::analysis::known_callees) struct IndexedWrites {
    writes: BTreeMap<MirSite, Span>,
}

impl IndexedWrites {
    pub(in crate::mir6502::analysis::known_callees) fn record(
        &mut self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        op: &MirOp,
    ) -> Option<MirKnownMemoryWrites> {
        self.record_with_entry(program, routine, known, site, op, &|_| None)
            .ok()
    }

    fn record_with_entry(
        &mut self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        op: &MirOp,
        entry: &Entry<'_>,
    ) -> Result<MirKnownMemoryWrites, &'static str> {
        let projection = self.project(
            program,
            routine,
            known,
            site,
            indexed_destination(op).ok_or("unresolved indexed cell writes")?,
            entry,
            true,
        )?;
        let mut writes = match projection {
            Projection::Bounded(span) => {
                let writes = span.footprint(&known.fixed_storage);
                self.writes.insert(site, span);
                writes
            }
            // Leave this site out of the span map. Both the backwards
            // lane walk and the pair check then use the full store barrier.
            Projection::Ordinary => MirKnownMemoryWrites::Pointee {
                fixed: Vec::new(),
                numeric: Vec::new(),
                formals: BTreeSet::new(),
                ordinary: true,
                caller_dependent: false,
                opaque_preserves: None,
            },
        };
        record_physical_writes(routine, classify_op(op), &mut writes);
        Ok(writes)
    }

    pub(super) fn numeric(&self, site: MirSite, fixed: &MirFixedStorage) -> Option<(u16, u16)> {
        self.writes.get(&site)?.numeric(fixed)
    }

    pub(super) fn numeric_read(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        op: &MirOp,
    ) -> Option<(u16, u16)> {
        self.read_with_entry(program, routine, known, site, op, &|_| None)
    }

    fn read_with_entry(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        op: &MirOp,
        entry: &Entry<'_>,
    ) -> Option<(u16, u16)> {
        let Projection::Bounded(span) = self
            .project(
                program,
                routine,
                known,
                site,
                indexed_source(op)?,
                entry,
                false,
            )
            .ok()?
        else {
            return None;
        };
        span.numeric(&known.fixed_storage)
    }

    fn project(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        access: IndirectAccess,
        entry: &Entry<'_>,
        write: bool,
    ) -> Result<Projection, &'static str> {
        const SETUP: &str = "unproven indexed address preparation";
        const BASE: &str = "unresolved indexed pointer base";
        const RANGE: &str = "unproven indexed write range";
        let (pair, offset, bytes, false) = access else {
            return Err(SETUP);
        };
        if offset.checked_add(bytes).ok_or(RANGE)? > 256 {
            return Err(SETUP);
        }
        let MirSite::Op { block, op_index } = site else {
            return Err(SETUP);
        };
        let ops = &routine
            .blocks
            .iter()
            .find(|b| b.id == block)
            .ok_or(SETUP)?
            .ops;
        let lo = MirFixedZpSlot(fixed_pair(routine, pair).ok_or(SETUP)?);
        let carrier = [lo.0, lo.0.checked_add(1).ok_or(SETUP)?];
        let fixed = &known.fixed_storage;
        for (index_at, op) in ops.get(..op_index).ok_or(SETUP)?.iter().enumerate().rev() {
            let setup = MirSite::Op {
                block,
                op_index: index_at,
            };
            if let MirOp::MaterializeIndexedAddress {
                consumer: MirAddressConsumer::IndirectIndexedY(prepared),
                base: MirValue::Word { lo, hi },
                index,
                scale: scale @ (1 | 2),
            } = op
                && *prepared == pair
                && [lo, hi]
                    .into_iter()
                    .any(|v| matches!(v.as_ref(), MirValue::PointerCell(_)))
            {
                let byte = |value| self.value(program, routine, known, setup, value, entry);
                let [low, high] = [byte(lo).ok_or(BASE)?, byte(hi).ok_or(BASE)?];
                let range = match index {
                    MirValue::ConstU16(value) => Some((*value, *value)),
                    MirValue::ConstU8(value) => Some((u16::from(*value), u16::from(*value))),
                    MirValue::Word { lo, hi } => match (byte(lo), byte(hi)) {
                        // An explicit relocation is not an ordinary subscript.
                        (Some(Byte::Address(..)), _) | (_, Some(Byte::Address(..))) => {
                            return Err(SETUP);
                        }
                        (Some(lo), Some(hi)) => index_range(lo, hi),
                        _ => None,
                    },
                    MirValue::PointerCell(_) | MirValue::Def(MirDef::Reg(_)) => match byte(index) {
                        Some(Byte::Constant(value)) => Some((u16::from(value), u16::from(value))),
                        Some(Byte::Address(..)) => return Err(SETUP),
                        _ => None,
                    },
                    _ => return Err(SETUP),
                };
                let scale = u16::from(*scale);
                let resolve = |min: u16, bytes| match (low, high) {
                    (Byte::Constant(lo), Byte::Constant(hi)) => {
                        Ok(Base::Numeric(u16::from_le_bytes([lo, hi])))
                    }
                    (Byte::Address(owner, low, 0), Byte::Address(other, high, 1))
                        if owner == other && low == high =>
                    {
                        if let Some(address) = fixed_storage_address(program, &low) {
                            return Ok(Base::Numeric(address));
                        }
                        let owner = program
                            .routines
                            .iter()
                            .find(|r| r.id == owner)
                            .ok_or(BASE)?;
                        let offset = min
                            .checked_mul(scale)
                            .and_then(|n| n.checked_add(offset))
                            .ok_or(RANGE)?;
                        let Base::Image(target) =
                            address_base(program, owner, fixed, &low, offset, bytes)
                                .ok_or(RANGE)?
                        else {
                            return Err(BASE);
                        };
                        Ok(Base::Image(offset_mem(&target, offset)))
                    }
                    _ => Err(BASE),
                };
                let Some((min, max)) = range else {
                    let base = resolve(0, bytes)?;
                    // Only the base and access width have been checked. Never
                    // construct a span or infer a surviving pair from them.
                    if !write || !known.native_pointer_writes || !matches!(base, Base::Image(_)) {
                        return Err(RANGE);
                    }
                    if bytes != 1 {
                        return Err("unproven indexed word store carrier");
                    }
                    return Ok(Projection::Ordinary);
                };
                let width = bytes;
                let bytes = (max - min)
                    .checked_mul(scale)
                    .and_then(|n| n.checked_add(width))
                    .ok_or(RANGE)?;
                let base = match resolve(min, bytes)? {
                    Base::Numeric(address) => {
                        let start = address
                            .wrapping_add(min.wrapping_mul(scale))
                            .wrapping_add(offset);
                        let contains = |byte: u16| byte.wrapping_sub(start) < bytes;
                        if (0x100..0x200).any(contains)
                            || crate::callee6502::sys_cio::accesses_bank_controls(start, bytes)
                        {
                            return Err(RANGE);
                        }
                        if write
                            && width > 1
                            && carrier.into_iter().any(|byte| contains(u16::from(byte)))
                        {
                            return Err("indexed word store may overwrite its carrier");
                        }
                        absolute_mem(start)
                    }
                    Base::Image(target) => target,
                    _ => return Err(BASE),
                };
                return Ok(Projection::Bounded(Span {
                    base,
                    bytes,
                    single_index: min == max,
                }));
            }
            if let Some(write) = self.writes.get(&setup) {
                if carrier
                    .iter()
                    .any(|&byte| write.may_change(program, &absolute_mem(u16::from(byte)), fixed))
                {
                    return Err(SETUP);
                }
            } else {
                if matches!(op, MirOp::Call { .. }) {
                    return Err(SETUP);
                }
                let mut intervening = MirKnownMemoryWrites::exact();
                summarize_op_writes(op, routine, known, &mut intervening);
                if !intervening.preserves_fixed_pair(lo, fixed) {
                    return Err(SETUP);
                }
            }
        }
        Err(SETUP)
    }

    fn value(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        value: &MirValue,
        entry: &Entry<'_>,
    ) -> Option<Byte> {
        let lane = match value {
            MirValue::ConstU8(n) => return Some(Byte::Constant(*n)),
            MirValue::ConstU16(n) => return u8::try_from(*n).ok().map(Byte::Constant),
            MirValue::StorageAddrByte { mem, byte } => {
                return Some(Byte::Address(routine.id, mem.clone(), *byte));
            }
            MirValue::Def(MirDef::Reg(reg)) => Lane::Reg(*reg),
            MirValue::PointerCell(mem) => Lane::Cell(physical_cell(routine, known, mem)?),
            _ => return None,
        };
        self.lane(program, routine, known, site, lane, entry)
    }

    fn lane(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        lane: Lane,
        entry: &Entry<'_>,
    ) -> Option<Byte> {
        let origin = self.lane_origin(program, routine, known, site, lane)?;
        match origin {
            Origin::Constant(value) => Some(Byte::Constant(value)),
            Origin::Address(mem, byte) => Some(Byte::Address(routine.id, mem, byte)),
            Origin::Input(_) | Origin::DataCell(_) => entry(origin),
            _ => None,
        }
    }

    fn lane_origin(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        lane: Lane,
    ) -> Option<Origin> {
        origin_with_writes(
            TracePurpose::IndexedCell,
            program,
            routine,
            known,
            site,
            lane,
            &|site, mem| {
                self.writes
                    .get(&site)
                    .map(|span| span.may_change(program, mem, &known.fixed_storage))
            },
        )
    }
}

fn indexed_destination(op: &MirOp) -> Option<IndirectAccess> {
    // These stores preserve their prepared pair except through the pointee.
    match op {
        MirOp::StoreIndirect { .. }
        | MirOp::CopyIndirectWord { .. }
        | MirOp::CopyDirectWordToIndirect { .. } => destination(op),
        _ => None,
    }
}

fn indexed_source(op: &MirOp) -> Option<IndirectAccess> {
    let (source, offset, bytes) = match op {
        MirOp::LoadIndirect {
            consumer, offset, ..
        } => (consumer, offset, 1),
        MirOp::CopyIndirectWord {
            source,
            source_offset,
            ..
        } => (source, source_offset, 2),
        _ => return None,
    };
    let MirAddressConsumer::IndirectIndexedY(pair) = source else {
        return None;
    };
    Some((*pair, *offset, bytes, false))
}

fn pointer_cell_preparation(op: &MirOp) -> Option<MirPointerPair> {
    let MirOp::MaterializeIndexedAddress {
        consumer: MirAddressConsumer::IndirectIndexedY(pair),
        base: MirValue::Word { lo, hi },
        scale: 1 | 2,
        ..
    } = op
    else {
        return None;
    };
    [lo, hi]
        .into_iter()
        .any(|v| matches!(v.as_ref(), MirValue::PointerCell(_)))
        .then_some(*pair)
}

fn canonical_image_byte(program: &MirProgram, mem: &MirMem) -> Option<MirMem> {
    let MirMem::Global { mut id, mut offset } = *mem else {
        return Some(mem.clone());
    };
    for _ in 0..program.globals.len() {
        let global = program.globals.iter().find(|g| g.id == id)?;
        match global.backing {
            MirGlobalBacking::Alias {
                target,
                offset: more,
            } => {
                id = target;
                offset = offset.checked_add(more)?;
            }
            MirGlobalBacking::Ordinary { .. } => {
                return (offset < global.logical_size(global.storage_size))
                    .then_some(MirMem::Global { id, offset });
            }
            MirGlobalBacking::Absolute(_) => return None,
        }
    }
    None
}

pub(super) fn exact_may_change(
    program: &MirProgram,
    fixed: &MirFixedStorage,
    bytes: &[MirMem],
    cell: &MirMem,
) -> bool {
    bytes.iter().any(|base| {
        Span {
            base: base.clone(),
            bytes: 1,
            single_index: true,
        }
        .may_change(program, cell, fixed)
    })
}

fn index_range(lo: Byte, hi: Byte) -> Option<(u16, u16)> {
    match (lo, hi) {
        (Byte::Constant(lo), Byte::Constant(hi)) => {
            let index = u16::from_le_bytes([lo, hi]);
            Some((index, index))
        }
        (
            Byte::BoundedArgument {
                owner,
                argument,
                lane: 0,
                max,
            },
            Byte::BoundedArgument {
                owner: other,
                argument: high,
                lane: 1,
                max: bound,
            },
        ) if owner == other && argument == high && max == bound => Some((0, max)),
        _ => None,
    }
}
