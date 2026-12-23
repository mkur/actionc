use std::collections::{BTreeMap, BTreeSet};

use super::analysis::{
    cfg::NirCfg,
    dataflow::{NirDataflowDirection, NirDataflowProblem, solve_dataflow},
    dominance::NirDominance,
    storage::{NirRoutineStorageAnalysis, NirStorageFacts},
    use_def::{NirUseDef, NirUseKind, NirUseSite},
};
use super::facts::{BlockId, NirStorageId, NirType, NirValue, RoutineId, TempId, value_width};
use super::ir::*;
use super::{NirDiagnostic, analyze_program_storage, direct_storage_id, verify_program};
use crate::target::{ByteOffset, ByteSize};

// Promotion exposes long-lived values to the target allocator. Keep the
// general automatic tier to hot byte homes with a small definition set;
// colder and wider homes can otherwise replace direct storage traffic
// one-for-one with spills. A separate word tier recognizes loop induction
// values used in indexed addresses. Those have enough dynamic traffic to
// justify promotion and give target backends an explicit loop-carried value
// to cache in scarce fast storage. A third tier admits short, single-block
// scalar relays: promoting those removes multiple store/load pairs without
// exposing a value across control flow or an unbounded operation range.
const MIN_HOT_HOME_LOADS: usize = 7;
const MIN_INDUCTION_ADDRESS_LOADS: usize = 3;
const MAX_HOT_HOME_STORE_BLOCKS: usize = 2;
const MIN_BOUNDED_RELAY_PAIRS: usize = 2;
const MAX_BOUNDED_RELAY_GAP_OPS: usize = 3;

/// Profitability policy only; storage legality remains in the shared analysis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NirPromotionPolicy {
    #[default]
    Conservative,
    NativeLoops,
    /// Native loop policy plus bounded private pointer homes on the 65816.
    Native65816,
}

pub(super) fn promote_program(
    program: &NirProgram,
    policy: NirPromotionPolicy,
) -> Result<NirProgram, Vec<NirDiagnostic>> {
    verify_program(program)?;
    let analyses = analyze_program_storage(program);
    let policy = if policy == NirPromotionPolicy::Native65816
        && program.target_layout.target != crate::target::TargetId::Wdc65816Native
    {
        NirPromotionPolicy::NativeLoops
    } else {
        policy
    };
    let mut promoted = program.clone();
    for (routine, analysis) in promoted.routines.iter_mut().zip(&analyses.routines) {
        promote_routine(routine, analysis, policy);
    }
    verify_program(&promoted)?;
    Ok(promoted)
}

/// Profitability admission only. Address formation through a pointer does not
/// expose the storage holding that pointer. Taking a local/parameter's address
/// does, and is deliberately outside this bounded identity extension.
fn pointer_leaf_operation(routine: &NirRoutine, op: &NirOp) -> bool {
    let pointer = |ty: &NirType| ty.width == Some(ByteSize::new(3))
        && matches!(ty.kind, super::NirTypeKind::Pointer { address_space, .. }
            if address_space == crate::target::TargetLayout::DATA_ADDRESS_SPACE);
    let address = |ty: &NirType| ty.width == Some(ByteSize::new(3))
        && ty.kind.integer().is_some_and(|i| i.bits == 24 && !i.signed
            && i.role == super::NirIntegerRole::Address);
    let pointer_value = |value: &NirValue| match value {
        NirValue::Temp { ty, .. } => pointer(ty),
        NirValue::Param(id) => routine.params.iter().any(|p| p.id == *id && pointer(&p.ty)),
        _ => false,
    };
    match op {
        NirOp::Load { .. } | NirOp::Store { .. } => true,
        NirOp::Cast { src, from, to, kind, .. }
            if matches!(src, NirValue::Temp { .. } | NirValue::Param(_)) => match kind {
                NirCastKind::Pointer => pointer(from) && pointer(to),
                NirCastKind::PointerToInteger => pointer(from) && address(to),
                NirCastKind::IntegerToPointer => address(from) && pointer(to),
                _ => false,
            },
        NirOp::AddrOf { ty, place, .. } if pointer(ty) || address(ty) => {
            let mut place = place;
            while let NirPlaceKind::Field { base, offset, .. } = &place.kind {
                if offset.get() != 0 { return false; }
                place = base;
            }
            matches!(&place.kind, NirPlaceKind::Deref { addr } if pointer_value(addr))
        }
        _ => false,
    }
}

fn promote_routine(
    routine: &mut NirRoutine,
    analysis: &NirRoutineStorageAnalysis,
    policy: NirPromotionPolicy,
) {
    let cfg = NirCfg::from_routine(routine);
    let Some(entry) = cfg.entry() else {
        return;
    };
    if !cfg.predecessors(entry).is_empty() {
        return;
    }
    let induction_address_homes = induction_address_homes(routine, &cfg);
    let bounded_relay_homes = bounded_relay_homes(routine, &cfg, analysis);
    let loop_blocks = if policy != NirPromotionPolicy::Conservative {
        natural_loop_blocks(&cfg)
    } else {
        BTreeSet::new()
    };
    let pointer_leaf = policy == NirPromotionPolicy::Native65816
        && routine.blocks.len() == 1
        && routine.blocks[0].params.is_empty()
        && routine.blocks[0].ops.len() <= 64
        && matches!(routine.blocks[0].terminator, NirTerminator::Return(None))
        && routine.blocks[0]
            .ops
            .iter()
            .all(|op| pointer_leaf_operation(routine, op));
    // Requested expansion benefits from removing private scalar scratch even
    // below the automatic hot/relay cost gates. Storage legality still comes
    // entirely from the shared analysis, including current-invocation definite
    // assignment, initializers, aliases, volatility and escaping addresses.
    let requested_scratch = routine.inline.requested()
        && routine.params.len() <= 2
        && routine.blocks.len() <= 8
        && routine.blocks.iter().map(|b| b.ops.len()).sum::<usize>() <= 128;

    let mut next_temp = routine
        .temps
        .iter()
        .map(|temp| temp.id.0)
        .max()
        .unwrap_or(0)
        .saturating_add(u32::from(!routine.temps.is_empty()));
    let homes = analysis
        .homes
        .values()
        .filter(|facts| facts.is_promotable())
        .filter(|facts| {
            if pointer_leaf
                && facts.is_proven_private_to_invocation()
                && !facts.calls_may_read
                && !facts.calls_may_write
                && !facts.value_needed_at_exit
                && facts.direct_access_ty.as_ref().is_some_and(|ty| {
                    ty.width == Some(ByteSize::new(3))
                        && matches!(ty.kind, super::NirTypeKind::Pointer { .. })
                })
                && (matches!(facts.id, NirStorageId::Local(_))
                    || matches!(facts.id, NirStorageId::Param(_)) && facts.direct_stores == 0)
            {
                return true;
            }
            if !matches!(facts.id, NirStorageId::Local(_)) {
                return false;
            }
            let native_loop = facts.is_proven_private_to_invocation()
                && !facts.calls_may_read
                && !facts.calls_may_write
                && facts.direct_loads >= 2
                && !facts.load_blocks.is_disjoint(&loop_blocks)
                && facts.direct_access_ty.as_ref().is_some_and(|ty| {
                    ty.kind
                        .integer()
                        .is_some_and(|i| matches!(i.bits, 8 | 16 | 32))
                        || matches!(ty.kind, super::NirTypeKind::Pointer { .. })
                });
            if native_loop {
                return true;
            }
            if !requested_scratch && facts.store_blocks.len() > MAX_HOT_HOME_STORE_BLOCKS {
                return false;
            }
            let width = facts.direct_access_ty.as_ref().and_then(|ty| ty.width);
            (width == Some(ByteSize::ONE) && facts.direct_loads >= MIN_HOT_HOME_LOADS)
                || width == Some(ByteSize::new(2))
                    && facts.direct_loads >= MIN_INDUCTION_ADDRESS_LOADS
                    && induction_address_homes.contains(&facts.id)
                || bounded_relay_homes.contains(&facts.id)
                || (requested_scratch
                    && !facts.calls_may_read
                    && !facts.calls_may_write
                    && !facts.value_needed_at_exit
                    && facts
                        .direct_access_ty
                        .as_ref()
                        .and_then(|ty| ty.kind.integer())
                        .is_some_and(|integer| matches!(integer.bits, 8 | 16 | 32)))
        })
        .cloned()
        .collect::<Vec<_>>();

    for facts in homes {
        let mut candidate = routine.clone();
        if promote_home(&mut candidate, &facts, &mut next_temp) {
            *routine = candidate;
        }
    }
    routine.temps = collect_temps(&routine.blocks);
}

