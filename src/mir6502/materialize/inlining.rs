//! Program transactions for costed scalar leaf expansion, before ABI lowering.
#[path = "inlining_replay.rs"]
pub(in crate::mir6502) mod replay;
#[path = "inlining_direct.rs"]
pub(super) mod direct;
#[path = "inlining_observation.rs"]
mod observation;
#[path = "inlining_estimate.rs"]
mod estimate;
#[path = "inlining_plan.rs"]
pub(in crate::mir6502) mod plan;
use std::collections::BTreeMap;

use super::inlining_cost::{Image, saving};
use super::small_loops::remap_block_temps;
use super::stats::{MirPeepholeStats, maybe_report_peepholes};
use crate::mir6502::analysis::leaf_routines::{
    LeafCensus, LeafRoutine, caller_supported, return_values,
};
use crate::compiler::OptimizationGoal;
use crate::mir6502::goal::{Change, Timing};
use crate::mir6502::diagnostics::MirDiagnostic;
use crate::mir6502::ir::*;
use crate::mir6502::passes::Mir6502Config;
use crate::runtime::Runtime;

const MAX_TRIALS: usize = 16;
const MAX_SITES_PER_GROUP: usize = 8;
const MAX_BYTES_PER_SITE: usize = 32;
const MAX_BYTES_PER_CALLER: usize = 128;
const MAX_BYTES_PER_PROGRAM: usize = 256;
const MAX_COMBINED_BYTES: usize = 1280;
// In addition to the transport credit, allow one short branch per site
// to disappear. A close estimate always gets the full trial.
const GROWTH_MARGIN_PER_SITE: usize = 2;

#[derive(Clone, Copy)]
pub(in crate::mir6502) struct GrowthBudget {
    pub(in crate::mir6502) site: usize,
    pub(in crate::mir6502) caller: usize,
    pub(in crate::mir6502) program: usize,
}

pub(in crate::mir6502) fn growth_budget(goal: OptimizationGoal, requested: bool) -> GrowthBudget {
    if requested || goal == OptimizationGoal::Speed {
        GrowthBudget {
            site: 192,
            caller: 512,
            program: 1024,
        }
    } else {
        GrowthBudget {
            site: MAX_BYTES_PER_SITE,
            caller: MAX_BYTES_PER_CALLER,
            program: MAX_BYTES_PER_PROGRAM,
        }
    }
}

// A growing copy with two still-unbound frames can displace parameter
// storage on either side of the timing comparison. For Estimated, keep the
// call until there is evidence that the copied forms pay for that risk.
fn estimate_limit(goal: OptimizationGoal, homes: bool, caller_lanes: usize, callee_lanes: usize) -> i64 {
    if goal == OptimizationGoal::Size || (homes && caller_lanes > 0 && callee_lanes > 0) {
        0
    } else {
        growth_budget(goal,false).site as i64
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_estimated_calls_charge_unsettled_frame_pairs() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Speed] {
        assert_eq!(estimate_limit(goal,true,2,1),0);
        assert!(estimate_limit(goal,false,2,1)>0);
        assert!(estimate_limit(goal,true,0,1)>0);
    }
    assert_eq!(estimate_limit(OptimizationGoal::Size,false,0,0),0);
}

fn remaining_growth(
    budget: GrowthBudget,
    sites: usize,
    caller: usize,
    program: usize,
    combined: usize,
) -> Option<usize> {
    Some((budget.site * sites)
        .min(budget.caller.checked_sub(caller)?)
        .min(budget.program.checked_sub(program)?)
        .min(MAX_COMBINED_BYTES.checked_sub(combined)?))
}

fn within_growth_budget(
    budget: GrowthBudget,
    sites: usize,
    charged: usize,
    caller: usize,
    program: usize,
    combined: usize,
    net: usize,
) -> bool {
    net <= MAX_COMBINED_BYTES && remaining_growth(budget, sites, caller, program, combined)
        .is_some_and(|allowance| charged <= allowance)
}

fn report_decision(
    stats: &mut MirPeepholeStats,
    program: &MirProgram,
    caller: RoutineId,
    callee: RoutineId,
    outcome: &str,
    bytes: Option<usize>,
    cycles: Option<u32>,
) {
    let source = program.routines.iter().find(|r| r.id == callee).unwrap();
    let requested = source.inline.requested();
    let caller = program.routines.iter().find(|r| r.id == caller).unwrap();
    stats.trace.event("inline-selection", || serde_json::json!({
        "caller": caller.id.0, "callee": callee.0, "outcome": outcome,
        "requested": requested, "growth_bytes": bytes, "estimated_cycles_saved": cycles
    }));
    for block in &caller.blocks {
        for (index, op) in block.ops.iter().enumerate() {
            if !matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == callee)
            {
                continue;
            }
            if requested {
                stats.record(
                    caller.id,
                    if outcome == "applied" {
                        "inline-request-applied"
                    } else {
                        "inline-request-declined"
                    },
                );
            }
            stats.record_site(caller.id, "leaf-inline", format!(
                "callee={} r{} site=b{}:{} preference={} outcome={} group-bytes={} group-cycles-saved={}",
                source.name, callee.0, block.id.0, index,
                if requested { "prefer" } else { "auto" }, outcome,
                bytes.map_or_else(|| "unknown".to_string(), |n| n.to_string()),
                cycles.map_or_else(|| "unknown".to_string(), |n| n.to_string()),
            ));
        }
    }
}

#[derive(Debug)]
struct Expansion {
    sites: usize,
    helper_inputs_proven: bool,
    sites_by_block: BTreeMap<MirBlockId, usize>,
    /// Every cloned block and continuation belongs to an original caller
    /// block. Used to compare full materialized regions, including new spills.
    origins: BTreeMap<MirBlockId, MirBlockId>,
}

fn id_error(routine: &MirRoutine) -> Vec<MirDiagnostic> {
    vec![MirDiagnostic::routine(
        &routine.name,
        "leaf inlining exhausted MIR IDs",
    )]
}

fn fresh(next: &mut u32, routine: &MirRoutine) -> Result<u32, Vec<MirDiagnostic>> {
    let result = *next;
    *next = next.checked_add(1).ok_or_else(|| id_error(routine))?;
    Ok(result)
}

