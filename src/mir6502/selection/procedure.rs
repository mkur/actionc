//! Queries available before the first lowering. No trace, transaction,
//! prepared image or driver is available to this planner.
use super::{MirProgram, graph::Calls, materialize};
use crate::mir6502::ir::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in crate::mir6502) struct Plan {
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
            graph,
            reserved: input.declared_zero_page(),
            captures: candidates,
        }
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
