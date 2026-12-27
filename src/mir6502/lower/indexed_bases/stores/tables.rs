//! An ordinary word array can provide a destination address only if all
//! bindings are closed tables of relocations and the lookup is in bounds.
use super::*;
use crate::mir6502::{
    analysis::effects::{classify_op, classify_terminator},
    ir::{MirAddr, MirDef, MirInlineAsmTarget, MirMachineItem, MirMem, MirOp, MirValue, MirWidth},
};

fn private_global(p: &NirProgram, id: SymbolId) -> Option<&NirGlobal> {
    let g = global(p, id)?;
    (matches!(g.backing, NirGlobalBacking::Ordinary)
        && !p
            .globals
            .iter()
            .any(|a| matches!(a.backing,NirGlobalBacking::Alias{target,..} if target==id))
        && !p
            .routines
            .iter()
            .flat_map(|r| &r.locals)
            .any(|l| matches!(l.backing,NirLocalBacking::GlobalAlias{target,..} if target==id)))
    .then_some(g)
}

fn local(r: &NirRoutine, id: LocalId) -> Option<&NirLocal> {
    r.locals.iter().find(|l| {
        l.id == id
            && matches!(l.backing, NirLocalBacking::Ordinary)
            && l.duration == NirStorageDuration::RoutineStatic
            && l.storage == NirStorageClass::Array
    })
}

fn entries(r: &NirRoutine, id: LocalId, limit: usize) -> Option<()> {
    let l = local(r, id)?;
    let NirStorageInit::Descriptor { backing, .. } = l.init.as_ref()? else {
        return None;
    };
    let image = &backing.image;
    if image.bytes.len() != image.fragments.len() * 2
        || image.fragments.len() < limit
        || r.locals
            .iter()
            .any(|l| matches!(l.backing,NirLocalBacking::Alias{target,..} if target==id))
    {
        return None;
    }
    for (i, f) in image.fragments.iter().enumerate() {
        let NirDataFragment::Address {
            offset,
            encoding: NirDataAddressEncoding::Pointer { width, .. },
            target: NirDataAddressTarget::Storage(NirStorageId::Local(buffer)),
            addend,
            ..
        } = f
        else {
            return None;
        };
        let target = local(r, *buffer)?;
        if width.get() != 2
            || offset.get() as usize != i * 2
            || *addend < 0
            || *addend >= i64::from(target.layout.size.get())
            || target.ty.width != Some(ByteSize::ONE)
            || matches!(target.init, Some(NirStorageInit::Descriptor { .. }))
        {
            return None;
        }
    }
    Some(())
}

#[path = "setup.rs"]
mod setup;

// A typed integer observation can split a word into bytes. No address,
// word assignment or result may leave this routine. In particular a call
// taking the pointer itself is never treated as a numeric observation.
fn byte_observer(p: &NirProgram, op: &MirOp) -> bool {
    use crate::mir6502::ir::MirCallTarget;
    let MirOp::Call {
        target: MirCallTarget::Routine(id),
        args,
        ..
    } = op
    else {
        return false;
    };
    let Some(callee) = p.routines.iter().find(|r| r.id.0 == id.0) else {
        return false;
    };
    let [param] = callee.params.as_slice() else {
        return false;
    };
    if args.len() != 1
        || !matches!(
            param.ty.kind,
            NirTypeKind::Integer(NirIntegerType { bits: 16, .. })
        )
        || callee.entry.external
        || callee.blocks.len() != 1
        || !matches!(callee.blocks[0].terminator, NirTerminator::Return(None))
    {
        return false;
    }
    callee.blocks[0].ops.iter().all(|op| match op {
        NirOp::Load { place, .. } => {
            direct_storage_id(place) == Some(NirStorageId::Param(param.id))
        }
        NirOp::Binary {
            op: NirBinaryOp::Rsh,
            right: NirValue::IntegerConst { bits: 8, .. },
            ..
        } => true,
        NirOp::Cast {
            kind: NirCastKind::Integer,
            to,
            ..
        } => to.width == Some(ByteSize::ONE),
        NirOp::Call {
            callee: NirCallee::User { .. },
            args,
            signature: Some(sig),
            result: None,
            aggregate_result: None,
            ..
        } => {
            matches!(args.as_slice(),[NirValue::Temp{ty,..}] if ty.width==Some(ByteSize::ONE))
                && matches!(sig.params.as_slice(),[ty] if ty.width==Some(ByteSize::ONE))
        }
        _ => false,
    })
}

