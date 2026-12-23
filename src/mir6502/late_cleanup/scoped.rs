//! Contextual eligibility, separate from the existing definition-deadness proof.
use super::*;
use crate::mir6502::{analysis::record_bases::SourceObject, parameter_homes::InvocationHomes};

pub(super) fn private_store(
    ownership: &StorageOwnership<'_>, facts: Option<&InvocationHomes<'_>>,
    owner: RoutineId, op: &MirOp, memory: Option<&MirPhysicalMemory>,
) -> Option<MirMem> {
    if let Some(home) = ownership.private_store(owner, op, memory) { return Some(home); }
    let facts = facts?;
    let memory = memory?;
    let home = ownership.private_store(owner, op, None)?;
    if !matches!(home, MirMem::ZeroPage(_)) { return None; }
    let address = memory.address(owner, &home)?;
    let objects = memory.source_storage()?;
    objects.iter().all(|object| !object.contains(address) || (
        matches!(object.object, SourceObject::Routine { owner: other, .. } if other != owner)
        && facts.certifies_storage(object)
    )).then_some(home)
}

pub(super) fn blocks_read(
    read: &ReadObservation, owner: RoutineId, address: u16,
    memory: &MirPhysicalMemory, facts: Option<&InvocationHomes<'_>>,
) -> bool {
    if read.address.is_some_and(|a| address.wrapping_sub(a) >= read.bytes) { return false; }
    let Some(facts) = facts else { return true; };
    if read.owner == owner { return true; }
    let (Some(start), Some(site), Some(mem)) = (read.address, read.site, &read.mem) else { return true; };
    let delta = address.wrapping_sub(start);
    let byte = match mem {
        MirMem::Param { id, offset } => offset.checked_add(delta).map(|offset| MirMem::Param { id: *id, offset }),
        MirMem::Local { id, offset } => offset.checked_add(delta).map(|offset| MirMem::Local { id: *id, offset }),
        MirMem::FixedZeroPage(s) => u16::from(s.0).checked_add(delta).filter(|a| *a < 256)
            .map(|a| MirMem::FixedZeroPage(MirFixedZpSlot(a as u8))),
        _ => None,
    };
    let Some(base) = byte.and_then(|b| facts.read_object(read.owner, site, &b)) else { return true; };
    !memory.source_storage().is_some_and(|objects| objects.iter().any(|object| {
        object.contains(address) && facts.certifies_storage(object)
            && matches!(&object.object, SourceObject::Routine { owner: other, base: b, .. }
                if *other == read.owner && *b == base)
    }))
}

pub(super) fn trace_rejections(
    program: &MirProgram, ownership: &StorageOwnership<'_>, facts: &InvocationHomes<'_>,
    memory: &MirPhysicalMemory, trace: &Trace,
) {
    if !trace.enabled() { return; }
    for r in &program.routines {
        for b in &r.blocks {
            for (index, op) in b.ops.iter().enumerate() {
                let Some(home @ MirMem::ZeroPage(_)) = ownership.private_store(r.id, op, None) else { continue; };
                if private_store(ownership, Some(facts), r.id, op, Some(memory)).is_some() { continue; }
                trace.event("late-cleanup-store-ineligible", || serde_json::json!({
                    "routine": r.id.0, "block": b.id.0, "op": index, "home": format!("{home:?}"),
                    "address": memory.address(r.id, &home),
                    "reason": "source-overlap",
                    "objects": memory.address(r.id, &home).and_then(|a| memory.source_storage()
                        .map(|objects| objects.iter().filter(|s| s.contains(a)).map(|s| serde_json::json!({
                            "object": format!("{s:?}"), "reason":
                                if matches!(s.object, SourceObject::Routine { owner, .. } if owner == r.id) {
                                    Some("same-routine-source")
                                } else { facts.storage_rejection(s) }
                        })).collect::<Vec<_>>())),
                }));
            }
        }
    }
}

/// Shared by the eligible loops in one pointer transaction. Look up original
/// readers, including the two operations which the proposal may already lack.
pub(in crate::mir6502) struct MaskedReads<'a> {
    source: &'a MirProgram,
    memory: &'a MirPhysicalMemory,
    reads: &'a PointerReads,
    facts: InvocationHomes<'a>,
    indexed: Vec<Option<u16>>,
    writers: Vec<(Option<u16>, u16)>,
}

