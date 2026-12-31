pub(super) mod products;
pub(in crate::mir6502) use products::{might_benefit as has_widened_byte_product, prefer_widened_products};

use super::layout::MaterializeLayout;
use crate::mir6502::Mir6502Config;
use super::values::{split_def, split_value_with_temp_widths};
use crate::mir6502::analysis::use_def::{MirTempLane, MirTempUseDefIndex};
use crate::mir6502::ir::{
    MirAddr, MirBinaryOp, MirDef, MirFixedZpSlot, MirMem,
    MirOp, MirProgram, MirReg,
    MirRuntimeHelper, MirRuntimeHelperDecl, MirRuntimeHelperTarget,
    MirTempId, MirValue, MirWidth,
};
use std::collections::BTreeMap;

pub(super) fn ensure_helper_decl(program: &mut MirProgram, helper: MirRuntimeHelper) {
    if program
        .runtime_helpers
        .iter()
        .any(|decl| decl.helper == helper)
    {
        return;
    }
    program.runtime_helpers.push(deferred_helper_decl(helper));
}

pub(in crate::mir6502) fn deferred_helper_decl(helper: MirRuntimeHelper) -> MirRuntimeHelperDecl {
    MirRuntimeHelperDecl {
        binding: None,
        // Helper discovery records a logical requirement.  The selected
        // runtime owns the later physical binding.
        target: MirRuntimeHelperTarget::Deferred,
        effects: helper_effects(&helper),
        helper,
        abi: helper_abi_for(helper),
        additional_results: helper_additional_results(helper),
    }
}

pub(in crate::mir6502) use crate::mir6502::runtime_contracts::signatures::{
    helper_abi_for, helper_additional_results, helper_args,
    helper_effects, helper_return_effects, helper_has_byte_result,
};

