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
        self.memory.execution_disjoint(address)
            && (address >= 256 || !self.facts.abi_lane(MirFixedZpSlot(address as u8)))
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
        [0xac, 0xad].into_iter().all(|a| {
            let mem = MirMem::FixedZeroPage(MirFixedZpSlot(a as u8));
            self.ownership.role(owner, &mem) == StorageRole::PointerScratch
                && self.hidden(a)
                && self.memory.source_storage_disjoint(a)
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
        let Some(MirSite::Op { block, op_index }) = read.site else {
            return false;
        };
        let Some(r) = self.program.routines.iter().find(|r| r.id == read.owner) else {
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
