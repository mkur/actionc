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
    let (Some(start), Some(site), Some(mem)) = (read.address, read.site(), &read.mem) else { return true; };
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
    references: &'a MirProgram,
    facts: std::cell::OnceCell<InvocationHomes<'a>>,
    ownership: std::cell::OnceCell<StorageOwnership<'a>>,
    indexed: Vec<Option<u16>>,
    writers: Vec<(Option<u16>, u16)>,
}

impl<'a> MaskedReads<'a> {
    pub(in crate::mir6502) fn new(
        source: &'a MirProgram,
        references: &'a MirProgram,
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
        Self {
            source,
            memory,
            reads,
            references,
            facts: Default::default(),
            ownership: Default::default(),
            indexed,
            writers,
        }
    }

    fn facts(&self) -> &InvocationHomes<'a> {
        self.facts.get_or_init(|| {
            let mut facts = InvocationHomes::with_references_and_calls(
                self.source,
                &[self.references],
                true,
                self.memory.program_image.as_ref().map_or(0, |r| r.start),
            );
            facts.include_captured_parameters(self.references);
            facts
        })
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
            && !self.facts().abi_lane(MirFixedZpSlot(address as u8))
            && !self
                .writers
                .iter()
                .any(|&(base, n)| base.is_none_or(|a| address.wrapping_sub(a) < n))
            && !self.unclassified_read(address)
            && self.memory.source_storage().is_some_and(|objects| {
                objects.iter().all(|obj|
                !obj.contains(address) || (
                    matches!(obj.object, SourceObject::Routine { owner: r, .. } if r != owner)
                    && self.facts().certifies_storage(obj)
                ))
            })
            && !self
                .reads
                .sites
                .iter()
                .any(|r| blocks_read(r, owner, address, self.memory, Some(self.facts())))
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
            if !self.facts().certifies_storage(obj) {
                return false;
            }
        }
        if !declared || self.unclassified_read(address) {
            return false;
        }
        let mut consumed = false;
        for read in &self.reads.sites {
            if !blocks_read(read, owner, address, self.memory, Some(self.facts())) {
                continue;
            }
            let Some(MirSite::Op { block: b, op_index }) = read.site() else {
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

impl MaskedReads<'_> {
    /// Resolve each fixed-pair reader in the unedited program. The candidate
    /// used for layout replay may no longer contain the window or its reads.
    pub(in crate::mir6502) fn can_remove_copy_setup(
        &self,
        owner: RoutineId,
        block: MirBlockId,
        at: usize,
        original: &[MirOp],
    ) -> bool {
        use crate::mir6502::analysis::{sites::MirSite, storage_ownership::*};
        let Some(r) = self.source.routines.iter().find(|r| r.id == owner) else {
            return false;
        };
        let Some(b) = r.blocks.iter().find(|b| b.id == block) else {
            return false;
        };
        if b.ops.get(at..at + original.len()) != Some(original) {
            return false;
        }
        let ownership = self
            .ownership
            .get_or_init(|| StorageOwnership::new(self.source));
        (DEST_POINTER_SCRATCH_LO..=POINTER_SCRATCH_HI).all(|lane| {
            let addr = u16::from(lane);
            let slot = MirFixedZpSlot(lane);
            let mem = MirMem::FixedZeroPage(slot);
            if ownership.role(owner, &mem) != StorageRole::PointerScratch
                || self.facts().abi_lane(slot)
                || !self.memory.execution_disjoint(addr)
                || self.unclassified_read(addr)
                || !self.memory.source_storage().is_some_and(|objects| objects.iter().all(|obj|
                    !obj.contains(addr) || (
                        matches!(obj.object, SourceObject::Routine { owner: other, .. } if other != owner)
                        && self.facts().certifies_storage(obj)
                    )))
            {
                return false;
            }
            self.reads.sites.iter().all(|read| {
                if !blocks_read(read, owner, addr, self.memory, Some(self.facts())) {
                    return true;
                }
                let Some(MirSite::Op { block: id, op_index }) = read.site() else { return false };
                if read.mem.as_ref() != Some(&mem) || read.bytes != 1 {
                    return false;
                }
                if read.owner == owner && id == block && (at..at + original.len()).contains(&op_index) {
                    // The exact window consumes each prepared pair once.
                    return matches!(b.ops[op_index], MirOp::LoadIndirect { .. } | MirOp::StoreIndirect { .. });
                }
                let Some(reader) = self.source.routines.iter().find(|r| r.id == read.owner)
                    .and_then(|r| r.blocks.iter().find(|b| b.id == id)) else { return false };
                ownership.role(read.owner, &mem) == StorageRole::PointerScratch
                    && independent_pair_read(&reader.ops, op_index, lane & !1)
            })
        })
    }
}

/// A generated consumer may use the same physical pair after defining
/// both bytes. Only register stores and direct reloads can form this suffix.
fn independent_pair_read(ops: &[MirOp], at: usize, low: u8) -> bool {
    use crate::mir6502::analysis::effects::MirHomeByte;
    let Some(op) = ops.get(at) else { return false };
    let reads = classify_op(op).addresses.pair_reads;
    if !(low..=low + 1).all(|s| reads.contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(s)))) {
        return false;
    }
    let mut defined = [false; 2];
    for op in ops[..at].iter().rev() {
        match op {
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
                src: MirValue::Def(MirDef::Reg(_)),
                width: MirWidth::Byte,
            } if (low..=low + 1).contains(slot) => {
                defined[usize::from(*slot - low)] = true;
                if defined == [true, true] {
                    return true;
                }
            }
            MirOp::Load {
                src: MirAddr::Direct(_),
                width: MirWidth::Byte,
                ..
            }
            | MirOp::LoadImm {
                width: MirWidth::Byte,
                ..
            } => {}
            _ => return false,
        }
    }
    false
}

#[test]
fn shared_index_foreign_read_requires_a_complete_local_setup() {
    let store = |lane| MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(lane))),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let load = MirOp::Load {
        src: MirAddr::Direct(MirMem::Absolute(0x7000)),
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
    };
    let use_pair = MirOp::PackedRealCopy {
        source: MirAddr::Direct(MirMem::Absolute(0x6000)),
        destination: MirAddr::FixedIndirectIndexedY {
            zp: MirFixedZpSlot(0xaa),
        },
        source_offset: 0,
        destination_offset: 0,
        negate: false,
    };
    let ops = [store(0xaa), load, store(0xab), use_pair];
    assert!(independent_pair_read(&ops, 3, 0xaa));
    assert!(!independent_pair_read(&ops, 3, 0xac));
    assert!(!independent_pair_read(&ops, 4, 0xaa));
    for n in 0..3 {
        let mut bad = ops.clone();
        bad[n] = MirOp::Barrier {
            effects: MirEffects::default(),
        };
        assert!(!independent_pair_read(&bad, 3, 0xaa));
    }
    for n in [0, 2] {
        let mut bad = ops.to_vec();
        bad.remove(n);
        assert!(!independent_pair_read(&bad, 2, 0xaa));
    }
}

mod pointer;
