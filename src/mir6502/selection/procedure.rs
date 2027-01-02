//! Queries available before the first lowering. No trace, transaction,
//! prepared image or driver is available to this planner.
use super::{MirProgram, graph::Calls, materialize};
use crate::mir6502::ir::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in crate::mir6502) struct Plan {
    pub growth: BTreeMap<RoutineId, i64>,
    // Copied code depends on a specific source body even after the last JSR.
    copies: BTreeMap<RoutineId, BTreeMap<RoutineId, MirRoutine>>,
    helpers: BTreeMap<RoutineId, Vec<MirRuntimeHelper>>,
    pub graph: Calls,
    pub reserved: BTreeSet<u8>,
    pub captures: BTreeMap<RoutineId, MirRoutine>,
}

impl Plan {
    pub fn collect(input: &MirProgram, captures: bool) -> Self {
        let graph = Calls::collect(input);
        let mut candidates = BTreeMap::new();
        if captures {
            for r in &input.routines {
                if materialize::captured_comparisons::eligible(r) {
                    candidates.insert(r.id, r.clone());
                }
            }
        }
        Self {
            growth: input
                .routines
                .iter()
                .map(|r| (r.id, Self::growth(r)))
                .collect(),
            copies: Default::default(),
            helpers: input
                .routines
                .iter()
                .map(|r| (r.id, Self::helpers(r)))
                .collect(),
            graph,
            reserved: input.declared_zero_page(),
            captures: candidates,
        }
    }

    // Per-site estimate before layout. Charge cloned operations and
    // potential temporary traffic, credit JSR and direct argument capture.
    // The callee is retained even on its last direct use.
    fn growth(r: &MirRoutine) -> i64 {
        let ops: i64 = r
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .map(|op| match op {
                MirOp::Move { .. } => 1,
                MirOp::LoadImm { .. } => 2,
                MirOp::RuntimeHelper { .. } | MirOp::Call { .. } => 6,
                _ => 3,
            })
            .sum();
        ops + r.temps.len() as i64 + 2 * r.blocks.len().saturating_sub(1) as i64
            - 3
            - 3 * r.frame.params.len() as i64
    }

    fn helpers(r: &MirRoutine) -> Vec<MirRuntimeHelper> {
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter_map(|op| match op {
                MirOp::RuntimeHelper { helper, .. } => Some(*helper),
                MirOp::SArgsCapture { .. } => Some(MirRuntimeHelper::SArgs),
                _ => None,
            })
            .collect()
    }

    // Only the accepted group changes demand. A last direct use is not
    // proof of dead code (addresses and machine callbacks may still exist).
    pub fn copied(&mut self, caller: &MirRoutine, callee: &MirRoutine) -> (usize, usize) {
        self.copies
            .entry(callee.id)
            .or_default()
            .insert(caller.id, callee.clone());
        self.graph.replace(caller);
        self.growth.insert(caller.id, Self::growth(caller));
        self.helpers.insert(caller.id, Self::helpers(caller));
        if self.captures.contains_key(&caller.id)
            || materialize::captured_comparisons::eligible(caller)
        {
            self.captures.insert(caller.id, caller.clone());
        }
        (
            self.graph.users.get(&callee.id).map_or(0, BTreeSet::len),
            self.helpers.values().map(Vec::len).sum(),
        )
    }

    // A copy observes the callee body even when its exit is unchanged.
    // Invalidation only schedules another transfer. Inline replay separately
    // verifies that the copied instructions are still admissible.
    pub fn refresh(&mut self, input: &MirProgram) {
        let copies = std::mem::take(&mut self.copies);
        *self = Self::collect(input, false);
        self.copies = copies;
    }

    pub fn changed_copies(&self, source: &MirProgram) -> BTreeSet<RoutineId> {
        let mut affected = BTreeSet::new();
        for (id, users) in &self.copies {
            let body = source.routines.iter().find(|r| r.id == *id);
            for (caller, old) in users {
                if body != Some(old) {
                    affected.insert(*caller);
                }
            }
        }
        let mut pending = affected.iter().copied().collect::<Vec<_>>();
        while let Some(id) = pending.pop() {
            if let Some(users) = self.copies.get(&id) {
                for &caller in users.keys() {
                    if affected.insert(caller) {
                        pending.push(caller);
                    }
                }
            }
        }
        affected
    }

    pub fn order(&self) -> impl Iterator<Item = RoutineId> + '_ {
        self.graph.components.iter().flatten().copied()
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_planner_needs_only_verified_input() {
    let n = super::transaction_tests::source(
        "BYTE index=$E0,result=$0680
       PROC Observe() result=9 RETURN
       PROC Keep(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=29 FI RETURN
       PROC Main() Keep($4567) RETURN",
    );
    let input = crate::mir6502::lower_program(&n).unwrap();
    let plan = Plan::collect(&input, true);
    let order = plan.order().collect::<Vec<_>>();
    assert_eq!(
        order,
        input.routines.iter().map(|r| r.id).collect::<Vec<_>>()
    );
    assert!(plan.reserved.contains(&0xe0));
    assert_eq!(plan.captures.get(&order[1]), Some(&input.routines[1]));
    assert!(Plan::collect(&input, false).captures.is_empty());
}

#[cfg(test)]
#[atari_test::case]
fn standalone_copy_edges_keep_the_body_after_the_last_direct_call() {
    let n = super::transaction_tests::source(
        "BYTE x=$0600
        PROC Leaf() x=1 RETURN PROC A() Leaf() RETURN PROC B() Leaf() RETURN
        PROC Main() A() B() RETURN",
    );
    let mut p = crate::mir6502::lower_program(&n).unwrap();
    let mut plan = Plan::collect(&p, false);
    let leaf = p.routines[0].clone();
    for index in 1..=2 {
        let r = &mut p.routines[index];
        for b in &mut r.blocks {
            b.ops.retain(|op| !matches!(op, MirOp::Call { .. }));
        }
        let (remaining, _) = plan.copied(r, &leaf);
        assert_eq!(remaining, 2 - index);
        assert_eq!(plan.graph, Calls::collect(&p));
        assert_eq!(plan.copies[&leaf.id].len(), index);
        assert_eq!(plan.copies[&leaf.id][&p.routines[index].id], leaf);
        assert!(plan.graph.callees.contains_key(&leaf.id));
    }
    assert!(plan.changed_copies(&p).is_empty());
    p.routines[0].blocks[0].label.push_str("-new");
    assert_eq!(
        plan.changed_copies(&p),
        BTreeSet::from([p.routines[1].id, p.routines[2].id])
    );
}
