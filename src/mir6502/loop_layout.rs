//! Size-neutral loop layout at the selected origin.
#![allow(dead_code)] // Selection is connected once linked validation is in place.

use super::analysis::{cfg::MirCfg, dominance::MirDominance};
use super::ir::*;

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
    matches!(&block.terminator,MirTerminator::Jump(e) if e.target==to && e.args.is_empty())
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
