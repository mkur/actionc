use super::call_result::{
    PreparedStoreAddress, call_preserves_prepared_store_addr, call_result_store_addr_supported,
    call_result_value, materialize_call_result_to_prepared_store_addr,
    materialize_call_result_to_store_addr, prepare_call_result_store_addr,
};
use super::indexes::{
    DelayedByteIndexPlan, indexed_addr_has_delayed_index, indexed_addr_parts,
    materialize_indexed_address_for_consumer, materialize_indexed_read_to_def,
};
use super::*;
use crate::mir6502::analysis::effects::MirFlagSet;
use crate::mir6502::analysis::param_availability::MirParamHomeByte;
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{MirFrame, MirParamLane, MirRoutine};
use crate::mir6502::rewrite::context::{
    MirExitStateChange, MirProof, PostHomeRewriteContext, PreHomeRewriteContext,
};
use crate::mir6502::rewrite::plan::{
    MirChangeSet, MirEffectDelta, MirPostHomeRewritePlan, MirRemovedDefinition, MirRewritePlan,
};
use crate::mir6502::rewrite::posthome::structural_plan;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
pub(super) fn fold_call_arg_producers(ops: Vec<MirOp>) -> Vec<MirOp> {
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < ops.len() {
        if let Some(candidate) = call_arg_producer_rewrite_candidate(&ops, index)
            && candidate
                .temps
                .iter()
                .all(|temp| !temp_is_used_after(&ops, index + candidate.consumed, *temp))
        {
            out.push(candidate.replacement);
            index += candidate.consumed;
            continue;
        }
        out.push(ops[index].clone());
        index += 1;
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct CallArgProducerRewriteCandidate {
    pub consumed: usize,
    pub temps: Vec<MirTempId>,
    pub replacement: MirOp,
}

#[cfg(test)]
pub(super) fn try_materialize_call_arg_expr_producers(
    ops: &[MirOp],
    index: usize,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    out: &mut Vec<MirOp>,
) -> CallArgExprMaterializeResult {
    let Some(candidate) = call_arg_expr_rewrite_candidate(ops, index, config, layout) else {
        return CallArgExprMaterializeResult::default();
    };
    if candidate
        .temps
        .iter()
        .any(|temp| temp_is_used_after(ops, index + candidate.consumed, *temp))
    {
        return CallArgExprMaterializeResult::default();
    }
    helpers.extend(candidate.required_helpers);
    out.extend(candidate.replacement);
    CallArgExprMaterializeResult {
        consumed: candidate.consumed,
        indexed_word_loads: candidate.indexed_word_loads,
        indexed_word_arithmetic: candidate.indexed_word_arithmetic,
        direct_word_arithmetic: candidate.direct_word_arithmetic,
        direct_indexed_byte_fixed_args: candidate.direct_indexed_byte_fixed_args,
        direct_binary_rhs_candidates: candidate.direct_binary_rhs_candidates,
        direct_binary_rhs_selected: candidate.direct_binary_rhs_selected,
        direct_binary_rhs_blocked_overlap: candidate.direct_binary_rhs_blocked_overlap,
        direct_binary_rhs_blocked_nonordinary: candidate.direct_binary_rhs_blocked_nonordinary,
        pure_ax_byte_schedule: candidate.pure_ax_byte_schedule,
        paired_word_shift_args: candidate.paired_word_shift_args,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct CallArgExprRewriteCandidate {
    pub consumed: usize,
    pub temps: Vec<MirTempId>,
    pub replacement: Vec<MirOp>,
    pub required_helpers: Vec<MirRuntimeHelper>,
    pub indexed_word_loads: usize,
    pub indexed_word_arithmetic: usize,
    pub direct_word_arithmetic: usize,
    pub direct_indexed_byte_fixed_args: usize,
    pub direct_binary_rhs_candidates: usize,
    pub direct_binary_rhs_selected: usize,
    pub direct_binary_rhs_blocked_overlap: usize,
    pub direct_binary_rhs_blocked_nonordinary: usize,
    pub pure_ax_byte_schedule: usize,
    pub paired_word_shift_args: usize,
}

pub(in crate::mir6502) fn call_arg_expr_rewrite_candidate(
    ops: &[MirOp],
    index: usize,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
) -> Option<CallArgExprRewriteCandidate> {
    let plan = collect_call_arg_expr_plan(ops, index, config, layout)?;
    let indexed_word_loads = plan
        .args
        .iter()
        .filter(|arg| {
            matches!(
                arg,
                PlannedCallArg::Expr {
                    expr: CallArgExpr::IndexedWordLoad { .. },
                    ..
                }
            )
        })
        .count();
    let indexed_word_arithmetic = plan
        .args
        .iter()
        .filter(|arg| {
            matches!(
                arg,
                PlannedCallArg::Expr { expr, .. }
                    if indexed_word_const_binary_parts(expr).is_some()
            )
        })
        .count();
    let direct_word_arithmetic =
        usize::from(direct_two_word_arithmetic_action_args_supported(&plan.args));
    let raw_args = plan
        .args
        .iter()
        .map(raw_planned_call_arg)
        .collect::<Vec<_>>();
    let direct_indexed_byte_fixed_args =
        direct_indexed_byte_fixed_action_arg_count(&plan.args, &raw_args);
    let pure_ax_byte_schedule = usize::from(pure_ax_byte_schedule_supported(&plan.args, layout));
    let paired_word_shift_args =
        usize::from(paired_word_shift_call_args_supported(&plan.args, layout));
    let mut replacement = Vec::new();
    let mut required_helpers = Vec::new();
    let mut binary_rhs_stats = BinaryRhsLaneStats::default();
    materialize_call_arg_expr_plan(
        &plan,
        layout,
        &mut required_helpers,
        &mut binary_rhs_stats,
        &mut replacement,
    );
    Some(CallArgExprRewriteCandidate {
        consumed: plan.consumed,
        temps: plan.temps,
        replacement,
        required_helpers,
        indexed_word_loads,
        indexed_word_arithmetic,
        direct_word_arithmetic,
        direct_indexed_byte_fixed_args,
        direct_binary_rhs_candidates: binary_rhs_stats.candidates,
        direct_binary_rhs_selected: binary_rhs_stats.selected,
        direct_binary_rhs_blocked_overlap: binary_rhs_stats.blocked_overlap,
        direct_binary_rhs_blocked_nonordinary: binary_rhs_stats.blocked_nonordinary,
        pure_ax_byte_schedule,
        paired_word_shift_args,
    })
}

#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct CallArgExprMaterializeResult {
    pub(super) consumed: usize,
    pub(super) indexed_word_loads: usize,
    pub(super) indexed_word_arithmetic: usize,
    pub(super) direct_word_arithmetic: usize,
    pub(super) direct_indexed_byte_fixed_args: usize,
    pub(super) direct_binary_rhs_candidates: usize,
    pub(super) direct_binary_rhs_selected: usize,
    pub(super) direct_binary_rhs_blocked_overlap: usize,
    pub(super) direct_binary_rhs_blocked_nonordinary: usize,
    pub(super) pure_ax_byte_schedule: usize,
    pub(super) paired_word_shift_args: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct BinaryRhsLaneStats {
    candidates: usize,
    selected: usize,
    blocked_overlap: usize,
    blocked_nonordinary: usize,
}

#[derive(Debug, Clone)]
enum CallArgExpr {
    Value {
        value: MirValue,
        width: MirWidth,
    },
    AddressValue {
        value: MirValue,
        width: MirWidth,
    },
    IndirectByteLoad {
        ptr: MirValue,
        offset: u16,
    },
    PointerByteOffset {
        base: MirValue,
        load_offset: u16,
        first_op: MirBinaryOp,
        tail: Vec<(MirBinaryOp, u8)>,
    },
    IndexedWordLoad {
        addr: MirAddr,
    },
    IndexedByteLoad {
        addr: MirAddr,
    },
    Binary {
        op: MirBinaryOp,
        left: Box<CallArgExpr>,
        right: Box<CallArgExpr>,
        width: MirWidth,
    },
}

#[derive(Debug, Clone)]
struct CallArgExprPlan {
    consumed: usize,
    temps: Vec<MirTempId>,
    target: MirCallTarget,
    abi: MirCallAbi,
    args: Vec<PlannedCallArg>,
    result: Option<super::super::ir::MirCallResult>,
    additional_results: Vec<super::super::ir::MirCallResult>,
    effects: MirEffects,
}

#[derive(Debug, Clone)]
enum PlannedCallArg {
    Expr {
        expr: CallArgExpr,
        width: MirWidth,
        home: MirArgHome,
    },
    Existing(MirCallArg),
}

#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReturnSlotCallArgForwardStats {
    pub(super) candidates: usize,
    pub(super) forwarded: usize,
    pub(super) blocked_home_overlap: usize,
}

#[cfg(test)]
pub(super) fn forward_return_slot_call_result_args(
    ops: Vec<MirOp>,
    terminator: &MirTerminator,
) -> (Vec<MirOp>, ReturnSlotCallArgForwardStats) {
    let mut out = Vec::with_capacity(ops.len());
    let mut stats = ReturnSlotCallArgForwardStats::default();
    let mut index = 0usize;
    while index < ops.len() {
        let Some((first, second, blocked_home_overlap)) =
            return_slot_call_result_arg_forward_at(&ops, index, terminator)
        else {
            out.push(ops[index].clone());
            index += 1;
            continue;
        };
        stats.candidates += 1;
        if blocked_home_overlap {
            stats.blocked_home_overlap += 1;
            out.push(ops[index].clone());
            index += 1;
            continue;
        }
        stats.forwarded += 1;
        out.push(first);
        out.push(second);
        index += 2;
    }
    (out, stats)
}

#[cfg(test)]
fn return_slot_call_result_arg_forward_at(
    ops: &[MirOp],
    index: usize,
    terminator: &MirTerminator,
) -> Option<(MirOp, MirOp, bool)> {
    let candidate = return_slot_call_arg_forward_candidate(ops, index)?;
    if temp_is_used_after(ops, index + 2, candidate.temp)
        || terminator_uses_temp(terminator, candidate.temp)
    {
        return None;
    }
    Some((
        candidate.replacement[0].clone(),
        candidate.replacement[1].clone(),
        candidate.blocked_home_overlap,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct ReturnSlotCallArgForwardCandidate {
    pub temp: MirTempId,
    pub result_width: MirWidth,
    pub return_slot: MirFixedZpSlot,
    pub blocked_home_overlap: bool,
    pub replacement: [MirOp; 2],
}

pub(in crate::mir6502) fn return_slot_call_arg_forward_candidate(
    ops: &[MirOp],
    index: usize,
) -> Option<ReturnSlotCallArgForwardCandidate> {
    let MirOp::Call {
        additional_results: first_additional_results,
        target: first_target,
        abi: first_abi,
        args: first_args,
        result: Some(result),
        effects: first_effects,
    } = ops.get(index)?
    else {
        return None;
    };
    let MirResultHome::ReturnSlot { offset } = result.home else {
        return None;
    };
    let temp = split_def_as_temp(&result.dst)?;
    let MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result: second_result,
        effects,
    } = ops.get(index + 1)?
    else {
        return None;
    };
    if !op_uses_temp(&ops[index + 1], temp) {
        return None;
    }

    let blocked_home_overlap = args.iter().any(|arg| {
        call_arg_home_overlaps_return_slot(&arg.home, arg.width, offset, result.width)
            && !(arg.value == MirValue::Def(result.dst.clone()) && arg.width == result.width)
    });
    if blocked_home_overlap {
        return Some(ReturnSlotCallArgForwardCandidate {
            temp,
            result_width: result.width,
            return_slot: match return_slot_mem(offset) {
                MirMem::FixedZeroPage(slot) => slot,
                _ => unreachable!("return slots use fixed zero page"),
            },
            blocked_home_overlap: true,
            replacement: [ops[index].clone(), ops[index + 1].clone()],
        });
    }

    let replacement = match result.width {
        MirWidth::Byte => MirValue::PointerCell(return_slot_mem(offset)),
        MirWidth::Word => pointer_value_from_mem(&return_slot_mem(offset)),
    };
    let rewritten_target = replace_call_target_temp(target.clone(), temp, &replacement);
    let rewritten_args = args
        .iter()
        .cloned()
        .map(|mut arg| {
            arg.value = replace_temp_value(arg.value, temp, &replacement);
            arg
        })
        .collect();

    Some(ReturnSlotCallArgForwardCandidate {
        temp,
        result_width: result.width,
        return_slot: match return_slot_mem(offset) {
            MirMem::FixedZeroPage(slot) => slot,
            _ => unreachable!("return slots use fixed zero page"),
        },
        blocked_home_overlap: false,
        replacement: [
            MirOp::Call {
                additional_results: first_additional_results.clone(),
                target: first_target.clone(),
                abi: first_abi.clone(),
                args: first_args.clone(),
                result: None,
                effects: first_effects.clone(),
            },
            MirOp::Call {
                additional_results: additional_results.clone(),
                target: rewritten_target,
                abi: abi.clone(),
                args: rewritten_args,
                result: second_result.clone(),
                effects: effects.clone(),
            },
        ],
    })
}

fn call_arg_home_overlaps_return_slot(
    home: &MirArgHome,
    width: MirWidth,
    result_offset: u16,
    result_width: MirWidth,
) -> bool {
    let result_start = return_slot_address(result_offset);
    let result_end = result_start.saturating_add(match result_width {
        MirWidth::Byte => 0,
        MirWidth::Word => 1,
    });
    let mut addresses = Vec::new();
    collect_call_arg_home_addresses(home, width, &mut addresses);
    addresses
        .into_iter()
        .any(|address| (result_start..=result_end).contains(&address))
}

fn return_slot_address(offset: u16) -> u16 {
    let MirMem::FixedZeroPage(slot) = return_slot_mem(offset) else {
        unreachable!("return slots are fixed zero-page storage")
    };
    u16::from(slot.0)
}

fn collect_call_arg_home_addresses(home: &MirArgHome, width: MirWidth, out: &mut Vec<u16>) {
    match home {
        MirArgHome::FixedZeroPage(slot) => {
            out.push(u16::from(slot.0));
            if width == MirWidth::Word {
                out.push(u16::from(slot.0.saturating_add(1)));
            }
        }
        MirArgHome::Absolute(address) => {
            out.push(*address);
            if width == MirWidth::Word {
                out.push(address.saturating_add(1));
            }
        }
        MirArgHome::StackFrame { base, offset } => {
            out.push(base.saturating_add(*offset));
            if width == MirWidth::Word {
                out.push(base.saturating_add(*offset).saturating_add(1));
            }
        }
        MirArgHome::BytePair { lo, hi } => {
            collect_call_arg_home_addresses(lo, MirWidth::Byte, out);
            collect_call_arg_home_addresses(hi, MirWidth::Byte, out);
        }
        MirArgHome::Reg(_) | MirArgHome::RegisterPair { .. } | MirArgHome::ZeroPage(_) => {}
    }
}

/// A deferred read must not observe an argument-home write performed while
/// preparing the very call it feeds (notably wide results at $A2/$A3).
fn value_overlaps_call_setup(value: &MirValue, args: &[MirCallArg], target: &MirCallTarget) -> bool {
    let mut writes = Vec::new();
    for arg in args { collect_call_arg_home_addresses(&arg.home, arg.width, &mut writes); }
    if matches!(target, MirCallTarget::Indirect { .. }) {
        writes.extend([u16::from(INDIRECT_CALL_TARGET_LO), u16::from(INDIRECT_CALL_TARGET_HI)]);
    }
    fn overlaps(value: &MirValue, writes: &[u16]) -> bool {
        match value {
            MirValue::PointerCell(MirMem::FixedZeroPage(slot)) => writes.contains(&u16::from(slot.0)),
            MirValue::PointerCell(MirMem::Absolute(address)) => writes.contains(address),
            MirValue::Word { lo, hi } => overlaps(lo, writes) || overlaps(hi, writes),
            _ => false,
        }
    }
    overlaps(value, &writes)
}

fn collect_call_arg_expr_plan(
    ops: &[MirOp],
    index: usize,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
) -> Option<CallArgExprPlan> {
    let mut exprs = BTreeMap::<MirTempId, CallArgExpr>::new();
    let mut expr_dependencies = BTreeMap::<MirTempId, BTreeSet<MirTempId>>::new();
    let mut producer_positions = BTreeMap::<MirTempId, usize>::new();
    let mut cursor = index;
    while let Some((temp, expr)) = call_arg_expr_producer(ops.get(cursor)?, &exprs, config, layout)
    {
        let mut dependencies = BTreeSet::from([temp]);
        for dependency in exprs.keys().copied() {
            if op_uses_temp(&ops[cursor], dependency) {
                dependencies.extend(
                    expr_dependencies
                        .get(&dependency)
                        .into_iter()
                        .flat_map(|dependencies| dependencies.iter().copied()),
                );
            }
        }
        expr_dependencies.insert(temp, dependencies);
        producer_positions.insert(temp, cursor);
        exprs.insert(temp, expr);
        cursor += 1;
    }
    if exprs.is_empty() {
        return None;
    }

    let MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result,
        effects,
    } = ops.get(cursor)?
    else {
        return None;
    };
    if call_target_uses_collected_temp(target, &exprs) || !call_arg_expr_homes_supported(args) {
        return None;
    }
    if ops[index..cursor].iter().filter_map(call_arg_producer_value)
        .any(|(_, value)| value_overlaps_call_setup(&value, args, target)) { return None; }
    let has_indexed_word_load = exprs
        .values()
        .any(|expr| matches!(expr, CallArgExpr::IndexedWordLoad { .. }));
    if has_indexed_word_load
        && matches!(target, MirCallTarget::Indirect { .. })
        && exprs
            .values()
            .any(indexed_word_load_reads_indirect_target_scratch)
    {
        return None;
    }

    let mut planned_args = Vec::new();
    let mut saw_expr = false;
    for arg in args {
        if let Some(temp) = call_arg_expr_temp(&arg.value, arg.width)
            && let Some(expr) = exprs.get(&temp)
        {
            if matches!(expr, CallArgExpr::IndexedWordLoad { .. })
                && !matches!(
                    (&arg.value, arg.width),
                    (MirValue::Def(MirDef::VTemp(id)), MirWidth::Word) if *id == temp
                )
            {
                return None;
            }
            saw_expr = true;
            planned_args.push(PlannedCallArg::Expr {
                expr: expr.clone(),
                width: arg.width,
                home: arg.home.clone(),
            });
            continue;
        }
        if value_uses_collected_temp(&arg.value, &exprs) {
            return None;
        }
        planned_args.push(PlannedCallArg::Existing(arg.clone()));
    }
    if !saw_expr {
        return None;
    }
    let raw_args = planned_args
        .iter()
        .map(|arg| match arg {
            PlannedCallArg::Expr { width, home, .. } => MirCallArg {
                value: MirValue::ConstU8(0),
                width: *width,
                home: home.clone(),
            },
            PlannedCallArg::Existing(arg) => arg.clone(),
        })
        .collect::<Vec<_>>();
    let direct_indexed_word_action =
        direct_indexed_word_action_args_supported(&planned_args, &raw_args);
    let direct_indexed_byte_fixed_action =
        direct_indexed_byte_fixed_action_args_supported(&planned_args, &raw_args);
    if exprs
        .values()
        .any(|expr| matches!(expr, CallArgExpr::IndexedByteLoad { .. }))
        && !direct_indexed_byte_fixed_action
    {
        return None;
    }
    let direct_two_word_arithmetic_action =
        direct_two_word_arithmetic_action_args_supported(&planned_args);
    let paired_word_shift_args = paired_word_shift_call_args_supported(&planned_args, layout);
    let has_word_shift_expr = planned_args.iter().any(|arg| {
        matches!(
            arg,
            PlannedCallArg::Expr { expr, .. } if word_shift_expr_parts(expr, layout).is_some()
        )
    });
    if has_word_shift_expr
        && (!paired_word_shift_args || matches!(target, MirCallTarget::Indirect { .. }))
    {
        return None;
    }
    if paired_word_shift_args
        && !staged_action_producer_order_supported(
            args,
            &exprs,
            &expr_dependencies,
            &producer_positions,
        )
    {
        return None;
    }
    if direct_indexed_byte_fixed_action
        && (matches!(target, MirCallTarget::Indirect { .. })
            || !direct_indexed_byte_producer_order_supported(
                args,
                &exprs,
                &expr_dependencies,
                &producer_positions,
            ))
    {
        return None;
    }
    if call_arg_expr_register_homes_supported(&raw_args)
        && planned_args.len() != 1
        && planned_args.iter().any(|arg| {
            matches!(
                arg,
                PlannedCallArg::Expr {
                    expr: CallArgExpr::IndirectByteLoad { .. }
                        | CallArgExpr::PointerByteOffset { .. },
                    ..
                }
            )
        })
    {
        return None;
    }
    if !call_arg_expr_register_homes_supported(&raw_args) {
        if !direct_indexed_word_action
            && !direct_indexed_byte_fixed_action
            && !direct_two_word_arithmetic_action
            && (!planned_call_args_use_action_staging(&planned_args)
                || !staged_action_producer_order_supported(
                    args,
                    &exprs,
                    &expr_dependencies,
                    &producer_positions,
                ))
        {
            return None;
        }
    }

    Some(CallArgExprPlan {
        consumed: cursor + 1 - index,
        temps: exprs.keys().copied().collect(),
        target: target.clone(),
        abi: abi.clone(),
        args: planned_args,
        result: result.clone(),
        additional_results: additional_results.clone(),
        effects: effects.clone(),
    })
}

fn staged_action_producer_order_supported(
    args: &[MirCallArg],
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    dependencies: &BTreeMap<MirTempId, BTreeSet<MirTempId>>,
    positions: &BTreeMap<MirTempId, usize>,
) -> bool {
    let mut used = BTreeSet::new();
    let mut previous_end = None;
    for arg in args {
        let Some(root) = call_arg_expr_temp(&arg.value, arg.width) else {
            return false;
        };
        let Some(argument_dependencies) = dependencies.get(&root) else {
            return false;
        };
        if !used.is_disjoint(argument_dependencies) {
            return false;
        }
        let Some(start) = argument_dependencies
            .iter()
            .filter_map(|temp| positions.get(temp))
            .min()
            .copied()
        else {
            return false;
        };
        let Some(end) = argument_dependencies
            .iter()
            .filter_map(|temp| positions.get(temp))
            .max()
            .copied()
        else {
            return false;
        };
        if previous_end.is_some_and(|previous| start <= previous) {
            return false;
        }
        previous_end = Some(end);
        used.extend(argument_dependencies.iter().copied());
    }
    used.len() == exprs.len()
}

fn direct_indexed_byte_producer_order_supported(
    args: &[MirCallArg],
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    dependencies: &BTreeMap<MirTempId, BTreeSet<MirTempId>>,
    positions: &BTreeMap<MirTempId, usize>,
) -> bool {
    let mut used = BTreeSet::new();
    let mut previous_end = None;
    for arg in args {
        let Some(root) = call_arg_expr_temp(&arg.value, arg.width) else {
            continue;
        };
        let Some(argument_dependencies) = dependencies.get(&root) else {
            continue;
        };
        if !used.is_disjoint(argument_dependencies) {
            return false;
        }
        let Some(start) = argument_dependencies
            .iter()
            .filter_map(|temp| positions.get(temp))
            .min()
            .copied()
        else {
            return false;
        };
        let Some(end) = argument_dependencies
            .iter()
            .filter_map(|temp| positions.get(temp))
            .max()
            .copied()
        else {
            return false;
        };
        if previous_end.is_some_and(|previous| start <= previous) {
            return false;
        }
        previous_end = Some(end);
        used.extend(argument_dependencies.iter().copied());
    }
    exprs
        .iter()
        .all(|(temp, expr)| used.contains(temp) || unused_call_arg_expr_is_pure(expr))
}

fn unused_call_arg_expr_is_pure(expr: &CallArgExpr) -> bool {
    let CallArgExpr::AddressValue {
        value,
        width: MirWidth::Word,
    } = expr
    else {
        return false;
    };
    !value_uses_temp(value)
}

fn call_arg_expr_producer(
    op: &MirOp,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
) -> Option<(MirTempId, CallArgExpr)> {
    match op {
        MirOp::LoadImm { dst, value, width } => {
            let temp = split_def_as_temp(dst)?;
            let value = match width {
                MirWidth::Byte => MirValue::ConstU8(*value as u8),
                MirWidth::Word => MirValue::ConstU16(*value),
            };
            Some((
                temp,
                CallArgExpr::Value {
                    value,
                    width: *width,
                },
            ))
        }
        MirOp::Load {
            dst,
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Some((
            split_def_as_temp(dst)?,
            CallArgExpr::Value {
                value: MirValue::PointerCell(mem.clone()),
                width: MirWidth::Byte,
            },
        )),
        MirOp::Load {
            dst,
            src: MirAddr::Direct(mem),
            width: MirWidth::Word,
        } => Some((
            split_def_as_temp(dst)?,
            CallArgExpr::Value {
                value: pointer_value_from_mem(mem),
                width: MirWidth::Word,
            },
        )),
        MirOp::Load {
            dst,
            src: MirAddr::Deref { ptr, offset },
            width: MirWidth::Byte,
        } => Some((
            split_def_as_temp(dst)?,
            CallArgExpr::IndirectByteLoad {
                ptr: call_arg_expr_value(ptr, exprs, layout)?,
                offset: *offset,
            },
        )),
        MirOp::Load {
            dst,
            src,
            width: MirWidth::Byte,
        } if indexed_addr_parts(src).is_some() => Some((
            split_def_as_temp(dst)?,
            CallArgExpr::IndexedByteLoad {
                addr: resolve_call_arg_indexed_byte_addr(src, exprs, layout)?,
            },
        )),
        MirOp::Load {
            dst,
            src,
            width: MirWidth::Word,
        } if indexed_addr_parts(src).is_some() => Some((
            split_def_as_temp(dst)?,
            CallArgExpr::IndexedWordLoad {
                addr: resolve_call_arg_indexed_addr(src, exprs, layout)?,
            },
        )),
        MirOp::LeaAddr {
            dst,
            target,
            width: MirWidth::Word,
        } => Some((
            split_def_as_temp(dst)?,
            CallArgExpr::AddressValue {
                value: pointer_value_from_mem(target),
                width: MirWidth::Word,
            },
        )),
        MirOp::Move { dst, src, width } => {
            let temp = split_def_as_temp(dst)?;
            let expr =
                if let Some(source) = value_as_temp(src).and_then(|source| exprs.get(&source)) {
                    source.clone()
                } else {
                    CallArgExpr::Value {
                        value: call_arg_expr_value(src, exprs, layout)?,
                        width: *width,
                    }
                };
            Some((temp, expr))
        }
        MirOp::Truncate {
            dst,
            src,
            from_width: MirWidth::Word,
            to_width: MirWidth::Byte,
        } => {
            let temp = split_def_as_temp(dst)?;
            let source = exprs.get(&value_as_temp(src)?)?.clone();
            truncated_call_arg_expr_supported(&source, layout).then_some((temp, source))
        }
        MirOp::Binary {
            op,
            dst,
            left,
            right,
            width,
            carry_in,
            carry_out: MirCarryOut::Ignore,
        } if call_arg_expr_binary_is_supported(*op, *width, *carry_in, config) => {
            let temp = split_def_as_temp(dst)?;
            let left = call_arg_expr_operand(left, exprs, layout)?;
            let right = call_arg_expr_operand(right, exprs, layout)?;
            let expr =
                if let Some(expr) = pointer_byte_offset_binary_expr(*op, *width, &left, &right) {
                    expr
                } else {
                    if !call_arg_expr_operands_supported(*op, *width, &left, &right, layout) {
                        return None;
                    }
                    CallArgExpr::Binary {
                        op: *op,
                        left: Box::new(left),
                        right: Box::new(right),
                        width: *width,
                    }
                };
            Some((temp, expr))
        }
        _ => None,
    }
}

fn pointer_byte_offset_binary_expr(
    op: MirBinaryOp,
    width: MirWidth,
    left: &CallArgExpr,
    right: &CallArgExpr,
) -> Option<CallArgExpr> {
    if width != MirWidth::Word || !matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub) {
        return None;
    }
    let first = |base: &CallArgExpr, addend: &CallArgExpr, first_op| {
        let CallArgExpr::Value {
            value: base,
            width: MirWidth::Word,
        } = base
        else {
            return None;
        };
        let CallArgExpr::IndirectByteLoad { ptr, offset } = addend else {
            return None;
        };
        (ptr == base).then(|| CallArgExpr::PointerByteOffset {
            base: base.clone(),
            load_offset: *offset,
            first_op,
            tail: Vec::new(),
        })
    };
    if let Some(expr) = first(left, right, op) {
        return Some(expr);
    }
    if op == MirBinaryOp::Add
        && let Some(expr) = first(right, left, op)
    {
        return Some(expr);
    }

    let (chain, constant) = match (op, left, right) {
        (
            MirBinaryOp::Add | MirBinaryOp::Sub,
            chain @ CallArgExpr::PointerByteOffset { .. },
            constant,
        ) => (chain, call_arg_expr_byte_constant(constant)?),
        (MirBinaryOp::Add, constant, chain @ CallArgExpr::PointerByteOffset { .. }) => {
            (chain, call_arg_expr_byte_constant(constant)?)
        }
        _ => return None,
    };
    let CallArgExpr::PointerByteOffset {
        base,
        load_offset,
        first_op,
        tail,
    } = chain
    else {
        unreachable!("matched pointer-byte offset expression")
    };
    let mut tail = tail.clone();
    tail.push((op, constant));
    Some(CallArgExpr::PointerByteOffset {
        base: base.clone(),
        load_offset: *load_offset,
        first_op: *first_op,
        tail,
    })
}

fn call_arg_expr_byte_constant(expr: &CallArgExpr) -> Option<u8> {
    let CallArgExpr::Value { value, .. } = expr else {
        return None;
    };
    match value {
        MirValue::ConstU8(value) => Some(*value),
        MirValue::ConstU16(value) => u8::try_from(*value).ok(),
        _ => None,
    }
}

fn resolve_call_arg_indexed_addr(
    addr: &MirAddr,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    layout: &MaterializeLayout,
) -> Option<MirAddr> {
    let mut resolved = addr.clone();
    for (temp, expr) in exprs {
        let replacement = expr_as_plain_value(expr, layout)?;
        resolved = replace_temp_addr(resolved, *temp, &replacement);
    }
    let parts = indexed_addr_parts(&resolved)?;
    if value_uses_temp(&parts.base) || value_uses_temp(&parts.index) {
        return None;
    }
    Some(resolved)
}

fn resolve_call_arg_indexed_byte_addr(
    addr: &MirAddr,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    layout: &MaterializeLayout,
) -> Option<MirAddr> {
    let parts = indexed_addr_parts(addr)?;
    if parts.elem_size != 1 {
        return None;
    }
    let base = resolve_call_arg_plain_value(&parts.base, exprs, layout)?;
    let (index, folded_offset) = resolve_call_arg_byte_index(&parts.index, exprs, layout)?;
    let offset = parts.offset.checked_add(folded_offset)?;
    if offset > u16::from(u8::MAX) {
        return None;
    }
    Some(MirAddr::ComputedIndex {
        base,
        index,
        elem_size: 1,
        offset,
    })
}

fn resolve_call_arg_plain_value(
    value: &MirValue,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    layout: &MaterializeLayout,
) -> Option<MirValue> {
    if let Some(temp) = value_as_temp(value) {
        return expr_as_plain_value(exprs.get(&temp)?, layout);
    }
    (!value_uses_temp(value)).then(|| value.clone())
}

fn resolve_call_arg_byte_index(
    value: &MirValue,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    layout: &MaterializeLayout,
) -> Option<(MirValue, u16)> {
    let Some(temp) = value_as_temp(value) else {
        return Some((resolve_call_arg_plain_value(value, exprs, layout)?, 0));
    };
    let expr = exprs.get(&temp)?;
    if let Some((op, base, constant)) = direct_ya3_word_binary_parts(expr) {
        let base = expr_as_plain_value(base, layout)?;
        let constant = call_arg_expr_constant(constant)?;
        if op != MirBinaryOp::Add {
            return None;
        }
        return Some((base, constant));
    }
    Some((expr_as_plain_value(expr, layout)?, 0))
}

fn indexed_word_load_reads_indirect_target_scratch(expr: &CallArgExpr) -> bool {
    let CallArgExpr::IndexedWordLoad { addr } = expr else {
        return false;
    };
    let Some(parts) = indexed_addr_parts(addr) else {
        return false;
    };
    [INDIRECT_CALL_TARGET_LO, INDIRECT_CALL_TARGET_HI]
        .into_iter()
        .map(|slot| MirMem::FixedZeroPage(MirFixedZpSlot(slot)))
        .any(|mem| value_reads_mem(&parts.base, &mem) || value_reads_mem(&parts.index, &mem))
}

fn call_arg_expr_operands_supported(
    op: MirBinaryOp,
    width: MirWidth,
    left: &CallArgExpr,
    right: &CallArgExpr,
    layout: &MaterializeLayout,
) -> bool {
    if matches!((op, width), (MirBinaryOp::Mul, MirWidth::Byte)) {
        return call_arg_expr_can_materialize_byte(left)
            && call_arg_expr_can_materialize_byte(right);
    }
    if matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub)
        && width == MirWidth::Byte
        && (matches!(left, CallArgExpr::Binary { .. })
            || matches!(right, CallArgExpr::Binary { .. }))
    {
        return linear_byte_expr_parts(left, layout).is_some()
            && stable_byte_expr_leaf(right, layout).is_some();
    }
    if indexed_word_const_binary_operands(op, width, left, right).is_some() {
        return true;
    }
    matches!(left, CallArgExpr::Value { .. }) && matches!(right, CallArgExpr::Value { .. })
}

fn indexed_word_const_binary_parts(expr: &CallArgExpr) -> Option<(&MirAddr, u16, MirBinaryOp)> {
    let CallArgExpr::Binary {
        op,
        left,
        right,
        width: MirWidth::Word,
    } = expr
    else {
        return None;
    };
    indexed_word_const_binary_operands(*op, MirWidth::Word, left, right)
}

fn indexed_word_const_binary_operands<'a>(
    op: MirBinaryOp,
    width: MirWidth,
    left: &'a CallArgExpr,
    right: &'a CallArgExpr,
) -> Option<(&'a MirAddr, u16, MirBinaryOp)> {
    if width != MirWidth::Word {
        return None;
    }
    match (op, left, right) {
        (MirBinaryOp::Add | MirBinaryOp::Sub, CallArgExpr::IndexedWordLoad { addr }, value) => {
            Some((addr, call_arg_expr_constant(value)?, op))
        }
        (MirBinaryOp::Add, value, CallArgExpr::IndexedWordLoad { addr }) => {
            Some((addr, call_arg_expr_constant(value)?, op))
        }
        _ => None,
    }
}

fn call_arg_expr_constant(expr: &CallArgExpr) -> Option<u16> {
    let CallArgExpr::Value { value, .. } = expr else {
        return None;
    };
    match value {
        MirValue::ConstU8(value) => Some(u16::from(*value)),
        MirValue::ConstU16(value) => Some(*value),
        _ => None,
    }
}

fn call_arg_expr_can_materialize_byte(expr: &CallArgExpr) -> bool {
    match expr {
        CallArgExpr::Value { .. } | CallArgExpr::AddressValue { .. } => true,
        CallArgExpr::IndirectByteLoad { .. } => true,
        CallArgExpr::PointerByteOffset { .. } => false,
        CallArgExpr::IndexedByteLoad { .. } => false,
        CallArgExpr::IndexedWordLoad { .. } => false,
        CallArgExpr::Binary {
            op: MirBinaryOp::Add | MirBinaryOp::Sub,
            left,
            right,
            width: MirWidth::Byte,
        } => call_arg_expr_can_materialize_byte(left) && call_arg_expr_can_materialize_byte(right),
        CallArgExpr::Binary { .. } => false,
    }
}

fn truncated_call_arg_expr_supported(expr: &CallArgExpr, layout: &MaterializeLayout) -> bool {
    match expr {
        CallArgExpr::Value {
            width: MirWidth::Word,
            ..
        }
        | CallArgExpr::AddressValue {
            width: MirWidth::Word,
            ..
        } => expr_low_value(expr, layout).is_some(),
        CallArgExpr::Binary {
            op: MirBinaryOp::Add | MirBinaryOp::Sub,
            left,
            right,
            width: MirWidth::Word,
        } => expr_binary_low_operands(left, right, layout).is_some(),
        CallArgExpr::Binary {
            op: MirBinaryOp::Lsh | MirBinaryOp::Rsh,
            width: MirWidth::Word,
            ..
        } => word_shift_expr_parts(expr, layout).is_some(),
        _ => false,
    }
}

fn call_arg_expr_binary_is_supported(
    op: MirBinaryOp,
    width: MirWidth,
    carry_in: Option<MirCarryIn>,
    config: &Mir6502Config,
) -> bool {
    match (op, width, carry_in) {
        (MirBinaryOp::Add, _, None | Some(MirCarryIn::Clear))
        | (MirBinaryOp::Sub, _, None | Some(MirCarryIn::Set)) => true,
        (MirBinaryOp::Mul, MirWidth::Byte, None) => config.select_runtime_helpers,
        (MirBinaryOp::Lsh | MirBinaryOp::Rsh, MirWidth::Word, None) => {
            config.select_runtime_helpers
        }
        _ => false,
    }
}

fn call_arg_expr_operand(
    value: &MirValue,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    layout: &MaterializeLayout,
) -> Option<CallArgExpr> {
    if let Some(temp) = value_as_temp(value)
        && let Some(expr) = exprs.get(&temp)
    {
        return Some(expr.clone());
    }
    let width = match value {
        MirValue::ConstU16(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::PointerCell(_) => MirWidth::Word,
        _ => MirWidth::Byte,
    };
    Some(CallArgExpr::Value {
        value: call_arg_expr_value(value, exprs, layout)?,
        width,
    })
}

fn call_arg_expr_value(
    value: &MirValue,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
    layout: &MaterializeLayout,
) -> Option<MirValue> {
    if let Some(temp) = value_as_temp(value) {
        let expr = exprs.get(&temp)?;
        return expr_as_plain_value(expr, layout);
    }
    if value_uses_temp(value) {
        None
    } else {
        Some(value.clone())
    }
}

fn expr_as_plain_value(expr: &CallArgExpr, layout: &MaterializeLayout) -> Option<MirValue> {
    match expr {
        CallArgExpr::Value { value, .. } | CallArgExpr::AddressValue { value, .. } => {
            Some(value.clone())
        }
        CallArgExpr::IndirectByteLoad { .. }
        | CallArgExpr::PointerByteOffset { .. }
        | CallArgExpr::IndexedByteLoad { .. }
        | CallArgExpr::IndexedWordLoad { .. } => None,
        CallArgExpr::Binary { .. } => {
            let (lo, hi) = expr_word_byte_values(expr, layout)?;
            Some(MirValue::Word {
                lo: Box::new(lo),
                hi: Box::new(hi),
            })
        }
    }
}

fn call_arg_expr_homes_supported(args: &[MirCallArg]) -> bool {
    call_arg_expr_register_homes_supported(args) || canonical_action_arg_homes(args)
}

fn call_arg_expr_register_homes_supported(args: &[MirCallArg]) -> bool {
    let has_register_pair = args.iter().any(|arg| {
        matches!(
            arg.home,
            MirArgHome::RegisterPair {
                lo: MirReg::A,
                hi: MirReg::X
            }
        )
    });
    args.iter().all(|arg| match arg.home {
        MirArgHome::Reg(MirReg::A | MirReg::X) if has_register_pair => false,
        MirArgHome::Reg(_) => true,
        MirArgHome::RegisterPair {
            lo: MirReg::A,
            hi: MirReg::X,
        } => true,
        _ => false,
    })
}

fn canonical_action_arg_homes(args: &[MirCallArg]) -> bool {
    let mut offset = 0u16;
    args.iter().all(|arg| {
        let matches = arg.home == super::super::abi::action_arg_home(offset, arg.width);
        offset = offset.saturating_add(super::super::abi::action_arg_width_bytes(arg.width));
        matches
    })
}

fn materialize_call_arg_expr_plan(
    plan: &CallArgExprPlan,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    let raw_args = plan
        .args
        .iter()
        .map(raw_planned_call_arg)
        .collect::<Vec<_>>();
    if paired_word_shift_call_args_supported(&plan.args, layout) {
        materialize_paired_word_shift_call(plan, layout, helpers, out);
        return;
    }
    if direct_indexed_byte_fixed_action_args_supported(&plan.args, &raw_args) {
        materialize_direct_indexed_byte_fixed_action_call(plan, layout, out);
        return;
    }
    if direct_two_word_arithmetic_action_args_supported(&plan.args) {
        materialize_direct_two_word_arithmetic_action_call(
            plan,
            layout,
            helpers,
            binary_rhs_stats,
            out,
        );
        return;
    }
    if direct_indexed_word_action_args_supported(
        &plan.args,
        &plan
            .args
            .iter()
            .map(raw_planned_call_arg)
            .collect::<Vec<_>>(),
    ) {
        materialize_direct_indexed_word_action_call(plan, layout, helpers, binary_rhs_stats, out);
        return;
    }
    if planned_call_args_use_action_staging(&plan.args) {
        materialize_staged_action_call_arg_expr_plan(plan, layout, helpers, binary_rhs_stats, out);
        return;
    }
    let target = materialize_call_target(plan.target.clone(), layout, out);
    for arg in &plan.args {
        if let Some(reg) = planned_call_arg_reg_home(arg)
            && reg != MirReg::A
        {
            materialize_planned_call_arg(arg, layout, helpers, binary_rhs_stats, out);
        }
    }
    for arg in &plan.args {
        if planned_call_arg_reg_home(arg) == Some(MirReg::A) {
            materialize_planned_call_arg(arg, layout, helpers, binary_rhs_stats, out);
        }
    }
    for arg in &plan.args {
        if matches!(
            arg,
            PlannedCallArg::Expr {
                home: MirArgHome::RegisterPair { .. },
                ..
            } | PlannedCallArg::Existing(MirCallArg {
                home: MirArgHome::RegisterPair { .. },
                ..
            })
        ) {
            materialize_planned_call_arg(arg, layout, helpers, binary_rhs_stats, out);
        }
    }
    let args = plan
        .args
        .iter()
        .flat_map(materialized_planned_call_args)
        .collect::<Vec<_>>();
    out.push(MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: plan.abi.library.clone(),
            additional_results: plan.abi.additional_results.clone(),
            params: plan
                .args
                .iter()
                .flat_map(materialized_planned_call_homes)
                .collect(),
            result: (!plan.abi.additional_results.is_empty()).then(|| plan.abi.result.clone()).flatten(),
            clobbers: plan.abi.clobbers,
            preserves: plan.abi.preserves,
        },
        args,
        result: None,
        effects: plan.effects.clone(),
    });
    for result in plan.result.iter().chain(&plan.additional_results) {
        materialize_call_result(result.dst.clone(), result.width, result.home.clone(), out);
    }
}

fn paired_word_shift_call_args_supported(
    args: &[PlannedCallArg],
    layout: &MaterializeLayout,
) -> bool {
    let [
        PlannedCallArg::Expr {
            expr: first,
            width: MirWidth::Word,
            home:
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
        },
        PlannedCallArg::Expr {
            expr: second,
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::Y),
        },
    ] = args
    else {
        return false;
    };
    let Some((_first_helper, _first_left, _first_right)) = word_shift_expr_parts(first, layout)
    else {
        return false;
    };
    let Some((second_helper, second_left, second_right)) = word_shift_expr_parts(second, layout)
    else {
        return false;
    };
    let staging_lo = return_slot_mem(0);
    let staging_hi = return_slot_mem(1);
    !super::memory::effects_may_write_fixed_pair(
        &helper_effects(&second_helper),
        MirFixedZpSlot(0xA0),
    ) && !value_reads_mem(&second_left, &staging_lo)
        && !value_reads_mem(&second_left, &staging_hi)
        && !value_reads_mem(&second_right, &staging_lo)
        && !value_reads_mem(&second_right, &staging_hi)
}

