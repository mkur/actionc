//! Whole-program observations of the four physical Action argument scratch bytes.
use super::*;
use crate::mir6502::analysis::{
    cfg::MirCfg,
    effects::{MirMemoryEffects, classify_op, classify_terminator, classify_value},
    known_callees::fixed_storage_address,
    sites::MirSite,
};
use std::collections::{BTreeMap, VecDeque};

const ALL: u8 = 0b1111;

fn mask(address: u16, bytes: u16) -> u8 {
    (0..4).fold(0, |bits, i| {
        bits | (u8::from((0xa0u16 + i).wrapping_sub(address) < bytes) << i)
    })
}

#[derive(Clone, Copy, Default, Debug)]
struct Access {
    reads: u8,
    writes: u8,
    /// Unconditional stores to fixed source memory. A may-write, ABI clobber,
    /// or the borrower's own new home store cannot kill a source lifetime.
    defines: u8,
}

impl Access {
    fn unknown() -> Self {
        Self {
            reads: ALL,
            writes: ALL,
            defines: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct Projection<'a> {
    program: &'a MirProgram,
    layout: Option<&'a MirPhysicalMemory>,
    logical_parameters: bool,
}

impl Projection<'_> {
    fn lanes(&self, r: &MirRoutine, mem: &MirMem, width: u16) -> u8 {
        if let Some(address) = fixed_storage_address(self.program, mem) {
            return mask(address, width);
        }
        // Named homes are checked separately, including discontiguous lanes.
        if self.logical_parameters && matches!(mem, MirMem::Param { .. }) {
            return 0;
        }
        if matches!(mem, MirMem::Param { .. } | MirMem::Local { .. })
            && r.frame.object_lane(mem, 0).is_some()
        {
            return (0..width).fold(0, |bits, offset| match r.frame.object_lane(mem, offset) {
                Some(MirParamLane::ZeroPage(slot)) => bits | mask(u16::from(slot.0), 1),
                Some(MirParamLane::Reg(_)) => bits,
                None => ALL,
            });
        }
        if let MirMem::ZeroPage(slot) = mem {
            return r
                .frame
                .zero_page_allocations
                .iter()
                .find(|a| a.slot == *slot)
                .map_or(ALL, |a| mask(u16::from(a.start.0), width));
        }
        self.layout
            .and_then(|m| {
                m.address(r.id, mem)
                    .or_else(|| m.assembly_address(r.id, mem))
            })
            .map_or(0, |a| mask(a, width))
    }

    fn memory(&self, r: &MirRoutine, m: &MirMemoryEffects) -> Access {
        let mut a = Access::default();
        for range in &m.direct_reads {
            a.reads |= self.lanes(r, &range.base, range.bytes);
        }
        for range in &m.direct_writes {
            a.writes |= self.lanes(r, &range.base, range.bytes);
        }
        for mem in &m.address_references {
            a.reads |= self.lanes(r, mem, 1);
        }
        if m.indirect_reads || m.opaque || m.ordered_access {
            a.reads |= ALL;
        }
        if m.indirect_writes || m.opaque || m.may_write_any || m.ordered_access {
            a.writes |= ALL;
        }
        a.reads |= self.regions(r, &m.structured_reads);
        a.writes |= self.regions(r, &m.structured_writes);
        a
    }

    fn regions(&self, r: &MirRoutine, effect: &MirMemoryEffect) -> u8 {
        match effect {
            MirMemoryEffect::None => 0,
            MirMemoryEffect::All | MirMemoryEffect::Unknown => ALL,
            MirMemoryEffect::Regions(ranges) => ranges.iter().fold(0, |bits, region| {
                let offset = region.offset;
                let mem = match region.kind {
                    MirMemoryRegionKind::AbsoluteRange | MirMemoryRegionKind::ZeroPage => {
                        MirMem::Absolute(offset)
                    }
                    MirMemoryRegionKind::Stack => MirMem::Absolute(0x100u16.wrapping_add(offset)),
                    MirMemoryRegionKind::Local(id) => MirMem::Local { id, offset },
                    MirMemoryRegionKind::Param(id) => MirMem::Param { id, offset },
                    MirMemoryRegionKind::Global(id) => MirMem::Global { id, offset },
                    MirMemoryRegionKind::Static(id) => MirMem::Static { id, offset },
                };
                bits | self.lanes(r, &mem, region.size)
            }),
        }
    }

    // A normal-return preservation guarantee alone says nothing about an
    // incoming value being read. Use independently closed read/write ranges.
    fn reviewed_machine(&self, r: &MirRoutine) -> Option<Access> {
        let facts = crate::mir6502::analysis::known_callees::reviewed_contract(self.program, r)?;
        if !facts.buffers.is_empty() || facts.indirect_writes.is_some() {
            return None;
        }
        let ranges =
            |direction: &Option<Vec<crate::callee6502::DataRange<crate::nir::SymbolId>>>| {
                direction.as_ref().map_or(ALL, |ranges| {
                    ranges.iter().fold(0, |bits, range| {
                        let Some(bytes) = range
                            .end
                            .checked_sub(range.start)
                            .and_then(|n| n.checked_add(1))
                        else {
                            return ALL;
                        };
                        if let Some(id) = range.global {
                            let mem = MirMem::Global {
                                id,
                                offset: range.start,
                            };
                            let address = fixed_storage_address(self.program, &mem)
                                .or_else(|| self.layout?.address(r.id, &mem));
                            bits | address.map_or(ALL, |a| mask(a, bytes))
                        } else {
                            bits | mask(range.start, bytes)
                        }
                    })
                })
            };
        Some(Access {
            reads: ranges(&facts.reads),
            writes: ranges(&facts.writes),
            defines: 0,
        })
    }

    fn op(&self, r: &MirRoutine, op: &MirOp) -> Access {
        match op {
            MirOp::MachineBlock { .. } => {
                return self.reviewed_machine(r).unwrap_or_else(Access::unknown);
            }
            MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. } | MirOp::Call { .. } => {
                return Access::unknown();
            }
            _ => {}
        }
        let mut access = self.memory(r, &classify_op(op).memory);
        if let MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(address)),
            width,
            ..
        } = op
        {
            access.defines = mask(
                *address,
                match width {
                    MirWidth::Byte => 1,
                    MirWidth::Word => 2,
                },
            );
        }
        access
    }
}

