//! A checked row pointer and a packed byte index. All sites refer to
//! the original rotated routine, before its column is assigned to Y.
use super::*;
use crate::runtime::Runtime;
use std::ops::Range;

#[derive(Debug)]
pub(in crate::mir6502) struct Rows {
    pub setup: MirBlockId,
    pub row_test: MirBlockId,
    pub exit: MirBlockId,
    pub rows: u8,
    pub row: MirMem,
    pub bound: u8,
    pub index: MirMem,
    pub start: MirMem,
    pub tables: [MirMem; 2],
    pub locals: [MirMem; 2],
    pub scratch: Option<MirMem>,
    pub reorder: bool,
    pub row_clobber: bool,
}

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
fn store(op: &MirOp) -> Option<&MirMem> {
    match op {
        MirOp::Store {
            dst: MirAddr::Direct(m),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Some(m),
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

fn logic(op: &MirOp, kind: MirBinaryOp, local: &MirMem) -> bool {
    matches!(op, MirOp::Binary {
        op, dst: MirDef::Reg(MirReg::A), left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(m), width: MirWidth::Byte, carry_in: None,
        carry_out: MirCarryOut::Ignore,
    } if *op == kind && m == local)
}

// Both comparisons are unsigned on the same live A. Require an exact
// branch producer and a single path from entry to the word copy.
fn guard(block: &MirBlock, reject: MirFlagTest) -> Option<(u8, MirBlockId, MirBlockId)> {
    let MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Lt,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(page),
        width: MirWidth::Byte,
        signed: false,
    } = block.ops.last()?
    else {
        return None;
    };
    let MirTerminator::Branch {
        cond,
        then_edge,
        else_edge,
    } = &block.terminator
    else {
        return None;
    };
    (block.params.is_empty()
        && then_edge.args.is_empty()
        && else_edge.args.is_empty()
        && branch_flag_test(block, cond, block.ops.len() - 1)? == reject)
        .then_some((*page, then_edge.target, else_edge.target))
}

fn checked_pages(
    r: &MirRoutine,
    cfg: &MirCfg,
    setup: MirBlockId,
    high: &MirMem,
) -> Option<(u8, u8)> {
    let first = block_by_id(r, cfg.entry()?)?;
    let (lo, reject, next) = guard(first, MirFlagTest::CClear)?;
    let second = block_by_id(r, next)?;
    let (hi, other, accepted) = guard(second, MirFlagTest::CSet)?;
    let ret = block_by_id(r, reject)?;
    (first.ops.len() == 2
        && load(&first.ops[0], MirReg::A)? == high
        && second.ops.len() == 1
        && accepted == setup
        && reject == other
        && ret.ops.is_empty()
        && ret.terminator == MirTerminator::Return
        && cfg.predecessors(first.id).is_empty()
        && cfg.predecessors(next) == &BTreeSet::from([first.id])
        && cfg.predecessors(setup) == &BTreeSet::from([next])
        && lo < hi)
        .then_some((lo, hi))
}

fn bitmap(
    map: &MirPhysicalMemory,
    pages: (u8, u8),
    rows: u8,
    step: u8,
    width: u8,
) -> Option<Range<u16>> {
    let start = u16::from(pages.0) << 8;
    let end = (u32::from(pages.1) << 8)
        .checked_add(u32::from(rows.checked_sub(1)?) * u32::from(step))?
        .checked_add(u32::from(width.checked_sub(1)?))?;
    // The guard is page-aligned. Even wrong-page reads on a carry
    // are inside this span. The final row advance is not a read.
    map.retention_ram_range(start, end)
        .then_some(start..u16::try_from(end).ok()?)
}

fn linked_ram(map: &MirPhysicalMemory, runtime: Runtime, span: Range<u16>) -> bool {
    if map.retention_ram_range(span.start, u32::from(span.end)) {
        return true;
    }
    runtime == Runtime::Standalone
        && span.start >= 0x400
        && span.end <= 0xa000
        && map
            .program_image
            .as_ref()
            .is_some_and(|image| image.start <= span.start && span.end <= image.end)
        && span.into_iter().all(|a| map.execution_disjoint(a))
}

fn global(
    map: &MirPhysicalMemory,
    runtime: Runtime,
    id: RoutineId,
    m: &MirMem,
    size: u16,
) -> Option<Range<u16>> {
    let base = map.address(id, m)?;
    let end = base.checked_add(size)?;
    if !map.contains_ordinary_global_range(m, base, size) {
        return None;
    }
    // Absolute indexed reads can touch the low end of the base page on
    // carry, outside the declaration. Check RAM there independently.
    let first = if size == 256 { base & 0xff00 } else { base };
    linked_ram(map, runtime, first..end).then_some(first..end)
}

pub(in crate::mir6502) fn analyze(
    r: &MirRoutine,
    cfg: &MirCfg,
    l: &RotatedLoop,
    homes: &CounterHomes,
    map: &MirPhysicalMemory,
) -> Option<Rows> {
    if l.initial != 0 || l.arms.is_some() {
        return None;
    }
    let body = &block_by_id(r, l.body)?.ops;
    let [idx, m, sm, p, sp, rest @ ..] = body.as_slice() else {
        return None;
    };
    let index = load(idx, MirReg::Y)?;
    let locals = [store(sm)?.clone(), store(sp)?.clone()];
    let tables = [table(m)?.clone(), table(p)?.clone()];
    let [stage @ .., read, and, or, write, inc, _] = rest else {
        return None;
    };
    let scratch = match stage {
        [col] if load(col, MirReg::Y)? == &l.induction => None,
        [
            col,
            save,
            MirOp::Move {
                dst: MirDef::Reg(MirReg::Y),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if load(col, MirReg::A)? == &l.induction
            && matches!(store(save)?, MirMem::ZeroPage(_)) =>
        {
            Some(store(save)?.clone())
        }
        _ => return None,
    };
    let MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::FixedIndirectIndexedY { zp },
        width: MirWidth::Byte,
    } = read
    else {
        return None;
    };
    if !logic(and, MirBinaryOp::And, &locals[0])
        || !logic(or, MirBinaryOp::Or, &locals[1])
        || !matches!(write, MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { zp: out },
            src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte,
        } if out == zp)
        || !matches!(inc, MirOp::UpdateMem {
            op: MirUpdateOp::Inc, mem, width: MirWidth::Byte,
        } if mem == index)
    {
        return None;
    }

    let col_init = block_by_id(r, l.preheader)?;
    let advance = block_by_id(r, l.exit)?;
    let [
        MirOp::AddByteToWordMem {
            low: crate::mir6502::MirWordLowInput::Memory,
            mem: ptr,
            value: MirValue::ConstU8(step),
        },
        between @ ..,
        _,
    ] = advance.ops.as_slice()
    else {
        return None;
    };
    // A row-local X definition can stay between the final store and
    // the next reload. It rules out a continuous register lifetime.
    let row_clobber = match between {
        [] => false,
        [
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                width: MirWidth::Byte,
                ..
            },
        ] => true,
        _ => return None,
    };
    let MirTerminator::Jump(edge) = &advance.terminator else {
        return None;
    };
    let test = block_by_id(r, edge.target)?;
    let (row, cmp) = header_compare(test)?;
    let (MirCountDirection::Ascending, back, exit, bound, false) = compare_loop_edges(test, cmp)?
    else {
        return None;
    };
    if back != l.preheader
        || col_init.ops.len() != 2
        || !col_init.params.is_empty()
        || !advance.params.is_empty()
        || !test.params.is_empty()
        || !matches!(
            test.ops[1],
            MirOp::Compare {
                dst: MirCondDest::Flags,
                ..
            }
        )
        || latch_update(advance, test.id, &row)? != (MirCountDirection::Ascending, 1)
        || cfg.predecessors(test.id) != &BTreeSet::from([advance.id])
        || cfg.predecessors(exit) != &BTreeSet::from([test.id])
        || cfg.predecessors(back).len() != 2
    {
        return None;
    }
    let setup = block_by_id(
        r,
        *cfg.predecessors(back).iter().find(|&&id| id != test.id)?,
    )?;
    let [lo, sl, hi, sh, source, save, _, _] = setup.ops.as_slice() else {
        return None;
    };
    let rows =
        u8::try_from(bound.checked_sub(byte_constant(&preheader_initial(setup, back, &row)?)?)?)
            .ok()?;
    let start = load(source, MirReg::A)?;
    let low = load(lo, MirReg::A)?;
    let high = load(hi, MirReg::A)?;
    let MirMem::Global { id, offset: 0 } = low else {
        return None;
    };
    let MirMem::Local {
        id: dest,
        offset: 0,
    } = ptr
    else {
        return None;
    };
    if ![&setup.ops[6], &col_init.ops[0]].into_iter().all(|op| {
        matches!(
            op,
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte,
                ..
            }
        )
    }) || !setup.params.is_empty()
        || rows == 0
        || store(save)? != index
        || *high != (MirMem::Global { id: *id, offset: 1 })
        || store(sl)? != ptr
        || *store(sh)?
            != (MirMem::Local {
                id: *dest,
                offset: 1,
            })
        || r.frame.object_pointer_pair(ptr)? != *zp
    {
        return None;
    }
    // Trip count and exit-state restoration both depend on an ordinary,
    // compiler-controlled row byte that reads back what the latch wrote.
    homes.address(r, &row, map)?;
    let pages = checked_pages(r, cfg, setup.id, high)?;
    let screen = bitmap(map, pages, rows, *step, l.bound)?;
    let word = global(map, homes.runtime, r.id, low, 2)?;
    let seed = global(map, homes.runtime, r.id, start, 1)?;
    let pair = u16::from(zp.0);
    if map.address(r.id, ptr)? != pair
        || map.address(r.id, store(sh)?)? != pair + 1
        || map.address(r.id, high)? != word.start + 1
    {
        return None;
    }
    // Resolve every actual lane, including the staging byte. The pointer
    // copy cannot invalidate its own checked high byte before the reload.
    let mut lanes = BTreeSet::from([pair, pair + 1]);
    for mem in [&row, &l.induction, index, &locals[0], &locals[1]]
        .into_iter()
        .chain(scratch.iter())
    {
        let addr = map.address(r.id, mem)?;
        if !lanes.insert(addr) || !map.execution_disjoint(addr) {
            return None;
        }
    }
    if lanes
        .iter()
        .any(|a| screen.contains(a) || word.contains(a) || seed.contains(a))
    {
        return None;
    }
    let mut reorder = true;
    for table in &tables {
        let span = global(map, homes.runtime, r.id, table, 256)?;
        if lanes.iter().any(|a| span.contains(a)) {
            return None;
        }
        reorder &= span.end <= screen.start || screen.end <= span.start;
    }
    Some(Rows {
        setup: setup.id,
        row_test: test.id,
        exit,
        rows,
        row,
        bound: bound as u8,
        index: index.clone(),
        start: start.clone(),
        tables,
        locals,
        scratch,
        reorder,
        row_clobber,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masked_accesses_cover_bus_reads_and_declared_extents() {
        let mut map = MirPhysicalMemory::default();
        map.protect_execution_ranges(vec![]);
        assert_eq!(bitmap(&map, (0x10, 0x6c), 16, 40, 3), Some(0x1000..0x6e5a));
        assert_eq!(bitmap(&map, (0x10, 0x80), 1, 40, 1), Some(0x1000..0x8000));
        assert!(bitmap(&map, (0x10, 0x80), 2, 40, 1).is_none());
        assert!(bitmap(&map, (0x10, 0xfe), 255, 255, 255).is_none());
        let id = crate::nir::SymbolId(3);
        let m = MirMem::Global { id, offset: 0 };
        map.program_image = Some(0x8000..0x9300);
        let check = |map: &MirPhysicalMemory, rt| global(map, rt, RoutineId(0), &m, 256);
        map.global(id, 0x810b, 256, true);
        assert_eq!(check(&map, Runtime::Standalone), Some(0x8100..0x820b));
        assert!(check(&map, Runtime::ActionCart).is_none());
        map.protect_execution_ranges(vec![(0x8100, 0x8101)]);
        assert!(check(&map, Runtime::Standalone).is_none());
        map.global(id, 0x820b, 255, true);
        assert!(check(&map, Runtime::Standalone).is_none());
        map.global(id, 0x820b, 256, true);
        assert_eq!(check(&map, Runtime::Standalone), Some(0x8200..0x830b));
        map.global(id, 0xff01, 256, true);
        assert!(check(&map, Runtime::Standalone).is_none());
    }
}
