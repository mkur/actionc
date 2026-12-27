//! Every path to the table read must have selected a backing array.
//! Follow direct callers one level and allow a first-use initializer.
use super::*;

fn calls(op: &NirOp, ids: &BTreeSet<RoutineId>) -> bool {
    matches!(op, NirOp::Call { callee: NirCallee::User { id, .. }, .. } if ids.contains(id))
}

// Visit exactly the prefixes which have yet to establish the binding.
// Reject an unbound use, a bypassing return or a mutation of the guard.
fn prefixes(
    r: &NirRoutine,
    start: BlockId,
    establishes: impl Fn(&NirOp) -> bool,
    forbidden: impl Fn(BlockId, usize, &NirOp) -> bool,
    require_on_return: bool,
) -> bool {
    let mut pending = vec![start];
    let mut seen = BTreeSet::new();
    'path: while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(b) = r.blocks.iter().find(|b| b.id == id) else {
            return false;
        };
        for (i, op) in b.ops.iter().enumerate() {
            if forbidden(id, i, op) {
                return false;
            }
            if establishes(op) {
                continue 'path;
            }
        }
        match &b.terminator {
            NirTerminator::Branch {
                then_edge,
                else_edge,
                ..
            } => pending.extend([then_edge.target, else_edge.target]),
            NirTerminator::Goto(edge) => pending.push(edge.target),
            NirTerminator::Return(_) | NirTerminator::Exit | NirTerminator::Fallthrough
                if !require_on_return => {}
            _ => return false,
        }
    }
    true
}

pub(super) fn selector(r: &NirRoutine, table: SymbolId) -> bool {
    r.blocks.first().is_some_and(|b| prefixes(r,b.id,
        |op| matches!(op, NirOp::Store { place, .. } if direct_storage_id(place)==Some(NirStorageId::Global(table))),
        |_,_,_| false,true))
}

// A private persistent byte starts at zero. The first path through its
// zero arm must bind the table before the byte can change or the routine
// can return. Subsequent invocations can only select another checked table.
fn initializer(r: &NirRoutine, selectors: &BTreeSet<RoutineId>) -> Option<()> {
    let b = r.blocks.first()?;
    let NirTerminator::Branch {
        condition: NirValue::Temp { id, .. },
        then_edge,
        ..
    } = &b.terminator
    else {
        return None;
    };
    let NirOp::Compare {
        op: NirCompareOp::Eq,
        left: NirValue::Temp { id: load, .. },
        right: NirValue::IntegerConst { bits: 0, .. },
        ..
    } = definition(r, *id)?
    else {
        return None;
    };
    let NirOp::Load { place, .. } = definition(r, *load)? else {
        return None;
    };
    let guard = direct_storage_id(place)?;
    let NirStorageId::Local(local) = guard else {
        return None;
    };
    let l = r.locals.iter().find(|l| l.id == local)?;
    let Some(NirStorageInit::Bytes { image, .. }) = &l.init else {
        return None;
    };
    let aliases = |a: &NirLocal| {
        matches!(a.backing, NirLocalBacking::Alias { target, .. } if target == local)
            || matches!(&a.init, Some(NirStorageInit::Bytes { image, .. }) if !image.fragments.is_empty())
            || matches!(a.init, Some(NirStorageInit::Descriptor { .. }))
    };
    if l.duration != NirStorageDuration::RoutineStatic
        || !matches!(l.backing, NirLocalBacking::Ordinary)
        || image.bytes != [0] || !image.fragments.is_empty()
        || !b.ops.iter().all(|op| matches!(op, NirOp::Load { .. } | NirOp::Compare { .. } | NirOp::Cast { .. }))
        || r.locals.iter().any(aliases)
        || r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            matches!(op, NirOp::ForeignCode { .. })
                || matches!(op, NirOp::AddrOf { place, .. } if direct_storage_id(root(place)) == Some(guard))
        })
    {
        return None;
    }
    prefixes(
        r,
        then_edge.target,
        |op| calls(op, selectors),
        |_, _, op| match op {
            NirOp::Store { place, .. } => direct_storage_id(place).is_none_or(|id| id == guard),
            NirOp::Load { .. }
            | NirOp::VolatileLoad { .. }
            | NirOp::AddrOf { .. }
            | NirOp::Cast { .. }
            | NirOp::Compare { .. }
            | NirOp::Binary { .. } => false,
            _ => !calls(op, selectors),
        },
        true,
    )
    .then_some(())
}

pub(super) fn covered(
    p: &NirProgram,
    mir: &MirProgram,
    r: &NirRoutine,
    base: TempId,
    selectors: BTreeSet<RoutineId>,
) -> Option<()> {
    use crate::mir6502::runtime_contracts::observations::alternate_entries;
    let site = location(r, base)?;
    let wrappers = p
        .routines
        .iter()
        .filter(|c| {
            c.blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| calls(op, &selectors))
                && initializer(c, &selectors).is_some()
        })
        .map(|r| r.id);
    let known = selectors.iter().copied().chain(wrappers).collect();
    let sets = |op: &NirOp| calls(op, &known);
    if prefixes(
        r,
        r.blocks.first()?.id,
        sets,
        |b, i, _| (b, i) == site,
        false,
    ) {
        return Some(());
    }
    if r.entry.program || r.entry.external || alternate_entries(mir).iter().any(|id| id.0 == r.id.0)
    {
        return None;
    }
    let target = BTreeSet::from([r.id]);
    let mut found = false;
    for caller in &p.routines {
        if caller
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .any(|op| calls(op, &target))
        {
            found = true;
            if !prefixes(
                caller,
                caller.blocks.first()?.id,
                sets,
                |_, _, op| calls(op, &target),
                false,
            ) {
                return None;
            }
        }
    }
    found.then_some(())
}
