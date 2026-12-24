#[cfg(test)]
use super::store_consumers::try_fold_direct_inc_dec_update;
use super::*;
use crate::mir6502::analysis::effects::{MirFlagSet, classify_op};
use crate::mir6502::analysis::machine_liveness::MirMachineLiveness;
use crate::mir6502::analysis::machine_values::MirMachineValue;
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{MirRegisterSet, MirRoutine};
use crate::mir6502::rewrite::context::{
    MirExitStateChange, MirProof, MirProofBlocker, PostHomeRewriteContext,
};
use crate::mir6502::rewrite::plan::MirPostHomeRewritePlan;
use crate::mir6502::rewrite::posthome::structural_plan;

mod word_results;

#[cfg(test)]
fn fold_direct_inc_dec_updates(ops: Vec<MirOp>, terminator: &MirTerminator) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some(consumed) = try_fold_direct_inc_dec_update(&ops, index, terminator, &mut out) {
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_structural_prefix(ops: Vec<MirOp>, terminator: &MirTerminator) -> Vec<MirOp> {
    fold_direct_inc_dec_updates(ops, terminator)
}

#[cfg(test)]
pub(super) fn fold_structural_peepholes(
    mut ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    terminator: &MirTerminator,
    enable_direct_byte_word_update: bool,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    ops = forward_block_local_spill_accumulator(ops, terminator);
    ops = fold_structural_prefix(ops, terminator);
    ops = fold_staged_byte_word_updates(
        ops,
        routine_id,
        layout,
        enable_direct_byte_word_update,
        peephole_stats,
    );
    ops = fold_word_temp_producer_forwards(ops, routine_id, peephole_stats);
    ops = fold_staged_word_store_forwards(ops, routine_id, layout, terminator, peephole_stats);
    ops = fold_indirect_byte_const_stores(ops, routine_id, peephole_stats);
    ops = fold_indirect_y_const_stores(ops, routine_id, layout, peephole_stats);
    ops = fold_word_array_store_value_staging(ops, routine_id, layout, peephole_stats);
    ops = fold_indirect_byte_direct_stores(ops, routine_id, layout, peephole_stats);
    ops = fold_indirect_byte_const_compounds(ops, routine_id, peephole_stats);
    ops = fold_indirect_byte_direct_compounds(ops, routine_id, layout, peephole_stats);
    ops = fold_indirect_byte_compounds(ops, routine_id, peephole_stats);
    ops = fold_redundant_self_stores(ops, routine_id, layout, peephole_stats);
    ops = fold_adjacent_store_reloads(ops, routine_id, layout, terminator, peephole_stats);
    ops = fold_staged_binary_rhs(ops, routine_id, terminator, peephole_stats);
    ops = fold_staged_compare_rhs(ops, routine_id, terminator, peephole_stats);
    ops = fold_ssa_lite_byte_loads(ops, routine_id, layout, terminator, peephole_stats);
    ops = fold_dead_private_scratch_stores(ops, routine_id, terminator, peephole_stats);
    ops = fold_dead_reg_writes_before_overwrite(ops, routine_id, terminator, peephole_stats);
    ops = fold_dead_a_loads_before_flag_overwrite(ops, routine_id, terminator, peephole_stats);
    record_ssa_lite_block_facts(&ops, routine_id, layout, peephole_stats);
    ops
}

/// Legacy tail retained while Slice 8 migrates families in order. The staged
/// byte/word and word-forward families are intentionally absent: production
/// invokes their routine-level transactional discovery before this tail.
pub(super) fn fold_structural_before_cleanup_migrations(
    mut ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    ops = fold_redundant_self_stores(ops, routine_id, layout, peephole_stats);
    ops
}

pub(super) fn fold_structural_machine_tail(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    record_ssa_lite_block_facts(&ops, routine_id, layout, peephole_stats);
    ops
}

// Scope only the selector's local layout checks. The shared driver's analyses
// and later structural proof remain separate preservation obligations.
fn observed_layout_shape(
    layout: &MaterializeLayout,
    routine: RoutineId,
    block: MirBlockId,
    index: usize,
    family: &'static str,
    discover: impl FnOnce() -> Option<(usize, Vec<MirOp>)>,
) -> Option<(usize, Vec<MirOp>)> {
    let scope = layout.census_candidate(routine, family, block, index);
    let shape = discover();
    if let Some((consumed, _)) = &shape {
        scope.shape(index + consumed);
    }
    shape
}

pub(in crate::mir6502) fn discover_rhs_and_adjacent_reloads(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
    enable_direct_word_results: bool,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if adjacent_store_reload_shape_at(&block.ops, index, layout).is_some()
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + 2,
                    vec![block.ops[index].clone()],
                    zn_exit_change(),
                    "adjacent-store-reload",
                    0,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) = staged_binary_rhs_shape_at(&block.ops, index)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "staged-binary-rhs",
                    1,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) = staged_compare_rhs_shape_at(&block.ops, index)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "staged-compare-rhs",
                    2,
                )
            {
                plans.push(plan);
            }
            if let Some((_, replacement)) = observed_layout_shape(
                layout, routine.id, block.id, index, "direct-fixed-pointer-placement",
                || staged_word_to_fixed_pointer_pair_shape_at(&block.ops, index, routine.id, layout)
                    .map(|replacement| (8, replacement)),
            )
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + 8,
                    replacement,
                    MirExitStateChange::default(),
                    "direct-fixed-pointer-placement",
                    3,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                word_bitwise_rhs_placement_shape_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "word-bitwise-rhs-placement",
                    4,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                word_chain_entry_placement_shape_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "word-chain-entry-placement",
                    5,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                word_chain_exit_placement_shape_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "word-chain-exit-placement",
                    6,
                )
            {
                plans.push(plan);
            }
            // Operand placement can need the original private stores. Let it
            // win overlaps, then forward the result on the next iteration.
            if enable_direct_word_results
                && let Some(plan) = word_results::direct_result_at(
                    routine, context, layout, block, index,
                )
            {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_call_result_y_placements(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if let Some((consumed, replacement)) =
                call_result_to_y_arg_placement_shape_at(&block.ops, index)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    zn_exit_change(),
                    "call-result-to-y-placement",
                    0,
                )
            {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_txa_direct_store_folds(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
) -> Vec<MirPostHomeRewritePlan> {
    discover_register_direct_store_folds(routine, context, false)
}

pub(in crate::mir6502) fn discover_register_direct_store_folds(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    include_y: bool,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len().saturating_sub(1) {
            let (
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirValue::Def(MirDef::Reg(reg @ (MirReg::X | MirReg::Y))),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(dst),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ) = (&block.ops[index], &block.ops[index + 1])
            else {
                continue;
            };
            if *reg == MirReg::Y && !include_y {
                continue;
            }
            let replacement = vec![MirOp::Store {
                dst: MirAddr::Direct(dst.clone()),
                src: MirValue::Def(MirDef::Reg(*reg)),
                width: MirWidth::Byte,
            }];
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + 2,
                replacement,
                register_zn_exit_change(MirReg::A),
                if *reg == MirReg::X { "txa-direct-store-to-stx" } else { "tya-direct-store-to-sty" },
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_known_callee_word_result_placements(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
    preserve_exit_accumulator: bool,
) -> Vec<MirPostHomeRewritePlan> {
    const STAT: &str = "known-callee-word-result-placement";
    let result_hi = return_slot_mem(1);
    let return_liveness = preserve_exit_accumulator.then(|| {
        MirMachineLiveness::analyze_with_return_registers(
            routine,
            context.cfg(),
            MirRegisterSet {
                a: true,
                ..MirRegisterSet::default()
            },
        )
    });
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            let Some((consumed, replacement)) =
                known_callee_word_result_placement_shape_at(&block.ops, index, routine.id, layout)
            else {
                continue;
            };
            let point = context.point(MirSite::Op {
                block: block.id,
                op_index: index + 1,
            });
            match context.accumulator_value_at(point) {
                MirProof::Proven(MirMachineValue::DirectMem(mem)) if mem == result_hi => {}
                MirProof::Blocked(blocker) => {
                    context.record_blocker(STAT, block.id, index, &blocker);
                    continue;
                }
                MirProof::Proven(_) => continue,
            }
            if let Some(return_liveness) = &return_liveness {
                let site = MirSite::Op {
                    block: block.id,
                    op_index: index + consumed - 1,
                };
                let blocker = match return_liveness.register_dead_after(MirReg::A, site) {
                    Ok(true) => None,
                    Ok(false) => Some(MirProofBlocker::RegisterLive {
                        reg: MirReg::A,
                        point: site,
                    }),
                    Err(error) => Some(MirProofBlocker::MachineLiveness(error)),
                };
                if let Some(blocker) = blocker {
                    context.record_blocker(STAT, block.id, index, &blocker);
                    continue;
                }
            }
            let exit_state_change = MirExitStateChange {
                registers: MirRegisterSet {
                    a: true,
                    ..MirRegisterSet::default()
                },
                flags: MirFlagSet {
                    z: true,
                    n: true,
                    ..MirFlagSet::default()
                },
                ..MirExitStateChange::default()
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + consumed,
                replacement,
                exit_state_change,
                STAT,
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_known_callee_preserved_index_param_carriers(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    known_callees: &MirKnownCalleeSummaries,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    const STAT: &str = "known-callee-preserved-index-param-carrier";
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            for (priority, carrier) in [MirReg::Y, MirReg::X].into_iter().enumerate() {
                let Some(replacement) = known_callee_preserved_index_param_carrier_shape_at(
                    &block.ops,
                    index,
                    routine.id,
                    carrier,
                    known_callees,
                    layout,
                ) else {
                    continue;
                };
                let end = context.point(MirSite::Op {
                    block: block.id,
                    op_index: index + 2,
                });
                if !context.register_dead_after(carrier, end).is_proven() {
                    continue;
                }
                let mut registers = MirRegisterSet::default();
                match carrier {
                    MirReg::X => registers.x = true,
                    MirReg::Y => registers.y = true,
                    MirReg::A => unreachable!("index carrier"),
                }
                let exit_state_change = MirExitStateChange {
                    registers,
                    ..MirExitStateChange::default()
                };
                if let Some(mut plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + 3,
                    replacement,
                    exit_state_change,
                    STAT,
                    u16::try_from(priority).unwrap_or(u16::MAX),
                ) {
                    plan.observations.push((
                        match carrier {
                            MirReg::X => "known-callee-preserved-x-param-carrier",
                            MirReg::Y => "known-callee-preserved-y-param-carrier",
                            MirReg::A => unreachable!("index carrier"),
                        },
                        1,
                    ));
                    plans.push(plan);
                }
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_dead_private_scratch_stores(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
) -> Vec<MirPostHomeRewritePlan> {
    discover_dead_scratch_stores_matching(routine, context, |op| {
        store_direct_private_scratch_byte(op).is_some()
    })
}

pub(in crate::mir6502) fn discover_dead_scratch_stores_matching(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    eligible: impl Fn(&MirOp) -> bool,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if eligible(&block.ops[index])
                && let Some(mut plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + 1,
                    Vec::new(),
                    MirExitStateChange::default(),
                    "dead-private-scratch-store",
                    0,
                )
            {
                plan.observations.push(("ssa-lite-dead-scratch-stores", 1));
                plans.push(plan);
            }
        }
    }
    plans
}

fn zn_exit_change() -> MirExitStateChange {
    MirExitStateChange {
        flags: MirFlagSet {
            z: true,
            n: true,
            ..MirFlagSet::default()
        },
        ..MirExitStateChange::default()
    }
}

pub(in crate::mir6502) fn discover_indirect_constant_stores(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if let Some((consumed, replacement)) = indirect_byte_const_store_at(&block.ops, index)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "indirect-byte-const-store",
                    0,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                indirect_y_const_store_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "indirect-y-const-store",
                    1,
                )
            {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_indirect_stores_and_compounds(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            let candidates = [
                indirect_call_field_staging_at(&block.ops, index, routine.id, layout)
                    .map(|candidate| (candidate, "indirect-call-field-staging", 0)),
                observed_layout_shape(layout, routine.id, block.id, index, "direct-word-to-indirect-copy",
                    || direct_word_to_indirect_copy_at(&block.ops, index, routine.id, layout))
                    .map(|candidate| (candidate, "direct-word-to-indirect-copy", 1)),
                indirect_byte_direct_transform_store_at(&block.ops, index, routine.id, layout)
                    .map(|candidate| (candidate, "indirect-byte-direct-transform-store", 2)),
                indirect_byte_direct_store_at(&block.ops, index, routine.id, layout)
                    .map(|candidate| (candidate, "indirect-byte-direct-store", 3)),
                indirect_byte_const_compound_at(&block.ops, index)
                    .map(|candidate| (candidate, "indirect-byte-const-compound", 4)),
                indirect_byte_direct_compound_at(&block.ops, index, routine.id, layout)
                    .map(|candidate| (candidate, "indirect-byte-direct-compound", 5)),
                indirect_byte_compound_at(&block.ops, index)
                    .map(|candidate| (candidate, "indirect-byte-compound", 6)),
            ];
            for ((consumed, replacement), stat, priority) in candidates.into_iter().flatten() {
                if let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    if stat == "direct-word-to-indirect-copy" {
                        direct_word_to_indirect_exit_change()
                    } else if stat == "indirect-call-field-staging" {
                        indirect_call_field_exit_change()
                    } else {
                        MirExitStateChange::default()
                    },
                    stat,
                    priority,
                ) && (!matches!(
                    stat,
                    "direct-word-to-indirect-copy" | "indirect-call-field-staging"
                ) || plan.estimated_byte_saving > 0)
                {
                    plans.push(plan);
                }
            }
        }
    }
    plans
}

fn indirect_call_field_exit_change() -> MirExitStateChange {
    MirExitStateChange {
        registers: MirRegisterSet {
            a: true,
            ..MirRegisterSet::default()
        },
        flags: MirFlagSet {
            z: true,
            n: true,
            ..MirFlagSet::default()
        },
        ..MirExitStateChange::default()
    }
}

fn indirect_call_field_staging_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    const BYTE_COUNT: usize = 4;

    let mut source = None;
    let mut source_offset = None;
    let mut staged = Vec::with_capacity(BYTE_COUNT);
    for lane in 0..BYTE_COUNT {
        let MirOp::LoadIndirect {
            consumer,
            dst: MirDef::Reg(MirReg::A),
            offset,
        } = ops.get(index + lane * 2)?
        else {
            return None;
        };
        if consumer.preserves_index_in_y()
            || !matches!(consumer.pointer_pair(), MirPointerPair::Fixed { .. })
        {
            return None;
        }
        let first_offset = *source_offset.get_or_insert(*offset);
        if *offset != first_offset.checked_add(lane as u16)? {
            return None;
        }
        if let Some(existing) = source {
            if existing != *consumer {
                return None;
            }
        } else {
            source = Some(*consumer);
        }
        let home = store_a_direct_byte(ops.get(index + lane * 2 + 1)?)?;
        if !mem_is_private_scratch(&home) || staged.contains(&home) {
            return None;
        }
        staged.push(home);
    }

    let copy_start = (index + BYTE_COUNT * 2..=index + BYTE_COUNT * 2 + 4).find(|candidate| {
        ops.get(*candidate).and_then(load_a_direct_byte) == staged.first().cloned()
    })?;
    let mut destinations = Vec::<MirFixedZpSlot>::with_capacity(BYTE_COUNT);
    for lane in 0..BYTE_COUNT {
        if load_a_direct_byte(ops.get(copy_start + lane * 2)?)? != staged[lane] {
            return None;
        }
        let MirMem::FixedZeroPage(destination) =
            store_a_direct_byte(ops.get(copy_start + lane * 2 + 1)?)?
        else {
            return None;
        };
        if let Some(first) = destinations.first() {
            if destination.0 != first.0.checked_add(lane as u8)? {
                return None;
            }
        }
        destinations.push(destination);
    }

    let interstitial = &ops[index + BYTE_COUNT * 2..copy_start];
    if interstitial.len() % 2 != 0 {
        return None;
    }
    for pair in interstitial.chunks_exact(2) {
        let stored = store_a_direct_byte(&pair[1])?;
        if !matches!(stored, MirMem::FixedZeroPage(_)) {
            return None;
        }
        if let Some(loaded) = load_a_direct_byte(&pair[0]) {
            if !ordinary_direct_word_copy_mem(&loaded)
                || destinations.iter().any(|destination| {
                    mems_may_resolve_same_byte(
                        &loaded,
                        &MirMem::FixedZeroPage(*destination),
                        routine_id,
                        layout,
                    )
                })
            {
                return None;
            }
        } else if !matches!(
            &pair[0],
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte,
                ..
            } | MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(_) | MirValue::ConstU16(_),
                width: MirWidth::Byte,
            }
        ) {
            return None;
        }
    }

    let consumed = copy_start + BYTE_COUNT * 2 - index;
    let call = ops
        .get(index + consumed..index + consumed + 5)
        .and_then(|tail| {
            tail.iter()
                .enumerate()
                .find(|(_, op)| matches!(op, MirOp::Call { .. }))
                .map(|(offset, op)| (offset, op))
        })?;
    if !ops[index + consumed..index + consumed + call.0]
        .iter()
        .all(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(_),
                    ..
                } | MirOp::LoadImm {
                    dst: MirDef::Reg(_),
                    ..
                } | MirOp::Move {
                    dst: MirDef::Reg(_),
                    ..
                }
            )
        })
    {
        return None;
    }
    let MirOp::Call { args, .. } = call.1 else {
        unreachable!("call selected above")
    };
    if !destinations.iter().all(|destination| {
        args.iter().any(|arg| {
            arg.width == MirWidth::Byte && arg.home == MirArgHome::FixedZeroPage(*destination)
        })
    }) {
        return None;
    }

    let mut replacement = vec![MirOp::CopyIndirectBytesToFixedZp {
        source: source?,
        source_offset: source_offset?,
        destinations,
    }];
    replacement.extend(interstitial.iter().cloned());
    Some((consumed, replacement))
}