fn word_shift_expr_parts(
    expr: &CallArgExpr,
    layout: &MaterializeLayout,
) -> Option<(MirRuntimeHelper, MirValue, MirValue)> {
    let CallArgExpr::Binary {
        op: op @ (MirBinaryOp::Lsh | MirBinaryOp::Rsh),
        left,
        right,
        width: MirWidth::Word,
    } = expr
    else {
        return None;
    };
    Some((
        helper_for_binary(*op, MirWidth::Word)?,
        expr_as_plain_value(left, layout)?,
        expr_as_plain_value(right, layout)?,
    ))
}

fn materialize_paired_word_shift_call(
    plan: &CallArgExprPlan,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    out: &mut Vec<MirOp>,
) {
    let target = materialize_call_target(plan.target.clone(), layout, out);
    let [
        PlannedCallArg::Expr {
            expr: first_expr, ..
        },
        PlannedCallArg::Expr {
            expr: second_expr, ..
        },
    ] = plan.args.as_slice()
    else {
        unreachable!("validated paired word-shift call arguments")
    };
    let temp_widths = BTreeMap::new();
    let (first_helper, first_left, first_right) =
        word_shift_expr_parts(first_expr, layout).expect("validated first word shift");
    helpers.push(first_helper.clone());
    materialize_runtime_helper_binary(
        first_helper,
        None,
        first_left,
        first_right,
        [MirWidth::Word, MirWidth::Byte],
        MirWidth::Word,
        layout,
        &temp_widths,
        out,
    );
    materialize_call_arg_to_mem(
        MirValue::Def(MirDef::Reg(MirReg::A)),
        return_slot_mem(0),
        out,
    );
    materialize_call_arg_to_mem(
        MirValue::Def(MirDef::Reg(MirReg::X)),
        return_slot_mem(1),
        out,
    );

    let (second_helper, second_left, second_right) =
        word_shift_expr_parts(second_expr, layout).expect("validated second word shift");
    helpers.push(second_helper.clone());
    materialize_runtime_helper_binary(
        second_helper,
        None,
        second_left,
        second_right,
        [MirWidth::Word, MirWidth::Byte],
        MirWidth::Word,
        layout,
        &temp_widths,
        out,
    );
    materialize_call_arg_to_reg(MirValue::Def(MirDef::Reg(MirReg::A)), MirReg::Y, out);
    materialize_call_arg_to_reg(MirValue::PointerCell(return_slot_mem(1)), MirReg::X, out);
    materialize_call_arg_to_reg(MirValue::PointerCell(return_slot_mem(0)), MirReg::A, out);

    let args = [MirReg::A, MirReg::X, MirReg::Y]
        .into_iter()
        .map(|reg| MirCallArg {
            value: MirValue::Def(MirDef::Reg(reg)),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(reg),
        })
        .collect::<Vec<_>>();
    out.push(MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: plan.abi.library.clone(),
            additional_results: plan.abi.additional_results.clone(),
            params: args.iter().map(|arg| arg.home.clone()).collect(),
            result: (!plan.abi.additional_results.is_empty()).then(|| plan.abi.result.clone()).flatten(),
            clobbers: plan.abi.clobbers,
            preserves: plan.abi.preserves,
        },
        args,
        result: None,
        effects: plan.effects.clone(),
    });
    for result in plan.result.iter().chain(&plan.additional_results) {
        materialize_call_result(result.dst.clone(), result.width, result.home.clone(), out);
    }
}

