//! Resolve a callable parameter only at a use reached by its entry value.
//! The caller supplies independent entries from the checked link selection.
use super::analysis::{cfg::NirCfg, use_def::NirUseDef};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

mod arguments;

/// Called once on verified, linked NIR. Discover all replacements before
/// editing any edge so one resolution cannot justify another.
pub(crate) fn resolve(
    program: &mut NirProgram,
    independent: &BTreeSet<RoutineId>,
) -> Result<(), Vec<NirDiagnostic>> {
    let mut candidates = BTreeMap::new();
    for r in &program.routines {
        if !r.entry.program
            && !r.entry.external
            && r.entry.placement == NirRoutinePlacement::Relocatable
            && r.entry.callee_review.is_none()
            && r.entry.abi_inputs_only_review.is_none()
            && !independent.contains(&r.id)
            && r.params
                .iter()
                .any(|p| matches!(p.ty.kind, NirTypeKind::Callable { .. }))
            && r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
                matches!(
                    op,
                    NirOp::Call {
                        callee: NirCallee::Indirect { .. },
                        ..
                    }
                )
            })
        {
            candidates.insert(r.id, Vec::new());
        }
    }
    if candidates.is_empty() {
        return Ok(());
    }
    let exposed = optimizer::static_arguments::exposed_entries(program);
    candidates.retain(|id, _| !exposed.contains(id));
    if candidates.is_empty() {
        return Ok(());
    }
    for op in program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
    {
        if let NirOp::Call {
            callee: NirCallee::User { id, .. },
            args,
            ..
        } = op
            && let Some(sites) = candidates.get_mut(id)
        {
            sites.push(args.as_slice());
        }
    }
    let mut storage = None;
    let mut edits = Vec::new();
    for (ri, r) in program.routines.iter().enumerate() {
        let Some(sites) = candidates.get(&r.id) else {
            continue;
        };
        let Some(first) = sites.first() else { continue };
        let mut common = BTreeMap::new();
        for (i, p) in r.params.iter().enumerate() {
            let Some(NirValue::RoutineAddr { id, ty, .. }) = first.get(i) else {
                continue;
            };
            if !matches!(ty.kind, NirTypeKind::Callable { .. })
                || p.ty.kind != ty.kind
                || p.ty.width != ty.width
                || !sites.iter().all(|args| {
                    matches!(args.get(i), Some(NirValue::RoutineAddr { id: other, ty: t, .. })
                        if id == other && ty.kind == t.kind && ty.width == t.width)
                })
            {
                continue;
            }
            if let Some(target) = program.routines.iter().find(|f| f.id == *id) {
                common.insert(p.id, target);
            }
        }
        if common.is_empty() {
            continue;
        }
        let facts = &storage
            .get_or_insert_with(|| analyze_program_storage(program))
            .routines[ri];
        let cfg = NirCfg::from_routine(r);
        let defs = NirUseDef::from_routine(r);
        // A missing predecessor includes a back edge. No fixed point is
        // needed for this conservative, acyclic prefix of the routine.
        let mut clean = BTreeSet::new();
        for &bid in cfg.reverse_postorder() {
            if !cfg.predecessors(bid).is_subset(&clean) {
                continue;
            }
            let bi = cfg.block_index(bid).unwrap();
            let block = &r.blocks[bi];
            let Some((oi, op)) = block
                .ops
                .iter()
                .enumerate()
                .find(|(_, op)| !transparent(op, facts))
            else {
                clean.insert(bid);
                continue;
            };
            if let NirOp::Call {
                callee: NirCallee::Indirect { target, ty },
                signature: Some(signature),
                aggregate_result,
                args,
                ..
            } = op
                && aggregate_result
                    .as_ref()
                    .is_none_or(|out| distinct_result(out, args))
                && let Some(param) = parameter(r, block, oi, target, ty, &defs, facts)
                && let Some(f) = common.get(&param)
                && signature == &f.signature
                && matches!(ty.kind, NirTypeKind::Callable { signature: id, convention, .. }
                    if id == signature.id && convention == signature.convention)
            {
                edits.push((
                    ri,
                    bi,
                    oi,
                    param,
                    NirCallee::User {
                        id: f.id,
                        name: f.name.clone(),
                    },
                ));
            }
        }
    }
    if edits.is_empty() {
        return Ok(());
    }
    let mut receivers = BTreeMap::<RoutineId, BTreeSet<ParamId>>::new();
    let Some(storage) = storage else {
        unreachable!()
    };
    for (ri, bi, oi, param, direct) in edits {
        receivers
            .entry(program.routines[ri].id)
            .or_default()
            .insert(param);
        let NirOp::Call { callee, .. } = &mut program.routines[ri].blocks[bi].ops[oi] else {
            unreachable!()
        };
        *callee = direct;
    }
    for (r, facts) in program.routines.iter_mut().zip(&storage.routines) {
        if receivers.contains_key(&r.id) || r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            matches!(op, NirOp::Call { callee: NirCallee::User { id, .. }, .. } if receivers.contains_key(id))
        }) {
            cleanup(r, facts);
        }
    }
    arguments::eliminate(program, &receivers);
    if program.routines.iter().any(|r| {
        receivers.contains_key(&r.id)
            && matches!(
                r.signature.result.as_ref().map(|t| &t.kind),
                Some(NirTypeKind::Record { .. })
            )
    }) {
        *program = subregion_constants::after_callbacks(program)?;
        return Ok(());
    }
    verify_program(program)
}

