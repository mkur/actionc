//! Keep a captured base in compiler scratch and use Y for a byte displacement.
use super::*;
use crate::mir6502::analysis::{
    sites::{MirProgramPoint, MirRoutineGeneration, MirSite},
    storage_ownership::{DEST_POINTER_SCRATCH_LO, POINTER_SCRATCH_LO},
};
use MirReg::{A, X, Y};
use MirWidth::Byte;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Scalar {
        cell: MirMem,
        mask: Option<u8>,
    },
    Indexed {
        index: MirMem,
        steps: i8,
        table: MirMem,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Window {
    owner: RoutineId,
    capture: usize,
    advance: usize,
    store: MirProgramPoint,
    lo: MirFixedZpSlot,
    base: MirMem,
    index: MirMem,
    source: Source,
}

fn direct(op: &MirOp, reg: MirReg) -> Option<&MirMem> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(r),
            src: MirAddr::Direct(m),
            width: Byte,
        } if *r == reg => Some(m),
        _ => None,
    }
}

fn lane(m: &MirMem, offset: u16) -> Option<MirMem> {
    Some(match *m {
        MirMem::Param { id, offset: 0 } => MirMem::Param { id, offset },
        MirMem::Local { id, offset: 0 } => MirMem::Local { id, offset },
        MirMem::Global { id, offset: 0 } => MirMem::Global { id, offset },
        _ => return None,
    })
}

fn capture_store(slot: u8) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
        src: MirValue::Def(MirDef::Reg(A)),
        width: Byte,
    }
}

// Require adjacent operations. A block edge can enter before the capture only.
fn window(
    owner: RoutineId,
    b: &MirBlock,
    i: usize,
    generation: MirRoutineGeneration,
) -> Option<Window> {
    let ops = &b.ops;
    let MirOp::AdvanceAddress {
        consumer,
        index: MirValue::Def(MirDef::Reg(A)),
        scale: 1,
    } = ops.get(i)?
    else {
        return None;
    };
    let MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }) = consumer else {
        return None;
    };
    if !matches!(lo.0, DEST_POINTER_SCRATCH_LO | POINTER_SCRATCH_LO) {
        return None;
    }
    let capture = i.checked_sub(5)?;
    let base = direct(&ops[capture], A)?;
    if ops[capture + 1] != capture_store(lo.0)
        || direct(&ops[capture + 2], A)? != &lane(base, 1)?
        || ops[capture + 3] != capture_store(lo.0 + 1)
    {
        return None;
    }
    let index = lane(direct(&ops[i - 1], A)?, 0)?;
    let mut end = i + 2;
    let source = if let Some(cell) = direct(ops.get(i + 1)?, A) {
        let mask = if let MirOp::Binary {
            op: MirBinaryOp::And,
            dst: MirDef::Reg(A),
            left: MirValue::Def(MirDef::Reg(A)),
            right: MirValue::ConstU8(mask),
            width: Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        } = ops.get(end)?
        {
            end += 1;
            Some(*mask)
        } else {
            None
        };
        Source::Scalar {
            cell: lane(cell, 0)?,
            mask,
        }
    } else {
        let index = lane(direct(ops.get(i + 1)?, Y)?, 0)?;
        let mut steps = 0i8;
        while let MirOp::UpdateReg { op, reg: Y } = ops.get(end)? {
            let delta = match op {
                MirUpdateOp::Inc => 1,
                MirUpdateOp::Dec => -1,
                _ => return None,
            };
            if steps.abs() == 3 || steps * delta < 0 {
                return None;
            }
            steps += delta;
            end += 1;
        }
        let MirOp::Load {
            dst: MirDef::Reg(A),
            src: MirAddr::AbsoluteIndexedY { base: table },
            width: Byte,
        } = ops.get(end)?
        else {
            return None;
        };
        end += 1;
        Source::Indexed {
            index,
            steps,
            table: table.clone(),
        }
    };
    if !matches!(ops.get(end)?,MirOp::StoreIndirect{consumer:c,src:MirValue::Def(MirDef::Reg(A)),offset:0} if consumer==c)
    {
        return None;
    }
    Some(Window {
        owner,
        capture,
        advance: i,
        store: MirProgramPoint {
            generation,
            site: MirSite::Op {
                block: b.id,
                op_index: end,
            },
        },
        lo: *lo,
        base: base.clone(),
        index,
        source,
    })
}