fn materialize_direct_indexed_byte_fixed_action_call(
    plan: &CallArgExprPlan,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let target = materialize_call_target(plan.target.clone(), layout, out);
    for arg in plan.args.iter().skip(1) {
        let PlannedCallArg::Expr {
            expr: CallArgExpr::IndexedByteLoad { addr },
            width: MirWidth::Word,
            home: MirArgHome::BytePair { lo, hi },
        } = arg
        else {
            unreachable!("validated indexed-byte fixed Action argument")
        };
        let parts = indexed_addr_parts(addr).expect("validated indexed-byte address");
        materialize_indexed_read_to_def(
            MirDef::Reg(MirReg::A),
            parts,
            MirWidth::Byte,
            layout,
            None,
            out,
        );
        match (&**lo, &**hi) {
            (MirArgHome::Reg(MirReg::Y), MirArgHome::FixedZeroPage(scratch)) => {
                materialize_call_arg_to_mem(
                    MirValue::Def(MirDef::Reg(MirReg::A)),
                    MirMem::FixedZeroPage(*scratch),
                    out,
                );
            }
            (MirArgHome::FixedZeroPage(lo), MirArgHome::FixedZeroPage(hi)) => {
                materialize_call_arg_to_mem(
                    MirValue::Def(MirDef::Reg(MirReg::A)),
                    MirMem::FixedZeroPage(*lo),
                    out,
                );
                materialize_call_arg_to_mem(MirValue::ConstU8(0), MirMem::FixedZeroPage(*hi), out);
            }
            _ => unreachable!("validated indexed-byte Action home"),
        }
    }

    let y_scratch = MirMem::FixedZeroPage(MirFixedZpSlot(0xA3));
    materialize_call_arg_to_reg(MirValue::PointerCell(y_scratch.clone()), MirReg::Y, out);
    materialize_call_arg_to_mem(MirValue::ConstU8(0), y_scratch, out);

    let PlannedCallArg::Existing(first) = &plan.args[0] else {
        unreachable!("validated fixed Action call has an existing first argument")
    };
    let (first_lo, first_hi) = split_value(first.value.clone(), layout);
    materialize_call_arg_to_reg(first_hi, MirReg::X, out);
    materialize_call_arg_to_reg(first_lo, MirReg::A, out);

    let mut byte_homes = Vec::new();
    for arg in &plan.args {
        match arg {
            PlannedCallArg::Expr { width, home, .. } => {
                flatten_action_arg_home(home, *width, &mut byte_homes);
            }
            PlannedCallArg::Existing(arg) => {
                flatten_action_arg_home(&arg.home, arg.width, &mut byte_homes);
            }
        }
    }
    let args = byte_homes
        .iter()
        .map(materialized_fixed_action_home_arg)
        .collect::<Vec<_>>();
    out.push(MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: plan.abi.library.clone(),
            additional_results: plan.abi.additional_results.clone(),
            params: byte_homes,
            result: (!plan.abi.additional_results.is_empty()).then(|| plan.abi.result.clone()).flatten(),
            clobbers: plan.abi.clobbers,
            preserves: plan.abi.preserves,
        },
        args,
        result: None,
        effects: plan.effects.clone(),
    });
    for result in plan.result.iter().chain(&plan.additional_results) {
        materialize_call_result(result.dst.clone(), result.width, result.home.clone(), out);
    }
}

fn materialized_fixed_action_home_arg(home: &MirArgHome) -> MirCallArg {
    let value = match home {
        MirArgHome::Reg(reg) => MirValue::Def(MirDef::Reg(*reg)),
        MirArgHome::FixedZeroPage(slot) => MirValue::PointerCell(MirMem::FixedZeroPage(*slot)),
        _ => unreachable!("validated canonical Action byte home"),
    };
    MirCallArg {
        value,
        width: MirWidth::Byte,
        home: home.clone(),
    }
}

fn raw_planned_call_arg(arg: &PlannedCallArg) -> MirCallArg {
    match arg {
        PlannedCallArg::Expr { width, home, .. } => MirCallArg {
            value: MirValue::ConstU8(0),
            width: *width,
            home: home.clone(),
        },
        PlannedCallArg::Existing(arg) => arg.clone(),
    }
}

fn direct_indexed_word_action_args_supported(
    args: &[PlannedCallArg],
    raw_args: &[MirCallArg],
) -> bool {
    if !canonical_action_arg_homes(raw_args) {
        return false;
    }
    let mut indexed_word_pairs = 0;
    for arg in args {
        match arg {
            PlannedCallArg::Expr {
                expr: CallArgExpr::IndexedWordLoad { .. },
                width: MirWidth::Word,
                home:
                    MirArgHome::RegisterPair {
                        lo: MirReg::A,
                        hi: MirReg::X,
                    },
            } => indexed_word_pairs += 1,
            PlannedCallArg::Existing(MirCallArg {
                value,
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::Y),
            }) if value_can_load_y_without_clobbering_ax(value) => {}
            PlannedCallArg::Existing(MirCallArg {
                width: MirWidth::Byte,
                home:
                    MirArgHome::FixedZeroPage(_)
                    | MirArgHome::Absolute(_)
                    | MirArgHome::StackFrame { .. },
                ..
            }) => {}
            _ => return false,
        }
    }
    indexed_word_pairs == 1
}

fn direct_indexed_byte_fixed_action_arg_count(
    args: &[PlannedCallArg],
    raw_args: &[MirCallArg],
) -> usize {
    direct_indexed_byte_fixed_action_args_supported(args, raw_args)
        .then(|| {
            args.iter()
                .filter(|arg| {
                    matches!(
                        arg,
                        PlannedCallArg::Expr {
                            expr: CallArgExpr::IndexedByteLoad { .. },
                            ..
                        }
                    )
                })
                .count()
        })
        .unwrap_or(0)
}

fn direct_indexed_byte_fixed_action_args_supported(
    args: &[PlannedCallArg],
    raw_args: &[MirCallArg],
) -> bool {
    if !canonical_action_arg_homes(raw_args) || args.len() < 2 {
        return false;
    }
    let Some(PlannedCallArg::Existing(MirCallArg {
        value: first_value,
        width: MirWidth::Word,
        home:
            MirArgHome::RegisterPair {
                lo: MirReg::A,
                hi: MirReg::X,
            },
    })) = args.first()
    else {
        return false;
    };
    if value_uses_temp(first_value) {
        return false;
    }

    let mut fixed_slots = BTreeSet::new();
    for arg in args.iter().skip(1) {
        let PlannedCallArg::Expr {
            expr: CallArgExpr::IndexedByteLoad { .. },
            width: MirWidth::Word,
            home: MirArgHome::BytePair { lo, hi },
        } = arg
        else {
            return false;
        };
        let homes = [&**lo, &**hi];
        for home in homes {
            match home {
                MirArgHome::Reg(MirReg::Y) => {}
                MirArgHome::FixedZeroPage(slot)
                    if !(POINTER_SCRATCH_LO..=POINTER_SCRATCH_LO.saturating_add(3))
                        .contains(&slot.0)
                        && fixed_slots.insert(slot.0) => {}
                _ => return false,
            }
        }
    }

    if !matches!(
        args.get(1),
        Some(PlannedCallArg::Expr {
            home: MirArgHome::BytePair { lo, hi },
            ..
        }) if matches!(&**lo, MirArgHome::Reg(MirReg::Y))
            && matches!(&**hi, MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)))
    ) {
        return false;
    }
    if value_reads_any_fixed_slot(first_value, &fixed_slots) {
        return false;
    }
    args.iter().skip(1).all(|arg| {
        let PlannedCallArg::Expr {
            expr: CallArgExpr::IndexedByteLoad { addr },
            ..
        } = arg
        else {
            return false;
        };
        indexed_byte_fixed_call_addr_supported(addr, &fixed_slots)
    })
}

fn indexed_byte_fixed_call_addr_supported(addr: &MirAddr, fixed_slots: &BTreeSet<u8>) -> bool {
    let Some(parts) = indexed_addr_parts(addr) else {
        return false;
    };
    parts.elem_size == 1
        && indexed_byte_call_base_supported(&parts.base)
        && indexed_byte_call_index_supported(&parts.index)
        && !value_reads_any_fixed_slot(&parts.base, fixed_slots)
        && !value_reads_any_fixed_slot(&parts.index, fixed_slots)
}

