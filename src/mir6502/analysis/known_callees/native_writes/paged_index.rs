//! Source-home proofs for an unscaled word index into an ordinary image array.
use super::*;
use crate::mir6502::analysis::indexed_address::{
    capture_paged_low, has_plain_edges, paged_read, preserves_between, staged_plot, terminal_store,
};
use crate::mir6502::analysis::storage_ownership::ObjectAddressControl;
use crate::mir6502::ir::{
    MirBinaryOp, MirCarryIn, MirCompareOp, MirCond, MirCondDest, MirFlagTest,
};

pub(super) fn setup(
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    consumer: MirAddressConsumer,
) -> Option<(crate::nir::SymbolId, MirSite)> {
    let MirSite::Op { block, op_index } = site else {
        return None;
    };
    let body = routine.blocks.iter().find(|b| b.id == block)?;
    let pair = MirFixedZpSlot(fixed_pair(routine, consumer.pointer_pair())?);
    for (index, op) in body.ops.get(..op_index)?.iter().enumerate().rev() {
        if let MirOp::MaterializeIndexedAddress {
            consumer: prepared,
            base: MirValue::GlobalAddr(id),
            scale: 1,
            ..
        } = op
            && *prepared == consumer
            && known
                .fixed_storage
                .is_ordinary_image_byte(&MirMem::Global { id: *id, offset: 0 })
        {
            return Some((
                *id,
                MirSite::Op {
                    block,
                    op_index: index,
                },
            ));
        }
        if classify_op(op).may_clobber_reg_compat(MirReg::Y) {
            return None;
        }
        let mut writes = MirKnownMemoryWrites::exact();
        summarize_op_writes(op, routine, known, &mut writes);
        if !writes.preserves_fixed_pair(pair, &known.fixed_storage) {
            return None;
        }
    }
    None
}

/// Retention fills the paged pointer's low byte from Y after its first load.
/// Recover the indexed write only while both bytes still come from that setup.
pub(super) fn retained_setup(
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    lo: MirFixedZpSlot,
) -> Option<(crate::nir::SymbolId, MirSite)> {
    let consumer = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed { lo });
    let MirSite::Op { block, op_index } = site else { return None; };
    let destination = routine.blocks.iter().find(|b| b.id == block)?;
    if !terminal_store(routine, destination, op_index) {
        return None;
    }
    let capture = capture_paged_low(lo);
    let candidates = routine.blocks.iter().flat_map(|b| {
        b.ops.windows(3).enumerate().filter_map(|(index, ops)| {
            let MirOp::MaterializeIndexedAddress {
                consumer: prepared, base: MirValue::GlobalAddr(id),
                index: MirValue::Word { .. }, scale: 1,
            } = &ops[0] else { return None; };
            (*prepared == consumer && paged_read(&ops[1], consumer) && ops[2] == capture
                && known.fixed_storage.is_ordinary_image_byte(&MirMem::Global { id: *id, offset: 0 }))
                .then_some((b.id, index, *id))
        })
    });
    let cfg = std::cell::LazyCell::new(|| MirCfg::from_routine(routine).ok());
    for (source, index, global) in candidates {
        if preserves_between(
            routine, cfg.as_ref()?, (source, index + 2), (block, op_index),
            |op| {
                if matches!(op, MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. }) {
                    return false;
                }
                let writes = if matches!(op, MirOp::Call { .. }) {
                    let Some(transfer) = staged_plot(program, op) else { return false; };
                    crate::mir6502::runtime_contracts::library::cio_home_writes(&transfer, &[], Vec::new())
                } else {
                    let mut writes = MirKnownMemoryWrites::exact();
                    summarize_op_writes(op, routine, known, &mut writes);
                    writes
                };
                writes.preserves_fixed_pair(lo, &known.fixed_storage)
            },
            has_plain_edges,
        ) {
            return Some((global, MirSite::Op { block: source, op_index: index }));
        }
    }
    None
}

pub(super) fn argument_upper_bound(
    program: &MirProgram,
    routine: &MirRoutine,
    callee: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    call: &MirOp,
    values: &MirMachineValueAvailability,
    site: MirSite,
    argument: u16,
) -> Option<u16> {
    argument_upper_bound_with(program, routine, callee, known, call, values, site, argument,
        &|_, _, _| false)
}

