//! Consume a selected pointer home when a copied scratch pair dies at the access.
pub(super) mod scoped;
use super::*;
use crate::mir6502::ir::MirBlock;

/// Only the base changes. The address fetch still precedes the final write,
/// even if that write changes the pointer cell itself.
fn simple_store(
    ops: &[MirOp],
    lo: MirFixedZpSlot,
    id: RoutineId,
    map: &MirPhysicalMemory,
) -> Option<(usize, Vec<MirOp>)> {
    let index = usize::from(reload(ops.first()?, MirReg::Y, id, map));
    if !reload(ops.get(index)?, MirReg::A, id, map) {
        return None;
    }
    let mask = matches!(
        ops.get(index + 1),
        Some(MirOp::Binary {
            op: MirBinaryOp::And,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(_),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        })
    );
    let last = index + 1 + usize::from(mask);
    let mut store = ops.get(last)?.clone();
    let pair = match &mut store {
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { zp },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => zp,
        MirOp::StoreIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        } => lo,
        _ => return None,
    };
    if pair.0 != POINTER_SCRATCH_LO {
        return None;
    }
    *pair = lo;
    let mut replacement = ops[..last].to_vec();
    replacement.push(store);
    Some((last + 1, replacement))
}

fn reload(op: &MirOp, reg: MirReg, id: RoutineId, map: &MirPhysicalMemory) -> bool {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(dst),
            src: MirAddr::Direct(m),
            width: MirWidth::Byte,
        } => *dst == reg && independent(m, id, map),
        MirOp::LoadImm {
            dst: MirDef::Reg(dst),
            width: MirWidth::Byte,
            ..
        } => *dst == reg,
        _ => false,
    }
}

fn controlled(
    b: &MirBlock,
    i: usize,
    map: &MirPhysicalMemory,
    control: &impl Fn(&MirMem) -> bool,
) -> bool {
    let Some(MirValue::PointerCell(low)) = record_bases::load_source(&b.ops[i]) else {
        return false;
    };
    // Volatile indirect loads/stores are bracketed by opaque barriers.
    !b.ops.iter().any(|op| matches!(op, MirOp::Barrier { .. }))
        && [POINTER_SCRATCH_LO, POINTER_SCRATCH_HI]
            .into_iter()
            .all(|s| map.execution_disjoint(u16::from(s)))
        && control(&low)
}

/// A high byte captured with STX may also supply the scratch high lane.
/// Check actual addresses because a different storage name can alias it.
/// Only immediate A loads and independent byte stores may intervene.
fn high_still_in_x(
    prefix: &[MirOp],
    high: &MirMem,
    id: RoutineId,
    map: &MirPhysicalMemory,
) -> bool {
    let Some(address) = map.address(id, high) else {
        return false;
    };
    for op in prefix.iter().rev() {
        match op {
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte,
                ..
            } => {}
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                src: MirValue::Def(MirDef::Reg(reg)),
                width: MirWidth::Byte,
            } => {
                if mem == high {
                    return *reg == MirReg::X;
                }
                if map.address(id, mem).is_none_or(|a| a == address) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    false
}

/// A leaf may keep the high byte supplied in X throughout an indexed
/// scan. Require an entry capture and check every path, including the
/// backedge. A different name can still write the physical high byte.
fn invariant_high_in_x(r: &MirRoutine, high: &MirMem, map: &MirPhysicalMemory) -> bool {
    let Some(address) = map.address(r.id, high) else {
        return false;
    };
    let capture = |op: &MirOp| {
        matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            } if mem == high
        )
    };
    r.blocks[0].ops.iter().any(capture)
        && r.blocks.iter().flat_map(|b| &b.ops).all(|op| match op {
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                src: MirValue::Def(MirDef::Reg(_)),
                width: MirWidth::Byte,
            }
            | MirOp::UpdateMem {
                mem,
                width: MirWidth::Byte,
                ..
            } => capture(op) || map.address(r.id, mem).is_some_and(|a| a != address),
            MirOp::Load {
                dst: MirDef::Reg(_),
                ..
            }
            | MirOp::LoadImm {
                dst: MirDef::Reg(_),
                ..
            }
            | MirOp::LoadIndirect {
                dst: MirDef::Reg(_),
                ..
            }
            | MirOp::Compare {
                dst: MirCondDest::Flags,
                ..
            } => !crate::mir6502::analysis::effects::classify_op(op)
                .may_clobber_reg_compat(MirReg::X),
            _ => false,
        })
}