fn direct_word_to_indirect_exit_change() -> MirExitStateChange {
    MirExitStateChange {
        registers: MirRegisterSet {
            a: true,
            x: true,
            y: true,
            ..MirRegisterSet::default()
        },
        flags: MirFlagSet::all(),
        ..MirExitStateChange::default()
    }
}

fn direct_word_to_indirect_copy_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let source = load_a_direct_byte(ops.get(index)?)?;
    let staged_lo = store_a_direct_byte(ops.get(index + 1)?)?;
    let source_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    let staged_hi = store_a_direct_byte(ops.get(index + 3)?)?;
    if source_hi != offset_mem(&source, 1)
        || !ordinary_direct_word_copy_mem(&source)
        || !mem_is_private_scratch(&staged_lo)
        || !mem_is_private_scratch(&staged_hi)
        || staged_lo == staged_hi
    {
        return None;
    }

    let copy_start = (index + 6..=index + 9).find(|candidate| {
        ops.get(*candidate).and_then(load_a_direct_byte) == Some(staged_lo.clone())
    })?;
    if load_a_direct_byte(ops.get(copy_start + 2)?)? != staged_hi {
        return None;
    }
    let (destination, destination_offset) = store_indirect_a_byte(ops.get(copy_start + 1)?)?;
    let (high_destination, high_offset) = store_indirect_a_byte(ops.get(copy_start + 3)?)?;
    let pointer_pair_lo = match destination.pointer_pair() {
        MirPointerPair::Fixed { lo } => lo,
        MirPointerPair::Virtual(_) => return None,
    };
    if destination != high_destination
        || destination.preserves_index_in_y()
        || destination_offset > u16::from(u8::MAX - 1)
        || high_offset != destination_offset + 1
    {
        return None;
    }

    let pointer_pair_hi = MirFixedZpSlot(pointer_pair_lo.0.checked_add(1)?);
    let mut pair_writes = [0u8; 2];
    for op in &ops[index + 4..copy_start] {
        match op {
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            } if ordinary_direct_word_copy_mem(mem) => {}
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                src: MirValue::Def(MirDef::Reg(MirReg::A | MirReg::X)),
                width: MirWidth::Byte,
            } if *slot == pointer_pair_lo => pair_writes[0] += 1,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                src: MirValue::Def(MirDef::Reg(MirReg::A | MirReg::X)),
                width: MirWidth::Byte,
            } if *slot == pointer_pair_hi => pair_writes[1] += 1,
            _ => return None,
        }
    }
    if pair_writes != [1, 1] {
        return None;
    }

    let source_pair = [source.clone(), source_hi];
    let private_pair = [
        MirMem::FixedZeroPage(pointer_pair_lo),
        MirMem::FixedZeroPage(pointer_pair_hi),
    ];
    if source_pair.iter().any(|mem| {
        private_pair
            .iter()
            .any(|private| mems_may_resolve_same_byte(mem, private, routine_id, layout))
    }) {
        return None;
    }

    let mut replacement = ops[index + 4..copy_start].to_vec();
    replacement.push(MirOp::CopyDirectWordToIndirect {
        source,
        destination,
        destination_offset,
    });
    Some((copy_start + 4 - index, replacement))
}

fn ordinary_direct_word_copy_mem(mem: &MirMem) -> bool {
    matches!(
        mem,
        MirMem::Global { .. } | MirMem::Local { .. } | MirMem::Param { .. } | MirMem::Spill { .. }
    )
}

pub(in crate::mir6502) fn discover_word_array_value_staging(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if let Some((consumed, replacement)) = observed_layout_shape(
                layout, routine.id, block.id, index, "word-array-store-value-staging",
                || word_array_store_value_staging_at(&block.ops, index, routine.id, layout),
            )
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "word-array-store-value-staging",
                    0,
                )
            {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_word_rsh8_high_projections(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            let Some(replacement) =
                word_rsh8_high_projection_at(&block.ops, index, routine.id, layout)
            else {
                continue;
            };
            let exit_state_change = MirExitStateChange {
                registers: MirRegisterSet {
                    a: true,
                    x: true,
                    y: true,
                    flags: true,
                    ..MirRegisterSet::default()
                },
                flags: MirFlagSet::all(),
                homes: BTreeSet::new(),
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + 6,
                replacement,
                exit_state_change,
                "word-rsh8-high-projection",
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

fn word_rsh8_high_projection_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<Vec<MirOp>> {
    if load_a_const_u8(ops.get(index)?)? != 8 || fixed_store_a_byte(ops.get(index + 1)?)? != 0x84 {
        return None;
    }
    let source_lo = load_a_direct_byte(ops.get(index + 2)?)?;
    let source_hi = load_reg_direct_byte(ops.get(index + 3)?, MirReg::X)?;
    if source_hi != offset_mem(&source_lo, 1)
        || !layout.mem_allows_pure_read_reordering(&source_hi)
        || mem_may_overlap_fixed_range(routine_id, layout, &source_hi, 0x84, 2)
        || !matches!(
            ops.get(index + 4)?,
            MirOp::RuntimeHelper {
                helper: MirRuntimeHelper::Rsh,
                ..
            }
        )
    {
        return None;
    }
    let result_store = ops.get(index + 5)?;
    store_a_direct_byte(result_store)?;

    Some(vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 8,
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 0,
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x85))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_hi),
            width: MirWidth::Byte,
        },
        result_store.clone(),
    ])
}

fn load_a_const_u8(op: &MirOp) -> Option<u8> {
    match op {
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::ConstU8(value),
            width: MirWidth::Byte,
        } => Some(*value),
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value,
            width: MirWidth::Byte,
        } => u8::try_from(*value).ok(),
        _ => None,
    }
}

fn mem_may_overlap_fixed_range(
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    mem: &MirMem,
    start: u8,
    size: u16,
) -> bool {
    match mem {
        MirMem::ZeroPage(_) => true,
        MirMem::FixedZeroPage(slot) => {
            super::memory::ranges_overlap(u16::from(slot.0), 1, u16::from(start), size)
        }
        _ => layout.mem_address(routine_id, mem).is_some_and(|address| {
            let overlaps = super::memory::ranges_overlap(address, 1, u16::from(start), size);
            layout.observe_predicate(
                routine_id,
                crate::mir6502::trace::layout::Predicate::DisjointRanges,
                !overlaps,
                &[
                    (mem, Some(address), 1),
                    (
                        &MirMem::Absolute(u16::from(start)),
                        Some(u16::from(start)),
                        size,
                    ),
                ],
            );
            overlaps
        }),
    }
}

pub(in crate::mir6502) fn discover_staged_word_forwards(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
    enable_direct_byte_word_update: bool,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if let Some((consumed, replacement)) = staged_byte_word_update_at(
                &block.ops,
                index,
                routine.id,
                layout,
                enable_direct_byte_word_update,
            ) && let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + consumed,
                replacement,
                clobbered_accumulator_exit(),
                "staged-byte-word-update",
                0,
            ) {
                plans.push(plan);
            }
            if let Some((consumed, replacement, stat)) =
                next_style_word_store_forward_at(&block.ops, index)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    clobbered_accumulator_exit(),
                    stat,
                    1,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement, stat)) =
                key_style_updated_pointer_deref_forward_at(&block.ops, index)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    stat,
                    2,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                staged_word_inc_dec_update_shape_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    clobbered_accumulator_exit(),
                    "staged-word-inc-dec-update",
                    3,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                committed_word_store_forward_shape_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "committed-word-store-forward",
                    4,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                staged_word_store_forward_shape_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    MirExitStateChange::default(),
                    "staged-word-store-forward",
                    5,
                )
            {
                plans.push(plan);
            }
            if let Some((consumed, replacement)) =
                staged_byte_destination_forward_shape_at(&block.ops, index, routine.id, layout)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + consumed,
                    replacement,
                    clobbered_accumulator_exit(),
                    "staged-byte-destination-forward",
                    6,
                )
            {
                plans.push(plan);
            }
        }
    }
    plans
}

fn clobbered_accumulator_exit() -> MirExitStateChange {
    MirExitStateChange {
        registers: MirRegisterSet {
            a: true,
            ..MirRegisterSet::default()
        },
        flags: MirFlagSet::all(),
        ..MirExitStateChange::default()
    }
}

fn staged_byte_destination_forward_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    const MAX_DISTANCE: usize = 6;

    let scratch = store_a_direct_byte(ops.get(index)?)?;
    if !mem_is_private_scratch(&scratch) {
        return None;
    }
    let limit = ops.len().min(index.saturating_add(MAX_DISTANCE + 1));
    for load_index in index + 1..limit {
        if load_a_direct_byte(ops.get(load_index)?) == Some(scratch.clone()) {
            let target = store_a_direct_byte(ops.get(load_index + 1)?)?;
            if !matches!(target, MirMem::FixedZeroPage(_)) || target == scratch {
                return None;
            }
            if matches!(
                target,
                MirMem::FixedZeroPage(slot)
                    if (DEST_POINTER_SCRATCH_LO..=POINTER_INDEX_SCRATCH_HI).contains(&slot.0)
            ) {
                return None;
            }
            for op in &ops[index + 1..load_index] {
                if op_reads_mem(op, &scratch)
                    || op_may_write_mem(op, &scratch)
                    || op_reads_mem_or_resolved_alias(op, &target, routine_id, layout)
                    || op_may_write_mem_or_resolved_alias(op, &target, routine_id, layout)
                    || op_may_have_unknown_memory_effects(op)
                {
                    return None;
                }
            }
            let mut replacement = Vec::with_capacity(load_index.saturating_sub(index));
            replacement.push(MirOp::Store {
                dst: MirAddr::Direct(target),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            });
            replacement.extend_from_slice(&ops[index + 1..load_index]);
            return Some((load_index + 2 - index, replacement));
        }
        let op = &ops[load_index];
        if op_reads_mem(op, &scratch)
            || op_may_write_mem(op, &scratch)
            || op_may_have_unknown_memory_effects(op)
        {
            return None;
        }
    }
    None
}

