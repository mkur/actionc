//! Expose unsigned operand widths to the regular word helper selector.
//! Never reload the byte's original storage or change its computation.
use super::{MirTempUseDefIndex, value_is_known_byte};
use crate::mir6502::analysis::{sites::MirSite, use_def::{MirTempLane, MirTempRequirement}};
use crate::mir6502::ir::*;
use crate::mir6502::materialize::{collect_routine_temp_widths, constant_value_u16};
use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet};

/// A full word product on the original block. Constants and zero high
/// lanes stay in the operands so helper selection can use the typed values.
struct Product {
    inputs: [MirValue; 2],
    remove: [Option<usize>; 2],
}

struct Captures<'a> {
    widths: &'a BTreeMap<MirTempId, MirWidth>,
    index: &'a MirTempUseDefIndex,
    block: MirBlockId,
}

impl Captures<'_> {
    fn byte(&self, value: &MirValue, before: usize) -> bool {
        if !value_is_known_byte(value, self.widths) {
            return false;
        }
        let lane = match value {
            MirValue::ConstU8(_) | MirValue::ConstU16(_) => return true,
            MirValue::Word { lo, .. } => return self.byte(lo, before),
            MirValue::Def(MirDef::VTemp(temp)) => MirTempLane {
                temp: *temp,
                byte: 0,
            },
            MirValue::Def(MirDef::VTempByte { id, byte }) => MirTempLane {
                temp: *id,
                byte: *byte,
            },
            _ => return false,
        };
        self.index
            .unique_definition(lane)
            .is_some_and(|def| match def.site {
                MirSite::BlockEntry { block } => block == self.block,
                MirSite::Op { block, op_index } => block == self.block && op_index < before,
                MirSite::Terminator { .. } => false,
            })
    }

    fn operand(
        &self,
        value: &MirValue,
        ops: &[MirOp],
        at: usize,
    ) -> Option<(MirValue, Option<usize>)> {
        if self.byte(value, at) {
            return Some((value.clone(), None));
        }
        let MirValue::Def(MirDef::VTemp(id)) = value else {
            return None;
        };
        let product = MirSite::Op {
            block: self.block,
            op_index: at,
        };
        let definition = |byte| {
            self.index
                .unique_definition(MirTempLane { temp: *id, byte })
        };
        let source = definition(0)?.site;
        let MirSite::Op { block, op_index } = source else {
            return None;
        };
        if block != self.block
            || op_index >= at
            || definition(1)?.site != source
            || self
                .index
                .uses_of_temp(*id)
                .iter()
                .any(|u| u.site != product || u.requirement != MirTempRequirement::Full(*id))
        {
            return None;
        }
        let MirOp::Extend {
            dst: MirDef::VTemp(dst),
            src,
            from_width: MirWidth::Byte,
            to_width: MirWidth::Word,
            signed: false,
        } = &ops[op_index]
        else {
            return None;
        };
        if dst != id || !self.byte(src, op_index) {
            return None;
        }
        let word = MirValue::Word {
            lo: Box::new(src.clone()),
            hi: Box::new(MirValue::ConstU8(0)),
        };
        Some((word, Some(op_index)))
    }
}

pub(in crate::mir6502::materialize) fn captured_byte(
    widths: &BTreeMap<MirTempId, MirWidth>, index: &MirTempUseDefIndex,
    block: &MirBlock, at: usize, value: &MirValue,
) -> Option<(MirDef, bool)> {
    let (value, remove) = Captures { widths, index, block: block.id }
        .operand(value, &block.ops, at)?;
    if remove.is_some_and(|i| i + 1 != at) {
        return None;
    }
    let low = match value {
        MirValue::Word {lo, ..} => *lo,
        other => other,
    };
    match low {
        MirValue::Def(def @ (MirDef::VTemp(_) | MirDef::VTempByte { .. })) =>
            Some((def, remove.is_some())),
        _ => None,
    }
}

fn load_defines(load: &MirOp, value: &MirValue) -> bool {
    matches!((load, value), (
        MirOp::Load { dst, width: MirWidth::Byte, src: MirAddr::Direct(_) },
        MirValue::Def(def)
    ) if dst == def)
}

/// All operations between the earliest removed extension and the product
/// must belong to these captures. Never search past a barrier or extra load.
fn adjacent(
    before: &[MirOp],
    remove: [Option<usize>; 2],
    inputs: [&MirValue; 2],
) -> bool {
    let Some(first) = remove.into_iter().flatten().min() else {
        return false;
    };
    match &before[first + 1..] {
        [] => true,
        [MirOp::Extend { .. }] => remove.contains(&Some(first + 1)),
        // CARD(a) * b may capture b after extending a. This load must
        // supply the other operand unchanged. Volatile reads have their
        // own operation or explicit ordering barriers in lowered MIR.
        [load] => match remove {
            [Some(_), None] => load_defines(load, inputs[1]),
            [None, Some(_)] => load_defines(load, inputs[0]),
            _ => false,
        },
        [load, MirOp::Extend { src, .. }] => {
            remove.contains(&Some(first + 2)) && load_defines(load, src)
        }
        _ => false,
    }
}

