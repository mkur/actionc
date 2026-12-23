//! Register selection on the rotated loops left by the core. Work on
//! the pointer selector's proposed body, keeping its layout and replay.
use super::*;
mod masked;
use crate::mir6502::{
    analysis::{
        counted_loops::rotated::{self, CounterHomes, RotatedLoop},
        record_bases::MirPhysicalMemory,
    },
    ir::MirBinaryOp,
};

pub(in crate::mir6502::materialize) fn possible(r: &MirRoutine) -> bool {
    r.direct_result_abi == Some(crate::mir6502::ir::MirDirectResultAbi::Void)
        && r.blocks.iter().any(|b| {
            matches!(
                b.ops.last(),
                Some(MirOp::UpdateMem {
                    op: MirUpdateOp::Inc,
                    mem: MirMem::Param { .. } | MirMem::Local { .. },
                    width: MirWidth::Byte
                })
            ) && b.ops.iter().any(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::FixedIndirectIndexedY { .. },
                        ..
                    }
                )
            })
        })
}

struct Facts<'a> {
    native_copy: bool,
    r: &'a MirRoutine,
    cfg: MirCfg,
    live: MirMachineLiveness,
    values: MirMachineValueAvailability,
    map: &'a MirPhysicalMemory,
}

/// Entry and backedge both carry A = column. Replace all uses before
/// the first load. The scratch write stays exactly where it was.
fn indexed_y(f: &Facts, l: &RotatedLoop, b: &mut MirBlock) -> Option<i32> {
    let a = MirDef::Reg(MirReg::A);
    let y = MirDef::Reg(MirReg::Y);
    // The resident byte copy has no staging store. Its LDA overwrites A
    // and N/Z. The two indirect operands still fetch both bases each time.
    if f.native_copy
        && let [
            MirOp::Move {
                dst,
                src: MirValue::Def(index),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: load,
                src: MirAddr::FixedIndirectIndexedY { .. },
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY { .. },
                src: MirValue::Def(payload),
                width: MirWidth::Byte,
            },
            MirOp::UpdateMem {
                op: MirUpdateOp::Inc,
                ..
            },
        ] = b.ops.as_slice()
    {
        let start = MirSite::Op {
            block: l.body,
            op_index: 0,
        };
        if *dst != y
            || *index != a
            || *load != a
            || *payload != a
            || f.values.accumulator_at(start).ok()??
                != MirMachineValue::DirectMem(l.induction.clone())
            || !load_result_flags_are_dead(&f.live, b.id, 0)
        {
            return None;
        }
        b.ops.remove(0);
        return Some(2);
    }
    let [
        MirOp::Store {
            dst: MirAddr::Direct(tmp @ MirMem::ZeroPage(_)),
            src: MirValue::Def(src),
            width: MirWidth::Byte,
        },
        MirOp::Move {
            dst,
            src: MirValue::Def(index),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY { .. },
            dst: load,
            width: MirWidth::Byte,
        },
        ..,
    ] = b.ops.as_slice()
    else {
        return None;
    };
    if *src != a
        || *index != a
        || *dst != y
        || *load != a
        || f.values
            .accumulator_at(MirSite::Op {
                block: l.body,
                op_index: 0,
            })
            .ok()??
            != MirMachineValue::DirectMem(l.induction.clone())
        || !load_result_flags_are_dead(&f.live, b.id, 1)
    {
        return None;
    }
    b.ops[0] = MirOp::Store {
        dst: MirAddr::Direct(tmp.clone()),
        src: MirValue::Def(y),
        width: MirWidth::Byte,
    };
    b.ops.remove(1);
    Some(2)
}

/// Y is busy with the indirect operands. Both full address calculations
/// still consume A, first on entry and then from a reload in the body.
fn address_x(f: &Facts, l: &RotatedLoop, b: &mut MirBlock, addr: u16) -> Option<i32> {
    let uses_a = |op: &MirOp| {
        matches!(
            op,
            MirOp::MaterializeIndexedAddress {
                index: MirValue::Def(MirDef::Reg(MirReg::A)),
                scale: 1,
                base: MirValue::Word { .. },
                ..
            }
        )
    };
    let [
        first,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(column),
            width: MirWidth::Byte,
        },
        second,
        MirOp::LoadIndirect { .. },
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { .. },
            ..
        },
        _,
    ] = b.ops.as_slice()
    else {
        return None;
    };
    if !uses_a(first)
        || !uses_a(second)
        || column != &l.induction
        || f.values
            .accumulator_at(MirSite::Op {
                block: l.body,
                op_index: 0,
            })
            .ok()??
            != MirMachineValue::DirectMem(l.induction.clone())
    {
        return None;
    }
    let transfer = MirOp::Move {
        dst: MirDef::Reg(MirReg::A),
        src: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
    };
    b.ops[1] = transfer.clone();
    b.ops.insert(0, transfer);
    // Two TXAs replace a single column reload. The two additions and
    // scratch writes are identical so even page-crossing costs cancel.
    Some(if addr < 256 { -1 } else { 0 })
}