pub(in crate::mir6502) fn helper_for_binary(
    op: MirBinaryOp,
    width: MirWidth,
) -> Option<MirRuntimeHelper> {
    match (op, width) {
        (MirBinaryOp::Mul, _) => Some(MirRuntimeHelper::Mul),
        (MirBinaryOp::Div, _) => Some(MirRuntimeHelper::Div),
        (MirBinaryOp::Mod, _) => Some(MirRuntimeHelper::Mod),
        (MirBinaryOp::UDiv, _) => Some(MirRuntimeHelper::UDiv),
        (MirBinaryOp::UMod, _) => Some(MirRuntimeHelper::UMod),
        (MirBinaryOp::Lsh | MirBinaryOp::Rsh, MirWidth::Word) => match op {
            MirBinaryOp::Lsh => Some(MirRuntimeHelper::Lsh),
            MirBinaryOp::Rsh => Some(MirRuntimeHelper::Rsh),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mir6502) struct MirRuntimeBinarySelection {
    pub helper: MirRuntimeHelper,
    pub input_widths: [MirWidth; 2],
    pub result_width: MirWidth,
}

pub(in crate::mir6502) fn helper_for_typed_binary(
    op: MirBinaryOp,
    width: MirWidth,
    left: &MirValue,
    right: &MirValue,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    allow_widening_byte_multiply: bool,
    allow_narrow_division: bool,
    linked_helpers: &[MirRuntimeHelper],
) -> Option<MirRuntimeBinarySelection> {
    if allow_widening_byte_multiply
        && op == MirBinaryOp::Mul
        && width == MirWidth::Word
        && value_is_known_byte(left, temp_widths)
        && value_is_known_byte(right, temp_widths)
    {
        return Some(MirRuntimeBinarySelection {
            helper: MirRuntimeHelper::MulByte,
            input_widths: [MirWidth::Byte; 2],
            result_width: MirWidth::Word,
        });
    }
    let helper = helper_for_binary(op, width)?;
    let general = MirRuntimeBinarySelection {
        helper,
        input_widths: [width; 2],
        result_width: width,
    };
    if allow_narrow_division
        && matches!(op, MirBinaryOp::UDiv | MirBinaryOp::UMod)
        && value_is_known_byte(right, temp_widths)
    {
        let byte_left = value_is_known_byte(left, temp_widths);
        let candidate = MirRuntimeBinarySelection {
            helper: match (op, byte_left) {
                (MirBinaryOp::UDiv, true) => MirRuntimeHelper::DivU8,
                (MirBinaryOp::UMod, true) => MirRuntimeHelper::ModU8,
                (MirBinaryOp::UDiv, false) => MirRuntimeHelper::DivU16U8,
                _ => MirRuntimeHelper::ModU16U8,
            },
            input_widths: [
                if byte_left {
                    MirWidth::Byte
                } else {
                    MirWidth::Word
                },
                MirWidth::Byte,
            ],
            result_width: width,
        };
        if division_selection_cost(candidate, linked_helpers)
            < division_selection_cost(general, linked_helpers)
        {
            return Some(candidate);
        }
    }
    Some(general)
}

/// A bounded speed/size policy: eight worst-case cycles buy one code byte.
/// Charge the actual helper body only when it has not already been linked;
/// staging and result adaptation are charged at every call site. The cycle
/// bounds include the fixed 8/16-iteration kernels and their return paths.
fn division_selection_cost(
    selection: MirRuntimeBinarySelection,
    linked: &[MirRuntimeHelper],
) -> usize {
    let (body, cycles) = match selection.helper {
        MirRuntimeHelper::DivU8 | MirRuntimeHelper::ModU8 => (
            crate::integer6502::narrow_division_body(
                false,
                selection.helper == MirRuntimeHelper::ModU8,
            )
            .len()
                + 1,
            500,
        ),
        MirRuntimeHelper::DivU16U8 | MirRuntimeHelper::ModU16U8 => (
            crate::integer6502::narrow_division_body(
                true,
                selection.helper == MirRuntimeHelper::ModU16U8,
            )
            .len()
                + 1,
            1000,
        ),
        MirRuntimeHelper::UDiv | MirRuntimeHelper::UMod => (
            crate::integer6502::division_body(false, selection.helper == MirRuntimeHelper::UMod)
                .len()
                + 1,
            1400,
        ),
        MirRuntimeHelper::Div | MirRuntimeHelper::Mod => (
            crate::integer6502::division_body(true, selection.helper == MirRuntimeHelper::Mod)
                .len()
                + 1,
            1700,
        ),
        MirRuntimeHelper::DivMod | MirRuntimeHelper::UDivMod => (
            crate::integer6502::divmod_body(selection.helper == MirRuntimeHelper::DivMod).len() + 1,
            if selection.helper == MirRuntimeHelper::DivMod {
                1800
            } else {
                1400
            },
        ),
        _ => unreachable!("only unsigned division candidates are costed here"),
    };
    let lanes: usize = selection
        .input_widths
        .iter()
        .map(|width| if *width == MirWidth::Byte { 1 } else { 2 })
        .sum();
    let adaptation = usize::from(
        helper_has_byte_result(selection.helper) && selection.result_width == MirWidth::Word,
    ) * 2;
    usize::from(!linked.contains(&selection.helper)) * body
        + 3
        + lanes * 5
        + adaptation
        + (cycles + lanes * 7 + 6) / 8
}

pub(super) fn select_divmod(
    ops: &[MirOp],
    index: usize,
    use_def: &MirTempUseDefIndex,
    widths: &BTreeMap<MirTempId, MirWidth>,
    helpers: &[MirRuntimeHelper],
    planned: Option<MirRuntimeHelper>,
) -> Option<(MirRuntimeHelper, MirDef, MirDef)> {
    let captured = |value: &MirValue| single_captured_value(value, use_def);
    let pair = match (ops.get(index), ops.get(index + 1)) {
        (
            Some(MirOp::Binary {
                op: a,
                dst: ad,
                left: al,
                right: ar,
                width: aw,
                carry_in: ai,
                carry_out: ac,
            }),
            Some(MirOp::Binary {
                op: b,
                dst: bd,
                left: bl,
                right: br,
                width: bw,
                carry_in: bi,
                carry_out: bc,
            }),
        ) if aw == bw
            && al == bl
            && ar == br
            && captured(al)
            && captured(ar)
            && ad != bd
            && captured(&MirValue::Def(ad.clone()))
            && captured(&MirValue::Def(bd.clone()))
            && ai.is_none()
            && bi.is_none()
            && *ac == crate::mir6502::ir::MirCarryOut::Ignore
            && *bc == crate::mir6502::ir::MirCarryOut::Ignore
            && matches!(ad, MirDef::VTemp(_))
            && matches!(bd, MirDef::VTemp(_))
            && matches!(
                (a, b),
                (MirBinaryOp::Div, MirBinaryOp::Mod)
                    | (MirBinaryOp::Mod, MirBinaryOp::Div)
                    | (MirBinaryOp::UDiv, MirBinaryOp::UMod)
                    | (MirBinaryOp::UMod, MirBinaryOp::UDiv)
            ) =>
        {
            Some((*a, *b, ad.clone(), bd.clone(), al.clone(), ar.clone(), *aw))
        }
        _ => None,
    };
    if let Some((a, b, ad, bd, left, right, width)) = pair {
        let helper = if matches!(a, MirBinaryOp::Div | MirBinaryOp::Mod) {
            MirRuntimeHelper::DivMod
        } else {
            MirRuntimeHelper::UDivMod
        };
        // A plan covers pricing only. Always recheck adjacency, captured
        // values, definitions and carry after the prefix transformations.
        let profitable = || {
            let pair_selection = MirRuntimeBinarySelection {
                helper,
                input_widths: [width; 2],
                result_width: width,
            };
            let first =
                helper_for_typed_binary(a, width, &left, &right, widths, false, true, helpers).unwrap();
            let second =
                helper_for_typed_binary(b, width, &left, &right, widths, false, true, helpers).unwrap();
            division_selection_cost(pair_selection, helpers) + 8
                < division_selection_cost(first, helpers) + division_selection_cost(second, helpers)
        };
        if planned == Some(helper) || profitable() {
            let (q, r) = if matches!(a, MirBinaryOp::Div | MirBinaryOp::UDiv) {
                (ad, bd)
            } else {
                (bd, ad)
            };
            return Some((helper, q, r));
        }
    }
    None
}

/// Fuse only adjacent operations on already captured SSA values. This first
/// implementation intentionally does not cross loads, stores, calls or CFG
/// edges, and never equates a pointer-cell reread with a captured value.
pub(super) fn fuse_adjacent_divmod(
    routine: &mut crate::mir6502::ir::MirRoutine,
    config: &crate::mir6502::Mir6502Config,
    layout: &MaterializeLayout,
    helpers: &mut Vec<MirRuntimeHelper>,
    plan: Option<&super::arithmetic_homes::scheduled::Plan>,
) -> usize {
    if !config.select_runtime_helpers || !config.enable_peepholes {
        return 0;
    }
    let widths = super::temp_widths::collect_routine_temp_widths(routine);
    let use_def = MirTempUseDefIndex::from_routine(routine);
    let mut selected = 0;
    for block in &mut routine.blocks {
        let ops = std::mem::take(&mut block.ops);
        let mut index = 0;
        while index < ops.len() {
            let planned = plan.and_then(|p| p.fused(block.id, &ops[index..], &widths, helpers));
            if let Some((helper, q, r)) = select_divmod(&ops, index, &use_def, &widths, helpers, planned) {
                let MirOp::Binary { left, right, width, .. } = ops[index].clone() else { unreachable!() };
                materialize_runtime_helper_binary(
                    helper,
                    None,
                    left,
                    right,
                    [width; 2],
                    width,
                    layout,
                    &widths,
                    &mut block.ops,
                );
                materialize_runtime_helper_result(q, width, &mut block.ops);
                block.ops.push(MirOp::Load {
                    dst: r,
                    src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x86))),
                    width,
                });
                helpers.push(helper);
                selected += 1;
                index += 2;
                continue;
            }
            block.ops.push(ops[index].clone());
            index += 1;
        }
    }
    selected
}

