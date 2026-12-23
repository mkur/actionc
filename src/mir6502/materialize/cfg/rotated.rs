//! Register selection on the rotated loops left by the core. Work on
//! the pointer selector's proposed body, keeping its layout and replay.
use super::*;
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

fn candidate(f: &Facts, l: &RotatedLoop, addr: u16, reg: MirReg) -> Option<Choice> {
    if !machine_register_dead_on_entry(&f.live, l.body, reg)
        || !machine_register_dead_on_entry(&f.live, l.exit, reg)
        || !machine_accumulator_dead_on_entry(&f.live, l.exit)
        || !machine_compare_flags_dead_on_entry(&f.live, l.body)
    {
        return None;
    }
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
    let saving = match reg {
        MirReg::Y => indexed_y(f, l, body)?,
        MirReg::X if l.arms.is_some() => table_x(f, l, body, addr)?,
        MirReg::X => address_x(f, l, body, addr)?,
        MirReg::A => return None,
    };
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
    // INC + LDA -> INY. Compare and exit costs cancel. The backedge
    // only shrinks, but every taken branch could now cross a page.
    let trips = i32::from(l.bound - l.initial);
    // Also charge the taken arm for a new page crossing on every trip.
    let cycles = trips * (saving + if addr < 256 { 6 } else { 8 } - i32::from(l.arms.is_some()))
        - (trips - 1);
    let bytes = estimated_routine_layout_bytes(&blocks);
    (cycles > 0 && bytes < estimated_routine_layout_bytes(&f.r.blocks)).then_some(Choice {
        reg,
        bytes,
        cycles_saved: cycles,
        blocks,
    })
}

pub(in crate::mir6502::materialize) fn select(
    r: &mut MirRoutine,
    homes: &CounterHomes,
    map: &MirPhysicalMemory,
    stats: &mut crate::mir6502::materialize::MirPeepholeStats,
) -> usize {
    let mut applied = 0;
    while possible(r) {
        let Ok(cfg) = MirCfg::from_routine(r) else {
            break;
        };
        let facts = Facts {
            live: MirMachineLiveness::analyze(r, &cfg),
            values: MirMachineValueAvailability::analyze(r, &cfg),
            cfg,
            r,
            map,
        };
        let Some(choice) = r.blocks.iter().find_map(|test| {
            let l = rotated::recognize(r, &facts.cfg, test)?;
            let addr = homes.address(r, &l.induction, map)?;
            [MirReg::Y, MirReg::X]
                .into_iter()
                .filter_map(|reg| candidate(&facts, &l, addr, reg))
                .min_by_key(|c| (c.bytes, -c.cycles_saved))
        }) else {
            break;
        };
        stats.record(
            r.id,
            if choice.reg == MirReg::Y {
                "rotated-counter-y"
            } else {
                "rotated-counter-x"
            },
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
    use crate::mir6502::{ir::*, standalone::*};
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
    let mut escaped = BTreeSet::new();
    for item in program.machine_blocks.iter().flat_map(|m| &m.items) {
        if let MirMachineItem::Relocation {
            target: MirInlineAsmTarget::Routine(id),
            ..
        } = item
        {
            escaped.insert(*id);
        }
    }
    for h in &program.runtime_helpers {
        if let MirRuntimeHelperTarget::Routine(id) = h.target {
            escaped.insert(id);
        }
    }
    for data in &program.statics {
        visit_data_image_routines(&data.image, &mut escaped);
    }
    for g in &program.globals {
        if let Some(init) = &g.init {
            visit_global_init_routines(init, &mut escaped);
        }
    }
    for r in &program.routines {
        for slot in r.frame.params.iter().chain(&r.frame.locals) {
            if let Some(init) = &slot.init {
                visit_storage_init_routines(init, &mut escaped);
            }
        }
        let live = std::cell::LazyCell::new(|| {
            MirCfg::from_routine(r)
                .ok()
                .map(|cfg| MirMachineLiveness::analyze_with_known_callees(r, &cfg, old))
        });
        for b in &r.blocks {
            visit_terminator_routines(&b.terminator, &mut escaped);
            for (op_index, op) in b.ops.iter().enumerate() {
                visit_op_routines(op, &mut escaped);
                if let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = op
                    && lost.contains(id)
                    && !live.as_ref().is_some_and(|l| {
                        l.register_dead_after(
                            MirReg::X,
                            MirSite::Op {
                                block: b.id,
                                op_index,
                            },
                        ) == Ok(true)
                    })
                {
                    return false;
                }
            }
        }
    }
    escaped.is_disjoint(&lost)
}