fn natural_loop_blocks(cfg: &NirCfg) -> BTreeSet<super::BlockId> {
    let dominance = NirDominance::from_cfg(cfg);
    let mut loops = BTreeSet::new();
    for &tail in cfg.reachable() {
        for &header in cfg.successors(tail) {
            if !dominance.dominates(header, tail) {
                continue;
            }
            let mut members = BTreeSet::from([header]);
            let mut pending = vec![tail];
            while let Some(block) = pending.pop() {
                if members.insert(block) {
                    pending.extend(
                        cfg.predecessors(block)
                            .iter()
                            .copied()
                            .filter(|b| cfg.reachable().contains(b)),
                    );
                }
            }
            loops.extend(members);
        }
    }
    loops
}

#[derive(Clone, Copy)]
struct BoundedRelayPair {
    store: usize,
    load: usize,
    loaded: TempId,
}

/// Selects bounded relays, either through one repeatedly reused home or
/// through connected single-definition homes. Storage eligibility and SSA
/// rewriting remain shared with the other promotion tiers. Merely placing
/// unrelated cold locals next to one another does not meet the cost gate.
fn bounded_relay_homes(
    routine: &NirRoutine,
    cfg: &NirCfg,
    analysis: &NirRoutineStorageAnalysis,
) -> BTreeSet<NirStorageId> {
    let use_def = NirUseDef::from_routine(routine);
    let mut selected = BTreeSet::new();
    let mut singles = BTreeMap::new();
    for facts in analysis
        .homes
        .values()
        .filter(|facts| facts.is_promotable() && matches!(facts.id, NirStorageId::Local(_)))
    {
        let Some((block, pairs)) = bounded_relay_pairs(routine, cfg, facts) else {
            continue;
        };
        if pairs.len() >= MIN_BOUNDED_RELAY_PAIRS {
            selected.insert(facts.id);
        } else if let [pair] = pairs.as_slice() {
            let [use_site] = use_def.uses(pair.loaded) else {
                continue;
            };
            // Do not use a connected chain to admit a fan-out or a new
            // cross-block/long-lived value in the single-definition tier.
            let ops = &routine.blocks.iter().find(|b| b.id == block).unwrap().ops;
            let use_index = use_site.op_index().unwrap_or(ops.len());
            if use_site.block() == block
                && use_index > pair.load
                && use_index - pair.load - 1 <= MAX_BOUNDED_RELAY_GAP_OPS
                && !ops[pair.store + 1..use_index]
                    .iter()
                    .any(is_connected_relay_barrier)
            {
                singles.insert((block, pair.store), (facts.id, *pair));
            }
        }
    }

    for (&(block, _), &(home, pair)) in &singles {
        let ops = &routine.blocks.iter().find(|b| b.id == block).unwrap().ops;
        let mut value = pair.loaded;
        let mut previous = pair.load;
        // Follow an existing single-use def-use chain, not source syntax or
        // a particular operation sequence. A table load can consume the
        // preceding byte as an index and produce the next stored byte.
        while let [
            NirUseSite::Op {
                block: used_block,
                op_index,
                kind,
            },
        ] = use_def.uses(value)
        {
            if *used_block != block
                || *op_index <= previous
                || *op_index - pair.load - 1 > MAX_BOUNDED_RELAY_GAP_OPS
            {
                break;
            }
            if let Some(&(next_home, next_pair)) = singles.get(&(block, *op_index)) {
                if *kind == NirUseKind::StoreSource
                    && !ops[pair.store + 1..next_pair.load]
                        .iter()
                        .any(is_connected_relay_barrier)
                {
                    selected.extend([home, next_home]);
                }
                break;
            }
            let Some(next_value) = op_result(&ops[*op_index]) else {
                break;
            };
            value = next_value;
            previous = *op_index;
        }
    }
    selected
}

fn is_connected_relay_barrier(op: &NirOp) -> bool {
    is_bounded_relay_barrier(op) || matches!(op, NirOp::CopyBytes { .. })
}

/// Classifies the same bounded store/load intervals for both relay forms.
/// Pair count and connectivity are profitability decisions of the caller.
fn bounded_relay_pairs(
    routine: &NirRoutine,
    cfg: &NirCfg,
    facts: &NirStorageFacts,
) -> Option<(BlockId, Vec<BoundedRelayPair>)> {
    if facts.direct_access_ty.as_ref().and_then(|ty| ty.width) != Some(ByteSize::ONE)
        || facts.value_needed_at_exit
        || facts.direct_loads == 0
        || facts.direct_loads != facts.direct_stores
    {
        return None;
    }

    let mut access_blocks = facts.load_blocks.union(&facts.store_blocks).copied();
    let block_id = access_blocks.next()?;
    if access_blocks.next().is_some() || !cfg.reachable().contains(&block_id) {
        return None;
    }
    let block = routine.blocks.iter().find(|block| block.id == block_id)?;

    let mut pending_store = None;
    let mut pairs = Vec::new();
    for (op_index, op) in block.ops.iter().enumerate() {
        let access = match op {
            NirOp::Store { place, .. } if direct_storage_id(place) == Some(facts.id) => Some(false),
            NirOp::Load { place, .. } if direct_storage_id(place) == Some(facts.id) => Some(true),
            NirOp::VolatileLoad { place, .. } | NirOp::VolatileStore { place, .. }
                if direct_storage_id(place) == Some(facts.id) =>
            {
                return None;
            }
            _ => None,
        };

        match access {
            Some(false) => {
                if pending_store.replace(op_index).is_some() {
                    return None;
                }
            }
            Some(true) => {
                let store_index = pending_store.take()?;
                if op_index.saturating_sub(store_index + 1) > MAX_BOUNDED_RELAY_GAP_OPS
                    || block.ops[store_index + 1..op_index]
                        .iter()
                        .any(is_bounded_relay_barrier)
                {
                    return None;
                }
                pairs.push(BoundedRelayPair {
                    store: store_index,
                    load: op_index,
                    loaded: op_result(op)?,
                });
            }
            None => {}
        }
    }

    (pending_store.is_none() && pairs.len() == facts.direct_loads).then_some((block_id, pairs))
}

fn is_bounded_relay_barrier(op: &NirOp) -> bool {
    super::optimizer::binary_may_fault(op)
        || matches!(
            op,
            NirOp::VolatileLoad { .. }
                | NirOp::VolatileStore { .. }
                | NirOp::Call { .. }
                | NirOp::ForeignCode { .. }
                | NirOp::Unsupported { .. }
                | NirOp::Real(_)
        )
}