pub(super) fn argument_upper_bound_with(
    program: &MirProgram,
    routine: &MirRoutine,
    callee: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    call: &MirOp,
    values: &MirMachineValueAvailability,
    site: MirSite,
    argument: u16,
    same_word: &dyn Fn(MirSite, &[MirMem; 2], [MirParamLane; 2]) -> bool,
) -> Option<u16> {
    let MirOp::Call { args, .. } = call else {
        return None;
    };
    let lanes = crate::mir6502::abi::canonical_call_lanes(callee, args).ok()?;
    crate::mir6502::abi::validate_direct_call_result(callee, call).ok()?;
    if let Some(value) = crate::mir6502::runtime_contracts::buffers::argument_word(
        program,
        call,
        argument,
        Some((values, site)),
    ) {
        return Some(value);
    }
    let n = usize::from(argument);
    let argument_cell = |lane: MirParamLane| {
        let value = match lane {
            MirParamLane::Reg(reg) => values.register_at(site, reg),
            MirParamLane::ZeroPage(slot) => values.fixed_zero_page_value_at(site, slot),
        }
        .ok()??;
        let MirMachineValue::DirectMem(mem) = value else {
            return None;
        };
        physical_cell(routine, known, &mem)
    };
    let argument_lanes = [*lanes.get(n)?, *lanes.get(n + 1)?];
    let MirSite::Op { block, op_index } = site else {
        return None;
    };
    let cfg = MirCfg::from_routine(routine).ok()?;
    if cfg.entry() == Some(block) {
        return None;
    }
    let mut predecessors = cfg.predecessors(block).iter().copied();
    let guard_id = predecessors.next()?;
    if guard_id == block || predecessors.next().is_some() {
        return None;
    }
    let guard = routine.blocks.get(cfg.block_index(guard_id)?)?;
    let (limit, word, compare) = guard_upper_bound(routine, known, guard, block, values)?;
    if !argument_lanes.into_iter().zip(&word)
        .all(|(lane, cell)| argument_cell(lane).as_ref() == Some(cell))
        && !same_word(compare, &word, argument_lanes)
    {
        return None;
    }
    let body = routine.blocks.get(cfg.block_index(block)?)?;
    let mut writes = MirKnownMemoryWrites::exact();
    for op in body.ops.get(..op_index)? {
        // The bound applies to the compared word at the branch. A call or
        // intervening alias can invalidate it before the outgoing staging.
        if matches!(
            op,
            MirOp::Call { .. } | MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. }
        ) {
            return None;
        }
        summarize_op_writes(op, routine, known, &mut writes);
    }
    let MirKnownMemoryWrites::Exact(writes) = writes else {
        return None;
    };
    let addresses = ObjectAddressControl::for_home_placement(program);
    let inline = |cell: &MirMem| addresses.compiler_controls_address(routine.id, cell);
    word.iter()
        .all(|cell| {
            writes.iter().all(|write| match cell {
                MirMem::FixedZeroPage(slot) => {
                    !known.fixed_storage.may_overlap_zp(write, *slot)
                        || inline(write)
                        || matches!(write, MirMem::Spill { .. })
                }
                _ if inline(cell) => {
                    (inline(write) && write != cell)
                        || matches!(write, MirMem::Spill { .. })
                        || known
                            .fixed_storage
                            .address(write)
                            .is_some_and(|a| a < 0x100)
                        || known.fixed_storage.is_ordinary_image_byte(write)
                }
                _ => false,
            })
        })
        .then_some(limit)
}

/// The unsigned word comparison emits CMP on the low bytes followed by SBC
/// on the high bytes. The carry-set edge admits value <= the word constant.
fn guard_upper_bound(
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    guard: &crate::mir6502::ir::MirBlock,
    successor: crate::mir6502::ir::MirBlockId,
    values: &MirMachineValueAvailability,
) -> Option<(u16, [MirMem; 2], MirSite)> {
    let MirTerminator::Branch {
        cond: MirCond::FlagTest(flag),
        then_edge,
        else_edge,
    } = &guard.terminator
    else {
        return None;
    };
    let (pass, fail) = match flag {
        MirFlagTest::CSet => (then_edge, else_edge),
        MirFlagTest::CClear => (else_edge, then_edge),
        _ => return None,
    };
    if pass.target != successor || fail.target == successor || !pass.args.is_empty() {
        return None;
    }
    let [
        ..,
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(lo),
            width: MirWidth::Byte,
            signed: false,
        },
        MirOp::Binary {
            dst: MirDef::Reg(MirReg::A),
            op: MirBinaryOp::Sub,
            left: MirValue::ConstU8(hi_const),
            right: MirValue::PointerCell(hi),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::FromPrevious),
            ..
        },
    ] = guard.ops.as_slice()
    else {
        return None;
    };
    let word = [
        physical_cell(routine, known, lo)?,
        physical_cell(routine, known, hi)?,
    ];
    let low_compare = MirSite::Op {
        block: guard.id,
        op_index: guard.ops.len() - 2,
    };
    let MirMachineValue::ConstU8(lo_const) = values.accumulator_at(low_compare).ok()?? else {
        return None;
    };
    Some((u16::from_le_bytes([lo_const, *hi_const]), word, low_compare))
}