/// Expose an immediately preceding zero-extension as explicit word lanes.
/// This preserves the captured byte (never substitutes a memory reread), keeps
/// the original definition for other users, and makes existing byte-range and
/// helper rewrite proofs applicable without a second range-analysis system.
pub(super) fn expose_zero_extended_binary_inputs(
    routine: &mut crate::mir6502::ir::MirRoutine,
    config: &Mir6502Config,
) {
    if config.enable_widened_byte_products && config.enable_peepholes
        && config.select_runtime_helpers && config.select_widening_byte_multiply
    {
        products::expose(routine);
    }
    if !routine.blocks.iter().flat_map(|b| &b.ops).any(|op| matches!(op,
        MirOp::Binary { op: MirBinaryOp::UDiv | MirBinaryOp::UMod, width: MirWidth::Word, .. }))
    {
        return;
    }
    let use_def = MirTempUseDefIndex::from_routine(routine);
    for block in &mut routine.blocks {
        let mut extended = BTreeMap::new();
        for op in &mut block.ops {
            match op {
                MirOp::Extend {
                    dst: MirDef::VTemp(id),
                    src,
                    from_width: MirWidth::Byte,
                    to_width: MirWidth::Word,
                    signed: false,
                } if single_captured_value(src, &use_def)
                    && single_captured_value(&MirValue::Def(MirDef::VTemp(*id)), &use_def) =>
                {
                    extended.insert(
                        *id,
                        MirValue::Word {
                            lo: Box::new(src.clone()),
                            hi: Box::new(MirValue::ConstU8(0)),
                        },
                    );
                }
                MirOp::Binary {
                    op: MirBinaryOp::UDiv | MirBinaryOp::UMod,
                    left,
                    right,
                    width: MirWidth::Word,
                    ..
                } => {
                    for value in [left, right] {
                        if let MirValue::Def(MirDef::VTemp(id)) = value {
                            if let Some(replacement) = extended.get(id) {
                                *value = replacement.clone();
                            }
                        }
                    }
                    extended.clear();
                }
                _ => extended.clear(),
            }
        }
    }
}

