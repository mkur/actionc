//! Keep a captured byte in X between its entry load and its loop tests.
//! Entry scans select X before parameter forwarding. A later selection
//! handles direct loads and retires a shared colored spill only as a whole.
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

/// Assign X before parameter forwarding can use it for the high lane of
/// a pointer copy and before callers learn which registers the leaf saves.
/// The Action byte result has no X lane. Keep the indirect read in place.
pub(super) fn select_entry_scan(r: &mut MirRoutine, layout: &MaterializeLayout) -> bool {
    use crate::mir6502::analysis::{
        effects::classify_terminator, posthome::PostHomeAnalysisSnapshot,
        sites::MirRoutineGeneration,
    };
    use crate::mir6502::rewrite::context::PostHomeRewriteContext;

    let Some(entry) = r.blocks.first() else {
        return false;
    };
    let [
        ..,
        MirOp::LoadIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { .. }),
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ] = entry.ops.as_slice()
    else {
        return false;
    };
    let MirTerminator::Jump(edge) = &entry.terminator else {
        return false;
    };
    let id = *id;
    if r.abi != MirRoutineAbi::Action
        || r.direct_result_abi != Some(MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Byte))
        || r.effects.preserves.x
        || !edge.args.is_empty()
        || !super::cfg::early_loop_register_candidate(r)
        || !r.frame.spills.contains(&id)
        || r.frame
            .params
            .iter()
            .chain(&r.frame.locals)
            .any(|s| s.base == MirStorageBase::Spill(id))
    {
        return false;
    }
    let Ok(snapshot) = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()) else {
        return false;
    };
    let Some(test) = snapshot.cfg().block_index(edge.target) else {
        return false;
    };
    let context = PostHomeRewriteContext::new(&snapshot);
    let Some((counter, saved)) =
        super::compare_branch::reversible_spilled_limit(&r.blocks[test], &context, layout)
    else {
        return false;
    };
    if saved != id || !snapshot.cfg().predecessors(entry.id).is_empty() {
        return false;
    }

    // Only the entry store and the test may mention this private byte.
    // X must stay free even on a path that leaves the loop early.
    let mentions = |m: &MirMem| matches!(m, MirMem::Spill { id: other, .. } if *other == id);
    for (index, b) in r.blocks.iter().enumerate() {
        let end = classify_terminator(&b.terminator);
        if end.projected_spill_reads.contains(&id)
            || end.memory.address_references.iter().any(mentions)
            || end.machine.register_reads.x
        {
            return false;
        }
        for (i, op) in b.ops.iter().enumerate() {
            if (index == 0 && i + 1 == b.ops.len()) || (index == test && i == 1) {
                continue;
            }
            let e = classify_op(op);
            if e.memory.opaque
                || e.projected_spill_reads.contains(&id)
                || e.projected_spill_writes.contains(&id)
                || e.memory.address_references.iter().any(mentions)
                || (index != 0 && (e.reads_reg(MirReg::X) || e.may_clobber_reg_compat(MirReg::X)))
            {
                return false;
            }
        }
    }

    let comparison = MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Ge,
        left: MirValue::Def(MirDef::Reg(MirReg::X)),
        right: MirValue::PointerCell(counter.clone()),
        width: MirWidth::Byte,
        signed: false,
    };
    *r.blocks[0].ops.last_mut().unwrap() = MirOp::Move {
        dst: MirDef::Reg(MirReg::X),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let header = &mut r.blocks[test];
    header.ops = vec![comparison];
    let MirTerminator::Branch { cond, .. } = &mut header.terminator else {
        unreachable!()
    };
    *cond = MirCond::FlagTest(MirFlagTest::CSet);
    true
}