fn bindings(
    p: &NirProgram,
    mir: &MirProgram,
    id: SymbolId,
    limit: usize,
) -> Option<BTreeSet<RoutineId>> {
    let g = private_global(p, id)?;
    if g.init.is_some() || g.storage_size.get() != 2 || g.array.as_ref()?.elem_size.get() != 2 {
        return None;
    }
    let mut selectors = BTreeSet::new();
    let images = p
        .globals
        .iter()
        .filter_map(|g| match &g.init {
            Some(NirGlobalInit::Descriptor { backing, .. }) => Some(&backing.image),
            Some(NirGlobalInit::Bytes { image, .. }) => Some(image),
            _ => None,
        })
        .chain(p.statics.iter().map(|s| &s.image));
    if images.flat_map(|i| &i.fragments).any(|f| {
        matches!(f,NirDataFragment::Address{
        target:NirDataAddressTarget::Storage(NirStorageId::Global(g)),..} if *g==id)
    }) {
        return None;
    }
    if p.routines.len() != mir.routines.len() {
        return None;
    }
    for (r, lowered) in p.routines.iter().zip(&mir.routines) {
        if r.id.0 != lowered.id.0 {
            return None;
        }
        let mut tables = BTreeSet::new();
        let mut reads = BTreeSet::new();
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                NirOp::Store {
                    place,
                    src: NirValue::Temp { id: t, .. },
                    ty,
                } if direct_storage_id(place) == Some(NirStorageId::Global(id)) && word(ty) => {
                    let NirOp::AddrOf {
                        place,
                        pointee_volatile: false,
                        ..
                    } = definition(r, *t)?
                    else {
                        return None;
                    };
                    let NirStorageId::Local(table) = direct_storage_id(place)? else {
                        return None;
                    };
                    entries(r, table, limit)?;
                    tables.insert(table);
                }
                NirOp::Load { place, dest, ty }
                    if direct_storage_id(place) == Some(NirStorageId::Global(id)) && word(ty) =>
                {
                    reads.insert(dest.0);
                }
                NirOp::Store { place, .. }
                | NirOp::VolatileStore { place, .. }
                | NirOp::AddrOf { place, .. }
                | NirOp::VolatileLoad { place, .. }
                    if direct_storage_id(root(place)) == Some(NirStorageId::Global(id)) =>
                {
                    return None;
                }
                _ => {}
            }
        }
        if !tables.is_empty() && setup::selector(r, id) {
            selectors.insert(r.id);
        }
        // Reject references via data initializers and decoded assembly.
        let protected = |m: &MirMem| {
            matches!(m,MirMem::Global{id:g,..} if *g==id)
                || matches!(m,MirMem::Local{id:l,..} if tables.contains(l))
        };
        for l in &r.locals {
            let image = match &l.init {
                Some(NirStorageInit::Descriptor { backing, .. }) => &backing.image,
                Some(NirStorageInit::Bytes { image, .. }) => image,
                _ => continue,
            };
            for f in &image.fragments {
                if let NirDataFragment::Address {
                    target: NirDataAddressTarget::Storage(s),
                    ..
                } = f
                    && protected(&memory(*s))
                {
                    return None;
                }
            }
        }
        let mut unused = BTreeSet::new();
        for b in &lowered.blocks {
            for op in &b.ops {
                if let MirOp::MachineBlock { id: machine, .. } = op {
                    let block = mir.machine_blocks.iter().find(|m| m.id == *machine)?;
                    for item in &block.items {
                        if let MirMachineItem::Relocation {
                            target: MirInlineAsmTarget::Memory(m),
                            ..
                        } = item
                            && protected(m)
                        {
                            return None;
                        }
                    }
                }
                if tables.is_empty() && reads.is_empty() {
                    continue;
                }
                let effects = classify_op(op);
                if effects.memory.direct_references.iter().any(protected) {
                    match op {
                        MirOp::Load {
                            src: MirAddr::Direct(MirMem::Global { id: g, offset: 0 }),
                            width: MirWidth::Word,
                            ..
                        } if *g == id => {}
                        MirOp::LeaAddr {
                            dst: MirDef::VTemp(t),
                            target: MirMem::Local { id: l, offset: 0 },
                            ..
                        } if tables.contains(l) => {
                            unused.insert(t.0);
                        }
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Global { id: g, offset: 0 }),
                            src: MirValue::PointerCell(MirMem::Local { id: l, offset: 0 }),
                            width: MirWidth::Word,
                        } if *g == id && tables.contains(l) => {}
                        _ => return None,
                    }
                }
            }
        }
        // Array addresses lower to PointerCell in the binding and the LEA
        // becomes dead. The selected pointer can feed only a word read.
        if tables.is_empty() && reads.is_empty() {
            continue;
        }
        for b in &lowered.blocks {
            for op in &b.ops {
                for u in classify_op(op).logical.temp_uses {
                    let t = u.temp();
                    if unused.contains(&t.0) {
                        return None;
                    }
                    if reads.contains(&t.0)
                        && !byte_observer(p, op)
                        && !matches!(op,MirOp::Load{src:MirAddr::ComputedIndex{
                        base:MirValue::Def(MirDef::VTemp(base)),elem_size:2,offset:0,..},width:MirWidth::Word,..} if *base==t)
                    {
                        return None;
                    }
                }
            }
            if classify_terminator(&b.terminator)
                .logical
                .temp_uses
                .iter()
                .any(|u| reads.contains(&u.temp().0) || unused.contains(&u.temp().0))
            {
                return None;
            }
        }
    }
    (!selectors.is_empty()).then_some(selectors)
}

