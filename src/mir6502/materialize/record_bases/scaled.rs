//! Both immediate and delayed byte indices arrive here as a captured
//! accumulator followed by a full-width AdvanceAddress.
use super::*;
use crate::mir6502::analysis::address_uses::{MirAddressBase, MirAddressUse};
use crate::mir6502::analysis::effects::MirFlagSet;
use crate::mir6502::analysis::record_bases::{load_source, setup_pair};
use crate::mir6502::ir::MirBlock;
use crate::mir6502::rewrite::context::PostHomeRewriteContext;

fn cell(slot: u8) -> MirValue {
    MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(slot)))
}

fn read(slot: u8) -> MirOp {
    MirOp::Load {
        src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
    }
}

fn save(slot: u8) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }
}

fn binary(
    op: MirBinaryOp,
    left: MirValue,
    right: MirValue,
    carry_in: Option<MirCarryIn>,
    carry_out: MirCarryOut,
) -> MirOp {
    MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left,
        right,
        width: MirWidth::Byte,
        carry_in,
        carry_out,
    }
}

// Preserve the general expansion's exact scratch value (4*i), including
// the high lane. The final addition in the wide case also reproduces C/V.
fn seven(index: &MirOp, lo: MirValue, hi: MirValue, bounded: bool) -> Vec<MirOp> {
    use MirBinaryOp::{Add, Lsh, Rsh, Sub};
    use MirCarryIn::{Clear, FromPrevious, Set};
    use MirCarryOut::{Ignore, Produce};
    use MirValue::ConstU8 as K;
    let a = || MirValue::Def(MirDef::Reg(MirReg::A));
    let (pl, ph) = (POINTER_SCRATCH_LO, POINTER_SCRATCH_HI);
    let (il, ih) = (POINTER_INDEX_SCRATCH_LO, POINTER_INDEX_SCRATCH_HI);
    let mut ops = vec![index.clone(), save(pl)];
    if !bounded {
        ops.extend([binary(Rsh, a(), K(6), None, Ignore), save(ih), read(pl)]);
    }
    ops.extend([binary(Lsh, a(), K(2), None, Ignore), save(il)]);
    if bounded {
        // Only the result (7*i) must fit. 8*i is intentionally modulo 256.
        ops.extend([
            binary(Lsh, a(), K(1), None, Ignore),
            binary(Sub, a(), cell(pl), Some(Set), Ignore),
            save(pl),
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            },
            save(ih),
        ]);
    } else {
        // Form 3*i = 4*i - i with a full-width borrow, then add base and 4*i.
        ops.extend([
            binary(Sub, a(), cell(pl), Some(Set), Produce),
            save(pl),
            read(ih),
            binary(Sub, a(), K(0), Some(FromPrevious), Ignore),
            save(ph),
        ]);
    }
    ops.extend([
        binary(Add, lo, cell(pl), Some(Clear), Produce),
        save(pl),
        binary(
            Add,
            hi,
            if bounded { K(0) } else { cell(ph) },
            Some(FromPrevious),
            Ignore,
        ),
        save(ph),
    ]);
    if !bounded {
        ops.extend([
            read(pl),
            binary(Add, a(), cell(il), Some(Clear), Produce),
            save(pl),
            read(ph),
            binary(Add, a(), cell(ih), Some(FromPrevious), Ignore),
            save(ph),
        ]);
    }
    ops
}

