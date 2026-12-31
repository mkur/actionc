//! Only immutable, plain rewrite summaries may follow a snapshot.
//! Physical observations and proof outcomes stay with their validators.
use super::{Family, Preservation, SelectedDecision, Trace, validation::Validation};
use crate::mir6502::{
    RewriteInput,
    analysis::known_callees::{MirKnownCalleeSummaries as Facts, census},
    selection::{persistent::Strategy, revisions::LateSnapshotId},
};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Bundle {
    owner: Arc<Validation>,
    snapshot: LateSnapshotId,
    facts: Arc<Facts>,
}

impl Bundle {
    pub(super) fn belongs_to(&self, target: &Preservation) -> bool {
        target
            .history
            .as_ref()
            .is_some_and(|h| Arc::ptr_eq(&h.request, &self.owner))
            && target.decisions.iter().any(|d| {
                d.identity
                    .is_some_and(|i| i.before == self.snapshot || i.selected == self.snapshot)
            })
    }
}

impl Preservation {
    pub(super) fn with_input(
        &self,
        d: &SelectedDecision,
        trace: &Trace,
        pending: &mut Vec<Bundle>,
        replay: impl FnOnce(&RewriteInput<'_>) -> bool,
    ) -> bool {
        // Retention transforms the old body using the new program's calls.
        let selected = matches!(
            d.family,
            Family::PointerRetention | Family::PointerPromotion
        );
        let program = if selected { &d.selected } else { &d.before };
        let mode = trace.persistence().facts;
        let Some((h, id)) = self
            .history
            .as_ref()
            .zip(d.identity)
            .filter(|(h, _)| !self.untracked && h.owns(trace) && mode != Strategy::Off)
        else {
            return replay(&RewriteInput::new(program));
        };
        let snapshot = if selected { id.selected } else { id.before };
        let retention = d.family == Family::PointerRetention;
        trace.count("persistent_rewrite_requests", 1);
        if retention {
            trace.count("persistent_retention_requests", 1);
        }
        if let Some(item) = self
            .bundles
            .iter()
            .chain(pending.iter())
            .find(|b| b.snapshot == snapshot && Arc::ptr_eq(&h.request, &b.owner))
        {
            trace.count("persistent_rewrite_hits", 1);
            if retention {
                trace.count("persistent_retention_hits", 1);
            }
            if mode == Strategy::Shadow {
                let fresh = RewriteInput::new(program);
                assert!(
                    fresh.summaries() == item.facts.as_ref(),
                    "stale {:?} callee facts",
                    d.family
                );
                return replay(&fresh);
            }
            #[cfg(test)]
            crate::mir6502::analysis::known_callees::oracle::cached(program, &item.facts);
            census::record(
                "rewrite",
                census::Work {
                    requests: 1,
                    ..Default::default()
                },
            );
            return replay(&RewriteInput::retained(program, &item.facts));
        }
        let source = RewriteInput::new(program);
        let valid = replay(&source);
        if valid && let Some(facts) = source.into_summaries() {
            pending.push(Bundle {
                owner: h.request.clone(),
                snapshot,
                facts: Arc::new(facts),
            });
        }
        valid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{Mir6502Config, materialize::register_copies::tests::validation_alias};

    fn request(mode: Strategy) -> Trace {
        let mut t = super::super::standalone::request(Trace::disabled());
        std::rc::Rc::get_mut(t.transaction.as_mut().unwrap())
            .unwrap()
            .persistence
            .facts = mode;
        t
    }

    #[atari_test::case]
    fn standalone_persistent_replay_preserves_alias_failure_and_branch_isolation() {
        for mode in [Strategy::Shadow, Strategy::Reuse] {
            let t = request(mode);
            let mut parent = Preservation::new(true);
            parent.start_history(&t);
            let (before, selected, good, alias) = validation_alias();
            parent
                .select(Family::RegisterCopies, before, |_| Ok(selected))
                .unwrap();
            let cfg = Mir6502Config::optimized();
            let check = |h: &Preservation, map| h.check(map, None, &cfg, 0x3000, &t);
            // The first physical check succeeds, but a later obligation
            // fails. Neither this proposal nor a sibling gets its summaries.
            let mut failed = parent.clone();
            let input = failed.selected().unwrap().clone();
            failed
                .select(Family::CheckedRanges, input, |mut p| {
                    p.routines.pop();
                    Ok(p)
                })
                .unwrap();
            assert!(matches!(check(&failed, &good), Err(Family::CheckedRanges)));
            assert!(failed.bundles.is_empty());

            let mut child = parent.clone();
            let cold = check(&child, &good).unwrap();
            assert_eq!(cold.bundles.len(), 1);
            cold.publish(&mut child);
            assert!(check(&child, &good).unwrap().bundles.is_empty());
            assert!(matches!(check(&child, &alias), Err(Family::RegisterCopies)));
            assert!(check(&child, &good).unwrap().bundles.is_empty());
            assert_eq!(check(&parent, &good).unwrap().bundles.len(), 1);
            // A foreign transaction and a broken chain both force actual work.
            child.bundles[0].facts = Arc::new(Facts::default());
            assert!(
                child
                    .check(&good, None, &cfg, 0x3000, &request(Strategy::Shadow))
                    .unwrap()
                    .bundles
                    .is_empty()
            );
            child.untracked = true;
            assert!(check(&child, &good).unwrap().bundles.is_empty());
        }
    }

    #[atari_test::case]
    #[should_panic(expected = "stale PointerRetention callee facts")]
    fn standalone_persistent_shadow_detects_wrong_side() {
        let t = request(Strategy::Shadow);
        let mut h = Preservation::new(true);
        h.start_history(&t);
        let p = super::super::standalone::baseline();
        // Force different facts on the two sides of the decision.
        h.select(Family::PointerRetention, p, |mut p| {
            p.routines.clear();
            Ok(p)
        })
        .unwrap();
        let d = &h.decisions[0];
        let mut pending = Vec::new();
        h.with_input(d, &t, &mut pending, |source| {
            assert!(source.program().routines.is_empty());
            source.summaries();
            true
        });
        pending[0].facts = Arc::new(Facts::analyze_for_rewriting(&d.before));
        h.with_input(d, &t, &mut pending, |_| true);
    }
}
