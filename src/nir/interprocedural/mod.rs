//! Candidate discovery on one verified, optimized program. A common literal
//! is only a hypothesis. The load must also be reached by an establishing store.
use super::analysis::{
    storage_references::{op_references, terminator_references},
    use_def::NirUseDef,
};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

mod flow;
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Uses {
    writers: BTreeSet<RoutineId>,
    readers: BTreeSet<RoutineId>,
    compared: bool,
    literal: Option<NirValue>,
    rejected: bool,
}

type Pair = (RoutineId, RoutineId);
type Block = (RoutineId, BlockId);

struct Index<'a> {
    routines: BTreeMap<RoutineId, &'a NirRoutine>,
    blocks: BTreeMap<Block, &'a NirBlock>,
    calls: BTreeSet<Pair>,
    entries: BTreeSet<RoutineId>,
    constants: BTreeMap<SymbolId, NirValue>,
    storage: BTreeMap<RoutineId, NirRoutineStorageAnalysis>,
    excluded: BTreeSet<SymbolId>,
}

fn compared(b: &NirBlock, defs: &NirUseDef) -> Vec<TempId> {
    let NirTerminator::Branch {
        condition: NirValue::Temp { id, .. },
        ..
    } = &b.terminator
    else {
        return vec![];
    };
    let Some(def) = defs.unique_definition(*id) else {
        return vec![];
    };
    if def.block != b.id {
        return vec![];
    }
    match def.op_index.map(|i| &b.ops[i]) {
        Some(NirOp::Compare { left, right, .. }) => [left, right]
            .into_iter()
            .filter_map(|v| match v {
                NirValue::Temp { id, .. } => Some(*id),
                _ => None,
            })
            .collect(),
        _ => vec![*id],
    }
}

