//! Group decisions on verified MIR, before forming the first instruction.
use super::*;
use crate::mir6502::analysis::leaf_routines::call_matches;
use crate::mir6502::trace::Trace;

#[derive(Default)]
struct Budget {
    visits: [usize; 2],
    charged: [usize; 2],
    callers: BTreeMap<(RoutineId, bool), usize>,
}

impl Budget {
    fn admit(
        &mut self,
        caller: RoutineId,
        requested: bool,
        sites: usize,
        cost: estimate::Estimate,
    ) -> Result<(), &'static str> {
        let policy = usize::from(requested);
        if self.visits[policy] >= MAX_TRIALS {
            return Err("declined-budget");
        }
        self.visits[policy] += 1;
        let remaining = remaining_growth(
            growth_budget(OptimizationGoal::Balanced, requested),
            sites,
            self.callers.get(&(caller, requested)).copied().unwrap_or(0),
            self.charged[policy],
            self.charged.iter().sum(),
        )
        .ok_or("declined-budget")?;
        if cost.reserve > remaining {
            return Err("declined-budget");
        }
        if cost.cycles < super::super::inlining_cost::MIN_CYCLES_PER_SITE {
            return Err("declined-estimate");
        }
        Ok(())
    }

    fn commit(&mut self, caller: RoutineId, requested: bool, amount: usize) {
        self.charged[usize::from(requested)] += amount;
        *self.callers.entry((caller, requested)).or_default() += amount;
    }
}

pub(in crate::mir6502) fn apply(
    p: &mut MirProgram,
    census: LeafCensus,
    config: &Mir6502Config,
    origin: u16,
    trace: &Trace,
) -> Result<(), Vec<MirDiagnostic>> {
    let mut budget = Budget::default();
    let mut stats = MirPeepholeStats::with_trace(trace);
    let tx = trace
        .transaction
        .as_ref()
        .expect("planner requires a request");
    let indices: BTreeMap<_, _> = p
        .routines
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id, i))
        .collect();
    let mut groups = Vec::new();
    for (rank, id) in tx.schedule.borrow().order().enumerate() {
        let r = &p.routines[indices[&id]];
        let mut targets = BTreeMap::new();
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            if let MirOp::Call {
                target: MirCallTarget::Routine(target),
                ..
            } = op
            {
                *targets.entry(*target).or_insert(0usize) += 1;
            }
        }
        for (target, count) in targets {
            if let Some(leaf) = census.leaves.get(&target) {
                groups.push((!leaf.routine.inline.requested(), rank, id, target, count));
            } else if let Some(reason) = census.rejected.get(&target) {
                if p.routines[indices[&target]].inline.requested() {
                    report_decision(
                        &mut stats,
                        p,
                        id,
                        target,
                        &format!("declined-{reason}"),
                        None,
                        None,
                    );
                }
            }
        }
    }
    groups.sort_unstable();
    for (automatic, _, id, target, sites) in groups {
        trace.count("planned_inline_groups", 1);
        let index = indices[&id];
        let caller = &p.routines[index];
        let leaf = &census.leaves[&target];
        let reject = |stats: &mut MirPeepholeStats, reason| {
            report_decision(stats, p, id, target, reason, None, None)
        };
        // A pre-resolution census does not authorize stale bodies or sites.
        if !caller_supported(caller) || p.routines[indices[&target]] != leaf.routine ||
            !caller.blocks.iter().flat_map(|b| &b.ops).filter(|op|
                matches!(op,MirOp::Call{target:MirCallTarget::Routine(r), ..} if *r==target)
            ).all(|op|call_matches(op,leaf)) {
            reject(&mut stats,"declined-interface");
            continue;
        }
        let mut direct = (config.enable_peepholes && config.enable_boolean_returns)
            .then(|| direct::plan(caller, leaf))
            .flatten();
        if let Some(plan) = &mut direct {
            observation::prove(p, id, &census, origin, plan, trace);
        }
        let Some(cost) = estimate::estimate(caller, leaf, sites, direct.as_ref()) else {
            reject(&mut stats, "declined-no-bound");
            continue;
        };
        trace.event("inline-planning-estimate", || {
            serde_json::json!({
                "caller":id.0,"callee":target.0,"cycles":cost.cycles,
                "growth":cost.growth,"reserve":cost.reserve
            })
        });
        if let Err(reason) = budget.admit(id, !automatic, sites, cost) {
            reject(&mut stats, reason);
            continue;
        }
        let mut replacement = caller.clone();
        let expansion = expand_planned(&mut replacement, leaf, direct.as_ref())?;
        if expansion.sites != sites
            || !expansion.helper_inputs_proven
            || direct
                .as_ref()
                .is_some_and(|plan| !direct::valid(caller, &replacement, plan))
        {
            reject(&mut stats, "declined-expansion");
            continue;
        }
        report_decision(
            &mut stats,
            p,
            id,
            target,
            "applied",
            Some(cost.reserve),
            Some(cost.cycles),
        );
        stats.record_many(id, "leaf-inline-applied", sites);
        budget.commit(id, !automatic, cost.reserve);
        tx.schedule.borrow_mut().copied(&replacement, &leaf.routine);
        p.routines[index] = replacement;
        trace.count("planned_inline_sites", sites);
    }
    if budget.charged != [0, 0] {
        crate::mir6502::verify_program(p, MirPhase::PreMaterialization)?;
        debug_assert_eq!(
            tx.schedule.borrow().graph,
            crate::mir6502::selection::graph::Calls::collect(p)
        );
    }
    maybe_report_peepholes(p, &stats, config);
    Ok(())
}

#[cfg(test)]
#[atari_test::case]
fn standalone_ordered_inline_budget_is_atomic_and_cumulative() {
    let mut budget = Budget::default();
    let cost = estimate::Estimate {
        reserve: MAX_BYTES_PER_SITE,
        growth: 1,
        cycles: super::super::inlining_cost::MIN_CYCLES_PER_SITE,
    };
    let id = RoutineId(0);
    let more = estimate::Estimate { reserve: cost.reserve + 1, ..cost };
    assert!(budget.admit(id, false, 1, more).is_err());
    assert_eq!(budget.charged, [0, 0]);
    for caller in [id, RoutineId(1)] {
        for _ in 0..MAX_BYTES_PER_CALLER / cost.reserve {
            budget.admit(caller, false, 1, cost).unwrap();
            budget.commit(caller, false, cost.reserve);
        }
        assert!(budget.admit(caller, false, 1, cost).is_err());
    }
    assert_eq!(budget.charged, [MAX_BYTES_PER_PROGRAM, 0]);
    assert!(budget.admit(RoutineId(2), false, 1, cost).is_err());
    assert!(budget.admit(id, true, 1, cost).is_ok());
}
