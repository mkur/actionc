//! Observations of the physical lanes whose final contents change at a row load.
use super::*;
use crate::mir6502::{
    analysis::{cfg::MirCfg, record_bases::SourceObject, sites::MirSite},
    runtime_contracts,
};

pub(in crate::mir6502) struct RowReads<'a> {
    pub program: &'a MirProgram,
    pub memory: &'a MirPhysicalMemory,
    reads: &'a PointerReads,
    facts: InvocationHomes<'a>,
    ownership: StorageOwnership<'a>,
    indexed: Vec<Option<u16>>,
}

impl<'a> RowReads<'a> {
    pub(in crate::mir6502) fn new(
        program: &'a MirProgram,
        memory: &'a MirPhysicalMemory,
        reads: &'a PointerReads,
    ) -> Self {
        let mut facts = InvocationHomes::with_references_and_calls(
            program,
            &[program],
            true,
            memory.program_image.as_ref().map_or(0, |r| r.start),
        );
        facts.include_captured_parameters(program);
        let mut indexed = vec![];
        for r in &program.routines {
            // Ordinary array indexing does not expose a compiler-private
            // home beyond the object. Preserve explicit physical ranges.
            let mut add = |base: &MirMem| {
                if !memory.ordinary(r.id, base) {
                    indexed.push(memory.address(r.id, base));
                }
            };
            for op in r.blocks.iter().flat_map(|b| &b.ops) {
                match op {
                    MirOp::Load {
                        src: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base },
                        ..
                    }
                    | MirOp::BinaryDirectIndexedByte {
                        source: MirByteIndexedSource::Absolute { base, .. },
                        ..
                    } => add(base),
                    MirOp::CompareDirectIndexedBytes { left, right, .. } => {
                        add(left);
                        add(right);
                    }
                    _ => {}
                }
            }
        }
        Self {
            program,
            memory,
            reads,
            facts,
            ownership: StorageOwnership::new(program),
            indexed,
        }
    }

    fn hidden(&self, address: u16) -> bool {
        self.unexposed(address)
            && (address >= 256 || !self.facts.abi_lane(MirFixedZpSlot(address as u8)))
    }

    pub(in crate::mir6502) fn unexposed(&self, address: u16) -> bool {
        self.memory.execution_disjoint(address)
            && !self
                .reads
                .other
                .iter()
                .any(|&(base, n)| base.is_none_or(|a| address.wrapping_sub(a) < n))
            && !self
                .indexed
                .iter()
                .any(|base| base.is_none_or(|a| address.wrapping_sub(a) < 256))
    }

    pub(in crate::mir6502) fn private_pair(&self, owner: RoutineId) -> bool {
        self.private_pointer_pair(owner, MirFixedZpSlot(0xac), 0)
    }

    pub(super) fn private_pointer_pair(
        &self, owner: RoutineId, lo: MirFixedZpSlot, capture_bytes: u16,
    ) -> bool {
        let start = u16::from(lo.0);
        [start, start + 1].into_iter().all(|a| {
            let slot = MirFixedZpSlot(a as u8);
            let mem = MirMem::FixedZeroPage(slot);
            let covered = a.wrapping_sub(0xa0) < capture_bytes;
            self.ownership.role(owner, &mem) == StorageRole::PointerScratch
                && self.unexposed(a)
                && self.memory.source_storage_disjoint(a)
                && (if covered {
                    caller_captures::fresh_argument(self, owner, slot)
                } else {
                    !self.facts.abi_lane(slot)
                })
                && self.reads.sites.iter().all(|read| {
                    !scoped::blocks_read(read, owner, a, self.memory, Some(&self.facts))
                        || (read.mem.as_ref() == Some(&mem) && self.fresh(read, a))
                })
        })
    }

    pub(in crate::mir6502) fn unobserved_temporary(&self, owner: RoutineId, a: u16) -> bool {
        self.hidden(a)
            && self.memory.source_storage().is_some_and(|objects| {
                objects.iter().all(|o| {
                !o.contains(a)
                    || matches!(o.object,SourceObject::Routine{owner:r,ref base,..} if r!=owner &&
                (self.facts.certifies_storage(o) || matches!(base,MirStorageBase::Param(_))))
            })
            })
            && self.reads.sites.iter().all(|read| {
                !scoped::blocks_read(read, owner, a, self.memory, Some(&self.facts))
                    || (read.owner != owner
                        && matches!(
                            read.mem,
                            Some(MirMem::Param { .. } | MirMem::FixedZeroPage(_))
                        )
                        && self.fresh(read, a))
            })
    }

    // Follow every path to entry, stopping only at an independent definition
    // of this lane. Calls can re-enter a modified routine. No deleted spill
    // or pointer materialization is allowed to serve as a definition.
    fn fresh(&self, read: &ReadObservation, a: u16) -> bool {
        read.site().is_some_and(|site| self.fresh_at(read.owner, site, a))
    }

    pub(super) fn fresh_at(&self, owner: RoutineId, site: MirSite, a: u16) -> bool {
        let MirSite::Op { block, op_index } = site else {
            return false;
        };
        let Some(r) = self.program.routines.iter().find(|r| r.id == owner) else {
            return false;
        };
        let Ok(cfg) = MirCfg::from_routine(r) else {
            return false;
        };
        let mut stack = vec![(block, op_index)];
        let mut seen = BTreeSet::new();
        while let Some((id, end)) = stack.pop() {
            if !seen.insert((id, end)) {
                continue;
            }
            let Some(b) = cfg.block_index(id).and_then(|i| r.blocks.get(i)) else {
                return false;
            };
            let Some(ops) = b.ops.get(..end) else {
                return false;
            };
            let mut defined = false;
            for op in ops.iter().rev() {
                match op {
                    MirOp::Store {
                        dst: MirAddr::Direct(m @ (MirMem::FixedZeroPage(_) | MirMem::Param { .. })),
                        width: MirWidth::Byte,
                        ..
                    } if self.memory.address(r.id, m) == Some(a) => defined = true,
                    MirOp::SArgsCapture { .. } => {
                        defined =
                            runtime_contracts::invocation(self.program, r, op).is_some_and(|i| {
                                i.definitions
                                    .iter()
                                    .any(|m| self.memory.address(r.id, m) == Some(a))
                            })
                    }
                    MirOp::Call { .. }
                    | MirOp::MachineBlock { .. }
                    | MirOp::RuntimeHelper { .. } => return false,
                    _ => {}
                }
                if defined {
                    break;
                }
            }
            if defined {
                continue;
            }
            if cfg.entry() == Some(id) || cfg.predecessors(id).is_empty() {
                return false;
            }
            for &p in cfg.predecessors(id) {
                let Some(i) = cfg.block_index(p) else {
                    return false;
                };
                stack.push((p, r.blocks[i].ops.len()));
            }
        }
        true
    }
}

