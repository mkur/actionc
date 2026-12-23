//! Preserve the restrictions on ordinary indexed operands before expansion
//! erases typed argument and address producers. These facts never supply a
//! pointer value, a bound on an incoming parameter or an alias guarantee.
use crate::mir6502::ir::{MirIndexedBase, MirProgram, MirStorageBase};
use crate::nir::*;
use std::collections::BTreeSet;

fn definition(r: &NirRoutine, id: TempId) -> Option<&NirOp> {
    let def = &r.temps.iter().find(|t| t.id == id)?.def;
    r.blocks
        .iter()
        .find(|b| b.id == def.block)?
        .ops
        .get(def.op_index?)
}

fn indexed_cell(r: &NirRoutine, p: &NirPlace) -> Option<NirStorageId> {
    let NirPlaceKind::Index {
        base_addr: NirValue::Temp { id, .. },
        elem_size: ByteSize::ONE,
        ..
    } = &p.kind
    else {
        return None;
    };
    let NirOp::Load { place, ty, .. } = definition(r, *id)? else {
        return None;
    };
    if !matches!(ty.kind, NirTypeKind::Pointer { .. }) {
        return None;
    }
    direct_storage_id(place)
}

pub(super) fn collect(p: &NirProgram, mir: &mut MirProgram) {
    for (r, lowered) in p.routines.iter().zip(&mut mir.routines) {
        let mut cells = BTreeSet::new();
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            let NirOp::Store {
                place,
                src: NirValue::Temp { id, .. },
                ..
            } = op
            else {
                continue;
            };
            let Some(dest) = indexed_cell(r, place) else {
                continue;
            };
            let Some(NirOp::Load { place, .. }) = definition(r, *id) else {
                continue;
            };
            if let Some(src) = indexed_cell(r, place) {
                cells.extend([dest, src]);
            }
        }
        let frame = &mut lowered.frame;
        for cell in cells {
            let slot =
                frame
                    .params
                    .iter()
                    .chain(&frame.locals)
                    .find(|s| match (s.base.clone(), cell) {
                        (MirStorageBase::Param(a), NirStorageId::Param(b)) => a == b,
                        (MirStorageBase::Local(a), NirStorageId::Local(b)) => a == b,
                        _ => false,
                    });
            if let Some(slot) = slot
                && let Some((pages, exposed)) = origins(p, r, cell)
            {
                frame.indexed_bases.push(MirIndexedBase {
                    owner: lowered.id,
                    storage: slot.id,
                    base: slot.base.clone(),
                    pages,
                    exposed,
                });
            }
        }
    }
}

enum Input<'a> {
    Cell(NirStorageId),
    Value(&'a NirValue),
}

