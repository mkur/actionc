//! A masked accumulator and two private constant-store arms.
#![allow(dead_code)] // Read-only until the layout transaction is connected.

use super::{
    call_predicates::ordinary_source,
    posthome::PostHomeAnalysisSnapshot,
    record_bases::MirPhysicalMemory,
    sites::{MirProgramPoint, MirSite},
};
use crate::mir6502::ir::*;

const A: MirDef = MirDef::Reg(MirReg::A);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::mir6502) enum Selection {
    Identity,
    Or(u8),
    Xor(u8),
}

impl Selection {
    fn choose(mask: u8, zero: u8, nonzero: u8) -> Option<Self> {
        if !mask.is_power_of_two() || zero ^ nonzero != mask {
            return None;
        }
        Some(if zero == 0 {
            Self::Identity
        } else if zero & mask == 0 {
            Self::Or(zero)
        } else {
            Self::Xor(zero)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::mir6502) struct Proof {
    pub routine: RoutineId,
    pub compare: MirProgramPoint,
    pub zero: MirBlockId,
    pub nonzero: MirBlockId,
    pub join: MirBlockId,
    pub store: MirOp,
    pub address: u16,
    pub mask: u8,
    pub values: [u8; 2],
    pub selection: Selection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mir6502) enum Decline {
    Test,
    Edges,
    Arms,
    Constants,
    Storage,
    Flags,
    Layout,
}

fn test(b: &MirBlock) -> Option<(u8, MirBlockId, MirBlockId)> {
    let [
        ..,
        MirOp::Binary {
            op: MirBinaryOp::And,
            left: MirValue::Def(A),
            dst: A,
            right: MirValue::ConstU8(mask),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Eq | MirCompareOp::Ne,
            left: MirValue::Def(A),
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            signed: false,
        },
    ] = b.ops.as_slice()
    else {
        return None;
    };
    let MirTerminator::Branch {
        cond: MirCond::FusedCompare {
            producer,
            flag_test,
        },
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    if producer.block != b.id
        || producer.op_index != b.ops.len() - 1
        || !then_edge.args.is_empty()
        || !else_edge.args.is_empty()
    {
        return None;
    }
    // The branch can be inverted independently of the comparison opcode.
    match flag_test {
        MirFlagTest::ZSet => Some((*mask, then_edge.target, else_edge.target)),
        MirFlagTest::ZClear => Some((*mask, else_edge.target, then_edge.target)),
        _ => None,
    }
}

fn arm(b: &MirBlock) -> Option<(u8, &MirOp, MirBlockId)> {
    let [
        MirOp::LoadImm {
            dst: A,
            value,
            width: MirWidth::Byte,
        },
        store,
    ] = b.ops.as_slice()
    else {
        return None;
    };
    let MirTerminator::Jump(edge) = &b.terminator else {
        return None;
    };
    if !edge.args.is_empty() {
        return None;
    }
    Some((u8::try_from(*value).ok()?, store, edge.target))
}

/// Reject unrelated routines before asking for a layout or cloning an input.
pub(in crate::mir6502) fn possible(r: &MirRoutine) -> bool {
    r.blocks.windows(4).any(|blocks| {
        let [b, a, c, join] = blocks else {
            return false;
        };
        let Some((mask, z, n)) = test(b) else {
            return false;
        };
        let (Some((v, s, j)), Some((w, t, k))) = (arm(a), arm(c)) else {
            return false;
        };
        ((z == a.id && n == c.id) || (n == a.id && z == c.id))
            && s == t
            && j == k
            && j == join.id
            && Selection::choose(mask, v, w).is_some()
    })
}

pub(in crate::mir6502) fn candidate(b: &MirBlock) -> bool {
    test(b).is_some()
}

fn destination(r: &MirRoutine, map: &MirPhysicalMemory, store: &MirOp) -> Option<u16> {
    match store {
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(A),
            width: MirWidth::Byte,
        } => {
            let addr = map.address(r.id, mem)?;
            let ordinary = map.contains_ordinary_global_range(mem, addr, 1)
                || ordinary_source(r, mem, MirWidth::Byte);
            (ordinary
                && map.ordinary(r.id, mem)
                && map.contains_write(addr, 1)
                && map.execution_disjoint(addr))
            .then_some(addr)
        }
        MirOp::StoreIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
            src: MirValue::Def(A),
            offset: 0..=255,
        } => {
            // Fixed operands can also name scratch. Certify the complete
            // resident object in both the current frame and linked layout.
            let hi = MirFixedZpSlot(lo.0.checked_add(1)?);
            if [*lo, hi]
                .iter()
                .any(|s| !r.frame.fixed_zero_page.contains(s))
            {
                return None;
            }
            let addr = u16::from(lo.0);
            let owned = r.frame.locals.iter().chain(&r.frame.params).any(|s| {
                let lane = |offset| match s.base {
                    MirStorageBase::Local(id) => Some(MirMem::Local { id, offset }),
                    MirStorageBase::Param(id) => Some(MirMem::Param { id, offset }),
                    _ => None,
                };
                let (Some(low), Some(high)) = (lane(0), lane(1)) else {
                    return false;
                };
                r.frame.object_pointer_pair(&low) == Some(*lo)
                    && map.address(r.id, &low) == Some(addr)
                    && map.address(r.id, &high) == Some(addr + 1)
            });
            owned.then_some(addr)
        }
        _ => None,
    }
}

pub(in crate::mir6502) fn prove(
    snapshot: &PostHomeAnalysisSnapshot<'_>,
    id: MirBlockId,
    map: &MirPhysicalMemory,
) -> Result<Proof, Decline> {
    let r = snapshot.source();
    let cfg = snapshot.cfg();
    let block = |id| {
        cfg.block_index(id)
            .and_then(|i| r.blocks.get(i))
            .filter(|b| b.params.is_empty() && cfg.reachable().contains(&b.id))
            .ok_or(Decline::Edges)
    };
    let b = block(id)?;
    let (mask, zero, nonzero) = test(b).ok_or(Decline::Test)?;
    let (v, store, join) = arm(block(zero)?).ok_or(Decline::Arms)?;
    let (w, other, k) = arm(block(nonzero)?).ok_or(Decline::Arms)?;
    block(join)?;
    if zero == nonzero
        || join != k
        || join == id
        || cfg.entry() == Some(join)
        || cfg.predecessors(join).len() != 2
        || [zero, nonzero].iter().any(|&a| {
            a == id
                || a == join
                || cfg.entry() == Some(a)
                || cfg.predecessors(a).len() != 1
                || !cfg.predecessors(a).contains(&id)
        })
    {
        return Err(Decline::Edges);
    }
    if store != other {
        return Err(Decline::Arms);
    }
    let selection = Selection::choose(mask, v, w).ok_or(Decline::Constants)?;
    let address = destination(r, map, store).ok_or(Decline::Storage)?;
    // CMP #0 may disappear after AND. An implicit LDY may also disappear
    // when the emitter already knows the offset. Never depend on either.
    let live = snapshot
        .machine_liveness()
        .live_in(join)
        .ok_or(Decline::Flags)?;
    if live.flags.c
        || (matches!(store, MirOp::StoreIndirect { .. }) && (live.flags.n || live.flags.z))
    {
        return Err(Decline::Flags);
    }
    Ok(Proof {
        routine: r.id,
        compare: snapshot.routine().point(MirSite::Op {
            block: id,
            op_index: b.ops.len() - 1,
        }),
        zero,
        nonzero,
        join,
        store: store.clone(),
        address,
        mask,
        values: [v, w],
        selection,
    })
}

#[cfg(test)]
#[path = "constant_selection_tests.rs"]
pub(in crate::mir6502) mod tests;
