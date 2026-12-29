//! Route a proved tree to shared outcomes, preserving the original consumer.

use super::{compare_branch::materialize_byte_compare_branch, stats::MirPeepholeStats};
use crate::mir6502::analysis::{
    boolean_returns::{self, Expression, PrivateInputs, Rejection, Tree},
    effects::MirFlagSet,
    machine_liveness::MirMachineLiveness,
    prehome::PreHomeAnalysisSnapshot,
    sites::{MirRoutineGeneration, MirSite},
};
use crate::mir6502::ir::*;
use crate::mir6502::rewrite::context::PreHomeRewriteContext;

enum Outcome<'a> {
    Return(&'a MirAddr),
    Value,
    Branch(MirBlockId, MirBlockId),
}

struct Region<'a> {
    expr: Expression<'a>,
    outcome: Outcome<'a>,
}

impl Outcome<'_> {
    fn name(&self) -> &'static str {
        match self {
            Self::Return(_) => "boolean-return",
            Self::Value => "boolean-value",
            Self::Branch(..) => "boolean-branch",
        }
    }
}

fn rejected(stats: &mut MirPeepholeStats, id: RoutineId, kind: &str, reason: Rejection) {
    let why = match reason {
        Rejection::Result => "result",
        Rejection::Shape => "shape",
        Rejection::Input => "input",
        Rejection::Flow => "flow",
        Rejection::Depth => "depth",
    };
    stats.record_dynamic(id, format!("{kind}-blocked-{why}"));
}

/// Earlier branch fusion has first refusal. Only consume a remaining
/// zero test when neither it nor its input escapes on a value edge.
fn branch(c: &PreHomeRewriteContext<'_, '_>, expr: &Expression<'_>) -> Option<Outcome<'static>> {
    let b = expr.block;
    let [
        MirOp::Compare {
            dst: MirCondDest::Temp(test),
            left: MirValue::Def(MirDef::VTemp(input)),
            right: MirValue::ConstU8(0) | MirValue::ConstU16(0),
            op,
            width: MirWidth::Byte,
            signed: false,
        },
    ] = &b.ops[expr.end..]
    else {
        return None;
    };
    let MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    if *input != expr.root
        || id != test
        || !then_edge.args.is_empty()
        || !else_edge.args.is_empty()
        || c.temp_uses(expr.root).len() != 1
        || !c
            .exclusive_byte_temp_flow(
                *test,
                MirSite::Op {
                    block: b.id,
                    op_index: expr.end,
                },
                MirSite::Terminator { block: b.id },
            )
            .is_proven()
        || !c.branch_machine_state_dead(b.id).is_proven()
    {
        return None;
    }
    match op {
        MirCompareOp::Ne => Some(Outcome::Branch(then_edge.target, else_edge.target)),
        MirCompareOp::Eq => Some(Outcome::Branch(else_edge.target, then_edge.target)),
        _ => None,
    }
}

// Enable together with automatic clone pricing.
const CAPTURES: bool = false;

/// Scan backward to give an outer tree priority. A rejected match consumes
/// nothing. All matches refer to the unchanged routine.
fn regions<'a, const CAPTURE: bool>(
    r: &'a MirRoutine,
    b: &'a MirBlock,
    c: &PreHomeRewriteContext<'_, '_>,
    state_dead: &dyn Fn(MirSite) -> bool,
    inputs: &PrivateInputs,
    stats: &mut MirPeepholeStats,
) -> Vec<Region<'a>> {
    let mut found = Vec::new();
    let mut limit = b.ops.len();
    if boolean_returns::return_candidate(b) {
        stats.record(r.id, "boolean-return-candidate");
        match boolean_returns::discover(r, c, c.point(MirSite::Terminator { block: b.id }), inputs)
        {
            Ok(proof) => {
                limit = proof.expression.start;
                found.push(Region {
                    expr: proof.expression,
                    outcome: Outcome::Return(proof.destination),
                });
            }
            Err(reason) => rejected(stats, r.id, "boolean-return", reason),
        }
    }
    for op_index in (0..limit).rev() {
        if op_index >= limit || boolean_returns::root(&b.ops[op_index]).is_none() {
            continue;
        }
        let point = c.point(MirSite::Op {
            block: b.id,
            op_index,
        });
        stats.record(r.id, "boolean-value-candidate");
        let expr = match boolean_returns::expression(r, c, point, inputs) {
            Ok(expr) => expr,
            Err(reason) => {
                rejected(stats, r.id, "boolean-value", reason);
                continue;
            }
        };
        if !CAPTURE && matches!(expr.input, boolean_returns::Input::Capture(_)) {
            stats.record(r.id, "boolean-value-blocked-capture");
            continue;
        }
        if let Some(outcome) = branch(c, &expr) {
            limit = expr.start;
            found.push(Region { expr, outcome });
            continue;
        }
        if !state_dead(point.site) {
            stats.record(r.id, "boolean-value-blocked-state");
            continue;
        }
        limit = expr.start;
        found.push(Region {
            expr,
            outcome: Outcome::Value,
        });
    }
    found.reverse();
    found
}