#[cfg(test)]
fn fold_staged_byte_word_updates(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    enable_direct_byte_word_update: bool,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) = staged_byte_word_update_at(
            &ops,
            index,
            routine_id,
            layout,
            enable_direct_byte_word_update,
        ) {
            peephole_stats.record(routine_id, "staged-byte-word-update");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_staged_word_store_forwards(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    terminator: &MirTerminator,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) =
            staged_word_store_forward_at(&ops, index, routine_id, layout, terminator)
        {
            peephole_stats.record(routine_id, "staged-word-store-forward");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_word_temp_producer_forwards(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement, stat)) = word_temp_producer_forward_at(&ops, index)
        {
            peephole_stats.record(routine_id, stat);
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_indirect_byte_compounds(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) = indirect_byte_compound_at(&ops, index) {
            peephole_stats.record(routine_id, "indirect-byte-compound");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_indirect_byte_direct_compounds(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) =
            indirect_byte_direct_compound_at(&ops, index, routine_id, layout)
        {
            peephole_stats.record(routine_id, "indirect-byte-direct-compound");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_indirect_byte_const_compounds(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) = indirect_byte_const_compound_at(&ops, index) {
            peephole_stats.record(routine_id, "indirect-byte-const-compound");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_indirect_byte_const_stores(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) = indirect_byte_const_store_at(&ops, index) {
            peephole_stats.record(routine_id, "indirect-byte-const-store");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_indirect_y_const_stores(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) =
            indirect_y_const_store_at(&ops, index, routine_id, layout)
        {
            peephole_stats.record(routine_id, "indirect-y-const-store");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_word_array_store_value_staging(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) =
            word_array_store_value_staging_at(&ops, index, routine_id, layout)
        {
            peephole_stats.record(routine_id, "word-array-store-value-staging");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_indirect_byte_direct_stores(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) =
            indirect_byte_direct_store_at(&ops, index, routine_id, layout)
        {
            peephole_stats.record(routine_id, "indirect-byte-direct-store");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

fn fold_redundant_self_stores(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if redundant_self_store_at(&ops, index, layout).is_some() {
            peephole_stats.record(routine_id, "redundant-self-store");
            out.push(ops[index].clone());
            index += 2;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_adjacent_store_reloads(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    terminator: &MirTerminator,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if adjacent_store_reload_at(&ops, index, layout, terminator).is_some() {
            peephole_stats.record(routine_id, "adjacent-store-reload");
            out.push(ops[index].clone());
            index += 2;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_staged_compare_rhs(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    terminator: &MirTerminator,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) = staged_compare_rhs_at(&ops, index, terminator) {
            peephole_stats.record(routine_id, "staged-compare-rhs");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_staged_binary_rhs(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    terminator: &MirTerminator,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if let Some((consumed, mut replacement)) = staged_binary_rhs_at(&ops, index, terminator) {
            peephole_stats.record(routine_id, "staged-binary-rhs");
            out.append(&mut replacement);
            index += consumed;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_dead_private_scratch_stores(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    terminator: &MirTerminator,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if dead_private_scratch_store_at(&ops, index, terminator).is_some() {
            peephole_stats.record(routine_id, "dead-private-scratch-store");
            peephole_stats.record(routine_id, "ssa-lite-dead-scratch-stores");
            index += 1;
        } else {
            if let Some(stat) = private_scratch_store_retention_stat(&ops, index, terminator) {
                peephole_stats.record(routine_id, stat);
            }
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn fold_dead_a_loads_before_flag_overwrite(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    terminator: &MirTerminator,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::with_capacity(ops.len());
    let mut index = 0;
    while index < ops.len() {
        if dead_a_load_before_flag_overwrite_at(&ops, index, terminator).is_some() {
            peephole_stats.record(routine_id, "ssa-lite-dead-a-loads-removed");
            index += 1;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) fn fold_dead_reg_writes_before_overwrite(
    ops: Vec<MirOp>,
    routine_id: RoutineId,
    terminator: &MirTerminator,
    peephole_stats: &mut MirPeepholeStats,
) -> Vec<MirOp> {
    let mut out = Vec::with_capacity(ops.len());
    let mut index = 0;
    while index < ops.len() {
        if dead_reg_write_before_overwrite_at(&ops, index, terminator).is_some() {
            peephole_stats.record(routine_id, "ssa-lite-dead-reg-writes");
            index += 1;
        } else {
            out.push(ops[index].clone());
            index += 1;
        }
    }
    out
}

#[cfg(test)]
fn word_temp_producer_forward_at(
    ops: &[MirOp],
    index: usize,
) -> Option<(usize, Vec<MirOp>, &'static str)> {
    next_style_word_store_forward_at(ops, index)
        .or_else(|| key_style_updated_pointer_deref_forward_at(ops, index))
}

fn key_style_updated_pointer_deref_forward_at(
    ops: &[MirOp],
    index: usize,
) -> Option<(usize, Vec<MirOp>, &'static str)> {
    let target_hi = store_x_direct_byte(ops.get(index)?)?;
    let target_lo = store_a_direct_byte(ops.get(index + 1)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 2)?)?
        != MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))
    {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 3)?)? != target_hi {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 4)?)?
        != MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))
    {
        return None;
    }
    let (first_consumer, first_offset) = load_indirect_a_byte(ops.get(index + 5)?)?;
    if first_consumer != fixed_pointer_consumer(POINTER_SCRATCH_LO) {
        return None;
    }
    let (byte_op, byte_const) = binary_a_const_update_ignore_carry(ops.get(index + 6)?)?;
    if byte_op != MirBinaryOp::Add {
        return None;
    }
    let value_slot = store_a_direct_byte(ops.get(index + 7)?)?;
    if !mem_is_private_scratch(&value_slot) {
        return None;
    }
    match ops.get(index + 8)? {
        MirOp::AddByteToWordMem { mem, value, low: crate::mir6502::MirWordLowInput::Memory }
            if mem == &target_lo && value == &MirValue::PointerCell(value_slot.clone()) => {}
        _ => return None,
    }
    if load_a_direct_byte(ops.get(index + 9)?)? != target_lo {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 10)?)?
        != MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))
    {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 11)?)? != target_hi {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 12)?)?
        != MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))
    {
        return None;
    }
    let (second_consumer, second_offset) = load_indirect_a_byte(ops.get(index + 13)?)?;
    if second_consumer != fixed_pointer_consumer(POINTER_SCRATCH_LO)
        || second_offset != first_offset
    {
        return None;
    }
    let final_dst = store_a_direct_byte(ops.get(index + 14)?)?;

    Some((
        15,
        vec![
            ops[index].clone(),
            ops[index + 1].clone(),
            ops[index + 2].clone(),
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
            MirOp::LoadIndirect {
                consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                dst: MirDef::Reg(MirReg::A),
                offset: first_offset,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(byte_const),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(value_slot.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(value_slot),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(target_lo),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(target_hi),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::LoadIndirect {
                consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                dst: MirDef::Reg(MirReg::A),
                offset: second_offset,
            },
            MirOp::Store {
                dst: MirAddr::Direct(final_dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
        "updated-pointer-deref-forward",
    ))
}

fn next_style_word_store_forward_at(
    ops: &[MirOp],
    index: usize,
) -> Option<(usize, Vec<MirOp>, &'static str)> {
    let param_hi = store_x_direct_byte(ops.get(index)?)?;
    let param_lo = store_a_direct_byte(ops.get(index + 1)?)?;
    if param_hi != offset_mem(&param_lo, 1) {
        return None;
    }
    let staged_lo = store_a_direct_byte(ops.get(index + 2)?)?;
    if !mem_is_private_scratch(&staged_lo) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 3)?)? != param_hi {
        return None;
    }
    let staged_hi = store_a_direct_byte(ops.get(index + 4)?)?;
    if !mem_is_private_scratch(&staged_hi) || staged_hi == staged_lo {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 5)?)? != param_lo {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 6)?)?
        != MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))
    {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 7)?)? != param_hi {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 8)?)?
        != MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))
    {
        return None;
    }
    let (consumer, offset) = load_indirect_a_byte(ops.get(index + 9)?)?;
    if consumer != fixed_pointer_consumer(POINTER_SCRATCH_LO) {
        return None;
    }
    let value_slot = store_a_direct_byte(ops.get(index + 10)?)?;
    if !mem_is_private_scratch(&value_slot) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 11)?)? != staged_lo {
        return None;
    }
    if binary_a_byte_update(ops.get(index + 12)?, &value_slot)? != MirBinaryOp::Add {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 13)?)? != staged_lo {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 14)?)? != staged_hi {
        return None;
    }
    if !binary_a_carry_zero_update(ops.get(index + 15)?, MirBinaryOp::Add) {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 16)?)? != staged_hi {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 17)?)? != staged_lo {
        return None;
    }
    let (const_op, const_value) = binary_a_const_update(ops.get(index + 18)?)?;
    if const_op != MirBinaryOp::Add {
        return None;
    }
    let target_lo = store_a_direct_byte(ops.get(index + 19)?)?;
    if load_a_direct_byte(ops.get(index + 20)?)? != staged_hi {
        return None;
    }
    if !binary_a_carry_zero_update(ops.get(index + 21)?, MirBinaryOp::Add) {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 22)?)? != offset_mem(&target_lo, 1) {
        return None;
    }

    Some((
        23,
        vec![
            ops[index].clone(),
            ops[index + 1].clone(),
            MirOp::Store {
                dst: MirAddr::Direct(target_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(offset_mem(&target_lo, 1)),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
            MirOp::LoadIndirect {
                consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                dst: MirDef::Reg(MirReg::A),
                offset,
            },
            MirOp::Store {
                dst: MirAddr::Direct(value_slot.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Memory,
                mem: target_lo.clone(),
                value: MirValue::PointerCell(value_slot),
            },
            MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Memory,
                mem: target_lo,
                value: MirValue::ConstU8(const_value),
            },
        ],
        "binary-word-store-producer-forward",
    ))
}

#[cfg(test)]
fn staged_word_store_forward_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    terminator: &MirTerminator,
) -> Option<(usize, Vec<MirOp>)> {
    let replacement = staged_word_store_forward_shape_at(ops, index, routine_id, layout)?;
    let (consumed, _) = &replacement;
    let staged_lo = store_a_direct_byte(ops.get(index + 2)?)?;
    let staged_hi = store_a_direct_byte(ops.get(index + 5)?)?;
    let after_forward = index + *consumed;
    if !private_scratch_store_removal_is_safe_after(ops, after_forward, terminator, &staged_lo)
        || !private_scratch_store_removal_is_safe_after(ops, after_forward, terminator, &staged_hi)
    {
        return None;
    }
    Some(replacement)
}

fn staged_word_store_forward_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    load_a_direct_byte(ops.get(index)?)?;
    let (op, _value) = binary_a_const_update(ops.get(index + 1)?)?;
    let staged_lo = store_a_direct_byte(ops.get(index + 2)?)?;
    let source_hi = load_a_direct_byte(ops.get(index + 3)?)?;
    if !binary_a_carry_zero_update(ops.get(index + 4)?, op) {
        return None;
    }
    let staged_hi = store_a_direct_byte(ops.get(index + 5)?)?;
    if staged_hi == staged_lo {
        return None;
    }
    if !mem_is_private_scratch(&staged_lo) || !mem_is_private_scratch(&staged_hi) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 6)?)? != staged_lo {
        return None;
    }
    let target_lo = store_a_direct_byte(ops.get(index + 7)?)?;
    if load_a_direct_byte(ops.get(index + 8)?)? != staged_hi {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 9)?)? != offset_mem(&target_lo, 1) {
        return None;
    }
    // The replacement commits the low lane before loading the high lane.
    // Reading and rewriting the corresponding lanes in place is safe, but a
    // high source that aliases the low destination would observe the new low
    // byte instead of the original high byte.
    if mems_may_resolve_same_byte(&source_hi, &target_lo, routine_id, layout) {
        return None;
    }
    Some((
        10,
        vec![
            ops[index].clone(),
            ops[index + 1].clone(),
            MirOp::Store {
                dst: MirAddr::Direct(target_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            ops[index + 3].clone(),
            ops[index + 4].clone(),
            MirOp::Store {
                dst: MirAddr::Direct(offset_mem(&target_lo, 1)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
    ))
}

fn committed_word_store_forward_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    const MAX_DISTANCE_AFTER_COMMIT: usize = 12;

    let (_, base_replacement) = staged_word_store_forward_shape_at(ops, index, routine_id, layout)?;
    let source_lo = load_a_direct_byte(ops.get(index)?)?;
    let source_hi = load_a_direct_byte(ops.get(index + 3)?)?;
    let (arithmetic_op, arithmetic_value) = binary_a_const_update(ops.get(index + 1)?)?;
    let staged_lo = store_a_direct_byte(ops.get(index + 2)?)?;
    let staged_hi = store_a_direct_byte(ops.get(index + 5)?)?;
    let target_lo = store_a_direct_byte(ops.get(index + 7)?)?;
    let target_hi = offset_mem(&target_lo, 1);
    if !matches!(
        target_lo,
        MirMem::Static { .. } | MirMem::Global { .. } | MirMem::Local { .. } | MirMem::Param { .. }
    ) {
        return None;
    }
    let copy_limit = ops
        .len()
        .saturating_sub(3)
        .min(index + 10 + MAX_DISTANCE_AFTER_COMMIT);
    let mut copy_index = None;
    for candidate in index + 10..copy_limit {
        if load_a_direct_byte(ops.get(candidate)?) == Some(staged_lo.clone()) {
            if load_a_direct_byte(ops.get(candidate + 2)?)? != staged_hi {
                return None;
            }
            copy_index = Some(candidate);
            break;
        }
        let op = ops.get(candidate)?;
        let effects = classify_op(op);
        if effects.memory.blocks_motion_compat()
            || effects.machine.flag_reads != MirFlagSet::default()
            || [staged_lo.clone(), staged_hi.clone()].iter().any(|mem| {
                op_reads_mem_or_resolved_alias(op, mem, routine_id, layout)
                    || op_may_write_mem_or_resolved_alias(op, mem, routine_id, layout)
            })
            || [target_lo.clone(), target_hi.clone()]
                .iter()
                .any(|mem| op_may_write_mem_or_resolved_alias(op, mem, routine_id, layout))
        {
            return None;
        }
    }
    let copy_index = copy_index?;
    let destination_lo = store_a_direct_byte(ops.get(copy_index + 1)?)?;
    let destination_hi = store_a_direct_byte(ops.get(copy_index + 3)?)?;
    if destination_hi != offset_mem(&destination_lo, 1) {
        return None;
    }

    let committed_pair = [target_lo.clone(), target_hi.clone()];
    let staged_pair = [staged_lo, staged_hi];
    let destination_pair = [destination_lo, destination_hi];
    if staged_pair.iter().any(|staged| {
        committed_pair
            .iter()
            .chain(destination_pair.iter())
            .any(|other| mems_may_resolve_same_byte(staged, other, routine_id, layout))
    }) || committed_pair.iter().any(|committed| {
        destination_pair.iter().any(|destination| {
            mems_may_resolve_same_byte(committed, destination, routine_id, layout)
        })
    }) {
        return None;
    }

    let mut replacement =
        if arithmetic_value == 1 && source_lo == target_lo && source_hi == target_hi {
            vec![MirOp::UpdateMem {
                op: match arithmetic_op {
                    MirBinaryOp::Add => MirUpdateOp::Inc,
                    MirBinaryOp::Sub => MirUpdateOp::Dec,
                    _ => return None,
                },
                mem: target_lo.clone(),
                width: MirWidth::Word,
            }]
        } else {
            base_replacement
        };
    replacement.extend_from_slice(&ops[index + 10..copy_index]);
    replacement.extend([
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_lo),
            width: MirWidth::Byte,
        },
        ops[copy_index + 1].clone(),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_hi),
            width: MirWidth::Byte,
        },
        ops[copy_index + 3].clone(),
    ]);
    Some((copy_index + 4 - index, replacement))
}