fn indexed_byte_call_base_supported(value: &MirValue) -> bool {
    match value {
        MirValue::StaticAddr(_) | MirValue::GlobalAddr(_) => true,
        MirValue::Word { lo, hi } => matches!(
            (&**lo, &**hi),
            (
                MirValue::StorageAddrByte { mem, byte: 0 },
                MirValue::StorageAddrByte {
                    mem: hi_mem,
                    byte: 1
                }
            ) if mem == hi_mem
                && matches!(
                    mem,
                    MirMem::Local { .. }
                        | MirMem::Param { .. }
                        | MirMem::Global { .. }
                        | MirMem::Static { .. }
                )
        ),
        _ => false,
    }
}

fn indexed_byte_call_index_supported(value: &MirValue) -> bool {
    match value {
        MirValue::ConstU8(_) | MirValue::ConstU16(_) => true,
        MirValue::PointerCell(
            MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Global { .. }
            | MirMem::Static { .. },
        ) => true,
        MirValue::Word { lo, hi } => {
            indexed_byte_call_index_supported(lo) && indexed_byte_call_index_supported(hi)
        }
        _ => false,
    }
}

fn value_reads_any_fixed_slot(value: &MirValue, slots: &BTreeSet<u8>) -> bool {
    slots
        .iter()
        .any(|slot| value_reads_mem(value, &MirMem::FixedZeroPage(MirFixedZpSlot(*slot))))
}

fn direct_two_word_arithmetic_action_args_supported(args: &[PlannedCallArg]) -> bool {
    direct_second_word_binary_action_args_supported(args)
        || direct_first_word_binary_action_args_supported(args)
}

fn direct_second_word_binary_action_args_supported(args: &[PlannedCallArg]) -> bool {
    let [first, second] = args else {
        return false;
    };
    let first_value = match first {
        PlannedCallArg::Expr {
            expr:
                CallArgExpr::Value {
                    value,
                    width: MirWidth::Word,
                },
            width: MirWidth::Word,
            home:
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
        }
        | PlannedCallArg::Existing(MirCallArg {
            value,
            width: MirWidth::Word,
            home:
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
        }) => value,
        _ => return false,
    };
    if word_value_overlaps_fixed_slot(first_value, MirFixedZpSlot(0xA3)) {
        return false;
    }
    let PlannedCallArg::Expr {
        expr,
        width: MirWidth::Word,
        home: MirArgHome::BytePair { lo, hi },
    } = second
    else {
        return false;
    };
    matches!(&**lo, MirArgHome::Reg(MirReg::Y))
        && matches!(&**hi, MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)))
        && direct_ya3_word_binary_parts(expr).is_some()
}

fn direct_first_word_binary_action_args_supported(args: &[PlannedCallArg]) -> bool {
    let [first, second] = args else {
        return false;
    };
    let PlannedCallArg::Expr {
        expr,
        width: MirWidth::Word,
        home:
            MirArgHome::RegisterPair {
                lo: MirReg::A,
                hi: MirReg::X,
            },
    } = first
    else {
        return false;
    };
    if direct_ya3_word_binary_parts(expr).is_none() {
        return false;
    }
    let second_home = match second {
        PlannedCallArg::Expr {
            expr:
                CallArgExpr::Value {
                    value: _,
                    width: MirWidth::Word,
                },
            width: MirWidth::Word,
            home,
        }
        | PlannedCallArg::Existing(MirCallArg {
            value: _,
            width: MirWidth::Word,
            home,
        }) => home,
        _ => return false,
    };
    matches!(
        second_home,
        MirArgHome::BytePair { lo, hi }
            if matches!(&**lo, MirArgHome::Reg(MirReg::Y))
                && matches!(&**hi, MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)))
    )
}

fn word_value_overlaps_fixed_slot(value: &MirValue, target: MirFixedZpSlot) -> bool {
    match value {
        MirValue::PointerCell(MirMem::FixedZeroPage(slot)) => {
            slot.0 == target.0 || slot.0.saturating_add(1) == target.0
        }
        MirValue::Word { lo, hi } => {
            value_reads_mem(lo, &MirMem::FixedZeroPage(target))
                || value_reads_mem(hi, &MirMem::FixedZeroPage(target))
        }
        _ => false,
    }
}

fn direct_ya3_word_binary_parts(
    expr: &CallArgExpr,
) -> Option<(MirBinaryOp, &CallArgExpr, &CallArgExpr)> {
    let CallArgExpr::Binary {
        op,
        left,
        right,
        width: MirWidth::Word,
    } = expr
    else {
        return None;
    };
    match op {
        MirBinaryOp::Add if call_arg_expr_constant(right).is_some() => Some((*op, left, right)),
        MirBinaryOp::Add if call_arg_expr_constant(left).is_some() => Some((*op, right, left)),
        MirBinaryOp::Sub if call_arg_expr_constant(right).is_some() => Some((*op, left, right)),
        _ => None,
    }
}

fn value_can_load_y_without_clobbering_ax(value: &MirValue) -> bool {
    matches!(
        value,
        MirValue::ConstU8(_)
            | MirValue::ConstU16(_)
            | MirValue::PointerCell(_)
            | MirValue::StorageAddrByte { .. }
            | MirValue::RoutineAddrByte { .. }
    )
}

fn materialize_direct_indexed_word_action_call(
    plan: &CallArgExprPlan,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    let target = materialize_call_target(plan.target.clone(), layout, out);
    for arg in &plan.args {
        if matches!(
            arg,
            PlannedCallArg::Existing(MirCallArg {
                home: MirArgHome::FixedZeroPage(_)
                    | MirArgHome::Absolute(_)
                    | MirArgHome::StackFrame { .. },
                ..
            })
        ) {
            materialize_planned_call_arg(arg, layout, helpers, binary_rhs_stats, out);
        }
    }
    for arg in &plan.args {
        if matches!(
            arg,
            PlannedCallArg::Expr {
                expr: CallArgExpr::IndexedWordLoad { .. },
                ..
            }
        ) {
            materialize_planned_call_arg(arg, layout, helpers, binary_rhs_stats, out);
        }
    }
    for arg in &plan.args {
        if matches!(
            arg,
            PlannedCallArg::Existing(MirCallArg {
                home: MirArgHome::Reg(MirReg::Y),
                ..
            })
        ) {
            materialize_planned_call_arg(arg, layout, helpers, binary_rhs_stats, out);
        }
    }
    out.push(MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: plan.abi.library.clone(),
            additional_results: plan.abi.additional_results.clone(),
            params: plan
                .args
                .iter()
                .flat_map(materialized_direct_indexed_word_action_args)
                .map(|arg| arg.home)
                .collect(),
            result: (!plan.abi.additional_results.is_empty()).then(|| plan.abi.result.clone()).flatten(),
            clobbers: plan.abi.clobbers,
            preserves: plan.abi.preserves,
        },
        args: plan
            .args
            .iter()
            .flat_map(materialized_direct_indexed_word_action_args)
            .collect(),
        result: None,
        effects: plan.effects.clone(),
    });
    for result in plan.result.iter().chain(&plan.additional_results) {
        materialize_call_result(result.dst.clone(), result.width, result.home.clone(), out);
    }
}

fn materialized_direct_indexed_word_action_args(arg: &PlannedCallArg) -> Vec<MirCallArg> {
    match arg {
        PlannedCallArg::Expr {
            expr: CallArgExpr::IndexedWordLoad { .. },
            width: MirWidth::Word,
            home:
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
        } => materialized_planned_call_args(arg),
        PlannedCallArg::Existing(MirCallArg {
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::Y),
            ..
        }) => vec![MirCallArg {
            value: MirValue::Def(MirDef::Reg(MirReg::Y)),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::Y),
        }],
        PlannedCallArg::Existing(MirCallArg {
            width: MirWidth::Byte,
            home: MirArgHome::FixedZeroPage(slot),
            ..
        }) => vec![MirCallArg {
            value: MirValue::PointerCell(MirMem::FixedZeroPage(*slot)),
            width: MirWidth::Byte,
            home: MirArgHome::FixedZeroPage(*slot),
        }],
        PlannedCallArg::Existing(MirCallArg {
            width: MirWidth::Byte,
            home: MirArgHome::Absolute(address),
            ..
        }) => vec![MirCallArg {
            value: MirValue::PointerCell(MirMem::Absolute(*address)),
            width: MirWidth::Byte,
            home: MirArgHome::Absolute(*address),
        }],
        PlannedCallArg::Existing(MirCallArg {
            width: MirWidth::Byte,
            home: MirArgHome::StackFrame { base, offset },
            ..
        }) => vec![MirCallArg {
            value: MirValue::PointerCell(MirMem::Absolute(base.saturating_add(*offset))),
            width: MirWidth::Byte,
            home: MirArgHome::StackFrame {
                base: *base,
                offset: *offset,
            },
        }],
        _ => Vec::new(),
    }
}

fn materialize_direct_two_word_arithmetic_action_call(
    plan: &CallArgExprPlan,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    let target = materialize_call_target(plan.target.clone(), layout, out);
    let [first, second] = plan.args.as_slice() else {
        unreachable!("direct word arithmetic requires two Action arguments")
    };
    if direct_second_word_binary_action_args_supported(&plan.args) {
        let PlannedCallArg::Expr { expr, .. } = second else {
            unreachable!("direct second-word arithmetic requires an expression")
        };
        let Some((op, left, right)) = direct_ya3_word_binary_parts(expr) else {
            unreachable!("direct second-word arithmetic was validated before materialization")
        };
        materialize_word_binary_to_ya3(op, left, right, layout, binary_rhs_stats, out);
        materialize_first_action_word_to_ax(first, layout, out);
    } else {
        let PlannedCallArg::Expr { expr, .. } = first else {
            unreachable!("direct first-word arithmetic requires an expression")
        };
        materialize_second_action_word_to_ya3(second, layout, out);
        materialize_expr_word_to_ax(expr, layout, helpers, binary_rhs_stats, out);
    }

    let args = vec![
        MirCallArg {
            value: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::A),
        },
        MirCallArg {
            value: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::X),
        },
        MirCallArg {
            value: MirValue::Def(MirDef::Reg(MirReg::Y)),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::Y),
        },
        MirCallArg {
            value: MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0xA3))),
            width: MirWidth::Byte,
            home: MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)),
        },
    ];
    out.push(MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: plan.abi.library.clone(),
            additional_results: plan.abi.additional_results.clone(),
            params: args.iter().map(|arg| arg.home.clone()).collect(),
            result: (!plan.abi.additional_results.is_empty()).then(|| plan.abi.result.clone()).flatten(),
            clobbers: plan.abi.clobbers,
            preserves: plan.abi.preserves,
        },
        args,
        result: None,
        effects: plan.effects.clone(),
    });
    for result in plan.result.iter().chain(&plan.additional_results) {
        materialize_call_result(result.dst.clone(), result.width, result.home.clone(), out);
    }
}

fn materialize_second_action_word_to_ya3(
    arg: &PlannedCallArg,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let (lo, hi) = match arg {
        PlannedCallArg::Expr { expr, .. } => {
            expr_word_byte_values(expr, layout).expect("validated second Action word argument")
        }
        PlannedCallArg::Existing(MirCallArg { value, .. }) => split_value(value.clone(), layout),
    };
    materialize_call_arg_to_reg(lo, MirReg::Y, out);
    materialize_call_arg_to_mem(hi, MirMem::FixedZeroPage(MirFixedZpSlot(0xA3)), out);
}

fn materialize_word_binary_to_ya3(
    op: MirBinaryOp,
    left: &CallArgExpr,
    right: &CallArgExpr,
    layout: &MaterializeLayout,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    let (left_lo, right_lo) =
        expr_binary_low_operands(left, right, layout).expect("validated word binary low operands");
    let (left_hi, right_hi) = expr_binary_high_operands(left, right, layout)
        .expect("validated word binary high operands");
    let right_lo = materialize_binary_rhs_to_fixed_scratch_avoiding(
        right_lo,
        0,
        &left_lo,
        &[3],
        layout,
        binary_rhs_stats,
        out,
    );
    materialize_call_arg_to_reg(left_lo, MirReg::A, out);
    out.push(MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: right_lo,
        width: MirWidth::Byte,
        carry_in: Some(match op {
            MirBinaryOp::Add => MirCarryIn::Clear,
            MirBinaryOp::Sub => MirCarryIn::Set,
            _ => unreachable!("direct Y:$A3 word arithmetic only supports add/sub"),
        }),
        carry_out: MirCarryOut::Produce,
    });
    out.push(MirOp::Move {
        dst: MirDef::Reg(MirReg::Y),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    let right_hi = materialize_binary_rhs_to_fixed_scratch_avoiding(
        right_hi,
        0,
        &left_hi,
        &[3],
        layout,
        binary_rhs_stats,
        out,
    );
    materialize_call_arg_to_reg(left_hi, MirReg::A, out);
    out.push(MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: right_hi,
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::FromPrevious),
        carry_out: MirCarryOut::Ignore,
    });
    materialize_call_arg_to_mem(
        MirValue::Def(MirDef::Reg(MirReg::A)),
        MirMem::FixedZeroPage(MirFixedZpSlot(0xA3)),
        out,
    );
}

fn materialize_first_action_word_to_ax(
    arg: &PlannedCallArg,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    match arg {
        PlannedCallArg::Expr { expr, .. } => {
            let (lo, hi) =
                expr_word_byte_values(expr, layout).expect("validated first Action word argument");
            materialize_call_arg_to_reg(hi, MirReg::X, out);
            materialize_call_arg_to_reg(lo, MirReg::A, out);
        }
        PlannedCallArg::Existing(MirCallArg { value, .. }) => {
            let (lo, hi) = split_value(value.clone(), layout);
            materialize_call_arg_to_reg(hi, MirReg::X, out);
            materialize_call_arg_to_reg(lo, MirReg::A, out);
        }
    }
}

fn planned_call_args_use_action_staging(args: &[PlannedCallArg]) -> bool {
    let raw = args
        .iter()
        .map(|arg| match arg {
            PlannedCallArg::Expr { width, home, .. } => MirCallArg {
                value: MirValue::ConstU8(0),
                width: *width,
                home: home.clone(),
            },
            PlannedCallArg::Existing(arg) => arg.clone(),
        })
        .collect::<Vec<_>>();
    let mut offset = 0u16;
    !call_arg_expr_register_homes_supported(&raw)
        && canonical_action_arg_homes(&raw)
        && args.iter().any(|arg| {
            matches!(
                arg,
                PlannedCallArg::Expr {
                    expr: CallArgExpr::PointerByteOffset { .. },
                    ..
                }
            )
        })
        && args.iter().all(|arg| match arg {
            PlannedCallArg::Expr {
                expr,
                width,
                home: _,
            } => {
                let supported = staged_action_expr_supported(expr, *width, offset);
                offset = offset.saturating_add(super::super::abi::action_arg_width_bytes(*width));
                supported
            }
            PlannedCallArg::Existing(_) => false,
        })
}

fn staged_action_expr_supported(expr: &CallArgExpr, width: MirWidth, offset: u16) -> bool {
    match (expr, width) {
        (CallArgExpr::Value { .. }, _) => true,
        (CallArgExpr::IndirectByteLoad { .. }, MirWidth::Byte) => true,
        (CallArgExpr::PointerByteOffset { .. }, MirWidth::Word) => true,
        (
            CallArgExpr::Binary {
                op: MirBinaryOp::Add | MirBinaryOp::Sub,
                left,
                right,
                width: MirWidth::Word,
            },
            MirWidth::Word,
        ) => {
            let (
                CallArgExpr::Value {
                    value: left_value, ..
                },
                CallArgExpr::Value {
                    value: right_value, ..
                },
            ) = (&**left, &**right)
            else {
                return false;
            };
            [
                return_slot_mem(offset),
                return_slot_mem(offset.saturating_add(1)),
            ]
            .iter()
            .all(|target| {
                !value_reads_mem(left_value, target) && !value_reads_mem(right_value, target)
            })
        }
        _ => false,
    }
}

fn materialize_staged_action_call_arg_expr_plan(
    plan: &CallArgExprPlan,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    let target = materialize_call_target(plan.target.clone(), layout, out);
    // $A0-$A2 are compiler staging here, not ABI shadow homes. The generated
    // call still names the canonical Action homes (A, X, Y, then $A3+), and
    // ordinary call lowering loads the register lanes immediately before it.
    let mut offset = 0u16;
    let mut byte_homes = Vec::new();
    for arg in &plan.args {
        let PlannedCallArg::Expr { expr, width, home } = arg else {
            unreachable!("staged Action call plans contain only expressions")
        };
        materialize_expr_to_action_staging(
            expr,
            *width,
            offset,
            layout,
            helpers,
            binary_rhs_stats,
            out,
        );
        flatten_action_arg_home(home, *width, &mut byte_homes);
        offset = offset.saturating_add(super::super::abi::action_arg_width_bytes(*width));
    }

    let args = byte_homes
        .iter()
        .enumerate()
        .map(|(offset, home)| MirCallArg {
            value: MirValue::PointerCell(return_slot_mem(offset as u16)),
            width: MirWidth::Byte,
            home: home.clone(),
        })
        .collect();
    out.push(MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: plan.abi.library.clone(),
            additional_results: plan.abi.additional_results.clone(),
            params: byte_homes,
            result: (!plan.abi.additional_results.is_empty()).then(|| plan.abi.result.clone()).flatten(),
            clobbers: plan.abi.clobbers,
            preserves: plan.abi.preserves,
        },
        args,
        result: None,
        effects: plan.effects.clone(),
    });
    for result in plan.result.iter().chain(&plan.additional_results) {
        materialize_call_result(result.dst.clone(), result.width, result.home.clone(), out);
    }
}

fn flatten_action_arg_home(home: &MirArgHome, width: MirWidth, out: &mut Vec<MirArgHome>) {
    match (home, width) {
        (MirArgHome::RegisterPair { lo, hi }, MirWidth::Word) => {
            out.push(MirArgHome::Reg(*lo));
            out.push(MirArgHome::Reg(*hi));
        }
        (MirArgHome::BytePair { lo, hi }, MirWidth::Word) => {
            out.push((**lo).clone());
            out.push((**hi).clone());
        }
        (MirArgHome::FixedZeroPage(slot), MirWidth::Word) => {
            out.push(MirArgHome::FixedZeroPage(*slot));
            out.push(MirArgHome::FixedZeroPage(MirFixedZpSlot(
                slot.0.saturating_add(1),
            )));
        }
        (_, MirWidth::Byte) => out.push(home.clone()),
        _ => unreachable!("canonical Action argument has a byte-addressable home"),
    }
}