/// The two saved indices either use one unchanged home or come from two
/// identical captures of one unchanged ordinary byte. Only a short sequence
/// of field reads and direct result stores may intervene.
fn resident(owner: RoutineId, ops: &[MirOp], start: usize, map: &MirPhysicalMemory) -> Option<()> {
    let setup = ops.get(start..start + 6)?;
    let MirValue::PointerCell(index) = load_source(&setup[4])? else {
        return None;
    };
    let slot = map.address(owner, &index)?;
    if (0xAC..=0xAF).contains(&slot) {
        return None;
    }
    let prefix = &ops[..start];
    let earlier = prefix.windows(6).rposition(|w| w == setup)?;
    let between = &ops[earlier + 6..start];
    let (outputs, watched) = match between {
        [
            outputs @ ..,
            load,
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if dst == &index => {
            if ops.get(earlier.checked_sub(2)?..earlier)? != &ops[start - 2..start] {
                return None;
            }
            let MirValue::PointerCell(source) = load_source(load)? else {
                return None;
            };
            if !map.ordinary(owner, &source) {
                return None;
            }
            (outputs, map.address(owner, &source)?)
        }
        _ => (between, slot),
    };
    if (0xAC..=0xAF).contains(&watched) || outputs.is_empty() {
        return None;
    }
    for op in outputs {
        match op {
            MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                ..
            } => {}
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                width: MirWidth::Byte,
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
            } => {
                let address = map.address(owner, dst)?;
                if address == watched
                    || address == slot
                    || (0xAC..=0xAF).contains(&address)
                    || !(map.ordinary(owner, dst)
                        || (address < 256
                            && matches!(dst, MirMem::Local { .. } | MirMem::Param { .. })))
                {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(())
}

pub(super) fn select(
    routine: &MirRoutine,
    block: &MirBlock,
    start: usize,
    context: &PostHomeRewriteContext<'_, '_>,
    map: &MirPhysicalMemory,
) -> Option<MirPostHomeRewritePlan> {
    let tail = &block.ops[start..];
    let [
        low,
        _,
        high,
        _,
        index,
        MirOp::AdvanceAddress {
            consumer: DEFAULT_POINTER_PAIR,
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 7,
        },
        rest @ ..,
    ] = tail
    else {
        return None;
    };
    // Only the setup changes. Keep the payload computation and the original
    // ordered consumer operations, including the second lane of word stores.
    let offset = match rest {
        [
            MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset,
                ..
            },
            ..,
        ] => *offset,
        [
            payload,
            MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset,
                ..
            },
            ..,
        ] if load_source(payload).is_some() => *offset,
        [
            payload,
            MirOp::Binary {
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte,
                ..
            },
            MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset,
                ..
            },
            ..,
        ] if load_source(payload).is_some() => *offset,
        _ => return None,
    };
    if setup_pair(&tail[..4])? != POINTER_SCRATCH_LO {
        return None;
    }
    let lo = load_source(low)?;
    let hi = load_source(high)?;
    let base = MirValue::Word {
        lo: Box::new(lo.clone()),
        hi: Box::new(hi.clone()),
    };
    let captured = load_source(index)?;
    // Moving the load ahead of the four base operations must preserve its
    // value. Restrict it to ordinary storage disjoint from both pair bytes.
    if let MirValue::PointerCell(mem) = &captured {
        if !map.ordinary(routine.id, mem)
            || [u16::from(POINTER_SCRATCH_LO), u16::from(POINTER_SCRATCH_HI)]
                .contains(&map.address(routine.id, mem)?)
        {
            return None;
        }
    }
    if !crate::mir6502::ir::byte_triple_address_inputs(&base, &captured) {
        return None;
    }
    let access = MirAddressUse {
        base: MirAddressBase::Captured(base),
        index: Some((captured, 7)),
        displacement: offset,
        width: MirWidth::Byte,
    };
    let cv = MirFlagSet {
        c: true,
        v: true,
        ..MirFlagSet::default()
    };
    let end = context.point(MirSite::Op {
        block: block.id,
        op_index: start + 5,
    });
    let flags_dead = matches!(context.flags_dead_after(cv, end), MirProof::Proven(()));
    // Both the accumulator and N/Z are defined again by the first read.
    // Test the unsimplified setups together before selecting either recipe.
    let reuse = flags_dead
        && matches!(
            rest.first(),
            Some(MirOp::LoadIndirect {
                dst: MirDef::Reg(MirReg::A),
                ..
            })
        )
        && resident(routine.id, &block.ops, start, map).is_some();
    let bounded = access
        .scaled_window(&block.ops[..start], routine.id, map)
        .is_some()
        && flags_dead;
    let replacement = if reuse {
        Vec::new()
    } else {
        seven(index, lo, hi, bounded)
    };
    Some(MirPostHomeRewritePlan {
        witness: None,
        generation: context.generation(),
        block: block.id,
        range: start..start + 6,
        replacement,
        removed_homes: vec![],
        exit_state_change: MirExitStateChange {
            flags: if reuse {
                MirFlagSet::all()
            } else if bounded {
                cv
            } else {
                MirFlagSet::default()
            },
            registers: crate::mir6502::ir::MirRegisterSet {
                a: reuse,
                ..Default::default()
            },
            ..MirExitStateChange::default()
        },
        change_set: MirChangeSet::posthome_operation_change(),
        stat: if reuse {
            "record-index-reuse"
        } else if bounded {
            "record-index-bounded"
        } else {
            "record-index-full-byte"
        },
        observations: vec![],
        family_priority: 1,
        estimated_byte_saving: if reuse {
            63
        } else if bounded {
            32
        } else {
            8
        },
        estimated_cycle_saving: if reuse {
            101
        } else if bounded {
            56
        } else {
            16
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::MirZpSlot;

    #[test]
    fn resident_index_needs_both_scratch_pairs_and_the_same_physical_source() {
        let id = RoutineId(0);
        let index = MirMem::ZeroPage(MirZpSlot(0));
        let out = MirMem::ZeroPage(MirZpSlot(1));
        let mut setup = vec![save(0xAC); 6];
        setup[4] = MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            src: MirAddr::Direct(index.clone()),
        };
        let mut ops = setup.clone();
        ops.push(MirOp::LoadIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            offset: 1,
            dst: MirDef::Reg(MirReg::A),
        });
        ops.push(MirOp::Store {
            dst: MirAddr::Direct(out.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        ops.extend(setup);
        for address in [0xE2, 0xE0, 0xAC, 0xAD, 0xAE, 0xAF] {
            let mut map = MirPhysicalMemory::default();
            map.insert(id, index.clone(), 0xE0, true);
            map.insert(id, out.clone(), address, true);
            assert_eq!(resident(id, &ops, 8, &map).is_some(), address == 0xE2);
            let mut changed = ops.clone();
            changed[7] = MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset: 2,
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
            };
            assert!(resident(id, &changed, 8, &map).is_none());
        }
    }
}
