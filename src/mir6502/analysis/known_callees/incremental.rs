//! A rewrite transfer can read the entire exit of any direct call in
//! its body. Read the superset up front, even past an unknown effect.
//! Rebuild the inventory for the candidate, including empty user sets.
//! Entry obligations read that inventory separately from the exit solve.
use super::*;
use crate::mir6502::selection::graph::Calls;

pub(super) struct Reads {
    pub calls: Calls,
    pub positions: BTreeMap<RoutineId, usize>,
}

impl Reads {
    pub fn collect(p: &MirProgram) -> Option<Self> {
        let calls = Calls::collect(p);
        let positions: BTreeMap<_, _> = p
            .routines
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id, i))
            .collect();
        if positions.len() != p.routines.len()
            || calls.users.keys().any(|id| !positions.contains_key(id))
        {
            return None;
        }
        Some(Self { calls, positions })
    }

    pub fn users(&self, id: RoutineId) -> impl Iterator<Item = RoutineId> + '_ {
        self.calls.users.get(&id).into_iter().flatten().copied()
    }
}