impl RowReads<'_> {
    /// Removing a descriptor call also removes its two stack writes.
    /// Check the same resolved assembly and buffer spans as the ZP proof.
    pub(in crate::mir6502) fn capture_stack_disjoint(&self, bodies: &BTreeSet<RoutineId>) -> bool {
        !self.reads.unresolved_buffer_read
            && self.reads.sites.iter().all(|read| {
                read.site().is_some()
                    || bodies.contains(&read.owner)
                    || read.address.is_some_and(|base| {
                        base.checked_add(read.bytes.saturating_sub(1))
                            .is_some_and(|end| end < 0x100 || base >= 0x200)
                    })
            })
    }

    /// Each reader must be covered by a call contract or reached on every
    /// path by an independent definition. Also check live caller temps.
    pub(in crate::mir6502) fn prove_lanes(&self, lanes: &[u16]) -> Result<(), &'static str> {
        let bodies = self.checked_bodies(lanes)?;
        for &a in lanes {
            self.arithmetic_lane(a, &bodies)?;
        }
        Ok(())
    }

    pub(in crate::mir6502) fn checked_bodies(
        &self,
        lanes: &[u16],
    ) -> Result<BTreeSet<RoutineId>, &'static str> {
        self.checked_bodies_with(lanes, |_, _| Err("opaque-machine"))
    }

    // A caller can establish a narrower machine boundary. Its routines
    // still contribute physical reads and ABI uses to arithmetic_lane.
    pub(in crate::mir6502) fn checked_bodies_with(
        &self,
        lanes: &[u16],
        mut machine: impl FnMut(&MirRoutine, MirMachineBlockId) -> Result<(), &'static str>,
    ) -> Result<BTreeSet<RoutineId>, &'static str> {
        let program = self.program;
        let bodies = runtime_contracts::observations::arithmetic_bodies(program).ok_or("unbound-provider")?;
        for r in &program.routines {
            if bodies.contains(&r.id) {
                continue;
            }
            for op in r.blocks.iter().flat_map(|b| &b.ops) {
                match op {
                    MirOp::MachineBlock { id, .. } => machine(r, *id)?,
                    MirOp::RuntimeHelper { .. } => {
                        runtime_contracts::helper_invocation(program, op).ok_or("unbound-helper")?;
                    }
                    MirOp::Call {
                        target: MirCallTarget::AtariFpp(_),
                        ..
                    } => {
                        // FPP operands are implicit reads of the package workspace.
                        MirAtariFppService::from_canonical_call(op).ok_or("opaque-call")?;
                        if MirAtariFppService::workspace().any(|a| lanes.contains(&u16::from(a))) {
                            return Err("fpp-workspace");
                        }
                    }
                    MirOp::Call {
                        target: MirCallTarget::Routine(_),
                        abi,
                        ..
                    } if abi.library.is_none() => {}
                    MirOp::SArgsCapture { .. } | MirOp::Call { .. } => {
                        runtime_contracts::invocation(program, r, op).ok_or("opaque-call")?;
                    }
                    _ => {}
                }
                // Ordinary temporary reads are normally covered by local
                // liveness. Here a caller can have one live across a call.
                for x in classify_op(op).memory.direct_reads {
                    if matches!(x.base, MirMem::ZeroPage(_) | MirMem::Spill { .. })
                        && self
                            .memory
                            .address(r.id, &x.base)
                            .is_none_or(|a| lanes.iter().any(|b| b.wrapping_sub(a) < x.bytes))
                    {
                        return Err("temporary");
                    }
                }
            }
        }
        Ok(bodies)
    }

    // A missing physical address may overlap every lane.
    pub(super) fn lane_observations(
        &self,
        a: u16,
    ) -> impl Iterator<Item = (&ReadObservation, Option<u16>)> {
        self.reads.sites.iter().filter_map(move |read| {
            let offset = read.address.map(|base| a.wrapping_sub(base));
            if offset.is_some_and(|n| n >= read.bytes) {
                return None;
            }
            Some((read, offset))
        })
    }

    /// Keep provenance when a consumer needs to distinguish an actual
    /// operand from an explicit region or a machine observation.
    pub(in crate::mir6502) fn lane_sites(
        &self,
        a: u16,
    ) -> impl Iterator<Item = (RoutineId, Option<MirSite>, Option<(&MirMem, u16)>)> {
        self.lane_observations(a)
            .map(|(read, offset)| (read.owner, read.site(), read.mem.as_ref().zip(offset)))
    }

    pub(in crate::mir6502) fn arithmetic_lane(
        &self,
        a: u16,
        bodies: &BTreeSet<RoutineId>,
    ) -> Result<(), &'static str> {
        if !self.unexposed(a) || !self.memory.source_storage_disjoint(a) {
            return Err("physical-alias");
        }
        // An ABI reservation can be the very argument we are proving.
        // Check real invocation inputs, including helpers with unknown effects.
        use crate::mir6502::analysis::{
            effects::MirHomeByte, home_liveness::routine_return_home_uses,
        };
        let slot = MirFixedZpSlot(a as u8);
        for r in &self.program.routines {
            if bodies.contains(&r.id) {
                continue;
            }
            // The broad boundary liveness set reserves A0/A1 even for
            // procedures. A verified void result has no ABI output. Its
            // actual fixed reads, caller observations and escapes still count.
            if (r.direct_result_abi != Some(MirDirectResultAbi::Void)
                && routine_return_home_uses(r).contains(MirHomeByte::FixedZeroPage(slot)))
                || r.frame.direct_parameter_abi.as_ref().is_some_and(|widths| {
                    crate::mir6502::abi::parameter_bytes(widths)
                        .and_then(crate::mir6502::abi::argument_lanes)
                        .is_none_or(|lanes| lanes.contains(&MirParamLane::ZeroPage(slot)))
                })
            {
                return Err("entry-or-return");
            }
            for b in &r.blocks {
                for (op_index, op) in b.ops.iter().enumerate() {
                    let uses = match op {
                        MirOp::RuntimeHelper { .. } => {
                            runtime_contracts::helper_invocation(self.program, op)
                                .is_none_or(|i| i.inputs.contains(&MirArgHome::FixedZeroPage(slot)))
                        }
                        MirOp::Call { .. } | MirOp::SArgsCapture { .. } => classify_op(op)
                            .homes
                            .reads
                            .contains(&MirHomeByte::FixedZeroPage(slot)),
                        _ => false,
                    };
                    if uses
                        && !self.fresh(
                            &ReadObservation {
                                owner: r.id,
                                origin: ObservationOrigin::Operation(MirSite::Op {
                                    block: b.id,
                                    op_index,
                                }),
                                mem: None,
                                address: Some(a),
                                bytes: 1,
                            },
                            a,
                        )
                    {
                        return Err("uninitialized-input");
                    }
                }
            }
        }
        for read in &self.reads.sites {
            if read
                .address
                .is_some_and(|base| a.wrapping_sub(base) >= read.bytes)
                || bodies.contains(&read.owner)
            {
                continue;
            }
            let Some(MirSite::Op { block, op_index }) = read.site() else {
                return Err("machine-or-buffer");
            };
            let r = self
                .program
                .routines
                .iter()
                .find(|r| r.id == read.owner)
                .ok_or("owner")?;
            let op = r
                .blocks
                .iter()
                .find(|b| b.id == block)
                .and_then(|b| b.ops.get(op_index))
                .ok_or("site")?;
            if matches!(op, MirOp::RuntimeHelper { .. }) {
                let call =
                    runtime_contracts::helper_invocation(self.program, op).ok_or("unbound-read")?;
                if !call
                    .inputs
                    .contains(&MirArgHome::FixedZeroPage(MirFixedZpSlot(a as u8)))
                {
                    continue;
                }
            }
            if !self.fresh(read, a) {
                return Err("incoming-read");
            }
        }
        Ok(())
    }
}

pub(in crate::mir6502) fn machine_writes_disjoint(
    p: &MirProgram,
    map: &MirPhysicalMemory,
    overlaps: impl Fn(u16, u16) -> bool,
) -> bool {
    // A verified SArgs capture writes just the selected parameter frame,
    // already included in source_storage, the stack and low scratch.
    use runtime_contracts::observations::{Consumer, Observations};
    let coverage = Observations::collect(p, Consumer::PointerReads, &Trace::disabled());
    !coverage.unknown_capture
        && machine_observations(p, map, true)
            .iter()
            .filter(|w| Some(w.owner) != coverage.capture_body)
            .all(|w| w.address.is_some_and(|x| !overlaps(x, w.bytes)))
}