fn resident_setup(
    r: &MirRoutine,
    map: &MirPhysicalMemory,
    b: &MirBlock,
    at: usize,
) -> Option<(MirFixedZpSlot, usize)> {
    let setup = b.ops.get(at..at + 4)?;
    if record_bases::setup_pair(setup) == Some(POINTER_SCRATCH_LO) {
        let MirValue::PointerCell(low) = record_bases::load_source(&setup[0])? else {
            return None;
        };
        let MirValue::PointerCell(high) = record_bases::load_source(&setup[2])? else {
            return None;
        };
        return Some((owned_pair(r, map, &low, &high)?, 4));
    }
    // Both supported reads replace A and N/Z. X is unchanged.
    let [
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(low),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        },
        next,
    ] = setup
    else {
        return None;
    };
    let high = offset_mem(low, 1);
    let home = owned_pair(r, map, low, &high)?;
    let valid = match next {
        MirOp::LoadIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        } => high_still_in_x(&b.ops[..at], &high, r.id, map),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(index),
            width: MirWidth::Byte,
        } if independent(index, r.id, map)
            && b.id != r.blocks[0].id
            && matches!(
                b.ops.get(at + 4),
                Some(MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::FixedIndirectIndexedY {
                        zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
                    },
                    width: MirWidth::Byte,
                })
            ) =>
        {
            invariant_high_in_x(r, &high, map)
        }
        _ => false,
    };
    valid.then_some((home, 3))
}

pub(super) fn owned_pair(
    r: &MirRoutine,
    map: &MirPhysicalMemory,
    low: &MirMem,
    high: &MirMem,
) -> Option<MirFixedZpSlot> {
    let lo = r.frame.object_pointer_pair(low)?;
    let hi = MirFixedZpSlot(lo.0.checked_add(1)?);
    if *high != offset_mem(low, 1)
        || map.address(r.id, low)? != u16::from(lo.0)
        || map.address(r.id, high)? != u16::from(hi.0)
        || [lo, hi].iter().any(|slot| {
            matches!(slot.0, POINTER_SCRATCH_LO | POINTER_SCRATCH_HI)
                || !r.frame.fixed_zero_page.contains(slot)
        })
    {
        return None;
    }
    Some(lo)
}

/// A single captured pair may serve an entire read/modify/write. There
/// are no intervening stores, index changes or calls. Only the final
/// operand can write through the pointer, after its last address read.
fn complete_byte_access(
    ops: &[MirOp],
    lo: MirFixedZpSlot,
    id: RoutineId,
    map: &MirPhysicalMemory,
) -> Option<(usize, Vec<MirOp>)> {
    let a = MirDef::Reg(MirReg::A);
    let prefix = match ops.first()? {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if independent(mem, id, map) => 1,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::Y),
            width: MirWidth::Byte,
            ..
        } => 1,
        _ => 0,
    };
    let scratch = MirAddr::FixedIndirectIndexedY {
        zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
    };
    let binary = |op: &MirOp, expected| {
        matches!(op, MirOp::Binary {
        op, dst, left: MirValue::Def(lhs), right: MirValue::PointerCell(mem),
        width: MirWidth::Byte, carry_in: None, carry_out: MirCarryOut::Ignore,
    } if *op == expected && *dst == a && *lhs == a && independent(mem,id,map))
    };
    let (tail, indirect) = match &ops[prefix..] {
        [
            MirOp::Load {
                dst,
                src,
                width: MirWidth::Byte,
            },
            mask,
            pixel,
            ..,
        ] if *dst == a
            && *src == scratch
            && binary(mask, MirBinaryOp::And)
            && binary(pixel, MirBinaryOp::Or) =>
        {
            (3, true)
        }
        [
            MirOp::Load {
                dst,
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: out,
                left: MirValue::Def(lhs),
                right: MirValue::ConstU8(1..=7),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            ..,
        ] if *dst == a && *out == a && *lhs == a && independent(mem, id, map) => (2, false),
        _ => return None,
    };
    let last = prefix + tail;
    let MirOp::Store {
        dst,
        src: MirValue::Def(src),
        width: MirWidth::Byte,
    } = ops.get(last)?
    else {
        return None;
    };
    if *src != a || *dst != scratch {
        return None;
    }
    let resident = MirAddr::FixedIndirectIndexedY { zp: lo };
    let mut rewritten = ops[..=last].to_vec();
    if indirect {
        rewritten[prefix] = MirOp::Load {
            dst: a.clone(),
            src: resident.clone(),
            width: MirWidth::Byte,
        };
    }
    rewritten[last] = MirOp::Store {
        dst: resident,
        src: MirValue::Def(a),
        width: MirWidth::Byte,
    };
    Some((last + 1, rewritten))
}