fn candidates(program: &NirProgram) -> BTreeMap<SymbolId, NirValue> {
    let mut objects = BTreeMap::new();
    for g in &program.globals {
        if g.array.is_none()
            && g.backing == NirGlobalBacking::Ordinary
            && let Some(t) = g.ty.as_ref().and_then(|ty| ty.kind.integer())
            && t.storage_width() == g.storage_size
        {
            objects.insert(g.id, (t, Uses::default()));
        }
    }
    if objects.is_empty() {
        return BTreeMap::new();
    }
    for r in &program.routines {
        let defs = NirUseDef::from_routine(r);
        for b in &r.blocks {
            let tests = compared(b, &defs);
            for op in &b.ops {
                // Unresolved machine entries can bypass the source call graph.
                if matches!(op, NirOp::ForeignCode { .. } | NirOp::Unsupported { .. }) {
                    return BTreeMap::new();
                }
                match op {
                    NirOp::Load { dest, place, ty }
                        if let NirPlaceKind::Global { id, .. } = place.kind =>
                    {
                        if let Some((t, u)) = objects.get_mut(&id) {
                            u.readers.insert(r.id);
                            u.compared |= tests.contains(dest);
                            u.rejected |= ty.kind.integer() != Some(*t);
                        }
                    }
                    NirOp::Store { place, src, ty }
                        if let NirPlaceKind::Global { id, .. } = place.kind =>
                    {
                        if let Some((t, u)) = objects.get_mut(&id) {
                            u.writers.insert(r.id);
                            u.rejected |= ty.kind.integer() != Some(*t)
                                || !matches!(src,NirValue::IntegerConst{ty,..} if ty==t)
                                || u.literal.as_ref().is_some_and(|v| v != src);
                            u.literal = Some(src.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    objects
        .into_iter()
        .filter_map(|(id, (_, u))| {
            if u.rejected || !u.compared || (u.writers.len() == 1 && u.readers == u.writers) {
                return None;
            }
            Some((id, u.literal?))
        })
        .collect()
}

// Only direct, nonvolatile accesses to the complete cell are eligible.
// Check non-scalar operations, effects and data references in other routines too.
fn excluded(program: &NirProgram, storage: &NirProgramStorageAnalysis) -> BTreeSet<SymbolId> {
    let mut bad = BTreeSet::new();
    for g in &program.globals {
        // The declared width of an unsized array is its element width.
        // Its pointer cell has the descriptor's storage width instead.
        if g.array.as_ref().is_some_and(|a| {
            !a.pointer_backed
                || a.length.is_some()
                || g.storage_size != program.target_layout.data_pointer.size_bytes
        }) {
            bad.insert(g.id);
        }
        if let NirGlobalBacking::Alias { target, .. } = g.backing {
            bad.insert(target);
        }
    }
    for (r, st) in program.routines.iter().zip(&storage.routines) {
        for l in &r.locals {
            if let NirLocalBacking::GlobalAlias { target, .. } = l.backing {
                bad.insert(target);
            }
        }
        for (&id, f) in &st.homes {
            if let NirStorageId::Global(id) = id
                && (!f.is_value_trackable()
                    || f.address_taken
                    || f.address_required
                    || f.address_in_data
                    || f.machine_visible)
            {
                bad.insert(id);
            }
        }
        for b in &r.blocks {
            for op in &b.ops {
                let direct = match op {
                    NirOp::Load { place, .. } | NirOp::Store { place, .. } => {
                        direct_storage_id(place)
                    }
                    _ => None,
                };
                for id in op_references(op) {
                    if Some(id) != direct
                        && let NirStorageId::Global(g) = id
                    {
                        bad.insert(g);
                    }
                }
            }
            for id in terminator_references(&b.terminator) {
                if let NirStorageId::Global(g) = id {
                    bad.insert(g);
                }
            }
        }
    }
    bad
}

fn calls(p: &NirProgram) -> BTreeSet<Pair> {
    let mut pairs = BTreeSet::new();
    for r in &p.routines {
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            if let NirOp::Call {
                callee: NirCallee::User { id, .. },
                ..
            } = op
            {
                pairs.insert((r.id, *id));
            }
        }
    }
    pairs
}

impl<'a> Index<'a> {
    fn new(p: &'a NirProgram, extra: &BTreeSet<RoutineId>) -> Option<Self> {
        let mut constants = candidates(p);
        if constants.is_empty() {
            return None;
        }
        let storage = analyze_program_storage(p);
        let bad = excluded(p, &storage);
        constants.retain(|id, _| !bad.contains(id));
        if constants.is_empty() {
            return None;
        }
        let mut entries = optimizer::static_arguments::exposed_entries(p);
        entries.extend(extra);
        let mut routines = BTreeMap::new();
        let mut blocks = BTreeMap::new();
        for r in &p.routines {
            if r.entry.program
                || r.entry.placement != NirRoutinePlacement::Relocatable
                || r.entry.callee_review.is_some()
                || r.entry.abi_inputs_only_review.is_some()
            {
                entries.insert(r.id);
            }
            routines.insert(r.id, r);
            for b in &r.blocks {
                blocks.insert((r.id, b.id), b);
            }
        }
        Some(Self {
            routines,
            blocks,
            calls: calls(p),
            entries,
            constants,
            storage: p
                .routines
                .iter()
                .map(|r| r.id)
                .zip(storage.routines)
                .collect(),
            excluded: bad,
        })
    }
}

/// The driver guarantees that ordinary computed pointers cannot designate
/// an undisclosed compiler-chosen object. Exposure is checked per object.
pub(crate) struct UnexposedObjects;

pub(crate) struct Fold {
    pub program: NirProgram,
    pub lost: BTreeSet<Pair>,
    pub surviving: BTreeSet<Pair>,
    pub exposed: BTreeSet<RoutineId>,
}

/// All proofs refer to this immutable, verified revision. No speculative
/// substitution can make another candidate's proof succeed.
pub(crate) fn fold(
    input: crate::backend::VerifiedNir<'_>,
    _policy: UnexposedObjects,
    extra: &BTreeSet<RoutineId>,
) -> Result<Option<Fold>, Vec<NirDiagnostic>> {
    let original = input.program();
    let Some(index) = Index::new(original, extra) else {
        return Ok(None);
    };
    let mut budget = 100_000;
    let mut edits = BTreeMap::<RoutineId, BTreeMap<(BlockId, usize), (TempId, &NirValue)>>::new();
    for (&id, literal) in &index.constants {
        if budget == 0 {
            break;
        }
        if let Some(sites) = index.prove(id, &mut budget) {
            for ((rid, bid, i), dest) in sites {
                edits
                    .entry(rid)
                    .or_default()
                    .insert((bid, i), (dest, literal));
            }
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let mut copy = original.clone();
    for routine in &mut copy.routines {
        let Some(sites) = edits.get(&routine.id) else {
            continue;
        };
        let mut replacements = BTreeMap::new();
        for b in &mut routine.blocks {
            let mut cursor = 0;
            b.ops.retain(|op| {
                let edit = sites.get(&(b.id, cursor));
                cursor += 1;
                if let Some((dest, literal)) = edit {
                    debug_assert!(matches!(op,NirOp::Load{dest:d,..} if d==dest));
                    replacements.insert(*dest, (*literal).clone());
                    return false;
                }
                true
            });
        }
        for b in &mut routine.blocks {
            for op in &mut b.ops {
                optimizer::rewrite_op_values(op, &replacements);
            }
            optimizer::rewrite_terminator_values(&mut b.terminator, &replacements);
        }
        routine.temps = optimizer::collect_temps(&routine.blocks);
    }
    // This scalar cleanup verifies its input and result, and does not
    // rediscover common actuals on the reduced graph.
    let program = optimizer::optimize_program(&copy)?;
    let surviving = calls(&program);
    if !surviving.is_subset(&index.calls) {
        return Ok(None);
    }
    let lost = index.calls.difference(&surviving).copied().collect();
    Ok(Some(Fold {
        program,
        lost,
        surviving,
        exposed: index.entries,
    }))
}
