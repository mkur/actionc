//! Replace complete small snapshots at their original transfer point.
//! Discovery reads a single verified pre-home input. The output is speculative
//! until the linked images have passed the layout and cost checks.
use super::{copies, copy_values, temp_widths, tiny_fills};
use crate::mir6502::{
    Mir6502Config,
    analysis::{
        cfg::MirCfg,
        effects::classify_op,
        sites::MirSite,
        use_def::{MirTempLane, MirTempUseDefIndex},
    },
    ir::*,
};
use crate::nir::LocalId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Changes {
    fills: usize,
    transfers: usize,
    blocks: BTreeSet<MirBlockId>,
    cells: BTreeSet<LocalId>,
}

#[derive(Default)]
struct Batch {
    changes: BTreeMap<RoutineId, Changes>,
}

fn slot(r: &MirRoutine, id: LocalId) -> Option<&MirStorageSlot> {
    r.frame
        .locals
        .iter()
        .find(|s| s.base == MirStorageBase::Local(id) && s.offset == 0)
}

fn global(p: &MirProgram, mem: &MirMem, size: u16) -> Option<MirMem> {
    let MirMem::Global { id, offset } = mem else {
        return None;
    };
    let g = p.globals.iter().find(|g| g.id == *id)?;
    if !matches!(g.backing, MirGlobalBacking::Ordinary { .. })
        || offset.checked_add(size)? > g.storage_size
        || !matches!(
            g.init,
            None | Some(
                MirGlobalInit::Bytes { mutable: true, .. }
                    | MirGlobalInit::ZeroFill { mutable: true, .. }
            )
        )
    {
        return None;
    }
    Some(mem.clone())
}

fn word_def(
    defs: &MirTempUseDefIndex,
    block: MirBlockId,
    before: usize,
    value: &MirValue,
) -> Option<usize> {
    let MirValue::Def(MirDef::VTemp(temp)) = value else {
        return None;
    };
    let site = |byte| {
        Some(
            defs.unique_definition(MirTempLane { temp: *temp, byte })?
                .site,
        )
    };
    let MirSite::Op {
        block: id,
        op_index,
    } = site(0)?
    else {
        return None;
    };
    (block == id && op_index < before && site(1) == site(0)).then_some(op_index)
}

struct Transfer {
    capture: LocalId,
    pointer: Option<LocalId>,
    fill_pointer: Option<LocalId>,
    first: usize,
    stores: Vec<MirOp>,
}