fn materialize_expr_to_action_staging(
    expr: &CallArgExpr,
    width: MirWidth,
    offset: u16,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    match (expr, width) {
        (
            CallArgExpr::IndirectByteLoad {
                ptr,
                offset: load_offset,
            },
            MirWidth::Byte,
        ) => {
            out.push(MirOp::MaterializeAddress {
                consumer: DEFAULT_POINTER_PAIR,
                value: ptr.clone(),
            });
            out.push(MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                offset: *load_offset,
            });
            materialize_call_arg_to_mem(
                MirValue::Def(MirDef::Reg(MirReg::A)),
                return_slot_mem(offset),
                out,
            );
        }
        (
            CallArgExpr::PointerByteOffset {
                base,
                load_offset,
                first_op,
                tail,
            },
            MirWidth::Word,
        ) => {
            materialize_pointer_byte_offset_to_action_staging(
                base,
                *load_offset,
                *first_op,
                tail,
                offset,
                out,
            );
        }
        (
            CallArgExpr::Binary {
                op,
                left,
                right,
                width: MirWidth::Word,
            },
            MirWidth::Word,
        ) => {
            materialize_plain_word_binary_to_action_staging(
                *op,
                left,
                right,
                offset,
                layout,
                binary_rhs_stats,
                out,
            );
        }
        (_, MirWidth::Byte) => {
            materialize_expr_byte_to_reg(expr, MirReg::A, layout, binary_rhs_stats, out);
            materialize_call_arg_to_mem(
                MirValue::Def(MirDef::Reg(MirReg::A)),
                return_slot_mem(offset),
                out,
            );
        }
        (_, MirWidth::Word) => {
            materialize_expr_word_to_ax(expr, layout, helpers, binary_rhs_stats, out);
            materialize_call_arg_to_mem(
                MirValue::Def(MirDef::Reg(MirReg::A)),
                return_slot_mem(offset),
                out,
            );
            materialize_call_arg_to_mem(
                MirValue::Def(MirDef::Reg(MirReg::X)),
                return_slot_mem(offset.saturating_add(1)),
                out,
            );
        }
    }
}

fn materialize_pointer_byte_offset_to_action_staging(
    base: &MirValue,
    load_offset: u16,
    first_op: MirBinaryOp,
    tail: &[(MirBinaryOp, u8)],
    offset: u16,
    out: &mut Vec<MirOp>,
) {
    out.push(MirOp::MaterializeAddress {
        consumer: INDEX_POINTER_PAIR,
        value: base.clone(),
    });
    let accumulator = MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO));
    out.push(MirOp::OffsetPointerByIndirectByte {
        op: first_op,
        dst: accumulator.clone(),
        source: INDEX_POINTER_PAIR,
        offset: load_offset,
    });
    for (op, value) in tail {
        out.push(match op {
            MirBinaryOp::Add => MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Memory,
                mem: accumulator.clone(),
                value: MirValue::ConstU8(*value),
            },
            MirBinaryOp::Sub => MirOp::SubByteFromWordMem {
                mem: accumulator.clone(),
                value: MirValue::ConstU8(*value),
            },
            _ => unreachable!("pointer-byte offset tails only support add/sub"),
        });
    }
    materialize_call_arg_to_mem(
        MirValue::PointerCell(accumulator.clone()),
        return_slot_mem(offset),
        out,
    );
    materialize_call_arg_to_mem(
        MirValue::PointerCell(offset_mem(&accumulator, 1)),
        return_slot_mem(offset.saturating_add(1)),
        out,
    );
}

fn materialize_plain_word_binary_to_action_staging(
    op: MirBinaryOp,
    left: &CallArgExpr,
    right: &CallArgExpr,
    offset: u16,
    layout: &MaterializeLayout,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    let Some((left_lo, right_lo)) = expr_binary_low_operands(left, right, layout) else {
        return;
    };
    let Some((left_hi, right_hi)) = expr_binary_high_operands(left, right, layout) else {
        return;
    };
    let reserved_offsets = [offset, offset.saturating_add(1)];
    let right_lo = materialize_binary_rhs_to_fixed_scratch_avoiding(
        right_lo,
        0,
        &left_lo,
        &reserved_offsets,
        layout,
        binary_rhs_stats,
        out,
    );
    materialize_call_arg_to_reg(left_lo, MirReg::A, out);
    out.push(MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: right_lo,
        width: MirWidth::Byte,
        carry_in: Some(match op {
            MirBinaryOp::Add => MirCarryIn::Clear,
            MirBinaryOp::Sub => MirCarryIn::Set,
            _ => unreachable!("staged word expressions only support add/sub"),
        }),
        carry_out: MirCarryOut::Produce,
    });
    materialize_call_arg_to_mem(
        MirValue::Def(MirDef::Reg(MirReg::A)),
        return_slot_mem(offset),
        out,
    );
    let right_hi = materialize_binary_rhs_to_fixed_scratch_avoiding(
        right_hi,
        0,
        &left_hi,
        &reserved_offsets,
        layout,
        binary_rhs_stats,
        out,
    );
    materialize_call_arg_to_reg(left_hi, MirReg::A, out);
    out.push(MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: right_hi,
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::FromPrevious),
        carry_out: MirCarryOut::Ignore,
    });
    materialize_call_arg_to_mem(
        MirValue::Def(MirDef::Reg(MirReg::A)),
        return_slot_mem(offset.saturating_add(1)),
        out,
    );
}

fn planned_call_arg_reg_home(arg: &PlannedCallArg) -> Option<MirReg> {
    match arg {
        PlannedCallArg::Expr {
            home: MirArgHome::Reg(reg),
            ..
        }
        | PlannedCallArg::Existing(MirCallArg {
            home: MirArgHome::Reg(reg),
            ..
        }) => Some(*reg),
        _ => None,
    }
}

fn materialize_planned_call_arg(
    arg: &PlannedCallArg,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    match arg {
        PlannedCallArg::Expr {
            expr,
            width: MirWidth::Byte,
            home: MirArgHome::Reg(reg),
        } => materialize_expr_byte_to_reg(expr, *reg, layout, binary_rhs_stats, out),
        PlannedCallArg::Expr {
            expr,
            width: MirWidth::Word,
            home:
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
        } => materialize_expr_word_to_ax(expr, layout, helpers, binary_rhs_stats, out),
        PlannedCallArg::Existing(arg) => materialize_call_arg(arg, out),
        PlannedCallArg::Expr { .. } => {}
    }
}

fn materialize_expr_byte_to_reg(
    expr: &CallArgExpr,
    reg: MirReg,
    layout: &MaterializeLayout,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    match expr {
        CallArgExpr::IndirectByteLoad { ptr, offset } => {
            out.push(MirOp::MaterializeAddress {
                consumer: DEFAULT_POINTER_PAIR,
                value: ptr.clone(),
            });
            out.push(MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                offset: *offset,
            });
            if reg != MirReg::A {
                materialize_call_arg_to_reg(MirValue::Def(MirDef::Reg(MirReg::A)), reg, out);
            }
        }
        expr @ CallArgExpr::Binary {
            op,
            left,
            right,
            width,
        } if matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub) => {
            if *width == MirWidth::Byte
                && (matches!(&**left, CallArgExpr::Binary { .. })
                    || matches!(&**right, CallArgExpr::Binary { .. }))
                && let Some((initial, tail)) = linear_byte_expr_parts(expr, layout)
            {
                materialize_call_arg_to_reg(initial, MirReg::A, out);
                for (op, right) in tail {
                    out.push(MirOp::Binary {
                        op,
                        dst: MirDef::Reg(MirReg::A),
                        left: MirValue::Def(MirDef::Reg(MirReg::A)),
                        right,
                        width: MirWidth::Byte,
                        carry_in: Some(match op {
                            MirBinaryOp::Add => MirCarryIn::Clear,
                            MirBinaryOp::Sub => MirCarryIn::Set,
                            _ => unreachable!("linear byte expressions only support add/sub"),
                        }),
                        carry_out: MirCarryOut::Ignore,
                    });
                }
                if reg != MirReg::A {
                    materialize_call_arg_to_reg(MirValue::Def(MirDef::Reg(MirReg::A)), reg, out);
                }
                return;
            }
            let Some((left, right)) = expr_binary_low_operands(left, right, layout) else {
                return;
            };
            let right = materialize_binary_rhs_to_fixed_scratch_avoiding(
                right,
                0,
                &left,
                &[],
                layout,
                binary_rhs_stats,
                out,
            );
            materialize_call_arg_to_reg(left, MirReg::A, out);
            out.push(MirOp::Binary {
                op: *op,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right,
                width: MirWidth::Byte,
                carry_in: Some(match op {
                    MirBinaryOp::Add => MirCarryIn::Clear,
                    MirBinaryOp::Sub => MirCarryIn::Set,
                    _ => unreachable!(),
                }),
                carry_out: if matches!(width, MirWidth::Word) {
                    MirCarryOut::Produce
                } else {
                    MirCarryOut::Ignore
                },
            });
            if reg != MirReg::A {
                materialize_call_arg_to_reg(MirValue::Def(MirDef::Reg(MirReg::A)), reg, out);
            }
        }
        _ => {
            let Some(value) = expr_low_value(expr, layout) else {
                return;
            };
            materialize_call_arg_to_reg(value, reg, out);
        }
    }
}

fn pure_ax_byte_schedule_supported(args: &[PlannedCallArg], layout: &MaterializeLayout) -> bool {
    let [first, second] = args else {
        return false;
    };
    let (
        PlannedCallArg::Expr {
            expr: first_expr,
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::A),
        },
        PlannedCallArg::Expr {
            expr: second_expr,
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::X),
        },
    ) = (first, second)
    else {
        return false;
    };
    linear_byte_expr_parts(first_expr, layout).is_some()
        && linear_byte_expr_parts(second_expr, layout).is_some()
}

fn linear_byte_expr_parts(
    expr: &CallArgExpr,
    layout: &MaterializeLayout,
) -> Option<(MirValue, Vec<(MirBinaryOp, MirValue)>)> {
    match expr {
        CallArgExpr::Binary {
            op: op @ (MirBinaryOp::Add | MirBinaryOp::Sub),
            left,
            right,
            width: MirWidth::Byte,
        } => {
            let (initial, mut tail) = linear_byte_expr_parts(left, layout)?;
            tail.push((*op, stable_byte_expr_leaf(right, layout)?));
            Some((initial, tail))
        }
        _ => Some((stable_byte_expr_leaf(expr, layout)?, Vec::new())),
    }
}

fn stable_byte_expr_leaf(expr: &CallArgExpr, layout: &MaterializeLayout) -> Option<MirValue> {
    let CallArgExpr::Value {
        value,
        width: MirWidth::Byte,
    } = expr
    else {
        return None;
    };
    match value {
        MirValue::ConstU8(_) => Some(value.clone()),
        MirValue::PointerCell(mem) if layout.mem_allows_pure_read_reordering(mem) => {
            Some(value.clone())
        }
        _ => None,
    }
}

fn materialize_expr_word_to_ax(
    expr: &CallArgExpr,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    match expr {
        CallArgExpr::PointerByteOffset {
            base,
            load_offset,
            first_op,
            tail,
        } => {
            materialize_pointer_byte_offset_to_action_staging(
                base,
                *load_offset,
                *first_op,
                tail,
                0,
                out,
            );
            materialize_call_arg_to_reg(MirValue::PointerCell(return_slot_mem(1)), MirReg::X, out);
            materialize_call_arg_to_reg(MirValue::PointerCell(return_slot_mem(0)), MirReg::A, out);
        }
        CallArgExpr::IndexedWordLoad { addr } => {
            let Some(parts) = indexed_addr_parts(addr) else {
                return;
            };
            materialize_indexed_address_for_consumer(
                parts.clone(),
                DEFAULT_POINTER_PAIR,
                layout,
                None,
                out,
            );
            out.push(MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                offset: parts.offset.saturating_add(1),
            });
            out.push(MirOp::Move {
                dst: MirDef::Reg(MirReg::X),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            });
            out.push(MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                offset: parts.offset,
            });
        }
        expr @ CallArgExpr::Binary {
            width: MirWidth::Word,
            ..
        } if indexed_word_const_binary_parts(expr).is_some() => {
            let Some((addr, constant, op)) = indexed_word_const_binary_parts(expr) else {
                return;
            };
            materialize_indexed_word_const_binary_to_ax(addr, constant, op, layout, out);
        }
        CallArgExpr::Binary {
            op: MirBinaryOp::Mul,
            left,
            right,
            width: MirWidth::Byte,
        } => {
            helpers.push(MirRuntimeHelper::Mul);
            materialize_byte_mul_expr_to_ax(left, right, layout, binary_rhs_stats, out);
        }
        CallArgExpr::Binary {
            op,
            left,
            right,
            width: MirWidth::Word,
        } if matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub) => {
            let Some((left_lo, right_lo)) = expr_binary_low_operands(left, right, layout) else {
                return;
            };
            let Some((left_hi, right_hi)) = expr_binary_high_operands(left, right, layout) else {
                return;
            };
            let right_lo = materialize_binary_rhs_to_fixed_scratch_avoiding(
                right_lo,
                1,
                &left_lo,
                &[0],
                layout,
                binary_rhs_stats,
                out,
            );
            materialize_call_arg_to_reg(left_lo, MirReg::A, out);
            out.push(MirOp::Binary {
                op: *op,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: right_lo,
                width: MirWidth::Byte,
                carry_in: Some(match op {
                    MirBinaryOp::Add => MirCarryIn::Clear,
                    MirBinaryOp::Sub => MirCarryIn::Set,
                    _ => unreachable!(),
                }),
                carry_out: MirCarryOut::Produce,
            });
            out.push(MirOp::Store {
                dst: MirAddr::Direct(return_slot_mem(0)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            });
            let right_hi = materialize_binary_rhs_to_fixed_scratch_avoiding(
                right_hi,
                1,
                &left_hi,
                &[0],
                layout,
                binary_rhs_stats,
                out,
            );
            materialize_call_arg_to_reg(left_hi, MirReg::A, out);
            out.push(MirOp::Binary {
                op: *op,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: right_hi,
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            });
            out.push(MirOp::Move {
                dst: MirDef::Reg(MirReg::X),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            });
            materialize_call_arg_to_reg(MirValue::PointerCell(return_slot_mem(0)), MirReg::A, out);
        }
        _ => {
            let Some((lo, hi)) = expr_word_byte_values(expr, layout) else {
                return;
            };
            materialize_call_arg_to_reg(hi, MirReg::X, out);
            materialize_call_arg_to_reg(lo, MirReg::A, out);
        }
    }
}

fn materialize_indexed_word_const_binary_to_ax(
    addr: &MirAddr,
    constant: u16,
    op: MirBinaryOp,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let Some(parts) = indexed_addr_parts(addr) else {
        return;
    };
    materialize_indexed_address_for_consumer(
        parts.clone(),
        DEFAULT_POINTER_PAIR,
        layout,
        None,
        out,
    );
    out.push(MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset: parts.offset,
    });
    out.push(MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(constant as u8),
        width: MirWidth::Byte,
        carry_in: Some(match op {
            MirBinaryOp::Add => MirCarryIn::Clear,
            MirBinaryOp::Sub => MirCarryIn::Set,
            _ => unreachable!("indexed word constant arithmetic only supports add/sub"),
        }),
        carry_out: MirCarryOut::Produce,
    });
    out.push(MirOp::Store {
        dst: MirAddr::Direct(return_slot_mem(0)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    out.push(MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset: parts.offset.saturating_add(1),
    });
    out.push(MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8((constant >> 8) as u8),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::FromPrevious),
        carry_out: MirCarryOut::Ignore,
    });
    out.push(MirOp::Move {
        dst: MirDef::Reg(MirReg::X),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    materialize_call_arg_to_reg(MirValue::PointerCell(return_slot_mem(0)), MirReg::A, out);
}

fn materialize_byte_mul_expr_to_ax(
    left: &CallArgExpr,
    right: &CallArgExpr,
    layout: &MaterializeLayout,
    binary_rhs_stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) {
    let left_scratch = return_slot_mem(4);
    materialize_expr_byte_to_reg(left, MirReg::A, layout, binary_rhs_stats, out);
    out.push(MirOp::Store {
        dst: MirAddr::Direct(left_scratch.clone()),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    materialize_expr_byte_to_reg(right, MirReg::A, layout, binary_rhs_stats, out);
    out.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84))),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    out.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x85))),
        src: MirValue::ConstU8(0),
        width: MirWidth::Byte,
    });
    materialize_call_arg_to_reg(MirValue::PointerCell(left_scratch), MirReg::A, out);
    out.push(MirOp::Move {
        dst: MirDef::Reg(MirReg::X),
        src: MirValue::ConstU8(0),
        width: MirWidth::Byte,
    });
    out.push(MirOp::RuntimeHelper {
        factor: None,
        additional_results: Vec::new(),
        helper: MirRuntimeHelper::Mul,
        args: super::helper_args(&MirRuntimeHelper::Mul),
        result: None,
        effects: helper_effects(&MirRuntimeHelper::Mul),
    });
}

fn materialize_binary_rhs_to_fixed_scratch_avoiding(
    value: MirValue,
    preferred_scratch_offset: u16,
    left: &MirValue,
    reserved_offsets: &[u16],
    layout: &MaterializeLayout,
    stats: &mut BinaryRhsLaneStats,
    out: &mut Vec<MirOp>,
) -> MirValue {
    let MirValue::PointerCell(mem) = value else {
        return value;
    };
    stats.candidates += 1;
    if reserved_offsets
        .iter()
        .any(|offset| mem == return_slot_mem(*offset))
    {
        stats.blocked_overlap += 1;
    } else if layout.mem_allows_deferred_direct_read(&mem) {
        stats.selected += 1;
        return MirValue::PointerCell(mem);
    } else {
        stats.blocked_nonordinary += 1;
    }
    let scratch_offset =
        binary_rhs_scratch_offset(preferred_scratch_offset, left, reserved_offsets);
    let scratch = return_slot_mem(scratch_offset);
    materialize_call_arg_to_mem(MirValue::PointerCell(mem), scratch.clone(), out);
    MirValue::PointerCell(scratch)
}

fn binary_rhs_scratch_offset(preferred: u16, left: &MirValue, reserved_offsets: &[u16]) -> u16 {
    [preferred, 0, 1, 2, 3]
        .into_iter()
        .find(|offset| {
            !reserved_offsets.contains(offset) && !value_reads_mem(left, &return_slot_mem(*offset))
        })
        .unwrap_or(preferred)
}

