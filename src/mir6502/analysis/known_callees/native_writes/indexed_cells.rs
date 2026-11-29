//! Selected indexed stores whose base is loaded from a mutable pointer cell.
use super::*;

#[derive(Clone)]
struct Span {
    base: MirMem,
    bytes: u16,
}

impl Span {
    fn may_change(&self, program: &MirProgram, cell: &MirMem, fixed: &MirFixedStorage) -> bool {
        match (fixed.address(&self.base), fixed.address(cell)) {
            (Some(start), Some(address)) => address.wrapping_sub(start) < self.bytes,
            (None, Some(address)) => fixed.image_may_include(address),
            (Some(start), None) => (0..self.bytes).any(|i|
                fixed.image_may_include(start.wrapping_add(i))),
            (None, None) => (0..self.bytes).any(|i| {
                canonical_image_byte(program, &offset_mem(&self.base, i))
                    .zip(canonical_image_byte(program, cell))
                    .is_none_or(|(a, b)| a == b)
            }),
        }
    }

    fn footprint(&self, fixed: &MirFixedStorage) -> MirKnownMemoryWrites {
        if let Some(address) = fixed.address(&self.base) {
            return MirKnownMemoryWrites::Pointee {
                fixed: Vec::new(),
                numeric: vec![(address, self.bytes)],
                formals: BTreeSet::new(),
                ordinary: false,
                caller_dependent: false,
                opaque_preserves: None,
            };
        }
        MirKnownMemoryWrites::Exact((0..self.bytes).map(|i| offset_mem(&self.base, i)).collect())
    }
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
        let span = self.project(program, routine, known, site, op)?;
        let writes = span.footprint(&known.fixed_storage);
        self.writes.insert(site, span);
        Some(writes)
    }

    pub(super) fn numeric(&self, site: MirSite, fixed: &MirFixedStorage) -> Option<(u16, u16)> {
        let span = self.writes.get(&site)?;
        Some((fixed.address(&span.base)?, span.bytes))
    }

    fn project(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        op: &MirOp,
    ) -> Option<Span> {
        let (pair, offset, bytes, false) = destination(op)? else {
            return None;
        };
        if offset.checked_add(bytes)? > 256 {
            return None;
        }
        let MirSite::Op { block, op_index } = site else {
            return None;
        };
        let ops = &routine.blocks.iter().find(|b| b.id == block)?.ops;
        let lo = MirFixedZpSlot(fixed_pair(routine, pair)?);
        let carrier = [lo.0, lo.0.checked_add(1)?];
        let fixed = &known.fixed_storage;
        for (index_at, op) in ops.get(..op_index)?.iter().enumerate().rev() {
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
                let byte = |value| self.byte(program, routine, known, setup, value);
                let index = match index {
                    MirValue::ConstU16(value) => *value,
                    MirValue::ConstU8(value) => u16::from(*value),
                    MirValue::Word { lo, hi } => number(byte(lo)?, byte(hi)?)?,
                    MirValue::PointerCell(_) | MirValue::Def(MirDef::Reg(_)) => {
                        let Origin::Constant(value) = byte(index)? else {
                            return None;
                        };
                        u16::from(value)
                    }
                    _ => return None,
                };
                let [low, high] = [byte(lo)?, byte(hi)?];
                let scale = u16::from(*scale);
                let numeric = |base: u16| {
                    let start = base
                        .wrapping_add(index.wrapping_mul(scale))
                        .wrapping_add(offset);
                    let contains = |byte: u16| byte.wrapping_sub(start) < bytes;
                    if (0x100..0x200).any(contains)
                        || crate::callee6502::sys_cio::accesses_bank_controls(start, bytes)
                        || bytes > 1 && carrier.into_iter().any(|byte| contains(u16::from(byte)))
                    {
                        return None;
                    }
                    Some(absolute_mem(start))
                };
                let base = match (low, high) {
                    (Origin::Constant(lo), Origin::Constant(hi)) => {
                        numeric(u16::from_le_bytes([lo, hi]))?
                    }
                    (Origin::Address(low, 0), Origin::Address(high, 1))
                        if low == high
                            && let Some(address) = fixed_storage_address(program, &low) =>
                    {
                        numeric(address)?
                    }
                    (Origin::Address(low, 0), Origin::Address(high, 1)) if low == high => {
                        let offset = index.checked_mul(scale)?.checked_add(offset)?;
                        let Base::Image(target) =
                            address_base(program, routine, fixed, &low, offset, bytes)?
                        else {
                            return None;
                        };
                        offset_mem(&target, offset)
                    }
                    _ => return None,
                };
                return Some(Span { base, bytes });
            }
            if let Some(write) = self.writes.get(&setup) {
                if carrier
                    .iter()
                    .any(|&byte| write.may_change(program, &absolute_mem(u16::from(byte)), fixed))
                {
                    return None;
                }
            } else {
                let mut intervening = MirKnownMemoryWrites::exact();
                summarize_op_writes(op, routine, known, &mut intervening);
                if !intervening.preserves_fixed_pair(lo, fixed) {
                    return None;
                }
            }
        }
        None
    }

    fn byte(
        &self,
        program: &MirProgram,
        routine: &MirRoutine,
        known: &MirKnownCalleeSummaries,
        site: MirSite,
        value: &MirValue,
    ) -> Option<Origin> {
        let lane = match value {
            MirValue::ConstU8(n) => return Some(Origin::Constant(*n)),
            MirValue::ConstU16(n) => return u8::try_from(*n).ok().map(Origin::Constant),
            MirValue::StorageAddrByte { mem, byte } => {
                return Some(Origin::Address(mem.clone(), *byte));
            }
            MirValue::Def(MirDef::Reg(reg)) => Lane::Reg(*reg),
            MirValue::PointerCell(mem) => Lane::Cell(physical_cell(routine, known, mem)?),
            _ => return None,
        };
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
                return Some(MirMem::Global { id, offset });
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
        }
        .may_change(program, cell, fixed)
    })
}

fn number(lo: Origin, hi: Origin) -> Option<u16> {
    let (Origin::Constant(lo), Origin::Constant(hi)) = (lo, hi) else {
        return None;
    };
    Some(u16::from_le_bytes([lo, hi]))
}