fn fold_inline_copies(ops: &mut Vec<MirOp>, fresh: &std::collections::BTreeSet<MirTempId>) {
    use crate::mir6502::analysis::effects::classify_op;
    let mut definitions = BTreeMap::<MirTempId, std::collections::BTreeSet<usize>>::new();
    for (index, op) in ops.iter().enumerate() {
        for access in classify_op(op).logical.temp_defs {
            definitions.entry(access.temp()).or_default().insert(index);
        }
    }
    let mut remove = std::collections::BTreeSet::new();
    for index in 0..ops.len() {
        let MirOp::Move {
            dst: MirDef::VTemp(temp),
            src,
            width,
        } = &ops[index]
        else {
            continue;
        };
        if !fresh.contains(temp) || definitions[temp].len() != 1 {
            continue;
        }
        if classify_op(&ops[index])
            .logical
            .temp_uses
            .iter()
            .any(|access| {
                definitions
                    .get(&access.temp())
                    .is_some_and(|sites| sites.last().is_some_and(|last| *last >= index))
            })
        {
            continue;
        }
        let (temp, replacement) = (
            *temp,
            match (src, width) {
                (MirValue::Def(MirDef::VTemp(id)), MirWidth::Word) => MirValue::Word {
                    lo: Box::new(MirValue::Def(MirDef::VTempByte { id: *id, byte: 0 })),
                    hi: Box::new(MirValue::Def(MirDef::VTempByte { id: *id, byte: 1 })),
                },
                _ => src.clone(),
            },
        );
        for op in &mut ops[index + 1..] {
            super::temps::replace_op_temp_values(op, temp, &replacement);
        }
        remove.insert(index);
    }
    let mut index = 0;
    ops.retain(|_| {
        let keep = !remove.contains(&index);
        index += 1;
        keep
    });
}

#[cfg(test)]
fn expand_group(caller: &mut MirRoutine, leaf: &LeafRoutine) -> Result<Expansion, Vec<MirDiagnostic>> {
    expand_planned(caller, leaf, None)
}

fn expand_planned(
    caller: &mut MirRoutine,
    leaf: &LeafRoutine,
    direct: Option<&direct::Plan<'_>>,
) -> Result<Expansion, Vec<MirDiagnostic>> {
    let mut origins = caller
        .blocks
        .iter()
        .map(|b| (b.id, b.id))
        .collect::<BTreeMap<_, _>>();
    let mut next_block = caller
        .blocks
        .iter()
        .map(|b| b.id.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| id_error(caller))?;
    let mut next_temp = caller
        .temps
        .iter()
        .chain(&leaf.routine.temps)
        .map(|t| t.id.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| id_error(caller))?;
    let mut sites = 0;
    let mut helper_inputs_proven = true;
    let mut sites_by_block = BTreeMap::new();
    loop {
        let site = caller.blocks.iter().enumerate().find_map(|(bi, b)| {
            b.ops.iter().enumerate().find_map(|(oi, op)| {
                matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == leaf.routine.id)
                    .then_some((bi, oi))
            })
        });
        let Some((block_index, op_index)) = site else {
            break;
        };
        let MirOp::Call {
            args,
            result,
            additional_results,
            ..
        } = caller.blocks[block_index].ops[op_index].clone()
        else {
            unreachable!()
        };
        let results: Vec<_> = result.into_iter().chain(additional_results).collect();
        let parent = origins[&caller.blocks[block_index].id];
        *sites_by_block.entry(parent).or_default() += 1;
        let route = direct.map(|plan| &plan.sites[&parent]);
        if let Some(site) = route {
            caller.temps.retain(|t| t.id != site.result && t.id != site.test);
            if let Some(plan) = direct && let Some((tree, leaves)) = &plan.tree {
                let blocks = direct::expand_tree(caller, block_index, site, tree, *leaves,
                    plan.slot, &mut next_block, &mut next_temp)?;
                origins.extend(blocks.iter().map(|b| (b.id, parent)));
                caller.blocks.splice(block_index+1..block_index+1, blocks);
                sites += 1;
                continue;
            }
        }
        let continuation = if route.is_none() {
            Some(MirBlockId(fresh(&mut next_block, caller)?))
        } else { None };
        let mut blocks = leaf
            .routine
            .blocks
            .iter()
            .map(|b| Ok((b.id, MirBlockId(fresh(&mut next_block, caller)?))))
            .collect::<Result<BTreeMap<_, _>, Vec<MirDiagnostic>>>()?;
        if let Some(site) = route {
            for b in &leaf.routine.blocks {
                if let Some(exit) = site.bypass(b) {
                    blocks.insert(b.id, exit.target);
                }
            }
        }
        let temps = leaf
            .routine
            .temps
            .iter()
            .map(|t| Ok((t.id, MirTempId(fresh(&mut next_temp, caller)?))))
            .collect::<Result<BTreeMap<_, _>, Vec<MirDiagnostic>>>()?;
        let captures = args
            .iter()
            .map(|_| fresh(&mut next_temp, caller).map(MirTempId))
            .collect::<Result<Vec<_>, _>>()?;
        let mut cloned = Vec::new();
        for original in &leaf.routine.blocks {
            if route.is_some_and(|s| s.bypass(original).is_some()) {
                continue;
            }
            let mut block = original.clone();
            block.id = blocks[&original.id];
            block.label = format!(
                "inline_r{}_b{}_{}",
                leaf.routine.id.0, original.id.0, block.id.0
            );
            remap_block_temps(&mut block, &temps);
            if original.id == leaf.routine.blocks[0].id {
                block
                    .params
                    .extend(
                        captures
                            .iter()
                            .zip(&leaf.params)
                            .map(|(dest, param)| MirBlockParam {
                                dest: *dest,
                                width: param.width,
                            }),
                    );
            }
            for op in &mut block.ops {
                if let MirOp::Load {
                    dst,
                    src: MirAddr::Direct(MirMem::Param { id, offset }),
                    width,
                } = op
                {
                    let index = leaf
                        .params
                        .iter()
                        .position(|p| p.id == *id && p.offset == *offset && p.width == *width)
                        .expect("classified leaf parameter");
                    *op = MirOp::Move {
                        dst: dst.clone(),
                        src: MirValue::Def(MirDef::VTemp(captures[index])),
                        width: *width,
                    };
                }
            }
            let returns: Vec<_> = return_values(&block)
                .into_iter()
                .map(|(width, value)| (width, value.clone()))
                .collect();
            match &mut block.terminator {
                MirTerminator::Return => {
                    if let Some(site) = route {
                        let exit = site.exits.iter().find(|e| e.block == Some(original.id))
                            .expect("complete return coverage");
                        if exit.omit() {
                            block.ops.pop();
                        }
                        block.terminator = MirTerminator::Jump(MirEdge::plain(exit.target));
                        origins.insert(block.id, parent);
                        cloned.push(block);
                        continue;
                    }
                    let mut edge = MirEdge::plain(continuation.unwrap());
                    for result in &results {
                        let MirResultHome::ReturnSlot { offset } = result.home else {
                            unreachable!("classified call result home")
                        };
                        let (width, value) = &returns[offset as usize / 2];
                        edge.args.push(MirEdgeArg {
                            value: value.clone(),
                            width: *width,
                        });
                    }
                    block.terminator = MirTerminator::Jump(edge);
                }
                MirTerminator::Jump(edge) => edge.target = blocks[&edge.target],
                MirTerminator::Branch {
                    then_edge,
                    else_edge,
                    ..
                } => {
                    then_edge.target = blocks[&then_edge.target];
                    else_edge.target = blocks[&else_edge.target];
                }
                _ => unreachable!("classified leaf control"),
            }
            origins.insert(block.id, parent);
            cloned.push(block);
        }
        if route.is_none() && leaf.routine.inline.requested() && cloned.len() == 1 {
            // A straight-line body needs no CFG boundary. Fresh capture and
            // clone IDs make these copies simultaneous without scratch homes;
            // ordinary local copy propagation can then remove redundant moves.
            let mut body = cloned.pop().unwrap();
            let input_temps: std::collections::BTreeSet<_> =
                crate::mir6502::analysis::effects::classify_op(
                    &caller.blocks[block_index].ops[op_index],
                )
                .logical
                .temp_uses
                .iter()
                .map(|a| a.temp())
                .collect();
            let MirTerminator::Jump(edge) = &body.terminator else {
                unreachable!()
            };
            let retained_helpers = body
                .ops
                .iter()
                .any(|op| matches!(op, MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. }));
            let mut result_ids = BTreeMap::new();
            for (result, arg) in results.iter().zip(&edge.args) {
                if let (MirDef::VTemp(dest), MirValue::Def(MirDef::VTemp(source))) =
                    (&result.dst, &arg.value)
                    && !retained_helpers
                    && !input_temps.contains(dest)
                    && temps.values().any(|id| id == source)
                    && !result_ids.contains_key(source)
                {
                    result_ids.insert(*source, *dest);
                }
            }
            remap_block_temps(&mut body, &result_ids);
            let mut ops: Vec<_> = captures
                .iter()
                .zip(&args)
                .map(|(temp, arg)| MirOp::Move {
                    dst: MirDef::VTemp(*temp),
                    src: arg.value.clone(),
                    width: arg.width,
                })
                .collect();
            ops.extend(body.ops);
            let MirTerminator::Jump(edge) = body.terminator else {
                unreachable!()
            };
            ops.extend(
                results
                    .into_iter()
                    .zip(edge.args)
                    .filter_map(|(result, arg)| {
                        if retained_helpers {
                            let MirResultHome::ReturnSlot { offset } = result.home else {
                                unreachable!()
                            };
                            Some(MirOp::Load {
                                dst: result.dst,
                                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                                    0xA0 + offset as u8,
                                ))),
                                width: result.width,
                            })
                        } else {
                            (arg.value != MirValue::Def(result.dst.clone())).then_some(
                                MirOp::Move {
                                    dst: result.dst,
                                    src: arg.value,
                                    width: result.width,
                                },
                            )
                        }
                    }),
            );
            fold_inline_copies(
                &mut ops,
                &temps.values().chain(&captures).copied().collect(),
            );
            helper_inputs_proven &= super::inlining_helpers::inputs_correspond(leaf, &args, &ops);
            caller.blocks[block_index]
                .ops
                .splice(op_index..op_index + 1, ops);
            caller
                .temps
                .extend(temps.values().map(|id| MirTemp { id: *id }));
            caller
                .temps
                .extend(captures.into_iter().map(|id| MirTemp { id }));
            sites += 1;
            continue;
        }
        let block = &mut caller.blocks[block_index];
        let suffix = block.ops.split_off(op_index + 1);
        block.ops.pop();
        let old_terminator = std::mem::replace(
            &mut block.terminator,
            MirTerminator::Jump(MirEdge {
                target: blocks[&leaf.routine.blocks[0].id],
                args: args
                    .iter()
                    .map(|a| MirEdgeArg {
                        value: a.value.clone(),
                        width: a.width,
                    })
                    .collect(),
            }),
        );
        if let Some(continuation_id) = continuation {
            let params = results
                .into_iter()
                .map(|result| {
                    let MirDef::VTemp(dest) = result.dst else {
                        unreachable!("classified call result")
                    };
                    MirBlockParam {
                        dest,
                        width: result.width,
                    }
                })
                .collect();
            cloned.push(MirBlock {
                id: continuation_id,
                label: format!("inline_continue_{}", continuation_id.0),
                params,
                ops: suffix,
                terminator: old_terminator,
            });
            origins.insert(continuation_id, parent);
        }
        caller
            .blocks
            .splice(block_index + 1..block_index + 1, cloned);
        caller
            .temps
            .extend(temps.values().map(|id| MirTemp { id: *id }));
        caller
            .temps
            .extend(captures.into_iter().map(|id| MirTemp { id }));
        sites += 1;
    }
    for slot in &leaf.routine.frame.fixed_zero_page {
        if !caller.frame.fixed_zero_page.contains(&slot) {
            caller.frame.fixed_zero_page.push(*slot);
        }
    }
    caller
        .frame
        .fixed_locals
        .extend(leaf.routine.frame.fixed_locals.iter().cloned());
    Ok(Expansion {
        sites,
        helper_inputs_proven,
        origins,
        sites_by_block,
    })
}