fn single_captured_value(value: &MirValue, index: &MirTempUseDefIndex) -> bool {
    match value {
        MirValue::ConstU8(_) | MirValue::ConstU16(_) => true,
        MirValue::Def(MirDef::VTemp(id)) => {
            let mut definitions = index.definitions_of_temp(*id);
            definitions
                .next()
                .is_some_and(|first| definitions.all(|other| other.site == first.site))
        }
        MirValue::Def(MirDef::VTempByte { id, byte }) => index
            .unique_definition(MirTempLane {
                temp: *id,
                byte: *byte,
            })
            .is_some(),
        MirValue::Word { lo, hi } => {
            single_captured_value(lo, index) && single_captured_value(hi, index)
        }
        _ => false,
    }
}

pub(super) fn value_is_known_byte(value: &MirValue, temp_widths: &BTreeMap<MirTempId, MirWidth>) -> bool {
    match value {
        MirValue::ConstU8(_) => true,
        MirValue::ConstU16(value) => u8::try_from(*value).is_ok(),
        MirValue::Def(MirDef::VTemp(id)) => temp_widths.get(id) == Some(&MirWidth::Byte),
        MirValue::Def(MirDef::VTempByte { .. }) => true,
        MirValue::Def(MirDef::Reg(_))
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. }
        | MirValue::PointerCell(_) => false,
        MirValue::Word { hi, .. } => {
            matches!(hi.as_ref(), MirValue::ConstU8(0) | MirValue::ConstU16(0))
        }
    }
}

/// Semantic validation shared with the rewrite driver. Cost determines which
/// eligible helper to choose; it cannot make an ineligible signature valid.
pub(in crate::mir6502) fn helper_implements_binary(
    helper: MirRuntimeHelper,
    op: MirBinaryOp,
    width: MirWidth,
    left: &MirValue,
    right: &MirValue,
    widths: &BTreeMap<MirTempId, MirWidth>,
) -> bool {
    if helper_for_binary(op, width) == Some(helper) {
        return true;
    }
    match helper {
        MirRuntimeHelper::MulByte => {
            op == MirBinaryOp::Mul
                && width == MirWidth::Word
                && value_is_known_byte(left, widths)
                && value_is_known_byte(right, widths)
        }
        MirRuntimeHelper::DivU8 | MirRuntimeHelper::ModU8 => {
            op == if helper == MirRuntimeHelper::DivU8 {
                MirBinaryOp::UDiv
            } else {
                MirBinaryOp::UMod
            } && value_is_known_byte(left, widths)
                && value_is_known_byte(right, widths)
        }
        MirRuntimeHelper::DivU16U8 | MirRuntimeHelper::ModU16U8 => {
            op == if helper == MirRuntimeHelper::DivU16U8 {
                MirBinaryOp::UDiv
            } else {
                MirBinaryOp::UMod
            } && width == MirWidth::Word
                && value_is_known_byte(right, widths)
        }
        _ => false,
    }
}

