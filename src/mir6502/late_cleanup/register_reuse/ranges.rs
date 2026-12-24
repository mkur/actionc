//! Bounds for one adjacent indexed operation. No facts escape this
//! invocation or change the shared physical-memory policy.
use super::*;
use crate::mir6502::analysis::cfg::MirCfg;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Blocker {
    LiveState,
    UnknownStorage,
    Extent,
    Mapping,
    Observable,
    Overlap,
    Guard,
    Index,
}

type Result<T> = std::result::Result<T, Blocker>;
pub(super) type Bytes = RangeInclusive<u16>;

pub(super) struct Access<'a> {
    globals: &'a [MirGlobal],
    memory: &'a MirPhysicalMemory,
    volatile: Option<BTreeSet<u16>>,
}

impl<'a> Access<'a> {
    #[cfg(test)]
    pub(super) fn new(program: &'a MirProgram, memory: &'a MirPhysicalMemory) -> Self {
        Self::from_parts(&program.globals, &program.routines, memory)
    }

    pub(super) fn from_parts(
        globals: &'a [MirGlobal],
        routines: &[MirRoutine],
        memory: &'a MirPhysicalMemory,
    ) -> Self {
        // A volatile address may have a second, nonvolatile spelling.
        // Unresolved ordered accesses grant no permission to remove reads.
        let volatile = (|| {
            let mut addresses = BTreeSet::new();
            for r in routines {
                for b in &r.blocks {
                    let mut ordered = false;
                    for op in &b.ops {
                        match op {
                            MirOp::ReadVolatileByte { source: mem }
                            | MirOp::WriteVolatileByte { destination: mem } => {
                                addresses.insert(memory.address(r.id, mem)?);
                            }
                            // Non-ZP volatile stores and wider volatile operations
                            // are bracketed by full memory barriers. Restrict
                            // their alias footprint only for fully resolved
                            // straight-line direct transfers.
                            MirOp::Barrier { effects }
                                if effects.opaque
                                    && effects.memory_reads == MirMemoryEffect::All
                                    && effects.memory_writes == MirMemoryEffect::All =>
                            {
                                ordered = !ordered
                            }
                            MirOp::Load {
                                src: MirAddr::Direct(mem),
                                width,
                                ..
                            }
                            | MirOp::Store {
                                dst: MirAddr::Direct(mem),
                                width,
                                ..
                            } if ordered => {
                                let first = memory.address(r.id, mem)?;
                                addresses.insert(first);
                                if *width == MirWidth::Word {
                                    addresses.insert(first.checked_add(1)?);
                                }
                            }
                            MirOp::LoadImm { .. }
                            | MirOp::Move {
                                src: MirValue::Def(MirDef::Reg(_)),
                                ..
                            } => {}
                            _ if ordered => return None,
                            _ => {}
                        }
                    }
                    if ordered {
                        return None;
                    }
                }
            }
            Some(addresses)
        })();
        Self {
            globals,
            memory,
            volatile,
        }
    }

    pub(super) fn ram(&self, bytes: &Bytes) -> Result<()> {
        // Common Atari application RAM below the cartridge and device windows.
        if *bytes.start() < 0x400 || *bytes.end() >= 0xa000 {
            return Err(Blocker::Mapping);
        }
        self.unobserved(bytes)
    }

    fn unobserved(&self, bytes: &Bytes) -> Result<()> {
        if self
            .volatile
            .as_ref()
            .is_none_or(|v| v.range(bytes.clone()).next().is_some())
            || !self
                .memory
                .execution_range_disjoint(*bytes.start(), *bytes.end())
        {
            return Err(Blocker::Observable);
        }
        Ok(())
    }

