//! Queries available before the first lowering. No trace, transaction,
//! prepared image or driver is available to this planner.
use super::{MirProgram, graph::Calls, materialize};
use crate::mir6502::ir::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in crate::mir6502) struct Plan {
    copies: BTreeMap<(RoutineId, RoutineId), MirRoutine>,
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
        self.copies.insert((caller.id, callee.id), callee.clone());
        self.graph.replace(caller);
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

    pub fn order(&self) -> impl Iterator<Item = RoutineId> + '_ {
        self.graph.components.iter().flatten().copied()
    }
}

#[test]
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

#[test]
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
        assert_eq!(plan.copies.len(), index);
        assert!(plan.graph.callees.contains_key(&leaf.id));
    }
}