fn access(ops: &[MirOp], lo: MirFixedZpSlot) -> Option<(usize, Vec<MirOp>)> {
    let pair = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo });
    let a = MirDef::Reg(MirReg::A);
    match ops {
        [
            payload,
            MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                offset,
            },
            ..,
        ] if record_bases::load_source(payload).is_some() => Some((
            2,
            vec![
                payload.clone(),
                MirOp::StoreIndirect {
                    consumer: pair,
                    src: MirValue::Def(a),
                    offset: *offset,
                },
            ],
        )),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src:
                    MirAddr::FixedIndirectIndexedY {
                        zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
                    },
                width: MirWidth::Byte,
            },
            binary @ MirOp::Binary {
                op: MirBinaryOp::Or | MirBinaryOp::Xor,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(MirMem::ZeroPage(_)),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst:
                    MirAddr::FixedIndirectIndexedY {
                        zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
                    },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            ..,
        ] => Some((
            3,
            vec![
                MirOp::Load {
                    dst: a.clone(),
                    src: MirAddr::FixedIndirectIndexedY { zp: lo },
                    width: MirWidth::Byte,
                },
                binary.clone(),
                MirOp::Store {
                    dst: MirAddr::FixedIndirectIndexedY { zp: lo },
                    src: MirValue::Def(a),
                    width: MirWidth::Byte,
                },
            ],
        )),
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
    control: &impl Fn(&MirMem) -> bool,
) -> Option<MirPostHomeRewritePlan> {
    let (lo, setup) = resident_setup(r, map, b, i)?;
    if setup == 3 && !controlled(b, i, map, control) {
        return None;
    }
    let ops = &b.ops[i + setup..];
    let (len, replacement) = complete_byte_access(ops, lo, r.id, map)
        .or_else(|| access(ops, lo))
        .or_else(|| simple_store(ops, lo, r.id, map).filter(|_| controlled(b, i, map, control)))?;
    let end = i + setup + len;
    if let MirOp::Load {
        src: MirAddr::Direct(mem),
        ..
    } = &b.ops[i + setup]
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
        estimated_byte_saving: setup as u16 * 2,
        estimated_cycle_saving: setup as u16 * 3,
    })
}

// Both operands have already been selected as direct reads. Only remove
// temporary definitions that die here, leaving the original read order.
fn combine(
    r: &MirRoutine,
    b: &MirBlock,
    i: usize,
    c: &PostHomeRewriteContext<'_, '_>,
) -> Option<MirPostHomeRewritePlan> {
    let store = |op: &MirOp| match op {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::ZeroPage(zp)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Some(*zp),
        _ => None,
    };
    let binary = |op: &MirOp, slot| match op {
        MirOp::Binary {
            op: op @ (MirBinaryOp::Or | MirBinaryOp::Xor),
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(MirMem::ZeroPage(zp)),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        } if *zp == slot => Some(*op),
        _ => None,
    };
    let (len, zp, op) = match &b.ops[i..] {
        [
            MirOp::LoadIndirect {
                consumer: MirAddressConsumer::IndirectIndexedY(_),
                dst: MirDef::Reg(MirReg::A),
                offset: first,
            },
            s1,
            MirOp::LoadIndirect {
                consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
                dst: MirDef::Reg(MirReg::A),
                offset: second,
            },
            s2,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::ZeroPage(tmp)),
                width: MirWidth::Byte,
            },
            op,
            ..,
        ] if first == second && *tmp == store(s1)? && *tmp != store(s2)? => {
            (6, *lo, binary(op, store(s2)?)?)
        }
        [
            MirOp::Load {
                src: MirAddr::FixedIndirectIndexedY { .. },
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte,
            },
            s,
            MirOp::Load {
                src: MirAddr::FixedIndirectIndexedY { zp },
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte,
            },
            op,
            ..,
        ] => (4, *zp, binary(op, store(s)?)?),
        _ => return None,
    };
    if zp.0 == 255 || !r.frame.fixed_zero_page.contains(&MirFixedZpSlot(zp.0 + 1)) {
        return None;
    }
    // The accumulator already holds the expression result. Include a
    // private spill/reload in the proposal only if the home dies as well.
    let len = match &b.ops[i + len..] {
        [
            save,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::ZeroPage(t)),
                width: MirWidth::Byte,
            },
            ..,
        ] if store(save) == Some(*t) => len + 2,
        _ => len,
    };
    crate::mir6502::rewrite::posthome::structural_plan(
        r,
        c,
        b.id,
        i..i + len,
        vec![
            b.ops[i].clone(),
            MirOp::BinaryDirectIndexedByte {
                op,
                source: MirByteIndexedSource::FixedIndirectY { zp },
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
        ],
        MirExitStateChange::default(),
        "pointer-direct-bitwise",
        0,
    )
}