fn staged_word_inc_dec_update_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let staged_lo = store_a_direct_byte(ops.get(index + 1)?)?;
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    let staged_hi = store_a_direct_byte(ops.get(index + 3)?)?;
    if target_hi != offset_mem(&target_lo, 1)
        || !mem_is_private_scratch(&staged_lo)
        || !mem_is_private_scratch(&staged_hi)
        || staged_lo == staged_hi
        || !matches!(
            target_lo,
            MirMem::Static { .. }
                | MirMem::Global { .. }
                | MirMem::Local { .. }
                | MirMem::Param { .. }
        )
        || !layout.mem_allows_word_lane_store_reordering(&target_lo)
        || !layout.mem_allows_word_lane_store_reordering(&target_hi)
    {
        return None;
    }
    let target_pair = [target_lo.clone(), target_hi.clone()];
    if [staged_lo.clone(), staged_hi.clone()].iter().any(|staged| {
        target_pair
            .iter()
            .any(|target| mems_may_resolve_same_byte(staged, target, routine_id, layout))
    }) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 4)?)? != staged_lo {
        return None;
    }
    let (arithmetic_op, value) = binary_a_const_update(ops.get(index + 5)?)?;
    if value != 1 || store_a_direct_byte(ops.get(index + 6)?)? != target_lo {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 7)?)? != staged_hi
        || !binary_a_carry_zero_update(ops.get(index + 8)?, arithmetic_op)
        || store_a_direct_byte(ops.get(index + 9)?)? != target_hi
    {
        return None;
    }
    let update = match arithmetic_op {
        MirBinaryOp::Add => MirUpdateOp::Inc,
        MirBinaryOp::Sub => MirUpdateOp::Dec,
        _ => return None,
    };
    Some((
        10,
        vec![MirOp::UpdateMem {
            op: update,
            mem: target_lo,
            width: MirWidth::Word,
        }],
    ))
}

fn staged_byte_word_update_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    enable_direct_byte_word_update: bool,
) -> Option<(usize, Vec<MirOp>)> {
    if enable_direct_byte_word_update
        && let Some(replacement) = direct_byte_word_update_at(ops, index, routine_id, layout)
    {
        return Some(replacement);
    }
    if let Some(replacement) = forwarded_staged_byte_word_update_at(ops, index, routine_id, layout)
    {
        return Some(replacement);
    }

    let value_source = load_a_direct_byte(ops.get(index)?)?;
    let value_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&value_slot) {
        return None;
    }

    let target = load_a_direct_byte(ops.get(index + 2)?)?;
    let lo_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    let target_hi = load_a_direct_byte(ops.get(index + 4)?)?;
    if target_hi != offset_mem(&target, 1) {
        return None;
    }
    let hi_slot = store_a_direct_byte(ops.get(index + 5)?)?;
    if !mem_is_private_scratch(&lo_slot) || !mem_is_private_scratch(&hi_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 6)?)? != lo_slot {
        return None;
    }
    let op = binary_a_byte_update(ops.get(index + 7)?, &value_slot)?;
    let result_lo = store_a_direct_byte(ops.get(index + 8)?)?;
    if !mem_is_private_scratch(&result_lo) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 9)?)? != hi_slot {
        return None;
    }
    if !binary_a_carry_zero_update(ops.get(index + 10)?, op) {
        return None;
    }
    let result_hi = store_a_direct_byte(ops.get(index + 11)?)?;
    if !mem_is_private_scratch(&result_hi) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 12)?)? != result_lo {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 13)?)? != target {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 14)?)? != result_hi {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 15)?)? != offset_mem(&target, 1) {
        return None;
    }

    let update = match op {
        MirBinaryOp::Add => MirOp::AddByteToWordMem {
            low: crate::mir6502::MirWordLowInput::Memory,
            mem: target,
            value: MirValue::PointerCell(value_source),
        },
        MirBinaryOp::Sub => MirOp::SubByteFromWordMem {
            mem: target,
            value: MirValue::PointerCell(value_source),
        },
        _ => return None,
    };
    Some((16, vec![update]))
}

fn direct_byte_word_update_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let target = load_a_direct_byte(ops.get(index)?)?;
    let value_source = binary_a_direct_update_source(ops.get(index + 1)?)?;
    if mem_may_overlap_word_target(routine_id, layout, &value_source, &target) {
        return None;
    }
    let op = binary_a_byte_update(ops.get(index + 1)?, &value_source)?;
    if store_a_direct_byte(ops.get(index + 2)?)? != target {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 3)?)? != offset_mem(&target, 1) {
        return None;
    }
    if !binary_a_carry_zero_update(ops.get(index + 4)?, op) {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 5)?)? != offset_mem(&target, 1) {
        return None;
    }

    let update = match op {
        MirBinaryOp::Add => MirOp::AddByteToWordMem {
            low: crate::mir6502::MirWordLowInput::Memory,
            mem: target,
            value: MirValue::PointerCell(value_source),
        },
        MirBinaryOp::Sub => MirOp::SubByteFromWordMem {
            mem: target,
            value: MirValue::PointerCell(value_source),
        },
        _ => return None,
    };
    Some((6, vec![update]))
}

fn forwarded_staged_byte_word_update_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let target = load_a_direct_byte(ops.get(index)?)?;
    let lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target, 1) {
        return None;
    }
    let hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&lo_slot) || !mem_is_private_scratch(&hi_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 4)?)? != lo_slot {
        return None;
    }
    let value_source = binary_a_direct_update_source(ops.get(index + 5)?)?;
    if mem_may_overlap_word_target(routine_id, layout, &value_source, &target) {
        return None;
    }
    let op = binary_a_byte_update(ops.get(index + 5)?, &value_source)?;
    let result_lo = store_a_direct_byte(ops.get(index + 6)?)?;
    if !mem_is_private_scratch(&result_lo) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 7)?)? != hi_slot {
        return None;
    }
    if !binary_a_carry_zero_update(ops.get(index + 8)?, op) {
        return None;
    }
    let result_hi = store_a_direct_byte(ops.get(index + 9)?)?;
    if !mem_is_private_scratch(&result_hi) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 10)?)? != result_lo {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 11)?)? != target {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 12)?)? != result_hi {
        return None;
    }
    if store_a_direct_byte(ops.get(index + 13)?)? != offset_mem(&target, 1) {
        return None;
    }

    let update = match op {
        MirBinaryOp::Add => MirOp::AddByteToWordMem {
            low: crate::mir6502::MirWordLowInput::Memory,
            mem: target,
            value: MirValue::PointerCell(value_source),
        },
        MirBinaryOp::Sub => MirOp::SubByteFromWordMem {
            mem: target,
            value: MirValue::PointerCell(value_source),
        },
        _ => return None,
    };
    Some((14, vec![update]))
}

fn indirect_byte_compound_at(ops: &[MirOp], index: usize) -> Option<(usize, Vec<MirOp>)> {
    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let target_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&target_lo_slot) {
        return None;
    }
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&target_hi_slot) {
        return None;
    }

    let source_lo = load_a_direct_byte(ops.get(index + 4)?)?;
    let source_lo_fixed = fixed_store_a_byte(ops.get(index + 5)?)?;
    let source_hi = load_a_direct_byte(ops.get(index + 6)?)?;
    if source_hi != offset_mem(&source_lo, 1) {
        return None;
    }
    let source_hi_fixed = fixed_store_a_byte(ops.get(index + 7)?)?;
    if source_hi_fixed != source_lo_fixed.saturating_add(1) {
        return None;
    }
    let source_consumer = fixed_pointer_consumer(source_lo_fixed);
    let (loaded_source_consumer, offset) = load_indirect_a_byte(ops.get(index + 8)?)?;
    if loaded_source_consumer != source_consumer || offset > u8::MAX as u16 {
        return None;
    }
    let value_slot = store_a_direct_byte(ops.get(index + 9)?)?;
    if !mem_is_private_scratch(&value_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 10)?)? != target_lo_slot {
        return None;
    }
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 11)?)?;
    if load_a_direct_byte(ops.get(index + 12)?)? != target_hi_slot {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 13)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    let target_consumer = fixed_pointer_consumer(target_lo_fixed);
    let (loaded_target_consumer, target_offset) = load_indirect_a_byte(ops.get(index + 14)?)?;
    if loaded_target_consumer != target_consumer || target_offset != offset {
        return None;
    }
    let op = binary_a_byte_update_ignore_carry(ops.get(index + 15)?, &value_slot)?;
    let (stored_target_consumer, store_offset) = store_indirect_a_byte(ops.get(index + 16)?)?;
    if stored_target_consumer != target_consumer || store_offset != offset {
        return None;
    }

    let replacement = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_lo),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_hi),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_lo),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                POINTER_INDEX_SCRATCH_LO,
            ))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_hi),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                POINTER_INDEX_SCRATCH_HI,
            ))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::IndirectByteCompound {
            op,
            target: fixed_pointer_consumer(POINTER_SCRATCH_LO),
            source: fixed_pointer_consumer(POINTER_INDEX_SCRATCH_LO),
            offset,
        },
    ];
    Some((17, replacement))
}

fn indirect_byte_direct_compound_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    if let Some(replacement) =
        indirect_byte_forwarded_direct_compound_at(ops, index, routine_id, layout)
    {
        return Some(replacement);
    }

    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let target_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&target_lo_slot) {
        return None;
    }
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&target_hi_slot) {
        return None;
    }

    let value_source = load_a_direct_byte(ops.get(index + 4)?)?;
    if mem_may_overlap_fixed_pointer_scratch(routine_id, layout, &value_source) {
        return None;
    }
    let value_slot = store_a_direct_byte(ops.get(index + 5)?)?;
    if !mem_is_private_scratch(&value_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 6)?)? != target_lo_slot {
        return None;
    }
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 7)?)?;
    if load_a_direct_byte(ops.get(index + 8)?)? != target_hi_slot {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 9)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    let target_consumer = fixed_pointer_consumer(target_lo_fixed);
    let (loaded_target_consumer, offset) = load_indirect_a_byte(ops.get(index + 10)?)?;
    if loaded_target_consumer != target_consumer || offset > u8::MAX as u16 {
        return None;
    }
    let op = binary_a_byte_update_ignore_carry(ops.get(index + 11)?, &value_slot)?;
    let (stored_target_consumer, store_offset) = store_indirect_a_byte(ops.get(index + 12)?)?;
    if stored_target_consumer != target_consumer || store_offset != offset {
        return None;
    }

    let replacement =
        direct_indirect_byte_compound_replacement(target_lo, target_hi, value_source, op, offset)?;
    Some((13, replacement))
}

fn indirect_byte_forwarded_direct_compound_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let target_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&target_lo_slot) {
        return None;
    }
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&target_hi_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 4)?)? != target_lo_slot {
        return None;
    }
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 5)?)?;
    if load_a_direct_byte(ops.get(index + 6)?)? != target_hi_slot {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 7)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    let target_consumer = fixed_pointer_consumer(target_lo_fixed);
    let (loaded_target_consumer, offset) = load_indirect_a_byte(ops.get(index + 8)?)?;
    if loaded_target_consumer != target_consumer || offset > u8::MAX as u16 {
        return None;
    }

    let value_source = binary_a_direct_update_source(ops.get(index + 9)?)?;
    if mem_may_overlap_fixed_pointer_scratch(routine_id, layout, &value_source) {
        return None;
    }
    let op = binary_a_byte_update_ignore_carry(ops.get(index + 9)?, &value_source)?;
    let (stored_target_consumer, store_offset) = store_indirect_a_byte(ops.get(index + 10)?)?;
    if stored_target_consumer != target_consumer || store_offset != offset {
        return None;
    }

    Some((
        11,
        direct_indirect_byte_compound_replacement(target_lo, target_hi, value_source, op, offset)?,
    ))
}

