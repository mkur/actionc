//! General retained-store forwarding after all preceding final selectors.
use super::*;
use crate::mir6502::analysis::argument_x_forwarding as facts;
use crate::mir6502::rewrite::plan::MirPostHomeWitness;
use std::collections::BTreeMap;

fn discover_with_policy(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    m: &MirPhysicalMemory,
    ids: &BTreeMap<MirBlockId, Vec<usize>>,
    seen: &mut BTreeSet<(MirSite, &'static str)>,
    policy: facts::GapPolicy,
) -> Vec<MirPostHomeRewritePlan> {
    for b in &r.blocks {
        for i in 0..b.ops.len() {
            let point = c.point(MirSite::Op {
                block: b.id,
                op_index: i,
            });
            if facts::shape(r, point.site).is_err() {
                continue;
            }
            let key = MirSite::Op {
                block: b.id,
                op_index: ids[&b.id][i],
            };
            seen.insert((key, "argument-x-forwarding-candidate"));
            let proof = match c.argument_x_forwarding_with_policy(point, m, policy) {
                Ok(p) => p,
                Err(e) => {
                    let stat = match e {
                        facts::Blocker::Storage => "argument-x-forwarding-blocked-storage",
                        facts::Blocker::Placement => "argument-x-forwarding-blocked-placement",
                        facts::Blocker::Alias => "argument-x-forwarding-blocked-alias",
                        facts::Blocker::IncomingX => "argument-x-forwarding-blocked-incoming-x",
                        facts::Blocker::XRead => "argument-x-forwarding-blocked-x-read",
                        facts::Blocker::XClobber => "argument-x-forwarding-blocked-x-clobber",
                        facts::Blocker::InsertedNz => "argument-x-forwarding-blocked-inserted-nz",
                        facts::Blocker::RemovedNz => "argument-x-forwarding-blocked-removed-nz",
                        facts::Blocker::CallFlags => "argument-x-forwarding-blocked-call-flags",
                        facts::Blocker::EntryFlagsUnknown => "callee-entry-flags-blocked-unknown",
                        facts::Blocker::EntryFlagsLive(flags) => {
                            if flags.n {
                                seen.insert((key, "callee-entry-flags-blocked-live-n"));
                            }
                            if flags.z {
                                seen.insert((key, "callee-entry-flags-blocked-live-z"));
                            }
                            "callee-entry-flags-blocked-live"
                        }
                        facts::Blocker::Gap => "argument-x-forwarding-blocked-gap",
                        facts::Blocker::Call => "argument-x-forwarding-blocked-call",
                        _ => "argument-x-forwarding-blocked-shape",
                    };
                    seen.insert((key, stat));
                    continue;
                }
            };
            let exit = MirExitStateChange {
                flags: MirFlagSet {
                    n: true,
                    z: true,
                    ..MirFlagSet::default()
                },
                ..MirExitStateChange::default()
            };
            if let Some(mut p) = structural_plan(
                r,
                c,
                b.id,
                proof.shape.range(),
                facts::replacement(r, &proof.shape).unwrap(),
                exit,
                "argument-x-forwarding-selected",
                43,
            ) {
                if r.blocks
                    .iter()
                    .find(|b| b.id == proof.shape.store.block())
                    .unwrap()
                    .ops[proof.shape.range()]
                .iter()
                .any(facts::immediate_bitwise)
                {
                    seen.insert((key, "argument-x-bitwise-selected"));
                }
                if proof.entry_flags.is_some() {
                    seen.insert((key, "callee-entry-flags-selected"));
                }
                p.witness = Some(MirPostHomeWitness::ArgumentXForwarding(proof));
                return vec![p];
            }
            seen.insert((key, "argument-x-forwarding-blocked-region-proof"));
        }
    }
    vec![]
}
#[cfg(test)]
fn discover(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    m: &MirPhysicalMemory,
    ids: &BTreeMap<MirBlockId, Vec<usize>>,
    seen: &mut BTreeSet<(MirSite, &'static str)>,
) -> Vec<MirPostHomeRewritePlan> {
    discover_with_policy(r, c, m, ids, seen, facts::GapPolicy::Basic)
}
fn has_candidate(p: &MirProgram) -> bool {
    p.routines.iter().any(|r| {
        r.blocks.iter().any(|b| {
            (0..b.ops.len()).any(|i| {
                facts::shape(
                    r,
                    MirSite::Op {
                        block: b.id,
                        op_index: i,
                    },
                )
                .is_ok()
            })
        })
    })
}
fn prepare_summaries(
    p: &MirProgram,
    precise: bool,
) -> (MirKnownCalleeSummaries, BTreeSet<RoutineId>) {
    let summaries = MirKnownCalleeSummaries::analyze_for_rewriting(p);
    let mut targets = BTreeSet::new();
    if precise {
        for r in &p.routines {
            for b in &r.blocks {
                for i in 0..b.ops.len() {
                    let Ok(s) = facts::shape(
                        r,
                        MirSite::Op {
                            block: b.id,
                            op_index: i,
                        },
                    ) else {
                        continue;
                    };
                    let MirSite::Op { op_index: call, .. } = s.call else {
                        continue;
                    };
                    if b.ops[s.range().end..call].iter().any(|o| {
                        let f = crate::mir6502::analysis::effects::classify_op(o)
                            .machine
                            .flag_writes;
                        f.n && f.z
                    }) {
                        continue;
                    }
                    if let MirOp::Call {
                        target: MirCallTarget::Routine(id),
                        ..
                    } = &b.ops[call]
                    {
                        if !summaries.scalar_entry_ignores_flags(*id) {
                            targets.insert(*id);
                        }
                    }
                }
            }
        }
    }
    (
        if precise {
            summaries.with_precise_entry_flags(p, &targets)
        } else {
            summaries
        },
        targets,
    )
}
#[cfg(test)]
#[allow(dead_code)]
fn apply(
    baseline: &MirProgram,
    m: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    apply_traced(baseline, m, eligible, &crate::mir6502::trace::Trace::disabled())
}

#[cfg(test)]
fn apply_traced(
    baseline: &MirProgram,
    m: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
    trace: &crate::mir6502::trace::Trace,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    apply_with_summaries_traced(
        baseline,
        m,
        eligible,
        &prepare_summaries(baseline, false).0,
        trace,
    )
}
#[cfg(test)]
#[allow(dead_code)]
fn apply_with_summaries(
    baseline: &MirProgram,
    m: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
    summaries: &MirKnownCalleeSummaries,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    apply_with_summaries_traced(baseline, m, eligible, summaries, &crate::mir6502::trace::Trace::disabled())
}

#[cfg(test)]
fn apply_with_summaries_traced(
    baseline: &MirProgram,
    m: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
    summaries: &MirKnownCalleeSummaries,
    trace: &crate::mir6502::trace::Trace,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    apply_with_policy_traced(
        baseline,
        m,
        eligible,
        summaries,
        facts::GapPolicy::Basic,
        trace,
    )
}
#[allow(dead_code)]
fn apply_with_policy(
    baseline: &MirProgram,
    m: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
    summaries: &MirKnownCalleeSummaries,
    policy: facts::GapPolicy,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    apply_with_policy_traced(baseline, m, eligible, summaries, policy, &crate::mir6502::trace::Trace::disabled())
}

fn apply_with_policy_traced(
    baseline: &MirProgram,
    m: &MirPhysicalMemory,
    eligible: Option<&BTreeSet<RoutineId>>,
    summaries: &MirKnownCalleeSummaries,
    policy: facts::GapPolicy,
    trace: &crate::mir6502::trace::Trace,
) -> Option<(MirProgram, MirPeepholeStats, BTreeSet<RoutineId>)> {
    let mut p = baseline.clone();
    let mut stats = MirPeepholeStats::with_trace(trace);
    let mut affected = BTreeSet::new();
    for r in &mut p.routines {
        if eligible.is_some_and(|set| !set.contains(&r.id))
            || !r.blocks.iter().any(|b| {
                (0..b.ops.len()).any(|i| {
                    facts::shape(
                        r,
                        MirSite::Op {
                            block: b.id,
                            op_index: i,
                        },
                    )
                    .is_ok()
                })
            })
        {
            continue;
        }
        let mut ids = r
            .blocks
            .iter()
            .map(|b| (b.id, (0..b.ops.len()).collect::<Vec<_>>()))
            .collect::<BTreeMap<_, _>>();
        let mut seen = BTreeSet::new();
        let rounds = r
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| {
                matches!(
                    op,
                    MirOp::Load {
                        dst: MirDef::Reg(MirReg::X),
                        src: MirAddr::Direct(_),
                        width: MirWidth::Byte
                    }
                )
            })
            .count()
            + 1;
        let result = MirPostHomeRewriteDriver::with_max_rounds(rounds).with_trace(trace)
            .run_fixed_point_with_physical_memory(r, summaries, m, |r, c| {
                let plans = discover_with_policy(r, c, m, &ids, &mut seen, policy);
                for plan in &plans {
                    let positions = ids.get_mut(&plan.block).unwrap();
                    let old = positions[plan.range.clone()].to_vec();
                    let mut new = vec![old[0], usize::MAX];
                    new.extend_from_slice(&old[1..old.len() - 1]);
                    positions.splice(plan.range.clone(), new);
                }
                plans
            })
            .ok()?;
        for (_, stat) in seen {
            stats.record(r.id, stat);
        }
        if result.applied > 0 {
            affected.insert(r.id);
        }
        record_prehome_rewrite_result(r.id, result, &mut stats);
    }
    Some((p, stats, affected))
}
pub(in crate::mir6502) fn exits_preserved(
    old: &MirKnownCalleeSummaries,
    new: &MirKnownCalleeSummaries,
    id: RoutineId,
) -> bool {
    let Some(a) = old.get(id) else {
        return true;
    };
    let Some(b) = new.get(id) else {
        return false;
    };
    (!old.accumulator_summary_is_observable(id) || a.accumulator() == b.accumulator())
        && a.zn() == b.zn()
        && [MirReg::X, MirReg::Y]
            .iter()
            .all(|&r| !a.preserves_register(r) || b.preserves_register(r))
}
#[allow(dead_code)]
pub(in crate::mir6502) fn select_costed(
    baseline: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    select_costed_traced(
        LateProgram::new(baseline, origin), config, runtime, &crate::mir6502::trace::Trace::disabled(),
    ).map(LateProgram::into_program)
}

pub(in crate::mir6502) fn select_costed_traced(
    input: LateProgram,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &crate::mir6502::trace::Trace,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    // The historical X-only experiment cannot bypass the general planner.
    let enabled = !trace.planned && runtime == crate::runtime::Runtime::Standalone
        && option_env!("ACTIONC_EXPERIMENTAL_X_PLAN") == Some("1");
    select_using(input, config, enabled, trace)
}

pub(in crate::mir6502) fn select_using(
    input: LateProgram,
    config: &Mir6502Config,
    enabled: bool,
    trace: &crate::mir6502::trace::Trace,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    trace.run("argument_staging/x_forwarding", |trace| {
        let baseline = input.program();
        trace.snapshot("attempt-input", baseline);

        if !has_candidate(baseline) {
            return Ok(input);
        }
        let policy = if config.enable_argument_x_bitwise_forwarding {
            facts::GapPolicy::ImmediateBitwise
        } else {
            facts::GapPolicy::Basic
        };
        let (summaries, entry_targets) =
            prepare_summaries(baseline, config.enable_precise_callee_entry_flags);
        let original = input.view();
        let Some(m) = register_copies::physical_memory_input(&original, baseline, trace)
        else {
            return Ok(input);
        };
        let Some((proposed, mut stats, affected)) =
            apply_with_policy_traced(baseline, &m, None, &summaries, policy, trace)
        else {
            return Ok(input);
        };
        if affected.is_empty() {
            maybe_report_peepholes(baseline, &stats, config);
            return Ok(input);
        }
        let mut selection = input.proposal(proposed);
        // The only edit replaces a direct LDX with TAX. Both are supported,
        // so the same admission covers every restored subset of this input.
        let planned = enabled && crate::mir6502::emit::plan::supports(baseline, trace);
        if enabled && !planned {
            trace.work("x_plan_unsupported");
        }
        let trial = selection.view().x_trial(planned);
        let local = trace.transaction.as_ref().filter(|_| !trace.policy.regional()).and_then(|_| {
            let change = crate::mir6502::emit::plan::price_suffix(&original, &trial, trace);
            trace.count(if change.is_some() { "local_exact" } else { "local_unknown" }, 1);
            trace.event("local-cost", || serde_json::json!({"family":"x-forwarding","delta":change}));
            change
        });
        let old = address_values::Cost::measure_input(&original, trace);
        let cost = address_values::Cost::measure_input(&trial, trace);
        let old_exits = summaries;
        let proposal = RewriteInput::new(selection.program());
        let exits_before_filter = proposal.summaries();
        // Keep the original decline reason even if a routine is restored.
        let declined_exits: BTreeSet<_> = affected.iter().copied()
            .filter(|&id| !exits_preserved(&old_exits, exits_before_filter, id))
            .collect();
        let mut accepted = affected
            .iter()
            .copied()
            .filter(|&id| {
                old.as_ref()
                    .zip(cost.as_ref())
                    .is_some_and(|(a, b)| b.does_not_grow(a, id))
                    && !declined_exits.contains(&id)
            })
            .collect::<BTreeSet<_>>();
        // A complete rejection returns the original owner. Only a genuine
        // subset needs a new program and fresh placement evidence.
        if !accepted.is_empty() {
            let (candidate, proposal, retained) = if accepted == affected {
                (trial, proposal, cost)
            } else {
                selection = restore_proposal(&input, selection, &affected, &accepted);
                (selection.view().x_trial(planned), RewriteInput::new(selection.program()), None)
            };
            let proposed = selection.program();
            let replay_summaries = old_exits
                .clone()
                .with_precise_entry_flags(proposed, &entry_targets);
            let replay =
                register_copies::physical_memory_input(&candidate, baseline, trace)
                    .and_then(|m| {
                        apply_with_policy_traced(
                            baseline,
                            &m,
                            Some(&accepted),
                            &replay_summaries,
                            policy,
                            trace,
                        )
                    })
                    .is_some_and(|(p, _, _)| &p == proposed);
            let exits = proposal.summaries();
            let good = replay
                && (!config.enable_precise_callee_entry_flags
                    || old_exits.entry_inputs_preserved_by(proposed, exits))
                && candidate.verify().is_ok()
                && baseline
                    .routines
                    .iter()
                    .zip(&proposed.routines)
                    .all(|(a, b)| a.frame == b.frame && exits_preserved(&old_exits, exits, a.id))
                && old
                    .as_ref()
                    .zip(retained.or_else(|| address_values::Cost::measure_input(&candidate, trace)))
                    .is_some_and(|(old, new)| new.improves_image(old, &accepted));
            if !good {
                accepted.clear();
            }
        }
        if local.is_some() {
            trace.count(if accepted.is_empty() { "local_rejections" } else { "local_acceptances" }, 1);
        }
        trace.decision(
            "argument_staging/x_forwarding",
            affected.iter().copied(),
            |id| accepted.contains(&id),
        );
        for id in affected {
            let stat = if accepted.contains(&id) {
                "argument-x-forwarding-applied"
            } else if declined_exits.contains(&id) {
                "argument-x-forwarding-declined-callee-exit"
            } else {
                "argument-x-forwarding-declined-final-proof-or-cost"
            };
            stats.record_many(
                id,
                stat,
                stats.count_for(id, "argument-x-forwarding-selected"),
            );
        }
        if config.enable_precise_callee_entry_flags {
            for r in &baseline.routines {
                let count = stats.count_for(r.id, "callee-entry-flags-selected");
                if count > 0 {
                    stats.record_many(
                        r.id,
                        if accepted.contains(&r.id) {
                            "callee-entry-flags-applied"
                        } else {
                            "callee-entry-flags-declined"
                        },
                        count,
                    );
                }
            }
        }
        for r in &baseline.routines {
            let count = stats.count_for(r.id, "argument-x-bitwise-selected");
            if count > 0 {
                stats.record_many(
                    r.id,
                    if accepted.contains(&r.id) {
                        "argument-x-bitwise-applied"
                    } else {
                        "argument-x-bitwise-declined"
                    },
                    count,
                );
            }
        }
        let p = if accepted.is_empty() { input } else { selection };
        maybe_report_peepholes(p.program(), &stats, config);
        Ok(p)
    })
}
pub(in crate::mir6502) fn replay_selected(
    before: &MirProgram, selected: &MirProgram, map: &MirPhysicalMemory,
    eligible: &BTreeSet<RoutineId>, config: &Mir6502Config,
    trace: &crate::mir6502::trace::Trace,
) -> bool {
    let (summaries, entry_targets) = prepare_summaries(before, config.enable_precise_callee_entry_flags);
    let summaries = summaries.with_precise_entry_flags(selected, &entry_targets);
    let policy = if config.enable_argument_x_bitwise_forwarding {
        facts::GapPolicy::ImmediateBitwise
    } else { facts::GapPolicy::Basic };
    apply_with_policy_traced(before, map, Some(eligible), &summaries, policy, trace)
        .is_some_and(|(p, _, _)| p == *selected)
}

#[cfg(test)]
mod entry_flags_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod bitwise_tests;