// The direct pass can expose an adjacent index spill and reload. TAY has
// the same A, Y and N/Z result. Leave the store for terminal cleanup,
// which also checks physical observers and overlapping invocation homes.
pub(super) fn transfer_index(
    r: &MirRoutine,
    b: &MirBlock,
    i: usize,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
) -> Option<MirPostHomeRewritePlan> {
    let [
        MirOp::Store {
            dst: MirAddr::Direct(tmp @ MirMem::ZeroPage(slot)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(reload),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::FixedIndirectIndexedY { zp },
            width: MirWidth::Byte,
        },
        ..,
    ] = &b.ops[i..]
    else {
        return None;
    };
    let address = map.address(r.id, tmp)?;
    if reload != tmp
        || !r
            .frame
            .zero_page_allocations
            .iter()
            .any(|a| a.slot == *slot && a.size == 1 && u16::from(a.start.0) == address)
        || address.wrapping_sub(u16::from(zp.0)) < 2
        || !map.execution_disjoint(address)
    {
        return None;
    }
    crate::mir6502::rewrite::posthome::structural_plan(
        r,
        c,
        b.id,
        i + 1..i + 2,
        vec![MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }],
        MirExitStateChange::default(),
        "pointer-index-transfer",
        0,
    )
}

/// Save the two staging operations only when the physical byte has
/// no observers and the virtual definition has no other readers. The
/// following indirect load replaces A, and LDY sets the same N/Z.
fn direct_index(
    r: &MirRoutine,
    b: &MirBlock,
    i: usize,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
    unobserved: &impl Fn(u16) -> bool,
) -> Option<MirPostHomeRewritePlan> {
    let [
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(column),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(tmp @ MirMem::ZeroPage(_)),
            ..
        },
        _,
        _,
        MirOp::Binary {
            op: MirBinaryOp::And,
            ..
        },
        ..,
    ] = &b.ops[i..]
    else {
        return None;
    };
    let address = map.address(r.id, tmp)?;
    if !matches!(column, MirMem::Local { .. } | MirMem::Param { .. })
        || !map.source_storage_disjoint(address)
        || !unobserved(address)
        || !independent(column, r.id, map)
    {
        return None;
    }
    transfer_index(r, b, i + 1, c, map)?;
    let mut change = MirExitStateChange::default();
    change.registers.a = true;
    crate::mir6502::rewrite::posthome::structural_plan(
        r,
        c,
        b.id,
        i..i + 3,
        vec![MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(column.clone()),
            width: MirWidth::Byte,
        }],
        change,
        "pointer-direct-index",
        0,
    )
}

pub(super) fn discover(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
    private: bool,
    control: &impl Fn(&MirMem) -> bool,
    unobserved: impl Fn(u16) -> bool,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for b in &r.blocks {
        for i in 0..b.ops.len().saturating_sub(2) {
            if let Some(p) = plan(r, b, i, c, map, private, control) {
                plans.push(p);
            } else if let Some(p) = direct_index(r, b, i, c, map, &unobserved) {
                plans.push(p);
            } else if let Some(p) = transfer_index(r, b, i, c, map) {
                plans.push(p);
            } else if let Some(p) = combine(r, b, i, c) {
                plans.push(p);
            }
        }
    }
    plans
}