pub(super) fn expand(r: &mut MirRoutine, inputs: &PrivateInputs, stats: &mut MirPeepholeStats) {
    expand_trees::<CAPTURES>(r, inputs, stats);
}

pub(super) fn expand_trees<const CAPTURE: bool>(
    r: &mut MirRoutine,
    inputs: &PrivateInputs,
    stats: &mut MirPeepholeStats,
) {
    if !r.blocks.iter().any(boolean_returns::possible_tree) {
        return;
    }
    let Ok(snapshot) = PreHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()) else {
        return;
    };
    let context = PreHomeRewriteContext::new(&snapshot);
    let machine =
        std::cell::LazyCell::new(|| MirMachineLiveness::for_value_split(r, snapshot.cfg()));
    let state_dead = |site| {
        machine.live_after(site).is_ok_and(|live| {
            !live.flags_live(MirFlagSet::all())
                && ![MirReg::A, MirReg::X, MirReg::Y]
                    .into_iter()
                    .any(|reg| live.register_live(reg))
        })
    };
    let plans: Vec<_> = r
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| boolean_returns::possible_tree(b))
        .filter_map(|(i, b)| {
            let sites = regions::<CAPTURE>(r, b, &context, &state_dead, inputs, stats);
            (!sites.is_empty()).then_some((i, sites))
        })
        .collect();
    if plans.is_empty() {
        return;
    }
    let mut candidate = r.clone();
    let mut last = r.blocks.iter().map(|b| b.id.0).max().unwrap_or_default();
    let mut joins = Vec::new();
    for (index, sites) in &plans {
        let Some(mut blocks) = rebuild(sites, &mut last, &mut joins) else {
            stats.record(r.id, "boolean-blocked-split");
            return;
        };
        candidate.blocks[*index] = blocks.remove(0);
        candidate.blocks.extend(blocks);
    }
    if !valid_replacement(&snapshot, &candidate, &joins) {
        stats.record(r.id, "boolean-blocked-cfg");
        return;
    }
    for site in plans.iter().flat_map(|(_, sites)| sites) {
        let name = site.outcome.name();
        stats.record_dynamic(r.id, format!("{name}-selected"));
        stats.record_many_dynamic(r.id, format!("{name}-leaves"), site.expr.leaves);
    }
    *r = candidate;
}

/// Only new edges with arguments target the value joins. Check their
/// transport and re-prove the root uses in the rebuilt generation.
fn valid_replacement(
    before: &PreHomeAnalysisSnapshot<'_>,
    r: &MirRoutine,
    joins: &[(MirBlockId, MirTempId)],
) -> bool {
    let Ok(after) = PreHomeAnalysisSnapshot::new(r, before.routine().generation().next()) else {
        return false;
    };
    let c = PreHomeRewriteContext::new(&after);
    for &(block, temp) in joins {
        let preds = c.cfg().predecessors(block);
        if preds.len() != 2
            || !preds.iter().all(|id| {
                let b = &r.blocks[c.cfg().block_index(*id).unwrap()];
                let MirTerminator::Jump(edge) = &b.terminator else {
                    return false;
                };
                matches!(
                    edge.args.as_slice(),
                    [MirEdgeArg {
                        value: MirValue::ConstU8(0 | 1),
                        width: MirWidth::Byte
                    }]
                )
            })
            || !boolean_returns::root_flow(&c, temp, MirSite::BlockEntry { block })
        {
            return false;
        }
    }
    // A logical compare against a virtual byte is not yet a physical
    // flag definition in machine liveness. Check physical state at each
    // original split instead. Every new flag branch follows its own compare.
    // Compatibility temp liveness treats a full use of a byte parameter
    // as needing its absent high lane. The join proof above checks all
    // actual uses of these scalar bytes. No other input may be introduced.
    (0..before.cfg().block_ids().len()).all(|i| {
        let old = before.temp_liveness().live_in(i).unwrap();
        let new = after.temp_liveness().live_in(i).unwrap();
        new.full_temps().all(|t| old.full_temp_live(t))
            && new.exact_lanes().all(|(t, b)| {
                old.full_temp_live(t)
                    || old.exact_lane_live(t, b)
                    || (b == 1 && joins.iter().any(|&(_, root)| root == t))
            })
    })
}