/// Finds word locals which are updated by an add/sub recurrence and used as
/// an array index in the same natural loop. This is deliberately structural:
/// the target-independent pass identifies the loop-carried computation, but
/// does not choose registers, zero-page addresses, or an addressing mode.
fn induction_address_homes(routine: &NirRoutine, cfg: &NirCfg) -> BTreeSet<NirStorageId> {
    let dominance = NirDominance::from_cfg(cfg);
    let loops = natural_loops(cfg, &dominance);
    if loops.is_empty() {
        return BTreeSet::new();
    }

    let mut indexed_uses = BTreeMap::<NirStorageId, BTreeSet<BlockId>>::new();
    let mut recurrence_updates = BTreeMap::<NirStorageId, BTreeSet<BlockId>>::new();
    for block in &routine.blocks {
        if !cfg.reachable().contains(&block.id) {
            continue;
        }
        let direct_loads = block
            .ops
            .iter()
            .filter_map(|op| match op {
                NirOp::Load { dest, place, .. } => {
                    direct_storage_id(place).map(|storage| (*dest, storage))
                }
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let binary_updates = block
            .ops
            .iter()
            .filter_map(|op| match op {
                NirOp::Binary {
                    dest,
                    op: NirBinaryOp::Add | NirBinaryOp::Sub,
                    left,
                    right,
                    ..
                } => Some((*dest, (left, right))),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();

        for op in &block.ops {
            match op {
                NirOp::Load { place, .. } | NirOp::Store { place, .. } => {
                    for index in place_index_values(place) {
                        let NirValue::Temp { id, .. } = index else {
                            continue;
                        };
                        let Some(storage) = direct_loads.get(id) else {
                            continue;
                        };
                        indexed_uses.entry(*storage).or_default().insert(block.id);
                    }
                }
                _ => {}
            }

            let NirOp::Store { place, src, ty } = op else {
                continue;
            };
            let Some(storage) = direct_storage_id(place) else {
                continue;
            };
            if ty.width != Some(ByteSize::new(2)) {
                continue;
            }
            let NirValue::Temp { id: src, .. } = src else {
                continue;
            };
            let Some((left, right)) = binary_updates.get(src) else {
                continue;
            };
            if value_is_direct_load_of(left, storage, &direct_loads)
                || value_is_direct_load_of(right, storage, &direct_loads)
            {
                recurrence_updates
                    .entry(storage)
                    .or_default()
                    .insert(block.id);
            }
        }
    }

    indexed_uses
        .into_iter()
        .filter_map(|(storage, uses)| {
            let updates = recurrence_updates.get(&storage)?;
            loops
                .iter()
                .any(|loop_blocks| {
                    uses.iter().any(|block| loop_blocks.contains(block))
                        && updates.iter().any(|block| loop_blocks.contains(block))
                })
                .then_some(storage)
        })
        .collect()
}

fn value_is_direct_load_of(
    value: &NirValue,
    storage: NirStorageId,
    direct_loads: &BTreeMap<TempId, NirStorageId>,
) -> bool {
    matches!(value, NirValue::Temp { id, .. } if direct_loads.get(id) == Some(&storage))
}

fn place_index_values(place: &NirPlace) -> Vec<&NirValue> {
    match &place.kind {
        NirPlaceKind::Index { index, .. } => vec![index],
        NirPlaceKind::Field { base, .. } => place_index_values(base),
        _ => Vec::new(),
    }
}

fn natural_loops(cfg: &NirCfg, dominance: &NirDominance) -> Vec<BTreeSet<BlockId>> {
    let mut loops = Vec::new();
    for source in cfg.reachable() {
        for header in cfg.successors(*source) {
            if !dominance.is_backedge(*source, *header) {
                continue;
            }
            let mut blocks = BTreeSet::from([*header, *source]);
            let mut work = vec![*source];
            while let Some(block) = work.pop() {
                for predecessor in cfg.predecessors(block) {
                    if *predecessor != *header && blocks.insert(*predecessor) {
                        work.push(*predecessor);
                    }
                }
            }
            if !loops.contains(&blocks) {
                loops.push(blocks);
            }
        }
    }
    loops
}

fn promote_home(routine: &mut NirRoutine, facts: &NirStorageFacts, next_temp: &mut u32) -> bool {
    let Some(ty) = facts.direct_access_ty.clone().or_else(|| facts.ty.clone()) else {
        return false;
    };
    let Some(place) = home_place(routine, facts.id, &ty) else {
        return false;
    };
    let cfg = NirCfg::from_routine(routine);
    let Some(entry) = cfg.entry() else {
        return false;
    };
    let access = HomeAccess::analyze(routine, &cfg, facts, &ty);
    let mut definitions = access.definition_blocks;
    let seed = matches!(facts.id, NirStorageId::Param(_)).then(|| fresh_temp(next_temp));
    if seed.is_some() {
        definitions.insert(entry);
    }
    let live_in = access
        .live_in
        .iter()
        .filter_map(|(block, live)| (*live).then_some(*block))
        .collect::<BTreeSet<_>>();
    let dominance = NirDominance::from_cfg(&cfg);
    let mut phi_blocks = dominance.pruned_iterated_frontier(&definitions, &live_in);
    phi_blocks.remove(&entry);

    let mut phi_temps = BTreeMap::new();
    for block in &mut routine.blocks {
        if !phi_blocks.contains(&block.id) {
            continue;
        }
        let dest = fresh_temp(next_temp);
        block.params.push(NirBlockParam {
            dest,
            ty: ty.clone(),
        });
        phi_temps.insert(block.id, dest);
    }

    let seed_value = seed.map(|id| NirValue::Temp { id, ty: ty.clone() });
    let mut context = RenameContext {
        routine_id: routine.id,
        storage: facts.id,
        private_invocation: facts.is_proven_private_to_invocation(),
        ty,
        place,
        value_needed_at_exit: facts.value_needed_at_exit,
        phi_temps,
        dominance,
        next_temp,
    };
    rename_block(
        routine,
        entry,
        seed_value,
        BTreeMap::new(),
        seed,
        &mut context,
    )
}

struct RenameContext<'a> {
    routine_id: RoutineId,
    storage: NirStorageId,
    private_invocation: bool,
    ty: NirType,
    place: NirPlace,
    value_needed_at_exit: bool,
    phi_temps: BTreeMap<BlockId, TempId>,
    dominance: NirDominance,
    next_temp: &'a mut u32,
}

fn rename_block(
    routine: &mut NirRoutine,
    block_id: BlockId,
    inherited: Option<NirValue>,
    mut replacements: BTreeMap<TempId, NirValue>,
    seed: Option<TempId>,
    context: &mut RenameContext<'_>,
) -> bool {
    let Some(block_index) = routine.blocks.iter().position(|block| block.id == block_id) else {
        return false;
    };
    let mut current = context
        .phi_temps
        .get(&block_id)
        .map(|id| NirValue::Temp {
            id: *id,
            ty: context.ty.clone(),
        })
        .or(inherited);

    let original_ops = std::mem::take(&mut routine.blocks[block_index].ops);
    let mut rewritten = Vec::with_capacity(original_ops.len().saturating_add(2));
    if seed.is_some() && block_id == context.dominance_root() {
        rewritten.push(NirOp::Load {
            dest: seed.expect("entry seed"),
            ty: context.ty.clone(),
            place: context.place.clone(),
        });
    }

    for mut op in original_ops {
        rewrite_op_values(&mut op, &replacements);
        if let NirOp::Store { place, src, ty } = &op
            && direct_storage_id(place) == Some(context.storage)
        {
            if ty.width != context.ty.width || !store_value_fits_home(src, &context.ty) {
                return false;
            }
            current = coerce_to_home_type(src.clone(), &mut rewritten, context);
            if current.is_none() {
                return false;
            }
            continue;
        }
        // Until an assignment or a block parameter supplies an SSA value,
        // memory is authoritative, including across calls that can change it.
        let Some(value) = &current else {
            rewritten.push(op);
            continue;
        };
        match &op {
            NirOp::Load { dest, place, .. }
                if direct_storage_id(place) == Some(context.storage) =>
            {
                replacements.insert(*dest, value.clone());
            }
            NirOp::Binary { .. }
                if super::optimizer::binary_may_fault(&op) && !context.private_invocation =>
            {
                rewritten.push(sync_store(context, value.clone()));
                let result = op_result(&op);
                rewritten.push(op);
                if let Some(result) = result {
                    replacements.remove(&result);
                }
            }
            NirOp::Call {
                callee, effects, ..
            } => {
                let (reads, writes) = call_access(
                    callee,
                    effects,
                    context.storage,
                    context.ty.width,
                    context.private_invocation,
                    context.routine_id,
                );
                if reads {
                    rewritten.push(sync_store(context, value.clone()));
                }
                let result = op_result(&op);
                rewritten.push(op);
                if let Some(result) = result {
                    replacements.remove(&result);
                }
                if writes {
                    let dest = fresh_temp(context.next_temp);
                    rewritten.push(reload(context, dest));
                    current = Some(NirValue::Temp {
                        id: dest,
                        ty: context.ty.clone(),
                    });
                }
            }
            NirOp::ForeignCode { effects, .. } => {
                let reads = effects.opaque
                    || memory_accesses_storage(
                        &effects.memory.reads,
                        context.storage,
                        context.ty.width,
                    );
                let writes = effects.opaque
                    || memory_accesses_storage(
                        &effects.memory.writes,
                        context.storage,
                        context.ty.width,
                    );
                if reads {
                    rewritten.push(sync_store(context, value.clone()));
                }
                rewritten.push(op);
                if writes {
                    let dest = fresh_temp(context.next_temp);
                    rewritten.push(reload(context, dest));
                    current = Some(NirValue::Temp {
                        id: dest,
                        ty: context.ty.clone(),
                    });
                }
            }
            NirOp::Unsupported { .. } => {
                rewritten.push(sync_store(context, value.clone()));
                rewritten.push(op);
                let dest = fresh_temp(context.next_temp);
                rewritten.push(reload(context, dest));
                current = Some(NirValue::Temp {
                    id: dest,
                    ty: context.ty.clone(),
                });
            }
            _ => {
                if let Some(result) = op_result(&op) {
                    replacements.remove(&result);
                }
                rewritten.push(op);
            }
        }
    }

    rewrite_terminator_values(&mut routine.blocks[block_index].terminator, &replacements);
    let terminal_fault = matches!(
        rewritten.last(),
        Some(NirOp::Call {
            callee: NirCallee::Fault(_),
            ..
        })
    );
    if context.value_needed_at_exit
        && !terminal_fault
        && is_observable_exit(&routine.blocks[block_index].terminator)
        && let Some(value) = current.clone()
    {
        rewritten.push(sync_store(context, value));
    }
    append_phi_arguments(
        &mut routine.blocks[block_index].terminator,
        current.clone(),
        &mut rewritten,
        context,
    );
    routine.blocks[block_index].ops = rewritten;

    let children = context.dominance.children(block_id).to_vec();
    for child in children {
        if !rename_block(
            routine,
            child,
            current.clone(),
            replacements.clone(),
            seed,
            context,
        ) {
            return false;
        }
    }
    true
}

impl RenameContext<'_> {
    fn dominance_root(&self) -> BlockId {
        self.dominance
            .root()
            .expect("promotion dominance tree has an entry")
    }
}

fn append_phi_arguments(
    terminator: &mut NirTerminator,
    mut current: Option<NirValue>,
    ops: &mut Vec<NirOp>,
    context: &mut RenameContext<'_>,
) {
    let mut append = |edge: &mut NirEdge| {
        if context.phi_temps.contains_key(&edge.target) {
            // A join can have an assigned predecessor and a memory-backed
            // predecessor. Read the latter after any calls on that path.
            let value = current.get_or_insert_with(|| {
                let dest = fresh_temp(context.next_temp);
                ops.push(reload(context, dest));
                NirValue::Temp {
                    id: dest,
                    ty: context.ty.clone(),
                }
            });
            edge.args.push(value.clone());
        }
    };
    match terminator {
        NirTerminator::Goto(edge) => append(edge),
        NirTerminator::Branch {
            then_edge,
            else_edge,
            ..
        } => {
            append(then_edge);
            append(else_edge);
        }
        NirTerminator::Open
        | NirTerminator::Fallthrough
        | NirTerminator::Return(_)
        | NirTerminator::Exit => {}
    }
}

fn coerce_to_home_type(
    value: NirValue,
    rewritten: &mut Vec<NirOp>,
    context: &mut RenameContext<'_>,
) -> Option<NirValue> {
    let actual = match &value {
        NirValue::IntegerConst { bits, .. } => {
            let width = context.ty.width?;
            let mask = if width.get() >= 8 {
                u64::MAX
            } else {
                (1_u64 << (width.get() * 8)) - 1
            };
            return (*bits <= mask).then(|| {
                let integer = context
                    .ty
                    .kind
                    .integer()
                    .expect("integer home must have integer type");
                NirValue::integer_const(*bits, integer)
            });
        }
        NirValue::Null { ty }
        | NirValue::AddressConst { ty, .. }
        | NirValue::StaticAddr { ty, .. }
        | NirValue::Temp { ty, .. }
        | NirValue::RoutineAddr { ty, .. } => ty.clone(),
        NirValue::Aggregate { .. } | NirValue::Param(_) | NirValue::GlobalAddr(_) => return None,
    };
    if actual == context.ty {
        return Some(value);
    }
    if actual.width != context.ty.width {
        return None;
    }
    let dest = fresh_temp(context.next_temp);
    rewritten.push(NirOp::Cast {
        dest,
        src: value,
        from: actual,
        to: context.ty.clone(),
        kind: NirCastKind::Integer,
    });
    Some(NirValue::Temp {
        id: dest,
        ty: context.ty.clone(),
    })
}

fn store_value_fits_home(value: &NirValue, home_ty: &NirType) -> bool {
    match value {
        NirValue::IntegerConst { bits, .. } => home_ty
            .width
            .is_some_and(|width| width.get() >= 8 || *bits < (1_u64 << (width.get() * 8))),
        _ => value_width(value) == home_ty.width,
    }
}

fn sync_store(context: &RenameContext<'_>, src: NirValue) -> NirOp {
    NirOp::Store {
        place: context.place.clone(),
        src,
        ty: context.ty.clone(),
    }
}

fn reload(context: &RenameContext<'_>, dest: TempId) -> NirOp {
    NirOp::Load {
        dest,
        ty: context.ty.clone(),
        place: context.place.clone(),
    }
}

fn home_place(routine: &NirRoutine, storage: NirStorageId, ty: &NirType) -> Option<NirPlace> {
    let kind = match storage {
        NirStorageId::Local(id) => {
            let local = routine.locals.iter().find(|local| local.id == id)?;
            NirPlaceKind::Local {
                id,
                name: local.name.clone(),
            }
        }
        NirStorageId::Param(id) => {
            let param = routine.params.iter().find(|param| param.id == id)?;
            NirPlaceKind::Param {
                id,
                name: param.name.clone(),
            }
        }
        NirStorageId::Global(_) => return None,
    };
    Some(NirPlace {
        kind,
        ty: Some(ty.clone()),
    })
}

struct HomeAccess {
    definition_blocks: BTreeSet<BlockId>,
    live_in: BTreeMap<BlockId, bool>,
}

impl HomeAccess {
    fn analyze(routine: &NirRoutine, cfg: &NirCfg, facts: &NirStorageFacts, ty: &NirType) -> Self {
        let mut blocks = BTreeMap::new();
        let mut definition_blocks = BTreeSet::new();
        for block in &routine.blocks {
            if !cfg.reachable().contains(&block.id) {
                continue;
            }
            let mut uses_before_definition = false;
            let mut defines = false;
            for op in &block.ops {
                match op {
                    NirOp::Load { place, .. } if direct_storage_id(place) == Some(facts.id) => {
                        uses_before_definition |= !defines;
                    }
                    NirOp::Store { place, .. } if direct_storage_id(place) == Some(facts.id) => {
                        defines = true;
                        definition_blocks.insert(block.id);
                    }
                    NirOp::Binary { .. }
                        if super::optimizer::binary_may_fault(op)
                            && !facts.is_proven_private_to_invocation() =>
                    {
                        uses_before_definition |= !defines;
                    }
                    NirOp::Call {
                        callee, effects, ..
                    } => {
                        let (reads, writes) = call_access(
                            callee,
                            effects,
                            facts.id,
                            ty.width,
                            facts.is_proven_private_to_invocation(),
                            routine.id,
                        );
                        uses_before_definition |= reads && !defines;
                        if writes {
                            defines = true;
                            definition_blocks.insert(block.id);
                        }
                    }
                    NirOp::ForeignCode { effects, .. } => {
                        let reads = effects.opaque
                            || memory_accesses_storage(&effects.memory.reads, facts.id, ty.width);
                        let writes = effects.opaque
                            || memory_accesses_storage(&effects.memory.writes, facts.id, ty.width);
                        uses_before_definition |= reads && !defines;
                        if writes {
                            defines = true;
                            definition_blocks.insert(block.id);
                        }
                    }
                    NirOp::Unsupported { .. } => {
                        uses_before_definition |= !defines;
                        defines = true;
                        definition_blocks.insert(block.id);
                    }
                    _ => {}
                }
            }
            if facts.value_needed_at_exit && is_observable_exit(&block.terminator) && !defines {
                uses_before_definition = true;
            }
            blocks.insert(
                block.id,
                HomeBlockAccess {
                    uses_before_definition,
                    defines,
                },
            );
        }
        let result = solve_dataflow(cfg, &StorageLivenessProblem { blocks });
        let live_in = cfg
            .reachable()
            .iter()
            .copied()
            .map(|block| (block, result.in_state(block).copied().unwrap_or(false)))
            .collect();
        Self {
            definition_blocks,
            live_in,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HomeBlockAccess {
    uses_before_definition: bool,
    defines: bool,
}

struct StorageLivenessProblem {
    blocks: BTreeMap<BlockId, HomeBlockAccess>,
}

impl NirDataflowProblem for StorageLivenessProblem {
    type State = bool;

    fn direction(&self) -> NirDataflowDirection {
        NirDataflowDirection::Backward
    }

    fn bottom(&self) -> Self::State {
        false
    }

    fn boundary(&self, _block: BlockId) -> Option<Self::State> {
        None
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        *into |= *other;
    }

    fn transfer(&self, block: BlockId, live_out: &Self::State) -> Self::State {
        let Some(access) = self.blocks.get(&block) else {
            return *live_out;
        };
        access.uses_before_definition || *live_out && !access.defines
    }
}

fn call_access(
    callee: &NirCallee,
    effects: &NirCallEffects,
    storage: NirStorageId,
    width: Option<ByteSize>,
    private_invocation: bool,
    routine_id: RoutineId,
) -> (bool, bool) {
    if matches!(callee, NirCallee::Fault(_)) {
        // Error handlers can observe static homes, so synchronize before the
        // failure. Fault adapters never return: there is no post-call value to
        // reload, nor an observable normal exit to synchronize afterwards.
        return (!private_invocation, false);
    }
    if private_invocation {
        // Unknown call effects cannot reach an address that never escaped the
        // caller's activation. Retain explicit regions as a conservative
        // override for manually constructed or future richer call effects.
        return (
            explicit_memory_accesses_storage(&effects.memory.reads, storage, width),
            explicit_memory_accesses_storage(&effects.memory.writes, storage, width),
        );
    }
    if effects.opaque
        || effects.may_call_external
        || matches!(callee, NirCallee::Indirect { .. })
        || matches!(callee, NirCallee::User { id, .. } if *id == routine_id)
    {
        return (true, true);
    }
    (
        memory_accesses_storage(&effects.memory.reads, storage, width),
        memory_accesses_storage(&effects.memory.writes, storage, width),
    )
}

fn explicit_memory_accesses_storage(
    access: &NirMemoryAccess,
    storage: NirStorageId,
    width: Option<ByteSize>,
) -> bool {
    matches!(access, NirMemoryAccess::Regions(_)) && memory_accesses_storage(access, storage, width)
}

fn memory_accesses_storage(
    access: &NirMemoryAccess,
    storage: NirStorageId,
    width: Option<ByteSize>,
) -> bool {
    match access {
        NirMemoryAccess::None => false,
        NirMemoryAccess::Regions(regions) => {
            let Some(width) = width else {
                return true;
            };
            let storage = NirMemoryRegion {
                kind: NirMemoryRegionKind::Storage(storage),
                offset: ByteOffset::ZERO,
                size: width,
            };
            regions.iter().any(|region| region.overlaps(&storage))
        }
        NirMemoryAccess::Unknown | NirMemoryAccess::All => true,
    }
}

fn is_observable_exit(terminator: &NirTerminator) -> bool {
    matches!(
        terminator,
        NirTerminator::Return(_) | NirTerminator::Exit | NirTerminator::Fallthrough
    )
}

fn fresh_temp(next_temp: &mut u32) -> TempId {
    let id = TempId(*next_temp);
    *next_temp = next_temp.saturating_add(1);
    id
}

fn op_result(op: &NirOp) -> Option<TempId> {
    match op {
        NirOp::Load { dest, .. }
        | NirOp::VolatileLoad { dest, .. }
        | NirOp::AddrOf { dest, .. }
        | NirOp::Unary { dest, .. }
        | NirOp::Cast { dest, .. }
        | NirOp::PointerOffset { dest, .. }
        | NirOp::Binary { dest, .. }
        | NirOp::Compare { dest, .. } => Some(*dest),
        NirOp::Call {
            result: Some(result),
            ..
        } => Some(result.dest),
        NirOp::Real(NirRealOp::Compare { result, .. })
        | NirOp::Real(NirRealOp::RealToInteger { result, .. }) => Some(*result),
        _ => None,
    }
}

fn rewrite_op_values(op: &mut NirOp, replacements: &BTreeMap<TempId, NirValue>) {
    match op {
        NirOp::Store { place, src, .. } | NirOp::VolatileStore { place, src, .. } => {
            rewrite_place_values(place, replacements);
            rewrite_value(src, replacements);
        }
        NirOp::Load { place, .. }
        | NirOp::VolatileLoad { place, .. }
        | NirOp::AddrOf { place, .. } => {
            rewrite_place_values(place, replacements);
        }
        NirOp::Unary { src, .. } | NirOp::Cast { src, .. } => rewrite_value(src, replacements),
        NirOp::Binary { left, right, .. } | NirOp::Compare { left, right, .. } => {
            rewrite_value(left, replacements);
            rewrite_value(right, replacements);
            super::optimizer::preserve_byte_result(op);
        }
        NirOp::PointerOffset { base, offset, .. } => {
            rewrite_value(base, replacements);
            rewrite_value(offset, replacements);
        }
        NirOp::Real(real) => rewrite_real_op_values(real, replacements),
        NirOp::Call {
            callee,
            args,
            aggregate_result,
            ..
        } => {
            if let Some(place) = aggregate_result {
                rewrite_place_values(place, replacements);
            }
            if let NirCallee::Indirect { target, .. } = callee {
                rewrite_value(target, replacements);
            }
            for arg in args {
                rewrite_value(arg, replacements);
            }
        }
        _ => {}
    }
}

fn rewrite_real_op_values(op: &mut NirRealOp, replacements: &BTreeMap<TempId, NirValue>) {
    match op {
        NirRealOp::Copy {
            destination,
            source,
        } => {
            rewrite_place_values(destination, replacements);
            if let NirRealSource::Place(source) = source {
                rewrite_place_values(source, replacements);
            }
        }
        NirRealOp::Unary {
            destination,
            operand,
            ..
        } => {
            rewrite_place_values(destination, replacements);
            rewrite_real_source_values(operand, replacements);
        }
        NirRealOp::Binary {
            destination,
            left,
            right,
            ..
        } => {
            rewrite_place_values(destination, replacements);
            rewrite_real_source_values(left, replacements);
            rewrite_real_source_values(right, replacements);
        }
        NirRealOp::Compare { left, right, .. } => {
            rewrite_real_source_values(left, replacements);
            rewrite_real_source_values(right, replacements);
        }
        NirRealOp::IntegerToReal {
            destination,
            source,
            ..
        } => {
            rewrite_place_values(destination, replacements);
            rewrite_value(source, replacements);
        }
        NirRealOp::RealToInteger { source, .. } => {
            rewrite_place_values(source, replacements);
        }
    }
}

fn rewrite_place_values(place: &mut NirPlace, replacements: &BTreeMap<TempId, NirValue>) {
    match &mut place.kind {
        NirPlaceKind::Deref { addr } => rewrite_value(addr, replacements),
        NirPlaceKind::Index {
            base_addr, index, ..
        } => {
            rewrite_value(base_addr, replacements);
            rewrite_value(index, replacements);
        }
        NirPlaceKind::Field { base, .. } => rewrite_place_values(base, replacements),
        _ => {}
    }
}

fn rewrite_real_source_values(
    source: &mut NirRealSource,
    replacements: &BTreeMap<TempId, NirValue>,
) {
    if let NirRealSource::Place(place) = source {
        rewrite_place_values(place, replacements);
    }
}

fn rewrite_value(value: &mut NirValue, replacements: &BTreeMap<TempId, NirValue>) {
    if let NirValue::Aggregate { place } = value {
        rewrite_place_values(place, replacements);
    }
    let mut visited = BTreeSet::new();
    while let NirValue::Temp { id, .. } = value {
        if !visited.insert(*id) {
            break;
        }
        let Some(replacement) = replacements.get(id) else {
            break;
        };
        if value_width(replacement) != value_width(value) {
            break;
        }
        *value = replacement.clone();
    }
}

fn rewrite_terminator_values(
    terminator: &mut NirTerminator,
    replacements: &BTreeMap<TempId, NirValue>,
) {
    match terminator {
        NirTerminator::Goto(edge) => {
            for arg in &mut edge.args {
                rewrite_value(arg, replacements);
            }
        }
        NirTerminator::Branch {
            condition,
            then_edge,
            else_edge,
        } => {
            rewrite_value(condition, replacements);
            for arg in then_edge.args.iter_mut().chain(&mut else_edge.args) {
                rewrite_value(arg, replacements);
            }
        }
        NirTerminator::Return(Some(value)) => rewrite_value(value, replacements),
        _ => {}
    }
}

fn collect_temps(blocks: &[NirBlock]) -> Vec<NirTemp> {
    let mut temps = Vec::new();
    for block in blocks {
        temps.extend(block.params.iter().map(|param| NirTemp {
            id: param.dest,
            ty: param.ty.clone(),
            def: NirTempDef {
                block: block.id,
                op_index: None,
            },
        }));
        for (op_index, op) in block.ops.iter().enumerate() {
            let Some(dest) = op_result(op) else {
                continue;
            };
            let ty = match op {
                NirOp::Load { ty, .. }
                | NirOp::VolatileLoad { ty, .. }
                | NirOp::AddrOf { ty, .. }
                | NirOp::Unary { ty, .. }
                | NirOp::PointerOffset { ty, .. }
                | NirOp::Binary { ty, .. }
                | NirOp::Compare { ty, .. } => ty,
                NirOp::Cast { to, .. } => to,
                NirOp::Call {
                    result: Some(result),
                    ..
                } => &result.ty,
                NirOp::Real(NirRealOp::Compare { result_type, .. })
                | NirOp::Real(NirRealOp::RealToInteger { result_type, .. }) => result_type,
                _ => continue,
            };
            temps.push(NirTemp {
                id: dest,
                ty: ty.clone(),
                def: NirTempDef {
                    block: block.id,
                    op_index: Some(op_index),
                },
            });
        }
    }
    temps
}

#[cfg(test)]
#[path = "promotion_connected_tests.rs"]
mod connected_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nir::{LocalId, NirLocalBacking, NirStorageClass, NirTypeKind, direct_storage_id};

    fn byte_type() -> NirType {
        NirType {
            kind: NirTypeKind::U8,
            summary: "Byte".to_string(),
            width: Some(crate::target::ByteSize::ONE),
            pointer: false,
        }
    }

    fn card_type() -> NirType {
        NirType {
            kind: NirTypeKind::U16,
            summary: "Card".to_string(),
            width: Some(crate::target::ByteSize::new(2)),
            pointer: false,
        }
    }

    fn byte_pointer_type() -> NirType {
        NirType {
            kind: NirTypeKind::Pointer {
                pointee: Some(Box::new(NirTypeKind::U8)),
                address_space: crate::target::TargetLayout::DATA_ADDRESS_SPACE,
            },
            summary: "Byte*".to_string(),
            width: Some(crate::target::ByteSize::new(2)),
            pointer: true,
        }
    }

    fn local_place() -> NirPlace {
        NirPlace {
            kind: NirPlaceKind::Local {
                id: LocalId(0),
                name: "value".to_string(),
            },
            ty: Some(byte_type()),
        }
    }

    fn store(value: u8) -> NirOp {
        NirOp::Store {
            place: local_place(),
            src: NirValue::ConstU8(value),
            ty: byte_type(),
        }
    }

    fn store_temp(temp: u32) -> NirOp {
        NirOp::Store {
            place: local_place(),
            src: NirValue::Temp {
                id: TempId(temp),
                ty: byte_type(),
            },
            ty: byte_type(),
        }
    }

    fn load(dest: u32) -> NirOp {
        NirOp::Load {
            dest: TempId(dest),
            ty: byte_type(),
            place: local_place(),
        }
    }

    fn edge(target: u32) -> NirEdge {
        NirEdge {
            target: BlockId(target),
            args: Vec::new(),
        }
    }

    fn block(id: u32, ops: Vec<NirOp>, terminator: NirTerminator) -> NirBlock {
        NirBlock {
            id: BlockId(id),
            label: format!("bb{id}"),
            params: Vec::new(),
            ops,
            terminator,
        }
    }

    fn program(blocks: Vec<NirBlock>) -> NirProgram {
        let mut routine = NirRoutine {
            inline: Default::default(),
            id: crate::nir::RoutineId(0),
            signature: crate::nir::NirCallableSignature::default(),
            convention: crate::nir::NirCallConvention::TargetPublic,
            activation: crate::nir::NirActivationModel::ClassicStatic,
            entry: crate::nir::NirRoutineEntry::default(),
            name: "Main".to_string(),
            params: Vec::new(),
            locals: vec![NirLocal {
                id: LocalId(0),
                name: "value".to_string(),
                kind: "Byte".to_string(),
                purpose: NirLocalPurpose::Storage,
                storage: NirStorageClass::Scalar,
                duration: crate::nir::NirStorageDuration::RoutineStatic,
                layout: crate::nir::NirObjectLayout::byte(),
                ty: byte_type(),
                backing: NirLocalBacking::Ordinary,
                init: None,
            }],
            temps: Vec::new(),
            notes: Vec::new(),
            blocks,
        };
        routine.temps = collect_temps(&routine.blocks);
        NirProgram {
            target_layout: crate::target::TargetLayout::atari_6502(),
            runtime_bindings: Vec::new(),
            globals: Vec::new(),
            statics: Vec::new(),
            routines: vec![routine],
        }
    }

    fn native(mut program: NirProgram) -> NirProgram {
        program.target_layout = crate::target::TargetLayout::motorola_68000();
        for routine in &mut program.routines {
            routine.activation = crate::nir::NirActivationModel::NativeReentrant;
            for local in &mut routine.locals {
                local.duration = crate::nir::NirStorageDuration::Automatic;
            }
        }
        program
    }

    fn recursive_unknown_call() -> NirOp {
        NirOp::Call {
            aggregate_result: None,
            callee: NirCallee::User {
                id: crate::nir::RoutineId(0),
                name: "Main".to_string(),
            },
            args: Vec::new(),
            result: None,
            signature: Some(crate::nir::NirCallableSignature::default()),
            effects: NirCallEffects {
                memory: NirMemoryEffects {
                    reads: NirMemoryAccess::Unknown,
                    writes: NirMemoryAccess::Unknown,
                },
                may_call_external: false,
                opaque: true,
            },
        }
    }

    fn benign_call_barrier() -> NirOp {
        NirOp::Call {
            aggregate_result: None,
            callee: NirCallee::User {
                id: crate::nir::RoutineId(0),
                name: "Main".to_string(),
            },
            args: Vec::new(),
            result: None,
            signature: Some(crate::nir::NirCallableSignature::default()),
            effects: NirCallEffects {
                memory: NirMemoryEffects {
                    reads: NirMemoryAccess::None,
                    writes: NirMemoryAccess::None,
                },
                may_call_external: false,
                opaque: false,
            },
        }
    }

    fn foreign_code_barrier() -> NirOp {
        NirOp::ForeignCode {
            code: NirForeignCode {
                target: crate::target::TargetId::Atari6502,
                kind: NirForeignCodeKind::InlineAssembly,
                payload: NirForeignCodePayload::Bytes {
                    bytes: vec![0xEA],
                    relocations: Vec::new(),
                },
                source: String::new(),
                span: crate::source::Span::new(0, 0),
            },
            effects: NirMachineEffects {
                memory: NirMemoryEffects {
                    reads: NirMemoryAccess::None,
                    writes: NirMemoryAccess::None,
                },
                may_call_external: false,
                opaque: false,
            },
        }
    }

    fn volatile_load_barrier(dest: u32) -> NirOp {
        NirOp::VolatileLoad {
            dest: TempId(dest),
            ty: byte_type(),
            place: NirPlace {
                kind: NirPlaceKind::Absolute(crate::target::AddressValue::data(0xD000)),
                ty: Some(byte_type()),
            },
        }
    }

    #[test]
    fn promotes_a_hot_loop_home_with_one_pruned_block_parameter() {
        let program = program(vec![
            block(
                0,
                Vec::new(),
                NirTerminator::Branch {
                    condition: NirValue::ConstU8(1),
                    then_edge: edge(4),
                    else_edge: edge(5),
                },
            ),
            block(
                1,
                (0..MIN_HOT_HOME_LOADS as u32).map(load).collect(),
                NirTerminator::Branch {
                    condition: NirValue::ConstU8(1),
                    then_edge: edge(2),
                    else_edge: edge(3),
                },
            ),
            block(2, vec![store(1)], NirTerminator::Goto(edge(1))),
            block(3, Vec::new(), NirTerminator::Return(None)),
            block(4, vec![store(0)], NirTerminator::Goto(edge(1))),
            block(
                5,
                vec![recursive_unknown_call()],
                NirTerminator::Goto(edge(3)),
            ),
        ]);

        let promoted =
            promote_program(&program, NirPromotionPolicy::Conservative).expect("promote loop home");
        let routine = &promoted.routines[0];
        assert!(routine.blocks[0].ops.is_empty());
        assert!(matches!(
            routine.blocks[5].ops.as_slice(),
            [NirOp::Call { .. }]
        ));
        assert_eq!(routine.blocks[1].params.len(), 1);
        assert!(matches!(
            &routine.blocks[4].terminator,
            NirTerminator::Goto(NirEdge { args, .. }) if args.len() == 1
        ));
        assert!(matches!(
            &routine.blocks[2].terminator,
            NirTerminator::Goto(NirEdge { args, .. }) if args.len() == 1
        ));
        assert!(routine.blocks.iter().flat_map(|block| &block.ops).all(
            |op| !matches!(op, NirOp::Load { place, .. } | NirOp::Store { place, .. }
                if direct_storage_id(place) == Some(NirStorageId::Local(LocalId(0))))
        ));
    }

    #[test]
    fn a_shared_observer_joins_the_assigned_value_with_memory_after_a_call() {
        let mut assigned = vec![store(41)];
        assigned.extend((0..MIN_HOT_HOME_LOADS as u32).map(load));
        let fault = NirOp::Binary {
            dest: TempId(10),
            ty: byte_type(),
            op: NirBinaryOp::Div,
            left: NirValue::ConstU8(7),
            right: NirValue::Temp {
                id: TempId(9),
                ty: byte_type(),
            },
        };
        for observer in [recursive_unknown_call(), fault] {
            let input = program(vec![
                block(
                    0,
                    vec![volatile_load_barrier(9)],
                    NirTerminator::Branch {
                        condition: NirValue::ConstU8(1),
                        then_edge: edge(1),
                        else_edge: edge(2),
                    },
                ),
                block(
                    1,
                    vec![recursive_unknown_call()],
                    NirTerminator::Goto(edge(3)),
                ),
                block(2, assigned.clone(), NirTerminator::Goto(edge(3))),
                block(3, vec![observer.clone()], NirTerminator::Return(None)),
            ]);
            let promoted = promote_program(&input, NirPromotionPolicy::Conservative).unwrap();
            let blocks = &promoted.routines[0].blocks;
            let [NirOp::Call { .. }, NirOp::Load { dest, place, .. }] = &blocks[1].ops[..] else {
                panic!("expected the incoming memory value after the call")
            };
            assert_eq!(place, &local_place());
            assert!(matches!(&blocks[1].terminator, NirTerminator::Goto(edge)
                if matches!(&edge.args[..], [NirValue::Temp { id, .. }] if id == dest)));
            assert!(matches!(&blocks[2].terminator, NirTerminator::Goto(edge)
                if matches!(&edge.args[..], [NirValue::IntegerConst { bits: 41, .. }])));
            let [param] = &blocks[3].params[..] else {
                panic!("expected a live join")
            };
            assert!(
                matches!(&blocks[3].ops[..], [NirOp::Store { place, src: NirValue::Temp { id, .. }, .. }, op, ..]
                if place == &local_place() && id == &param.dest && op == &observer)
            );
        }
    }

    #[test]
    fn arithmetic_fault_syncs_promoted_fixed_homes_but_not_private_invocation_homes() {
        for operation in [NirBinaryOp::Div, NirBinaryOp::Mod] {
            let mut ops = vec![volatile_load_barrier(8), store(41)];
            ops.extend((0..MIN_HOT_HOME_LOADS as u32).map(load));
            ops.push(NirOp::Binary {
                dest: TempId(9),
                ty: byte_type(),
                op: operation,
                left: NirValue::ConstU8(7),
                right: NirValue::Temp {
                    id: TempId(8),
                    ty: byte_type(),
                },
            });
            ops.push(store(42));
            let program = program(vec![block(0, ops, NirTerminator::Return(None))]);
            for private in [false, true] {
                let input = if private {
                    native(program.clone())
                } else {
                    program.clone()
                };
                let promoted = promote_program(&input, NirPromotionPolicy::Conservative)
                    .expect("promote across arithmetic fault");
                let elided = crate::nir::home_elision::elide_program(&promoted).unwrap();
                let ops = &elided.routines[0].blocks[0].ops;
                assert!(
                    !ops.iter().any(|op| matches!(op, NirOp::Load { .. })),
                    "home was promoted"
                );
                let fault = ops
                    .iter()
                    .position(|op| matches!(op, NirOp::Binary { .. }))
                    .unwrap();
                let saved = ops.iter().position(|op| {
                    matches!(
                        op,
                        NirOp::Store {
                            src: NirValue::IntegerConst { bits: 41, .. },
                            ..
                        }
                    )
                });
                if private {
                    assert!(
                        saved.is_none(),
                        "a private invocation home is not error-observable"
                    );
                } else {
                    assert!(saved.is_some_and(|saved| saved < fault), "{ops:#?}");
                }
            }
        }
    }

    #[test]
    fn pressure_guard_leaves_a_cold_home_in_storage_form() {
        let program = program(vec![block(
            0,
            vec![store(3), load(0)],
            NirTerminator::Return(None),
        )]);

        let promoted =
            promote_program(&program, NirPromotionPolicy::Conservative).expect("retain cold home");
        assert_eq!(promoted, program);
    }

    #[test]
    fn promotes_a_bounded_two_definition_byte_relay() {
        let program = program(vec![block(
            0,
            vec![store(3), load(0), store_temp(0), load(1)],
            NirTerminator::Return(None),
        )]);

        let promoted = promote_program(&program, NirPromotionPolicy::Conservative)
            .expect("promote bounded byte relay");
        let routine = &promoted.routines[0];
        assert!(routine.blocks[0].ops.iter().all(|op| {
            !matches!(
                op,
                NirOp::Load { place, .. } | NirOp::Store { place, .. }
                    if direct_storage_id(place) == Some(NirStorageId::Local(LocalId(0)))
            )
        }));
    }

    #[test]
    fn bounded_relay_rejects_multiple_reads_of_one_definition() {
        let program = program(vec![block(
            0,
            vec![store(3), load(0), load(1), store_temp(1), load(2)],
            NirTerminator::Return(None),
        )]);

        let promoted = promote_program(&program, NirPromotionPolicy::Conservative)
            .expect("retain multiply-read relay");
        assert_eq!(promoted, program);
    }

    #[test]
    fn bounded_relay_rejects_a_cross_block_value() {
        let program = program(vec![
            block(0, vec![store(3)], NirTerminator::Goto(edge(1))),
            block(
                1,
                vec![load(0), store_temp(0), load(1)],
                NirTerminator::Return(None),
            ),
        ]);

        let promoted = promote_program(&program, NirPromotionPolicy::Conservative)
            .expect("retain cross-block relay");
        assert_eq!(promoted, program);
    }

    #[test]
    fn bounded_relay_rejects_a_call_crossing_value() {
        let program = program(vec![block(
            0,
            vec![
                store(3),
                benign_call_barrier(),
                load(0),
                store_temp(0),
                load(1),
            ],
            NirTerminator::Return(None),
        )]);

        let promoted = promote_program(&program, NirPromotionPolicy::Conservative)
            .expect("retain call-crossing relay");
        assert_eq!(promoted, program);
    }

    #[test]
    fn bounded_relay_rejects_foreign_unsupported_and_volatile_barriers() {
        let barriers = [
            foreign_code_barrier(),
            NirOp::Unsupported {
                note: "test barrier".to_string(),
            },
            volatile_load_barrier(2),
        ];

        for barrier in barriers {
            let program = program(vec![block(
                0,
                vec![store(3), barrier, load(0), store_temp(0), load(1)],
                NirTerminator::Return(None),
            )]);

            let promoted = promote_program(&program, NirPromotionPolicy::Conservative)
                .expect("retain barrier-crossing relay");
            assert_eq!(promoted, program);
        }
    }

    #[test]
    fn bounded_relay_rejects_address_taken_storage() {
        let program = program(vec![block(
            0,
            vec![
                NirOp::AddrOf {
                    pointee_volatile: false,
                    dest: TempId(0),
                    ty: byte_pointer_type(),
                    place: local_place(),
                },
                store(3),
                load(1),
                store_temp(1),
                load(2),
            ],
            NirTerminator::Return(None),
        )]);

        let promoted = promote_program(&program, NirPromotionPolicy::Conservative)
            .expect("retain address-taken relay");
        assert_eq!(promoted, program);
    }

    #[test]
    fn bounded_relay_rejects_word_storage() {
        let ty = card_type();
        let place = NirPlace {
            kind: NirPlaceKind::Local {
                id: LocalId(0),
                name: "value".to_string(),
            },
            ty: Some(ty.clone()),
        };
        let store = |src| NirOp::Store {
            place: place.clone(),
            src,
            ty: ty.clone(),
        };
        let load = |dest| NirOp::Load {
            dest: TempId(dest),
            ty: ty.clone(),
            place: place.clone(),
        };
        let mut program = program(vec![block(
            0,
            vec![
                store(NirValue::ConstU16(3)),
                load(0),
                store(NirValue::Temp {
                    id: TempId(0),
                    ty: ty.clone(),
                }),
                load(1),
            ],
            NirTerminator::Return(None),
        )]);
        let local = &mut program.routines[0].locals[0];
        local.kind = "Card".to_string();
        local.layout = crate::nir::NirObjectLayout::new(
            crate::target::ByteSize::new(2),
            crate::target::ByteSize::ONE,
        );
        local.ty = ty;
        program.routines[0].temps = collect_temps(&program.routines[0].blocks);

        let promoted =
            promote_program(&program, NirPromotionPolicy::Conservative).expect("retain word relay");
        assert_eq!(promoted, program);
    }

    #[test]
    fn promoted_homes_sync_before_a_fault_and_never_reload_or_store_after_it() {
        let mut ops = vec![store(41)];
        ops.extend((0..MIN_HOT_HOME_LOADS as u32).map(load));
        ops.push(NirOp::Call {
            callee: NirCallee::Fault(crate::runtime_fault::RuntimeFault::InvalidVariantTag),
            args: Vec::new(),
            result: None,
            aggregate_result: None,
            signature: None,
            effects: NirCallEffects {
                memory: NirMemoryEffects {
                    reads: NirMemoryAccess::Unknown,
                    writes: NirMemoryAccess::Unknown,
                },
                may_call_external: true,
                opaque: true,
            },
        });
        let input = program(vec![block(0, ops, NirTerminator::Exit)]);
        let classic = promote_program(&input, NirPromotionPolicy::Conservative)
            .expect("terminal fault remains verifier-clean");
        assert!(matches!(
            classic.routines[0].blocks[0].ops.as_slice(),
            [
                NirOp::Store { .. },
                NirOp::Call {
                    callee: NirCallee::Fault(_),
                    ..
                }
            ]
        ));
        let native = promote_program(&native(input), NirPromotionPolicy::Conservative)
            .expect("private automatic fault home");
        assert!(matches!(
            native.routines[0].blocks[0].ops.as_slice(),
            [NirOp::Call {
                callee: NirCallee::Fault(_),
                ..
            }]
        ));
    }

    #[test]
    fn recursive_call_uses_a_fresh_automatic_home_but_the_classic_home_is_shared() {
        let mut ops = vec![store(3), recursive_unknown_call()];
        ops.extend((0..MIN_HOT_HOME_LOADS as u32).map(load));
        let input = program(vec![block(0, ops, NirTerminator::Return(None))]);

        let classic = promote_program(&input, NirPromotionPolicy::Conservative)
            .expect("promote classic recursive home");
        assert!(classic.routines[0].blocks[0].ops.iter().any(|op| {
            matches!(op, NirOp::Load { place, .. } | NirOp::Store { place, .. }
                if direct_storage_id(place) == Some(NirStorageId::Local(LocalId(0))))
        }));

        let native = promote_program(&native(input), NirPromotionPolicy::Conservative)
            .expect("promote native recursive home");
        assert!(native.routines[0].blocks[0].ops.iter().all(|op| {
            !matches!(op, NirOp::Load { place, .. } | NirOp::Store { place, .. }
                if direct_storage_id(place) == Some(NirStorageId::Local(LocalId(0))))
        }));
        assert!(matches!(
            native.routines[0].blocks[0].ops.as_slice(),
            [NirOp::Call { .. }]
        ));
    }

    #[test]
    fn promotes_a_word_induction_home_used_by_an_indexed_address() {
        let word = card_type();
        let word_place = NirPlace {
            kind: NirPlaceKind::Local {
                id: LocalId(0),
                name: "index".to_string(),
            },
            ty: Some(word.clone()),
        };
        let load_word = |dest| NirOp::Load {
            dest: TempId(dest),
            ty: word.clone(),
            place: word_place.clone(),
        };
        let mut routine = NirRoutine {
            inline: Default::default(),
            id: crate::nir::RoutineId(0),
            signature: crate::nir::NirCallableSignature::default(),
            convention: crate::nir::NirCallConvention::TargetPublic,
            activation: crate::nir::NirActivationModel::ClassicStatic,
            entry: crate::nir::NirRoutineEntry::default(),
            name: "Main".to_string(),
            params: Vec::new(),
            locals: vec![NirLocal {
                id: LocalId(0),
                name: "index".to_string(),
                kind: "Card".to_string(),
                purpose: NirLocalPurpose::Storage,
                storage: NirStorageClass::Scalar,
                duration: crate::nir::NirStorageDuration::RoutineStatic,
                layout: crate::nir::NirObjectLayout::new(
                    crate::target::ByteSize::new(2),
                    crate::target::ByteSize::ONE,
                ),
                ty: word.clone(),
                backing: NirLocalBacking::Ordinary,
                init: None,
            }],
            temps: Vec::new(),
            notes: Vec::new(),
            blocks: vec![
                block(
                    0,
                    vec![NirOp::Store {
                        place: word_place.clone(),
                        src: NirValue::ConstU8(0),
                        ty: word.clone(),
                    }],
                    NirTerminator::Goto(edge(1)),
                ),
                block(
                    1,
                    vec![
                        load_word(0),
                        NirOp::Load {
                            dest: TempId(1),
                            ty: byte_type(),
                            place: NirPlace {
                                kind: NirPlaceKind::Index {
                                    base_addr: NirValue::ConstU16(0x4000),
                                    index: NirValue::Temp {
                                        id: TempId(0),
                                        ty: word.clone(),
                                    },
                                    elem_ty: byte_type(),
                                    elem_size: ByteSize::ONE,
                                },
                                ty: Some(byte_type()),
                            },
                        },
                        load_word(2),
                    ],
                    NirTerminator::Branch {
                        condition: NirValue::ConstU8(1),
                        then_edge: edge(2),
                        else_edge: edge(3),
                    },
                ),
                block(
                    2,
                    vec![
                        load_word(3),
                        NirOp::Binary {
                            dest: TempId(4),
                            ty: word.clone(),
                            op: NirBinaryOp::Add,
                            left: NirValue::Temp {
                                id: TempId(3),
                                ty: word.clone(),
                            },
                            right: NirValue::ConstU8(1),
                        },
                        NirOp::Store {
                            place: word_place.clone(),
                            src: NirValue::Temp {
                                id: TempId(4),
                                ty: word.clone(),
                            },
                            ty: word.clone(),
                        },
                    ],
                    NirTerminator::Goto(edge(1)),
                ),
                block(3, Vec::new(), NirTerminator::Return(None)),
            ],
        };
        routine.temps = collect_temps(&routine.blocks);
        let program = NirProgram {
            target_layout: crate::target::TargetLayout::atari_6502(),
            runtime_bindings: Vec::new(),
            globals: Vec::new(),
            statics: Vec::new(),
            routines: vec![routine],
        };

        let promoted = promote_program(&program, NirPromotionPolicy::Conservative)
            .expect("promote indexed induction home");
        let routine = &promoted.routines[0];
        assert_eq!(routine.blocks[1].params[0].ty, word);
        assert!(matches!(
            &routine.blocks[0].terminator,
            NirTerminator::Goto(NirEdge { args, .. })
                if args == &[NirValue::ConstU16(0)]
        ));
        assert!(routine.blocks.iter().flat_map(|block| &block.ops).all(
            |op| !matches!(op, NirOp::Load { place, .. } | NirOp::Store { place, .. }
                if direct_storage_id(place) == Some(NirStorageId::Local(LocalId(0))))
        ));
    }
}