/// Y holds the index for a single absolute load. All paths must
/// redefine it before any further use, including after the join.
fn table_x(f: &Facts, l: &RotatedLoop, b: &mut MirBlock, addr: u16) -> Option<i32> {
    let [
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(index),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::AbsoluteIndexedY { .. },
            width: MirWidth::Byte,
        },
        ..,
    ] = b.ops.as_slice()
    else {
        return None;
    };
    if *index != l.induction
        || !load_result_flags_are_dead(&f.live, b.id, 0)
        || !f
            .live
            .register_dead_after(
                MirReg::Y,
                MirSite::Op {
                    block: b.id,
                    op_index: 1,
                },
            )
            .ok()?
    {
        return None;
    }
    let mapping: Vec<_> = (0..b.ops.len()).map(|i| i.checked_sub(1)).collect();
    if !remap_fused_producer(&mut b.terminator, b.id, &mapping) {
        return None;
    }
    b.ops.remove(0);
    replace_y_index_with_x(&mut b.ops[0]);
    Some(if addr < 256 { 3 } else { 4 })
}

/// The leading table reads share one index. Give that value to X for
/// exactly the prefix ending at the column setup. Y then stays available
/// for the indirect operand, even when its staging store must survive.
fn column_y(f: &Facts, l: &RotatedLoop, b: &mut MirBlock, addr: u16) -> Option<i32> {
    let a = MirDef::Reg(MirReg::A);
    let y = MirDef::Reg(MirReg::Y);
    let MirOp::Load {
        dst,
        src: MirAddr::Direct(_),
        width: MirWidth::Byte,
    } = b.ops.first()?
    else {
        return None;
    };
    if *dst != y || l.arms.is_some() || !machine_register_dead_on_entry(&f.live, b.id, MirReg::X) {
        return None;
    }
    let mut i = 1;
    while let [
        MirOp::Load {
            dst,
            src: MirAddr::AbsoluteIndexedY { .. },
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(_),
            src: MirValue::Def(src),
            width: MirWidth::Byte,
        },
        ..,
    ] = &b.ops[i..]
    {
        if *dst != a || *src != a {
            return None;
        }
        i += 2;
    }
    if i == 1 {
        return None;
    }
    let (end, scratch) = match &b.ops[i..] {
        [
            MirOp::Load {
                dst,
                src: MirAddr::Direct(index),
                width: MirWidth::Byte,
            },
            ..,
        ] if *dst == y && *index == l.induction => (i + 1, None),
        [
            MirOp::Load {
                dst,
                src: MirAddr::Direct(index),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: tmp @ MirAddr::Direct(MirMem::ZeroPage(_)),
                src: MirValue::Def(src),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: to,
                src: MirValue::Def(from),
                width: MirWidth::Byte,
            },
            ..,
        ] if *dst == a && *index == l.induction && *src == a && *from == a && *to == y => (
            i + 3,
            Some(MirOp::Store {
                dst: tmp.clone(),
                src: MirValue::Def(y),
                width: MirWidth::Byte,
            }),
        ),
        _ => return None,
    };
    if !matches!(
        b.ops.get(end),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::FixedIndirectIndexedY { .. },
            width: MirWidth::Byte
        })
    ) || !load_result_flags_are_dead(&f.live, b.id, end - 1)
        || !f
            .live
            .register_dead_after(
                MirReg::X,
                MirSite::Op {
                    block: b.id,
                    op_index: end - 1,
                },
            )
            .ok()?
    {
        return None;
    }
    let MirOp::Load { dst, .. } = &mut b.ops[0] else {
        return None;
    };
    *dst = MirDef::Reg(MirReg::X);
    for pair in b.ops[1..i].chunks_exact_mut(2) {
        replace_y_index_with_x(&mut pair[0]);
    }
    let saving = if addr < 256 { 3 } else { 4 } + if scratch.is_some() { 2 } else { 0 };
    b.ops.splice(i..end, scratch);
    Some(saving)
}

