//! Size-neutral loop layout at the selected origin.

use super::analysis::{cfg::MirCfg, dominance::MirDominance};
use super::ir::*;
use crate::compiler::OptimizationGoal;

mod cost;
#[cfg(test)]
mod tests;
mod validation;

/// The moved interval begins with H and ends with L. Rotating it left to B
/// keeps both the body and the (possibly empty) strip after H in order.
#[derive(Clone, Debug)]
struct Plan {
    routine: RoutineId,
    entry: MirBlockId,
    header: MirBlockId,
    body: MirBlockId,
    latch: MirBlockId,
    exit: MirBlockId,
    start: usize,
    split: usize,
    original: Vec<MirBlockId>,
}

impl Plan {
    fn order(&self) -> impl Iterator<Item = MirBlockId> + '_ {
        let (head, body) = self.original.split_at(self.split);
        body.iter().chain(head).copied()
    }

    fn apply(&self, routine: &mut MirRoutine) -> bool {
        let Some(blocks) = routine
            .blocks
            .get_mut(self.start..self.start + self.original.len())
        else {
            return false;
        };
        if routine.id != self.routine
            || !blocks
                .iter()
                .map(|b| b.id)
                .eq(self.original.iter().copied())
        {
            return false;
        }
        blocks.rotate_left(self.split);
        true
    }
}

fn direct_jump(block: &MirBlock, to: MirBlockId) -> bool {
    matches!(&block.terminator, MirTerminator::Jump(e) if e.target == to && e.args.is_empty())
}

fn movable(block: &MirBlock) -> bool {
    block.params.is_empty()
        && !block.ops.iter().any(|op| {
            matches!(
                op,
                MirOp::MachineBlock { .. }
                    | MirOp::Barrier { .. }
                    | MirOp::Call { .. }
                    | MirOp::RuntimeHelper { .. }
                    | MirOp::SArgsCapture { .. }
            )
        })
        && match &block.terminator {
            MirTerminator::Jump(e) => e.args.is_empty(),
            MirTerminator::Branch {
                cond,
                then_edge,
                else_edge,
            } => {
                matches!(cond, MirCond::FlagTest(_) | MirCond::FusedCompare { .. })
                    && then_edge.args.is_empty()
                    && else_edge.args.is_empty()
                    && then_edge.target != else_edge.target
            }
            MirTerminator::Return | MirTerminator::Exit => true,
            MirTerminator::Unreachable => false,
        }
}

pub(super) fn candidates(program: &MirProgram) -> Vec<RoutineId> {
    program.routines.iter().filter(|r| !discover(r).is_empty()).map(|r| r.id).collect()
}