/// A saved destination is reloaded from the exact word written at the
/// beginning of this interval. Both cells are bounded ordinary frame slots.
fn transfer(
    p: &MirProgram,
    r: &MirRoutine,
    bi: usize,
    at: usize,
    defs: &MirTempUseDefIndex,
    cfg: &MirCfg,
    widths: &BTreeMap<MirTempId, MirWidth>,
) -> Option<Transfer> {
    let b = &r.blocks[bi];
    let MirOp::CopyBytes {
        destination,
        source: MirAddr::Direct(MirMem::Local { id, offset: 0 }),
        size: size @ 1..=8,
        source_volatile: false,
        destination_volatile: false,
    } = &b.ops[at]
    else {
        return None;
    };
    let capture = slot(r, *id)?;
    if capture.purpose != MirStoragePurpose::AggregateCapture || capture.storage_size != *size {
        return None;
    }
    let mut first = at;
    let mut pointer = None;
    let mut save = None;
    let target = match destination {
        MirAddr::Direct(mem) => global(p, mem, *size)?,
        MirAddr::Deref { ptr, offset } => {
            let mut def = word_def(defs, b.id, at, ptr)?;
            if let MirOp::Load {
                src:
                    MirAddr::Direct(MirMem::Local {
                        id: cell,
                        offset: 0,
                    }),
                width: MirWidth::Word,
                ..
            } = &b.ops[def]
            {
                let s = slot(r, *cell)?;
                if *cell == *id
                    || s.storage_size != 2
                    || s.scalar_width != Some(MirWidth::Word)
                    || s.init.is_some()
                {
                    return None;
                }
                let saved = (at.saturating_sub(64)..def).rev().find(|&i| {
                    matches!(&b.ops[i],
                    MirOp::Store{dst:MirAddr::Direct(MirMem::Local{id,..}),..} if id==cell)
                })?;
                let MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Local { offset: 0, .. }),
                    src,
                    width: MirWidth::Word,
                } = &b.ops[saved]
                else {
                    return None;
                };
                def = word_def(defs, b.id, saved, src)?;
                pointer = Some(*cell);
                save = Some(saved);
            }
            let MirOp::LeaAddr {
                target: MirMem::Global { id, offset: base },
                width: MirWidth::Word,
                ..
            } = &b.ops[def]
            else {
                return None;
            };
            first = def;
            global(
                p,
                &MirMem::Global {
                    id: *id,
                    offset: base.checked_add(*offset)?,
                },
                *size,
            )?
        }
        _ => return None,
    };
    if at - first > 64 {
        return None;
    }
    // Require coverage here even though ordinary copy forwarding can walk
    // through unique predecessors. A missing lane must never imply zero.
    let mut mask = 0u16;
    let mut fill_pointer = None;
    for i in (at.saturating_sub(64)..at).rev() {
        let op = &b.ops[i];
        if let MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local { id: local, offset }),
            width,
            ..
        } = op
        {
            if local == id {
                let n = if *width == MirWidth::Word { 2 } else { 1 };
                if offset.checked_add(n)? > *size {
                    return None;
                }
                mask |= ((1 << n) - 1) << offset;
            } else if Some(i) != save {
                // A singleton fill may save its own address into a *different*
                // ordinary local word before writing the capture.
                let s = slot(r, *local)?;
                if Some(*local) == pointer
                    || *offset != 0
                    || *width != MirWidth::Word
                    || s.storage_size != 2
                    || s.scalar_width != Some(MirWidth::Word)
                    || s.init.is_some()
                    || fill_pointer.replace(*local).is_some()
                {
                    return None;
                }
                let MirOp::Store { src, .. } = op else {
                    unreachable!()
                };
                let moved = word_def(defs, b.id, i, src)?;
                let MirOp::Move { src, .. } = &b.ops[moved] else {
                    return None;
                };
                let address = word_def(defs, b.id, moved, src)?;
                if !matches!(&b.ops[address],MirOp::LeaAddr{target:MirMem::Local{id:target,..},..} if target==id)
                {
                    return None;
                }
            }
        } else {
            // No call, volatile, indirect access, machine input, or helper
            // can intervene between capturing the destination and publishing.
            match op {
                MirOp::LeaAddr { .. }
                | MirOp::Move { .. }
                | MirOp::Load {
                    src: MirAddr::Direct(MirMem::Local { .. } | MirMem::Param { .. }),
                    ..
                }
                | MirOp::Binary {
                    op: MirBinaryOp::Add | MirBinaryOp::Sub,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                    ..
                } => {}
                MirOp::Load {
                    src: MirAddr::Direct(m @ MirMem::Global { .. }),
                    width,
                    ..
                } => {
                    global(p, m, if *width == MirWidth::Word { 2 } else { 1 })?;
                }
                _ => return None,
            }
            let e = classify_op(op);
            if e.machine.register_reads != MirRegisterSet::default()
                || e.memory.indirect_reads
                || e.memory.blocks_motion()
            {
                return None;
            }
        }
        if mask == (1 << *size) - 1 && i <= first {
            let bytes = copy_values::captured_bytes(r, cfg, defs, widths, bi, at, *id, 0, *size)?;
            return Some(Transfer {
                capture: *id,
                fill_pointer,
                pointer,
                first: i,
                stores: copies::copy_captured_values(&MirAddr::Direct(target), &bytes)?,
            });
        }
    }
    None
}