fn direct_indirect_byte_compound_replacement(
    target_lo: MirMem,
    target_hi: MirMem,
    value_source: MirMem,
    op: MirBinaryOp,
    offset: u16,
) -> Option<Vec<MirOp>> {
    let target = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    Some(vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_lo),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_hi),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::LoadIndirect {
            consumer: target,
            dst: MirDef::Reg(MirReg::A),
            offset,
        },
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(value_source),
            width: MirWidth::Byte,
            carry_in: Some(match op {
                MirBinaryOp::Add => MirCarryIn::Clear,
                MirBinaryOp::Sub => MirCarryIn::Set,
                _ => return None,
            }),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::StoreIndirect {
            consumer: target,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset,
        },
    ])
}

fn indirect_byte_const_compound_at(ops: &[MirOp], index: usize) -> Option<(usize, Vec<MirOp>)> {
    if let Some(replacement) = indirect_byte_delayed_const_compound_at(ops, index) {
        return Some(replacement);
    }

    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let target_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&target_lo_slot) {
        return None;
    }
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&target_hi_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 4)?)? != target_lo_slot {
        return None;
    }
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 5)?)?;
    if load_a_direct_byte(ops.get(index + 6)?)? != target_hi_slot {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 7)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    let target_consumer = fixed_pointer_consumer(target_lo_fixed);
    let (loaded_target_consumer, offset) = load_indirect_a_byte(ops.get(index + 8)?)?;
    if loaded_target_consumer != target_consumer || offset > u8::MAX as u16 {
        return None;
    }
    let (op, imm) = binary_a_const_update_ignore_carry(ops.get(index + 9)?)?;
    let (stored_target_consumer, store_offset) = store_indirect_a_byte(ops.get(index + 10)?)?;
    if stored_target_consumer != target_consumer || store_offset != offset {
        return None;
    }

    Some((
        11,
        indirect_byte_const_compound_replacement(target_lo, target_hi, op, imm, offset)?,
    ))
}

fn indirect_byte_delayed_const_compound_at(
    ops: &[MirOp],
    index: usize,
) -> Option<(usize, Vec<MirOp>)> {
    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let target_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&target_lo_slot) {
        return None;
    }
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&target_hi_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 4)?)? != target_lo_slot {
        return None;
    }
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 5)?)?;
    if load_a_direct_byte(ops.get(index + 6)?)? != target_hi_slot {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 7)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    let target_consumer = fixed_pointer_consumer(target_lo_fixed);
    let (loaded_target_consumer, offset) = load_indirect_a_byte(ops.get(index + 8)?)?;
    if loaded_target_consumer != target_consumer || offset > u8::MAX as u16 {
        return None;
    }
    let value_slot = store_a_direct_byte(ops.get(index + 9)?)?;
    if !mem_is_private_scratch(&value_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 10)?)? != target_lo_slot {
        return None;
    }
    if fixed_store_a_byte(ops.get(index + 11)?)? != target_lo_fixed {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 12)?)? != target_hi_slot {
        return None;
    }
    if fixed_store_a_byte(ops.get(index + 13)?)? != target_hi_fixed {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 14)?)? != value_slot {
        return None;
    }
    let (op, imm) = binary_a_const_update_ignore_carry(ops.get(index + 15)?)?;
    let (stored_target_consumer, store_offset) = store_indirect_a_byte(ops.get(index + 16)?)?;
    if stored_target_consumer != target_consumer || store_offset != offset {
        return None;
    }

    Some((
        17,
        indirect_byte_const_compound_replacement(target_lo, target_hi, op, imm, offset)?,
    ))
}

fn indirect_byte_const_compound_replacement(
    target_lo: MirMem,
    target_hi: MirMem,
    op: MirBinaryOp,
    imm: u8,
    offset: u16,
) -> Option<Vec<MirOp>> {
    let target = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    Some(vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_lo),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_hi),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::LoadIndirect {
            consumer: target,
            dst: MirDef::Reg(MirReg::A),
            offset,
        },
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(imm),
            width: MirWidth::Byte,
            carry_in: Some(match op {
                MirBinaryOp::Add => MirCarryIn::Clear,
                MirBinaryOp::Sub => MirCarryIn::Set,
                _ => return None,
            }),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::StoreIndirect {
            consumer: target,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset,
        },
    ])
}

fn indirect_byte_const_store_at(ops: &[MirOp], index: usize) -> Option<(usize, Vec<MirOp>)> {
    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let target_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&target_lo_slot) {
        return None;
    }
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&target_hi_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 4)?)? != target_lo_slot {
        return None;
    }
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 5)?)?;
    if load_a_direct_byte(ops.get(index + 6)?)? != target_hi_slot {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 7)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    let const_load = load_a_const_byte(ops.get(index + 8)?)?;
    let target = fixed_pointer_consumer(target_lo_fixed);
    let (stored_target, offset) = store_indirect_a_byte(ops.get(index + 9)?)?;
    if stored_target != target || offset > u8::MAX as u16 {
        return None;
    }

    let mut replacement = stage_fixed_pointer_ops(target_lo, target_hi);
    replacement.push(const_load);
    replacement.push(MirOp::StoreIndirect {
        consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset,
    });
    Some((10, replacement))
}

fn indirect_y_const_store_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let target_lo = load_a_direct_byte(ops.get(index)?)?;
    let target_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&target_lo_slot) {
        return None;
    }
    let target_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&target_hi_slot) {
        return None;
    }
    let index_source = load_a_direct_byte(ops.get(index + 4)?)?;
    if mem_may_overlap_fixed_pointer_scratch(routine_id, layout, &index_source) {
        return None;
    }
    let index_slot = store_a_direct_byte(ops.get(index + 5)?)?;
    if !mem_is_private_scratch(&index_slot) {
        return None;
    }

    if load_a_direct_byte(ops.get(index + 6)?)? != target_lo_slot {
        return None;
    }
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 7)?)?;
    if load_a_direct_byte(ops.get(index + 8)?)? != target_hi_slot {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 9)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    if load_reg_direct_byte(ops.get(index + 10)?, MirReg::Y)? != index_slot {
        return None;
    }
    let const_load = load_a_const_byte(ops.get(index + 11)?)?;
    if store_fixed_indirect_y_a_byte(ops.get(index + 12)?)? != target_lo_fixed {
        return None;
    }

    let mut replacement = stage_fixed_pointer_ops(target_lo, target_hi);
    replacement.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::Y),
        src: MirAddr::Direct(index_source),
        width: MirWidth::Byte,
    });
    replacement.push(const_load);
    replacement.push(MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY {
            zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
        },
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    Some((13, replacement))
}

fn word_array_store_value_staging_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let value_lo = load_a_direct_byte(ops.get(index)?)?;
    if !mem_is_stable_delayed_indirect_store_source(routine_id, layout, &value_lo) {
        return None;
    }
    let value_lo_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_private_scratch(&value_lo_slot) {
        return None;
    }
    let value_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    if value_hi != offset_mem(&value_lo, 1)
        || !mem_is_stable_delayed_indirect_store_source(routine_id, layout, &value_hi)
    {
        return None;
    }
    let value_hi_slot = store_a_direct_byte(ops.get(index + 3)?)?;
    if !mem_is_private_scratch(&value_hi_slot) {
        return None;
    }

    let staged_address = staged_word_array_store_address_at(ops, index + 4)?;
    let load_lo_index = index + 4 + staged_address.consumed;
    if load_a_direct_byte(ops.get(load_lo_index)?)? != value_lo_slot {
        return None;
    }
    let (lo_target, lo_offset) = store_indirect_a_byte(ops.get(load_lo_index + 1)?)?;
    if lo_target != staged_address.consumer || lo_offset != 0 {
        return None;
    }
    if load_a_direct_byte(ops.get(load_lo_index + 2)?)? != value_hi_slot {
        return None;
    }
    let (hi_target, hi_offset) = store_indirect_a_byte(ops.get(load_lo_index + 3)?)?;
    if hi_target != staged_address.consumer || hi_offset != 1 {
        return None;
    }

    let mut replacement = staged_address.ops;
    replacement.extend([
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(value_lo),
            width: MirWidth::Byte,
        },
        MirOp::StoreIndirect {
            consumer: staged_address.consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(value_hi),
            width: MirWidth::Byte,
        },
        MirOp::StoreIndirect {
            consumer: staged_address.consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 1,
        },
    ]);
    Some((4 + staged_address.consumed + 4, replacement))
}

fn indirect_byte_direct_store_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    if let Some((consumed, replacement)) =
        indirect_byte_direct_store_after_load_at(ops, index, routine_id, layout)
    {
        return Some((consumed, replacement));
    }
    indirect_byte_direct_store_after_store_at(ops, index, routine_id, layout)
}

fn indirect_byte_direct_transform_store_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let value_source = load_a_direct_byte(ops.get(index)?)?;
    let transform = byte_a_const_self_transform(ops.get(index + 1)?)?;
    let (target_lo, target_hi, target, offset) =
        indirect_byte_direct_store_tail(ops, index + 2, routine_id, layout, &value_source)?;

    let mut replacement = stage_fixed_pointer_ops(target_lo, target_hi);
    replacement.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(value_source),
        width: MirWidth::Byte,
    });
    replacement.push(transform);
    replacement.push(MirOp::StoreIndirect {
        consumer: target,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset,
    });
    Some((9, replacement))
}

fn byte_a_const_self_transform(op: &MirOp) -> Option<MirOp> {
    matches!(
        op,
        MirOp::Binary {
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(_),
            width: MirWidth::Byte,
            ..
        }
    )
    .then(|| op.clone())
}

fn indirect_byte_direct_store_after_load_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let value_source = load_a_direct_byte(ops.get(index)?)?;
    let (target_lo, target_hi, target, offset) =
        indirect_byte_direct_store_tail(ops, index + 1, routine_id, layout, &value_source)?;
    let mut replacement = stage_fixed_pointer_ops(target_lo, target_hi);
    replacement.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(value_source),
        width: MirWidth::Byte,
    });
    replacement.push(MirOp::StoreIndirect {
        consumer: target,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset,
    });
    Some((8, replacement))
}

fn indirect_byte_direct_store_after_store_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let value_source = store_a_direct_byte(ops.get(index)?)?;
    let (target_lo, target_hi, target, offset) =
        indirect_byte_direct_store_tail(ops, index + 1, routine_id, layout, &value_source)?;
    let mut replacement = vec![ops[index].clone()];
    replacement.extend(stage_fixed_pointer_ops(target_lo, target_hi));
    replacement.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(value_source),
        width: MirWidth::Byte,
    });
    replacement.push(MirOp::StoreIndirect {
        consumer: target,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset,
    });
    Some((8, replacement))
}

fn indirect_byte_direct_store_tail(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    value_source: &MirMem,
) -> Option<(MirMem, MirMem, MirAddressConsumer, u16)> {
    if !mem_is_stable_delayed_indirect_store_source(routine_id, layout, value_source) {
        return None;
    }
    let value_slot = store_a_direct_byte(ops.get(index)?)?;
    if !mem_is_private_scratch(&value_slot) {
        return None;
    }
    let target_lo = load_a_direct_byte(ops.get(index + 1)?)?;
    let target_lo_fixed = fixed_store_a_byte(ops.get(index + 2)?)?;
    let target_hi = load_a_direct_byte(ops.get(index + 3)?)?;
    if target_hi != offset_mem(&target_lo, 1) {
        return None;
    }
    let target_hi_fixed = fixed_store_a_byte(ops.get(index + 4)?)?;
    if target_hi_fixed != target_lo_fixed.saturating_add(1) {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 5)?)? != value_slot {
        return None;
    }
    let target = fixed_pointer_consumer(target_lo_fixed);
    let (stored_target, offset) = store_indirect_a_byte(ops.get(index + 6)?)?;
    if stored_target != target || offset > u8::MAX as u16 {
        return None;
    }
    Some((
        target_lo,
        target_hi,
        fixed_pointer_consumer(POINTER_SCRATCH_LO),
        offset,
    ))
}

fn stage_fixed_pointer_ops(target_lo: MirMem, target_hi: MirMem) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_lo),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_hi),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ]
}

fn load_a_const_byte(op: &MirOp) -> Option<MirOp> {
    match op {
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::ConstU8(_),
            width: MirWidth::Byte,
        }
        | MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            ..
        } => Some(op.clone()),
        _ => None,
    }
}

fn load_reg_direct_byte(op: &MirOp, reg: MirReg) -> Option<MirMem> {
    let MirOp::Load {
        dst: MirDef::Reg(dst),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    } = op
    else {
        return None;
    };
    (*dst == reg).then(|| mem.clone())
}

fn store_fixed_indirect_y_a_byte(op: &MirOp) -> Option<u8> {
    let MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY { zp },
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    } = op
    else {
        return None;
    };
    Some(zp.0)
}

struct StagedWordArrayStoreAddress {
    consumer: MirAddressConsumer,
    consumed: usize,
    ops: Vec<MirOp>,
}

fn staged_word_array_store_address_at(
    ops: &[MirOp],
    index: usize,
) -> Option<StagedWordArrayStoreAddress> {
    if let Some(consumer) = materialize_indexed_address_consumer(ops.get(index)?) {
        return Some(StagedWordArrayStoreAddress {
            consumer,
            consumed: 1,
            ops: vec![ops[index].clone()],
        });
    }

    if pure_byte_reg_write(ops.get(index)?)? != MirReg::A {
        return None;
    }
    let consumer = materialize_indexed_address_consumer(ops.get(index + 1)?)?;
    Some(StagedWordArrayStoreAddress {
        consumer,
        consumed: 2,
        ops: vec![ops[index].clone(), ops[index + 1].clone()],
    })
}

fn materialize_indexed_address_consumer(op: &MirOp) -> Option<MirAddressConsumer> {
    let MirOp::MaterializeIndexedAddress { consumer, .. } = op else {
        return None;
    };
    Some(*consumer)
}

fn mem_may_overlap_fixed_pointer_scratch(
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    mem: &MirMem,
) -> bool {
    match mem {
        MirMem::FixedZeroPage(slot) => (POINTER_SCRATCH_LO..=POINTER_SCRATCH_HI).contains(&slot.0),
        MirMem::ZeroPage(_) => true,
        _ => layout.mem_address(routine_id, mem).is_some_and(|address| {
            let overlaps =
                (u16::from(POINTER_SCRATCH_LO)..=u16::from(POINTER_SCRATCH_HI)).contains(&address);
            layout.observe_predicate(
                routine_id,
                crate::mir6502::trace::layout::Predicate::DisjointRanges,
                !overlaps,
                &[
                    (mem, Some(address), 1),
                    (
                        &MirMem::Absolute(u16::from(POINTER_SCRATCH_LO)),
                        Some(u16::from(POINTER_SCRATCH_LO)),
                        2,
                    ),
                ],
            );
            overlaps
        }),
    }
}

