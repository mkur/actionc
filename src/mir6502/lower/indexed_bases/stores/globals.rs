//! Follow full word assignments backwards from the actual capture. Stop at
//! the first definition on each incoming path, including every backedge.
use super::*;
#[path = "tables.rs"]
mod tables;

fn global(p: &NirProgram, id: SymbolId) -> Option<&NirGlobal> {
    p.globals.iter().find(|g| g.id == id)
}

fn location(r: &NirRoutine, id: TempId) -> Option<(BlockId, usize)> {
    let d = &r.temps.iter().find(|t| t.id == id)?.def;
    Some((d.block, d.op_index?))
}

fn incoming(r: &NirRoutine, target: BlockId) -> impl Iterator<Item = &NirBlock> {
    r.blocks.iter().filter(move |b| match &b.terminator {
        NirTerminator::Branch {
            then_edge,
            else_edge,
            ..
        } => then_edge.target == target || else_edge.target == target,
        NirTerminator::Goto(edge) => edge.target == target,
        _ => false,
    })
}

fn root(mut place: &NirPlace) -> &NirPlace {
    while let NirPlaceKind::Field { base, .. } = &place.kind {
        place = base
    }
    place
}

// Other routines may use the same physical cell at different times. Check
// the declarations of actual intervening writers. Never follow a call
// across a reaching definition.
fn disjoint(p: &NirProgram, r: &NirRoutine, g: &NirGlobal, place: &NirPlace) -> Option<()> {
    let overlaps = |other: u16, size: u32| {
        matches!(g.backing,NirGlobalBacking::Absolute(a)
        if u32::from(other.wrapping_sub(a.value as u16))<g.storage_size.get()
        || u32::from((a.value as u16).wrapping_sub(other))<size)
    };
    match root(place).kind {
        NirPlaceKind::Global { id, .. } => {
            if id == g.id {
                return None;
            }
            let other = global(p, id)?;
            match other.backing {
                NirGlobalBacking::Ordinary => Some(()),
                NirGlobalBacking::Absolute(a)
                    if !overlaps(a.value as u16, other.storage_size.get()) =>
                {
                    Some(())
                }
                _ => None,
            }
        }
        NirPlaceKind::Local { id, .. } => {
            let other = r.locals.iter().find(|a| a.id == id)?;
            match other.backing {
                NirLocalBacking::Ordinary => Some(()),
                NirLocalBacking::Absolute(a)
                    if !overlaps(a.value as u16, other.layout.size.get()) =>
                {
                    Some(())
                }
                _ => None,
            }
        }
        NirPlaceKind::Param { .. } => Some(()),
        _ => None,
    }
}

fn word(t: &NirType) -> bool {
    t.width.is_some_and(|w| w.get() == 2)
}

pub(super) fn reaching(
    p: &NirProgram,
    mir: &MirProgram,
    r: &NirRoutine,
    destination: SymbolId,
    capture: TempId,
) -> Option<Vec<u16>> {
    let (b, i) = location(r, capture)?;
    let mut pending = vec![(destination, b, i, false)];
    let mut seen = BTreeSet::new();
    let mut pages = BTreeSet::new();
    let mut anchored = false;
    let mut budget = 1024usize;
    while let Some(state @ (id, block, end, mut adjusted)) = pending.pop() {
        if !seen.insert(state) {
            continue;
        }
        budget = budget.checked_sub(1)?;
        let g = global(p, id)?;
        if g.storage_size.get() != 2 || matches!(g.backing, NirGlobalBacking::Alias { .. }) {
            return None;
        }
        let b = r.blocks.iter().find(|b| b.id == block)?;
        let mut assigned = false;
        for op in b.ops.get(..end)?.iter().rev() {
            budget = budget.checked_sub(1)?;
            let mut value = match op {
                NirOp::Store { place, src, ty }
                    if direct_storage_id(place) == Some(NirStorageId::Global(id)) && word(ty) =>
                {
                    src
                }
                // Dynamic ordinary stores can change the next iteration's
                // input. Keep its actual reload. An explicit writer through
                // another pointer cannot establish this provenance.
                NirOp::Store { place, .. }
                    if indexed_cell(r, place) == Some(NirStorageId::Global(destination)) =>
                {
                    continue;
                }
                NirOp::Store { place, .. }
                | NirOp::VolatileStore { place, .. }
                | NirOp::AddrOf { place, .. } => {
                    disjoint(p, r, g, place)?;
                    continue;
                }
                NirOp::Load { .. }
                | NirOp::VolatileLoad { .. }
                | NirOp::Compare { .. }
                | NirOp::Cast { .. }
                | NirOp::Unary { .. }
                | NirOp::Binary { .. }
                | NirOp::PointerOffset { .. } => continue,
                _ => return None,
            };
            assigned = true;
            loop {
                budget = budget.checked_sub(1)?;
                match value {
                    NirValue::Temp { id: t, .. } => match definition(r, *t)? {
                        NirOp::VolatileLoad { place, ty, .. } if word(ty) => {
                            volatile_input(p, place)?;
                            anchored = true;
                        }
                        NirOp::Load { place, ty, .. }
                            if word(ty)
                                && matches!(place.kind, NirPlaceKind::Index { .. })
                                && !adjusted =>
                        {
                            tables::prove(p, mir, r, *t, place)?;
                            anchored = true;
                        }
                        NirOp::Load { place, ty, .. } if word(ty) => {
                            let Some(NirStorageId::Global(source)) = direct_storage_id(place)
                            else {
                                return None;
                            };
                            let (before, at) = location(r, *t)?;
                            pending.push((source, before, at, adjusted));
                        }
                        NirOp::PointerOffset {
                            base,
                            offset: NirValue::IntegerConst { bits, .. },
                            ..
                        } if *bits < 256 => {
                            adjusted = true;
                            value = base;
                            continue;
                        }
                        NirOp::Cast { src, from, .. } if word(from) => {
                            value = src;
                            continue;
                        }
                        _ => return None,
                    },
                    NirValue::IntegerConst { bits, .. } if !adjusted => {
                        pages.insert(u16::try_from(*bits).ok()? & 0xff00);
                        anchored = true;
                    }
                    NirValue::AddressConst { address, .. } if !adjusted => {
                        pages.insert(u16::try_from(address.value).ok()? & 0xff00);
                        anchored = true;
                    }
                    _ => return None,
                }
                break;
            }
            break;
        }
        if !assigned {
            if r.blocks.first()?.id == block {
                return None;
            }
            let mut preds = incoming(r, block).peekable();
            preds.peek()?;
            for pred in preds {
                pending.push((id, pred.id, pred.ops.len(), adjusted));
            }
        }
    }
    anchored.then(|| pages.into_iter().collect())
}
