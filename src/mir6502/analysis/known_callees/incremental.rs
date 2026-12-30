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

    fn recursive(&self) -> bool {
        self.calls
            .components
            .iter()
            .any(|ids| ids.len() != 1 || self.calls.callees[&ids[0]].contains(&ids[0]))
    }
}

impl MirKnownCalleeSummaries {
    // The previous program and its plain rewrite bundle are borrowed
    // together from the immutable winner. No old exit enters the solve
    // until the new body and every callee exit have been checked.
    pub(super) fn changed_exits(
        &self,
        previous: &MirProgram,
        program: &MirProgram,
        mut invalid: BTreeSet<RoutineId>,
        work: &mut census::Work,
    ) -> Result<Self, &'static str> {
        if previous.globals != program.globals
            || previous.statics != program.statics
            || previous.machine_blocks != program.machine_blocks
            || previous.runtime_helpers != program.runtime_helpers
        {
            return Err("shared-inputs");
        }
        let old = Reads::collect(previous).ok_or("coverage")?;
        let next = Reads::collect(program).ok_or("coverage")?;
        if !invalid.iter().all(|id| next.positions.contains_key(id))
            || !old.positions.keys().eq(next.positions.keys())
            || !old.positions.keys().eq(self.routines.keys())
            || !old.calls.users.keys().eq(self.direct_call_targets.iter())
        {
            return Err("coverage");
        }
        if old.recursive() || next.recursive() {
            return Err("recursive");
        }
        let (mut result, machines, _) = Self::initialize_exit_facts(program, false, None);
        if !self.plain_rewrite
            || self.fixed_storage != result.fixed_storage
            || self.mutable_return_flags
            || self.native_pointer_writes
            || !self.entry_flags.is_empty()
            || !self.handlers.is_empty()
        {
            return Err("publication");
        }
        work.updates += 1;
        for group in &next.calls.components {
            let id = group[0];
            let routine = &program.routines[next.positions[&id]];
            let changed = &previous.routines[old.positions[&id]] != routine;
            if !machines.contains_key(&id) {
                if changed || invalid.contains(&id) {
                    if changed {
                        work.body += 1;
                    } else {
                        work.dependency += 1;
                    }
                    #[cfg(test)]
                    if !census::diagnostic() {
                        census::VISITS.set(census::VISITS.get() + 1);
                    }
                    work.visits += 1;
                    let mut summary = summarize_mir_routine(routine, &result, None, program);
                    summary.zn = None;
                    if summary == self.routines[&id] {
                        work.equal += 1;
                    }
                    result.routines.insert(id, summary);
                } else {
                    work.retained += 1;
                    result.routines.insert(id, self.routines[&id].clone());
                    continue;
                }
            }
            if result.routines[&id] != self.routines[&id] {
                invalid.extend(next.users(id));
            }
        }
        Ok(result)
    }

    #[track_caller]
    pub(in crate::mir6502) fn rewrite_after(
        &self,
        before: &MirProgram,
        after: &MirProgram,
    ) -> Self {
        self.rewrite_with_copies(before, after, BTreeSet::new())
    }

    #[track_caller]
    pub(in crate::mir6502) fn rewrite_with_copies(
        &self,
        before: &MirProgram,
        after: &MirProgram,
        copies: BTreeSet<RoutineId>,
    ) -> Self {
        let mut work = census::Work::default();
        match self.changed_exits(before, after, copies, &mut work) {
            Ok(result) => {
                work.requests = 1;
                census::record("rewrite", work);
                #[cfg(test)]
                census::independent(|trial| {
                    oracle::check(trial, &result, &Self::analyze_for_rewriting(after))
                });
                result
            }
            Err(reason) => {
                work.rebuild(reason);
                census::record("rewrite", work);
                Self::analyze_for_rewriting(after)
            }
        }
    }

    pub(in crate::mir6502) fn shadow_rewrite(
        &self,
        before: &MirProgram,
        after: &MirProgram,
    ) -> Self {
        let fresh = Self::analyze_for_rewriting(after);
        let mut work = census::Work::default();
        match self.changed_exits(before, after, BTreeSet::new(), &mut work) {
            Ok(result) => assert_eq!(result, fresh),
            Err(reason) => work.rebuild(reason),
        }
        census::record("shadow", work);
        fresh
    }
}