fn mem_may_overlap_word_target(
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    mem: &MirMem,
    target_lo: &MirMem,
) -> bool {
    let target_hi = offset_mem(target_lo, 1);
    if mem == target_lo || mem == &target_hi {
        return true;
    }
    let Some(source_address) = layout.mem_address(routine_id, mem) else {
        return false;
    };
    [target_lo, &target_hi].into_iter().any(|target| {
        layout
            .mem_address(routine_id, target)
            .is_some_and(|target_address| target_address == source_address)
    })
}

fn mem_is_stable_delayed_indirect_store_source(
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    mem: &MirMem,
) -> bool {
    !mem_may_overlap_fixed_pointer_scratch(routine_id, layout, mem)
        && layout.mem_allows_pure_read_reordering(mem)
}

fn redundant_self_store_at(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
) -> Option<usize> {
    let loaded = load_a_direct_byte(ops.get(index)?)?;
    let stored = store_a_direct_byte(ops.get(index + 1)?)?;
    if loaded == stored && mem_allows_idempotent_store_removal(layout, &loaded) {
        Some(2)
    } else {
        None
    }
}

fn mem_allows_idempotent_store_removal(layout: &MaterializeLayout, mem: &MirMem) -> bool {
    match mem {
        MirMem::Global { id, .. } => layout.global_allows_idempotent_store_removal(*id),
        MirMem::Static { .. }
        | MirMem::Local { .. }
        | MirMem::Param { .. }
        | MirMem::Spill { .. }
        | MirMem::ZeroPage(_)
        | MirMem::FixedZeroPage(_) => true,
        MirMem::Absolute(_) => false,
    }
}

#[cfg(test)]
fn adjacent_store_reload_at(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    terminator: &MirTerminator,
) -> Option<usize> {
    adjacent_store_reload_shape_at(ops, index, layout)?;
    if can_remove_spill_reload_at(ops, index + 1, terminator)
        || can_remove_spill_reload_before_later_a_use(ops, index + 1, terminator)
    {
        Some(2)
    } else {
        None
    }
}

fn adjacent_store_reload_shape_at(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
) -> Option<usize> {
    let stored = store_a_direct_byte(ops.get(index)?)?;
    let loaded = load_a_direct_byte(ops.get(index + 1)?)?;
    if stored != loaded || !mem_allows_idempotent_store_removal(layout, &stored) {
        return None;
    }
    Some(2)
}

#[cfg(test)]
pub(super) fn staged_compare_rhs_at(
    ops: &[MirOp],
    index: usize,
    terminator: &MirTerminator,
) -> Option<(usize, Vec<MirOp>)> {
    let replacement = staged_compare_rhs_shape_at(ops, index)?;
    let rhs_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    private_scratch_store_removal_is_safe_after(ops, index + 4, terminator, &rhs_slot)
        .then_some(replacement)
}

fn staged_compare_rhs_shape_at(ops: &[MirOp], index: usize) -> Option<(usize, Vec<MirOp>)> {
    let rhs_source = load_a_direct_byte(ops.get(index)?)?;
    let rhs_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if rhs_source == rhs_slot
        || !mem_is_private_scratch(&rhs_slot)
        || !mem_is_stable_delayed_compare_source(&rhs_source)
    {
        return None;
    }

    let left_source = load_a_direct_byte(ops.get(index + 2)?)?;
    if left_source == rhs_slot {
        return None;
    }
    let MirOp::Compare {
        dst,
        op,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(compare_rhs),
        width: MirWidth::Byte,
        signed,
    } = ops.get(index + 3)?
    else {
        return None;
    };
    if *compare_rhs != rhs_slot {
        return None;
    }

    Some((
        4,
        vec![
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(left_source),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: dst.clone(),
                op: *op,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(rhs_source),
                width: MirWidth::Byte,
                signed: *signed,
            },
        ],
    ))
}

#[cfg(test)]
fn staged_binary_rhs_at(
    ops: &[MirOp],
    index: usize,
    terminator: &MirTerminator,
) -> Option<(usize, Vec<MirOp>)> {
    let replacement = staged_binary_rhs_shape_at(ops, index)?;
    let rhs_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    private_scratch_store_removal_is_safe_after(ops, index + 4, terminator, &rhs_slot)
        .then_some(replacement)
}

fn staged_binary_rhs_shape_at(ops: &[MirOp], index: usize) -> Option<(usize, Vec<MirOp>)> {
    let rhs_source = load_a_direct_byte(ops.get(index)?)?;
    let rhs_slot = store_a_direct_byte(ops.get(index + 1)?)?;
    if rhs_source == rhs_slot
        || !mem_is_private_scratch(&rhs_slot)
        || !mem_is_stable_delayed_compare_source(&rhs_source)
    {
        return None;
    }

    let left_source = load_a_direct_byte(ops.get(index + 2)?)?;
    if left_source == rhs_slot {
        return None;
    }
    let MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(binary_rhs),
        width: MirWidth::Byte,
        carry_in,
        carry_out,
    } = ops.get(index + 3)?
    else {
        return None;
    };
    if *binary_rhs != rhs_slot {
        return None;
    }

    Some((
        4,
        vec![
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(left_source),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: *op,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(rhs_source),
                width: MirWidth::Byte,
                carry_in: *carry_in,
                carry_out: *carry_out,
            },
        ],
    ))
}

#[cfg(test)]
pub(super) fn dead_private_scratch_store_at(
    ops: &[MirOp],
    index: usize,
    terminator: &MirTerminator,
) -> Option<usize> {
    let stored = store_direct_private_scratch_byte(ops.get(index)?)?;
    if private_scratch_store_removal_is_safe_after(ops, index + 1, terminator, &stored) {
        Some(1)
    } else {
        None
    }
}

pub(in crate::mir6502) fn store_direct_private_scratch_byte(op: &MirOp) -> Option<MirMem> {
    let MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(_)),
        width: MirWidth::Byte,
        ..
    } = op
    else {
        return None;
    };
    mem_is_private_scratch(mem).then(|| mem.clone())
}

#[cfg(test)]
fn private_scratch_store_retention_stat(
    ops: &[MirOp],
    index: usize,
    terminator: &MirTerminator,
) -> Option<&'static str> {
    let stored = store_direct_private_scratch_byte(ops.get(index)?)?;
    if !mem_is_private_scratch(&stored) {
        return None;
    }
    if mem_is_read_after(ops, index + 1, terminator, &stored) {
        return Some("ssa-lite-store-retained-unhandled-read");
    }
    if terminator_has_successors(terminator) {
        return Some("ssa-lite-store-retained-live-out");
    }
    Some("ssa-lite-store-retained-unknown")
}

#[cfg(test)]
pub(super) fn private_scratch_store_removal_is_safe_after(
    ops: &[MirOp],
    start: usize,
    terminator: &MirTerminator,
    mem: &MirMem,
) -> bool {
    if !mem_is_private_scratch(mem) {
        return false;
    }
    if mem_is_overwritten_before_read_or_transfer(ops, start, mem) {
        return true;
    }
    !terminator_has_successors(terminator) && !mem_is_read_after(ops, start, terminator, mem)
}

#[cfg(test)]
fn mem_is_overwritten_before_read_or_transfer(ops: &[MirOp], start: usize, mem: &MirMem) -> bool {
    for op in ops.iter().skip(start) {
        if op_reads_mem(op, mem) {
            return false;
        }
        if op_definitely_writes_mem(op, mem) {
            return true;
        }
        if op_may_have_unknown_memory_effects(op) || op_may_write_mem(op, mem) {
            return false;
        }
    }
    false
}

#[cfg(test)]
fn terminator_has_successors(terminator: &MirTerminator) -> bool {
    matches!(
        terminator,
        MirTerminator::Jump(_) | MirTerminator::Branch { .. }
    )
}

#[cfg(test)]
fn dead_a_load_before_flag_overwrite_at(
    ops: &[MirOp],
    index: usize,
    terminator: &MirTerminator,
) -> Option<usize> {
    dead_a_load_before_flag_overwrite_shape_at(ops, index)?;
    tail_does_not_read_reg(ops, index + 1, terminator, MirReg::A).then_some(1)
}

fn dead_a_load_before_flag_overwrite_shape_at(ops: &[MirOp], index: usize) -> Option<MirReg> {
    let next = ops.get(index + 1)?;
    let same_value_index_load = match ops.get(index)? {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source),
            width: MirWidth::Byte,
        } => matches!(
            next,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X | MirReg::Y),
                src: MirAddr::Direct(next_source),
                width: MirWidth::Byte,
            } if next_source == source
        ),
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value,
            width: MirWidth::Byte,
        } => matches!(
            next,
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X | MirReg::Y),
                value: next_value,
                width: MirWidth::Byte,
            } if next_value == value
        ),
        _ => false,
    };

    (same_value_index_load
        && !op_reads_reg(next, MirReg::A)
        && !op_uses_previous_carry(next)
        && classify_op(next).machine.flag_writes.z
        && classify_op(next).machine.flag_writes.n)
    .then_some(MirReg::A)
}

#[cfg(test)]
fn dead_reg_write_before_overwrite_at(
    ops: &[MirOp],
    index: usize,
    terminator: &MirTerminator,
) -> Option<usize> {
    let reg = dead_reg_write_before_overwrite_shape_at(ops, index)?;
    tail_does_not_read_reg(ops, index + 1, terminator, reg).then_some(1)
}

fn dead_reg_write_before_overwrite_shape_at(ops: &[MirOp], index: usize) -> Option<MirReg> {
    let current = ops.get(index)?;
    let next = ops.get(index + 1)?;
    let reg = pure_byte_reg_write(current)?;
    if !op_writes_reg(next, reg)
        || op_reads_reg(next, reg)
        || op_uses_previous_carry(next)
        || !classify_op(next).machine.flag_writes.z
        || !classify_op(next).machine.flag_writes.n
    {
        return None;
    }
    Some(reg)
}

pub(in crate::mir6502) fn discover_dead_register_writes(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    discover_dead_register_writes_with_purity(routine, context, |op| {
        pure_byte_reg_write_for_dce(op, layout)
    })
}

/// Share liveness/structural proofs while allowing each pipeline boundary to
/// supply its own read-purity evidence. Core cleanup retains its layout rules;
/// terminal cleanup uses authoritative emitted placement and a narrower shape.
pub(in crate::mir6502) fn discover_dead_register_writes_with_purity(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    pure: impl Fn(&MirOp) -> Option<MirReg>,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if let Some(reg) = dead_reg_write_before_overwrite_shape_at(&block.ops, index)
                && pure(&block.ops[index]) == Some(reg)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + 1,
                    Vec::new(),
                    register_zn_exit_change(reg),
                    "ssa-lite-dead-reg-writes",
                    0,
                )
            {
                plans.push(plan);
            }
            if let Some(reg) = dead_a_load_before_flag_overwrite_shape_at(&block.ops, index)
                && pure(&block.ops[index]) == Some(reg)
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + 1,
                    Vec::new(),
                    register_zn_exit_change(reg),
                    "ssa-lite-dead-a-loads-removed",
                    1,
                )
            {
                plans.push(plan);
            }
            let point = context.point(MirSite::Op {
                block: block.id,
                op_index: index,
            });
            if let Some(reg) = pure(&block.ops[index])
                && context.register_dead_after(reg, point).is_proven()
                && context
                    .flags_dead_after(
                        MirFlagSet {
                            z: true,
                            n: true,
                            ..MirFlagSet::default()
                        },
                        point,
                    )
                    .is_proven()
                && let Some(plan) = structural_plan(
                    routine,
                    context,
                    block.id,
                    index..index + 1,
                    Vec::new(),
                    register_zn_exit_change(reg),
                    "dead-pure-register-write",
                    2,
                )
            {
                plans.push(plan);
            }
        }
    }
    plans
}

fn register_zn_exit_change(reg: MirReg) -> MirExitStateChange {
    let mut registers = MirRegisterSet::default();
    match reg {
        MirReg::A => registers.a = true,
        MirReg::X => registers.x = true,
        MirReg::Y => registers.y = true,
    }
    MirExitStateChange {
        registers,
        flags: MirFlagSet {
            z: true,
            n: true,
            ..MirFlagSet::default()
        },
        ..MirExitStateChange::default()
    }
}

fn pure_byte_reg_write(op: &MirOp) -> Option<MirReg> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(reg),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if pure_direct_load_mem(mem) => Some(*reg),
        MirOp::LoadImm {
            dst: MirDef::Reg(reg),
            width: MirWidth::Byte,
            ..
        } => Some(*reg),
        MirOp::Move {
            dst: MirDef::Reg(reg),
            src,
            width: MirWidth::Byte,
        } if pure_move_value(src) => Some(*reg),
        _ => None,
    }
}

fn pure_byte_reg_write_for_dce(op: &MirOp, layout: &MaterializeLayout) -> Option<MirReg> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(reg),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if direct_load_mem_is_pure_for_dce(mem, layout) => Some(*reg),
        MirOp::LoadImm {
            dst: MirDef::Reg(reg),
            width: MirWidth::Byte,
            ..
        } => Some(*reg),
        MirOp::Move {
            dst: MirDef::Reg(reg),
            src,
            width: MirWidth::Byte,
        } if pure_move_value_for_dce(src, layout) => Some(*reg),
        _ => None,
    }
}

