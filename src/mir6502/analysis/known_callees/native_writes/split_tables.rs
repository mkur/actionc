//! Coherent pointer loads from two ordinary byte tables. Use the same
//! private-object rule as a load of an interleaved program-data word.
use super::*;
use crate::mir6502::ir::{MirBlockId, MirGlobalInit, MirRoutineAbi};
use crate::mir6502::standalone::{
    visit_data_image_storage, visit_global_init_storage, visit_op_storage,
    visit_storage_init_storage, visit_terminator_storage,
};
use crate::nir::SymbolId;

#[derive(Clone, Copy)]
pub(super) struct TableByte {
    table: SymbolId,
    block: MirBlockId,
    op: usize,
    index: MirReg,
}

impl TableByte {
    pub(super) fn read(address: &MirAddr, block: MirBlockId, op: usize) -> Option<Self> {
        let (table, index) = indexed_table(address)?;
        Some(Self {
            table,
            block,
            op,
            index,
        })
    }
}

fn indexed_table(address: &MirAddr) -> Option<(SymbolId, MirReg)> {
    let (base, index) = match address {
        MirAddr::AbsoluteIndexedX { base } => (base, MirReg::X),
        MirAddr::AbsoluteIndexedY { base } => (base, MirReg::Y),
        _ => return None,
    };
    let MirMem::Global { id, offset: 0 } = base else {
        return None;
    };
    Some((*id, index))
}

pub(super) fn is_program_word(
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    lanes: [u8; 2],
) -> bool {
    let [Some(Origin::TableByte(low)), Some(Origin::TableByte(high))] = lanes.map(|lane| {
        origin(
            TracePurpose::Preservation,
            program,
            routine,
            known,
            site,
            Lane::Cell(MirMem::FixedZeroPage(MirFixedZpSlot(lane))),
        )
    }) else {
        return false;
    };
    if low.block != high.block || low.table == high.table || !known.fixed_storage.image_above_zp() {
        return false;
    }
    let [a, b] = [low.table, high.table].map(|id| {
        let table = program.globals.iter().find(|g| g.id == id)?;
        let Some(MirGlobalInit::ZeroFill {
            array: Some(array), ..
        }) = &table.init
        else {
            return None;
        };
        let len = array.length?;
        (matches!(table.backing, MirGlobalBacking::Ordinary { .. })
            && array.elem_size == 1
            && !array.pointer_backed
            && array.address_initializer.is_none()
            && len > 0
            && len == table.storage_size)
            .then_some(len)
    });
    if a.is_none() || a != b {
        return false;
    }
    let Some(block) = routine.blocks.iter().find(|b| b.id == low.block) else {
        return false;
    };
    let (first, second) = if low.op < high.op {
        (low, high)
    } else {
        (high, low)
    };
    let between = &block.ops[first.op + 1..second.op];
    if between.iter().any(|op| {
        let memory = classify_op(op).memory;
        memory.indirect_writes
            || memory.opaque
            || !matches!(memory.structured_writes, MirMemoryEffect::None)
            || memory.direct_writes.iter().any(|range| {
                known
                    .fixed_storage
                    .address(&range.base)
                    .is_none_or(|start| u32::from(start) + u32::from(range.bytes) > 256)
            })
    }) {
        return false;
    }
    let same_index_register = first.index == second.index
        && block.ops[first.op..second.op]
            .iter()
            .all(|op| !classify_op(op).may_clobber_reg_compat(first.index));
    let same_index = same_index_register || {
        let first_load = first.op.checked_sub(1).and_then(|i| block.ops.get(i));
        let second_load = second.op.checked_sub(1).and_then(|i| block.ops.get(i));
        match (first_load, second_load) {
            (
                Some(MirOp::Load {
                    dst: MirDef::Reg(left),
                    src: MirAddr::Direct(a),
                    width: MirWidth::Byte,
                }),
                Some(MirOp::Load {
                    dst: MirDef::Reg(right),
                    src: MirAddr::Direct(b),
                    width: MirWidth::Byte,
                }),
            ) if *left == first.index && *right == second.index && a == b => {
                let Some(cell) = physical_cell(routine, known, a) else {
                    return false;
                };
                between.iter().all(|op| {
                    let mut writes = MirKnownMemoryWrites::exact();
                    summarize_op_writes(op, routine, known, &mut writes);
                    !writes.may_write_mem(&cell, &known.fixed_storage)
                })
            }
            _ => false,
        }
    };
    same_index && paired_producer(program, known, low.table, high.table)
}