fn word_products(block: &MirBlock) -> impl Iterator<Item = (usize, &MirValue, &MirValue)> {
    block.ops.iter().enumerate().filter_map(|(at, op)| {
        let MirOp::Binary {
            op: MirBinaryOp::Mul,
            width: MirWidth::Word,
            left,
            right,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
            ..
        } = op
        else {
            return None;
        };
        // Constant shifts and zero products do not need a multiplier.
        if [left, right]
            .into_iter()
            .filter_map(constant_value_u16)
            .any(|factor| factor == 0 || factor.is_power_of_two())
        {
            return None;
        }
        Some((at, left, right))
    })
}

fn widened<'a>(
    before: &[MirOp],
    left: &MirValue,
    right: &MirValue,
    captures: impl FnOnce() -> Captures<'a>,
) -> Option<Product> {
    if !matches!(
        before,
        [.., MirOp::Extend { signed: false, .. }]
            | [
                ..,
                MirOp::Extend { signed: false, .. },
                MirOp::Load {
                    width: MirWidth::Byte,
                    ..
                }
            ]
    ) {
        return None;
    }
    let captures = captures();
    let (a, first) = captures.operand(left, before, before.len())?;
    let (b, second) = captures.operand(right, before, before.len())?;
    let remove = [first, second];
    adjacent(before, remove, [left, right]).then_some(Product {
        inputs: [a, b],
        remove,
    })
}

fn products<'a>(
    block: &'a MirBlock,
    captures: impl Fn() -> Captures<'a> + 'a,
) -> impl Iterator<Item = (usize, Product)> + 'a {
    word_products(block).filter_map(move |(at, left, right)| {
        let product = widened(&block.ops[..at], left, right, &captures)?;
        Some((at, product))
    })
}

pub(in crate::mir6502) fn might_benefit(routine: &MirRoutine) -> bool {
    let index = LazyCell::new(|| MirTempUseDefIndex::from_routine(routine));
    let widths = LazyCell::new(|| collect_routine_temp_widths(routine));
    routine.blocks.iter().any(|block| {
        products(block, || Captures {
            widths: &widths,
            index: &index,
            block: block.id,
        })
        .next()
        .is_some()
    })
}

/// A lone widened call typically saves 16 bytes, less than the 32-byte
/// MultB body. Prefer it if MultB is already needed, if it replaces the
/// last MultI call, or if several sites can share the cost. This estimate
/// never authorizes a rewrite. Each operand still needs the proof in expose.
pub(in crate::mir6502) fn prefer_widened_products(program: &MirProgram) -> bool {
    let mut candidates = 0;
    let mut needs_byte = false;
    let mut needs_word = false;
    for routine in &program.routines {
        let index = LazyCell::new(|| MirTempUseDefIndex::from_routine(routine));
        let widths = LazyCell::new(|| collect_routine_temp_widths(routine));
        for block in &routine.blocks {
            let captures = || Captures {
                widths: &widths,
                index: &index,
                block: block.id,
            };
            for (at, left, right) in word_products(block) {
                if value_is_known_byte(left, &widths) && value_is_known_byte(right, &widths) {
                    needs_byte = true;
                } else if widened(&block.ops[..at], left, right, captures).is_some() {
                    candidates += 1;
                } else {
                    needs_word = true;
                }
                if candidates >= 2 || (candidates == 1 && needs_byte) {
                    return true;
                }
            }
        }
    }
    candidates == 1 && !needs_word
}