fn pure_move_value_for_dce(value: &MirValue, layout: &MaterializeLayout) -> bool {
    match value {
        MirValue::PointerCell(mem) => direct_load_mem_is_pure_for_dce(mem, layout),
        MirValue::Word { lo, hi } => {
            pure_move_value_for_dce(lo, layout) && pure_move_value_for_dce(hi, layout)
        }
        MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::Def(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => true,
    }
}

fn direct_load_mem_is_pure_for_dce(mem: &MirMem, layout: &MaterializeLayout) -> bool {
    match mem {
        MirMem::Absolute(_) => false,
        MirMem::Global { id, .. } => layout.global_allows_idempotent_store_removal(*id),
        MirMem::Static { .. }
        | MirMem::Local { .. }
        | MirMem::Param { .. }
        | MirMem::Spill { .. }
        | MirMem::ZeroPage(_)
        | MirMem::FixedZeroPage(_) => true,
    }
}

fn pure_direct_load_mem(mem: &MirMem) -> bool {
    !matches!(mem, MirMem::Absolute(_))
}

fn pure_move_value(value: &MirValue) -> bool {
    match value {
        MirValue::PointerCell(mem) => pure_direct_load_mem(mem),
        MirValue::Word { lo, hi } => pure_move_value(lo) && pure_move_value(hi),
        MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::Def(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => true,
    }
}

fn word_bitwise_rhs_placement_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let source_lo = load_a_direct_byte(ops.get(index)?)?;
    let staged_lo = store_a_direct_byte(ops.get(index + 1)?)?;
    let source_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    let staged_hi = store_a_direct_byte(ops.get(index + 3)?)?;
    if source_hi != offset_mem(&source_lo, 1)
        || !matches!(
            source_lo,
            MirMem::Static { .. }
                | MirMem::Global { .. }
                | MirMem::Local { .. }
                | MirMem::Param { .. }
        )
        || !word_chain_private_lane_pair(&staged_lo, &staged_hi)
        || !layout.mem_allows_deferred_direct_read(&source_lo)
        || !layout.mem_allows_deferred_direct_read(&source_hi)
    {
        return None;
    }
    let result_lo = load_a_direct_byte(ops.get(index + 4)?)?;
    let low_binary =
        word_bitwise_binary_with_rhs(ops.get(index + 5)?, &staged_lo, source_lo.clone())?;
    if store_a_direct_byte(ops.get(index + 6)?)? != result_lo {
        return None;
    }
    let result_hi = load_a_direct_byte(ops.get(index + 7)?)?;
    let high_binary =
        word_bitwise_binary_with_rhs(ops.get(index + 8)?, &staged_hi, source_hi.clone())?;
    if store_a_direct_byte(ops.get(index + 9)?)? != result_hi
        || !word_chain_private_lane_pair(&result_lo, &result_hi)
    {
        return None;
    }

    let source_pair = [source_lo, source_hi];
    let staged_pair = [staged_lo, staged_hi];
    let result_pair = [result_lo, result_hi];
    if source_pair.iter().any(|source| {
        staged_pair
            .iter()
            .chain(result_pair.iter())
            .any(|other| mems_may_resolve_same_byte(source, other, routine_id, layout))
    }) || staged_pair.iter().any(|staged| {
        result_pair
            .iter()
            .any(|result| mems_may_resolve_same_byte(staged, result, routine_id, layout))
    }) {
        return None;
    }

    Some((
        10,
        vec![
            ops[index + 4].clone(),
            low_binary,
            ops[index + 6].clone(),
            ops[index + 7].clone(),
            high_binary,
            ops[index + 9].clone(),
        ],
    ))
}

fn word_bitwise_binary_with_rhs(
    op: &MirOp,
    staged_rhs: &MirMem,
    direct_rhs: MirMem,
) -> Option<MirOp> {
    let MirOp::Binary {
        op: binary_op @ (MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor),
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(rhs),
        width: MirWidth::Byte,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    } = op
    else {
        return None;
    };
    if rhs != staged_rhs {
        return None;
    }
    Some(MirOp::Binary {
        op: *binary_op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(direct_rhs),
        width: MirWidth::Byte,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    })
}

fn word_chain_entry_placement_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let source_lo = load_a_direct_byte(ops.get(index)?)?;
    let accumulator_lo = store_a_direct_byte(ops.get(index + 1)?)?;
    let source_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    let accumulator_hi = store_a_direct_byte(ops.get(index + 3)?)?;
    if source_hi != offset_mem(&source_lo, 1)
        || !word_chain_private_lane_pair(&accumulator_lo, &accumulator_hi)
        || !layout.mem_allows_deferred_direct_read(&source_lo)
        || !layout.mem_allows_deferred_direct_read(&source_hi)
        || mems_may_resolve_same_byte(&source_lo, &accumulator_lo, routine_id, layout)
        || mems_may_resolve_same_byte(&source_lo, &accumulator_hi, routine_id, layout)
        || mems_may_resolve_same_byte(&source_hi, &accumulator_lo, routine_id, layout)
        || mems_may_resolve_same_byte(&source_hi, &accumulator_hi, routine_id, layout)
    {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 4)?)? != accumulator_lo
        || store_a_direct_byte(ops.get(index + 6)?)? != accumulator_lo
        || load_a_direct_byte(ops.get(index + 7)?)? != accumulator_hi
        || store_a_direct_byte(ops.get(index + 9)?)? != accumulator_hi
    {
        return None;
    }
    let (op, low_right) =
        word_chain_binary_lane(ops.get(index + 5)?, MirCarryIn::Clear, MirCarryOut::Produce)
            .or_else(|| {
                word_chain_binary_lane(ops.get(index + 5)?, MirCarryIn::Set, MirCarryOut::Produce)
            })?;
    let expected_carry = match op {
        MirBinaryOp::Add => MirCarryIn::Clear,
        MirBinaryOp::Sub => MirCarryIn::Set,
        _ => return None,
    };
    if !matches!(
        ops.get(index + 5)?,
        MirOp::Binary {
            carry_in: Some(carry),
            ..
        } if *carry == expected_carry
    ) {
        return None;
    }
    let (high_op, high_right) = word_chain_binary_lane(
        ops.get(index + 8)?,
        MirCarryIn::FromPrevious,
        MirCarryOut::Ignore,
    )?;
    if high_op != op
        || !word_chain_rhs_allows_deferred_read(low_right, layout)
        || !word_chain_rhs_allows_deferred_read(high_right, layout)
        || op_reads_mem_or_resolved_alias(ops.get(index + 5)?, &accumulator_lo, routine_id, layout)
        || op_reads_mem_or_resolved_alias(ops.get(index + 5)?, &accumulator_hi, routine_id, layout)
        || op_reads_mem_or_resolved_alias(ops.get(index + 8)?, &accumulator_lo, routine_id, layout)
        || op_reads_mem_or_resolved_alias(ops.get(index + 8)?, &accumulator_hi, routine_id, layout)
    {
        return None;
    }

    Some((
        10,
        vec![
            ops[index].clone(),
            ops[index + 5].clone(),
            ops[index + 6].clone(),
            ops[index + 2].clone(),
            ops[index + 8].clone(),
            ops[index + 9].clone(),
        ],
    ))
}

fn word_chain_exit_placement_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let accumulator_lo = load_a_direct_byte(ops.get(index)?)?;
    let accumulator_hi = load_a_direct_byte(ops.get(index + 3)?)?;
    if !word_chain_private_lane_pair(&accumulator_lo, &accumulator_hi)
        || store_a_direct_byte(ops.get(index + 2)?)? != accumulator_lo
        || store_a_direct_byte(ops.get(index + 5)?)? != accumulator_hi
        || load_a_direct_byte(ops.get(index + 6)?)? != accumulator_lo
        || load_a_direct_byte(ops.get(index + 8)?)? != accumulator_hi
        || load_a_direct_byte(ops.get(index + 10)?)? != accumulator_lo
        || store_a_direct_byte(ops.get(index + 12)?)? != accumulator_lo
        || load_a_direct_byte(ops.get(index + 13)?)? != accumulator_hi
        || store_a_direct_byte(ops.get(index + 15)?)? != accumulator_hi
    {
        return None;
    }
    let target_lo = store_a_direct_byte(ops.get(index + 7)?)?;
    let target_hi = store_a_direct_byte(ops.get(index + 9)?)?;
    if target_hi != offset_mem(&target_lo, 1)
        || !layout.mem_allows_word_lane_store_reordering(&target_lo)
        || !layout.mem_allows_word_lane_store_reordering(&target_hi)
        || mems_may_resolve_same_byte(&target_lo, &accumulator_lo, routine_id, layout)
        || mems_may_resolve_same_byte(&target_lo, &accumulator_hi, routine_id, layout)
        || mems_may_resolve_same_byte(&target_hi, &accumulator_lo, routine_id, layout)
        || mems_may_resolve_same_byte(&target_hi, &accumulator_hi, routine_id, layout)
    {
        return None;
    }
    let (final_op, final_low_right) = word_chain_first_binary_lane(ops.get(index + 1)?)?;
    let (final_high_op, final_high_right) = word_chain_binary_lane(
        ops.get(index + 4)?,
        MirCarryIn::FromPrevious,
        MirCarryOut::Ignore,
    )?;
    let (next_op, next_low_right) = word_chain_first_binary_lane(ops.get(index + 11)?)?;
    let (next_high_op, next_high_right) = word_chain_binary_lane(
        ops.get(index + 14)?,
        MirCarryIn::FromPrevious,
        MirCarryOut::Ignore,
    )?;
    if final_high_op != final_op
        || next_high_op != next_op
        || !word_chain_rhs_allows_deferred_read(final_low_right, layout)
        || !word_chain_rhs_allows_deferred_read(final_high_right, layout)
        || !word_chain_rhs_allows_deferred_read(next_low_right, layout)
        || !word_chain_rhs_allows_deferred_read(next_high_right, layout)
        || [ops.get(index + 1)?, ops.get(index + 4)?].iter().any(|op| {
            op_reads_mem_or_resolved_alias(op, &target_lo, routine_id, layout)
                || op_reads_mem_or_resolved_alias(op, &target_hi, routine_id, layout)
        })
        || [ops.get(index + 11)?, ops.get(index + 14)?]
            .iter()
            .any(|op| {
                op_reads_mem_or_resolved_alias(op, &accumulator_lo, routine_id, layout)
                    || op_reads_mem_or_resolved_alias(op, &accumulator_hi, routine_id, layout)
            })
    {
        return None;
    }

    let next_low_load = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(target_lo),
        width: MirWidth::Byte,
    };
    let next_high_load = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(target_hi),
        width: MirWidth::Byte,
    };
    Some((
        16,
        vec![
            ops[index].clone(),
            ops[index + 1].clone(),
            ops[index + 7].clone(),
            ops[index + 3].clone(),
            ops[index + 4].clone(),
            ops[index + 9].clone(),
            next_low_load,
            ops[index + 11].clone(),
            ops[index + 12].clone(),
            next_high_load,
            ops[index + 14].clone(),
            ops[index + 15].clone(),
        ],
    ))
}

fn word_chain_first_binary_lane(op: &MirOp) -> Option<(MirBinaryOp, &MirValue)> {
    if let Some((MirBinaryOp::Add, right)) =
        word_chain_binary_lane(op, MirCarryIn::Clear, MirCarryOut::Produce)
    {
        return Some((MirBinaryOp::Add, right));
    }
    if let Some((MirBinaryOp::Sub, right)) =
        word_chain_binary_lane(op, MirCarryIn::Set, MirCarryOut::Produce)
    {
        return Some((MirBinaryOp::Sub, right));
    }
    None
}

fn word_chain_private_lane_pair(lo: &MirMem, hi: &MirMem) -> bool {
    matches!(
        (lo, hi),
        (MirMem::ZeroPage(left), MirMem::ZeroPage(right)) if left != right
    ) || matches!(
        (lo, hi),
        (
            MirMem::Spill {
                id: left,
                offset: left_offset
            },
            MirMem::Spill {
                id: right,
                offset: right_offset
            }
        ) if left != right || left_offset != right_offset
    )
}

fn word_chain_binary_lane(
    op: &MirOp,
    carry_in: MirCarryIn,
    carry_out: MirCarryOut,
) -> Option<(MirBinaryOp, &MirValue)> {
    let MirOp::Binary {
        op: arithmetic_op @ (MirBinaryOp::Add | MirBinaryOp::Sub),
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right,
        width: MirWidth::Byte,
        carry_in: Some(actual_carry_in),
        carry_out: actual_carry_out,
    } = op
    else {
        return None;
    };
    (*actual_carry_in == carry_in && *actual_carry_out == carry_out)
        .then_some((*arithmetic_op, right))
}

fn word_chain_rhs_allows_deferred_read(value: &MirValue, layout: &MaterializeLayout) -> bool {
    match value {
        MirValue::ConstU8(_) | MirValue::ConstU16(_) => true,
        MirValue::PointerCell(mem) => layout.mem_allows_deferred_direct_read(mem),
        MirValue::Def(_)
        | MirValue::Word { .. }
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => false,
    }
}

