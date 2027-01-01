//! Keep a captured byte in X between its entry load and its loop tests.
//! Work on colored spills so a shared cell is retired only as a whole.
use super::{MaterializeLayout, MirPeepholeStats, spills};
use crate::mir6502::{
    analysis::{
        cfg::MirCfg,
        effects::{MirHomeByte, classify_op, writes_ordinary_pointee},
        home_liveness::MirHomeLiveness,
        machine_liveness::MirMachineLiveness,
        sites::MirSite,
        storage_ownership::{StorageOwnership, StorageRole},
    },
    ir::*,
};

fn tested_spill(block: &MirBlock) -> Option<MirSpillId> {
    let [
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            width: MirWidth::Byte,
        },
        MirOp::Compare {
            dst: MirCondDest::Flags,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(_),
            width: MirWidth::Byte,
            signed: false,
            ..
        },
    ] = block.ops.as_slice()
    else {
        return None;
    };
    (matches!(block.terminator, MirTerminator::Branch { .. }) && plain_edge(&block.terminator))
        .then_some(*id)
}

fn preserves_x(op: &MirOp) -> bool {
    if spills::op_is_call_barrier(op)
        || matches!(
            op,
            MirOp::MachineBlock { .. }
                | MirOp::Barrier { .. }
                | MirOp::ReadVolatileByte { .. }
                | MirOp::WriteVolatileByte { .. }
        )
    {
        return false;
    }
    let effects = classify_op(op);
    !effects.may_clobber_reg_compat(MirReg::X)
        && !effects.reads_reg(MirReg::X)
        && !effects.memory.opaque
        && (!effects.memory.indirect_writes || writes_ordinary_pointee(op))
}

fn capture(
    block: &MirBlock,
    id: MirSpillId,
    r: &MirRoutine,
    cfg: &MirCfg,
    layout: &MaterializeLayout,
) -> bool {
    let MirTerminator::Jump(edge) = &block.terminator else {
        return false;
    };
    let [
        ..,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id: dst, offset: 0 }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ] = block.ops.as_slice()
    else {
        return false;
    };
    // The unconditional successor reloads A before any use. LDX sets the
    // same N/Z as LDA. The test can drop TXA only when A dies on both edges.
    *dst == id
        && edge.args.is_empty()
        && layout.mem_allows_pure_read_reordering(source)
        && cfg
            .block_index(edge.target)
            .is_some_and(|i| tested_spill(&r.blocks[i]) == Some(id))
}

fn plain_edge(end: &MirTerminator) -> bool {
    match end {
        MirTerminator::Jump(edge) => edge.args.is_empty(),
        MirTerminator::Branch {
            cond: MirCond::FlagTest(_) | MirCond::AnyFlagTest(_),
            then_edge,
            else_edge,
        } => then_edge.args.is_empty() && else_edge.args.is_empty(),
        _ => false,
    }
}

#[derive(Default)]
struct Plan {
    captures: Vec<usize>,
    tests: Vec<(usize, bool)>,
}

fn plan(
    r: &MirRoutine,
    id: MirSpillId,
    layout: &MaterializeLayout,
    cfg: &MirCfg,
    live: &MirHomeLiveness,
    machine: &MirMachineLiveness,
) -> Option<Plan> {
    let home = MirHomeByte::Spill { id, offset: 0 };
    if live.live_in(cfg.entry()?)?.contains(home) || !spills::spill_uses_zero_offset_only(r, id) {
        return None;
    }
    let mut result = Plan::default();
    let mut valid = true;
    // Check every definition and use of this physical cell. Between them,
    // check X on every path where the stored value is still needed, including
    // both arms of a diamond and loop backedges.
    live.visit_sites(|site, access, after| {
        let reads = access.reads.contains(&home);
        let writes = access.writes.contains(&home);
        if !valid || !(reads || writes || after.contains(home)) {
            return;
        }
        let index = cfg.block_index(site.block()).expect("site in checked CFG");
        let block = &r.blocks[index];
        let MirSite::Op { op_index, .. } = site else {
            valid = !reads && !writes && plain_edge(&block.terminator);
            return;
        };
        if writes {
            valid = !reads
                && op_index + 1 == block.ops.len()
                && capture(block, id, r, cfg, layout)
                && machine.register_dead_after(MirReg::X, site) == Ok(true);
            result.captures.push(index);
        } else if reads {
            valid = op_index == 0 && tested_spill(block) == Some(id);
            let end = MirSite::Terminator { block: block.id };
            let direct = machine.register_dead_after(MirReg::A, end) == Ok(true);
            result.tests.push((index, direct));
        } else {
            valid = preserves_x(&block.ops[op_index]);
        }
    });
    (valid && !result.captures.is_empty() && !result.tests.is_empty()).then_some(result)
}

pub(super) fn select(p: &mut MirProgram, layout: &MaterializeLayout, stats: &mut MirPeepholeStats) {
    let ownership = std::cell::LazyCell::new(|| StorageOwnership::new(p));
    let mut plans = Vec::new();
    for (index, r) in p.routines.iter().enumerate() {
        if r.frame.spills.is_empty()
            || r.frame.contains_source_asm
            || !r.blocks.iter().any(|b| tested_spill(b).is_some())
        {
            continue;
        }
        let Ok(cfg) = MirCfg::from_routine(r) else {
            continue;
        };
        let live = std::cell::LazyCell::new(|| MirHomeLiveness::analyze(r, &cfg));
        // Keep both registers observable at returns, including implicit results.
        let machine = std::cell::LazyCell::new(|| {
            MirMachineLiveness::analyze_with_return_registers(
                r,
                &cfg,
                MirRegisterSet {
                    a: true,
                    x: true,
                    ..Default::default()
                },
            )
        });
        // Choose one physical spill, so two overlapping limits cannot claim X.
        let mut seen = std::collections::BTreeSet::new();
        for id in r.blocks.iter().filter_map(tested_spill) {
            if seen.insert(id)
                && let Some(plan) = plan(r, id, layout, &cfg, &live, &machine)
                && ownership.role(r.id, &MirMem::Spill { id, offset: 0 }) == StorageRole::Temporary
            {
                plans.push((index, plan));
                break;
            }
        }
    }
    for (index, plan) in plans {
        let r = &mut p.routines[index];
        stats.record_many(r.id, "captured-limit-in-x", plan.captures.len());
        for pre in plan.captures {
            let ops = &mut r.blocks[pre].ops;
            ops.pop();
            let Some(MirOp::Load { dst, .. }) = ops.last_mut() else {
                unreachable!()
            };
            *dst = MirDef::Reg(MirReg::X);
        }
        for (header, direct) in plan.tests {
            let ops = &mut r.blocks[header].ops;
            let x = MirValue::Def(MirDef::Reg(MirReg::X));
            if direct {
                ops.remove(0);
                let MirOp::Compare { left, .. } = &mut ops[0] else {
                    unreachable!()
                };
                *left = x;
            } else {
                ops[0] = MirOp::Move {
                    dst: MirDef::Reg(MirReg::A),
                    src: x,
                    width: MirWidth::Byte,
                };
            }
        }
        spills::prune_unused_spills_traced(r, &stats.trace);
    }
}