pub(super) fn expose(routine: &mut MirRoutine) {
    // All proofs refer to one immutable routine. Applying a batch cannot
    // change the sites used to prove another product or its outgoing uses.
    let index = LazyCell::new(|| MirTempUseDefIndex::from_routine(routine));
    let widths = LazyCell::new(|| collect_routine_temp_widths(routine));
    let mut changes = Vec::new();
    for (i, block) in routine.blocks.iter().enumerate() {
        let batch: Vec<_> = products(block, || Captures {
            widths: &widths,
            index: &index,
            block: block.id,
        })
        .collect();
        if !batch.is_empty() {
            changes.push((i, batch));
        }
    }
    for (i, batch) in changes {
        let ops = &mut routine.blocks[i].ops;
        let mut removed = BTreeSet::new();
        for (at, product) in batch {
            let MirOp::Binary { left, right, .. } = &mut ops[at] else {
                unreachable!()
            };
            [*left, *right] = product.inputs;
            removed.extend(product.remove.into_iter().flatten());
        }
        let mut site = 0;
        ops.retain(|_| {
            let keep = !removed.contains(&site);
            site += 1;
            keep
        });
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
        assert!(!might_benefit(&r));
        let before = r.clone();
        expose_inputs(&mut r);
        assert_eq!(r, before);
    }

    #[test]
    fn one_extension_can_supply_both_operands_but_not_an_edge() {
        let mut r = routine("CARD(a)*40");
        let MirOp::Binary { left, right, .. } = &mut r.blocks[0].ops[2] else {
            panic!()
        };
        *right = left.clone();
        let MirValue::Def(MirDef::VTemp(id)) = *left else {
            panic!()
        };
        // Even a lane read at the same site would dangle after removal.
        let mut partial = r.clone();
        let MirOp::Binary { right, .. } = &mut partial.blocks[0].ops[2] else { panic!() };
        *right = MirValue::Def(MirDef::VTempByte { id, byte: 0 });
        assert!(!might_benefit(&partial));
        unchanged(partial);
        let mut other = r.clone();
        other.blocks[0].terminator = MirTerminator::Jump(MirEdge {
            target: MirBlockId(1),
            args: vec![MirEdgeArg {
                value: MirValue::Def(MirDef::VTempByte { id, byte: 1 }),
                width: MirWidth::Byte,
            }],
        });
        assert!(!might_benefit(&other));
        unchanged(other);
        assert!(might_benefit(&r));
        expose_inputs(&mut r);
        assert!(
            matches!(&r.blocks[0].ops[1], MirOp::Binary { left, right, .. }
            if left == right && matches!(left, MirValue::Word { .. }))
        );
    }

    #[test]
    fn prove_the_whole_block_before_removing_extensions() {
        let mut r = routine("CARD(a)*40 d=CARD(b)*24");
        assert!(might_benefit(&r));
        expose_inputs(&mut r);
        assert!(!might_benefit(&r));
        let ops = &r.blocks[0].ops;
        assert_eq!(
            ops.iter()
                .filter(|op| matches!(
                    op,
                    MirOp::Binary {
                        op: MirBinaryOp::Mul,
                        ..
                    }
                ))
                .count(),
            2
        );
        assert!(!ops.iter().any(|op| matches!(op, MirOp::Extend { .. })));

        let mut r = routine("CARD(a)*40");
        let capture = r.blocks[0].ops.remove(0);
        r.blocks[0].ops.push(capture);
        assert!(!might_benefit(&r));
        unchanged(r);
    }

    #[test]
    fn only_a_load_capturing_the_peer_can_follow_the_extension() {
        for expr in ["CARD(a)*b", "CARD(a)*a", "CARD(a+1)*b"] {
            for swapped in [false, true] {
                let mut r = routine(expr);
                let ops = &mut r.blocks[0].ops;
                let at = ops.iter().position(|op| matches!(op, MirOp::Binary { op: MirBinaryOp::Mul, .. })).unwrap();
                let MirOp::Load { dst: peer, .. } = &ops[at - 1] else { panic!("{expr}") };
                let peer = MirValue::Def(peer.clone());
                let MirOp::Extend { src, .. } = &ops[at - 2] else { panic!() };
                let widened = MirValue::Word { lo: Box::new(src.clone()), hi: Box::new(MirValue::ConstU8(0)) };
                if swapped {
                    let MirOp::Binary { left, right, .. } = &mut ops[at] else { panic!() };
                    std::mem::swap(left, right);
                }
                let mut expected = ops.clone();
                expected.remove(at - 2);
                let MirOp::Binary { left, right, .. } = &mut expected[at - 1] else { panic!() };
                (*left, *right) = if swapped { (peer, widened) } else { (widened, peer) };
                assert!(might_benefit(&r));
                expose_inputs(&mut r);
                assert_eq!(r.blocks[0].ops, expected);
            }
        }
        let base = routine("CARD(a)*b");
        let mut r = base.clone();
        let MirOp::Binary { right, .. } = &mut r.blocks[0].ops[3] else { panic!() };
        *right = MirValue::ConstU8(40);
        unchanged(r);
        let mut r = base.clone();
        let MirOp::Load { src, .. } = &mut r.blocks[0].ops[2] else { panic!() };
        *src = MirAddr::PointerCell { ptr: MirMem::Absolute(0x600), offset: 0 };
        unchanged(r);
        for extra in [
            MirOp::Barrier { effects: MirEffects::default() },
            MirOp::ReadVolatileByte { source: MirMem::Absolute(0xd20a) },
            MirOp::MachineBlock { id: MirMachineBlockId(0), effects: MirEffects::default() },
            base.blocks[0].ops[4].clone(),
        ] {
            let mut r = base.clone();
            r.blocks[0].ops.insert(2, extra);
            unchanged(r);
        }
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
