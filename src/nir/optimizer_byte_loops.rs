//! Fold a byte step guard only from the value reaching the guard itself.
//! A bounded limit says nothing about a counter changed by the body.
use super::*;
use crate::nir::{NirIntegerType, NirStorageId, analysis::ranges::loop_ranges, direct_storage_id};

struct Guard {
    block: usize,
    counter: NirStorageId,
    ascending: bool,
    threshold: u32,
}

fn temp(value: &NirValue) -> Option<TempId> {
    match value {
        NirValue::Temp { id, .. } => Some(*id),
        _ => None,
    }
}

fn guard(r: &NirRoutine, block: usize) -> Option<Guard> {
    let b = &r.blocks[block];
    let NirTerminator::Branch {
        condition,
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    let [
        ..,
        NirOp::Load {
            dest: loaded,
            place,
            ..
        },
        NirOp::Compare {
            dest,
            op,
            left,
            right,
            operand_ty,
            ..
        },
    ] = b.ops.as_slice()
    else {
        return None;
    };
    if operand_ty.kind.integer()? != NirIntegerType::U8
        || temp(condition)? != *dest
        || temp(left)? != *loaded
    {
        return None;
    }
    let counter = direct_storage_id(place)?;
    let (threshold, NirIntegerType::U8) = right.as_integer_const()? else {
        return None;
    };
    let (test, step) = match op {
        NirCompareOp::Gt if threshold < 255 => (NirCompareOp::Le, 255 - threshold),
        // A negative step is normalized to an addition in the counter type.
        NirCompareOp::Lt if threshold > 0 => (NirCompareOp::Ge, 256 - threshold),
        _ => return None,
    };
    let update = r.blocks.iter().find(|b| b.id == else_edge.target)?;
    let [
        NirOp::Load {
            dest: before,
            place: src,
            ..
        },
        NirOp::Binary {
            op: NirBinaryOp::Add,
            left,
            right,
            dest: sum,
            ..
        },
        NirOp::Store {
            place: dst,
            src: value,
            ..
        },
    ] = update.ops.as_slice()
    else {
        return None;
    };
    if direct_storage_id(src)? != counter
        || direct_storage_id(dst)? != counter
        || temp(left)? != *before
        || temp(value)? != *sum
        || right.as_integer_const()? != (step, NirIntegerType::U8)
    {
        return None;
    }
    let NirTerminator::Goto(back) = &update.terminator else {
        return None;
    };
    let header = r.blocks.iter().find(|b| b.id == back.target)?;
    let NirTerminator::Branch {
        else_edge: exit, ..
    } = &header.terminator
    else {
        return None;
    };
    if exit.target != then_edge.target
        || !matches!(header.ops.last(),
        Some(NirOp::Compare { op, .. }) if *op == test)
    {
        return None;
    }
    Some(Guard {
        block,
        counter,
        ascending: test == NirCompareOp::Le,
        threshold: threshold as u32,
    })
}

pub(super) fn simplify(program: &mut NirProgram) -> bool {
    let mut candidates = BTreeMap::new();
    for (i, r) in program.routines.iter().enumerate() {
        for block in 0..r.blocks.len() {
            if let Some(g) = guard(r, block) {
                candidates.entry(i).or_insert_with(Vec::new).push(g);
            }
        }
    }
    if candidates.is_empty() {
        return false;
    }
    let storage = analyze_program_storage(program);
    candidates.retain(|i, guards| {
        guards.retain(|g| {
            storage.routines[*i]
                .homes
                .get(&g.counter)
                .is_some_and(|s| s.is_value_trackable())
        });
        !guards.is_empty()
    });
    let ranges = loop_ranges(
        program,
        candidates
            .keys()
            .map(|&i| (&program.routines[i], &storage.routines[i])),
    );
    for (&i, guards) in &mut candidates {
        let r = &program.routines[i];
        guards.retain(|g| {
            let b = &r.blocks[g.block];
            let Some(NirOp::Compare { left, .. }) = b.ops.last() else {
                return false;
            };
            let Some(proof) = ranges.prove_before(r.id, b.id, b.ops.len() - 1, left) else {
                return false;
            };
            let range = proof.range();
            if g.ascending {
                range.max() <= g.threshold
            } else {
                range.min() >= g.threshold
            }
        });
    }
    drop(ranges);
    let mut changed = false;
    for (i, guards) in candidates {
        if guards.is_empty() {
            continue;
        }
        let r = &mut program.routines[i];
        let uses = NirUseDef::from_routine(r);
        for g in guards {
            let b = &mut r.blocks[g.block];
            let NirTerminator::Branch { else_edge, .. } = &b.terminator else {
                unreachable!()
            };
            b.terminator = NirTerminator::Goto(else_edge.clone());
            // Generic dead-temp elimination deliberately retains loads. Only
            // discard the private, ordinary read used solely by this test.
            if let [
                ..,
                NirOp::Load { dest: load, .. },
                NirOp::Compare { dest, .. },
            ] = b.ops.as_slice()
                && uses.use_count(*load) == 1
                && uses.use_count(*dest) == 1
            {
                b.ops.truncate(b.ops.len() - 2);
            }
        }
        remove_unreachable_blocks(r);
        eliminate_dead_pure_temps(r);
        r.temps = collect_temps(&r.blocks);
        changed = true;
    }
    changed
}