fn value_reads_mem(value: &MirValue, mem: &MirMem) -> bool {
    match value {
        MirValue::PointerCell(source) => source == mem,
        MirValue::Word { lo, hi } => value_reads_mem(lo, mem) || value_reads_mem(hi, mem),
        MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::Def(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => false,
    }
}

fn expr_binary_low_operands(
    left: &CallArgExpr,
    right: &CallArgExpr,
    layout: &MaterializeLayout,
) -> Option<(MirValue, MirValue)> {
    Some((
        expr_low_value(left, layout)?,
        expr_low_value(right, layout)?,
    ))
}

fn expr_binary_high_operands(
    left: &CallArgExpr,
    right: &CallArgExpr,
    layout: &MaterializeLayout,
) -> Option<(MirValue, MirValue)> {
    Some((
        expr_high_value(left, layout)?,
        expr_high_value(right, layout)?,
    ))
}

fn expr_word_byte_values(
    expr: &CallArgExpr,
    layout: &MaterializeLayout,
) -> Option<(MirValue, MirValue)> {
    match expr {
        CallArgExpr::Value { value, width } | CallArgExpr::AddressValue { value, width } => {
            match width {
                MirWidth::Byte => Some((value.clone(), MirValue::ConstU8(0))),
                MirWidth::Word => Some(split_value(value.clone(), layout)),
            }
        }
        CallArgExpr::IndirectByteLoad { .. }
        | CallArgExpr::PointerByteOffset { .. }
        | CallArgExpr::IndexedByteLoad { .. }
        | CallArgExpr::IndexedWordLoad { .. } => None,
        CallArgExpr::Binary { .. } => None,
    }
}

fn expr_low_value(expr: &CallArgExpr, layout: &MaterializeLayout) -> Option<MirValue> {
    expr_word_byte_values(expr, layout).map(|(lo, _)| lo)
}

fn expr_high_value(expr: &CallArgExpr, layout: &MaterializeLayout) -> Option<MirValue> {
    expr_word_byte_values(expr, layout).map(|(_, hi)| hi)
}

fn materialized_planned_call_args(arg: &PlannedCallArg) -> Vec<MirCallArg> {
    match arg {
        PlannedCallArg::Expr {
            width: MirWidth::Byte,
            home: MirArgHome::Reg(reg),
            ..
        } => vec![MirCallArg {
            value: MirValue::Def(MirDef::Reg(*reg)),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(*reg),
        }],
        PlannedCallArg::Expr {
            width: MirWidth::Word,
            home:
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
            ..
        } => vec![
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::A),
            },
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::X),
            },
        ],
        PlannedCallArg::Existing(arg) => vec![materialized_call_arg_summary(arg)],
        PlannedCallArg::Expr { .. } => Vec::new(),
    }
}

fn materialized_planned_call_homes(arg: &PlannedCallArg) -> Vec<MirArgHome> {
    materialized_planned_call_args(arg)
        .into_iter()
        .map(|arg| arg.home)
        .collect()
}

fn value_as_temp(value: &MirValue) -> Option<MirTempId> {
    match value {
        MirValue::Def(MirDef::VTemp(temp)) => Some(*temp),
        _ => None,
    }
}

fn call_arg_expr_temp(value: &MirValue, width: MirWidth) -> Option<MirTempId> {
    match (value, width) {
        (MirValue::Def(MirDef::VTemp(temp)), _) => Some(*temp),
        (MirValue::Def(MirDef::VTempByte { id, byte: 0 }), MirWidth::Byte) => Some(*id),
        (MirValue::Word { lo, hi }, MirWidth::Word) if matches!(&**hi, MirValue::ConstU8(0)) => {
            value_as_temp(lo)
        }
        _ => None,
    }
}

fn value_uses_collected_temp(value: &MirValue, exprs: &BTreeMap<MirTempId, CallArgExpr>) -> bool {
    exprs
        .keys()
        .any(|temp| count_temp_uses_in_value(value, *temp) > 0)
}

fn call_target_uses_collected_temp(
    target: &MirCallTarget,
    exprs: &BTreeMap<MirTempId, CallArgExpr>,
) -> bool {
    exprs.keys().any(|temp| {
        let mut count = 0;
        count_call_target_temp_uses(target, *temp, &mut count);
        count > 0
    })
}

fn count_temp_uses_in_value(value: &MirValue, temp: MirTempId) -> usize {
    let mut count = 0;
    count_value_temp_uses(value, temp, &mut count);
    count
}

pub(in crate::mir6502) fn call_arg_producer_rewrite_candidate(
    ops: &[MirOp],
    index: usize,
) -> Option<CallArgProducerRewriteCandidate> {
    let mut producers = Vec::new();
    let mut cursor = index;
    while let Some((temp, value)) = call_arg_producer_value(ops.get(cursor)?) {
        if producers
            .iter()
            .any(|producer: &(MirTempId, MirValue, usize)| op_uses_temp(&ops[cursor], producer.0))
        {
            return None;
        }
        producers.push((temp, value, cursor));
        cursor += 1;
    }
    if producers.is_empty() {
        return None;
    }

    let MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result,
        effects,
    } = ops.get(cursor)?
    else {
        return None;
    };

    for (temp, _, producer_index) in &producers {
        if ops[producer_index.saturating_add(1)..cursor]
            .iter()
            .any(|op| op_uses_temp(op, *temp))
        {
            return None;
        }
        let mut call_uses = 0usize;
        count_call_target_temp_uses(target, *temp, &mut call_uses);
        for arg in args {
            count_value_temp_uses(&arg.value, *temp, &mut call_uses);
        }
        if call_uses != 1 {
            return None;
        }
    }

    if producers.iter().any(|(_, value, _)| value_overlaps_call_setup(value, args, target)) {
        return None;
    }

    let mut rewritten_target = target.clone();
    let mut rewritten_args = args.clone();
    for (temp, replacement, _) in &producers {
        rewritten_target = replace_call_target_temp(rewritten_target, *temp, replacement);
        for arg in &mut rewritten_args {
            arg.value = replace_temp_value(arg.value.clone(), *temp, replacement);
        }
    }

    Some(CallArgProducerRewriteCandidate {
        consumed: cursor + 1 - index,
        temps: producers.iter().map(|(temp, _, _)| *temp).collect(),
        replacement: MirOp::Call {
            additional_results: additional_results.clone(),
            target: rewritten_target,
            abi: abi.clone(),
            args: rewritten_args,
            result: result.clone(),
            effects: effects.clone(),
        },
    })
}

fn replace_call_target_temp(
    target: MirCallTarget,
    temp: MirTempId,
    replacement: &MirValue,
) -> MirCallTarget {
    match target {
        MirCallTarget::Indirect { target, width } => MirCallTarget::Indirect {
            target: replace_temp_value(target, temp, replacement),
            width,
        },
        other => other,
    }
}

/// Plain values go through materialize_call, which stores the fixed tail
/// and loads A/X/Y directly for both library and user routines. Match
/// adjacent producers in argument order.
/// A repeated argument can share one producer even when folding is blocked.
pub(in crate::mir6502) fn direct_action_call_setup(before: &[MirOp], call: &MirOp) -> bool {
    let MirOp::Call {
        target: MirCallTarget::Routine(_),
        args,
        ..
    } = call
    else {
        return false;
    };
    if !canonical_action_arg_homes(args) {
        return false;
    }
    let mut producers = before.iter().rev().map_while(call_arg_producer_value);
    let mut previous = None;
    args.iter().rev().all(|arg| match arg.value {
        MirValue::ConstU8(_) | MirValue::ConstU16(_) => true,
        MirValue::Def(MirDef::VTemp(temp)) => {
            if previous != Some(temp) {
                previous = producers.next().map(|(id, _)| id);
            }
            previous == Some(temp)
        }
        _ => false,
    })
}

