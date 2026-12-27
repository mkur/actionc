//! Preserve the restrictions on ordinary indexed operands before expansion
//! erases typed argument and address producers. These facts never supply a
//! pointer value, a bound on an incoming parameter or an alias guarantee.
use crate::mir6502::analysis::storage_ownership::visit_local_alias_storage;
use crate::mir6502::ir::{MirIndexedBase, MirProgram, MirStorageBase};
use crate::nir::*;
use std::collections::BTreeSet;
mod rows;
mod stores;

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
    let aliases = std::cell::LazyCell::new(|| {
        let mut exposed = BTreeSet::new();
        for r in &mir.routines {
            if !visit_local_alias_storage(&r.frame, |id| {
                exposed.insert((RoutineId(r.id.0), id));
            }) {
                return None;
            }
        }
        Some(exposed)
    });
    let reads = rows::collect(p, &aliases);
    let stores = stores::collect(p, mir, &aliases);
    let mut bindings = vec![];
    for (i, (r, lowered)) in p.routines.iter().zip(&mir.routines).enumerate() {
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
        let frame = &lowered.frame;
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
                && let Some(aliases) = aliases.as_ref()
                && let Some((pages, exposed)) = origins(p, r, cell, aliases)
            {
                bindings.push((
                    i,
                    MirIndexedBase {
                        owner: lowered.id,
                        storage: slot.id,
                        base: slot.base.clone(),
                        pages,
                        exposed,
                    },
                ));
            }
        }
    }
    for (i, store) in stores {
        mir.routines[i].frame.indirect_byte_stores.push(store);
    }
    for (i, read) in reads {
        mir.routines[i].frame.row_reads.push(read);
    }
    for (i, fact) in bindings {
        mir.routines[i].frame.indexed_bases.push(fact);
    }
}

enum Input<'a> {
    Cell(NirStorageId),
    Value(&'a NirValue),
}

// A page proof applies to the actual base. Following an addition back to
// a literal proves only its old page, even if the offset is ordinary RAM
// when interpreted as an address in isolation.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AddressUse {
    Base,
    AdjustedBase,
    Offset,
}

impl AddressUse {
    fn adjusted(self) -> Self {
        if self == Self::Offset {
            self
        } else {
            Self::AdjustedBase
        }
    }

    fn physical_page(self, address: u16) -> Option<u16> {
        (self == Self::Base).then_some(address & 0xff00)
    }
}

// A volatile word can supply a runtime address. Only admit an input
// cell with a distinct identity. A store through another declaration
// could otherwise install a device address, even one byte at a time.
fn volatile_input(p: &NirProgram, place: &NirPlace) -> Option<()> {
    let NirPlaceKind::Global { id, .. } = place.kind else {
        return None;
    };
    let input = p.globals.iter().find(|g| g.id == id)?;
    if input.init.is_some() || !matches!(input.storage_size.get(), 1 | 2) {
        return None;
    }
    let base = match input.backing {
        NirGlobalBacking::Ordinary => None,
        NirGlobalBacking::Absolute(a) => Some(a.value as u16),
        NirGlobalBacking::Alias { .. } => return None,
    };
    let overlaps = |other: u16, size: ByteSize| {
        base.is_some_and(|start| {
            u32::from(other.wrapping_sub(start)) < input.storage_size.get()
                || u32::from(start.wrapping_sub(other)) < size.get()
        })
    };
    for g in p.globals.iter().filter(|g| g.id != id) {
        match g.backing {
            NirGlobalBacking::Alias { target, .. } if target == id => return None,
            NirGlobalBacking::Absolute(a) if overlaps(a.value as u16, g.storage_size) => {
                return None;
            }
            _ => {}
        }
    }
    for r in &p.routines {
        for local in &r.locals {
            match local.backing {
                NirLocalBacking::GlobalAlias { target, .. } if target == id => return None,
                NirLocalBacking::Absolute(a) if overlaps(a.value as u16, local.layout.size) => {
                    return None;
                }
                _ => {}
            }
        }
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            if let NirOp::Store { place, .. }
            | NirOp::VolatileStore { place, .. }
            | NirOp::AddrOf { place, .. } = op
                && direct_storage_id(place) == Some(NirStorageId::Global(id))
            {
                return None;
            }
        }
    }
    Some(())
}

