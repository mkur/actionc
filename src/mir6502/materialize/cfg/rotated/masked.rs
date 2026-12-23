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

pub(super) fn choose(
    f: &Facts,
    l: &RotatedLoop,
    homes: &CounterHomes,
    addr: u16,
    rows: Rows,
    y: &Choice,
    reads: &MaskedReads,
    stats: &mut MirPeepholeStats,
) -> Option<Choice> {
    let id = f.r.id;
    let (bytes, per_byte) = match direct_saving(f, l, homes, &rows, reads) {
        Ok(x) => x,
        Err(reason) => {
            stats.record_site(id, "masked-direct-declined", reason.to_string());
            return None;
        }
    };
    let n = i32::from(rows.rows);
    let w = i32::from(l.bound);
    let mut blocks = y.blocks.clone();
    let b = &mut blocks[f.cfg.block_index(l.body)?];
    direct(&mut b.ops, &rows);
    if b.ops[..b.ops.len()-1]
        .iter()
        .any(|op| !supported(op) || !rotated::disjoint(op, id, addr, f.map))
    {
        return None;
    }
    let saved = per_byte * n * w - crossing_budget(n, w);
    if saved <= 0
        || estimated_layout_control_bytes(&blocks) > estimated_layout_control_bytes(&y.blocks)
    {
        return None;
    }
    stats.record(id, "masked-direct");
    stats.record_site(
        id,
        "masked-direct",
        format!(
            "setup {:?} exit {:?} row {:?} bound {} index {:?} from {:?} staging {:?}",
            rows.setup, rows.exit, rows.row, rows.bound, rows.index, rows.start, rows.scratch
        ),
    );
    Some(Choice {
        reg: MirReg::Y,
        bytes: y.bytes.checked_sub(bytes as usize)?,
        cycles_saved: y.cycles_saved * n + saved,
        blocks,
    })
}
