//! Scheduling dependencies. Never use a graph edge as a preservation proof.
use crate::mir6502::ir::*;
use std::collections::{BTreeMap, BTreeSet};

type Edges = BTreeMap<RoutineId, BTreeSet<RoutineId>>;

#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct Calls {
    pub components: Vec<Vec<RoutineId>>,
    pub callees: Edges,
    pub users: Edges,
    pub open: BTreeSet<RoutineId>,
}

impl Calls {
    pub fn collect(program: &MirProgram) -> Self {
        Self::collect_with_handler(program, None)
    }

    pub fn collect_with_handler(program: &MirProgram, handler: Option<RoutineId>) -> Self {
        let mut graph = Self::default();
        for r in &program.routines {
            graph.scan(r);
            if let Some(handler) = handler
                && r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
                    crate::mir6502::runtime_contracts::error::context_runtime(op).is_some()
                })
            {
                graph.callees.get_mut(&r.id).unwrap().insert(handler);
            }
        }
        graph.index();
        graph
    }

    fn scan(&mut self, r: &MirRoutine) {
        self.open.remove(&r.id);
        self.callees.remove(&r.id);
        let edges = self.callees.entry(r.id).or_default();
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } => {
                    edges.insert(*id);
                }
                MirOp::Call { .. } | MirOp::MachineBlock { .. } | MirOp::RuntimeHelper { .. } => {
                    self.open.insert(r.id);
                }
                _ => {}
            }
        }
    }

    pub fn replace(&mut self, r: &MirRoutine) {
        self.scan(r);
        self.index();
    }

    fn index(&mut self) {
        self.users.clear();
        self.components.clear();
        for (&caller, edges) in &self.callees {
            for &target in edges {
                self.users.entry(target).or_default().insert(caller);
                if !self.callees.contains_key(&target) {
                    self.open.insert(caller);
                }
            }
        }
        // Finish on the reverse graph. Traversing the direct graph in reverse
        // finish order visits callee components first, including isolated nodes.
        fn visit(
            start: RoutineId,
            edges: &Edges,
            seen: &mut BTreeSet<RoutineId>,
            out: &mut Vec<RoutineId>,
        ) {
            let mut work = vec![(start, false)];
            while let Some((id, exit)) = work.pop() {
                if exit {
                    out.push(id);
                } else if seen.insert(id) {
                    work.push((id, true));
                    if let Some(next) = edges.get(&id) {
                        work.extend(next.iter().rev().map(|&n| (n, false)));
                    }
                }
            }
        }
        let mut seen = BTreeSet::new();
        let mut order = vec![];
        for &id in self.callees.keys() {
            visit(id, &self.users, &mut seen, &mut order);
        }
        seen.clear();
        for id in order.into_iter().rev() {
            if seen.contains(&id) {
                continue;
            }
            let mut component = vec![];
            visit(id, &self.callees, &mut seen, &mut component);
            component.retain(|c| self.callees.contains_key(c));
            component.sort_unstable();
            self.components.push(component);
        }
    }

    pub fn dependents(&self, changed: impl IntoIterator<Item = RoutineId>) -> BTreeSet<RoutineId> {
        let mut pending: Vec<_> = changed.into_iter().collect();
        let mut seen = BTreeSet::new();
        while let Some(r) = pending.pop() {
            if seen.insert(r)
                && let Some(users) = self.users.get(&r)
            {
                pending.extend(users.iter().copied());
            }
        }
        seen
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_call_dependencies_follow_both_arms_and_cycles() {
    let ids = |xs: &[u32]| xs.iter().copied().map(RoutineId).collect::<BTreeSet<_>>();
    let mut g = Calls::default();
    for (r, children) in [
        (0, vec![1, 2]),
        (1, vec![3]),
        (2, vec![3]),
        (3, vec![]),
        (4, vec![5]),
        (5, vec![4, 7]),
    ] {
        g.callees.insert(RoutineId(r), ids(&children));
    }
    g.index();
    assert_eq!(g.dependents([RoutineId(3)]), ids(&[0, 1, 2, 3]));
    assert!(g.components.contains(&vec![RoutineId(4), RoutineId(5)]));
    assert!(g.open.contains(&RoutineId(5)));
    let position = |r| {
        g.components
            .iter()
            .position(|c| c.contains(&RoutineId(r)))
            .unwrap()
    };
    assert!(position(3) < position(1) && position(2) < position(0));
    g.callees.get_mut(&RoutineId(1)).unwrap().clear();
    g.callees.get_mut(&RoutineId(2)).unwrap().clear();
    g.index();
    assert_eq!(g.dependents([RoutineId(3)]), ids(&[3]));
}
