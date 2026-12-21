//! Consume a selected pointer home when a copied scratch pair dies at the access.
use super::*;
use crate::mir6502::ir::MirBlock;

fn resident_pair(
    r: &MirRoutine,
    map: &MirPhysicalMemory,
    setup: &[MirOp],
) -> Option<MirFixedZpSlot> {
    if record_bases::setup_pair(setup)? != POINTER_SCRATCH_LO {
        return None;
    }
    let MirValue::PointerCell(low) = record_bases::load_source(&setup[0])? else {
        return None;
    };
    let MirValue::PointerCell(high) = record_bases::load_source(&setup[2])? else {
        return None;
    };
    let lo = r.frame.object_pointer_pair(&low)?;
    let hi = MirFixedZpSlot(lo.0.checked_add(1)?);
    if high != offset_mem(&low, 1)
        || map.address(r.id, &low)? != u16::from(lo.0)
        || map.address(r.id, &high)? != u16::from(hi.0)
        || [lo, hi].iter().any(|slot| {
            matches!(slot.0, POINTER_SCRATCH_LO | POINTER_SCRATCH_HI)
                || !r.frame.fixed_zero_page.contains(slot)
        })
    {
        return None;
    }
    Some(lo)
}

fn access(ops: &[MirOp], lo: MirFixedZpSlot) -> Option<(usize, Vec<MirOp>)> {
    let pair = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo });
    let a = MirDef::Reg(MirReg::A);
    match ops {
        [
            MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                offset,
            },
            ..,
        ] => Some((
            1,
            vec![MirOp::LoadIndirect {
                consumer: pair,
                dst: a,
                offset: *offset,
            }],
        )),
        _ => {
            // Y may already be available. Admit just a single independent
            // reload or constant between the pair copy and the operand.
            let prefix = match ops.first()? {
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::Y),
                    src: MirAddr::Direct(_),
                    width: MirWidth::Byte,
                }
                | MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::Y),
                    width: MirWidth::Byte,
                    ..
                } => 1,
                _ => 0,
            };
            let MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src:
                    MirAddr::FixedIndirectIndexedY {
                        zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
                    },
                width: MirWidth::Byte,
            } = ops.get(prefix)?
            else {
                return None;
            };
            let mut replacement = ops[..prefix].to_vec();
            replacement.push(MirOp::Load {
                dst: a,
                src: MirAddr::FixedIndirectIndexedY { zp: lo },
                width: MirWidth::Byte,
            });
            Some((prefix + 1, replacement))
        }
    }
}

/// When a different routine has an opaque scratch observation, still admit
/// a lifetime that ends at a complete same-block overwrite. An eliminated
/// overwrite must pass this same test, so the final one stays in place.
fn overwritten(ops: &[MirOp], id: RoutineId, map: &MirPhysicalMemory) -> bool {
    for (i, op) in ops.iter().enumerate() {
        if let Some(window) = ops.get(i..i + 4)
            && record_bases::setup_pair(window) == Some(POINTER_SCRATCH_LO)
        {
            return [0, 2]
                .into_iter()
                .all(|n| match record_bases::load_source(&window[n]) {
                    Some(MirValue::PointerCell(mem)) => independent(&mem, id, map),
                    Some(MirValue::ConstU8(_) | MirValue::StorageAddrByte { .. }) => true,
                    _ => false,
                });
        }
        let allowed = match op {
            MirOp::Load {
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
                ..
            } => independent(mem, id, map),
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                src: MirValue::Def(MirDef::Reg(_)),
                width: MirWidth::Byte,
            } => independent(mem, id, map),
            MirOp::Binary {
                left: MirValue::Def(MirDef::Reg(_)),
                right: MirValue::PointerCell(mem),
                op: MirBinaryOp::Or | MirBinaryOp::Xor | MirBinaryOp::And,
                width: MirWidth::Byte,
                ..
            } => independent(mem, id, map),
            _ => false,
        };
        if !allowed {
            return false;
        }
    }
    false
}

fn independent(mem: &MirMem, id: RoutineId, map: &MirPhysicalMemory) -> bool {
    map.address(id, mem)
        .is_some_and(|a| !(0xAC..=0xAD).contains(&a) && (a < 0x100 || (0x400..0x8000).contains(&a)))
}

fn plan(
    r: &MirRoutine,
    b: &MirBlock,
    i: usize,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
    private: bool,
) -> Option<MirPostHomeRewritePlan> {
    let lo = resident_pair(r, map, b.ops.get(i..i + 4)?)?;
    let (len, replacement) = access(&b.ops[i + 4..], lo)?;
    let end = i + 4 + len;
    if let MirOp::Load {
        src: MirAddr::Direct(mem),
        ..
    } = &b.ops[i + 4]
        && !independent(mem, r.id, map)
    {
        return None;
    }
    if !private && !overwritten(&b.ops[end..], r.id, map) {
        return None;
    }
    let point = c.point(MirSite::Op {
        block: b.id,
        op_index: end - 1,
    });
    if !matches!(
        c.pointer_pair_dead_after(DEFAULT_POINTER_PAIR, point),
        MirProof::Proven(())
    ) {
        return None;
    }
    Some(MirPostHomeRewritePlan {
        witness: None,
        generation: c.generation(),
        block: b.id,
        range: i..end,
        replacement,
        removed_homes: vec![],
        exit_state_change: MirExitStateChange::default(),
        change_set: MirChangeSet::posthome_operation_change(),
        stat: "pointer-direct-home",
        observations: vec![],
        family_priority: 0,
        estimated_byte_saving: 8,
        estimated_cycle_saving: 12,
    })
}

pub(super) fn discover(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
    private: bool,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for b in &r.blocks {
        for i in 0..b.ops.len().saturating_sub(4) {
            if let Some(p) = plan(r, b, i, c, map, private) {
                plans.push(p);
            }
        }
    }
    plans
}
