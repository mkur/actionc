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
    r.blocks.iter().any(|b| {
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

fn supported(op: &MirOp) -> bool {
    matches!(
        op,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::FixedIndirectIndexedY { .. } | MirAddr::Direct(_),
            width: MirWidth::Byte
        } | MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { .. } | MirAddr::Direct(_),
            src: MirValue::Def(MirDef::Reg(MirReg::A | MirReg::Y)),
            width: MirWidth::Byte
        } | MirOp::BinaryDirectIndexedByte {
            source: MirByteIndexedSource::FixedIndirectY { .. },
            op: MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor,
            ..
        } | MirOp::Binary {
            op: MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor,
            width: MirWidth::Byte,
            ..
        }
    )
}

fn candidate(f: &Facts, l: &RotatedLoop, addr: u16, reg: MirReg) -> Option<Vec<MirBlock>> {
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
    let saving = indexed_y(f, l, body)?;
    for op in &body.ops[..body.ops.len() - 1] {
        if !supported(op)
            || !rotated::disjoint(op, f.r.id, addr, f.map)
            || register_written_or_clobbered(&classify_op(op).machine, reg)
        {
            return None;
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
    let cycles = trips * (saving + if addr < 256 { 6 } else { 8 }) - (trips - 1);
    (cycles > 0
        && estimated_routine_layout_bytes(&blocks) < estimated_routine_layout_bytes(&f.r.blocks))
    .then_some(blocks)
}

pub(in crate::mir6502::materialize) fn select(
    r: &mut MirRoutine,
    homes: &CounterHomes,
    map: &MirPhysicalMemory,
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
        let Some(blocks) = r.blocks.iter().find_map(|test| {
            let l = rotated::recognize(r, &facts.cfg, test)?;
            let addr = homes.address(r, &l.induction, map)?;
            candidate(&facts, &l, addr, MirReg::Y)
        }) else {
            break;
        };
        r.blocks = blocks;
        applied += 1;
    }
    applied
}
