//! Fuse a staged read/AND/OR/write after private byte homes are assigned.
//! Match each definition in order. Never pull a table read across a write.
use super::*;

fn load(op: &MirOp, reg: MirReg) -> Option<&MirMem> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(r),
            src: MirAddr::Direct(m),
            width: MirWidth::Byte,
        } if *r == reg => Some(m),
        _ => None,
    }
}

fn table(op: &MirOp) -> Option<&MirMem> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::AbsoluteIndexedY { base },
            width: MirWidth::Byte,
        } => Some(base),
        _ => None,
    }
}

// Only allocator-owned, already placed bytes. Named locals may be observed
// on the next entry to the routine, even when dead at the current return.
fn stage(op: &MirOp) -> Option<&MirMem> {
    match op {
        MirOp::Store {
            dst: MirAddr::Direct(m @ MirMem::ZeroPage(_)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Some(m),
        _ => None,
    }
}

fn logical(op: &MirOp, kind: MirBinaryOp, rhs: &MirMem) -> bool {
    matches!(op, MirOp::Binary {
        op, dst: MirDef::Reg(MirReg::A), width: MirWidth::Byte,
        left: MirValue::Def(MirDef::Reg(MirReg::A)), right: MirValue::PointerCell(cell),
        carry_in: None, carry_out: MirCarryOut::Ignore,
    } if *op == kind && cell == rhs)
}

fn direct(op: MirBinaryOp, base: &MirMem) -> MirOp {
    MirOp::BinaryDirectIndexedByte {
        op,
        source: MirByteIndexedSource::Absolute {
            base: base.clone(),
            index: MirReg::X,
        },
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    }
}

fn candidate(
    r: &MirRoutine,
    ctx: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
    block: &crate::mir6502::ir::MirBlock,
    at: usize,
) -> Option<MirPostHomeRewritePlan> {
    let ops = &block.ops;
    let s = ops.get(at..)?;
    let dest_index = load(s.first()?, MirReg::Y)?;
    let dest = table(s.get(1)?)?;
    let old = stage(s.get(2)?)?;
    let index = load(s.get(3)?, MirReg::Y)?;
    let mask = table(s.get(4)?)?;
    let mask_byte = stage(s.get(5)?)?;
    if load(s.get(6)?, MirReg::A)? != old || !logical(s.get(7)?, MirBinaryOp::And, mask_byte) {
        return None;
    }
    let partial = stage(s.get(8)?)?;
    // Reload elimination may already have kept the table index in Y.
    let next = match load(s.get(9)?, MirReg::Y) {
        Some(reload) if reload == index => 10,
        Some(_) => return None,
        None => 9,
    };
    let bits = table(s.get(next)?)?;
    let bits_byte = stage(s.get(next + 1)?)?;
    if load(s.get(next + 2)?, MirReg::A)? != partial
        || !logical(s.get(next + 3)?, MirBinaryOp::Or, bits_byte)
    {
        return None;
    }
    // Some assignments save A around the final reload of Y.
    let result = stage(s.get(next + 4)?);
    let reload = next + 4 + usize::from(result.is_some());
    let saved_index = load(s.get(reload)?, MirReg::Y)?;
    if let Some(result) = result
        && load(s.get(reload + 1)?, MirReg::A)? != result
    {
        return None;
    }
    let end = reload + 1 + usize::from(result.is_some());
    if !matches!(s.get(end)?, MirOp::Store {
        dst: MirAddr::AbsoluteIndexedY { base }, src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte } if base == dest)
    {
        return None;
    }
    for base in [dest, mask, bits] {
        layout.byte_array_address(base)?;
    }
    // An absolute destination can force a separate snapshot of the
    // subscript. Accept only the immediately preceding private copy.
    let start = if dest_index == saved_index {
        at
    } else {
        let start = at.checked_sub(2)?;
        if load(&ops[start], MirReg::A)? != dest_index || stage(&ops[start + 1])? != saved_index {
            return None;
        }
        start
    };
    let addr = |m| posthome_mem_address(r, layout, m);
    // Move only private or named index loads. In particular a raw memory
    // operand must not be sampled early or have a second read elided.
    for cell in [index, dest_index] {
        if !matches!(
            cell,
            MirMem::ZeroPage(_) | MirMem::Local { .. } | MirMem::Param { .. }
        ) {
            return None;
        }
    }
    let index = addr(index)?;
    let dest_index = addr(dest_index)?;
    let saved = addr(saved_index)?;
    let old = addr(old)?;
    let mask_byte = addr(mask_byte)?;
    let partial = addr(partial)?;
    let bits_byte = addr(bits_byte)?;
    // The mask index dies before the replacement bits are saved. The
    // destination index lives until after the optional final result store.
    if old == mask_byte
        || partial == bits_byte
        || [old, mask_byte, partial].contains(&index)
        || [old, mask_byte, partial, bits_byte].contains(&saved)
        || result.is_some_and(|m| addr(m).is_none_or(|a| a == saved))
        || (start != at && (saved == index || saved == dest_index))
    {
        return None;
    }
    let mut x = s[3].clone();
    if let MirOp::Load { dst, .. } = &mut x {
        *dst = MirDef::Reg(MirReg::X);
    }
    let replacement = vec![
        s[0].clone(),
        x,
        s[1].clone(),
        direct(MirBinaryOp::And, mask),
        direct(MirBinaryOp::Or, bits),
        s[end].clone(),
    ];
    structural_plan(
        r,
        ctx,
        block.id,
        start..at + end + 1,
        replacement,
        MirExitStateChange {
            registers: MirRegisterSet {
                x: true,
                ..Default::default()
            },
            flags: MirFlagSet {
                z: true,
                n: true,
                ..Default::default()
            },
            ..Default::default()
        },
        "static-indexed-masked-update",
        93,
    )
}

pub(in crate::mir6502::materialize) fn select(
    r: &mut MirRoutine,
    layout: &MaterializeLayout,
    stats: &mut MirPeepholeStats,
) -> Result<(), Vec<MirDiagnostic>> {
    if !r.blocks.iter().any(|b| {
        b.ops
            .windows(15)
            .any(|s| table(&s[1]).is_some() && table(&s[4]).is_some() && stage(&s[5]).is_some())
    }) {
        return Ok(());
    }
    let mut driver = MirPostHomeRewriteDriver::default()
        .with_trace_named(&stats.trace, "static-indexed-masked-update");
    let result = driver
        .run_fixed_point(r, |r, ctx| {
            let mut plans = Vec::new();
            for block in &r.blocks {
                for at in 0..block.ops.len() {
                    if let Some(plan) = candidate(r, ctx, layout, block, at) {
                        plans.push(plan);
                    }
                }
            }
            plans
        })
        .map_err(|error| {
            vec![MirDiagnostic::routine(
                &r.name,
                format!("masked byte update: {error:?}"),
            )]
        })?;
    record_prehome_rewrite_result(r.id, result, stats);
    Ok(())
}