// Union restrictions across all definitions and all known callers. A
// recurrence such as p += stride visits the cell once per address use.
// Unknown numeric runtime values are ordinary. Missing producers are not.
fn origins<'a>(
    p: &'a NirProgram,
    r: &'a NirRoutine,
    cell: NirStorageId,
    aliases: &BTreeSet<(RoutineId, LocalId)>,
) -> Option<(Vec<u16>, bool)> {
    let mut pending = vec![(r, Input::Cell(cell), AddressUse::Base)];
    let mut cells = BTreeSet::new();
    let mut temps = BTreeSet::new();
    let mut pages = BTreeSet::new();
    let mut exposed = false;
    let mut budget = 256usize;
    while let Some((r, input, usage)) = pending.pop() {
        budget = budget.checked_sub(1)?;
        match input {
            Input::Cell(cell) => {
                if !cells.insert((r.id, cell, usage)) {
                    continue;
                }
                let param = match cell {
                    NirStorageId::Param(id) => Some(r.params.iter().position(|a| a.id == id)?),
                    NirStorageId::Local(id) => {
                        let local = r.locals.iter().find(|a| a.id == id)?;
                        // A view can write either lane through another ID.
                        if aliases.contains(&(r.id, id))
                            || !matches!(local.backing, NirLocalBacking::Ordinary)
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
                            pending.push((r, Input::Value(src), usage));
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
                        let NirOp::Call {
                            callee,
                            args,
                            signature,
                            ..
                        } = op
                        else {
                            continue;
                        };
                        let reaches = match callee {
                            NirCallee::User { id, .. } => *id == r.id,
                            // The target may be this routine. Check all
                            // compatible arguments even through a callback.
                            NirCallee::Indirect { .. } => {
                                signature.as_ref().is_none_or(|s| s.id == r.signature.id)
                            }
                            NirCallee::Runtime { symbol, .. } => {
                                p.runtime_bindings.iter().any(|b| {
                                    b.symbol == *symbol
                                        && b.target == Some(NirRuntimeTarget::Routine(r.id))
                                })
                            }
                            _ => false,
                        };
                        if reaches {
                            pending.push((caller, Input::Value(args.get(i)?), usage));
                        }
                    }
                }
            }
            Input::Value(v) => match v {
                NirValue::Temp { id, .. } => {
                    if !temps.insert((r.id, *id, usage)) {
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
                                        pages.insert(usage.physical_page(a.value as u16)?);
                                    }
                                    _ => return None,
                                }
                            }
                            NirPlaceKind::Local { id, .. }
                                if r.locals.iter().any(|a| {
                                    a.id == id && matches!(a.backing, NirLocalBacking::Ordinary)
                                }) => {}
                            NirPlaceKind::Absolute(a) => {
                                pages.insert(usage.physical_page(a.value as u16)?);
                            }
                            _ => return None,
                        },
                        NirOp::Load { place, .. } => {
                            pending.push((r, Input::Cell(direct_storage_id(place)?), usage))
                        }
                        // The volatile read remains ordered. The loaded word
                        // can itself be an ordinary buffer address.
                        NirOp::VolatileLoad { place, .. } => volatile_input(p, place)?,
                        NirOp::Cast { src, .. } => pending.push((r, Input::Value(src), usage)),
                        NirOp::PointerOffset { base, offset, .. } => {
                            pending.push((r, Input::Value(base), usage.adjusted()));
                            pending.push((r, Input::Value(offset), AddressUse::Offset));
                        }
                        NirOp::Binary {
                            op: NirBinaryOp::Add | NirBinaryOp::Sub,
                            left,
                            right,
                            ..
                        } => {
                            pending.push((r, Input::Value(left), usage.adjusted()));
                            pending.push((r, Input::Value(right), AddressUse::Offset));
                        }
                        NirOp::Binary {
                            op: NirBinaryOp::Mul | NirBinaryOp::Rsh,
                            left,
                            right,
                            ..
                        } if usage == AddressUse::Offset => {
                            pending.push((r, Input::Value(left), AddressUse::Offset));
                            pending.push((r, Input::Value(right), AddressUse::Offset));
                        }
                        NirOp::Unary {
                            op: NirUnaryOp::Neg,
                            src,
                            ..
                        } if usage == AddressUse::Offset => {
                            pending.push((r, Input::Value(src), AddressUse::Offset));
                        }
                        _ => return None,
                    }
                }
                NirValue::IntegerConst { bits, ty } => {
                    let address = u16::try_from(*bits).ok()?;
                    // A folded signed velocity or decrement in the offset
                    // expression is not an absolute base on page $FF.
                    if usage != AddressUse::Offset
                        || (!ty.signed && address >= 0x8000)
                        || (0xd000..0xd800).contains(&address)
                    {
                        pages.insert(usage.physical_page(address)?);
                    }
                }
                NirValue::AddressConst { address, .. } => {
                    pages.insert(usage.physical_page(address.value as u16)?);
                }
                NirValue::StaticAddr { .. } => {}
                _ => return None,
            },
        }
    }
    Some((pages.into_iter().collect(), exposed))
}