fn supported(op: &MirOp) -> bool {
    matches!(
        op,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A | MirReg::Y),
            width: MirWidth::Byte,
            ..
        } | MirOp::Compare {
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(_),
            width: MirWidth::Byte,
            signed: false,
            ..
        } | MirOp::StoreIndirect {
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        } | MirOp::AddByteToWordMem {
            value: MirValue::ConstU8(_),
            ..
        } | MirOp::Binary {
            op: MirBinaryOp::Rsh,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(1..=7),
            width: MirWidth::Byte,
            ..
        } | MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(_),
            width: MirWidth::Byte
        } | MirOp::UpdateMem {
            op: MirUpdateOp::Inc,
            mem: MirMem::Local { .. } | MirMem::Param { .. },
            width: MirWidth::Byte
        } | MirOp::MaterializeIndexedAddress { scale: 1, .. }
            | MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte
            }
            | MirOp::LoadIndirect {
                dst: MirDef::Reg(MirReg::A),
                ..
            }
            | MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::FixedIndirectIndexedY { .. }
                    | MirAddr::Direct(_)
                    | MirAddr::AbsoluteIndexedX { .. },
                width: MirWidth::Byte
            }
            | MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY { .. } | MirAddr::Direct(_),
                src: MirValue::Def(MirDef::Reg(MirReg::A | MirReg::Y)),
                width: MirWidth::Byte
            }
            | MirOp::BinaryDirectIndexedByte {
                source: MirByteIndexedSource::Absolute { index: MirReg::X, .. },
                op: MirBinaryOp::And | MirBinaryOp::Or,
                carry_in: None,
                carry_out: crate::mir6502::ir::MirCarryOut::Ignore,
            }
            | MirOp::BinaryDirectIndexedByte {
                source: MirByteIndexedSource::FixedIndirectY { .. },
                op: MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor,
                ..
            }
            | MirOp::Binary {
                op: MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor,
                width: MirWidth::Byte,
                ..
            }
    )
}

struct Choice {
    reg: MirReg,
    bytes: usize,
    cycles_saved: i32,
    blocks: Vec<MirBlock>,
}

fn candidate(
    f: &Facts,
    l: &RotatedLoop,
    addr: u16,
    reg: MirReg,
    reason: &mut &'static str,
) -> Option<Choice> {
    // All supported Y substitutions require a straight-line body. Only
    // consider X for a table-led diamond or two full address additions.
    let entry = &f.r.blocks[f.cfg.block_index(l.body)?];
    let full = matches!(
        entry.ops.first(),
        Some(MirOp::MaterializeIndexedAddress { .. })
    );
    if (l.arms.is_some() || full) != (reg == MirReg::X) {
        return None;
    }
    *reason = "register or flag live on an edge";
    if !machine_register_dead_on_entry(&f.live, l.body, reg)
        || !machine_register_dead_on_entry(&f.live, l.exit, reg)
        || !machine_accumulator_dead_on_entry(&f.live, l.exit)
        || !machine_compare_flags_dead_on_entry(&f.live, l.body)
    {
        return None;
    }
    *reason = "initial value unavailable";
    let mut blocks = f.r.blocks.clone();
    let pre = &mut blocks[f.cfg.block_index(l.preheader)?];
    // Load-immediate and store become one index load. One exit store
    // pays exactly the cost of the removed initial store.
    if !matches!(
        pre.ops.last()?,
        MirOp::Store {
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        }
    ) || !replace_induction_initialization(pre, &l.induction, reg, l.initial)
    {
        return None;
    }
    let body = &mut blocks[f.cfg.block_index(l.body)?];
    *reason = "index, accumulator or flag use";
    let saving = match reg {
        MirReg::Y => indexed_y(f, l, body).or_else(|| column_y(f, l, body, addr))?,
        MirReg::X if l.arms.is_some() => table_x(f, l, body, addr)?,
        MirReg::X => address_x(f, l, body, addr)?,
        MirReg::A => return None,
    };
    *reason = "body clobber or physical alias";
    let prefix = l.arms.into_iter().flat_map(|[a, b]| [l.body, a, b]);
    for id in prefix.chain([l.latch]) {
        let block = &blocks[f.cfg.block_index(id)?];
        let end = block.ops.len() - usize::from(id == l.latch);
        if terminator_conflicts_with_carrier(&block.terminator, reg) {
            return None;
        }
        for op in &block.ops[..end] {
            if !supported(op)
                || !rotated::disjoint(op, f.r.id, addr, f.map)
                || register_written_or_clobbered(&classify_op(op).machine, reg)
            {
                return None;
            }
        }
    }
    *blocks[f.cfg.block_index(l.latch)?].ops.last_mut()? = MirOp::UpdateReg {
        op: MirUpdateOp::Inc,
        reg,
    };
    let test = &mut blocks[f.cfg.block_index(l.test)?];
    if !replace_induction_header(test, &l.induction, reg) {
        return None;
    }
    let exit = &mut blocks[f.cfg.block_index(l.exit)?];
    shift_fused_producer_after_insert(&mut exit.terminator, exit.id, 0, 1);
    exit.ops.insert(
        0,
        MirOp::Store {
            dst: MirAddr::Direct(l.induction.clone()),
            src: MirValue::Def(MirDef::Reg(reg)),
            width: MirWidth::Byte,
        },
    );
    *reason = "layout or cycle cost";
    // The setup store moves to the exit. Normalize the size delta for
    // every remaining change to the placed byte. The generic estimator
    // counts direct locals and parameters as absolute. The latch and
    // test lose a byte each in ZP, and some bodies also reload the byte.
    let reload = matches!(entry.ops.first(), Some(MirOp::Load { .. })) || full;
    let correction = if addr < 256 {
        2 + usize::from(reload)
    } else {
        0
    };
    let bytes = estimated_routine_layout_bytes(&blocks) + correction;
    let cycles = cycle_saving(l.bound - l.initial, addr, saving, l.arms.is_some());
    (cycles > 0
        && bytes < estimated_routine_layout_bytes(&f.r.blocks)
        && estimated_layout_control_bytes(&blocks) <= estimated_layout_control_bytes(&f.r.blocks))
    .then_some(Choice {
        reg,
        bytes,
        cycles_saved: cycles,
        blocks,
    })
}