struct Site {
    routine: RoutineId,
    at: MirSite,
    access: Access,
    logical: Access,
    next: Vec<usize>,
}

/// A backwards may-read analysis. A different byte left behind by a borrower
/// is observable until every continuing path overwrites it before reading.
struct Flow {
    sites: Vec<Site>,
    entries: BTreeMap<RoutineId, usize>,
    exits: BTreeMap<RoutineId, Vec<usize>>,
}

impl Flow {
    fn new(projection: &Projection<'_>) -> Option<Self> {
        let logical = Projection {
            logical_parameters: true,
            ..*projection
        };
        let mut sites = Vec::new();
        let mut entries = BTreeMap::new();
        let mut exits = BTreeMap::new();
        for r in &projection.program.routines {
            if r.blocks.is_empty() {
                continue;
            }
            let cfg = MirCfg::from_routine(r).ok()?;
            let mut starts = BTreeMap::new();
            for block in &r.blocks {
                starts.insert(block.id, sites.len());
                for (op_index, op) in block.ops.iter().enumerate() {
                    sites.push(Site {
                        routine: r.id,
                        at: MirSite::Op {
                            block: block.id,
                            op_index,
                        },
                        access: projection.op(r, op),
                        logical: logical.op(r, op),
                        next: vec![sites.len() + 1],
                    });
                }
                let access = projection.memory(r, &classify_terminator(&block.terminator).memory);
                sites.push(Site {
                    routine: r.id,
                    at: MirSite::Terminator { block: block.id },
                    access,
                    logical: logical.memory(r, &classify_terminator(&block.terminator).memory),
                    next: vec![],
                });
            }
            entries.insert(r.id, starts[&cfg.entry()?]);
            for block in &r.blocks {
                let end = starts[&block.id] + block.ops.len();
                sites[end]
                    .next
                    .extend(cfg.successors(block.id).iter().map(|b| starts[b]));
                if matches!(
                    block.terminator,
                    MirTerminator::Return | MirTerminator::Exit
                ) {
                    exits.entry(r.id).or_insert_with(Vec::new).push(end);
                }
            }
        }
        Some(Self {
            sites,
            entries,
            exits,
        })
    }

    fn live_in(&self) -> Vec<u8> {
        let mut predecessors = vec![vec![]; self.sites.len()];
        for (i, site) in self.sites.iter().enumerate() {
            for &n in &site.next {
                predecessors[n].push(i);
            }
        }
        let mut live = vec![0; self.sites.len()];
        let mut pending: VecDeque<_> = (0..live.len()).rev().collect();
        while let Some(i) = pending.pop_front() {
            let site = &self.sites[i];
            let after = site.next.iter().fold(0, |bits, &j| bits | live[j]);
            let before = site.access.reads | (after & !site.access.defines);
            if before != live[i] {
                live[i] = before;
                pending.extend(&predecessors[i]);
            }
        }
        live
    }
}

mod contexts;
use contexts::Analysis;
pub(super) use contexts::diagnose;
mod placement;
pub(super) use placement::{Candidates, candidates, record};
pub(in crate::mir6502) use placement::{replay, verify_claims};

#[cfg(test)]
mod tests;