// Union restrictions across all definitions and all direct callers. A
// recurrence such as p += stride visits the original cell only once.
// Unknown numeric runtime values are ordinary. Missing producers are not.
fn origins<'a>(
    p: &'a NirProgram,
    r: &'a NirRoutine,
    cell: NirStorageId,
) -> Option<(Vec<u16>, bool)> {
    let mut pending = vec![(r, Input::Cell(cell), false)];
    let mut cells = BTreeSet::new();
    let mut temps = BTreeSet::new();
    let mut pages = BTreeSet::new();
    let mut exposed = false;
    let mut budget = 256usize;
    while let Some((r, input, displacement)) = pending.pop() {
        budget = budget.checked_sub(1)?;
        match input {
            Input::Cell(cell) => {
                if !cells.insert((r.id, cell, displacement)) {
                    continue;
                }
                let param = match cell {
                    NirStorageId::Param(id) => Some(r.params.iter().position(|a| a.id == id)?),
                    NirStorageId::Local(id) => {
                        let local = r.locals.iter().find(|a| a.id == id)?;
                        if !matches!(local.backing, NirLocalBacking::Ordinary)
                            || local.init.is_some()
                        {
                            return None;
                        }
                        None
                    }
                    NirStorageId::Global(_) => return None,
                };
                let mut assigned = false;
                for op in r.blocks.iter().flat_map(|b| &b.ops) {
                    match op {
                        NirOp::Store { place, src, .. }
                            if direct_storage_id(place) == Some(cell) =>
                        {
                            pending.push((r, Input::Value(src), displacement));
                            assigned = true;
                        }
                        NirOp::AddrOf { place, .. } if direct_storage_id(place) == Some(cell) => {
                            exposed = true
                        }
                        NirOp::VolatileStore { place, .. }
                            if direct_storage_id(place) == Some(cell) =>
                        {
                            return None;
                        }
                        NirOp::ForeignCode { .. } => return None,
                        _ => {}
                    }
                }
                let Some(i) = param else {
                    if !assigned {
                        return None;
                    }
                    continue;
                };
                // A leading assignment that precedes the first read kills the
                // incoming value. Do not ignore a conditional assignment.
                let first = r.blocks.first()?.ops.iter().find_map(|op| match op {
                    NirOp::Store { place, .. } if direct_storage_id(place) == Some(cell) => {
                        Some(true)
                    }
                    NirOp::Load { place, .. } if direct_storage_id(place) == Some(cell) => {
                        Some(false)
                    }
                    NirOp::Call { .. } | NirOp::ForeignCode { .. } => Some(false),
                    _ => None,
                });
                if first == Some(true) {
                    continue;
                }
                for caller in &p.routines {
                    for op in caller.blocks.iter().flat_map(|b| &b.ops) {
                        if let NirOp::Call {
                            callee: NirCallee::User { id, .. },
                            args,
                            ..
                        } = op
                            && *id == r.id
                        {
                            pending.push((caller, Input::Value(args.get(i)?), displacement));
                        }
                    }
                }
            }
            Input::Value(v) => match v {
                NirValue::Temp { id, .. } => {
                    if !temps.insert((r.id, *id, displacement)) {
                        continue;
                    }
                    match definition(r, *id)? {
                        NirOp::AddrOf {
                            place,
                            pointee_volatile: false,
                            ..
                        } => match place.kind {
                            NirPlaceKind::Global { id, .. } => {
                                match p.globals.iter().find(|g| g.id == id)?.backing {
                                    NirGlobalBacking::Ordinary => {}
                                    NirGlobalBacking::Absolute(a) => {
                                        pages.insert(a.value as u16 & 0xff00);
                                    }
                                    _ => return None,
                                }
                            }
                            NirPlaceKind::Local { id, .. }
                                if r.locals.iter().any(|a| {
                                    a.id == id && matches!(a.backing, NirLocalBacking::Ordinary)
                                }) => {}
                            NirPlaceKind::Absolute(a) => {
                                pages.insert(a.value as u16 & 0xff00);
                            }
                            _ => return None,
                        },
                        NirOp::Load { place, .. } => {
                            pending.push((r, Input::Cell(direct_storage_id(place)?), displacement))
                        }
                        // The volatile read remains ordered. The loaded word
                        // can itself be an ordinary buffer address.
                        NirOp::VolatileLoad { .. } => {}
                        NirOp::Cast { src, .. } => {
                            pending.push((r, Input::Value(src), displacement))
                        }
                        NirOp::PointerOffset { base, offset, .. } => {
                            pending.push((r, Input::Value(base), displacement));
                            pending.push((r, Input::Value(offset), true));
                        }
                        NirOp::Binary {
                            op: NirBinaryOp::Add | NirBinaryOp::Sub,
                            left,
                            right,
                            ..
                        } => {
                            pending.push((r, Input::Value(left), displacement));
                            pending.push((r, Input::Value(right), true));
                        }
                        NirOp::Binary {
                            op: NirBinaryOp::Mul | NirBinaryOp::Rsh,
                            left,
                            right,
                            ..
                        } if displacement => {
                            pending.push((r, Input::Value(left), true));
                            pending.push((r, Input::Value(right), true));
                        }
                        NirOp::Unary {
                            op: NirUnaryOp::Neg,
                            src,
                            ..
                        } if displacement => {
                            pending.push((r, Input::Value(src), true));
                        }
                        _ => return None,
                    }
                }
                NirValue::IntegerConst { bits, ty } => {
                    let address = u16::try_from(*bits).ok()?;
                    // A folded signed velocity or decrement in the offset
                    // expression is not an absolute base on page $FF.
                    if !displacement
                        || (!ty.signed && address >= 0x8000)
                        || (0xd000..0xd800).contains(&address)
                    {
                        pages.insert(address & 0xff00);
                    }
                }
                NirValue::AddressConst { address, .. } => {
                    pages.insert(address.value as u16 & 0xff00);
                }
                NirValue::StaticAddr { .. } => {}
                _ => return None,
            },
        }
    }
    Some((pages.into_iter().collect(), exposed))
}
