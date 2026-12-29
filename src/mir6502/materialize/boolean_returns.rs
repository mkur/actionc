//! Compile proven comparison trees to shared constant returns.

use super::{compare_branch::materialize_byte_compare_branch, stats::MirPeepholeStats};
use crate::mir6502::analysis::boolean_returns::{
    self, BooleanReturn, PrivateInputs, Rejection, Tree,
};
use crate::mir6502::analysis::{
    cfg::MirCfg,
    prehome::PreHomeAnalysisSnapshot,
    sites::{MirRoutineGeneration, MirSite},
};
use crate::mir6502::ir::*;
use crate::mir6502::rewrite::context::PreHomeRewriteContext;

/// One immutable analysis for all original return sites. The proof borrows
/// its source block, so it cannot survive a mutation of the routine.
pub(super) fn expand(r: &mut MirRoutine, inputs: &PrivateInputs, stats: &mut MirPeepholeStats) {
    if !r.blocks.iter().any(boolean_returns::return_candidate) {
        return;
    }
    let Ok(snapshot) = PreHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()) else {
        return;
    };
    let context = PreHomeRewriteContext::new(&snapshot);
    let mut last_id = r.blocks.iter().map(|b| b.id.0).max().unwrap_or_default();
    let mut candidate = None;
    let (mut sites, mut leaves) = (0, 0);
    for (index, block) in r.blocks.iter().enumerate() {
        if !boolean_returns::return_candidate(block) {
            continue;
        }
        stats.record(r.id, "boolean-return-candidate");
        let point = context.point(MirSite::Terminator { block: block.id });
        let proof = match boolean_returns::discover(r, &context, point, inputs) {
            Ok(proof) => proof,
            Err(reason) => {
                stats.record(
                    r.id,
                    match reason {
                        Rejection::Result => "boolean-return-blocked-result",
                        Rejection::Shape => "boolean-return-blocked-shape",
                        Rejection::Input => "boolean-return-blocked-input",
                        Rejection::Flow => "boolean-return-blocked-flow",
                        Rejection::Depth => "boolean-return-blocked-depth",
                    },
                );
                continue;
            }
        };
        let Some(mut blocks) = replacement(&proof, last_id) else {
            stats.record(r.id, "boolean-return-blocked-id");
            continue;
        };
        sites += 1;
        leaves += proof.expression.leaves;
        let selected = candidate.get_or_insert_with(|| r.clone());
        selected.blocks[index] = blocks.remove(0);
        last_id = blocks.last().unwrap().id.0;
        selected.blocks.extend(blocks);
    }
    let Some(candidate) = candidate else { return };
    if MirCfg::from_routine(&candidate).is_err() {
        stats.record_many(r.id, "boolean-return-blocked-cfg", sites);
        return;
    }
    *r = candidate;
    stats.record_many(r.id, "boolean-return-selected", sites);
    stats.record_many(r.id, "boolean-return-leaves", leaves);
}

fn replacement(proof: &BooleanReturn<'_>, last: u32) -> Option<Vec<MirBlock>> {
    // Reuse the original entry and reserve n-1 test IDs plus two exits.
    let yes = MirBlockId(last.checked_add(u32::try_from(proof.expression.leaves).ok()?)?);
    let no = MirBlockId(yes.0.checked_add(1)?);
    let mut blocks = Vec::with_capacity(proof.expression.leaves + 2);
    wire(&proof.expression.tree, yes, no, proof, &mut blocks, yes.0);
    blocks.reverse();
    for (id, value) in [(yes, 1), (no, 0)] {
        blocks.push(MirBlock {
            id,
            label: format!("bool_return_{}", id.0),
            params: vec![],
            ops: vec![MirOp::Store {
                dst: proof.destination.clone(),
                src: MirValue::ConstU8(value),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Return,
        });
    }
    Some(blocks)
}

/// Build right to left so the right entry is available to the left
/// subtree. Reversing the completed tests restores source order.
fn wire(
    tree: &Tree<'_>,
    yes: MirBlockId,
    no: MirBlockId,
    proof: &BooleanReturn<'_>,
    blocks: &mut Vec<MirBlock>,
    end: u32,
) -> MirBlockId {
    match tree {
        Tree::And(pair) => {
            let right = wire(&pair.1, yes, no, proof, blocks, end);
            wire(&pair.0, right, no, proof, blocks, end)
        }
        Tree::Or(pair) => {
            let right = wire(&pair.1, yes, no, proof, blocks, end);
            wire(&pair.0, yes, right, proof, blocks, end)
        }
        Tree::Test {
            load,
            op,
            left,
            right,
        } => {
            let (id, label, params, mut ops) = if blocks.len() + 1 == proof.expression.leaves {
                let b = proof.expression.block;
                (
                    b.id,
                    b.label.clone(),
                    b.params.clone(),
                    b.ops[..proof.expression.start].to_vec(),
                )
            } else {
                let id = MirBlockId(end - 1 - blocks.len() as u32);
                (id, format!("bool_test_{}", id.0), vec![], vec![])
            };
            if let Some(load) = load {
                ops.push((*load).clone());
            }
            let terminator = materialize_byte_compare_branch(
                &mut ops,
                *op,
                (*left).clone(),
                (*right).clone(),
                yes,
                no,
            );
            blocks.push(MirBlock {
                id,
                label,
                params,
                ops,
                terminator,
            });
            id
        }
    }
}

#[cfg(test)]
#[path = "boolean_returns_tests.rs"]
mod tests;