fn empty(id: MirBlockId, label: &str) -> MirBlock {
    MirBlock {
        id,
        label: format!("{label}_{}", id.0),
        params: vec![],
        ops: vec![],
        terminator: MirTerminator::Return,
    }
}

/// Reserve one ID for each additional test, then the exits and join.
/// A later failure discards every change, including earlier block splits.
fn rebuild(
    sites: &[Region<'_>],
    last: &mut u32,
    joins: &mut Vec<(MirBlockId, MirTempId)>,
) -> Option<Vec<MirBlock>> {
    let b = sites.first()?.expr.block;
    let mut head = MirBlock {
        id: b.id,
        label: b.label.clone(),
        params: b.params.clone(),
        ops: vec![],
        terminator: MirTerminator::Return,
    };
    let mut blocks = Vec::new();
    let mut cursor = 0;
    for Region { expr, outcome } in sites {
        head.ops.extend_from_slice(&b.ops[cursor..expr.start]);
        cursor = expr.end;
        let end = last.checked_add(u32::try_from(expr.leaves).ok()?)?;
        let (yes, no) = match outcome {
            Outcome::Branch(yes, no) => {
                *last = end - 1;
                (*yes, *no)
            }
            _ => {
                *last = end.checked_add(1)?;
                (MirBlockId(end), MirBlockId(*last))
            }
        };
        let mut tests = Vec::with_capacity(expr.leaves);
        wire(&expr.tree, yes, no, &mut tests, end);
        let first = tests.pop()?;
        head.ops.extend(first.ops);
        head.terminator = first.terminator;
        blocks.push(head);
        blocks.extend(tests.into_iter().rev());
        match outcome {
            Outcome::Branch(..) => return Some(blocks),
            Outcome::Return(dst) => {
                for (id, value) in [(yes, 1), (no, 0)] {
                    let mut exit = empty(id, "bool_return");
                    exit.ops.push(MirOp::Store {
                        dst: (*dst).clone(),
                        src: MirValue::ConstU8(value),
                        width: MirWidth::Byte,
                    });
                    blocks.push(exit);
                }
                return Some(blocks);
            }
            Outcome::Value => {
                *last = last.checked_add(1)?;
                let join = MirBlockId(*last);
                for (id, value) in [(yes, 1), (no, 0)] {
                    let mut exit = empty(id, "bool_value");
                    exit.terminator = MirTerminator::Jump(MirEdge {
                        target: join,
                        args: vec![MirEdgeArg {
                            value: MirValue::ConstU8(value),
                            width: MirWidth::Byte,
                        }],
                    });
                    blocks.push(exit);
                }
                head = empty(join, "bool_join");
                head.params.push(MirBlockParam {
                    dest: expr.root,
                    width: MirWidth::Byte,
                });
                joins.push((join, expr.root));
            }
        }
    }
    head.ops.extend_from_slice(&b.ops[cursor..]);
    head.terminator = b.terminator.clone();
    if let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        ..
    } = &mut head.terminator
    {
        if producer.block != b.id {
            return None;
        }
        producer.block = head.id;
        producer.op_index = producer.op_index.checked_sub(cursor)?;
        head.ops.get(producer.op_index)?;
    }
    blocks.push(head);
    Some(blocks)
}

/// Build right to left so the right entry is available to the left
/// subtree. Reversing the completed tests restores source order.
fn wire(
    tree: &Tree<'_>,
    yes: MirBlockId,
    no: MirBlockId,
    blocks: &mut Vec<MirBlock>,
    end: u32,
) -> MirBlockId {
    match tree {
        Tree::And(pair) => {
            let right = wire(&pair.1, yes, no, blocks, end);
            wire(&pair.0, right, no, blocks, end)
        }
        Tree::Or(pair) => {
            let right = wire(&pair.1, yes, no, blocks, end);
            wire(&pair.0, yes, right, blocks, end)
        }
        Tree::Test {
            load,
            op,
            left,
            right,
        } => {
            // The first test is spliced into the existing entry.
            let id = MirBlockId(end - 1 - blocks.len() as u32);
            let mut test = empty(id, "bool_test");
            if let Some(load) = load {
                test.ops.push((*load).clone());
            }
            test.terminator = materialize_byte_compare_branch(
                &mut test.ops,
                *op,
                (*left).clone(),
                (*right).clone(),
                yes,
                no,
            );
            blocks.push(test);
            id
        }
    }
}

#[cfg(test)]
#[path = "boolean_returns_tests.rs"]
mod tests;
