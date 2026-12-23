//! Select alternatives to the same legal column-in-Y candidate.
use super::*;
use crate::mir6502::{ir::MirCarryOut, late_cleanup::MaskedReads, materialize::MirPeepholeStats};
use rotated::masked::Rows;

fn direct_saving(
    f: &Facts,
    l: &RotatedLoop,
    homes: &CounterHomes,
    rows: &Rows,
    reads: &MaskedReads,
) -> Result<(i32, i32), &'static str> {
    if !rows.reorder {
        return Err("table and destination overlap");
    }
    let (mut bytes, mut cycles) = (0, 0);
    for (local, kind) in rows.locals.iter().zip([MirBinaryOp::And, MirBinaryOp::Or]) {
        let addr = homes
            .address(f.r, local, f.map)
            .ok_or("local exposure or placement")?;
        if !reads.only_use(f.r.id, l.body, local, addr, kind) {
            return Err("observable table local");
        }
        // The two absolute table accesses keep their width and index.
        // Remove one direct store and one direct logic operand per local.
        let zp = addr < 256;
        bytes += if zp { 4 } else { 6 };
        cycles += if zp { 6 } else { 8 };
    }
    Ok((bytes, cycles))
}

fn direct(ops: &mut Vec<MirOp>, rows: &Rows) {
    // The verified Y choice starts with LDX and two load/store pairs.
    // Leave the staging store and bitmap access together.
    ops.drain(1..5);
    let at = ops.len() - 5;
    for (i, op) in [MirBinaryOp::And, MirBinaryOp::Or].into_iter().enumerate() {
        ops[at + i] = MirOp::BinaryDirectIndexedByte {
            op,
            source: MirByteIndexedSource::Absolute {
                base: rows.tables[i].clone(),
                index: MirReg::X,
            },
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        };
    }
}