// INC + LDA becomes INX or INY. Compare and exit costs cancel. Charge
// a possible page crossing for every taken backedge and each diamond.
// The pointer increment may also contain a carry branch at the join.
fn cycle_saving(trips: u8, addr: u16, body: i32, diamond: bool) -> i32 {
    let n = i32::from(trips);
    let latch = if addr < 256 { 6 } else { 8 };
    n * (body + latch - 2 * i32::from(diamond)) - (n - 1)
}

#[cfg(test)]
pub(in crate::mir6502::materialize) fn select(
    r: &mut MirRoutine,
    homes: &CounterHomes,
    map: &MirPhysicalMemory,
    stats: &mut crate::mir6502::materialize::MirPeepholeStats,
) -> usize {
    select_with_reads(r, homes, map, stats, false, &|| None, &|_| false)
}

pub(in crate::mir6502::materialize) fn select_with_reads<'a>(
    r: &mut MirRoutine,
    homes: &CounterHomes,
    map: &MirPhysicalMemory,
    stats: &mut crate::mir6502::materialize::MirPeepholeStats,
    native_copy: bool,
    reads: &dyn Fn() -> Option<&'a crate::mir6502::late_cleanup::MaskedReads<'a>>,
    x_dead: &dyn Fn(crate::mir6502::ir::RoutineId) -> bool,
) -> usize {
    let mut applied = 0;
    while possible(r) {
        let Ok(cfg) = MirCfg::from_routine(r) else {
            break;
        };
        let facts = Facts {
            native_copy,
            live: MirMachineLiveness::analyze(r, &cfg),
            values: MirMachineValueAvailability::analyze(r, &cfg),
            cfg,
            r,
            map,
        };
        // Defer rejection reports until nothing changes. An earlier
        // rewrite invalidates both the machine facts and their diagnostics.
        let mut rejected = Vec::new();
        let choice = r.blocks.iter().find_map(|test| {
            let l = rotated::recognize(r, &facts.cfg, test)?;
            let Some(addr) = homes.address(r, &l.induction, map) else {
                rejected.push((l.test, "counter ownership or placement"));
                return None;
            };
            let mut reason = "register or flag live on an edge";
            let winner = [MirReg::Y, MirReg::X]
                .into_iter()
                .filter_map(|reg| candidate(&facts, &l, addr, reg, &mut reason))
                .min_by_key(|c| (c.bytes, -c.cycles_saved));
            if winner.is_none() {
                rejected.push((l.test, reason));
            }
            if let Some(y) = &winner
                && y.reg == MirReg::Y
                && let Some(rows) = rotated::masked::analyze(r, &facts.cfg, &l, homes, map)
                && let Some(reads) = reads()
                && let Some(choice) = masked::choose(
                    &facts, &l, homes, addr, rows, y, reads, x_dead(r.id), stats,
                )
            {
                return Some((l.test, choice));
            }
            winner.map(|c| (l.test, c))
        });
        let Some((test, choice)) = choice else {
            for (id, reason) in rejected {
                stats.record_site(
                    r.id,
                    "rotated-counter-declined",
                    format!("test b{}: {reason}", id.0),
                );
            }
            break;
        };
        let rule = if choice.reg == MirReg::Y {
            "rotated-counter-y"
        } else {
            "rotated-counter-x"
        };
        stats.record(r.id, rule);
        stats.record_site(
            r.id,
            rule,
            format!(
                "test b{}: estimated saving {} loop cycles",
                test.0, choice.cycles_saved
            ),
        );
        r.blocks = choice.blocks;
        applied += 1;
    }
    applied
}