/// Choose the physical signature without producing instructions or requesting a link.
pub(super) fn select_binary(
    binary: &MirOp,
    config: &Mir6502Config,
    widths: &BTreeMap<MirTempId, MirWidth>,
    linked: &[MirRuntimeHelper],
) -> Option<MirRuntimeBinarySelection> {
    let MirOp::Binary {
        op,
        dst,
        left,
        right,
        width,
        ..
    } = binary
    else {
        return None;
    };
    if !config.select_runtime_helpers {
        return None;
    }
    let selection = match (op, width) {
        (MirBinaryOp::Lsh | MirBinaryOp::Rsh, MirWidth::Byte)
            if super::constant_value_u16(right).is_none() =>
        {
            MirRuntimeBinarySelection {
                helper: if *op == MirBinaryOp::Lsh {
                    MirRuntimeHelper::Lsh
                } else {
                    MirRuntimeHelper::Rsh
                },
                input_widths: [MirWidth::Byte; 2],
                result_width: MirWidth::Byte,
            }
        }
        _ => helper_for_typed_binary(
            *op,
            *width,
            left,
            right,
            widths,
            config.select_widening_byte_multiply,
            config.enable_peepholes,
            linked,
        )?,
    };
    let helper = crate::mir6502::byte_products::factors::choose(selection.helper, binary, config);
    let result_width = runtime_helper_result_width(&helper, *width, dst);
    Some(MirRuntimeBinarySelection {
        helper,
        result_width,
        ..selection
    })
}

/// The unfused binary fallback, including argument staging and result capture.
pub(super) fn expand_binary_helper(
    binary: &MirOp, config: &Mir6502Config, layout: &MaterializeLayout,
    widths: &BTreeMap<MirTempId, MirWidth>, linked: &[MirRuntimeHelper], out: &mut Vec<MirOp>,
    planned: Option<MirRuntimeBinarySelection>,
) -> Option<MirRuntimeHelper> {
    let selection = planned.or_else(|| select_binary(binary, config, widths, linked))?;
    let MirOp::Binary { dst, left, right, .. } = binary else { unreachable!() };
    materialize_runtime_helper_binary(selection.helper, Some(dst.clone()), left.clone(), right.clone(),
        selection.input_widths, selection.result_width, layout, widths, out);
    Some(selection.helper)
}

pub(super) fn materialize_runtime_helper_binary(
    helper: MirRuntimeHelper,
    dst: Option<MirDef>,
    left: MirValue,
    right: MirValue,
    input_widths: [MirWidth; 2],
    result_width: MirWidth,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
    out: &mut Vec<MirOp>,
) {
    let (left, right, factor) = match helper {
        MirRuntimeHelper::MulByteShiftAdd { shift } => {
            let (byte, factor) = crate::mir6502::byte_products::factors::arguments(&left, &right, shift)
                .expect("selected shift/add arguments");
            (byte.clone(), MirValue::ConstU8(factor.count), Some(factor))
        }
        _ => (left, right, None),
    };
    let (left_lo, left_hi) = split_value_for_width(left, input_widths[0], layout, temp_widths);
    let (right_lo, right_hi) = split_value_for_width(right, input_widths[1], layout, temp_widths);

    match helper {
        MirRuntimeHelper::MulByte | MirRuntimeHelper::MulByteShiftAdd { .. } | MirRuntimeHelper::DivU8 | MirRuntimeHelper::ModU8 => {}
        MirRuntimeHelper::Mul
        | MirRuntimeHelper::Div
        | MirRuntimeHelper::Mod
        | MirRuntimeHelper::UDiv
        | MirRuntimeHelper::UMod
        | MirRuntimeHelper::DivMod
        | MirRuntimeHelper::UDivMod => {
            materialize_helper_arg_to_mem(
                right_lo.clone(),
                MirMem::FixedZeroPage(MirFixedZpSlot(0x84)),
                out,
            );
            materialize_helper_arg_to_mem(
                right_hi,
                MirMem::FixedZeroPage(MirFixedZpSlot(0x85)),
                out,
            );
        }
        MirRuntimeHelper::Lsh
        | MirRuntimeHelper::Rsh
        | MirRuntimeHelper::DivU16U8
        | MirRuntimeHelper::ModU16U8 => {
            materialize_helper_arg_to_mem(
                right_lo.clone(),
                MirMem::FixedZeroPage(MirFixedZpSlot(0x84)),
                out,
            );
        }
        MirRuntimeHelper::SArgs => {}
        MirRuntimeHelper::Fault(_) => unreachable!("fault has no binary operands"),
        MirRuntimeHelper::Mul32 | MirRuntimeHelper::Div32 | MirRuntimeHelper::Mod32
        | MirRuntimeHelper::UDiv32 | MirRuntimeHelper::UMod32 | MirRuntimeHelper::Lsh32 | MirRuntimeHelper::Rsh32 => {
            unreachable!("wide helper operands are legalized as word lanes")
        }
    }

    materialize_helper_arg_to_reg(left_lo, MirReg::A, out);
    if matches!(
        helper,
        MirRuntimeHelper::MulByte | MirRuntimeHelper::MulByteShiftAdd { .. } | MirRuntimeHelper::DivU8 | MirRuntimeHelper::ModU8
    ) {
        materialize_helper_arg_to_reg(right_lo, MirReg::X, out);
    } else {
        materialize_helper_arg_to_reg(left_hi, MirReg::X, out);
    }
    out.push(binary_call(helper, factor));
    if helper_has_byte_result(helper) && result_width == MirWidth::Word {
        // The physical result is A only. Do not depend on an undocumented X
        // value when adapting a byte remainder to a word source result.
        out.push(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 0,
            width: MirWidth::Byte,
        });
    }
    if let Some(dst) = dst {
        materialize_runtime_helper_result(dst, result_width, out);
    }
}