// Verified aggregate operands are complete ordinary capture locals. Leave
// their identities and the hidden result pointer to aggregate ABI expansion.
fn distinct_result(out: &NirPlace, args: &[NirValue]) -> bool {
    args.iter().all(|arg| match arg {
        NirValue::Aggregate { place } => direct_storage_id(out) != direct_storage_id(place),
        _ => true,
    })
}

fn transparent(op: &NirOp, facts: &NirRoutineStorageAnalysis) -> bool {
    match op {
        NirOp::Compare { .. } | NirOp::Cast { .. } | NirOp::Unary { .. } => true,
        // Even a read from an absolute or computed address can touch hardware.
        NirOp::Load { place, .. } => facts::root_storage_id(place)
            .and_then(|id| facts.homes.get(&id))
            .is_some_and(|cell| cell.backing == NirStorageBackingClass::Ordinary),
        NirOp::Store { place, .. } => matches!(
            direct_storage_id(place),
            Some(id @ NirStorageId::Local(_))
                if facts.homes[&id].backing == NirStorageBackingClass::Ordinary
        ),
        _ => false,
    }
}

fn parameter(
    r: &NirRoutine,
    block: &NirBlock,
    before: usize,
    target: &NirValue,
    ty: &NirType,
    defs: &NirUseDef,
    facts: &NirRoutineStorageAnalysis,
) -> Option<ParamId> {
    let loaded = |value: &NirValue, end: usize| {
        let NirValue::Temp { id, .. } = value else {
            return None;
        };
        let def = defs.unique_definition(*id)?;
        let at = def.op_index?;
        if def.block != block.id || at >= end {
            return None;
        }
        let NirOp::Load { place, ty: t, .. } = &block.ops[at] else {
            return None;
        };
        let id = direct_storage_id(place)?;
        let cell = facts.homes.get(&id)?;
        (t.kind == ty.kind && t.width == ty.width && private_cell(cell)).then_some((id, at))
    };
    let (mut id, at) = loaded(target, before)?;
    if let NirStorageId::Local(local) = id {
        if facts.homes[&id].direct_stores != 1
            || !r.locals.iter().any(|l| {
                l.id == local && l.purpose == NirLocalPurpose::ArgumentCapture && l.init.is_none()
            })
        {
            return None;
        }
        let (store, src) = block.ops[..at]
            .iter()
            .enumerate()
            .find_map(|(i, op)| match op {
                NirOp::Store { place, src, ty: t }
                    if direct_storage_id(place) == Some(id)
                        && t.kind == ty.kind
                        && t.width == ty.width =>
                {
                    Some((i, src))
                }
                _ => None,
            })?;
        id = loaded(src, store)?.0;
    }
    let NirStorageId::Param(p) = id else {
        return None;
    };
    (facts.homes[&id].direct_stores == 0).then_some(p)
}

/// Once a target is direct the receiver can have an unused load and
/// the caller can still store a constant address it already passes by
/// value. Only discard private captures with no remaining observer.
/// The instructions evaluating the argument stay in source order.
fn cleanup(r: &mut NirRoutine, facts: &NirRoutineStorageAnalysis) {
    use analysis::storage_references::{op_references, terminator_references};
    let mut dead: BTreeSet<_> = r
        .locals
        .iter()
        .filter_map(|local| {
            let id = NirStorageId::Local(local.id);
            let cell = &facts.homes[&id];
            (local.purpose == NirLocalPurpose::ArgumentCapture
                && matches!(local.ty.kind, NirTypeKind::Callable { .. })
                && local.init.is_none()
                && cell.direct_stores == 1
                && private_cell(cell))
            .then_some(id)
        })
        .collect();
    let defs = NirUseDef::from_routine(r);
    for block in &mut r.blocks {
        block.ops.retain(|op| {
            if let NirOp::Load { dest, place, .. } = op
                && direct_storage_id(place).is_some_and(|id| dead.contains(&id))
                && defs.use_count(*dest) == 0
            {
                return false;
            }
            if !matches!(op, NirOp::Store { place, src: NirValue::Temp {..} | NirValue::RoutineAddr {..}, .. }
                if direct_storage_id(place).is_some_and(|id| dead.contains(&id)))
            {
                for id in op_references(op) { dead.remove(&id); }
            }
            true
        });
        for id in terminator_references(&block.terminator) {
            dead.remove(&id);
        }
    }
    for block in &mut r.blocks {
        block.ops.retain(|op| {
            !matches!(op, NirOp::Store { place, .. }
            if direct_storage_id(place).is_some_and(|id| dead.contains(&id)))
        });
    }
    r.locals
        .retain(|local| !dead.contains(&NirStorageId::Local(local.id)));

    // A parameter may also have been the immediate indirect target.
    let defs = NirUseDef::from_routine(r);
    for block in &mut r.blocks {
        block.ops.retain(|op| !matches!(op, NirOp::Load { dest, place, ty }
            if matches!(ty.kind, NirTypeKind::Callable { .. })
                && matches!(direct_storage_id(place), Some(id @ NirStorageId::Param(_)) if private_cell(&facts.homes[&id]))
                && defs.use_count(*dest) == 0));
    }
    r.temps = optimizer::collect_temps(&r.blocks);
}

fn private_cell(cell: &NirStorageFacts) -> bool {
    cell.storage_class == Some(NirStorageClass::Scalar)
        && cell.backing == NirStorageBackingClass::Ordinary
        && !cell.address_required
        && !cell.address_taken
        && !cell.address_in_data
        && !cell.machine_visible
        && !cell
            .blockers
            .contains(&NirPromotionBlocker::AccessTypeMismatch)
        && !cell.blockers.contains(&NirPromotionBlocker::AliasedStorage)
}