/// Late X selection can invalidate a caller's saved-register assumption.
/// Check every affected summary (including forwarding callers) against
/// the actual remaining uses. A routine addressed as data has no such proof.
pub(in crate::mir6502::materialize) fn exits_preserved(
    program: &crate::mir6502::MirProgram,
    old: &crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries,
    new: &crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries,
) -> bool {
    use crate::mir6502::ir::*;
    let mut lost = BTreeSet::new();
    for r in &program.routines {
        let Some(a) = old.get(r.id) else { continue };
        let Some(b) = new.get(r.id) else { return false };
        if a.zn().is_some() && a.zn() != b.zn()
            || a.preserves_register(MirReg::Y) && !b.preserves_register(MirReg::Y)
        {
            return false;
        }
        if a.preserves_register(MirReg::X) && !b.preserves_register(MirReg::X) {
            if !matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry) {
                return false;
            }
            lost.insert(r.id);
        }
    }
    if lost.is_empty() {
        return true;
    }
    observed_x(program, old, Some(&lost)).is_disjoint(&lost)
}

/// With a set of lost preservation summaries we only need the matching
/// call sites. With an exact change to X, a caller can forward a changed
/// value even when both summaries call X clobbered. Propagate observations
/// through every call which can reach a return without defining X.
pub(in crate::mir6502::materialize) fn observed_x(
    program: &crate::mir6502::MirProgram,
    old: &crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries,
    lost: Option<&BTreeSet<crate::mir6502::ir::RoutineId>>,
) -> BTreeSet<crate::mir6502::ir::RoutineId> {
    use crate::mir6502::ir::*;
    let mut forwards: BTreeMap<RoutineId, Vec<RoutineId>> = BTreeMap::new();
    let mut escaped = crate::mir6502::materialize::escaped_routines(program);
    for r in &program.routines {
        if lost.is_none()
            && (!matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry)
                || r.direct_result_abi != Some(MirDirectResultAbi::Void))
        {
            escaped.insert(r.id);
        }
        let cfg = std::cell::LazyCell::new(|| MirCfg::from_routine(r).ok());
        let analyze = |x| {
            cfg.as_ref().map(|cfg| {
                MirMachineLiveness::analyze_with_return_registers_and_known_callees(
                    r,
                    cfg,
                    MirRegisterSet {
                        x,
                        ..Default::default()
                    },
                    old,
                )
            })
        };
        let live = std::cell::LazyCell::new(|| analyze(false));
        let with_return = std::cell::LazyCell::new(|| analyze(true));
        for b in &r.blocks {
            for (op_index, op) in b.ops.iter().enumerate() {
                if let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = op
                    && lost.is_none_or(|ids| ids.contains(id))
                {
                    let site = MirSite::Op {
                        block: b.id,
                        op_index,
                    };
                    let dead =
                        |l: &MirMachineLiveness| l.register_dead_after(MirReg::X, site) == Ok(true);
                    if !live.as_ref().is_some_and(dead) {
                        escaped.insert(*id);
                    } else if lost.is_none() && !with_return.as_ref().is_some_and(dead) {
                        forwards.entry(r.id).or_default().push(*id);
                    }
                }
            }
        }
    }
    let mut work: Vec<_> = escaped.iter().copied().collect();
    while let Some(caller) = work.pop() {
        for &callee in forwards.get(&caller).into_iter().flatten() {
            if escaped.insert(callee) {
                work.push(callee);
            }
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    #[test]
    fn rotated_counter_cost_charges_taken_edges_and_rejects_losing_short_loop() {
        use super::cycle_saving;
        // An expensive setup cannot pay for itself on a single trip.
        assert!(cycle_saving(1, 0xa0, -7, false) < 0);
        assert_eq!(cycle_saving(1, 0x3000, -7, false), 1);
        // All 159 taken backedges, the conditional and a carry branch
        // at the join can cross a page in the new layout.
        assert_eq!(cycle_saving(160, 0xa0, 3, true), 160 * (3 + 6 - 2) - 159);
    }
}