#[allow(dead_code)]
pub(in crate::mir6502) fn materialize(
    program: MirProgram,
    census: LeafCensus,
    config: &Mir6502Config,
    origin: u16,
    runtime: Runtime,
) -> Result<crate::mir6502::preparation::PreparedProgram, Vec<MirDiagnostic>> {
    materialize_traced(&crate::mir6502::selection::Driver::default(), program, census, config, origin, runtime, &crate::mir6502::trace::Trace::disabled())
}

pub(in crate::mir6502) fn materialize_traced(
    driver: &crate::mir6502::selection::Driver,
    program: MirProgram,
    census: LeafCensus,
    config: &Mir6502Config,
    origin: u16,
    runtime: Runtime,
    trace: &crate::mir6502::trace::Trace,
) -> Result<crate::mir6502::preparation::PreparedProgram, Vec<MirDiagnostic>> {
    select::<true, true>(driver, program, census, config, origin, runtime, trace)
}

// Tests can isolate size admission or run the original full search and replay.
fn select<const OPTIMIZE_TRIALS: bool, const PRUNE_SIZE: bool>(
    driver: &crate::mir6502::selection::Driver,
    program: MirProgram,
    census: LeafCensus,
    config: &Mir6502Config,
    origin: u16,
    runtime: Runtime,
    trace: &crate::mir6502::trace::Trace,
) -> Result<crate::mir6502::preparation::PreparedProgram, Vec<MirDiagnostic>> {
    trace.run("inlining", |trace| {
    trace.snapshot("attempt-input", &program);

    let mut stats = MirPeepholeStats::with_trace(trace);
    for routine in program.routines.iter().filter(|r| r.inline.requested()) {
        stats.record(routine.id, "inline-requested-routine");
        let callers: Vec<_> = program
            .routines
            .iter()
            .filter(|caller| {
                caller.blocks.iter().flat_map(|b| &b.ops).any(|op| {
                    matches!(op,
                MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == routine.id)
                })
            })
            .collect();
        if callers.is_empty() {
            stats.record(routine.id, "inline-request-declined");
            stats.record_site(
                routine.id,
                "leaf-inline",
                "preference=prefer outcome=declined-no-call-sites",
            );
        }
        if let Some(reason) = census.rejected.get(&routine.id) {
            for caller in callers {
                report_decision(
                    &mut stats,
                    &program,
                    caller.id,
                    routine.id,
                    &format!("declined-{reason}"),
                    None,
                    None,
                );
            }
        }
    }
    for (id, reason) in &census.rejected {
        stats.record_dynamic(*id, format!("leaf-inline-blocked-{reason}"));
    }
    let mut current = program;
    let mut groups = current
        .routines
        .iter()
        .flat_map(|r| {
            let mut counts = BTreeMap::<RoutineId, usize>::new();
            for op in r.blocks.iter().flat_map(|b| &b.ops) {
                if let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = op
                {
                    if census.leaves.contains_key(id) {
                        *counts.entry(*id).or_default() += 1;
                    }
                }
            }
            counts
                .into_iter()
                .map(move |(callee, count)| (r.id, callee, count))
        })
        .collect::<Vec<_>>();
    // Cheap ranking only: actual target costs below decide acceptance.
    groups.sort_by_key(|(caller, callee, count)| {
        let leaf = &census.leaves[callee];
        // The original body remains in the output, including after its
        // final use. Charge duplicated operations, helpers and live temps.
        let transport = count * (12 + 4 * leaf.params.len());
        let pressure = if trace.policy.regional() {
            let forms: usize = leaf.routine.blocks.iter().flat_map(|b| &b.ops)
                .map(|op| if matches!(op, MirOp::RuntimeHelper { .. }) { 6 } else { 1 }).sum();
            count * (forms + leaf.routine.temps.len())
        } else { 0 };
        (
            !census.leaves[callee].routine.inline.requested(),
            std::cmp::Reverse(transport as i64 - pressure as i64),
            *caller,
            *callee,
        )
    });
    if groups.is_empty() {
        maybe_report_peepholes(&current, &stats, config);
        return trace.run("fallback-or-selected-replay", |trace| driver.after(crate::mir6502::selection::Family::Inline,
            current, config, origin, runtime, true,
         trace,));
    }
    let mut trials = [0; 2];
    let mut baseline = trace.count_materializations("inline_baseline_materializations", || {
        trace.run("baseline-materialization", |trace| {
            driver.after(crate::mir6502::selection::Family::Inline,
                current.clone(), config, origin, runtime, false, trace,
            )
        })
    })?;
    let mut baseline_image = Image::build_traced(&baseline, origin, trace);
    let initial_bytes = baseline_image.as_ref().map_or(0, |i| i.len());
    let mut caller_growth = BTreeMap::<(RoutineId, bool), usize>::new();
    let mut program_growth = [0; 2];
    for (caller_id, callee_id, count) in groups {
        use crate::mir6502::selection::{Family, transaction::Edit};
        if trace.retry_caller().is_some_and(|id| id != caller_id) { continue; }
        trace.discovered(Edit::Core(Family::Inline));
        let requested = census.leaves[&callee_id].routine.inline.requested();
        let policy = usize::from(requested);
        stats.record_many(caller_id, "leaf-inline-candidate", count);
        let caller_index = current
            .routines
            .iter()
            .position(|r| r.id == caller_id)
            .unwrap();
        if count > MAX_SITES_PER_GROUP || trials[policy] >= MAX_TRIALS {
            stats.record_many(caller_id, "leaf-inline-blocked-budget", count);
            report_decision(
                &mut stats,
                &current,
                caller_id,
                callee_id,
                "declined-budget",
                None,
                None,
            );
            continue;
        }
        if !caller_supported(&current.routines[caller_index]) {
            stats.record_many(caller_id, "leaf-inline-blocked-caller", count);
            report_decision(
                &mut stats,
                &current,
                caller_id,
                callee_id,
                "declined-caller-machine-state",
                None,
                None,
            );
            continue;
        }
        let leaf = &census.leaves[&callee_id];
        if trace.policy.procedures() && !requested {
            let prediction = trace.transaction.as_ref().unwrap()
                .schedule.borrow().growth.get(&callee_id).copied();
            let limit = estimate_limit(config.optimization_goal, config.enable_parameter_home_selection,
                current.routines[caller_index].frame.params.len(),leaf.routine.frame.params.len());
            let skip = trace.policy == crate::mir6502::selection::planning::Policy::Estimated
                && prediction.is_some_and(|p|p>limit);
            trace.event("procedure-call-prediction",||serde_json::json!({
                "caller":caller_id.0,"callee":callee_id.0,"sites":count,
                "growth_per_site":prediction,"limit":limit,"skipped":skip
            }));
            if skip {
                trace.count("procedure_call_predictions_declined",1);
                report_decision(&mut stats,&current,caller_id,callee_id,"declined-estimate",None,None);
                continue;
            }
        }
        let mut plan = (config.enable_peepholes && config.enable_boolean_returns)
            .then(|| direct::plan(&current.routines[caller_index], leaf)).flatten();
        if let Some(plan) = &mut plan {
            observation::prove(&current, caller_id, &census, origin, plan, trace);
        }
        let caller = &current.routines[caller_index];
        let size_candidate = OPTIMIZE_TRIALS && !requested && count == 1
            && runtime == Runtime::Standalone && config.optimization_goal == OptimizationGoal::Size
            && trace.policy == crate::mir6502::selection::planning::Policy::Established
            && baseline_image.is_some() && estimate::size_candidate(caller, leaf, plan.as_ref());
        if size_candidate {
            trace.count("inline_size_predictions", 1);
        }
        let prediction = if size_candidate || trace.enabled() {
            estimate::estimate(caller, leaf, count, plan.as_ref())
        } else {
            None
        };
        trace.event("inline-planning-estimate", || {
            serde_json::json!({
                "caller": caller_id.0, "callee": callee_id.0,
                "sites": count,
                "size_candidate": size_candidate,
                "form": plan.as_ref().map_or("value", |p| if p.tree.is_some() {"boolean"} else {"constant"}),
                "arguments": estimate::trace_sites(&current.routines[caller_index], callee_id),
                "growth": prediction.map(|p| p.growth),
                "reserve": prediction.map(|p| p.reserve),
                "cycles": prediction.map(|p| p.cycles)
            })
        });
        let mut decline_size = false;
        if !requested && let Some(image) = &baseline_image {
            let allowance = remaining_growth(
                growth_budget(config.optimization_goal, false),
                count,
                caller_growth.get(&(caller_id, false)).copied().unwrap_or(0),
                program_growth[policy],
                program_growth.iter().sum(),
            );
            let estimate = image.estimate_growth(
                &current.routines[caller_index], &census.leaves[&callee_id], count,
                config.enable_peepholes && config.enable_boolean_returns, plan.as_ref(),
            );
            // The linked filter keeps its own budget and margin. Only use
            // the typed estimate where the linked one has no price.
            decline_size = PRUNE_SIZE && size_candidate && estimate.is_none()
                && prediction.is_some_and(|p| p.growth >= 2);
            trace.event("inline-growth-estimate", || serde_json::json!({
                "caller": caller_id.0, "callee": callee_id.0, "sites": count,
                "allowance_bytes": allowance, "estimated_growth_bytes": estimate,
            }));
            if OPTIMIZE_TRIALS && estimate.zip(allowance).is_some_and(|(growth, limit)| {
                growth > limit + GROWTH_MARGIN_PER_SITE * count
            }) {
                // Preserve the original search window. This group consumes
                // one trial slot but no growth budget.
                trials[policy] += 1;
                trace.count("inline_early_declines", 1);
                stats.record_many(caller_id, "leaf-inline-estimated-over-budget", count);
                report_decision(
                    &mut stats, &current, caller_id, callee_id,
                    "declined-estimated-growth", None, None,
                );
                continue;
            }
        }
        // Expansion changes the caller CFG and can change helper selection.
        // Each group needs its own path and growth evidence.
        if !trace.may_try(Edit::Core(Family::Inline)) {
            stats.record_many(caller_id, "leaf-inline-blocked-budget", count);
            report_decision(&mut stats, &current, caller_id, callee_id,
                "declined-request-budget", None, None);
            continue;
        }
        let mut candidate = current.clone();
        let mut expansion = expand_planned(&mut candidate.routines[caller_index], leaf, plan.as_ref())?;
        if let Some(direct) = &plan && !direct::valid(
            &current.routines[caller_index], &candidate.routines[caller_index], direct,
        ) {
            candidate.routines[caller_index] = current.routines[caller_index].clone();
            expansion = expand_planned(&mut candidate.routines[caller_index], leaf, None)?;
            plan = None;
            decline_size = false;
        }
        if !expansion.helper_inputs_proven {
            report_decision(
                &mut stats,
                &current,
                caller_id,
                callee_id,
                "declined-helper-input-correspondence",
                None,
                None,
            );
            continue;
        }
        crate::mir6502::verify_program(&candidate, MirPhase::PreMaterialization)?;
        // Consume the same search slot as a rejected full trial, without
        // charging bytes or reporting a materialization that never ran.
        trials[policy] += 1;
        if decline_size {
            trace.count("inline_size_declines", 1);
            stats.record(caller_id, "leaf-inline-predicted-size-growth");
            report_decision(&mut stats, &current, caller_id, callee_id,
                "declined-size-prediction", None, None);
            continue;
        }
        if let Some(plan) = &plan {
            stats.record_many(caller_id, "leaf-inline-direct-trial", plan.sites.len());
        }
        trace.event("inline-expansion", || serde_json::json!({
            "caller":caller_id.0, "callee":callee_id.0, "sites":count,
            "form":plan.as_ref().map_or("value", |p| if p.tree.is_some() {"boolean"} else {"constant"}),
            "routes":plan.as_ref().map(|p| p.routes()),
        }));
        stats.record(caller_id, "leaf-inline-trials");
        trace.count("inline_trials", 1);
        let trial = if trace.policy.regional() && !trace.retrying() {
            driver.patch(&baseline, Family::Inline, candidate.clone(), config, origin, runtime, trace)
                .ok_or_else(|| vec![MirDiagnostic::routine("<inline>", "open regional dependency")])
        } else { trace.count_materializations("inline_candidate_materializations", || {
            trace.run("candidate-materialization", |trace| {
                driver.after(crate::mir6502::selection::Family::Inline,
                    candidate.clone(), config, origin, runtime, false, trace,
                )
            })
        }) };
        if trial.is_err() && trace.policy.regional() {
            if trace.collecting() {
                let body: usize = leaf.routine.blocks.iter().map(|b| b.ops.len()).sum();
                let gain = (12 + 4 * leaf.params.len()) as i64 - body as i64;
                trace.defer_group(Family::Inline, &baseline, vec![caller_id,callee_id],
                    Some((caller_id,leaf.clone())), Some(count as i64 * gain));
            }
        }
        let Some((trial, image)) = trial
            .ok()
            .and_then(|p| Image::build_traced(&p, origin, trace).map(|image| (p, image)))
        else {
            stats.record_many(caller_id, "leaf-inline-blocked-unknown", count);
            report_decision(
                &mut stats,
                &current,
                caller_id,
                callee_id,
                "declined-materialization-uncertain",
                None,
                None,
            );
            continue;
        };
        let Some(before) = &baseline_image else {
            stats.record_many(caller_id, "leaf-inline-blocked-unknown", count);
            report_decision(
                &mut stats,
                &current,
                caller_id,
                callee_id,
                "declined-baseline-uncertain",
                None,
                None,
            );
            continue;
        };
        // All bodies and storage remain in the emitted image: no speculative
        // credit for deleting the original callee, even after its last call.
        let goal = config.optimization_goal;
        let (change, charged, within) = {
            let change = Change::between(
                (before.len(), before.occupied_end),
                (image.len(), image.occupied_end),
            );
            let caller = image.routine_bytes(caller_id).saturating_sub(before.routine_bytes(caller_id));
            trace.event("inline-layout", || serde_json::json!({
                "caller":caller_id.0, "callee":callee_id.0,
                "branch_timing":"untaken-2-taken-3",
                "caller_before":before.routine_bytes(caller_id), "caller_after":image.routine_bytes(caller_id),
                "image_delta": change.bytes, "before_end":before.occupied_end, "after_end":image.occupied_end,
            }));
            let charge = caller.max(change.bytes.max(0) as usize);
            let within = within_growth_budget(
                growth_budget(goal, requested), expansion.sites, charge,
                caller_growth.get(&(caller_id, requested)).copied().unwrap_or(0),
                program_growth[policy], program_growth.iter().sum(),
                image.len().saturating_sub(initial_bytes),
            );
            (change, charge, within)
        };
        if !within {
            change.report(trace, goal, "inline", None, charged, Err("declined-growth-budget"));
            stats.record_many(caller_id, "leaf-inline-blocked-budget", count);
            report_decision(&mut stats, &current, caller_id, callee_id,
                "declined-growth-budget", Some(charged), None);
            continue;
        }
        if baseline.routines.len() != trial.routines.len()
            || baseline
                .routines
                .iter()
                .filter(|r| r.id != caller_id)
                .any(|old| trial.routines.iter().find(|r| r.id == old.id) != Some(old))
        {
            stats.record_many(caller_id, "leaf-inline-blocked-surrounding-code", count);
            report_decision(
                &mut stats,
                &current,
                caller_id,
                callee_id,
                "declined-surrounding-code",
                Some(charged),
                None,
            );
            continue;
        }
        let old_caller = baseline
            .routines
            .iter()
            .find(|r| r.id == caller_id)
            .unwrap();
        let decision = {
            let timing = saving(
                before, &image, old_caller,
                trial.routines.iter().find(|r| r.id == caller_id).unwrap(),
                callee_id, &expansion.origins, &expansion.sites_by_block,
                plan.is_some(), goal == OptimizationGoal::Balanced, trace,
            );
            let result = timing.ok_or("declined-cost-uncertain").and_then(|cost| {
                change.decide(goal, cost, matches!(cost, Timing::Faster(_)), true)
            });
            change.report(trace, goal, "inline", timing, charged, result);
            (result, timing)
        };
        let cycles = match decision.1 {
            Some(Timing::Faster(n)) => Some(n),
            Some(Timing::NoWorse) => Some(0),
            Some(_) if goal == OptimizationGoal::Balanced => Some(0),
            _ => None,
        };
        if let Err(reason) = decision.0 {
            let counter = if decision.1.is_none() {
                "leaf-inline-blocked-cost"
            } else {
                "leaf-inline-blocked-non-improvement"
            };
            stats.record_many(caller_id, counter, count);
            report_decision(&mut stats, &current, caller_id, callee_id, reason, Some(charged), cycles);
            continue;
        }
        report_decision(&mut stats, &current, caller_id, callee_id, "applied", Some(charged), cycles);
        stats.record_many(caller_id, "leaf-inline-applied", expansion.sites);
        stats.record_many(caller_id, "leaf-inline-growth-bytes", charged);
        stats.record_many(
            caller_id,
            "leaf-inline-estimated-cycles-saved",
            cycles.unwrap_or(0) as usize,
        );
        *caller_growth.entry((caller_id, requested)).or_default() += charged;
        program_growth[policy] += charged;
        current = candidate;
        driver.inline_winner(&trial);
        if trace.policy.regional() && let Some(tx) = &trace.transaction {
            if trace.policy.procedures() {
                tx.inline.borrow_mut().push(replay::Proof {
                    before: baseline_image.take().unwrap(), caller: old_caller.clone(),
                    replacement: trial.routines.iter().find(|r| r.id == caller_id).unwrap().clone(),
                    callee: baseline.routines.iter().find(|r|r.id == callee_id).unwrap().clone(),
                    origins: expansion.origins, sites: expansion.sites_by_block,
                    direct: plan.is_some(), goal, charge: charged, change,
                });
                let mut schedule = tx.schedule.borrow_mut();
                let (users, helpers) = schedule.copied(&current.routines[caller_index], &leaf.routine);
                debug_assert_eq!(schedule.graph, crate::mir6502::selection::graph::Calls::collect(&current));
                trace.event("procedure-inline", || serde_json::json!({
                    "caller":caller_id.0, "callee":callee_id.0, "direct_users":users,
                    "helper_sites":helpers, "retired_bytes":0
                }));
            }
            tx.timed.borrow_mut().extend([caller_id, callee_id]);
            trace.count("regional_inline_acceptances", 1);
            trace.for_edit(Edit::Core(Family::Inline)).retain_measurement(&trial);
        }
        // Only procedure placement can replay the original paths.
        baseline = trial.guard_checkpoint(trace.policy.regional() && !trace.policy.procedures());
        baseline_image = Some(image);
    }
    maybe_report_peepholes(&current, &stats, config);
    if trace.policy.regional() {
        use crate::mir6502::selection::{Family, transaction::Edit};
        trace.for_edit(Edit::Core(Family::Inline)).retain_measurement(&baseline);
    }
    trace.snapshot("inline-selected-source", &current);
    let result = if OPTIMIZE_TRIALS && (driver.is_bounded() || !super::stats::reporting_enabled(config)) {
        // Rejected trials never advance the winning source and image.
        trace.count("inline_winner_reuses", 1);
        baseline
    } else {
        let replay = trace.child("inline-final-rematerialization", "selected-input-replay");
        trace.count_materializations("inline_replay_materializations", || {
            driver.after(crate::mir6502::selection::Family::Inline,
                current, config, origin, runtime, true, &replay,
            )
        })?
    };
    crate::mir6502::verify_program_at_origin(&result, MirPhase::PreEmission, origin)?;
    Ok(result)

    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::analysis::leaf_routines::{analyze, return_store};

    include!("inlining_scalar_tests.rs");
    include!("inlining_q4_tests.rs");
    include!("inlining_trial_tests.rs");

    fn lower(source: &str) -> MirProgram {
        let tokens = crate::lexer::tokenize(source).unwrap();
        let ast = crate::parser::parse(&tokens).unwrap();
        let model = crate::semantic::analyze(&ast).unwrap();
        let semir = crate::semantic::ir::lower_program(&ast, &model);
        let nir = crate::nir::optimize_program(&crate::nir::lower_program(&semir)).unwrap();
        crate::mir6502::lower_program(&nir).unwrap()
    }

    const SOURCE: &str = "BYTE input,output BYTE FUNC Map(BYTE value) IF (value AND $80)#0 THEN RETURN((value LSH 1) XOR $1B) FI RETURN(value LSH 1) PROC Main() output=Map(input) RETURN";

    #[test]
    fn costed_pipeline_accepts_small_leaf_and_keeps_original_body() {
        let program = lower(SOURCE);
        let mut config = Mir6502Config::optimized();
        config.enable_small_leaf_inlining = true;
        let materialized = crate::mir6502::materialize_program(program, &config).unwrap();
        assert_eq!(materialized.routines.len(), 2);
        assert!(
            !materialized.routines[1]
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(
                    op,
                    MirOp::Call {
                        target: MirCallTarget::Routine(RoutineId(0)),
                        ..
                    }
                )),
            "{}",
            crate::mir6502::format_program(&materialized)
        );
    }

    #[test]
    fn branching_leaf_expansion_preserves_public_returns_and_verifies() {
        let mut program = lower(SOURCE);
        let census = analyze(&program);
        assert_eq!(census.leaves.len(), 1, "{census:?}");
        let leaf = census.leaves.values().next().unwrap();
        let expanded = expand_group(&mut program.routines[1], leaf).unwrap();
        assert_eq!(expanded.sites, 1);
        crate::mir6502::verify_program(&program, MirPhase::PreMaterialization).unwrap();
        let caller = &program.routines[1];
        assert_eq!(
            caller
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .filter(|op| return_store(op).is_some())
                .count(),
            2
        );
        assert!(
            !caller
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op, MirOp::Call { .. }))
        );
        let materialized =
            crate::mir6502::materialize_program(program, &Mir6502Config::default()).unwrap();
        crate::mir6502::verify_program(&materialized, MirPhase::PreEmission).unwrap();
    }

    #[test]
    fn omitted_arguments_anywhere_reject_the_whole_callee() {
        let program = lower(&SOURCE.replace("output=Map(input)", "output=Map(input) output=Map()"));
        assert!(analyze(&program).leaves.is_empty());
    }

    #[test]
    fn repeated_sites_keep_distinct_clone_definitions() {
        let mut program =
            lower(&SOURCE.replace("output=Map(input)", "output=Map(input) output=Map(output)"));
        let census = analyze(&program);
        let leaf = census.leaves.values().next().unwrap();
        assert_eq!(
            expand_group(&mut program.routines[1], leaf).unwrap().sites,
            2
        );
        crate::mir6502::verify_program(&program, MirPhase::PreMaterialization).unwrap();
        crate::mir6502::materialize_program(program, &Mir6502Config::default()).unwrap();
    }

    fn compile_image(source: &str, inline: bool) -> (MirProgram, Image) {
        let mut config = Mir6502Config::optimized();
        config.enable_small_leaf_inlining = inline;
        let program = crate::mir6502::materialize_program(lower(source), &config).unwrap();
        let image = Image::build(&program, 0x2000).unwrap();
        (program, image)
    }

    fn calls_to(program: &MirProgram, callee: RoutineId) -> usize {
        program.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == callee)).count()
    }

    #[test]
    fn emitted_branches_and_public_returns_match_for_all_bytes() {
        let source = SOURCE.replace("BYTE input,output", "BYTE input=$600,output=$601");
        for source in [
            source.clone(),
            source.replace("output=Map(input)", "output=Map(input) output=Map(output)"),
            source.replace("Map(input)", "Map(input XOR $5A)"),
        ] {
            let (before, old) = compile_image(&source, false);
            let (after, new) = compile_image(&source, true);
            assert!(calls_to(&before, RoutineId(0)) > 0);
            assert_eq!(calls_to(&after, RoutineId(0)), 0);
            let entry = |image: &Image| {
                image
                    .blocks
                    .iter()
                    .find(|(r, _, _)| *r == RoutineId(1))
                    .unwrap()
                    .2
                    .start
            };
            for input in 0..=255 {
                let old_result =
                    super::super::leaf_test_cpu::run(&old.bytes, 0x2000, entry(&old), input);
                let new_result =
                    super::super::leaf_test_cpu::run(&new.bytes, 0x2000, entry(&new), input);
                assert_eq!(old_result, new_result, "input={input}");
                let map = |b: u8| (b << 1) ^ if b & 0x80 != 0 { 0x1b } else { 0 };
                let input = if source.contains("$5A") {
                    input ^ 0x5a
                } else {
                    input
                };
                let expected = if calls_to(&before, RoutineId(0)) == 1 {
                    map(input)
                } else {
                    map(map(input))
                };
                assert_eq!(new_result.0, expected);
            }
        }
    }

    #[test]
    fn two_byte_actuals_are_captured_before_expansion() {
        let source = "BYTE input=$600,output=$601 BYTE FUNC Mix(BYTE left,right) RETURN((left LSH 1) XOR right) PROC Main() output=Mix(input,input+1) RETURN";
        let (before, old) = compile_image(source, false);
        let (after, new) = compile_image(source, true);
        assert_eq!(calls_to(&before, RoutineId(0)), 1);
        assert_eq!(calls_to(&after, RoutineId(0)), 0);
        for input in 0..=255 {
            let run = |image: &Image| {
                super::super::leaf_test_cpu::run(
                    &image.bytes,
                    0x2000,
                    image
                        .blocks
                        .iter()
                        .find(|(r, _, _)| *r == RoutineId(1))
                        .unwrap()
                        .2
                        .start,
                    input,
                )
            };
            assert_eq!(run(&old), run(&new));
            assert_eq!(run(&new).0, (input << 1) ^ input.wrapping_add(1));
        }
    }

    #[test]
    fn effects_addresses_and_mutable_parameters_are_rejected() {
        let bodies = [
            "value==+1 RETURN(value)",
            "RETURN(input)",
            "BYTE ARRAY data(2) RETURN(data(value))",
            "BYTE POINTER p RETURN(p^)",
            "DO value==+1 UNTIL value=0 OD RETURN(value)",
        ];
        for body in bodies {
            let source = format!(
                "BYTE input,output BYTE FUNC Map(BYTE value) {body} PROC Main() output=Map(input) RETURN"
            );
            let census = analyze(&lower(&source));
            assert!(census.leaves.is_empty(), "accepted {body}: {census:?}");
        }
        let source = SOURCE
            .replace("BYTE input,output", "BYTE input,output CARD address")
            .replace("output=Map(input)", "address=Map output=Map(input)");
        assert!(analyze(&lower(&source)).leaves.is_empty());
    }

    #[test]
    fn site_budget_and_default_configuration_retain_calls() {
        assert!(!Mir6502Config::default().enable_small_leaf_inlining);
        let source = SOURCE.replace(
            "output=Map(input)",
            &"output=Map(input) ".repeat(MAX_SITES_PER_GROUP + 1),
        );
        let (program, _) = compile_image(&source, true);
        assert_eq!(calls_to(&program, RoutineId(0)), MAX_SITES_PER_GROUP + 1);
        let mut config = Mir6502Config::optimized();
        config.enable_peepholes = false;
        let program = crate::mir6502::materialize_program(lower(SOURCE), &config).unwrap();
        assert_eq!(calls_to(&program, RoutineId(0)), 1);
    }

    #[test]
    fn machine_state_callers_are_not_expanded() {
        let mut program = lower(SOURCE);
        let caller = &mut program.routines[1];
        caller.blocks[0].ops.insert(
            0,
            MirOp::Move {
                dst: MirDef::VTemp(MirTempId(1000)),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
        );
        assert!(!caller_supported(caller));
        caller.blocks[0].ops.remove(0);
        caller.abi = MirRoutineAbi::ActionObservable;
        assert!(!caller_supported(caller));
    }

    #[test]
    fn growth_budgets_are_cumulative_and_inclusive() {
        let auto = growth_budget(OptimizationGoal::Balanced, false);
        let prefer = growth_budget(OptimizationGoal::Balanced, true);
        let speed = growth_budget(OptimizationGoal::Speed, false);
        assert!(within_growth_budget(speed, 1, 192, 320, 832, 1088, 1280));
        assert!(!within_growth_budget(speed, 1, 193, 0, 0, 0, 0));
        assert!(!within_growth_budget(speed, 1, 192, 321, 0, 0, 0));
        assert!(!within_growth_budget(speed, 1, 192, 0, 833, 833, 0));
        assert!(!within_growth_budget(speed, 1, 192, 0, 0, 1089, 0));
        assert!(within_growth_budget(auto, 1, 32, 96, 224, 224, 256));
        assert!(!within_growth_budget(auto, 1, 33, 0, 0, 0, 33));
        assert!(!within_growth_budget(auto, 2, 33, 96, 96, 96, 129));
        assert!(!within_growth_budget(auto, 2, 33, 0, 224, 224, 257));
        assert!(!within_growth_budget(auto, 2, 33, 0, 224, 224, 0));
        assert!(within_growth_budget(prefer, 1, 128, 384, 896, 1152, 1280));
        assert!(within_growth_budget(prefer, 1, 192, 0, 0, 0, 192));
        assert!(!within_growth_budget(prefer, 1, 193, 0, 0, 0, 193));
        assert!(!within_growth_budget(prefer, 1, 128, 385, 0, 0, 128));
        assert!(!within_growth_budget(prefer, 1, 128, 0, 897, 897, 1025));
        assert!(!within_growth_budget(prefer, 1, 128, 0, 0, 1153, 1280));
        assert!(!within_growth_budget(prefer, 1, 0, 0, 0, 0, 1281));
    }

    #[test]
    fn preference_selects_a_larger_byte_leaf_without_changing_automatic_limits() {
        let mut expr = "value".to_string();
        for n in 1..=8 {
            expr = format!("(({expr} LSH 1) XOR {n})");
        }
        let source = format!(
            "BYTE input=$600,output=$601 INLINE BYTE FUNC Map(BYTE value) RETURN({expr}) PROC Main() output=Map(input) RETURN"
        );
        let (ordinary, _) = compile_image(&source.replace("INLINE ", ""), true);
        assert_eq!(calls_to(&ordinary, RoutineId(0)), 1);
        let (control, old) = compile_image(&source, false);
        let (selected, new) = compile_image(&source, true);
        assert_eq!(calls_to(&control, RoutineId(0)), 1);
        assert_eq!(calls_to(&selected, RoutineId(0)), 0);
        for input in 0..=255 {
            let run = |image: &Image| {
                super::super::leaf_test_cpu::run(
                    &image.bytes,
                    0x2000,
                    image
                        .blocks
                        .iter()
                        .find(|(r, _, _)| *r == RoutineId(1))
                        .unwrap()
                        .2
                        .start,
                    input,
                )
            };
            assert_eq!(run(&old), run(&new));
        }
    }

    #[test]
    fn requested_recursion_storage_and_omitted_arguments_remain_ineligible() {
        for source in [
            "BYTE input,output INLINE BYTE FUNC Map(BYTE value) IF value THEN RETURN(Map(value-1)) FI RETURN(0) PROC Main() output=Map(input) RETURN",
            "BYTE input,output INLINE BYTE FUNC Map(BYTE value) value==+1 RETURN(value) PROC Main() output=Map(input) RETURN",
            "BYTE input,output INLINE BYTE FUNC Map(BYTE value) RETURN(value XOR 1) PROC Main() output=Map(input) output=Map() RETURN",
        ] {
            let census = analyze(&lower(source));
            assert!(census.leaves.is_empty(), "{census:?}");
            if source.contains("Map(value-1)") {
                assert_eq!(census.rejected[&RoutineId(0)], "recursion");
            }
        }
        let (tail, _) = compile_image("INLINE PROC Ping() RETURN PROC Main() Ping() RETURN", true);
        assert_eq!(calls_to(&tail, RoutineId(0)), 1);
    }

    #[test]
    fn expansion_composes_with_pointer_input_and_static_table_consumer() {
        let source = SOURCE
            .replace(
                "BYTE input,output",
                "BYTE ARRAY table=$700 BYTE output=$601",
            )
            .replace(
                "output=Map(input)",
                "BYTE POINTER p p=$600 output=table(Map(p^ XOR $5A))",
            );
        let (before, old) = compile_image(&source, false);
        // Exercise expansion composition independently of profitability. This
        // larger consumer currently fails the conservative region cost proof.
        let (costed, _) = compile_image(&source, true);
        assert_eq!(calls_to(&costed, RoutineId(0)), 1);
        let mut expanded = lower(&source);
        let leaf = analyze(&expanded).leaves.into_values().next().unwrap();
        expand_group(&mut expanded.routines[1], &leaf).unwrap();
        let mut config = Mir6502Config::optimized();
        config.enable_small_leaf_inlining = false;
        let after = crate::mir6502::materialize_program(expanded, &config).unwrap();
        let new = Image::build(&after, 0x2000).unwrap();
        assert_eq!(calls_to(&before, RoutineId(0)), 1);
        assert_eq!(calls_to(&after, RoutineId(0)), 0);
        for input in 0..=255 {
            let run = |image: &Image| {
                super::super::leaf_test_cpu::run(
                    &image.bytes,
                    0x2000,
                    image
                        .blocks
                        .iter()
                        .find(|(r, _, _)| *r == RoutineId(1))
                        .unwrap()
                        .2
                        .start,
                    input,
                )
            };
            assert_eq!(run(&old), run(&new));
            let b = input ^ 0x5a;
            assert_eq!(
                run(&new).0,
                ((b << 1) ^ if b & 0x80 != 0 { 0x1b } else { 0 }) ^ 0xa5
            );
        }
    }

    #[test]
    fn argument_call_is_not_duplicated_and_tail_calls_are_not_overcredited() {
        let source = "BYTE count=$602,output=$601 BYTE FUNC Get() count==+1 RETURN(count) BYTE FUNC Map(BYTE value) RETURN(value LSH 1) PROC Main() output=Map(Get()) RETURN";
        let (before, old) = compile_image(source, false);
        let (after, new) = compile_image(source, true);
        assert_eq!(calls_to(&after, RoutineId(0)), 1);
        assert_eq!(calls_to(&after, RoutineId(1)), 0);
        let run = |image: &Image| {
            super::super::leaf_test_cpu::run(
                &image.bytes,
                0x2000,
                image
                    .blocks
                    .iter()
                    .find(|(r, _, _)| *r == RoutineId(2))
                    .unwrap()
                    .2
                    .start,
                0,
            )
        };
        assert_eq!(run(&old), run(&new));
        assert_eq!(run(&new).0, 2);
        assert_eq!(calls_to(&before, RoutineId(1)), 1);
        let (tail, _) = compile_image("PROC Ping() RETURN PROC Main() Ping() RETURN", true);
        assert_eq!(
            calls_to(&tail, RoutineId(0)),
            1,
            "removing a tail JMP saves only 3 cycles, below the threshold"
        );
    }

    #[test]
    fn discarded_results_keep_public_store_and_loop_callers_verify() {
        let source = SOURCE.replace("output=Map(input)", "Map(input)");
        let (program, image) = compile_image(&source, true);
        assert_eq!(calls_to(&program, RoutineId(0)), 0);
        assert!(
            program.routines[1]
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))),
                        ..
                    }
                ))
        );
        assert!(!image.bytes.is_empty());
        let source = SOURCE.replace(
            "output=Map(input)",
            "FOR output=0 TO 3 DO input=Map(input) OD",
        );
        let mut program = lower(&source);
        let leaf = analyze(&program).leaves.into_values().next().unwrap();
        expand_group(&mut program.routines[1], &leaf).unwrap();
        crate::mir6502::verify_program(&program, MirPhase::PreMaterialization).unwrap();
        crate::mir6502::materialize_program(program, &Mir6502Config::default()).unwrap();
    }
}