    // Only a declared global with a checked extent may supply the read.
    fn range(&self, owner: RoutineId, mem: &MirMem, max: u16) -> Result<Bytes> {
        let MirMem::Global { id, offset } = mem else {
            return Err(Blocker::UnknownStorage);
        };
        let g = self
            .globals
            .iter()
            .find(|g| g.id == *id)
            .ok_or(Blocker::UnknownStorage)?;
        if u32::from(*offset) + u32::from(max) >= u32::from(g.logical_size(g.storage_size)) {
            return Err(Blocker::Extent);
        }
        let start = self
            .memory
            .address(owner, mem)
            .ok_or(Blocker::UnknownStorage)?;
        let bytes = span(start, max)?;
        match g.backing {
            MirGlobalBacking::Absolute(base) if base.checked_add(*offset) == Some(start) => {
                if self
                    .memory
                    .program_image
                    .as_ref()
                    .is_none_or(|image| *bytes.start() < image.end && *bytes.end() >= image.start)
                {
                    return Err(Blocker::Overlap);
                }
            }
            MirGlobalBacking::Ordinary { .. }
                if self.memory.contains_ordinary_global_range(
                    mem,
                    start,
                    max.checked_add(1).ok_or(Blocker::Extent)?,
                ) => {}
            _ => return Err(Blocker::UnknownStorage),
        }
        Ok(bytes)
    }

    pub(super) fn indexed(&self, owner: RoutineId, mem: &MirMem, max: u8) -> Result<()> {
        let bytes = self.range(owner, mem, u16::from(max))?;
        self.ram(&bytes)?;
        // A crossing absolute indexed read first uses the original high byte.
        let page = *bytes.start() & 0xff00;
        if page != (*bytes.end() & 0xff00) {
            self.ram(&(page..=(page | (*bytes.end() & 255))))?;
        }
        Ok(())
    }

    pub(super) fn word(&self, owner: RoutineId, lo: &MirMem, hi: &MirMem) -> Result<Bytes> {
        let (MirMem::Global { id: a, offset: x }, MirMem::Global { id: b, offset: y }) = (lo, hi)
        else {
            return Err(Blocker::Index);
        };
        if a != b || x.checked_add(1) != Some(*y) {
            return Err(Blocker::Index);
        }
        let bytes = self.range(owner, lo, 1)?;
        if self.memory.address(owner, hi) != Some(*bytes.end()) {
            return Err(Blocker::Index);
        }
        if *bytes.start() < 256 {
            if !bytes.clone().all(|n| {
                u8::try_from(n).is_ok_and(|zp| {
                    crate::callee6502::sys_cio::APPLICATION_ZP.contains(&zp)
                        && !(0xa0..=0xaf).contains(&zp)
                })
            }) {
                return Err(Blocker::Mapping);
            }
            self.unobserved(&bytes)?;
        } else {
            self.ram(&bytes)?;
        }
        Ok(bytes)
    }
}

pub(super) fn span(start: u16, max: u16) -> Result<Bytes> {
    let end = u16::try_from(u32::from(start) + u32::from(max)).map_err(|_| Blocker::Extent)?;
    Ok(start..=end)
}

// A unique incoming edge to a reachable, non-entry block dominates its
// first instruction. Require a real branch with two distinct successors.
pub(super) fn predecessor<'a>(
    r: &'a MirRoutine,
    cfg: &MirCfg,
    body: &MirBlock,
) -> Option<&'a MirBlock> {
    if cfg.entry() == Some(body.id)
        || !cfg.reachable().contains(&body.id)
        || !body.params.is_empty()
    {
        return None;
    }
    let incoming = cfg.predecessors(body.id);
    if incoming.len() != 1 {
        return None;
    }
    let pred = &r.blocks[cfg.block_index(*incoming.first()?)?];
    let MirTerminator::Branch {
        then_edge,
        else_edge,
        ..
    } = &pred.terminator
    else {
        return None;
    };
    (then_edge.target != else_edge.target && then_edge.args.is_empty() && else_edge.args.is_empty())
        .then_some(pred)
}

