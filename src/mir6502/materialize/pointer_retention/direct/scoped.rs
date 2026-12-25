//! Bounded uses of a copied pair left after the ordinary retention rewrites.
use super::*;
use crate::mir6502::analysis::{
    posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration,
    storage_ownership::ObjectAddressControl,
};
use crate::mir6502::rewrite::driver::shift_fused_compare_producer_after_splice;

struct Edit {
    owner: RoutineId,
    generation: MirRoutineGeneration,
    block: MirBlockId,
    at: usize,
    original: Vec<MirOp>,
    home: MirFixedZpSlot,
    consumers: Vec<MirSite>,
}

fn read(op: &MirOp) -> bool {
    matches!(
        op,
        MirOp::LoadIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            dst: MirDef::Reg(MirReg::A),
            ..
        } | MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
            },
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte
        }
    )
}

// Keep offsets, current Y and the data operand. A fixed-lane read as
// arithmetic data is never a replacement site.
fn redirect(op: &mut MirOp, home: MirFixedZpSlot) -> Option<()> {
    let slot = match op {
        MirOp::LoadIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
            dst: MirDef::Reg(MirReg::A),
            ..
        }
        | MirOp::StoreIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        }
        | MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY { zp: lo },
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
        }
        | MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { zp: lo },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => lo,
        _ => return None,
    };
    if slot.0 != POINTER_SCRATCH_LO {
        return None;
    }
    *slot = home;
    Some(())
}

fn arithmetic(op: &MirOp, allow_sub: bool) -> bool {
    let MirOp::Binary {
        op: kind,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(_),
        width: MirWidth::Byte,
        carry_in: Some(carry),
        carry_out: MirCarryOut::Ignore,
    } = op
    else {
        return false;
    };
    (*kind == MirBinaryOp::Add && *carry == MirCarryIn::Clear)
        || (allow_sub && *kind == MirBinaryOp::Sub && *carry == MirCarryIn::Set)
}

fn computed_y(ops: &[MirOp], id: RoutineId, map: &MirPhysicalMemory) -> bool {
    let [
        value,
        add,
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ] = ops
    else {
        return false;
    };
    reload(value, MirReg::A, id, map) && arithmetic(add, false)
}

fn comparison(op: &MirOp, id: RoutineId, map: &MirPhysicalMemory) -> bool {
    let MirOp::Compare {
        dst: MirCondDest::Flags,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right,
        width: MirWidth::Byte,
        signed: false,
        ..
    } = op
    else {
        return false;
    };
    match right {
        MirValue::ConstU8(_) => true,
        MirValue::PointerCell(m) => independent(m, id, map),
        _ => false,
    }
}

fn staged_sum(
    add: &MirOp,
    store: &MirOp,
    lo: MirFixedZpSlot,
    id: RoutineId,
    map: &MirPhysicalMemory,
) -> bool {
    let MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(m),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::Clear),
        carry_out: MirCarryOut::Produce,
    } = add
    else {
        return false;
    };
    let MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    } = store
    else {
        return false;
    };
    independent(m, id, map)
        && slot.0 == POINTER_INDEX_SCRATCH_LO
        && slot.0.wrapping_sub(lo.0) > 1
        && map.execution_disjoint(u16::from(slot.0))
        && map.source_storage_disjoint(u16::from(slot.0))
}

fn explicit_load(op: &MirOp, offset: u16) -> bool {
    read(op) && matches!(op, MirOp::LoadIndirect{offset:n,..} if *n==offset)
}

fn accesses(
    ops: &[MirOp],
    lo: MirFixedZpSlot,
    id: RoutineId,
    map: &MirPhysicalMemory,
) -> Option<Vec<usize>> {
    if let Some((len, _)) = simple_store(ops, lo, id, map) {
        return Some(vec![len - 1]);
    }
    let store_y = |op: &MirOp| {
        matches!(
            op,
            MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY {
                    zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
                },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte
            }
        )
    };
    if let [_, _, _, payload, store, ..] = ops
        && store_y(store)
        && computed_y(&ops[..3], id, map)
        && reload(payload, MirReg::A, id, map)
    {
        return Some(vec![4]);
    }
    let index = usize::from(reload(ops.first()?, MirReg::Y, id, map));
    let tail = &ops[index..];
    if !read(tail.first()?) {
        return None;
    }
    // Redirect both fetches. In particular the first low load alone
    // remains ineligible when the high load or final store is live.
    match tail {
        [first, update, last, ..]
            if arithmetic(update, true)
                && match last {
                    MirOp::StoreIndirect {
                        consumer: DEFAULT_POINTER_PAIR,
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        offset,
                    } => explicit_load(first, *offset),
                    _ => matches!(first, MirOp::Load { .. }) && store_y(last),
                } =>
        {
            Some(vec![index, index + 2])
        }
        [low, cmp, high, ..]
            if explicit_load(low, 0) && explicit_load(high, 1) && comparison(cmp, id, map) =>
        {
            Some(vec![index, index + 2])
        }
        [low, add, store, high, ..]
            if explicit_load(low, 0)
                && explicit_load(high, 1)
                && staged_sum(add, store, lo, id, map) =>
        {
            Some(vec![index, index + 3])
        }
        _ => Some(vec![index]),
    }
}