#[cfg(test)]
mod tests;

fn binding<'a>(r: &'a MirRoutine, b: &MirBlock, w: &Window) -> Option<&'a MirIndirectByteStore> {
    if r.id != w.owner
        || w.store.site.block() != b.id
        || b.ops
            .iter()
            .filter(|op| matches!(op, MirOp::StoreIndirect { .. }))
            .count()
            != 1
    {
        return None;
    }
    let mut facts = r
        .frame
        .indirect_byte_stores
        .iter()
        .filter(|f| f.owner == r.id && f.block == b.id);
    let fact = facts.next()?;
    (facts.next().is_none() && w.base == fact.base && w.index == fact.index).then_some(fact)
}

use crate::mir6502::{
    analysis::posthome::PostHomeAnalysisSnapshot,
    rewrite::context::{MirProof, PostHomeRewriteContext},
};

impl Window {
    fn end(&self) -> usize {
        let MirSite::Op { op_index, .. } = self.store.site else {
            unreachable!()
        };
        op_index + 1
    }
    fn physical(&self, memory: &MirPhysicalMemory, fact: &MirIndirectByteStore) -> bool {
        let cell = |m: &MirMem| {
            memory.address(self.owner, m).is_some_and(|a| {
                (a < 0x100 || (0x400..0x8000).contains(&a))
                    && a.wrapping_sub(u16::from(self.lo.0)) >= 2
                    && memory.execution_disjoint(a)
            })
        };
        if !cell(&self.base)
            || !lane(&self.base, 1).is_some_and(|hi| cell(&hi))
            || !cell(&self.index)
        {
            return false;
        }
        // Each page covers all 256 possible low bytes of the base and
        // all 256 indices, including the NMOS preliminary read on a carry.
        if !fact
            .pages
            .iter()
            .all(|&page| memory.retention_ram_range(page, u32::from(page) + 511))
        {
            return false;
        }
        match &self.source {
            Source::Scalar { cell: value, .. } => cell(value),
            Source::Indexed { index, table, .. } => {
                cell(index)
                    && memory.address(self.owner, table).is_some_and(|a| {
                        // No zero-page,X substitution or wrapping into the pair.
                        a >= 0x400 && u32::from(a) + 255 < 0x8000
                    })
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Edit {
    window: Window,
    fact: MirIndirectByteStore,
}

fn windows(r: &MirRoutine) -> impl Iterator<Item = (&MirBlock, Window)> {
    r.blocks.iter().flat_map(move |b| {
        (5..b.ops.len()).filter_map(move |i| {
            let w = window(r.id, b, i, MirRoutineGeneration::initial())?;
            Some((b, w))
        })
    })
}

fn discover(
    p: &MirProgram,
    memory: &MirPhysicalMemory,
    trace: &Trace,
) -> Result<Vec<Edit>, Declined> {
    let reads = std::cell::LazyCell::new(|| pointer_reads(p, memory, trace));
    let physical = std::cell::LazyCell::new(|| row_reads::RowReads::new(p, memory, &reads.0));
    let known = std::cell::LazyCell::new(|| MirKnownCalleeSummaries::analyze_for_rewriting(p));
    let mut edits = vec![];
    for r in &p.routines {
        let mut sites = vec![];
        for (b, w) in windows(r) {
            trace.count("indirect_store_candidates", 1);
            let Some(fact) = binding(r, b, &w) else {
                trace.count("indirect_store_unbound", 1);
                continue;
            };
            if !w.physical(memory, fact) {
                trace.count("indirect_store_range", 1);
                continue;
            }
            if !physical.private_pointer_pair(r.id, w.lo, reads.1) {
                trace.count("indirect_store_observed", 1);
                continue;
            }
            if matches!(&b.terminator,MirTerminator::Branch{cond:MirCond::FusedCompare{producer,..},..}
                if producer.block==b.id && (w.capture..w.end()).contains(&producer.op_index))
            {
                trace.count("indirect_store_reference", 1);
                continue;
            }
            sites.push((w, fact));
        }
        if sites.is_empty() {
            continue;
        }
        let snapshot = PostHomeAnalysisSnapshot::new_with_known_callees(
            r,
            MirRoutineGeneration::initial(),
            &known,
        )
        .map_err(|_| Declined::Analysis)?;
        let ctx = PostHomeRewriteContext::new(&snapshot);
        // Unknown application reads conservatively cover every fixed home
        // in generic liveness. After the physical proof above, only typed
        // compiler uses can observe this private pair. Keep every explicit
        // transfer, including reads on successor paths and at calls.
        let scratch = std::cell::LazyCell::new(|| {
            use crate::mir6502::analysis::home_liveness::{
                MirHomeLiveness, collect_home_transfers,
            };
            MirHomeLiveness::analyze_transfers(
                r,
                snapshot.cfg(),
                collect_home_transfers(r, &Default::default()),
            )
        });
        let live = byte::liveness(r, &known)?;
        for (w, fact) in sites {
            let pair = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: w.lo });
            if !matches!(
                ctx.pointer_pair_dead_after(pair, w.store),
                MirProof::Proven(())
            ) && ![w.lo, MirFixedZpSlot(w.lo.0 + 1)].into_iter().all(|slot| {
                use crate::mir6502::analysis::effects::MirHomeByte;
                snapshot.routine().validate_point(w.store).is_ok()
                    && matches!(
                        scratch.live_after(MirHomeByte::FixedZeroPage(slot), w.store.site),
                        Ok(false)
                    )
            }) {
                trace.count("indirect_store_pair_live", 1);
                continue;
            }
            let after = live
                .live_after(w.store.site)
                .map_err(|_| Declined::Analysis)?;
            if after.registers.y
                || (matches!(w.source, Source::Indexed { .. }) && after.registers.x)
                || after.flags.c
                || after.flags.n
                || after.flags.z
                || after.flags.v
            {
                trace.count("indirect_store_live", 1);
                continue;
            }
            if matches!(w.source, Source::Indexed { .. })
                && known.get(r.id).is_some_and(|s| s.preserves_register(X))
            {
                trace.count("indirect_store_preserved_x", 1);
                continue;
            }
            edits.push(Edit {
                window: w,
                fact: fact.clone(),
            });
        }
    }
    Ok(edits)
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Edits(Vec<Edit>);

impl Edits {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(super) fn accepted_trial(&self, trace: &Trace) {
        for e in &self.0 {
            trace.count(
                match e.window.source {
                    Source::Scalar { .. } => "indirect_store_trial_scalar",
                    Source::Indexed { .. } => "indirect_store_trial_indexed",
                },
                1,
            );
        }
    }
}

fn enabled(config: &Mir6502Config) -> bool {
    // Both forms save bytes and cycles. Any earlier index simplification
    // still follows byte::apply's own goal policy.
    config.enable_peepholes && config.enable_late_private_store_cleanup
}

pub(super) fn possible(p: &MirProgram, config: &Mir6502Config) -> bool {
    enabled(config)
        && p.routines.iter().any(|r| {
            !r.frame.indirect_byte_stores.is_empty()
                && windows(r).any(|(b, w)| binding(r, b, &w).is_some())
        })
}

fn splice(b: &mut MirBlock, w: &Window) {
    let mut range = w.advance..w.end();
    let mut ops = b.ops[range.clone()].to_vec();
    match &w.source {
        Source::Scalar { .. } => {
            // Keep the index load into A available to prefix outlining.
            ops[0] = MirOp::Move {
                dst: MirDef::Reg(Y),
                src: MirValue::Def(MirDef::Reg(A)),
                width: Byte,
            };
        }
        Source::Indexed { index, table, .. } => {
            // The first load replaces the advance and its A input. The
            // source index wraps as a byte before adding the table base.
            range.start -= 1;
            ops[0] = MirOp::Load {
                dst: MirDef::Reg(Y),
                src: MirAddr::Direct(w.index.clone()),
                width: Byte,
            };
            ops[1] = MirOp::Load {
                dst: MirDef::Reg(X),
                src: MirAddr::Direct(index.clone()),
                width: Byte,
            };
            let read = ops.len() - 2;
            for step in &mut ops[2..read] {
                let MirOp::UpdateReg { reg, .. } = step else {
                    unreachable!()
                };
                *reg = X;
            }
            ops[read] = MirOp::Load {
                dst: MirDef::Reg(A),
                src: MirAddr::AbsoluteIndexedX {
                    base: table.clone(),
                },
                width: Byte,
            };
        }
    }
    *ops.last_mut().unwrap() = MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY { zp: w.lo },
        src: MirValue::Def(MirDef::Reg(A)),
        width: Byte,
    };
    crate::mir6502::rewrite::driver::shift_fused_compare_producer_after_splice(
        b.id,
        &mut b.terminator,
        &range,
        ops.len(),
    );
    b.ops.splice(range, ops);
}

// Generic AdvanceAddress effects do not promise any particular flag writes.
// This exact scale-one sequence ends in ADC of the high lane. Include its
// definite C/V definitions when checking whether their removal exposes an
// incoming flag to a later call. Keep general MIR liveness unchanged.
fn entry_preserved(r: &MirRoutine, candidate: &MirRoutine) -> Result<bool, Declined> {
    use crate::mir6502::analysis::{
        cfg::MirCfg,
        effects::MirFlagSet,
        entry_flags::MirKnownCalleeEntryFlags,
        machine_liveness::{MirMachineLiveSet, MirMachineLiveness},
    };
    if matches!(
        MirKnownCalleeEntryFlags::analyze(r),
        MirKnownCalleeEntryFlags::Unknown
    ) {
        return Ok(true);
    }
    let cfg = MirCfg::from_routine(r).map_err(|_| Declined::Analysis)?;
    let f = MirMachineLiveness::entry_inputs_with_calls(r, &cfg, &|op| {
        matches!(
            op,
            MirOp::AdvanceAddress {
                consumer: MirAddressConsumer::IndirectIndexedY(_),
                scale: 1,
                index: MirValue::Def(MirDef::Reg(A))
            }
        )
        .then_some((
            MirMachineLiveSet::default(),
            MirMachineLiveSet {
                flags: MirFlagSet {
                    c: true,
                    v: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        ))
    })
    .ok_or(Declined::Analysis)?
    .flags;
    Ok(
        MirKnownCalleeEntryFlags::analyze(candidate).unobserved(MirFlagSet {
            c: !f.c,
            v: !f.v,
            ..Default::default()
        }),
    )
}

pub(super) fn apply(
    p: &mut MirProgram,
    memory: &MirPhysicalMemory,
    config: &Mir6502Config,
    trace: &Trace,
) -> Result<Edits, Declined> {
    if !enabled(config) {
        return Ok(Edits::default());
    }
    let mut edits = discover(p, memory, trace)?;
    // Discovery admits at most one store per block. Recheck the public
    // entry contract even when a nested call has narrower local effects.
    for r in &mut p.routines {
        if !edits.iter().any(|e| e.window.owner == r.id) {
            continue;
        }
        let mut candidate = r.clone();
        for edit in edits.iter().rev().filter(|e| e.window.owner == r.id) {
            let b = candidate
                .blocks
                .iter_mut()
                .find(|b| b.id == edit.window.store.site.block())
                .ok_or(Declined::InvalidChange)?;
            splice(b, &edit.window);
        }
        if !entry_preserved(r, &candidate)? {
            let before = edits.len();
            edits.retain(|e| e.window.owner != r.id);
            trace.count("indirect_store_entry_flags", before - edits.len());
            continue;
        }
        *r = candidate;
    }
    Ok(Edits(edits))
}