impl<'a> MaskedReads<'a> {
    pub(in crate::mir6502) fn new(
        source: &'a MirProgram,
        references: &MirProgram,
        memory: &'a MirPhysicalMemory,
        reads: &'a PointerReads,
    ) -> Self {
        let mut indexed = vec![];
        // Explicit assembly accesses can occur in an interrupt. The
        // certified capture helper is accounted for by its typed homes.
        let mut writers: Vec<_> = machine_observations(source, memory, true)
            .into_iter()
            .filter(|w| Some(w.owner) != reads.capture_body)
            .map(|w| (w.address, w.bytes))
            .collect();
        for r in &source.routines {
            for op in r.blocks.iter().flat_map(|b| &b.ops) {
                for w in classify_op(op).memory.direct_writes {
                    if matches!(w.base, MirMem::Absolute(_) | MirMem::FixedZeroPage(_)) {
                        writers.push((memory.address(r.id, &w.base), w.bytes));
                    }
                }
                if let MirOp::Load {
                    src: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base },
                    ..
                }
                | MirOp::BinaryDirectIndexedByte {
                    source: MirByteIndexedSource::Absolute { base, .. },
                    ..
                } = op
                {
                    indexed.push(memory.address(r.id, base));
                } else if let MirOp::CompareDirectIndexedBytes { left, right, .. } = op {
                    indexed.extend([left, right].map(|m| memory.address(r.id, m)));
                }
            }
        }
        let mut facts = InvocationHomes::with_references_and_calls(
            source,
            &[references],
            true,
            memory.program_image.as_ref().map_or(0, |r| r.start),
        );
        facts.include_captured_parameters(references);
        Self {
            source,
            memory,
            reads,
            facts,
            indexed,
            writers,
        }
    }

    fn unclassified_read(&self, address: u16) -> bool {
        self.reads
            .other
            .iter()
            .any(|&(base, n)| base.is_none_or(|a| address.wrapping_sub(a) < n))
            || self
                .indexed
                .iter()
                .any(|base| base.is_none_or(|a| address.wrapping_sub(a) < 256))
    }

    // The checked interval contains no calls, no other accesses to this
    // byte and no control-flow escapes. Protect peers and raw readers
    // even though the last physical value will be preserved.
    pub(in crate::mir6502) fn can_move_scratch(&self, owner: RoutineId, mem: &MirMem) -> bool {
        let Some(address) = self.memory.address(owner, mem) else {
            return false;
        };
        matches!(mem, MirMem::ZeroPage(_))
            && address < 256
            && !self.facts.abi_lane(MirFixedZpSlot(address as u8))
            && !self
                .writers
                .iter()
                .any(|&(base, n)| base.is_none_or(|a| address.wrapping_sub(a) < n))
            && !self.unclassified_read(address)
            && self.memory.source_storage().is_some_and(|objects| {
                objects.iter().all(|obj|
                !obj.contains(address) || (
                    matches!(obj.object, SourceObject::Routine { owner: r, .. } if r != owner)
                    && self.facts.certifies_storage(obj)
                ))
            })
            && !self
                .reads
                .sites
                .iter()
                .any(|r| blocks_read(r, owner, address, self.memory, Some(&self.facts)))
    }

    pub(in crate::mir6502) fn only_use(
        &self,
        owner: RoutineId,
        block: MirBlockId,
        local: &MirMem,
        address: u16,
        kind: MirBinaryOp,
    ) -> bool {
        use crate::mir6502::analysis::sites::MirSite;
        let MirMem::Local { id, offset: 0 } = *local else {
            return false;
        };
        let Some(objects) = self.memory.source_storage() else {
            return false;
        };
        let mut declared = false;
        for obj in objects.iter().filter(|o| o.contains(address)) {
            if matches!(obj.object, SourceObject::Routine {owner:r,base:MirStorageBase::Local(l),..} if r==owner && l==id)
                && obj.address == address
                && obj.bytes == 1
            {
                declared = true;
                if address >= 256 {
                    continue;
                }
            }
            if !self.facts.certifies_storage(obj) {
                return false;
            }
        }
        if !declared || self.unclassified_read(address) {
            return false;
        }
        let mut consumed = false;
        for read in &self.reads.sites {
            if !blocks_read(read, owner, address, self.memory, Some(&self.facts)) {
                continue;
            }
            let Some(MirSite::Op { block: b, op_index }) = read.site else {
                return false;
            };
            if consumed
                || b != block
                || read.owner != owner
                || read.bytes != 1
                || read.mem.as_ref() != Some(local)
                || !matches!(self.source.routines.iter().find(|r|r.id==owner)
                    .and_then(|r|r.blocks.iter().find(|b|b.id==block))
                    .and_then(|b|b.ops.get(op_index)), Some(MirOp::Binary {
                        op,right:MirValue::PointerCell(m),width:MirWidth::Byte,..}) if *op==kind && m==local)
            {
                return false;
            }
            consumed = true;
        }
        consumed
    }
}
