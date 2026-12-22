//! Expose unsigned operand widths to the regular word helper selector.
//! Never reload the byte's original storage or change its computation.
use super::{MirTempUseDefIndex, single_captured_value, value_is_known_byte};
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::*;
use crate::mir6502::materialize::collect_routine_temp_widths;
use std::collections::BTreeMap;

fn operand(
    value: &MirValue,
    preceding: &[MirOp],
    site: MirSite,
    widths: &BTreeMap<MirTempId, MirWidth>,
    index: &MirTempUseDefIndex,
) -> Option<(MirValue, Option<usize>)> {
    if value_is_known_byte(value, widths) && single_captured_value(value, index) {
        return Some((value.clone(), None));
    }
    let MirValue::Def(MirDef::VTemp(id)) = value else {
        return None;
    };
    if !single_captured_value(value, index)
        || !index.uses_of_temp(*id).iter().all(|u| u.site == site)
    {
        return None;
    }
    // CARD(a) * CARD(b) can capture b between the two extensions. The
    // load stays exactly where it was and must feed the second extension.
    let mut second = None;
    for (i, op) in preceding.iter().enumerate().rev().take(3) {
        match op {
            MirOp::Extend {
                dst: MirDef::VTemp(dst),
                src,
                from_width: MirWidth::Byte,
                to_width: MirWidth::Word,
                signed: false,
            } if single_captured_value(src, index) && value_is_known_byte(src, widths) => {
                if dst == id {
                    return Some((
                        MirValue::Word {
                            lo: Box::new(src.clone()),
                            hi: Box::new(MirValue::ConstU8(0)),
                        },
                        Some(i),
                    ));
                }
                second = Some(src);
            }
            MirOp::Load { dst, width: MirWidth::Byte, .. } if matches!(second, Some(MirValue::Def(def)) if def == dst) =>
                {}
            _ => break,
        }
    }
    None
}

// Use the very same operand proof when deciding whether to pay for a
// second image. Delay the indexes until we see a nontrivial word product.
pub(in crate::mir6502) fn might_benefit(routine: &MirRoutine) -> bool {
    use crate::mir6502::materialize::constant_value_u16;
    let index = std::cell::LazyCell::new(|| MirTempUseDefIndex::from_routine(routine));
    let widths = std::cell::LazyCell::new(|| collect_routine_temp_widths(routine));
    routine.blocks.iter().any(|block| {
        block.ops.windows(2).enumerate().any(|(i, pair)| {
            let [
                MirOp::Extend { signed: false, .. },
                MirOp::Binary {
                    op: MirBinaryOp::Mul,
                    width: MirWidth::Word,
                    left,
                    right,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                    ..
                },
            ] = pair
            else {
                return false;
            };
            if [left, right]
                .into_iter()
                .filter_map(constant_value_u16)
                .any(|factor| factor == 0 || factor.is_power_of_two())
            {
                return false;
            }
            let site = MirSite::Op { block: block.id, op_index: i + 1 };
            let before = &block.ops[..=i];
            let Some((_, a)) = operand(left, before, site, &widths, &index) else { return false };
            let Some((_, b)) = operand(right, before, site, &widths, &index) else { return false };
            a.is_some() || b.is_some()
        })
    })
}

