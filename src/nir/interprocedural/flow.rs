//! Forward must analysis for one typed store value. Missing map entries
//! mean unreached, including the continuation of a still pending call.
use super::*;

pub(super) type Site = (RoutineId, BlockId, usize);
pub(super) type Loads = BTreeSet<(Site, TempId)>;

#[derive(Clone, Default)]
struct State {
    known: bool,
    // These cells currently hold an ordinary pointer on every reaching path.
    bases: BTreeSet<NirStorageId>,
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
            let old = s.bases.len();
            s.bases.retain(|cell| input.bases.contains(cell));
            changed || old != s.bases.len()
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

// Only temporaries defined in the current straight-line segment qualify.
// In particular an integer cast, a pointer fetched from a buffer, or an
// unproved block argument never inherits the address guarantee.
fn ordinary(temps: &BTreeSet<TempId>, v: &NirValue) -> bool {
    matches!(v,NirValue::Temp{id,ty} if matches!(ty.kind,NirTypeKind::Pointer{..}) && temps.contains(id))
}
fn pointer_cell(f: &NirStorageFacts) -> bool {
    f.backing == NirStorageBackingClass::Ordinary
        && f.is_value_trackable()
        && !f.address_required
        && !f.address_taken
        && !f.address_in_data
        && !f.machine_visible
        && f.direct_access_ty.as_ref().is_some_and(|ty| {
            matches!(ty.kind, NirTypeKind::Pointer { .. })
                && (f.storage_class == Some(NirStorageClass::Array) || ty.width == f.width)
        })
}
fn globals_only(state: &mut State) {
    state
        .bases
        .retain(|id| matches!(id, NirStorageId::Global(_)));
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
            let mut pointers = BTreeSet::new();
            let homes = &self.storage[&rid].homes;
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
                    NirOp::AddrOf {
                        dest,
                        place,
                        pointee_volatile: false,
                        ..
                    } => {
                        if direct_storage_id(place)
                            .and_then(|id| homes.get(&id))
                            .is_some_and(|f| f.backing == NirStorageBackingClass::Ordinary)
                        {
                            pointers.insert(*dest);
                        }
                    }
                    NirOp::Load { dest, place, .. } => {
                        if let Some(id) = direct_storage_id(place)
                            && state.bases.contains(&id)
                            && homes.get(&id).is_some_and(pointer_cell)
                        {
                            pointers.insert(*dest);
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
                        Some(id)
                            if homes
                                .get(&id)
                                .is_some_and(|f| f.backing == NirStorageBackingClass::Ordinary) =>
                        {
                            // A later reload must use the latest definition of this cell.
                            state.bases.remove(&id);
                            if let NirStorageId::Global(g) = id
                                && !self.excluded.contains(&g)
                                && pointer_cell(&homes[&id])
                                && ordinary(&pointers, src)
                            {
                                state.bases.insert(id);
                            }
                        }
                        None if matches!(&place.kind,NirPlaceKind::Deref{addr} | NirPlaceKind::Index{base_addr:addr,..} if ordinary(&pointers,addr)) =>
                            {}
                        _ => state = State::default(),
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
                        args,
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
                            // Parameter identities are local to the current
                            // invocation. Cross the boundary by actual value.
                            globals_only(&mut state);
                            for (param, arg) in callee.params.iter().zip(args) {
                                let cell = NirStorageId::Param(param.id);
                                if ordinary(&pointers, arg)
                                    && self.storage[id].homes.get(&cell).is_some_and(pointer_cell)
                                {
                                    state.bases.insert(cell);
                                }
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
                NirTerminator::Return(_) => {
                    globals_only(&mut state);
                    flow.returning(rid, &state, left)?
                }
                NirTerminator::Exit => {}
                NirTerminator::Fallthrough | NirTerminator::Open => return None,
            }
        }
        (!flow.unknown_load && !flow.loads.is_empty() && flow.acyclic()).then_some(flow.loads)
    }
}
