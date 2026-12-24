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
    storage: NirProgramStorageAnalysis,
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
            storage,
        })
    }
}