fn discover(r: &MirRoutine) -> Vec<Plan> {
    let blocks = &r.blocks;
    if !blocks.windows(2).any(|w| {
        direct_jump(&w[0], w[1].id) && matches!(w[1].terminator, MirTerminator::Branch { .. })
    }) {
        return vec![];
    }
    let Ok(cfg) = MirCfg::from_routine(r) else {
        return vec![];
    };
    let dom = MirDominance::from_cfg(&cfg);
    cfg.block_ids()
        .iter()
        .filter_map(|&id| {
            let h = cfg.block_index(id)?;
            let p = h.checked_sub(1)?;
            let entry = blocks[p].id;
            let MirTerminator::Branch {
                then_edge,
                else_edge,
                ..
            } = &blocks[h].terminator
            else {
                return None;
            };
            let incoming = cfg.predecessors(id);
            if incoming.len() != 2
                || !direct_jump(&blocks[p], id)
                || !cfg.reachable().contains(&entry)
            {
                return None;
            }
            let &latch = incoming.iter().find(|&&x| x != entry)?;
            let l = cfg.block_index(latch)?;
            if l <= h || !direct_jump(&blocks[l], id) || !dom.block_dominates(id, latch) {
                return None;
            }
            let a = cfg.block_index(then_edge.target)?;
            let b = cfg.block_index(else_edge.target)?;
            let (body, exit) = if a == h + 1 && b == l + 1 || b == h + 1 && a == l + 1 {
                (h + 1, l + 1)
            } else if a.min(b) == h + 1 && a.max(b) <= l && a != b {
                (a.max(b), h + 1)
            } else {
                return None;
            };
            if !blocks[h..=l].iter().all(movable) {
                return None;
            }
            // The last block of a moved exit strip must not gain or lose a
            // fallthrough. Other predecessors of E are legal and need repricing.
            if body > h + 1 {
                let last = &blocks[body - 1];
                let out = cfg.successors(last.id);
                if out.contains(&blocks[body].id)
                    || blocks.get(l + 1).is_some_and(|next| out.contains(&next.id))
                {
                    return None;
                }
            }
            // Acyclic, closed, forward-only body with one sink. Every path
            // from the body entry must rejoin at the unique latch.
            let mut forks = 0;
            for (i, block) in blocks.iter().enumerate().take(l + 1).skip(body) {
                if !dom.block_dominates(id, block.id)
                    || cfg.predecessors(block.id).iter().any(|&pred| {
                        !(i == body && pred == id)
                            && !cfg
                                .block_index(pred)
                                .is_some_and(|j| (body..i).contains(&j))
                    })
                {
                    return None;
                }
                if i == l {
                    break;
                }
                let out = cfg.successors(block.id);
                if out.is_empty()
                    || out
                        .iter()
                        .any(|&to| !cfg.block_index(to).is_some_and(|j| i < j && j <= l))
                {
                    return None;
                }
                forks += usize::from(out.len() == 2);
                if forks > 1 {
                    return None;
                }
            }
            Some(Plan {
                routine: r.id,
                entry,
                header: id,
                body: blocks[body].id,
                latch,
                exit: blocks[exit].id,
                start: h,
                split: body - h,
                original: blocks[h..=l].iter().map(|b| b.id).collect(),
            })
        })
        .collect()
}

use super::{preparation::Executable, trace::Trace};
use cost::{Change, Image};

fn conflict(a: &Change, b: &Change) -> bool {
    // Shared incoming fixups also couple otherwise disjoint intervals.
    !a.edges.is_disjoint(&b.edges)
        || a.edges.iter().any(|&pc| b.rotation.contains(pc))
        || b.edges.iter().any(|&pc| a.rotation.contains(pc))
        || (a.plan.routine == b.plan.routine
            && (a.plan.original.contains(&b.plan.entry)
                || b.plan.original.contains(&a.plan.entry)
                || a.plan
                    .original
                    .iter()
                    .any(|id| b.plan.original.contains(id))))
}

fn proposals(
    image: &Image<'_>,
    plans: Vec<Plan>,
    goal: OptimizationGoal,
    trace: &Trace,
) -> Vec<Change> {
    let mut candidates = Vec::new();
    for plan in plans {
        let id = plan.routine;
        let h = plan.header;
        let Some(r) = image.exe.program.routines.iter().find(|r| r.id == id) else {
            continue;
        };
        match cost::price(image, r, plan, goal) {
            Ok(c) => {
                trace.event("loop-layout-price", || {
                    serde_json::json!({
                        "routine": id.0, "header": h.0,
                        "before": c.plan.original.iter().map(|b| b.0).collect::<Vec<_>>(),
                        "after": c.plan.order().map(|b| b.0).collect::<Vec<_>>(),
                        "trips": c.cost.trips, "entry_cost": c.cost.entry,
                        "trip_saving": c.cost.saving, "bypass_cost": u8::from(c.bypass.is_some())
                    })
                });
                candidates.push(c);
            }
            Err(reason) => {
                trace.event(
                    "loop-layout-refusal",
                    || serde_json::json!({"routine": id.0, "header": h.0, "reason": reason}),
                );
            }
        }
    }
    let mut excluded = vec![false; candidates.len()];
    for (i, c) in candidates.iter().enumerate() {
        for j in 0..i {
            if conflict(c, &candidates[j]) {
                excluded[i] = true;
                excluded[j] = true;
            }
        }
    }
    candidates
        .into_iter()
        .zip(excluded)
        .filter_map(|(c, overlap)| {
            if !overlap {
                return Some(c);
            }
            trace.event("loop-layout-refusal", || {
                serde_json::json!({
                    "routine": c.plan.routine.0, "header": c.plan.header.0, "reason": "conflict"
                })
            });
            None
        })
        .collect()
}