fn guard<'a>(r: &'a MirRoutine, cfg: &MirCfg, body: &MirBlock, carry: bool) -> Option<&'a [MirOp]> {
    let pred = predecessor(r, cfg, body)?;
    let MirTerminator::Branch {
        cond, then_edge, ..
    } = &pred.terminator
    else {
        return None;
    };
    let test = match cond {
        MirCond::FlagTest(test) => test,
        MirCond::FusedCompare {
            producer,
            flag_test,
        } if producer.block == pred.id
            && Some(producer.op_index) == pred.ops.len().checked_sub(1) =>
        {
            flag_test
        }
        _ => return None,
    };
    let sense = match test {
        MirFlagTest::CSet => true,
        MirFlagTest::CClear => false,
        _ => return None,
    };
    ((then_edge.target == body.id) == (sense == carry)).then_some(&pred.ops)
}

pub(super) fn byte_max(r: &MirRoutine, cfg: &MirCfg, body: &MirBlock, reg: MirReg) -> Option<u8> {
    let MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Lt,
        left: MirValue::Def(MirDef::Reg(index)),
        right: MirValue::ConstU8(limit),
        width: MirWidth::Byte,
        signed: false,
    } = guard(r, cfg, body, false)?.last()?
    else {
        return None;
    };
    if *index != reg {
        return None;
    }
    limit.checked_sub(1)
}