pub(super) fn prove(
    p: &NirProgram,
    mir: &MirProgram,
    r: &NirRoutine,
    t: TempId,
    place: &NirPlace,
) -> Option<()> {
    let NirPlaceKind::Index {
        base_addr: NirValue::Temp { id: base, .. },
        index,
        elem_size,
        ..
    } = &place.kind
    else {
        return None;
    };
    let NirOp::Load { place, .. } = definition(r, *base)? else {
        return None;
    };
    let NirStorageId::Global(id) = direct_storage_id(place)? else {
        return None;
    };
    if elem_size.get() != 2 {
        return None;
    }
    let limit = bound(p, r, t, index)?;
    let selectors = bindings(p, mir, id, limit)?;
    setup::covered(p, mir, r, *base, selectors)
}

fn byte_cell(place: &NirPlace) -> Option<(SymbolId, u32)> {
    let (base, offset) = match &place.kind {
        NirPlaceKind::Field { base, offset, .. } => (base.as_ref(), offset.get()),
        _ => (place, 0),
    };
    let NirStorageId::Global(id) = direct_storage_id(base)? else {
        return None;
    };
    Some((id, offset))
}

fn byte_load(r: &NirRoutine, v: &NirValue) -> Option<(SymbolId, u32)> {
    let NirValue::Temp { id, .. } = v else {
        return None;
    };
    let NirOp::Load { place, ty, .. } = definition(r, *id)? else {
        return None;
    };
    matches!(
        ty.kind,
        NirTypeKind::Integer(NirIntegerType {
            bits: 8,
            signed: false,
            ..
        })
    )
    .then_some(())?;
    byte_cell(place)
}

// Permit a separate word-array write below a guard only if every binding
// points at a different private array with room for the entire index range.
fn separate_array(
    p: &NirProgram,
    r: &NirRoutine,
    place: &NirPlace,
    guard: (SymbolId, u32),
    limit: usize,
) -> Option<()> {
    let NirPlaceKind::Index {
        base_addr: NirValue::Temp { id, .. },
        index,
        elem_size,
        ..
    } = &place.kind
    else {
        return None;
    };
    let NirOp::Load { place, .. } = definition(r, *id)? else {
        return None;
    };
    let NirStorageId::Global(a) = direct_storage_id(place)? else {
        return None;
    };
    if a == guard.0
        || byte_load(r, index)? != guard
        || elem_size.get() != 2
        || private_global(p, a)?.init.is_some()
    {
        return None;
    }
    let mut found = false;
    for owner in &p.routines {
        let ops = || owner.blocks.iter().flat_map(|b| &b.ops);
        for op in ops() {
            let NirOp::Store { place, src, .. } = op else {
                continue;
            };
            if direct_storage_id(place) != Some(NirStorageId::Global(a)) {
                continue;
            }
            let NirValue::Temp { id, .. } = src else {
                return None;
            };
            let NirOp::Load { place, .. } = definition(owner, *id)? else {
                return None;
            };
            let NirStorageId::Local(pointer) = direct_storage_id(place)? else {
                return None;
            };
            let cell = owner.locals.iter().find(|l| l.id == pointer)?;
            if cell.init.is_some()
                || !matches!(cell.backing, NirLocalBacking::Ordinary)
                || owner.locals.iter().any(
                    |l| matches!(l.backing,NirLocalBacking::Alias{target,..} if target==pointer),
                )
            {
                return None;
            }
            let mut assigned = false;
            for set in ops() {
                let key = Some(NirStorageId::Local(pointer));
                match set {
                    NirOp::Store {
                        place,
                        src: NirValue::Temp { id, .. },
                        ..
                    } if direct_storage_id(place) == key => {
                        let NirOp::AddrOf {
                            place,
                            pointee_volatile: false,
                            ..
                        } = definition(owner, *id)?
                        else {
                            return None;
                        };
                        let NirStorageId::Local(buf) = direct_storage_id(place)? else {
                            return None;
                        };
                        if (local(owner, buf)?.layout.size.get() as usize) < 2 * limit {
                            return None;
                        }
                        assigned = true;
                    }
                    NirOp::Store { place, .. }
                    | NirOp::VolatileStore { place, .. }
                    | NirOp::AddrOf { place, .. }
                        if direct_storage_id(place) == key =>
                    {
                        return None;
                    }
                    _ => {}
                }
            }
            if !assigned {
                return None;
            }
            found = true;
        }
    }
    found.then_some(())
}