fn candidates(p: &MirProgram, config: &Mir6502Config) -> Option<(MirProgram, Batch)> {
    if !config.enable_peepholes {
        return None;
    }
    let mut batch = Batch::default();
    let mut trial = None;
    for (ri, source) in p.routines.iter().enumerate() {
        if !matches!(
            source.abi,
            MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry
        ) {
            continue;
        }
        let mut r = None;
        let mut changes = Changes::default();
        if config.enable_tiny_constant_fills {
            let mut index = None;
            for (bi, b) in source.blocks.iter().enumerate() {
                for (i, op) in b.ops.iter().enumerate() {
                    if !matches!(
                        op,
                        MirOp::Store {
                            dst: MirAddr::ComputedIndex {
                                index: MirValue::ConstU8(_) | MirValue::ConstU16(_),
                                elem_size: 1,
                                ..
                            },
                            width: MirWidth::Byte,
                            ..
                        }
                    ) {
                        continue;
                    }
                    let defs =
                        index.get_or_insert_with(|| MirTempUseDefIndex::from_routine(source));
                    if let Some(store) = tiny_fills::singleton(source, b, i, defs) {
                        r.get_or_insert_with(|| source.clone()).blocks[bi].ops[i] = store;
                        changes.fills += 1;
                        changes.blocks.insert(b.id);
                    }
                }
            }
        }
        let current = r.as_ref().unwrap_or(source);
        if config.enable_copy_value_forwarding
            && current.frame.locals.iter().any(|s| {
                s.purpose == MirStoragePurpose::AggregateCapture
                    && (1..=8).contains(&s.storage_size)
            })
        {
            let cfg = MirCfg::from_routine(current).ok()?;
            let defs = MirTempUseDefIndex::from_routine(current);
            let widths = temp_widths::collect_routine_temp_widths(current);
            let mut plans = vec![];
            for (bi, b) in current.blocks.iter().enumerate() {
                let mut next = 0;
                for at in 0..b.ops.len() {
                    if let Some(plan) = transfer(p, current, bi, at, &defs, &cfg, &widths)
                        && plan.first >= next
                        && !matches!(
                            b.ops[at],
                            MirOp::CopyBytes {
                                destination: MirAddr::Direct(_),
                                ..
                            }
                        )
                    {
                        next = at + 1;
                        changes.blocks.insert(b.id);
                        plans.push((bi, at, plan));
                    }
                }
            }
            changes.transfers = plans.len();
            for (bi, at, plan) in plans.into_iter().rev() {
                changes.cells.insert(plan.capture);
                changes.cells.extend(plan.pointer);
                changes.cells.extend(plan.fill_pointer);
                r.get_or_insert_with(|| source.clone()).blocks[bi]
                    .ops
                    .splice(at..=at, plan.stores);
            }
        }
        if let Some(r) = r {
            trial.get_or_insert_with(|| p.clone()).routines[ri] = r;
            batch.changes.insert(source.id, changes);
        }
    }
    Some((trial?, batch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mir6502, nir,
        semantic::{self, SemanticOptions},
    };
    const SOURCE: &str = "TYPE Choice=VARIANT [Empty Found [BYTE value]]
        TYPE Box=[BYTE guard Choice item BYTE pad]
        Box result
        PROC Clear() result.item=Choice.Empty RETURN
        PROC Fill(BYTE amount) result.item=Choice.Found(amount-1) RETURN
        PROC Main() Clear() Fill(42) RETURN";
    fn input(text: &str, opt: bool) -> nir::NirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
        let m = semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
        let raw = nir::lower_program(&semantic::ir::lower_program(&ast, &m));
        if opt {
            nir::optimize_program(&raw).unwrap()
        } else {
            raw
        }
    }
    #[test]
    fn direct_bytes_follow_payload_evaluation() {
        for opt in [false, true] {
            let original = mir6502::lower_program(&input(SOURCE, opt)).unwrap();
            let config = Mir6502Config::optimized();
            let (changed, batch) = candidates(&original, &config).unwrap();
            mir6502::verify_program(&changed, MirPhase::PreMaterialization).unwrap();
            assert_eq!(batch.changes.len(), 2);
            for (i, c) in batch.changes.values().enumerate() {
                assert_eq!(c.fills, usize::from(i == 0));
                assert_eq!(c.transfers, 1, "{i}, {opt}");
                let ops = &changed.routines[i].blocks[0].ops;
                let final_bytes = &ops[ops.len() - 2..];
                for (j, op) in final_bytes.iter().enumerate() {
                    assert!(
                        matches!(op,MirOp::Store{dst:MirAddr::Direct(MirMem::Global{offset,..}),width:MirWidth::Byte,..} if usize::from(*offset)==1+j)
                    );
                }
                assert!(
                    matches!(
                        &final_bytes[1],
                        MirOp::Store {
                            src: MirValue::ConstU8(0),
                            ..
                        }
                    ) == (i == 0)
                );
                assert_eq!(
                    ops.iter()
                        .filter(|op| matches!(op, MirOp::Binary { .. }))
                        .count(),
                    i
                );
            }
            assert!(candidates(&changed, &config).is_none());
        }
    }

    #[test]
    fn reject_unsafe_or_incomplete_transfers() {
        let src = mir6502::lower_program(&input(SOURCE, true)).unwrap();
        let config = Mir6502Config {
            enable_tiny_constant_fills: false,
            ..Mir6502Config::optimized()
        };
        for mode in 0..7 {
            let mut p = src.clone();
            let b = &mut p.routines[1].blocks[0];
            let end = b.ops.len() - 1;
            let MirOp::CopyBytes {
                size,
                source_volatile,
                destination_volatile,
                ..
            } = &mut b.ops[end]
            else {
                panic!()
            };
            match mode {
                0 => *size = 1,
                1 => *source_volatile = true,
                2 => *destination_volatile = true,
                3 => {
                    b.ops.remove(end - 2);
                }
                4 => {
                    let mut save = b.ops[1].clone();
                    if let MirOp::Store { width, .. } = &mut save {
                        *width = MirWidth::Byte
                    };
                    b.ops.insert(end - 1, save);
                }
                5 => p.globals.last_mut().unwrap().backing = MirGlobalBacking::Absolute(0xd000),
                _ => p.globals.last_mut().unwrap().storage_size = 2,
            }
            assert!(candidates(&p, &config).is_none(), "{mode}");
        }
    }
}
