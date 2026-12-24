//! Revisit only direct calls whose last verified site disappeared.
use super::*;

impl SemLinkPlan {
    pub(crate) fn after_folding(
        &self,
        lost: &BTreeSet<(SymbolId, SymbolId)>,
        live: &BTreeSet<(SymbolId, SymbolId)>,
        permanent: &BTreeSet<SymbolId>,
    ) -> Option<LinkSelection<SemLinkNode>> {
        use SemLinkNode::Routine;
        if self.policy != SemLinkPolicy::EntryReachable || !live.is_disjoint(lost) {
            return None;
        }
        let mut graph = self.graph.clone();
        let mut changed = false;
        for &(from, to) in lost {
            if let Some(edges) = graph.edges.get_mut(&Routine(from)) {
                changed |= edges.remove(&LinkEdge {
                    target: Routine(to),
                    reason: LinkReason::DirectCall,
                });
            }
        }
        if !changed {
            return Some(self.selection.clone());
        }
        // Generated calls may have no corresponding direct source edge.
        for &(from, to) in live {
            graph.add_edge(Routine(from), Routine(to), LinkReason::DirectCall);
        }
        let roots = self
            .roots
            .iter()
            .copied()
            .chain(permanent.iter().copied().map(Routine))
            .chain(
                self.selection
                    .retained
                    .iter()
                    .copied()
                    .filter(|n| !matches!(n, Routine(_))),
            );
        let result = graph.closure(roots).ok()?;
        result
            .retained
            .is_subset(&self.selection.retained)
            .then_some(result)
    }
}

#[test]
fn lost_call_releases_a_cycle_but_preserves_parallel_reasons() {
    use SemLinkNode::Routine;
    let [start, a, b] = [0, 1, 2].map(SymbolId);
    let mut graph = LinkGraph::default();
    for (from, to) in [(start, a), (a, b), (b, a)] {
        graph.add_edge(Routine(from), Routine(to), LinkReason::DirectCall);
    }
    let roots = BTreeSet::from([Routine(start)]);
    let selection = graph.closure(roots.iter().copied()).unwrap();
    let mut plan = SemLinkPlan {
        policy: SemLinkPolicy::EntryReachable,
        graph,
        selection,
        roots,
    };
    let lost = BTreeSet::from([(start, a)]);
    let live = BTreeSet::from([(a, b), (b, a)]);
    let reduce = |plan: &SemLinkPlan| plan.after_folding(&lost, &live, &BTreeSet::new()).unwrap();
    assert_eq!(reduce(&plan).retained, plan.roots);
    assert_eq!(
        plan.after_folding(&lost, &live, &BTreeSet::from([b]))
            .unwrap()
            .retained,
        plan.selection.retained
    );
    for reason in [
        LinkReason::InitializerRelocation,
        LinkReason::RequiredPrefix,
        LinkReason::MachineFallthrough,
        LinkReason::MachineRelocation,
        LinkReason::RoutineAddress,
        LinkReason::ConservativeLayout,
    ] {
        plan.graph.add_edge(Routine(start), Routine(a), reason);
        let reduced = reduce(&plan);
        assert_eq!(reduced.retained, plan.selection.retained);
        assert_eq!(
            reduced.reasons[&Routine(a)],
            LinkRetention::Dependency {
                source: Routine(start),
                reason
            }
        );
        plan.graph
            .edges
            .get_mut(&Routine(start))
            .unwrap()
            .remove(&LinkEdge {
                target: Routine(a),
                reason,
            });
    }
    plan.policy = SemLinkPolicy::RetainAll;
    assert!(plan.after_folding(&lost, &live, &BTreeSet::new()).is_none());
}