pub(super) fn expose(routine: &mut MirRoutine, index: &MirTempUseDefIndex) {
    if !routine
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .any(|op| matches!(op, MirOp::Binary { op: MirBinaryOp::Mul, width: MirWidth::Word, .. }))
    {
        return;
    }
    let widths = collect_routine_temp_widths(routine);
    for block in &mut routine.blocks {
        let mut removed = std::collections::BTreeSet::new();
        for i in 1..block.ops.len() {
            let (before, tail) = block.ops.split_at_mut(i);
            let MirOp::Binary {
                op: MirBinaryOp::Mul,
                width: MirWidth::Word,
                left,
                right,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
                ..
            } = &mut tail[0]
            else {
                continue;
            };
            let site = MirSite::Op { block: block.id, op_index: i };
            let (Some((a, first)), Some((b, second))) = (
                operand(left, before, site, &widths, index),
                operand(right, before, site, &widths, index),
            ) else {
                continue;
            };
            if first.is_none() && second.is_none() {
                continue;
            }
            *left = a;
            *right = b;
            removed.extend(first);
            removed.extend(second);
        }
        // Keep site indices stable until all queries on the original block finish.
        if !removed.is_empty() {
            let mut i = 0;
            block.ops.retain(|_| {
                let keep = !removed.contains(&i);
                i += 1;
                keep
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::Mir6502Config;
    use crate::mir6502::materialize::runtime::{
        expose_zero_extended_binary_inputs, helper_implements_binary,
    };

    fn routine(expr: &str) -> MirRoutine {
        let source = format!("BYTE a,b CARD c,d PROC Main() c={expr} RETURN");
        let ast = crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let nir = crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model),
        ))
        .unwrap();
        crate::mir6502::lower_program(&nir).unwrap().routines.remove(0)
    }

    fn expose_inputs(r: &mut MirRoutine) {
        expose_zero_extended_binary_inputs(
            r,
            &Mir6502Config {
                enable_widened_byte_products: true,
                select_widening_byte_multiply: true,
                ..Mir6502Config::optimized()
            },
        );
    }

    #[test]
    fn both_orders_and_two_captures_keep_the_full_product_and_byte_computation() {
        for expr in ["CARD(a)*40", "255*CARD(a+1)", "CARD(a)*CARD(b)"] {
            let mut r = routine(expr);
            let producers = |r: &MirRoutine| {
                r.blocks[0]
                    .ops
                    .iter()
                    .filter(|op| {
                        matches!(
                            op,
                            MirOp::Load { .. }
                                | MirOp::Binary { op: MirBinaryOp::Add, width: MirWidth::Byte, .. }
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            };
            let before = producers(&r);
            expose_inputs(&mut r);
            assert_eq!(producers(&r), before);
            assert!(!r.blocks[0].ops.iter().any(|op| matches!(op, MirOp::Extend { .. })), "{expr}");
            let MirOp::Binary { op, width, left, right, .. } = &r.blocks[0].ops[before.len()]
            else {
                panic!("{expr}")
            };
            assert_eq!((*op, *width), (MirBinaryOp::Mul, MirWidth::Word));
            assert!(helper_implements_binary(
                MirRuntimeHelper::MulByte,
                *op,
                *width,
                left,
                right,
                &collect_routine_temp_widths(&r)
            ));
        }
    }

    fn unchanged(mut r: MirRoutine) {
        let before = r.clone();
        expose_inputs(&mut r);
        assert_eq!(r, before);
    }

    #[test]
    fn refuses_unsafe_or_unprofitable_substitution() {
        for expr in ["CARD(a)*511", "CARD(a)*d", "d*CARD(b)"] {
            unchanged(routine(expr));
        }
        let base = routine("CARD(a)*40");
        let mut r = base.clone();
        let MirOp::Extend { signed, .. } = &mut r.blocks[0].ops[1] else { panic!() };
        *signed = true;
        unchanged(r);
        let mut r = base.clone();
        let MirOp::Binary { carry_out, .. } = &mut r.blocks[0].ops[2] else { panic!() };
        *carry_out = MirCarryOut::Produce;
        unchanged(r);
        let mut r = base.clone();
        r.blocks[0].ops.insert(2, MirOp::Barrier { effects: MirEffects::default() });
        unchanged(r);
        // Repeated definitions of the capture or extension and an additional
        // use of the extended word must all leave the original pair intact.
        for i in 0..=2 {
            let mut r = base.clone();
            r.blocks[0].ops.push(base.blocks[0].ops[i].clone());
            unchanged(r);
        }
    }
}
