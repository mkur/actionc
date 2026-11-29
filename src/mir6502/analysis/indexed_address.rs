use super::cfg::MirCfg;
use super::dominance::MirDominance;
use super::sites::MirSite;
use crate::callee6502::sys_cio::CioTransfer;
use crate::mir6502::ir::*;
use crate::mir6502::runtime_contracts::library::plot_source_home_transfer;
use std::collections::BTreeSet;

/// The store is the final operation on its path. This excludes a backedge
/// that could reach it again without executing the defining read.
pub(in crate::mir6502) fn terminal_store(
    routine: &MirRoutine,
    block: &MirBlock,
    index: usize,
) -> bool {
    index + 1 == block.ops.len()
        && match &block.terminator {
            MirTerminator::Return | MirTerminator::Exit => true,
            MirTerminator::Jump(edge) if edge.args.is_empty() => routine.blocks.iter().any(|b| {
                b.id == edge.target
                    && b.params.is_empty()
                    && b.ops.is_empty()
                    && matches!(b.terminator, MirTerminator::Return | MirTerminator::Exit)
            }),
            _ => false,
        }
}

/// Check the region after a dominating definition, including paths that
/// bypass the use. The caller independently checks the use's terminal tail.
pub(in crate::mir6502) fn preserves_between(
    routine: &MirRoutine,
    cfg: &MirCfg,
    from: (MirBlockId, usize),
    to: (MirBlockId, usize),
    mut preserves_op: impl FnMut(&MirOp) -> bool,
    mut preserves_edge: impl FnMut(&MirTerminator) -> bool,
) -> bool {
    let site = |(block, op_index)| MirSite::Op { block, op_index };
    if !MirDominance::from_cfg(cfg).site_dominates(site(from), site(to)) {
        return false;
    }
    let mut visited = BTreeSet::new();
    let mut pending = vec![(from.0, from.1 + 1)];
    while let Some((id, start)) = pending.pop() {
        if id == from.0 && start == 0 {
            return false;
        }
        if !visited.insert(id) {
            continue;
        }
        let block = &routine.blocks[cfg.block_index(id).expect("CFG block")];
        let end = if id == to.0 { to.1 } else { block.ops.len() };
        if !block.ops[start..end].iter().all(&mut preserves_op) {
            return false;
        }
        if id != to.0 {
            if !preserves_edge(&block.terminator) {
                return false;
            }
            pending.extend(cfg.successors(id).iter().map(|&id| (id, 0)));
        }
    }
    visited.contains(&to.0)
}

pub(in crate::mir6502) fn capture_paged_low(lo: MirFixedZpSlot) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(lo)),
        src: MirValue::Def(MirDef::Reg(MirReg::Y)),
        width: MirWidth::Byte,
    }
}

pub(in crate::mir6502) fn paged_read(op: &MirOp, consumer: MirAddressConsumer) -> bool {
    matches!(op, MirOp::LoadIndirect {
        consumer: actual,
        dst: MirDef::Reg(MirReg::A),
        offset: 0,
    } if *actual == consumer)
}

pub(in crate::mir6502) fn has_plain_edges(term: &MirTerminator) -> bool {
    match term {
        MirTerminator::Jump(edge) => edge.args.is_empty(),
        MirTerminator::Branch {
            then_edge,
            else_edge,
            ..
        } => then_edge.args.is_empty() && else_edge.args.is_empty(),
        _ => true,
    }
}

/// The reviewed Plot entry consumes staged registers. Restrict the region to
/// this form so argument emission cannot add memory accesses of its own.
pub(in crate::mir6502) fn staged_plot(program: &MirProgram, op: &MirOp) -> Option<CioTransfer> {
    let MirOp::Call { args, .. } = op else {
        return None;
    };
    if !args.iter().all(|arg| {
        matches!((&arg.home, &arg.value),
            (MirArgHome::Reg(home), MirValue::Def(MirDef::Reg(reg))) if home == reg)
    }) {
        return None;
    }
    plot_source_home_transfer(program, op)
}