fn match_at(
    r: &MirRoutine,
    b: &MirBlock,
    at: usize,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
    control: &ObjectAddressControl<'_>,
) -> Option<Edit> {
    let lo = resident_pair(r, map, b.ops.get(at..at + 4)?)?;
    let base = at + 4;
    let offsets = accesses(&b.ops[base..], lo, r.id, map)?;
    if !controlled(b, at, map, &|m| control.compiler_controls_address(r.id, m)) {
        return None;
    }
    let site = |op_index| MirSite::Op {
        block: b.id,
        op_index,
    };
    let last = base + offsets.last()?;
    let consumers = offsets
        .into_iter()
        .map(|n| site(base + n))
        .collect::<Vec<_>>();
    if !c
        .pointer_pair_dead_after(DEFAULT_POINTER_PAIR, c.point(site(last)))
        .is_proven()
    {
        return None;
    }
    for (lane, n) in [(POINTER_SCRATCH_LO, 1), (POINTER_SCRATCH_HI, 3)] {
        if !c.fixed_store_supplies(MirFixedZpSlot(lane), site(at + n), &consumers) {
            return None;
        }
    }
    Some(Edit {
        owner: r.id,
        generation: c.generation(),
        block: b.id,
        at,
        original: b.ops[at..=last].to_vec(),
        home: lo,
        consumers,
    })
}

fn apply_edits(r: &mut MirRoutine, generation: MirRoutineGeneration, edits: &[Edit]) -> Option<()> {
    for e in edits {
        let b = r.blocks.iter().find(|b| b.id == e.block)?;
        if e.owner != r.id
            || e.generation != generation
            || b.ops.get(e.at..e.at + e.original.len())? != e.original
        {
            return None;
        }
    }
    // All reads are still at the original sites. Redirect them before
    // deleting any setup, then splice in descending order in each block.
    for e in edits {
        for &s in &e.consumers {
            let MirSite::Op { block, op_index } = s else {
                return None;
            };
            let b = r.blocks.iter_mut().find(|b| b.id == block)?;
            redirect(b.ops.get_mut(op_index)?, e.home)?;
        }
    }
    for e in edits.iter().rev() {
        let b = r.blocks.iter_mut().find(|b| b.id == e.block)?;
        let range = e.at..e.at + 4;
        shift_fused_compare_producer_after_splice(b.id, &mut b.terminator, &range, 0);
        b.ops.drain(range);
    }
    Some(())
}

pub(in crate::mir6502::materialize::pointer_retention) fn extend(
    program: &mut MirProgram,
    references: &MirProgram,
    map: &MirPhysicalMemory,
    calls: &CallWrites,
    input_local: impl FnOnce() -> bool,
    stats: &mut MirPeepholeStats,
    affected: &mut BTreeSet<RoutineId>,
    trace: &crate::mir6502::trace::Trace,
) -> Option<()> {
    let generation = MirRoutineGeneration::initial();
    let control = std::cell::LazyCell::new(|| ObjectAddressControl::for_home_placement(program));
    let mut batch = vec![];
    for (index, r) in program.routines.iter().enumerate() {
        if r.frame.parameter_homes.is_none() && r.frame.local_homes.is_none() {
            continue;
        }
        let snapshot = std::cell::LazyCell::new(|| PostHomeAnalysisSnapshot::new(r, generation));
        let mut edits = vec![];
        for b in &r.blocks {
            let mut end = 0;
            for (at, w) in b.ops.windows(4).enumerate() {
                if at < end || resident_pair(r, map, w).is_none() {
                    continue;
                }
                let c = PostHomeRewriteContext::new(snapshot.as_ref().ok()?);
                if let Some(e) = match_at(r, b, at, &c, map, &control) {
                    end = at + e.original.len();
                    edits.push(e);
                }
            }
        }
        if !edits.is_empty() {
            batch.push((index, edits));
        }
    }
    if batch.is_empty() || !input_local() {
        return Some(());
    }
    let independent = |p: &MirProgram| {
        use crate::mir6502::late_cleanup::{MaskedReads, scratch_read_aliases};
        let readers = scratch_read_aliases(p, map, trace);
        MaskedReads::new(p, references, map, &readers).pointer_readers_are_local(calls)
    };
    if !independent(program) {
        return Some(());
    }
    drop(control);
    for (index, edits) in batch {
        let r = &mut program.routines[index];
        apply_edits(r, generation, &edits)?;
        affected.insert(r.id);
        for _ in edits {
            stats.record(r.id, "pointer-direct-home");
        }
    }
    // Drop the entire trial on failure. No fact survives the batch, and
    // caller obligations are checked again against the retained readers.
    independent(program).then_some(())
}