pub(super) fn word_max(r: &MirRoutine, cfg: &MirCfg, body: &MirBlock, hi: &MirMem) -> Result<u16> {
    let [
        ..,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value,
            width: MirWidth::Byte,
        },
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(tested),
            width: MirWidth::Byte,
            signed: false,
        },
    ] = guard(r, cfg, body, true).ok_or(Blocker::Guard)?
    else {
        return Err(Blocker::Guard);
    };
    if tested != hi || *value > 255 {
        return Err(Blocker::Guard);
    }
    Ok((*value << 8) | 255)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::mir6502::late_cleanup::tests::{imm, program};

    pub(in crate::mir6502::late_cleanup::register_reuse) fn glob(offset: u16) -> MirMem {
        MirMem::Global {
            id: crate::nir::SymbolId(0),
            offset,
        }
    }
    pub(in crate::mir6502::late_cleanup::register_reuse) fn object(
        address: u16,
        size: u16,
    ) -> (MirProgram, MirPhysicalMemory) {
        let mut p = program(vec![]);
        let id = crate::nir::SymbolId(0);
        p.globals.push(MirGlobal {
            id,
            name: "array".into(),
            kind: "".into(),
            width: Some(MirWidth::Byte),
            storage_size: size,
            backing: MirGlobalBacking::Absolute(address),
            init: None,
        });
        let mut m = MirPhysicalMemory::default();
        m.global(id, address, size, false);
        m.program_image = Some(0x3000..0x3100);
        m.protect_execution_ranges(vec![(0x3000, 0x3100)]);
        (p, m)
    }

    #[test]
    fn exact_extent_and_observable_preliminary_read() {
        let (mut p, mut m) = object(0x80f0, 255);
        let id = p.routines[0].id;
        let a = Access::new(&p, &m);
        assert!(a.indexed(id, &glob(1), 253).is_ok());
        assert_eq!(a.indexed(id, &glob(1), 254), Err(Blocker::Extent));
        assert_eq!(span(0xffff, 0), Ok(0xffff..=0xffff));
        assert_eq!(span(0xffff, 1), Err(Blocker::Extent));
        m.protect_execution_ranges(vec![(0x8001, 0x8002)]);
        assert_eq!(
            Access::new(&p, &m).indexed(id, &glob(0), 18),
            Err(Blocker::Observable)
        );
        m.protect_execution_ranges(vec![]);
        p.routines[0].blocks[0].ops.push(MirOp::ReadVolatileByte {
            source: MirMem::Absolute(0x8101),
        });
        assert_eq!(
            Access::new(&p, &m).indexed(id, &glob(0), 18),
            Err(Blocker::Observable)
        );
        let (p, mut m) = object(0x9fff, 2);
        assert!(Access::new(&p, &m).indexed(id, &glob(0), 0).is_ok());
        assert!(Access::new(&p, &m).indexed(id, &glob(0), 1).is_err());
        m.global(p.globals[0].id, 0x8000, 2, false);
        assert_eq!(
            Access::new(&p, &m).indexed(id, &glob(0), 0),
            Err(Blocker::UnknownStorage)
        );
    }

    #[test]
    fn only_coherent_words_in_unreserved_ram() {
        for (start, ok) in [
            (0x7f, false),
            (0x80, true),
            (0x9f, false),
            (0xac, false),
            (0xe2, true),
            (0xff, false),
            (0x3000, false),
            (0x600, true),
            (0xd500, false),
        ] {
            let (p, m) = object(start, 3);
            let a = Access::new(&p, &m);
            assert_eq!(a.word(RoutineId(0), &glob(0), &glob(1)).is_ok(), ok);
            assert!(a.word(RoutineId(0), &glob(0), &glob(2)).is_err());
        }
    }

    #[test]
    fn guard_is_the_immediate_unique_incoming_edge() {
        for n in [0u8, 1, 254, 255] {
            let mut r = program(vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Lt,
                left: MirValue::Def(MirDef::Reg(MirReg::X)),
                right: MirValue::ConstU8(n),
                width: MirWidth::Byte,
                signed: false,
            }])
            .routines
            .remove(0);
            for id in [1, 2] {
                let mut b = r.blocks[0].clone();
                b.id = MirBlockId(id);
                b.ops.clear();
                r.blocks.push(b);
            }
            r.blocks[0].terminator = MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::CClear),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            };
            let cfg = MirCfg::from_routine(&r).unwrap();
            assert_eq!(
                byte_max(&r, &cfg, &r.blocks[1], MirReg::X),
                n.checked_sub(1)
            );
            assert_eq!(byte_max(&r, &cfg, &r.blocks[2], MirReg::X), None);
            assert_eq!(byte_max(&r, &cfg, &r.blocks[1], MirReg::Y), None);
            r.blocks[0].ops = vec![
                imm(n.into()),
                MirOp::Compare {
                    dst: MirCondDest::Flags,
                    op: MirCompareOp::Lt,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::PointerCell(glob(1)),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ];
            assert_eq!(
                word_max(&r, &cfg, &r.blocks[2], &glob(1)),
                Ok((u16::from(n) << 8) | 255)
            );
            assert_eq!(
                word_max(&r, &cfg, &r.blocks[1], &glob(1)),
                Err(Blocker::Guard)
            );
            assert_eq!(
                word_max(&r, &cfg, &r.blocks[2], &glob(0)),
                Err(Blocker::Guard)
            );
            r.blocks[0].ops.push(imm(0));
            assert!(word_max(&r, &cfg, &r.blocks[2], &glob(1)).is_err());
            r.blocks[0].ops.pop();
            r.blocks[1].terminator = MirTerminator::Jump(MirEdge::plain(MirBlockId(2)));
            assert!(
                word_max(
                    &r,
                    &MirCfg::from_routine(&r).unwrap(),
                    &r.blocks[2],
                    &glob(1)
                )
                .is_err()
            );
        }
    }
}

/// Recheck structure on the final CFG. Physical disjointness and RAM
/// eligibility are proved separately by the transaction's placement replay.
pub(in crate::mir6502) fn guarded_word_input(
    r: &MirRoutine,
    b: &MirBlock,
    k: usize,
    mem: &MirMem,
) -> bool {
    let Some(index) = crate::mir6502::analysis::machine_values::paged_index(&b.ops) else {
        return false;
    };
    if index.next != k || mem != index.lo {
        return false;
    }
    MirCfg::from_routine(r).is_ok_and(|cfg| word_max(r, &cfg, b, index.hi).is_ok())
}