// Before loop cleanup the same index may be reloaded for each store.
// Only a resident local is disjoint from both ordinary tables by construction.
fn stored_lane(
    ops: &[MirOp],
    table: SymbolId,
) -> Option<(&MirMem, MirReg, Option<&MirMem>, &[MirOp])> {
    let [
        MirOp::Load {
            dst: MirDef::Reg(value),
            src: MirAddr::Direct(source),
            width: MirWidth::Byte,
        },
        rest @ ..,
    ] = ops
    else {
        return None;
    };
    let (reload, rest) = match rest {
        [
            MirOp::Load {
                dst: MirDef::Reg(r),
                src: MirAddr::Direct(i @ MirMem::Local { .. }),
                width: MirWidth::Byte,
            },
            tail @ ..,
        ] => (Some((r, i)), tail),
        _ => (None, rest),
    };
    let [
        MirOp::Store {
            dst,
            src: MirValue::Def(MirDef::Reg(s)),
            width: MirWidth::Byte,
        },
        tail @ ..,
    ] = rest
    else {
        return None;
    };
    let (target, index) = indexed_table(dst)?;
    if *value != *s
        || *value == index
        || table != target
        || reload.is_some_and(|(r, _)| *r != index)
    {
        return None;
    }
    Some((source, index, reload.map(|(_, i)| i), tail))
}

fn paired_producer(
    program: &MirProgram,
    known: &MirKnownCalleeSummaries,
    low: SymbolId,
    high: SymbolId,
) -> bool {
    let table =
        |mem: &MirMem| matches!(mem, MirMem::Global { id, .. } if *id == low || *id == high);
    if program.globals.iter().any(|g| matches!(g.backing, MirGlobalBacking::Alias { target, .. } if target == low || target == high)) {
        return false;
    }
    let mut globals = BTreeSet::new();
    let mut statics = BTreeSet::new();
    for static_data in &program.statics {
        visit_data_image_storage(&static_data.image, &mut globals, &mut statics);
    }
    for init in program.globals.iter().filter_map(|g| g.init.as_ref()) {
        visit_global_init_storage(init, &mut globals, &mut statics);
    }
    for init in program
        .routines
        .iter()
        .flat_map(|r| r.frame.params.iter().chain(&r.frame.locals))
        .filter_map(|slot| slot.init.as_ref())
    {
        visit_storage_init_storage(init, &mut globals, &mut statics);
    }
    let mentions_table =
        |globals: &BTreeSet<SymbolId>| globals.contains(&low) || globals.contains(&high);
    if mentions_table(&globals) {
        return false;
    }
    let mut paired = false;
    for routine in &program.routines {
        for block in &routine.blocks {
            let mut ops = block.ops.as_slice();
            while let [op, remaining @ ..] = ops {
                if let Some((lo, index, reload, tail)) = stored_lane(ops, low)
                    && let Some((hi, other, again, tail)) = stored_lane(tail, high)
                    && index == other
                    && reload == again
                    && reload.is_none_or(|mem| {
                        matches!(
                            routine.frame.object_lane(mem, 0),
                            Some(MirParamLane::ZeroPage(_))
                        )
                    })
                {
                    let Some(word) = local_word(routine, lo, hi) else {
                        return false;
                    };
                    if paired
                        || routine.abi != MirRoutineAbi::Action
                        || !routine.frame.params.is_empty()
                        || has_literal_definition(routine, known, [lo, hi], word)
                    {
                        return false;
                    }
                    paired = true;
                    ops = tail;
                    continue;
                }
                if let MirOp::MachineBlock { id, .. } = op {
                    let Some(machine) = program.machine_blocks.iter().find(|m| m.id == *id) else {
                        return false;
                    };
                    if machine.items.iter().any(|item| match item {
                        MirMachineItem::Relocation {
                            target: crate::mir6502::ir::MirInlineAsmTarget::Memory(mem),
                            ..
                        } => table(mem),
                        MirMachineItem::Name(name)
                        | MirMachineItem::AddressByte { name, .. }
                        | MirMachineItem::AddressExpr {
                            atom: crate::mir6502::ir::MirMachineAtom::Name(name),
                            ..
                        } => resolve_machine_storage(name, 0, routine, program)
                            .is_some_and(|m| table(&m)),
                        _ => false,
                    }) {
                        return false;
                    }
                }
                if !matches!(
                    op,
                    MirOp::Load {
                        src: MirAddr::AbsoluteIndexedX { .. } | MirAddr::AbsoluteIndexedY { .. },
                        width: MirWidth::Byte,
                        ..
                    }
                ) {
                    globals.clear();
                    statics.clear();
                    visit_op_storage(op, &mut globals, &mut statics);
                    if mentions_table(&globals) {
                        return false;
                    }
                }
                ops = remaining;
            }
            globals.clear();
            statics.clear();
            visit_terminator_storage(&block.terminator, &mut globals, &mut statics);
            if mentions_table(&globals) {
                return false;
            }
        }
    }
    paired
}