/// Only finalization of the group is speculative. Never replay any of the
/// earlier helper, home or inline choices to price a block order.
pub(super) fn select(
    control: Executable,
    goal: OptimizationGoal,
    trace: &Trace,
    outline: Option<&super::outline::Plan>,
    branches: Option<&super::branch_sharing::Plan>,
    finalize: impl FnOnce(MirProgram, &Trace) -> Result<Executable, Vec<super::MirDiagnostic>>,
) -> Executable {
    let mut plans: Vec<_> = control.program.routines.iter().flat_map(discover).collect();
    if let Some(outline) = outline {
        plans.retain(|p| !outline.protects(p.routine, &p.original));
    }
    if let Some(group) = branches {
        // Rotation replaces these terminators. Interior edges retain their
        // opcodes and are repriced from the selected relative fixups.
        plans.retain(|p| !group.protects(p.routine, [p.entry, p.header, p.latch]));
    }
    if plans.is_empty() {
        trace.skipped("loop-layout", "no-loop");
        return control;
    }
    plans.sort_by_key(|p| (p.routine, p.header));
    let Some(image) = Image::new(&control) else {
        trace.skipped("loop-layout", "missing-layout");
        return control;
    };
    let changes = proposals(&image, plans, goal, trace);
    if changes.is_empty() {
        trace.skipped("loop-layout", "no-profitable-group");
        return control;
    }
    let mut program = control.program.clone();
    for c in &changes {
        if !program
            .routines
            .iter_mut()
            .find(|r| r.id == c.plan.routine)
            .is_some_and(|r| c.plan.apply(r))
        {
            trace.skipped("loop-layout", "stale-order");
            return control;
        }
    }
    use super::selection::transaction::{Edit, Proposal};
    trace.discovered(Edit::Rotation);
    if !trace.permit(|| Proposal::new(Edit::Rotation, &control.program, &program)) {
        return control;
    }
    trace.count("loop_layout_trials", 1);
    let attempt = trace.child("loop-layout", "grouped-finalization");
    let result = finalize(program, &attempt)
        .map_err(|_| "finalization")
        .and_then(|trial| {
            validation::check(&image, &trial, &changes)?;
            if let Some(plan) = outline {
                plan.check_image(&trial)?;
            }
            if let Some(group) = branches {
                group.check_image(&trial)?;
            }
            Ok(trial)
        });
    let outcome = match &result {
        Ok(_) => "accepted",
        Err(_) => "rejected",
    };
    attempt.event("loop-layout-group", || {
        serde_json::json!({
            "outcome": outcome, "reason": result.as_ref().err(),
            "sites": changes.iter().map(|c| serde_json::json!({
                "routine": c.plan.routine.0, "header": c.plan.header.0, "trips": c.cost.trips,
                // Validation requires measured and predicted costs to agree.
                "verified_entry_cost": result.is_ok().then_some(c.cost.entry),
                "verified_trip_saving": result.is_ok().then_some(c.cost.saving),
                "verified_bypass_cost": result.is_ok().then_some(u8::from(c.bypass.is_some())),
            })).collect::<Vec<_>>()
        })
    });
    attempt.event(
        "attempt-end",
        || serde_json::json!({"scope":"attempt", "status": outcome}),
    );
    result.unwrap_or(control)
}
