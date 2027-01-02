//! Reverse users of the facts read when compiling a procedure. Revisions
//! belong to this request only. An absent record always requires rebuilding.
use super::{MirProgram, Trace, graph::Calls, interface::Interfaces};
use crate::mir6502::ir::*;
use std::collections::{BTreeMap, BTreeSet};

type Users = BTreeMap<RoutineId, BTreeSet<RoutineId>>;

#[derive(Default)]
pub(super) struct Dependencies {
    contracts: Users,
    copied: Users,
    covered: BTreeSet<RoutineId>,
}

#[derive(Default, Debug)]
pub(super) struct Changes {
    pub bodies: BTreeSet<RoutineId>,
    pub interfaces: BTreeSet<RoutineId>,
    pub invalid: BTreeSet<RoutineId>,
}

impl Dependencies {
    pub fn from_calls(graph: &Calls) -> Self {
        Self {
            contracts: graph.users.clone(),
            covered: graph.callees.keys().copied().collect(),
            ..Self::default()
        }
    }

    pub fn copy(&mut self, caller: RoutineId, callee: RoutineId) {
        self.copied.entry(callee).or_default().insert(caller);
    }

    pub fn changes(
        &self,
        before: &MirProgram,
        after: &MirProgram,
        old: &Interfaces,
        new: &Interfaces,
        trace: &Trace,
    ) -> Changes {
        let mut delta = Changes::default();
        let entering: BTreeMap<_, _> = before.routines.iter().map(|r| (r.id, r)).collect();
        let leaving: BTreeMap<_, _> = after.routines.iter().map(|r| (r.id, r)).collect();
        // These are shared by all consumers until individual references
        // carry a more precise inventory of the facts used.
        let shared = before.globals != after.globals
            || before.statics != after.statics
            || before.runtime_helpers != after.runtime_helpers
            || before.machine_blocks != after.machine_blocks;
        for id in entering
            .keys()
            .chain(leaving.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            if shared
                || !self.covered.contains(&id)
                || old.get(&id).is_none()
                || new.get(&id).is_none()
            {
                delta.invalid.insert(id);
            }
            if entering.get(&id) != leaving.get(&id) {
                delta.bodies.insert(id);
                delta.invalid.insert(id);
            }
            // The acyclic analysis has already composed transitive effects.
            // A stable intermediate contract stops propagation along that edge.
            if shared || !matches!((old.get(&id),new.get(&id)),(Some(a),Some(b)) if a==b) {
                delta.interfaces.insert(id);
                if let Some(users) = self.contracts.get(&id) {
                    delta.invalid.extend(users);
                }
            }
        }
        let mut pending: Vec<_> = delta.invalid.iter().copied().collect();
        while let Some(id) = pending.pop() {
            for caller in self.copied.get(&id).into_iter().flatten() {
                if delta.invalid.insert(*caller) {
                    pending.push(*caller);
                }
            }
        }
        trace.count("procedure_body_changes", delta.bodies.len());
        trace.count("procedure_contract_changes", delta.interfaces.len());
        trace.count("procedure_invalidated_users", delta.invalid.len());
        delta
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_dependency_revisions_stop_at_stable_interfaces() {
    use super::{interface::publish, transaction_tests::source};
    use crate::mir6502::{
        self as mir, analysis::known_callees::MirKnownCalleeSummaries as Summaries,
    };
    let n = source(
        "BYTE x=$680
        PROC Leaf() x=1 RETURN PROC Left() Leaf() RETURN
        PROC Right() Leaf() RETURN PROC Main() Left() Right() RETURN",
    );
    let cfg = mir::Mir6502Config {
        enable_small_leaf_inlining: false,
        enable_parameter_home_selection: false,
        ..mir::Mir6502Config::optimized()
    };
    let t = Trace::disabled();
    let (p, _) = mir::prepare_program_for_emission(
        &n,
        0x3000,
        &cfg,
        crate::runtime::Runtime::Standalone,
        &t,
    )
    .unwrap();
    let mut index = Dependencies::from_calls(&Calls::collect(&p));
    let facts = publish(&p, 0x3000, &Summaries::analyze_for_rewriting(&p), &t);
    let [a, b, c, d] = std::array::from_fn(|i| p.routines[i].id);
    index.copy(b, a);
    let mut changed = p.clone();
    changed.routines[0].blocks[0].label.push_str("_changed");
    let new = publish(
        &changed,
        0x3000,
        &Summaries::analyze_for_rewriting(&changed),
        &t,
    );
    let delta = index.changes(&p, &changed, &facts, &new, &t);
    assert_eq!(delta.invalid, BTreeSet::from([a, b]));
    let mut broken = new;
    broken.remove(&a);
    assert_eq!(
        index.changes(&p, &changed, &facts, &broken, &t).invalid,
        BTreeSet::from([a, b, c])
    );
    index.covered.remove(&d);
    assert!(
        index
            .changes(&p, &p, &facts, &facts, &t)
            .invalid
            .contains(&d)
    );
}