fn local_word(routine: &MirRoutine, low: &MirMem, high: &MirMem) -> Option<crate::nir::LocalId> {
    let MirMem::Local { id: lo, offset: 0 } = *low else {
        return None;
    };
    let locals = &routine.frame.locals;
    let Some(first) = locals
        .iter()
        .position(|s| s.base == MirStorageBase::Local(lo))
    else {
        return None;
    };
    let slot = &locals[first];
    if slot.init.is_some() || !routine.frame.inline_local(lo) {
        return None;
    }
    if slot.scalar_width == Some(MirWidth::Word) {
        return (slot.offset == 0
            && slot.storage_size == 2
            && *high == (MirMem::Local { id: lo, offset: 1 }))
        .then_some(lo);
    }
    let MirMem::Local { id: hi, offset: 0 } = *high else {
        return None;
    };
    if slot.storage_size != 1
        || slot.offset != 0
        || !routine.frame.inline_local(hi)
        || !locals[first + 1..]
            .iter()
            .find(|s| matches!(s.base, MirStorageBase::Local(_)))
            .is_some_and(|s| {
                s.base == MirStorageBase::Local(hi)
                    && s.storage_size == 1
                    && s.offset == 0
                    && s.init.is_none()
            })
    {
        return None;
    }
    locals.iter().find_map(|s| match s.base {
        MirStorageBase::LocalAlias { id, target }
            if target == lo
                && s.offset == 0
                && s.scalar_width == Some(MirWidth::Word)
                && s.init.is_none() =>
        {
            Some(id)
        }
        _ => None,
    })
}

// Keep the numeric fallback for an explicit address in the producer. The
// program-data exception applies to a word carried through native storage.
fn has_literal_definition(
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    lanes: [&MirMem; 2],
    word: crate::nir::LocalId,
) -> bool {
    let Ok(cfg) = MirCfg::from_routine(routine) else {
        return true;
    };
    let values = std::cell::LazyCell::new(|| {
        MirMachineValueAvailability::analyze_with_known_callees(routine, &cfg, known)
    });
    for block in &routine.blocks {
        for (op_index, op) in block.ops.iter().enumerate() {
            let MirOp::Store {
                dst: MirAddr::Direct(dst),
                src,
                ..
            } = op
            else {
                continue;
            };
            if !lanes.contains(&dst) && !matches!(dst, MirMem::Local { id, .. } if *id == word) {
                continue;
            }
            match src {
                MirValue::ConstU8(_) | MirValue::ConstU16(_) => return true,
                MirValue::Def(MirDef::Reg(reg))
                    if matches!(
                        values.register_at(
                            MirSite::Op {
                                block: block.id,
                                op_index
                            },
                            *reg
                        ),
                        Ok(Some(MirMachineValue::ConstU8(_)))
                    ) =>
                {
                    return true;
                }
                _ => {}
            }
        }
    }
    false
}