pub(super) fn binary_call(helper: MirRuntimeHelper, factor: Option<crate::mir6502::MirMulFactor>) -> MirOp {
    let effects = helper_effects(&helper);
    let args = helper_args(&helper);
    MirOp::RuntimeHelper {
        factor,
        helper,
        args,
        result: None,
        additional_results: helper_additional_results(helper),
        effects,
    }
}

fn materialize_helper_arg_to_reg(value: MirValue, reg: MirReg, out: &mut Vec<MirOp>) {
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

fn materialize_helper_arg_to_mem(value: MirValue, dst: MirMem, out: &mut Vec<MirOp>) {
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

fn split_value_for_width(
    value: MirValue,
    width: MirWidth,
    layout: &MaterializeLayout,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
) -> (MirValue, MirValue) {
    match width {
        MirWidth::Byte => (
            match value {
                MirValue::Word { lo, .. } => *lo,
                MirValue::ConstU16(bits) => MirValue::ConstU8(bits as u8),
                value => value,
            },
            MirValue::ConstU8(0),
        ),
        MirWidth::Word => split_value_with_temp_widths(value, layout, temp_widths),
    }
}

pub(super) fn runtime_helper_result_width(
    helper: &MirRuntimeHelper,
    width: MirWidth,
    dst: &MirDef,
) -> MirWidth {
    match (helper, width) {
        (MirRuntimeHelper::MulByte | MirRuntimeHelper::MulByteShiftAdd { .. }, _) => MirWidth::Word,
        (MirRuntimeHelper::Mul, MirWidth::Byte) if split_def(dst.clone()).is_some() => {
            MirWidth::Word
        }
        _ => width,
    }
}

fn materialize_runtime_helper_result(dst: MirDef, width: MirWidth, out: &mut Vec<MirOp>) {
    match width {
        MirWidth::Byte => out.push(MirOp::Move {
            dst,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }),
        MirWidth::Word => {
            if let Some((lo_dst, hi_dst)) = split_def(dst.clone()) {
                out.push(MirOp::Move {
                    dst: lo_dst,
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                });
                out.push(MirOp::Move {
                    dst: hi_dst,
                    src: MirValue::Def(MirDef::Reg(MirReg::X)),
                    width: MirWidth::Byte,
                });
            } else {
                out.push(MirOp::Move {
                    dst,
                    src: MirValue::Word {
                        lo: Box::new(MirValue::Def(MirDef::Reg(MirReg::A))),
                        hi: Box::new(MirValue::Def(MirDef::Reg(MirReg::X))),
                    },
                    width: MirWidth::Word,
                });
            }
        }
    }
}