fn call_arg_producer_value(op: &MirOp) -> Option<(MirTempId, MirValue)> {
    match op {
        MirOp::LoadImm { dst, value, width } => {
            let temp = split_def_as_temp(dst)?;
            let value = match width {
                MirWidth::Byte => MirValue::ConstU8(*value as u8),
                MirWidth::Word => MirValue::ConstU16(*value),
            };
            Some((temp, value))
        }
        MirOp::Load {
            dst,
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Some((split_def_as_temp(dst)?, MirValue::PointerCell(mem.clone()))),
        MirOp::Load {
            dst,
            src: MirAddr::Direct(mem),
            width: MirWidth::Word,
        } => Some((split_def_as_temp(dst)?, pointer_value_from_mem(mem))),
        MirOp::LeaAddr {
            dst,
            target,
            width: MirWidth::Word,
        } => Some((split_def_as_temp(dst)?, storage_address_value(target))),
        MirOp::Move { dst, src, .. } if !value_uses_temp(src) => {
            Some((split_def_as_temp(dst)?, src.clone()))
        }
        _ => None,
    }
}

pub(in crate::mir6502) fn discover_param_home_consumers(
    routine: &MirRoutine,
    context: &PreHomeRewriteContext<'_, '_>,
) -> Vec<MirRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            if let Some(plan) =
                resident_parameter_uses_plan(routine, block.id, &block.ops, index, context)
            {
                plans.push(plan);
            }
            if let Some(plan) = param_word_store_consumer_plan(block.id, &block.ops, index, context)
            {
                plans.push(plan);
            }
            if let Some(plan) = param_call_target_plan(routine, block.id, &block.ops, index, context) {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn param_home_consumer_rank(routine: &MirRoutine) -> usize {
    routine
        .blocks
        .iter()
        .flat_map(|block| &block.ops)
        .map(|op| match op {
            MirOp::Load {
                src: MirAddr::Direct(MirMem::Param { .. }),
                width: MirWidth::Word,
                ..
            } => 1,
            MirOp::Call { target, args, .. } => {
                let target_count = match target {
                    MirCallTarget::Indirect { target, .. } => value_param_home_count(target),
                    _ => 0,
                };
                target_count + if routine.frame.parameter_homes.is_some() {
                    args.iter().map(|a| value_param_home_count(&a.value)).sum::<usize>()
                } else { 0 }
            },
            _ => 0,
        })
        .sum()
}

fn value_param_home_count(value: &MirValue) -> usize {
    match value {
        MirValue::PointerCell(MirMem::Param { .. }) => 1,
        MirValue::Word { lo, hi } => value_param_home_count(lo) + value_param_home_count(hi),
        _ => 0,
    }
}

/// Share a bound parameter value between address consumers and the terminal
/// call. Use the existing definition witness and alias queries; defer only
/// private home reads, leaving every pointee read in its original position.
fn resident_parameter_uses_plan(
    routine: &MirRoutine,
    block: MirBlockId,
    ops: &[MirOp],
    index: usize,
    context: &PreHomeRewriteContext<'_, '_>,
) -> Option<MirRewritePlan> {
    routine.frame.parameter_handoff.as_ref()?;
    let MirOp::Load {
        dst: MirDef::VTemp(temp),
        src: MirAddr::Direct(mem @ MirMem::Param { id, offset: 0 }),
        width: MirWidth::Word,
    } = ops.get(index)?
    else {
        return None;
    };
    routine.frame.parameter_pointer_pair(*id)?;
    let source_site = MirSite::Op {
        block,
        op_index: index,
    };
    let definitions = context.temp_definitions(*temp);
    if definitions.len() != 2
        || definitions.iter().any(|d| d.site != source_site)
        || definitions[0].lane.byte != 0
        || definitions[1].lane.byte != 1
    {
        return None;
    }
    let uses = context.temp_uses(*temp);
    let mut end = index;
    let mut has_pointer_read = false;
    for usage in &uses {
        let MirSite::Op {
            block: use_block,
            op_index,
        } = usage.site
        else {
            return None;
        };
        if use_block != block || op_index <= index {
            return None;
        }
        match &ops[op_index] {
            MirOp::Load {
                src:
                    MirAddr::Deref {
                        ptr: MirValue::Def(MirDef::VTemp(t)),
                        ..
                    },
                width: MirWidth::Byte,
                ..
            } if t == temp && routine.frame.parameter_pointer_pair(*id).is_some() => {
                has_pointer_read = true;
            }
            MirOp::Call {
                target: MirCallTarget::Routine(_),
                ..
            } if op_index + 1 == ops.len() => {}
            _ => return None,
        }
        end = end.max(op_index);
    }
    if !has_pointer_read
        || !matches!(ops.get(end), Some(MirOp::Call { .. }))
        || end == index
        || end - index > crate::mir6502::analysis::argument_staging::MAX_SETUP_OPS
    {
        return None;
    }
    if ops[index + 1..end]
        .iter()
        .any(|op| op_may_write_mem(op, mem) || op_may_write_mem(op, &offset_mem(mem, 1)))
    {
        return None;
    }
    let value = pointer_value_from_mem(mem);
    let mut replacement = ops[index + 1..=end].to_vec();
    for op in &mut replacement {
        super::temps::replace_op_temp_values(op, *temp, &value);
        if let MirOp::Call { args, .. } = op {
            for arg in args {
                arg.value = resolve_bound_parameter_value(&arg.value, &routine.frame);
            }
        }
    }
    let definitions = crate::mir6502::rewrite::pilots::prove_removed_window_definitions(
        block,
        ops,
        index,
        end + 1,
        &replacement,
        context,
    )?;
    Some(MirRewritePlan {
        generation: context.generation(),
        block,
        range: index..end + 1,
        replacement,
        removed_defs: definitions
            .into_iter()
            .map(|definition| MirRemovedDefinition { definition })
            .collect(),
        exit_effect_delta: MirEffectDelta::MaterializedCallArguments,
        change_set: MirChangeSet::prehome_operation_change(),
        stat: "resident-param-consumers",
        observations: Vec::new(),
        family_priority: 0,
        estimated_byte_saving: 1,
        estimated_cycle_saving: 1,
    })
}

fn param_word_store_consumer_plan(
    block: MirBlockId,
    ops: &[MirOp],
    index: usize,
    context: &PreHomeRewriteContext<'_, '_>,
) -> Option<MirRewritePlan> {
    let MirOp::Load {
        dst,
        src: MirAddr::Direct(src @ MirMem::Param { .. }),
        width: MirWidth::Word,
    } = ops.get(index)?
    else {
        return None;
    };
    let MirOp::Store {
        dst: MirAddr::Direct(store_dst),
        src: MirValue::Def(store_src),
        width: MirWidth::Word,
    } = ops.get(index + 1)?
    else {
        return None;
    };
    if store_src != dst {
        return None;
    }
    let point = context.point(MirSite::Op {
        block,
        op_index: index,
    });
    let MirProof::Proven(lo) =
        context.parameter_register_at(MirParamHomeByte::from_mem(src)?, point)
    else {
        return None;
    };
    let MirProof::Proven(hi) =
        context.parameter_register_at(MirParamHomeByte::from_mem(&offset_mem(src, 1))?, point)
    else {
        return None;
    };
    let replacement = vec![
        MirOp::Store {
            dst: MirAddr::Direct(store_dst.clone()),
            src: MirValue::Def(MirDef::Reg(lo)),
            width: MirWidth::Byte,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(MirDef::Reg(hi)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(offset_mem(store_dst, 1)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];
    let definitions = crate::mir6502::rewrite::pilots::prove_removed_window_definitions(
        block,
        ops,
        index,
        index + 2,
        &replacement,
        context,
    )?;
    Some(MirRewritePlan {
        generation: context.generation(),
        block,
        range: index..index + 2,
        replacement,
        removed_defs: definitions
            .into_iter()
            .map(|definition| MirRemovedDefinition { definition })
            .collect(),
        exit_effect_delta: MirEffectDelta::MaterializedStoreConsumer,
        change_set: MirChangeSet::prehome_operation_change(),
        stat: "param-word-store-consumer",
        observations: Vec::new(),
        family_priority: 0,
        estimated_byte_saving: 1,
        estimated_cycle_saving: 1,
    })
}

fn param_call_target_plan(
    routine: &MirRoutine,
    block: MirBlockId,
    ops: &[MirOp],
    index: usize,
    context: &PreHomeRewriteContext<'_, '_>,
) -> Option<MirRewritePlan> {
    let MirOp::Call { target, args, .. } = ops.get(index)? else {
        return None;
    };
    let point = context.point(MirSite::Op {
        block,
        op_index: index,
    });
    let mut replacement = ops[index].clone();
    let MirOp::Call {
        target: new_target,
        args: new_args,
        ..
    } = &mut replacement
    else {
        unreachable!()
    };
    if let MirCallTarget::Indirect { target, width } = target {
        *new_target = MirCallTarget::Indirect {
            target: rewrite_param_value_from_context(target, point, context),
            width: *width,
        };
    }
    // A bound parameter's physical memory identity is authoritative. Sharing
    // it here lets ordinary call transfer lowering recognize an identity copy.
    // Register lanes remain logical until availability proves their actual use.
    for (old, new) in args.iter().zip(new_args) {
        new.value = resolve_bound_parameter_value(&old.value, &routine.frame);
    }
    if replacement == ops[index] {
        return None;
    }
    Some(MirRewritePlan {
        generation: context.generation(),
        block,
        range: index..index + 1,
        replacement: vec![replacement],
        removed_defs: Vec::new(),
        exit_effect_delta: MirEffectDelta::MaterializedCallArguments,
        change_set: MirChangeSet::prehome_operation_change(),
        stat: if routine.frame.parameter_homes.is_some() {
            "param-call-home-forward"
        } else {
            "param-call-target-forward"
        },
        observations: Vec::new(),
        family_priority: 1,
        estimated_byte_saving: 1,
        estimated_cycle_saving: 1,
    })
}

fn resolve_bound_parameter_value(value: &MirValue, frame: &MirFrame) -> MirValue {
    match value {
        MirValue::PointerCell(MirMem::Param { id, offset }) => {
            match frame.parameter_lane(*id, *offset) {
                Some(MirParamLane::ZeroPage(slot)) => {
                    MirValue::PointerCell(MirMem::FixedZeroPage(slot))
                }
                _ => value.clone(),
            }
        }
        MirValue::Word { lo, hi } => MirValue::Word {
            lo: Box::new(resolve_bound_parameter_value(lo, frame)),
            hi: Box::new(resolve_bound_parameter_value(hi, frame)),
        },
        _ => value.clone(),
    }
}

fn rewrite_param_value_from_context(
    value: &MirValue,
    point: crate::mir6502::analysis::sites::MirProgramPoint,
    context: &PreHomeRewriteContext<'_, '_>,
) -> MirValue {
    match value {
        MirValue::PointerCell(mem @ MirMem::Param { .. }) => {
            match context.parameter_register_at(
                MirParamHomeByte::from_mem(mem).expect("parameter home"),
                point,
            ) {
                MirProof::Proven(reg) => MirValue::Def(MirDef::Reg(reg)),
                MirProof::Blocked(_) => value.clone(),
            }
        }
        MirValue::Word { lo, hi } => MirValue::Word {
            lo: Box::new(rewrite_param_value_from_context(lo, point, context)),
            hi: Box::new(rewrite_param_value_from_context(hi, point, context)),
        },
        _ => value.clone(),
    }
}

pub(in crate::mir6502) fn discover_param_home_reloads(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for (index, op) in block.ops.iter().enumerate() {
            let MirOp::Load {
                dst: MirDef::Reg(dst),
                src: MirAddr::Direct(src @ MirMem::Param { .. }),
                width: MirWidth::Byte,
            } = op
            else {
                continue;
            };
            let MirProof::Proven(source) = context.parameter_register_at(
                MirParamHomeByte::from_mem(&src).expect("parameter home"),
                context.point(MirSite::Op {
                    block: block.id,
                    op_index: index,
                }),
            ) else {
                continue;
            };
            if matches!(
                (source, *dst),
                (MirReg::X, MirReg::Y) | (MirReg::Y, MirReg::X)
            ) {
                continue;
            }
            let (replacement, exit_change) = if source == *dst {
                (
                    Vec::new(),
                    MirExitStateChange {
                        flags: MirFlagSet {
                            z: true,
                            n: true,
                            ..MirFlagSet::default()
                        },
                        ..MirExitStateChange::default()
                    },
                )
            } else {
                (
                    vec![MirOp::Move {
                        dst: MirDef::Reg(*dst),
                        src: MirValue::Def(MirDef::Reg(source)),
                        width: MirWidth::Byte,
                    }],
                    MirExitStateChange::default(),
                )
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + 1,
                replacement,
                exit_change,
                "param-home-reload-forward",
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

/// Use still-available canonical parameter bytes directly in a bounded
/// pointer preparation. The public stores remain; no field read is repeated.
pub(in crate::mir6502) fn discover_param_address_consumers(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for (index, op) in block.ops.iter().enumerate() {
            if block.ops[..index].iter().any(|op| {
                matches!(
                    op,
                    MirOp::Call { .. }
                        | MirOp::RuntimeHelper { .. }
                        | MirOp::SArgsCapture { .. }
                        | MirOp::MachineBlock { .. }
                        | MirOp::ReadVolatileByte { .. }
                        | MirOp::WriteVolatileByte { .. }
                        | MirOp::Barrier { .. }
                )
            }) {
                continue;
            }
            let (consumer, base) = match op {
                MirOp::MaterializeAddress { consumer, value } => (*consumer, value),
                MirOp::MaterializeIndexedAddress {
                    consumer,
                    base,
                    index: MirValue::ConstU8(_) | MirValue::ConstU16(_),
                    scale: 1 | 2,
                } => (*consumer, base),
                _ => continue,
            };
            let MirPointerPair::Fixed { lo: pair } = consumer.pointer_pair() else {
                continue;
            };
            if consumer.preserves_index_in_y() {
                continue;
            }
            let MirValue::Word { lo, hi } = base else {
                continue;
            };
            let point = context.point(MirSite::Op {
                block: block.id,
                op_index: index,
            });
            let rewrite = |value: &MirValue| {
                let MirValue::PointerCell(mem @ MirMem::Param { .. }) = value else {
                    return value.clone();
                };
                // Reusing a pre-operation carrier is invalid if preparing the
                // low byte changes the memory that the original high byte read.
                let disjoint = layout.mem_address(routine.id, mem).is_some_and(|address| {
                    address != u16::from(pair.0) && address != u16::from(pair.0) + 1
                });
                if !disjoint {
                    return value.clone();
                }
                match context.parameter_register_at(MirParamHomeByte::from_mem(mem).unwrap(), point)
                {
                    MirProof::Proven(reg) => {
                        // Limit the proof to this block's canonical capture.
                        // Parameter availability supplies register liveness;
                        // final placement supplies alias checks for intervening writes.
                        let captured = block.ops[..index].iter().rposition(|op| matches!(op,
                            MirOp::Store { dst: MirAddr::Direct(dst), src: MirValue::Def(MirDef::Reg(source)), width: MirWidth::Byte }
                            if dst == mem && *source == reg));
                        let safe = captured.is_some_and(|captured| {
                            block.ops[captured + 1..index].iter().all(|op| {
                                let effects = crate::mir6502::analysis::effects::classify_op(op);
                                if effects.memory.indirect_writes
                                    || effects.memory.opaque
                                    || effects.memory.may_write_any
                                    || effects.memory.blocks_motion()
                                    || !matches!(
                                        effects.memory.structured_writes,
                                        crate::mir6502::ir::MirMemoryEffect::None
                                    )
                                {
                                    return false;
                                }
                                effects.memory.direct_writes.iter().all(|range| {
                                    let source = layout.mem_address(routine.id, mem).unwrap();
                                    let address = match range.base {
                                        MirMem::FixedZeroPage(slot) => Some(u16::from(slot.0)),
                                        _ => layout.mem_address(routine.id, &range.base),
                                    };
                                    address.is_some_and(|address| {
                                        source.wrapping_sub(address) >= range.bytes
                                    })
                                })
                            })
                        });
                        if safe {
                            MirValue::Def(MirDef::Reg(reg))
                        } else {
                            value.clone()
                        }
                    }
                    _ => value.clone(),
                }
            };
            let low = rewrite(lo);
            let high = rewrite(hi);
            if matches!(high, MirValue::Def(MirDef::Reg(MirReg::A))) {
                continue;
            }
            let rewritten = MirValue::Word {
                lo: Box::new(low),
                hi: Box::new(high),
            };
            if rewritten == *base {
                continue;
            }
            let replacement = match op {
                MirOp::MaterializeAddress { .. } => MirOp::MaterializeAddress {
                    consumer,
                    value: rewritten,
                },
                MirOp::MaterializeIndexedAddress { index, scale, .. } => {
                    MirOp::MaterializeIndexedAddress {
                        consumer,
                        base: rewritten,
                        index: index.clone(),
                        scale: *scale,
                    }
                }
                _ => unreachable!(),
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + 1,
                vec![replacement],
                MirExitStateChange::default(),
                "param-address-consumer",
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(super) fn materialize_call(
    target: MirCallTarget,
    abi: MirCallAbi,
    args: Vec<MirCallArg>,
    result: Option<super::super::ir::MirCallResult>,
    additional_results: Vec<super::super::ir::MirCallResult>,
    effects: MirEffects,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let target = materialize_call_target(target, layout, out);
    let mut byte_args = Vec::new();
    let mut byte_homes = Vec::new();
    for arg in args {
        match arg {
            MirCallArg {
                value,
                width: MirWidth::Word,
                home: MirArgHome::RegisterPair { lo, hi },
            } => {
                let (lo_value, hi_value) = split_value(value, layout);
                byte_args.push(MirCallArg {
                    value: lo_value,
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(lo),
                });
                byte_args.push(MirCallArg {
                    value: hi_value,
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(hi),
                });
                byte_homes.push(MirArgHome::Reg(lo));
                byte_homes.push(MirArgHome::Reg(hi));
            }
            MirCallArg {
                value,
                width: MirWidth::Word,
                home:
                    MirArgHome::BytePair {
                        lo: lo_home,
                        hi: hi_home,
                    },
            } => {
                let (lo_value, hi_value) = split_value(value, layout);
                let lo_home = *lo_home;
                let hi_home = *hi_home;
                byte_args.push(MirCallArg {
                    value: lo_value,
                    width: MirWidth::Byte,
                    home: lo_home.clone(),
                });
                byte_args.push(MirCallArg {
                    value: hi_value,
                    width: MirWidth::Byte,
                    home: hi_home.clone(),
                });
                byte_homes.push(lo_home);
                byte_homes.push(hi_home);
            }
            MirCallArg {
                value,
                width: MirWidth::Word,
                home: MirArgHome::FixedZeroPage(slot),
            } => {
                let (lo, hi) = split_value(value, layout);
                byte_args.push(MirCallArg {
                    value: lo,
                    width: MirWidth::Byte,
                    home: MirArgHome::FixedZeroPage(slot),
                });
                byte_args.push(MirCallArg {
                    value: hi,
                    width: MirWidth::Byte,
                    home: MirArgHome::FixedZeroPage(MirFixedZpSlot(slot.0.saturating_add(1))),
                });
                byte_homes.push(MirArgHome::FixedZeroPage(slot));
                byte_homes.push(MirArgHome::FixedZeroPage(MirFixedZpSlot(
                    slot.0.saturating_add(1),
                )));
            }
            MirCallArg {
                value,
                width: MirWidth::Word,
                home: MirArgHome::StackFrame { base, offset },
            } => {
                let (lo, hi) = split_value(value, layout);
                byte_args.push(MirCallArg {
                    value: lo,
                    width: MirWidth::Byte,
                    home: MirArgHome::StackFrame { base, offset },
                });
                byte_args.push(MirCallArg {
                    value: hi,
                    width: MirWidth::Byte,
                    home: MirArgHome::StackFrame {
                        base,
                        offset: offset.saturating_add(1),
                    },
                });
                byte_homes.push(MirArgHome::StackFrame { base, offset });
                byte_homes.push(MirArgHome::StackFrame {
                    base,
                    offset: offset.saturating_add(1),
                });
            }
            other => {
                byte_homes.push(other.home.clone());
                byte_args.push(other);
            }
        }
    }

    for arg in &byte_args {
        if !matches!(arg.home, MirArgHome::Reg(_)) {
            materialize_call_arg(arg, out);
        }
    }
    for arg in &byte_args {
        if matches!(arg.home, MirArgHome::Reg(_)) {
            materialize_call_arg(arg, out);
        }
    }
    let materialized_args = byte_args
        .iter()
        .map(materialized_call_arg_summary)
        .collect::<Vec<_>>();
    out.push(MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: abi.library.clone(),
            additional_results: abi.additional_results.clone(),
            params: byte_homes,
            result: (!abi.additional_results.is_empty()).then(|| abi.result.clone()).flatten(),
            clobbers: abi.clobbers,
            preserves: abi.preserves,
        },
        args: materialized_args,
        result: None,
        effects,
    });
    for result in result.into_iter().chain(additional_results) {
        materialize_call_result(result.dst, result.width, result.home, out);
    }
}

fn materialize_call_arg(arg: &MirCallArg, out: &mut Vec<MirOp>) {
    match arg.home {
        MirArgHome::Reg(reg) => materialize_call_arg_to_reg(arg.value.clone(), reg, out),
        MirArgHome::StackFrame { base, offset } => {
            materialize_call_arg_to_mem(
                arg.value.clone(),
                MirMem::Absolute(base.saturating_add(offset)),
                out,
            );
        }
        MirArgHome::FixedZeroPage(slot) => {
            materialize_call_arg_to_mem(arg.value.clone(), MirMem::FixedZeroPage(slot), out);
        }
        MirArgHome::Absolute(address) => {
            materialize_call_arg_to_mem(arg.value.clone(), MirMem::Absolute(address), out);
        }
        MirArgHome::RegisterPair { .. } | MirArgHome::BytePair { .. } | MirArgHome::ZeroPage(_) => {
        }
    }
}

fn materialize_call_arg_to_reg(value: MirValue, reg: MirReg, out: &mut Vec<MirOp>) {
    match value {
        MirValue::PointerCell(mem) => out.push(MirOp::Load {
            dst: MirDef::Reg(reg),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }),
        value => out.push(MirOp::Move {
            dst: MirDef::Reg(reg),
            src: value,
            width: MirWidth::Byte,
        }),
    }
}

fn materialize_call_arg_to_mem(value: MirValue, dst: MirMem, out: &mut Vec<MirOp>) {
    if matches!(&value, MirValue::PointerCell(src) if src == &dst) {
        return;
    }
    let src = match value {
        MirValue::PointerCell(mem) => {
            out.push(MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            });
            MirValue::Def(MirDef::Reg(MirReg::A))
        }
        value => value,
    };
    out.push(MirOp::Store {
        dst: MirAddr::Direct(dst),
        src,
        width: MirWidth::Byte,
    });
}

fn materialized_call_arg_summary(arg: &MirCallArg) -> MirCallArg {
    match arg.home {
        MirArgHome::Reg(reg) => MirCallArg {
            value: MirValue::Def(MirDef::Reg(reg)),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(reg),
        },
        MirArgHome::StackFrame { base, offset } => MirCallArg {
            value: call_stack_arg_summary_value(&arg.value),
            width: MirWidth::Byte,
            home: MirArgHome::StackFrame { base, offset },
        },
        MirArgHome::FixedZeroPage(slot) => MirCallArg {
            value: call_stack_arg_summary_value(&arg.value),
            width: MirWidth::Byte,
            home: MirArgHome::FixedZeroPage(slot),
        },
        MirArgHome::Absolute(address) => MirCallArg {
            value: call_stack_arg_summary_value(&arg.value),
            width: MirWidth::Byte,
            home: MirArgHome::Absolute(address),
        },
        MirArgHome::RegisterPair { .. } | MirArgHome::BytePair { .. } | MirArgHome::ZeroPage(_) => {
            arg.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct CallResultStoreRewriteCandidate {
    pub result_temp: MirTempId,
    pub result_width: MirWidth,
    pub return_slot: MirFixedZpSlot,
    pub replacement: [MirOp; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct StoredCallResultAliasCandidate {
    pub result_temp: MirTempId,
    pub consumed: usize,
    pub replacement: Vec<MirOp>,
}

pub(in crate::mir6502) fn stored_call_result_alias_candidate(
    ops: &[MirOp],
    index: usize,
) -> Option<StoredCallResultAliasCandidate> {
    let MirOp::Call {
        result: Some(result),
        ..
    } = ops.get(index)?
    else {
        return None;
    };
    let result_temp = split_def_as_temp(&result.dst)?;
    let MirOp::Store {
        dst: MirAddr::Direct(destination),
        src: MirValue::Def(store_src),
        width,
    } = ops.get(index + 1)?
    else {
        return None;
    };
    if store_src != &result.dst
        || width != &result.width
        || !matches!(
            destination,
            MirMem::Param { .. }
                | MirMem::Local { .. }
                | MirMem::Global { .. }
                | MirMem::Spill { .. }
        )
    {
        return None;
    }

    let last_use = ops
        .iter()
        .enumerate()
        .skip(index + 2)
        .filter_map(|(op_index, op)| op_uses_temp(op, result_temp).then_some(op_index))
        .last()?;
    let destination_hi = (result.width == MirWidth::Word).then(|| offset_mem(destination, 1));
    for op in &ops[index + 2..=last_use] {
        let effects = crate::mir6502::analysis::effects::classify_op(op);
        if effects
            .logical
            .temp_defs
            .iter()
            .any(|access| access.temp() == result_temp)
            || matches!(
                op,
                MirOp::Call { .. }
                    | MirOp::RuntimeHelper { .. }
                    | MirOp::SArgsCapture { .. }
                    | MirOp::ReadVolatileByte { .. }
                    | MirOp::WriteVolatileByte { .. }
                    | MirOp::Barrier { .. }
                    | MirOp::MachineBlock { .. }
            )
            || op_may_have_unknown_memory_effects(op)
            || op_may_write_mem(op, destination)
            || destination_hi
                .as_ref()
                .is_some_and(|high| op_may_write_mem(op, high))
        {
            return None;
        }
    }

    let mut replacement = ops[index..=last_use].to_vec();
    let canonical_value = MirValue::PointerCell(destination.clone());
    let mut replaced_uses = 0usize;
    for op in replacement.iter_mut().skip(2) {
        let before = op_uses_temp(op, result_temp);
        if before
            && super::temps::replace_op_temp_values(op, result_temp, &canonical_value)
            && !op_uses_temp(op, result_temp)
        {
            replaced_uses += 1;
        } else if before {
            return None;
        }
    }
    (replaced_uses > 0).then_some(StoredCallResultAliasCandidate {
        result_temp,
        consumed: last_use + 1 - index,
        replacement,
    })
}

pub(in crate::mir6502) fn call_result_store_rewrite_candidate(
    ops: &[MirOp],
    index: usize,
) -> Option<CallResultStoreRewriteCandidate> {
    let MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result: Some(result),
        effects,
    } = ops.get(index)?
    else {
        return None;
    };
    let MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width,
    } = ops.get(index + 1)?
    else {
        return None;
    };
    let MirResultHome::ReturnSlot { offset } = result.home else {
        return None;
    };
    if store_src != &result.dst
        || width != &result.width
        || !call_result_store_addr_supported(result.width, dst)
    {
        return None;
    }
    let result_temp = split_def_as_temp(&result.dst)?;
    let return_slot = match return_slot_mem(offset) {
        MirMem::FixedZeroPage(slot) => slot,
        _ => unreachable!("return slots use fixed zero page"),
    };
    Some(CallResultStoreRewriteCandidate {
        result_temp,
        result_width: result.width,
        return_slot,
        replacement: [
            MirOp::Call {
                additional_results: additional_results.clone(),
                target: target.clone(),
                abi: abi.clone(),
                args: args.clone(),
                result: None,
                effects: effects.clone(),
            },
            MirOp::Store {
                dst: dst.clone(),
                src: call_result_value(result.width, result.home.clone())?,
                width: result.width,
            },
        ],
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct LoadedArgCallResultStoreRewriteCandidate {
    pub arg_temp: MirTempId,
    pub result_temp: MirTempId,
    pub result_width: MirWidth,
    pub return_slot: MirFixedZpSlot,
    pub replacement: [MirOp; 3],
}

pub(in crate::mir6502) fn loaded_arg_call_result_store_rewrite_candidate(
    ops: &[MirOp],
    index: usize,
) -> Option<LoadedArgCallResultStoreRewriteCandidate> {
    let MirOp::Load {
        dst: load_dst,
        src,
        width: MirWidth::Byte,
    } = ops.get(index)?
    else {
        return None;
    };
    let arg_temp = split_def_as_temp(load_dst)?;
    let MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result: Some(result),
        effects,
    } = ops.get(index + 1)?
    else {
        return None;
    };
    let MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width,
    } = ops.get(index + 2)?
    else {
        return None;
    };
    let MirResultHome::ReturnSlot { offset } = result.home else {
        return None;
    };
    if args.len() != 1
        || store_src != &result.dst
        || width != &result.width
        || result.width != MirWidth::Byte
        || !call_result_store_addr_supported(result.width, dst)
        || load_addr_reads_fixed_pair(src, super::DEST_POINTER_SCRATCH_LO)
        || count_loaded_arg_uses(target, args, arg_temp) != 1
        || !matches!(args[0].value, MirValue::Def(ref def) if def == load_dst)
    {
        return None;
    }
    let result_temp = split_def_as_temp(&result.dst)?;
    let return_slot = match return_slot_mem(offset) {
        MirMem::FixedZeroPage(slot) => slot,
        _ => unreachable!("return slots use fixed zero page"),
    };
    let mut rewritten_args = args.clone();
    rewritten_args[0].value = MirValue::Def(MirDef::Reg(MirReg::A));
    Some(LoadedArgCallResultStoreRewriteCandidate {
        arg_temp,
        result_temp,
        result_width: result.width,
        return_slot,
        replacement: [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: src.clone(),
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: additional_results.clone(),
                target: target.clone(),
                abi: abi.clone(),
                args: rewritten_args,
                result: None,
                effects: effects.clone(),
            },
            MirOp::Store {
                dst: dst.clone(),
                src: call_result_value(result.width, result.home.clone())?,
                width: result.width,
            },
        ],
    })
}

#[cfg(test)]
pub(super) fn try_fuse_call_result_store_consumer(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    peephole_stats: &mut MirPeepholeStats,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result: Some(result),
        effects,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(MirOp::Store {
        dst: store_dst,
        src: MirValue::Def(store_src),
        width,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    if store_src != &result.dst || width != &result.width {
        return 0;
    }
    if !matches!(result.home, MirResultHome::ReturnSlot { .. }) {
        return 0;
    }
    if def_is_used_after(ops, index + 2, &result.dst) {
        return 0;
    }
    if !call_result_store_addr_supported(result.width, store_dst) {
        return 0;
    }

    let prepared_dst = resolve_store_addr_producers(ops, index, store_dst.clone());
    let mut prepared_out = Vec::new();
    if let Some(prepared) = prepare_call_result_store_addr_with_delayed_index(
        result.width,
        &prepared_dst,
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        &mut prepared_out,
    ) {
        peephole_stats.record(routine_id, "call-result-ea-preserve-candidate");
        if call_preserves_prepared_store_addr(target, abi, args, effects, prepared) {
            out.extend(prepared_out);
            materialize_call(
                target.clone(),
                abi.clone(),
                args.clone(),
                None,
                additional_results.clone(),
                effects.clone(),
                layout,
                out,
            );
            materialize_call_result_to_prepared_store_addr(
                result.width,
                result.home.clone(),
                prepared,
                layout,
                out,
            );
            peephole_stats.record(routine_id, "call-result-ea-preserve");
            return 2;
        }
        peephole_stats.record(routine_id, "call-result-ea-preserve-blocked-clobber");
    }

    materialize_call(
        target.clone(),
        abi.clone(),
        args.clone(),
        None,
        additional_results.clone(),
        effects.clone(),
        layout,
        out,
    );
    materialize_call_result_to_store_addr(
        result.width,
        result.home.clone(),
        store_dst.clone(),
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        out,
    );
    2
}

#[cfg(test)]
pub(super) fn try_fuse_loaded_arg_call_result_store_consumer(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    peephole_stats: &mut MirPeepholeStats,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Load {
        dst: load_dst,
        src: load_src,
        width: MirWidth::Byte,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(load_temp) = split_def_as_temp(load_dst) else {
        return 0;
    };
    let Some(MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result: Some(result),
        effects,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    let Some(MirOp::Store {
        dst: store_dst,
        src: MirValue::Def(store_src),
        width,
    }) = ops.get(index + 2)
    else {
        return 0;
    };
    if args.len() != 1
        || store_src != &result.dst
        || width != &result.width
        || result.width != MirWidth::Byte
        || !matches!(result.home, MirResultHome::ReturnSlot { .. })
        || def_is_used_after(ops, index + 3, &result.dst)
        || temp_is_used_after(ops, index + 2, load_temp)
        || !call_result_store_addr_supported(result.width, store_dst)
        || load_addr_reads_fixed_pair(load_src, super::DEST_POINTER_SCRATCH_LO)
    {
        return 0;
    }
    if count_loaded_arg_uses(target, args, load_temp) != 1 {
        return 0;
    }
    if !matches!(args[0].value, MirValue::Def(ref def) if def == load_dst) {
        return 0;
    }

    let prepared_dst = resolve_store_addr_producers(ops, index, store_dst.clone());
    let mut prepared_out = Vec::new();
    let Some(prepared) = prepare_call_result_store_addr_with_delayed_index(
        result.width,
        &prepared_dst,
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        &mut prepared_out,
    ) else {
        return 0;
    };
    peephole_stats.record(routine_id, "call-result-ea-preserve-loaded-arg-candidate");
    if !call_preserves_prepared_store_addr(target, abi, args, effects, prepared) {
        peephole_stats.record(
            routine_id,
            "call-result-ea-preserve-loaded-arg-blocked-clobber",
        );
        return 0;
    }

    out.extend(prepared_out);
    materialize_byte_load_addr_to_a(
        load_src.clone(),
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        out,
    );
    let mut rewritten_args = args.clone();
    rewritten_args[0].value = MirValue::Def(MirDef::Reg(MirReg::A));
    materialize_call(
        target.clone(),
        abi.clone(),
        rewritten_args,
        None,
        additional_results.clone(),
        effects.clone(),
        layout,
        out,
    );
    materialize_call_result_to_prepared_store_addr(
        result.width,
        result.home.clone(),
        prepared,
        layout,
        out,
    );
    peephole_stats.record(routine_id, "call-result-ea-preserve-loaded-arg");
    3
}

pub(super) fn try_materialize_forwarded_call_result_store(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    peephole_stats: &mut MirPeepholeStats,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result: None,
        effects,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(MirOp::Store { dst, src, width }) = ops.get(index + 1) else {
        return 0;
    };
    let Some(home) = abi.result.clone() else {
        return 0;
    };
    if call_result_value(*width, home.clone()).as_ref() != Some(src)
        || !call_result_store_addr_supported(*width, dst)
    {
        return 0;
    }

    let prepared_dst = resolve_store_addr_producers(ops, index, dst.clone());
    let mut prepared_out = Vec::new();
    if let Some(prepared) = prepare_call_result_store_addr_with_delayed_index(
        *width,
        &prepared_dst,
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        &mut prepared_out,
    ) {
        peephole_stats.record(routine_id, "call-result-ea-preserve-candidate");
        if call_preserves_prepared_store_addr(target, abi, args, effects, prepared) {
            out.extend(prepared_out);
            materialize_call(
                target.clone(),
                abi.clone(),
                args.clone(),
                None,
                additional_results.clone(),
                effects.clone(),
                layout,
                out,
            );
            materialize_call_result_to_prepared_store_addr(*width, home, prepared, layout, out);
            peephole_stats.record(routine_id, "call-result-ea-preserve");
            return 2;
        }
        peephole_stats.record(routine_id, "call-result-ea-preserve-blocked-clobber");
    }

    materialize_call(
        target.clone(),
        abi.clone(),
        args.clone(),
        None,
        additional_results.clone(),
        effects.clone(),
        layout,
        out,
    );
    materialize_call_result_to_store_addr(
        *width,
        home,
        dst.clone(),
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        out,
    );
    2
}

pub(super) fn try_materialize_loaded_arg_forwarded_call_result_store(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    peephole_stats: &mut MirPeepholeStats,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src,
        width: MirWidth::Byte,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(MirOp::Call {
        additional_results,
        target,
        abi,
        args,
        result: None,
        effects,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    let Some(MirOp::Store {
        dst,
        src: store_src,
        width: MirWidth::Byte,
    }) = ops.get(index + 2)
    else {
        return 0;
    };
    let Some(home) = abi.result.clone() else {
        return 0;
    };
    if args.len() != 1
        || args[0].value != MirValue::Def(MirDef::Reg(MirReg::A))
        || call_result_value(MirWidth::Byte, home.clone()).as_ref() != Some(store_src)
    {
        return 0;
    }

    let prepared_dst = resolve_store_addr_producers(ops, index, dst.clone());
    let mut prepared_out = Vec::new();
    let Some(prepared) = prepare_call_result_store_addr_with_delayed_index(
        MirWidth::Byte,
        &prepared_dst,
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        &mut prepared_out,
    ) else {
        return 0;
    };
    peephole_stats.record(routine_id, "call-result-ea-preserve-loaded-arg-candidate");
    if !call_preserves_prepared_store_addr(target, abi, args, effects, prepared) {
        peephole_stats.record(
            routine_id,
            "call-result-ea-preserve-loaded-arg-blocked-clobber",
        );
        return 0;
    }

    out.extend(prepared_out);
    materialize_byte_load_addr_to_a(
        src.clone(),
        routine_id,
        layout,
        temp_widths,
        delayed_byte_indexes,
        out,
    );
    materialize_call(
        target.clone(),
        abi.clone(),
        args.clone(),
        None,
        additional_results.clone(),
        effects.clone(),
        layout,
        out,
    );
    materialize_call_result_to_prepared_store_addr(MirWidth::Byte, home, prepared, layout, out);
    peephole_stats.record(routine_id, "call-result-ea-preserve-loaded-arg");
    3
}

fn count_loaded_arg_uses(target: &MirCallTarget, args: &[MirCallArg], temp: MirTempId) -> usize {
    let mut uses = 0usize;
    count_call_target_temp_uses(target, temp, &mut uses);
    for arg in args {
        count_value_temp_uses(&arg.value, temp, &mut uses);
    }
    uses
}

fn prepare_call_result_store_addr_with_delayed_index(
    width: MirWidth,
    dst: &MirAddr,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    out: &mut Vec<MirOp>,
) -> Option<PreparedStoreAddress> {
    if let Some(prepared) =
        prepare_delayed_index_store_addr(width, dst, delayed_byte_indexes, layout, out)
    {
        return Some(prepared);
    }
    prepare_call_result_store_addr(width, dst, routine_id, layout, temp_widths, out)
}

fn prepare_delayed_index_store_addr(
    width: MirWidth,
    dst: &MirAddr,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> Option<PreparedStoreAddress> {
    let consumer = super::DEST_POINTER_PAIR;
    match dst {
        MirAddr::ComputedIndex { .. } | MirAddr::PointerIndex { .. } => {
            let parts = indexed_addr_parts(dst)?;
            checked_indirect_offset(parts.offset, width)?;
            indexed_addr_has_delayed_index(&parts, delayed_byte_indexes).then_some(())?;
            materialize_indexed_address_for_consumer(
                parts.clone(),
                consumer,
                layout,
                Some(delayed_byte_indexes),
                out,
            );
            Some(PreparedStoreAddress {
                consumer,
                offset: parts.offset,
            })
        }
        _ => None,
    }
}

fn checked_indirect_offset(offset: u16, width: MirWidth) -> Option<u16> {
    let last_byte = offset.checked_add(width_bytes(width).saturating_sub(1))?;
    (last_byte <= u8::MAX as u16).then_some(offset)
}

fn materialize_byte_load_addr_to_a(
    src: MirAddr,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    out: &mut Vec<MirOp>,
) {
    match src {
        MirAddr::Deref { ptr, offset } => super::materialize_pointer_deref_read_byte(
            MirDef::Reg(MirReg::A),
            ptr,
            offset,
            routine_id,
            layout,
            temp_widths,
            out,
        ),
        MirAddr::PointerCell { ptr, offset } => super::materialize_pointer_deref_read_byte(
            MirDef::Reg(MirReg::A),
            pointer_value_from_mem(&ptr),
            offset,
            routine_id,
            layout,
            temp_widths,
            out,
        ),
        MirAddr::ComputedIndex { .. } | MirAddr::PointerIndex { .. } => {
            let parts = indexed_addr_parts(&src).expect("indexed byte load matched above");
            materialize_indexed_read_to_def(
                MirDef::Reg(MirReg::A),
                parts,
                MirWidth::Byte,
                layout,
                Some(delayed_byte_indexes),
                out,
            );
        }
        other => out.push(MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: other,
            width: MirWidth::Byte,
        }),
    }
}

fn load_addr_reads_fixed_pair(addr: &MirAddr, lo: u8) -> bool {
    match addr {
        MirAddr::ComputedIndex { base, index, .. } => {
            value_reads_fixed_pair(base, lo) || value_reads_fixed_pair(index, lo)
        }
        MirAddr::PointerIndex { ptr, index, .. } => {
            mem_is_fixed_pair(ptr, lo) || value_reads_fixed_pair(index, lo)
        }
        MirAddr::PointerCell { ptr, .. } => mem_is_fixed_pair(ptr, lo),
        MirAddr::Deref { ptr, .. } => value_reads_fixed_pair(ptr, lo),
        MirAddr::Direct(_)
        | MirAddr::Label(_)
        | MirAddr::ZeroPageIndexedX { .. }
        | MirAddr::AbsoluteIndexedX { .. }
        | MirAddr::AbsoluteIndexedY { .. }
        | MirAddr::IndirectIndexedY { .. }
        | MirAddr::FixedIndirectIndexedY { .. } => false,
    }
}

fn value_reads_fixed_pair(value: &MirValue, lo: u8) -> bool {
    match value {
        MirValue::PointerCell(mem) => mem_is_fixed_pair(mem, lo),
        MirValue::Word { lo: low, hi } => {
            value_reads_fixed_pair(low, lo) || value_reads_fixed_pair(hi, lo)
        }
        MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::Def(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => false,
    }
}

fn mem_is_fixed_pair(mem: &MirMem, lo: u8) -> bool {
    matches!(mem, MirMem::FixedZeroPage(slot) if slot.0 == lo || slot.0 == lo.saturating_add(1))
}

fn resolve_store_addr_producers(ops: &[MirOp], use_index: usize, addr: MirAddr) -> MirAddr {
    match addr {
        MirAddr::ComputedIndex {
            base,
            index,
            elem_size,
            offset,
        } => MirAddr::ComputedIndex {
            base: resolve_prepared_base_producer(ops, use_index, base),
            index,
            elem_size,
            offset,
        },
        MirAddr::PointerIndex {
            ptr,
            index,
            elem_size,
            offset,
        } => MirAddr::PointerIndex {
            ptr,
            index,
            elem_size,
            offset,
        },
        MirAddr::Deref { ptr, offset } => MirAddr::Deref {
            ptr: resolve_prepared_base_producer(ops, use_index, ptr),
            offset,
        },
        other => other,
    }
}

fn resolve_prepared_base_producer(ops: &[MirOp], use_index: usize, value: MirValue) -> MirValue {
    let MirValue::Def(MirDef::VTemp(temp)) = value else {
        return value;
    };
    let Some((producer_index, producer)) = find_temp_producer(ops, use_index, temp) else {
        return MirValue::Def(MirDef::VTemp(temp));
    };
    match producer {
        MirOp::Load {
            src: MirAddr::Direct(mem),
            width: MirWidth::Word,
            ..
        } if prepared_producer_mem_is_stable_source(mem)
            && mem_is_stable_until(ops, producer_index + 1, use_index, mem)
            && mem_is_stable_until(ops, producer_index + 1, use_index, &offset_mem(mem, 1)) =>
        {
            pointer_value_from_mem(mem)
        }
        MirOp::LeaAddr {
            target,
            width: MirWidth::Word,
            ..
        } => storage_address_value(target),
        _ => MirValue::Def(MirDef::VTemp(temp)),
    }
}

fn find_temp_producer(ops: &[MirOp], use_index: usize, temp: MirTempId) -> Option<(usize, &MirOp)> {
    ops[..use_index]
        .iter()
        .enumerate()
        .rev()
        .find(|(_, op)| op_def(op).and_then(split_def_as_temp) == Some(temp))
}

fn mem_is_stable_until(ops: &[MirOp], start: usize, end: usize, mem: &MirMem) -> bool {
    ops[start..end].iter().all(|op| !op_may_write_mem(op, mem))
}

fn prepared_producer_mem_is_stable_source(mem: &MirMem) -> bool {
    !matches!(
        mem,
        MirMem::Spill { .. } | MirMem::ZeroPage(_) | MirMem::FixedZeroPage(_)
    )
}

fn materialize_call_target(
    target: MirCallTarget,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> MirCallTarget {
    let MirCallTarget::Indirect { target, width } = target else {
        return target;
    };
    let (lo, hi) = split_value_as_word(target, layout);
    if lo == MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(INDIRECT_CALL_TARGET_LO)))
        && hi == MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(INDIRECT_CALL_TARGET_HI)))
    {
        // A prepared call may pass through materialization again. Re-reading
        // these cells would clobber an argument already placed in A.
        return MirCallTarget::Indirect { target: MirValue::Word { lo: Box::new(lo), hi: Box::new(hi) }, width };
    }
    out.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
            INDIRECT_CALL_TARGET_LO,
        ))),
        src: lo,
        width: MirWidth::Byte,
    });
    out.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
            INDIRECT_CALL_TARGET_HI,
        ))),
        src: hi,
        width: MirWidth::Byte,
    });
    MirCallTarget::Indirect {
        target: MirValue::Word {
            lo: Box::new(MirValue::PointerCell(MirMem::FixedZeroPage(
                MirFixedZpSlot(INDIRECT_CALL_TARGET_LO),
            ))),
            hi: Box::new(MirValue::PointerCell(MirMem::FixedZeroPage(
                MirFixedZpSlot(INDIRECT_CALL_TARGET_HI),
            ))),
        },
        width,
    }
}

fn call_stack_arg_summary_value(value: &MirValue) -> MirValue {
    match value {
        MirValue::ConstU8(_) | MirValue::Def(MirDef::Reg(_)) => value.clone(),
        _ => MirValue::ConstU8(0),
    }
}

fn materialize_call_result(
    dst: MirDef,
    width: MirWidth,
    home: MirResultHome,
    out: &mut Vec<MirOp>,
) {
    let MirResultHome::ReturnSlot { offset } = home else {
        return;
    };
    match width {
        MirWidth::Byte => out.push(MirOp::Load {
            dst,
            src: MirAddr::Direct(return_slot_mem(offset)),
            width: MirWidth::Byte,
        }),
        MirWidth::Word => {
            if let Some((lo_dst, hi_dst)) = split_def(dst.clone()) {
                out.push(MirOp::Load {
                    dst: lo_dst,
                    src: MirAddr::Direct(return_slot_mem(offset)),
                    width: MirWidth::Byte,
                });
                out.push(MirOp::Load {
                    dst: hi_dst,
                    src: MirAddr::Direct(return_slot_mem(offset.saturating_add(1))),
                    width: MirWidth::Byte,
                });
            } else {
                out.push(MirOp::Load {
                    dst,
                    src: MirAddr::Direct(return_slot_mem(offset)),
                    width,
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "call_handoff_tests.rs"]
mod handoff_tests;