fn staged_word_to_fixed_pointer_pair_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<Vec<MirOp>> {
    let source_lo = load_a_direct_byte(ops.get(index)?)?;
    let scratch_lo = store_a_direct_byte(ops.get(index + 1)?)?;
    let source_hi = load_a_direct_byte(ops.get(index + 2)?)?;
    let scratch_hi = store_a_direct_byte(ops.get(index + 3)?)?;
    // The structural rewrite proves deadness only for compiler byte homes.
    // A local/global/parameter store is observable source storage, even when
    // its next use merely places the pointer in the indirect scratch pair.
    if !mem_is_private_scratch(&scratch_lo) || !mem_is_private_scratch(&scratch_hi) {
        return None;
    }
    if source_hi != offset_mem(&source_lo, 1)
        || !pure_direct_load_mem(&source_lo)
        || !pure_direct_load_mem(&source_hi)
    {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 4)?)? != scratch_lo {
        return None;
    }
    let target_lo = store_a_direct_byte(ops.get(index + 5)?)?;
    if load_a_direct_byte(ops.get(index + 6)?)? != scratch_hi {
        return None;
    }
    let target_hi = store_a_direct_byte(ops.get(index + 7)?)?;
    let MirMem::FixedZeroPage(target_lo_slot) = target_lo else {
        return None;
    };
    if target_hi != MirMem::FixedZeroPage(MirFixedZpSlot(target_lo_slot.0.saturating_add(1))) {
        return None;
    }
    let source_pair = [source_lo.clone(), source_hi.clone()];
    let scratch_pair = [scratch_lo.clone(), scratch_hi.clone()];
    let target_pair = [target_lo.clone(), target_hi.clone()];
    if source_pair.iter().any(|mem| {
        scratch_pair
            .iter()
            .chain(target_pair.iter())
            .any(|other| mems_may_resolve_same_byte(mem, other, routine_id, layout))
    }) || scratch_pair.iter().any(|mem| {
        target_pair
            .iter()
            .any(|other| mems_may_resolve_same_byte(mem, other, routine_id, layout))
    }) {
        return None;
    }
    Some(vec![
        ops[index].clone(),
        MirOp::Store {
            dst: MirAddr::Direct(target_lo),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        ops[index + 2].clone(),
        MirOp::Store {
            dst: MirAddr::Direct(target_hi),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ])
}

fn op_reads_mem_or_resolved_alias(
    op: &MirOp,
    mem: &MirMem,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> bool {
    op_reads_mem(op, mem)
        || classify_op(op).memory.direct_reads.iter().any(|range| {
            resolved_range_contains_mem(&range.base, range.bytes, mem, routine_id, layout)
        })
}

fn op_may_write_mem_or_resolved_alias(
    op: &MirOp,
    mem: &MirMem,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> bool {
    op_may_write_mem(op, mem)
        || classify_op(op).memory.direct_writes.iter().any(|range| {
            resolved_range_contains_mem(&range.base, range.bytes, mem, routine_id, layout)
        })
}

fn resolved_range_contains_mem(
    base: &MirMem,
    bytes: u16,
    mem: &MirMem,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> bool {
    let Some(base_address) = resolved_mem_address(base, routine_id, layout) else {
        return false;
    };
    let Some(mem_address) = resolved_mem_address(mem, routine_id, layout) else {
        return false;
    };
    let contains = u32::from(mem_address) >= u32::from(base_address)
        && u32::from(mem_address) < u32::from(base_address) + u32::from(bytes);
    layout.observe_predicate(
        routine_id,
        crate::mir6502::trace::layout::Predicate::InRange,
        contains,
        &[
            (mem, Some(mem_address), 1),
            (base, Some(base_address), bytes),
        ],
    );
    contains
}

fn mems_may_resolve_same_byte(
    left: &MirMem,
    right: &MirMem,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> bool {
    left == right
        || resolved_mem_address(left, routine_id, layout)
            .zip(resolved_mem_address(right, routine_id, layout))
            .is_some_and(|(left_address, right_address)| {
                let equal = left_address == right_address;
                layout.observe_predicate(
                    routine_id,
                    crate::mir6502::trace::layout::Predicate::EqualAddress,
                    equal,
                    &[
                        (left, Some(left_address), 1),
                        (right, Some(right_address), 1),
                    ],
                );
                equal
            })
}

fn resolved_mem_address(
    mem: &MirMem,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<u16> {
    match mem {
        MirMem::FixedZeroPage(slot) => Some(u16::from(slot.0)),
        MirMem::ZeroPage(_) => None,
        _ => layout.mem_address(routine_id, mem),
    }
}

fn call_result_to_y_arg_placement_shape_at(
    ops: &[MirOp],
    index: usize,
) -> Option<(usize, Vec<MirOp>)> {
    const MAX_DISTANCE: usize = 7;

    if !matches!(ops.get(index)?, MirOp::Call { .. }) {
        return None;
    }
    let result_home = store_a_direct_byte(ops.get(index + 1)?)?;
    if !mem_is_stable_delayed_compare_source(&result_home) {
        return None;
    }
    let limit = ops.len().min(index.saturating_add(MAX_DISTANCE + 1));
    for load_index in index + 2..limit {
        if matches!(
            ops.get(load_index),
            Some(MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            }) if mem == &result_home
        ) {
            let MirOp::Call { args, .. } = ops.get(load_index + 1)? else {
                return None;
            };
            if !args.iter().any(|arg| {
                arg.width == MirWidth::Byte
                    && arg.home == MirArgHome::Reg(MirReg::Y)
                    && arg.value == MirValue::Def(MirDef::Reg(MirReg::Y))
            }) {
                return None;
            }
            let mut replacement = Vec::with_capacity(load_index + 2 - index);
            replacement.push(ops[index].clone());
            replacement.push(MirOp::Move {
                dst: MirDef::Reg(MirReg::Y),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            });
            replacement.extend_from_slice(&ops[index + 1..load_index]);
            replacement.push(ops[load_index + 1].clone());
            return Some((load_index + 2 - index, replacement));
        }
        let op = &ops[load_index];
        if op_reads_reg(op, MirReg::Y)
            || super::spills::op_may_clobber_reg(op, MirReg::Y)
            || op_may_write_mem(op, &result_home)
            || op_may_have_unknown_memory_effects(op)
        {
            return None;
        }
    }
    None
}

fn known_callee_word_result_placement_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    if !matches!(
        ops.get(index)?,
        MirOp::Call {
            target: MirCallTarget::Routine(_),
            ..
        }
    ) {
        return None;
    }
    let result_lo = return_slot_mem(0);
    let result_hi = return_slot_mem(1);
    if load_a_direct_byte(ops.get(index + 1)?)? != result_lo {
        return None;
    }
    let destination_lo = store_a_direct_byte(ops.get(index + 2)?)?;
    if load_a_direct_byte(ops.get(index + 3)?)? != result_hi {
        return None;
    }
    let destination_hi = store_a_direct_byte(ops.get(index + 4)?)?;
    if destination_hi != offset_mem(&destination_lo, 1)
        || destination_hi == destination_lo
        || !layout.mem_allows_word_lane_store_reordering(&destination_lo)
        || !layout.mem_allows_word_lane_store_reordering(&destination_hi)
    {
        return None;
    }
    // A complete inline ordinary word has two distinct lanes outside ZP,
    // regardless of its individual address. Keep explicit address dependencies
    // for shapes not covered by that declaration proof. Unknown addresses must
    // not be mistaken for evidence of separation on this fallback path.
    if !layout.ordinary_range_is_outside_zero_page(routine_id, &destination_lo, 2) {
        resolved_mem_address(&destination_lo, routine_id, layout)?;
        resolved_mem_address(&destination_hi, routine_id, layout)?;
        if mems_may_resolve_same_byte(&destination_lo, &destination_hi, routine_id, layout)
            || mems_may_resolve_same_byte(&destination_lo, &result_lo, routine_id, layout)
            || mems_may_resolve_same_byte(&destination_lo, &result_hi, routine_id, layout)
            || mems_may_resolve_same_byte(&destination_hi, &result_lo, routine_id, layout)
            || mems_may_resolve_same_byte(&destination_hi, &result_hi, routine_id, layout)
        {
            return None;
        }
    }

    let forwarded_high_store = ops.get(index + 5).and_then(|op| {
        let mem = store_a_direct_byte(op)?;
        if !matches!(&mem, MirMem::FixedZeroPage(_)) {
            return None;
        }
        (mem != result_lo && mem != result_hi).then_some(op.clone())
    });
    let consumed = 5 + usize::from(forwarded_high_store.is_some());
    let mut replacement = Vec::with_capacity(consumed - 1);
    replacement.push(ops[index].clone());
    replacement.push(ops[index + 4].clone());
    if let Some(store) = forwarded_high_store {
        replacement.push(store);
    }
    replacement.push(ops[index + 1].clone());
    replacement.push(ops[index + 2].clone());
    Some((consumed, replacement))
}

fn known_callee_preserved_index_param_carrier_shape_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    carrier: MirReg,
    known_callees: &MirKnownCalleeSummaries,
    layout: &MaterializeLayout,
) -> Option<Vec<MirOp>> {
    if !matches!(carrier, MirReg::X | MirReg::Y) {
        return None;
    }
    let param = match store_a_direct_byte(ops.get(index)?)? {
        mem @ MirMem::Param { .. } => mem,
        _ => return None,
    };
    let call @ MirOp::Call { target, .. } = ops.get(index + 1)? else {
        return None;
    };
    let summary = known_callees.for_target(target)?;
    let param_address = layout.mem_address(routine_id, &param)?;
    if !summary.preserves_register(carrier)
        || summary.reads().may_read_caller_private_byte(param_address, known_callees.fixed_storage())
        || summary
            .writes()
            .may_write_caller_private_byte(param_address, known_callees.fixed_storage())
    {
        return None;
    }
    let call_effects = classify_op(call);
    if call_effects.reads_reg(carrier) || call_effects.machine.flag_reads.any() {
        return None;
    }
    if load_a_direct_byte(ops.get(index + 2)?)? != param {
        return None;
    }

    Some(vec![
        ops[index].clone(),
        MirOp::Move {
            dst: MirDef::Reg(carrier),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        call.clone(),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(MirDef::Reg(carrier)),
            width: MirWidth::Byte,
        },
    ])
}

#[cfg(test)]
fn tail_does_not_read_reg(
    ops: &[MirOp],
    start: usize,
    terminator: &MirTerminator,
    reg: MirReg,
) -> bool {
    for op in ops.iter().skip(start) {
        if op_reads_reg(op, reg) {
            return false;
        }
        if op_may_clobber_reg(op, reg) {
            return true;
        }
    }
    !terminator_reads_reg(terminator, reg)
}

#[cfg(test)]
fn terminator_reads_reg(terminator: &MirTerminator, reg: MirReg) -> bool {
    match terminator {
        MirTerminator::Branch {
            cond: MirCond::BoolValue(value),
            ..
        } => value_reads_reg(value, reg),
        MirTerminator::Jump(_)
        | MirTerminator::Branch { .. }
        | MirTerminator::Return
        | MirTerminator::Exit
        | MirTerminator::Unreachable => false,
    }
}

fn mem_is_stable_delayed_compare_source(mem: &MirMem) -> bool {
    matches!(
        mem,
        MirMem::Global { .. }
            | MirMem::Static { .. }
            | MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
            | MirMem::FixedZeroPage(_)
    )
}

fn load_a_direct_byte(op: &MirOp) -> Option<MirMem> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Some(mem.clone()),
        _ => None,
    }
}

fn store_a_direct_byte(op: &MirOp) -> Option<MirMem> {
    match op {
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Some(mem.clone()),
        _ => None,
    }
}

fn store_x_direct_byte(op: &MirOp) -> Option<MirMem> {
    match op {
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        } => Some(mem.clone()),
        _ => None,
    }
}

fn fixed_store_a_byte(op: &MirOp) -> Option<u8> {
    match store_a_direct_byte(op)? {
        MirMem::FixedZeroPage(slot) => Some(slot.0),
        _ => None,
    }
}

pub(super) fn fixed_pointer_consumer(lo: u8) -> MirAddressConsumer {
    MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(lo),
    })
}

fn load_indirect_a_byte(op: &MirOp) -> Option<(MirAddressConsumer, u16)> {
    match op {
        MirOp::LoadIndirect {
            consumer,
            dst: MirDef::Reg(MirReg::A),
            offset,
        } => Some((*consumer, *offset)),
        _ => None,
    }
}

fn store_indirect_a_byte(op: &MirOp) -> Option<(MirAddressConsumer, u16)> {
    match op {
        MirOp::StoreIndirect {
            consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset,
        } => Some((*consumer, *offset)),
        _ => None,
    }
}

fn binary_a_byte_update(op: &MirOp, rhs: &MirMem) -> Option<MirBinaryOp> {
    match op {
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
            carry_in,
            carry_out: MirCarryOut::Produce,
        } if mem == rhs
            && ((*op == MirBinaryOp::Add && *carry_in == Some(MirCarryIn::Clear))
                || (*op == MirBinaryOp::Sub && *carry_in == Some(MirCarryIn::Set))) =>
        {
            Some(*op)
        }
        _ => None,
    }
}

fn binary_a_byte_update_ignore_carry(op: &MirOp, rhs: &MirMem) -> Option<MirBinaryOp> {
    match op {
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
            carry_in,
            carry_out: MirCarryOut::Ignore,
        } if mem == rhs
            && ((*op == MirBinaryOp::Add && *carry_in == Some(MirCarryIn::Clear))
                || (*op == MirBinaryOp::Sub && *carry_in == Some(MirCarryIn::Set))) =>
        {
            Some(*op)
        }
        _ => None,
    }
}

fn binary_a_direct_update_source(op: &MirOp) -> Option<MirMem> {
    match op {
        MirOp::Binary {
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
            ..
        } => Some(mem.clone()),
        _ => None,
    }
}

fn binary_a_const_update_ignore_carry(op: &MirOp) -> Option<(MirBinaryOp, u8)> {
    match op {
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(value),
            width: MirWidth::Byte,
            carry_in,
            carry_out: MirCarryOut::Ignore,
        } if (*op == MirBinaryOp::Add && *carry_in == Some(MirCarryIn::Clear))
            || (*op == MirBinaryOp::Sub && *carry_in == Some(MirCarryIn::Set)) =>
        {
            Some((*op, *value))
        }
        _ => None,
    }
}

fn binary_a_const_update(op: &MirOp) -> Option<(MirBinaryOp, u8)> {
    match op {
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(value),
            width: MirWidth::Byte,
            carry_in,
            carry_out: MirCarryOut::Produce,
        } if (*op == MirBinaryOp::Add && *carry_in == Some(MirCarryIn::Clear))
            || (*op == MirBinaryOp::Sub && *carry_in == Some(MirCarryIn::Set)) =>
        {
            Some((*op, *value))
        }
        _ => None,
    }
}

fn binary_a_carry_zero_update(op: &MirOp, binary_op: MirBinaryOp) -> bool {
    matches!(
        op,
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
        } if *op == binary_op
    )
}

pub(super) fn mem_is_private_scratch(mem: &MirMem) -> bool {
    matches!(mem, MirMem::Spill { .. } | MirMem::ZeroPage(_))
}
