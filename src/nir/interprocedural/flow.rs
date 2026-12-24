//! Forward must analysis for one typed store value. Missing map entries
//! mean unreached, including the continuation of a still pending call.
use super::*;

pub(super) type Site = (RoutineId, BlockId, usize);
pub(super) type Loads = BTreeSet<(Site, TempId)>;

#[derive(Clone, Default)]
struct State {
    known: bool,
}

fn merge<K: Ord>(states: &mut BTreeMap<K, State>, key: K, input: &State) -> bool {
    use std::collections::btree_map::Entry;
    match states.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(input.clone());
            true
        }
        Entry::Occupied(mut slot) => {
            let s = slot.get_mut();
            let changed = s.known && !input.known;
            s.known &= input.known;
            changed
        }
    }
}

#[derive(Default)]
struct Flow {
    inputs: BTreeMap<Site, State>,
    pending: BTreeSet<Site>,
    returns: BTreeMap<RoutineId, State>,
    callers: BTreeMap<RoutineId, BTreeSet<Site>>,
    loads: Loads,
    unknown_load: bool,
}

fn charge(left: &mut usize) -> Option<()> {
    *left = left.checked_sub(1)?;
    Some(())
}

impl Flow {
    fn reach(&mut self, site: Site, input: &State, left: &mut usize) -> Option<()> {
        charge(left)?;
        if merge(&mut self.inputs, site, input) {
            self.pending.insert(site);
        }
        Some(())
    }

    fn call(
        &mut self,
        callee: &NirRoutine,
        next: Site,
        input: &State,
        left: &mut usize,
    ) -> Option<()> {
        self.callers.entry(callee.id).or_default().insert(next);
        self.reach((callee.id, callee.blocks.first()?.id, 0), input, left)?;
        if let Some(output) = self.returns.get(&callee.id).cloned() {
            self.reach(next, &output, left)?;
        }
        Some(())
    }

    fn returning(&mut self, r: RoutineId, output: &State, left: &mut usize) -> Option<()> {
        if merge(&mut self.returns, r, output) {
            let joined = &self.returns[&r];
            for &next in self.callers.get(&r).into_iter().flatten() {
                charge(left)?;
                if merge(&mut self.inputs, next, joined) {
                    self.pending.insert(next);
                }
            }
        }
        Some(())
    }

    // Reject recursion on executable edges. A recursive call in an
    // infeasible arm contributes no edge to this graph.
    fn acyclic(&self) -> bool {
        let mut degree = BTreeMap::<RoutineId, usize>::new();
        for (&callee, sites) in &self.callers {
            degree.entry(callee).or_default();
            for &(caller, _, _) in sites {
                *degree.entry(caller).or_default() += 1;
            }
        }
        let mut leaves: Vec<_> = degree
            .iter()
            .filter_map(|(&r, &n)| (n == 0).then_some(r))
            .collect();
        while let Some(callee) = leaves.pop() {
            for &(caller, _, _) in self.callers.get(&callee).into_iter().flatten() {
                let n = degree.get_mut(&caller).unwrap();
                *n -= 1;
                if *n == 0 {
                    leaves.push(caller);
                }
            }
        }
        degree.values().all(|n| *n == 0)
    }
}

impl Index<'_> {
    pub(super) fn prove(&self, global: SymbolId, left: &mut usize) -> Option<Loads> {
        charge(left)?;
        let literal = self.constants.get(&global)?;
        let mut flow = Flow::default();
        for id in &self.entries {
            let r = self.routines.get(id)?;
            if !r.entry.external {
                flow.reach((*id, r.blocks.first()?.id, 0), &State::default(), left)?;
            }
        }
        'work: while let Some(start @ (rid, bid, first)) = flow.pending.pop_first() {
            let b = self.blocks.get(&(rid, bid))?;
            let mut state = flow.inputs[&start].clone();
            let mut values = BTreeMap::new();
            for (i, op) in b.ops.iter().enumerate().skip(first) {
                charge(left)?;
                match op {
                    NirOp::Load { dest, place, .. }
                        if direct_storage_id(place) == Some(NirStorageId::Global(global)) =>
                    {
                        if state.known {
                            flow.loads.insert(((rid, bid, i), *dest));
                            values.insert(*dest, literal.clone());
                        } else {
                            flow.unknown_load = true;
                        }
                    }
                    NirOp::Compare { .. } if !values.is_empty() => {
                        let mut cmp = op.clone();
                        optimizer::rewrite_op_values(&mut cmp, &values);
                        if let Some((dest, v)) = optimizer::folded_constant(&cmp) {
                            values.insert(dest, v);
                        }
                    }
                    NirOp::Store { place, src, .. } => match direct_storage_id(place) {
                        Some(NirStorageId::Global(id)) if id == global => {
                            state.known = src == literal
                        }
                        Some(_) => {}
                        None => state = State::default(),
                    },
                    NirOp::VolatileStore { .. } | NirOp::CopyBytes { .. } | NirOp::Real(_) => {
                        state = State::default()
                    }
                    NirOp::Call {
                        callee: NirCallee::Fault(_),
                        ..
                    } => continue 'work,
                    NirOp::Call {
                        callee: NirCallee::User { id, .. },
                        effects,
                        aggregate_result,
                        ..
                    } => {
                        let callee = self.routines.get(id)?;
                        if callee.entry.external
                            || matches!(callee.entry.placement, NirRoutinePlacement::Absolute(_))
                        {
                            state = State::default();
                        } else {
                            if aggregate_result.is_some()
                                || effects.opaque
                                || effects.may_call_external
                                || !matches!(effects.memory.writes, NirMemoryAccess::None)
                            {
                                return None;
                            }
                            flow.call(callee, (rid, bid, i + 1), &state, left)?;
                            continue 'work;
                        }
                    }
                    NirOp::Call { .. } => state = State::default(),
                    NirOp::ForeignCode { .. } | NirOp::Unsupported { .. } => return None,
                    _ => {}
                }
            }
            let mut edge = |e: &NirEdge| flow.reach((rid, e.target, 0), &state, left);
            match &b.terminator {
                NirTerminator::Goto(to) => edge(to)?,
                NirTerminator::Branch {
                    condition,
                    then_edge,
                    else_edge,
                } => {
                    let value = match condition {
                        NirValue::Temp { id, .. } => values.get(id),
                        v => Some(v),
                    };
                    match value.and_then(NirValue::as_integer_const) {
                        Some((0, _)) => edge(else_edge)?,
                        Some(_) => edge(then_edge)?,
                        None => {
                            edge(then_edge)?;
                            edge(else_edge)?;
                        }
                    }
                }
                NirTerminator::Return(_) => flow.returning(rid, &state, left)?,
                NirTerminator::Exit => {}
                NirTerminator::Fallthrough | NirTerminator::Open => return None,
            }
        }
        (!flow.unknown_load && !flow.loads.is_empty() && flow.acyclic()).then_some(flow.loads)
    }
}