fn preserves(p: &NirProgram, r: &NirRoutine, g: &NirGlobal, op: &NirOp) -> Option<()> {
    match op {
        NirOp::Store { place, .. }
        | NirOp::VolatileStore { place, .. }
        | NirOp::AddrOf { place, .. } => disjoint(p, r, g, place),
        NirOp::Load { .. }
        | NirOp::VolatileLoad { .. }
        | NirOp::Compare { .. }
        | NirOp::Cast { .. }
        | NirOp::Unary { .. }
        | NirOp::Binary { .. }
        | NirOp::PointerOffset { .. } => Some(()),
        _ => None,
    }
}

// Prove [0,k) on the sole true edge of a byte comparison. Carry that bound
// across a direct increment and calls whose actual bodies preserve the cell.
fn bound(p: &NirProgram, r: &NirRoutine, t: TempId, index: &NirValue) -> Option<usize> {
    if let NirValue::IntegerConst { bits, .. } = index {
        return usize::try_from(*bits).ok()?.checked_add(1);
    }
    let key = byte_load(r, index)?;
    let g = private_global(p, key.0)?;
    let NirValue::Temp { id, .. } = index else {
        return None;
    };
    let (block, stop) = location(r, *id)?;
    if location(r, t)?.0 != block || r.blocks.first()?.id == block {
        return None;
    }
    let mut preds = incoming(r, block);
    let pred = preds.next()?;
    if preds.next().is_some() {
        return None;
    }
    let NirTerminator::Branch {
        condition: NirValue::Temp { id: cond, .. },
        then_edge,
        else_edge,
    } = &pred.terminator
    else {
        return None;
    };
    if then_edge.target != block || else_edge.target == block {
        return None;
    }
    let NirOp::Compare {
        op: NirCompareOp::Lt,
        left,
        right: NirValue::IntegerConst { bits, .. },
        ..
    } = definition(r, *cond)?
    else {
        return None;
    };
    let mut limit = usize::try_from(*bits).ok()?;
    let NirValue::Temp { id: load, .. } = left else {
        return None;
    };
    let (from, at) = location(r, *load)?;
    if from != pred.id || byte_load(r, left)? != key || !(1..=256).contains(&limit) {
        return None;
    }
    for op in &pred.ops[at + 1..] {
        preserves(p, r, g, op)?;
    }
    let b = r.blocks.iter().find(|b| b.id == block)?;
    for (i, op) in b.ops[..stop].iter().enumerate() {
        match op {
            NirOp::Store {
                place,
                src: NirValue::Temp { id, .. },
                ty,
            } if byte_cell(place) == Some(key) && ty.width == Some(ByteSize::ONE) => {
                let NirOp::Binary {
                    op: NirBinaryOp::Add,
                    left: NirValue::Temp { id: l, .. },
                    right: NirValue::IntegerConst { bits: 1, .. },
                    ..
                } = definition(r, *id)?
                else {
                    return None;
                };
                let NirOp::Load { place, .. } = definition(r, *l)? else {
                    return None;
                };
                if byte_cell(place) != Some(key)
                    || location(r, *id)? != (block, i.checked_sub(1)?)
                    || location(r, *l)? != (block, i.checked_sub(2)?)
                {
                    return None;
                }
                limit += 1;
            }
            NirOp::Store { place, .. } if matches!(place.kind, NirPlaceKind::Index { .. }) => {
                separate_array(p, r, place, key, limit)?
            }
            NirOp::Call {
                callee: NirCallee::User { id, .. },
                aggregate_result: None,
                ..
            } => {
                let callee = p
                    .routines
                    .iter()
                    .find(|c| c.id == *id && !c.entry.external && !c.blocks.is_empty())?;
                for op in callee.blocks.iter().flat_map(|b| &b.ops) {
                    preserves(p, callee, g, op)?
                }
            }
            _ => preserves(p, r, g, op)?,
        }
    }
    Some(limit)
}