// Charge each changed taken edge for a possible page crossing. The
// destination advance has one carry branch per row, including the last.
fn crossing_budget(rows: i32, width: i32) -> i32 {
    rows * (width - 1) + rows + rows - 1
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Index {
    Memory,
    Row,
    Nest,
}

#[derive(Clone, Copy, Debug, Default)]
struct Saving {
    bytes: i32,
    cycles: i32,
}

fn carry(
    blocks: &mut [MirBlock],
    cfg: &MirCfg,
    l: &RotatedLoop,
    rows: &Rows,
    mode: Index,
    addr: u16,
) -> Option<Saving> {
    let x = MirDef::Reg(MirReg::X);
    let load = |m: &MirMem| MirOp::Load {
        dst: x.clone(),
        src: MirAddr::Direct(m.clone()),
        width: MirWidth::Byte,
    };
    let store = MirOp::Store {
        dst: MirAddr::Direct(rows.index.clone()),
        src: MirValue::Def(x.clone()),
        width: MirWidth::Byte,
    };
    let body = &mut blocks[cfg.block_index(l.body)?].ops;
    if body.first()? != &load(&rows.index) {
        return None;
    }
    body.remove(0);
    let inc = body.len() - 2;
    body[inc] = MirOp::UpdateReg {
        op: MirUpdateOp::Inc,
        reg: MirReg::X,
    };
    let (size, access) = if addr < 256 { (2, 3) } else { (3, 4) };
    let n = i32::from(rows.rows);
    let mut saving = Saving {
        bytes: 2 * size - 1,
        cycles: 2 * access * n * i32::from(l.bound),
    };
    let exit = match mode {
        Index::Memory => return None,
        Index::Row => {
            // LDY #0 immediately after this load replaces N and Z.
            blocks[cfg.block_index(l.preheader)?]
                .ops
                .insert(0, load(&rows.index));
            saving.bytes -= 2 * size;
            saving.cycles -= 2 * access * n;
            l.exit
        }
        Index::Nest => {
            let init = &mut blocks[cfg.block_index(rows.setup)?].ops;
            // The following initial row load defines A and N/Z. The
            // original initial STA moves to the sole exit as STX.
            init.splice(4..6, [load(&rows.start)]);
            rows.exit
        }
    };
    let b = &mut blocks[cfg.block_index(exit)?];
    shift_fused_producer_after_insert(&mut b.terminator, b.id, 0, 1);
    b.ops.insert(0, store);
    Some(saving)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Keep,
    Entry,
    Exit,
}

/// Each removed STY costs three cycles. Both alternatives keep one
/// physical store, including when a later invocation can read the byte.
fn stage(
    blocks: &mut [MirBlock],
    f: &Facts,
    l: &RotatedLoop,
    rows: &Rows,
    site: Stage,
) -> Option<Saving> {
    let scratch = rows.scratch.as_ref()?;
    let body = &mut blocks[f.cfg.block_index(l.body)?].ops;
    let pos = body.len().checked_sub(7)?;
    if !matches!(&body[pos], MirOp::Store {
        dst: MirAddr::Direct(m), src: MirValue::Def(MirDef::Reg(MirReg::Y)), width: MirWidth::Byte,
    } if m == scratch)
    {
        return None;
    }
    let a = MirDef::Reg(MirReg::A);
    let mut ops = vec![
        MirOp::LoadImm {
            dst: a.clone(),
            value: u16::from(l.bound.checked_sub(1)?),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(scratch.clone()),
            src: MirValue::Def(a),
            width: MirWidth::Byte,
        },
    ];
    let mut delta = Saving {
        bytes: -2,
        cycles: 3 * i32::from(l.bound) * i32::from(rows.rows) - 5,
    };
    body.remove(pos);
    let (target, at) = match site {
        Stage::Keep => return None,
        Stage::Entry => {
            // The final two ops initialize the row. The load overwrites
            // A/N/Z whether the index was initialized in memory or X.
            let i = f.cfg.block_index(rows.setup)?;
            let previous = f.r.blocks[i].ops.len().checked_sub(3)?;
            if !load_result_flags_are_dead(&f.live, rows.setup, previous)
                || !f
                    .live
                    .register_dead_after(
                        MirReg::A,
                        MirSite::Op {
                            block: rows.setup,
                            op_index: previous,
                        },
                    )
                    .ok()?
            {
                return None;
            }
            (i, blocks[i].ops.len().checked_sub(2)?)
        }
        Stage::Exit => {
            // Recreate A and all comparison flags from the unchanged row
            // byte. The optional index writeback does not affect them.
            let zp = f.map.address(f.r.id, &rows.row)? < 256;
            delta.bytes -= if zp { 4 } else { 5 };
            delta.cycles -= if zp { 5 } else { 6 };
            ops.extend_from_slice(&f.r.blocks[f.cfg.block_index(rows.row_test)?].ops);
            (f.cfg.block_index(rows.exit)?, 0)
        }
    };
    let b = &mut blocks[target];
    shift_fused_producer_after_insert(&mut b.terminator, b.id, at, ops.len());
    b.ops.splice(at..at, ops);
    Some(delta)
}

struct Variant {
    choice: Choice,
    direct: bool,
    index: Index,
    stage: Stage,
}

pub(super) fn choose(
    f: &Facts,
    l: &RotatedLoop,
    homes: &CounterHomes,
    addr: u16,
    rows: Rows,
    y: &Choice,
    reads: &MaskedReads,
    x_dead: bool,
    stats: &mut MirPeepholeStats,
) -> Option<Choice> {
    let id = f.r.id;
    let operands = direct_saving(f, l, homes, &rows, reads);
    if let Err(reason) = operands {
        stats.record_site(id, "masked-direct-declined", reason);
    }
    let n = i32::from(rows.rows);
    let w = i32::from(l.bound);
    let body = f.cfg.block_index(l.body)?;
    let index = homes.address(f.r, &rows.index, f.map);
    let can_carry = index.is_some()
        && (rows.row_clobber
            || (x_dead && machine_register_dead_on_entry(&f.live, rows.exit, MirReg::X)));
    if !can_carry {
        stats.record_site(
            id,
            "masked-index-declined",
            if index.is_none() {
                "index ownership"
            } else {
                "observable exit X"
            },
        );
    }
    let movable = rows
        .scratch
        .as_ref()
        .is_some_and(|m| reads.can_move_scratch(id, m));
    if rows.scratch.is_some() && !movable {
        stats.record_site(id, "masked-scratch-declined", "observable scratch lane");
    }
    let layout = estimated_layout_control_bytes(&y.blocks);
    let mut best: Option<Variant> = None;
    for fused in [false, true] {
        let saving = if fused {
            let Ok((bytes, per_byte)) = operands else {
                continue;
            };
            Saving {
                bytes,
                cycles: n * w * per_byte,
            }
        } else {
            Saving::default()
        };
        for mode in [Index::Memory, Index::Row, Index::Nest] {
            if mode == Index::Memory && !fused
                || mode != Index::Memory && !can_carry
                || mode == Index::Nest && rows.row_clobber
            {
                continue;
            }
            let mut blocks = y.blocks.clone();
            let ops = &mut blocks[body].ops;
            if fused {
                direct(ops, &rows);
            }
            if ops[..ops.len() - 1]
                .iter()
                .any(|op| !supported(op) || !rotated::disjoint(op, id, addr, f.map))
            {
                continue;
            }
            let mut delta = saving;
            if mode != Index::Memory {
                let Some(s) = carry(&mut blocks, &f.cfg, l, &rows, mode, index?) else {
                    continue;
                };
                delta.cycles += s.cycles;
                delta.bytes += s.bytes;
            }
            delta.cycles -= crossing_budget(n, w);
            let mut selected = Stage::Keep;
            if movable && delta.bytes >= 2 {
                // In cost order. The exit form can still fit if entry
                // insertion would lengthen another branch.
                for site in [Stage::Entry, Stage::Exit] {
                    let mut trial = blocks.clone();
                    let Some(extra) = stage(&mut trial, f, l, &rows, site) else {
                        continue;
                    };
                    if extra.cycles > 0
                        && delta.bytes + extra.bytes >= 0
                        && estimated_layout_control_bytes(&trial) <= layout
                    {
                        delta.bytes += extra.bytes;
                        delta.cycles += extra.cycles;
                        blocks = trial;
                        selected = site;
                        break;
                    }
                }
            }
            if delta.bytes < 0
                || delta.cycles <= 0
                || estimated_layout_control_bytes(&blocks) > layout
            {
                stats.record_site(
                    id,
                    "masked-cost-declined",
                    format!("direct={fused} X={mode:?}"),
                );
                continue;
            }
            let bytes = y.bytes.checked_sub(delta.bytes as usize)?;
            let cycles_saved = y.cycles_saved * n + delta.cycles;
            if best.as_ref().is_none_or(|v| {
                cycles_saved > v.choice.cycles_saved
                    || (cycles_saved == v.choice.cycles_saved && bytes < v.choice.bytes)
            }) {
                best = Some(Variant {
                    choice: Choice {
                        reg: MirReg::Y,
                        bytes,
                        cycles_saved,
                        blocks,
                    },
                    direct: fused,
                    index: mode,
                    stage: selected,
                });
            }
        }
    }
    let v = best?;
    if v.direct {
        stats.record(id, "masked-direct");
    }
    if v.index != Index::Memory {
        stats.record(
            id,
            if v.index == Index::Nest {
                "masked-index-nest"
            } else {
                "masked-index-row"
            },
        );
    }
    match v.stage {
        Stage::Entry => stats.record(id, "masked-scratch-entry"),
        Stage::Exit => stats.record(id, "masked-scratch-exit"),
        Stage::Keep => {}
    }
    stats.record_site(
        id,
        "masked-update",
        format!(
            "direct={} X={:?} row {:?} bound {} staging {:?} saving {} bytes and {} cycles vs Y",
            v.direct,
            v.index,
            rows.row,
            rows.bound,
            v.stage,
            y.bytes - v.choice.bytes,
            v.choice.cycles_saved - y.cycles_saved * n
        ),
    );
    Some(v.choice)
}
