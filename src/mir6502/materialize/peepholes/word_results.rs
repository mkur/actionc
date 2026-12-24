//! Forward the final low and high stores of a bytewise word computation.
use super::*;
use crate::mir6502::ir::MirBlock;

pub(super) fn direct_result_at(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
    block: &MirBlock,
    index: usize,
) -> Option<MirPostHomeRewritePlan> {
    let w = block.ops.get(index..index + 8)?;
    let lo = store_a_direct_byte(&w[0])?;
    if !mem_is_private_scratch(&lo) {
        return None;
    }
    let hi = store_a_direct_byte(&w[3])?;
    if !mem_is_private_scratch(&hi)
        || load_a_direct_byte(&w[4])? != lo
        || load_a_direct_byte(&w[6])? != hi
    {
        return None;
    }
    let dst = store_a_direct_byte(&w[5])?;
    let end = store_a_direct_byte(&w[7])?;
    if !layout.mem_allows_word_lane_store_reordering(&dst) || end != offset_mem(&dst, 1) {
        return None;
    }

    let (low, prefix) = block.ops[..index].split_last()?;
    let rhs = high_operand(low, &w[1], &w[2])?;
    // Leave repeated ASL/ADC steps intact for the widened-shift selector.
    // It can keep the upper byte in a register across the entire chain.
    if matches!(
        low,
        MirOp::Binary {
            op: MirBinaryOp::Lsh,
            ..
        }
    ) && let [.., shift, prev_lo, _, _, prev_hi, _] = prefix
        && shift == low
        && prev_lo == &w[0]
        && prev_hi == &w[3]
    {
        return None;
    }

    // A word immediately copied into the indirect pointer pair is still
    // address setup. Discounting that intermediate copy can make the
    // indexed-address selector retain a multiply and its linked helper.
    if block.ops[index + 8..].starts_with(&stage_fixed_pointer_ops(dst.clone(), end.clone())) {
        return None;
    }

    // Only private bytes and ordinary storage have unobservable bus accesses.
    // Require bounded global roots (an alias may have a different identity).
    // Frame lookup bounds local, parameter and spill offsets and accounts for
    // ZP homes. Check allocation addresses even for distinct virtual slots.
    let address = |mem: &MirMem| {
        if let MirMem::Global { id, offset } = mem
            && !layout.ordinary_global_byte_in_bounds(*id, *offset)
        {
            return None;
        }
        cfg::physical_mem_address(routine, layout, mem)
    };
    let (lo, hi, dst, end) = (address(&lo)?, address(&hi)?, address(&dst)?, address(&end)?);
    if dst.checked_add(1)? != end || lo == hi || [lo, hi].iter().any(|a| *a == dst || *a == end) {
        return None;
    }

    // Only two writes change before the high computation. Either high input
    // may still read the old high temporary or the old destination high byte.
    let safe_read = |mem: &MirMem| {
        (mem_is_private_scratch(mem) || layout.mem_allows_word_lane_store_reordering(mem))
            && address(mem).is_some_and(|a| a != lo && a != dst)
    };
    if load_a_const_byte(&w[1]).is_none() && !safe_read(&load_a_direct_byte(&w[1])?) {
        return None;
    }
    match rhs {
        MirValue::ConstU8(_) => {}
        MirValue::PointerCell(mem) if safe_read(mem) => {}
        _ => return None,
    }

    // STA preserves carry. The high operation leaves A and N/Z exactly as
    // reloading its result would. The driver proves both removed definitions
    // dead, including uses on successor edges.
    structural_plan(
        routine,
        context,
        block.id,
        index..index + 8,
        vec![w[5].clone(), w[1].clone(), w[2].clone(), w[7].clone()],
        MirExitStateChange::default(),
        "direct-word-result",
        7,
    )
}

fn high_operand<'a>(low: &MirOp, load: &MirOp, high: &'a MirOp) -> Option<&'a MirValue> {
    if let Some((high_op, rhs)) =
        word_chain_binary_lane(high, MirCarryIn::FromPrevious, MirCarryOut::Ignore)
    {
        if let Some((low_op, _)) = word_chain_first_binary_lane(low) {
            return (high_op == low_op).then_some(rhs);
        }
        // A doubled word can use ASL for its low byte and ADC h for h+h+C.
        if high_op == MirBinaryOp::Add
            && matches!(
                low,
                MirOp::Binary {
                    op: MirBinaryOp::Lsh,
                    dst: MirDef::Reg(MirReg::A),
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(1),
                    width: MirWidth::Byte,
                    carry_in: None,
                    carry_out: MirCarryOut::Produce,
                }
            )
            && let MirValue::PointerCell(mem) = rhs
            && *mem == load_a_direct_byte(load)?
        {
            return Some(rhs);
        }
        return None;
    }

    fn bitwise(op: &MirOp) -> Option<(MirBinaryOp, &MirValue)> {
        match op {
            MirOp::Binary {
                op: kind @ (MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor),
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right,
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            } => Some((*kind, right)),
            _ => None,
        }
    }
    let (kind, rhs) = bitwise(high)?;
    (bitwise(low)?.0 == kind).then_some(rhs)
}
