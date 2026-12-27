//! Only a typed ordinary byte load can grant permission for a crossing read.
use super::*;
use crate::mir6502::{
    ir::{MirBlockId, MirMem, MirWidth},
    row_address::{Product, Read},
};
use std::collections::BTreeMap;

fn producer<'a>(r: &'a NirRoutine, v: &NirValue) -> Option<&'a NirOp> {
    let NirValue::Temp { id, .. } = v else {
        return None;
    };
    definition(r, *id)
}

fn cell(r: &NirRoutine, v: &NirValue) -> Option<NirStorageId> {
    let NirOp::Load { place, .. } = producer(r, v)? else {
        return None;
    };
    direct_storage_id(place)
}

pub(super) fn memory(id: NirStorageId) -> MirMem {
    match id {
        NirStorageId::Global(id) => MirMem::Global { id, offset: 0 },
        NirStorageId::Local(id) => MirMem::Local { id, offset: 0 },
        NirStorageId::Param(id) => MirMem::Param { id, offset: 0 },
    }
}

// A program-owned array can be rebound. Follow every typed assignment,
// including ones in other procedures. Any exposure or partial access that
// loses the descriptor's origin leaves the full address calculation intact.
fn ordinary_array(p: &NirProgram, root: SymbolId) -> bool {
    let mut pending = vec![root];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(g) = p.globals.iter().find(|g| g.id == id) else {
            return false;
        };
        if !matches!(g.backing, NirGlobalBacking::Ordinary)
            || !matches!(&g.init,Some(NirGlobalInit::Descriptor{backing,..}) if backing.owner==id)
            || g.array
                .as_ref()
                .is_none_or(|a| a.address_initializer.is_some())
            || p.globals
                .iter()
                .any(|g| matches!(g.backing,NirGlobalBacking::Alias{target,..} if target==id))
        {
            return false;
        }
        let slot = NirStorageId::Global(id);
        let refers = |place: &NirPlace| direct_storage_id(place) == Some(slot);
        let target = NirForeignCodeTarget::Storage(slot);
        for r in &p.routines {
            if r.locals
                .iter()
                .any(|v| matches!(v.backing,NirLocalBacking::GlobalAlias{target,..} if target==id))
            {
                return false;
            }
            for op in r.blocks.iter().flat_map(|b| &b.ops) {
                match op {
                    NirOp::Store { place, src, .. } if refers(place) => {
                        let Some(NirStorageId::Global(other)) = cell(r, src) else {
                            return false;
                        };
                        pending.push(other);
                    }
                    NirOp::VolatileStore { place, .. } | NirOp::AddrOf { place, .. }
                        if refers(place) =>
                    {
                        return false;
                    }
                    NirOp::CopyBytes { destination, .. } if refers(destination) => return false,
                    NirOp::ForeignCode { code, .. } => {
                        if match &code.payload {
                            NirForeignCodePayload::Bytes { relocations, .. } => {
                                relocations.iter().any(|x| x.target == target)
                            }
                            NirForeignCodePayload::Structured(items) => {
                                items.iter().any(|item| match item {
                                    NirMachineItem::Relocation { target: t, .. } => *t == target,
                                    NirMachineItem::Name(_)
                                    | NirMachineItem::AddressByte { .. }
                                    | NirMachineItem::AddressExpr {
                                        atom: NirMachineAtom::Name(_),
                                        ..
                                    } => true,
                                    _ => false,
                                })
                            }
                        } {
                            return false;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    true
}

fn literal(v: &NirValue) -> Option<u8> {
    match v {
        NirValue::IntegerConst { bits, .. } => u8::try_from(*bits).ok(),
        NirValue::AddressConst { address, .. } => u8::try_from(address.value).ok(),
        _ => None,
    }
}

fn product(r: &NirRoutine, v: &NirValue) -> Option<Product> {
    let NirOp::Binary {
        op: NirBinaryOp::Mul,
        left,
        right,
        ..
    } = producer(r, v)?
    else {
        return None;
    };
    let stride = literal(right).filter(|n| *n > 0)?;
    let NirOp::Cast { src, from, .. } = producer(r, left)? else {
        return None;
    };
    let width = match from.width?.get() {
        1 => MirWidth::Byte,
        2 => MirWidth::Word,
        _ => return None,
    };
    let (row, adjustment) = match producer(r, src)? {
        NirOp::Load { .. } => (src, 0),
        NirOp::Binary {
            op, left, right, ..
        } if width == MirWidth::Byte && literal(right) == Some(1) => (
            left,
            match op {
                NirBinaryOp::Add => 1,
                NirBinaryOp::Sub => -1,
                _ => return None,
            },
        ),
        _ => return None,
    };
    Some(Product {
        row: memory(cell(r, row)?),
        width,
        adjustment,
        stride,
    })
}

pub(super) fn collect(
    p: &NirProgram,
    aliases: &std::cell::LazyCell<
        Option<BTreeSet<(RoutineId, LocalId)>>,
        impl FnOnce() -> Option<BTreeSet<(RoutineId, LocalId)>>,
    >,
) -> Vec<(usize, Read)> {
    let mut reads = vec![];
    let mut arrays = BTreeMap::new();
    for (ri, r) in p.routines.iter().enumerate() {
        let mut bases = BTreeMap::new();
        for (i, b) in r.blocks.iter().enumerate() {
            for op in &b.ops {
                let NirOp::Load { place, ty, .. } = op else {
                    continue;
                };
                let NirPlaceKind::Index { index, .. } = &place.kind else {
                    continue;
                };
                if ty.width != Some(ByteSize::ONE) {
                    continue;
                }
                let Some(base) = indexed_cell(r, place) else {
                    continue;
                };
                let Some(NirOp::Binary {
                    op: NirBinaryOp::Add,
                    left,
                    right,
                    ..
                }) = producer(r, index)
                else {
                    continue;
                };
                let Some(NirOp::Cast { src, from, .. }) = producer(r, right) else {
                    continue;
                };
                if from.width != Some(ByteSize::ONE) {
                    continue;
                }
                let Some(col) = cell(r, src) else { continue };
                let allowed = match base {
                    NirStorageId::Global(id) => {
                        *arrays.entry(id).or_insert_with(|| ordinary_array(p, id))
                    }
                    _ => *bases.entry(base).or_insert_with(|| {
                        aliases
                            .as_ref()
                            .and_then(|a| origins(p, r, base, a))
                            .is_some_and(|(pages, exposed)| !exposed && pages.is_empty())
                    }),
                };
                if !allowed {
                    continue;
                }
                reads.push((
                    ri,
                    Read {
                        owner: crate::mir6502::RoutineId(r.id.0),
                        block: MirBlockId(i as u32),
                        base: memory(base),
                        col: memory(col),
                        product: product(r, left),
                    },
                ));
            }
        }
    }
    reads
}
