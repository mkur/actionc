//! Construct a typed alternative on the retained pre-home program. Indices
//! are local to one scan. Only typed identities survive a comparison.
use super::{FreshTemps, collect_routine_temp_widths, constant_value_u16, narrowing, runtime};
use crate::mir6502::{
    analysis::{
        sites::MirSite,
        use_def::{MirTempLane, MirTempRequirement, MirTempUseDefIndex},
    },
    byte_products::scales::{self, Scale},
    ir::*,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct Site {
    pub owner: RoutineId,
    pub block: MirBlockId,
    pub ordinal: usize,
    pub products: usize,
    pub literal: u8,
    pub form: Scale,
    pub width: MirWidth,
    pub low: bool,
    input: MirDef,
    product: MirTempId,
    result: MirDef,
    extension: bool,
    truncate: bool,
}

fn factor(op: &MirOp) -> Option<(&MirValue, u8, Scale)> {
    let MirOp::Binary {
        op: MirBinaryOp::Mul,
        left,
        right,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
        dst: MirDef::VTemp(_),
        ..
    } = op
    else {
        return None;
    };
    let (value, literal) = match (constant_value_u16(left), constant_value_u16(right)) {
        (Some(k), None) => (right, k),
        (None, Some(k)) => (left, k),
        _ => return None,
    };
    let k = u8::try_from(literal).ok()?;
    let form = scales::forms(k).next()?;
    (!matches!(form, Scale::Shift(_))).then_some((value, k, form))
}

fn possible_in(r: &MirRoutine) -> bool {
    r.blocks
        .iter()
        .flat_map(|b| &b.ops)
        .any(|op| factor(op).is_some())
}

pub(in crate::mir6502) fn possible(p: &MirProgram) -> bool {
    p.routines.iter().any(possible_in)
}

fn scan(r: &MirRoutine) -> Vec<(Site, usize)> {
    let widths = collect_routine_temp_widths(r);
    let index = MirTempUseDefIndex::from_routine(r);
    let mut sites = vec![];
    for block in &r.blocks {
        if r.frame
            .row_reads
            .iter()
            .any(|read| read.block == block.id && read.product.is_some())
        {
            continue;
        }
        let mul = || {
            block.ops.iter().enumerate().filter(|(_, op)| {
                matches!(
                    op,
                    MirOp::Binary {
                        op: MirBinaryOp::Mul,
                        ..
                    }
                )
            })
        };
        let products = mul().count();
        for (ordinal, (at, op)) in mul().enumerate() {
            let Some((value, literal, form)) = factor(op) else {
                continue;
            };
            let MirOp::Binary {
                dst: MirDef::VTemp(t),
                width,
                ..
            } = op
            else {
                continue;
            };
            let Some((input, extension)) =
                runtime::products::captured_byte(&widths, &index, block, at, value)
            else {
                continue;
            };
            let here = MirSite::Op {
                block: block.id,
                op_index: at,
            };
            if index
                .unique_definition(MirTempLane { temp: *t, byte: 0 })
                .is_none()
                || index.definitions_of_temp(*t).any(|d| d.site != here)
            {
                continue;
            }
            // Native BYTE multiplication also returns a high byte in X.
            // Only project when the actual consumer discards that lane.
            let uses = index.uses_of_temp(*t);
            let trunc = narrowing::truncation_of(block.ops.get(at + 1), *t).filter(|_| {
                uses.len() == 1
                    && uses[0].site
                        == (MirSite::Op {
                            block: block.id,
                            op_index: at + 1,
                        })
            });
            let lane = !uses.is_empty()
                && uses.iter().all(|u| {
                    u.requirement == MirTempRequirement::Exact(MirTempLane { temp: *t, byte: 0 })
                });
            let result = if let Some(low) = trunc {
                MirDef::VTemp(*low)
            } else if lane {
                MirDef::VTempByte { id: *t, byte: 0 }
            } else {
                MirDef::VTemp(*t)
            };
            sites.push((
                Site {
                    owner: r.id,
                    block: block.id,
                    ordinal,
                    products,
                    literal,
                    form,
                    input,
                    product: *t,
                    width: *width,
                    low: lane || trunc.is_some(),
                    result,
                    extension,
                    truncate: trunc.is_some(),
                },
                at,
            ));
        }
    }
    sites
}

pub(in crate::mir6502) fn discover(p: &MirProgram) -> Vec<Site> {
    p.routines
        .iter()
        .filter(|r| possible_in(r))
        .flat_map(|r| {
            let mut r = r.clone();
            narrowing::narrow_discarded_high_arithmetic(&mut r);
            scan(&r).into_iter().map(|(site, _)| site)
        })
        .collect()
}

fn binary(op: MirBinaryOp, dst: MirDef, left: MirValue, right: MirValue, width: MirWidth) -> MirOp {
    MirOp::Binary {
        op,
        dst,
        left,
        right,
        width,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    }
}

fn expand(site: &Site, mut temp: impl FnMut() -> MirDef) -> Vec<MirOp> {
    use MirBinaryOp::{Add, Lsh, Rsh, Sub};
    use MirValue::{ConstU8 as K, Def};
    use MirWidth::{Byte, Word};
    let (op, p, q) = match site.form {
        Scale::Add { p, q } => (Add, p, q),
        Scale::Sub { p, q } => (Sub, p, q),
        Scale::Shift(_) => unreachable!(),
    };
    let mut ops = vec![];
    let input = Def(site.input.clone());
    let mut shifted = |dir, n| {
        let dst = temp();
        ops.push(binary(dir, dst.clone(), input.clone(), K(n), Byte));
        Def(dst)
    };
    let hi = if site.low || p == 8 {
        input.clone()
    } else {
        shifted(Rsh, 8 - p)
    };
    let lo = if p == 8 { K(0) } else { shifted(Lsh, p) };
    let word = |lo, hi| MirValue::Word {
        lo: Box::new(lo),
        hi: Box::new(hi),
    };
    // Word arithmetic owns the complete carry/borrow chain. A trailing
    // shift is lowered in native steps even when q exceeds three.
    let (left, right, width) = if site.low {
        (lo, input, Byte)
    } else {
        (word(lo, hi), word(input, K(0)), Word)
    };
    let mut dst = if q == 0 { site.result.clone() } else { temp() };
    ops.push(binary(op, dst.clone(), left, right, width));
    let mut remaining = q;
    while remaining > 0 {
        let n = if site.low { remaining } else { 1 };
        remaining -= n;
        let src = Def(dst);
        dst = if remaining == 0 {
            site.result.clone()
        } else {
            temp()
        };
        ops.push(binary(Lsh, dst.clone(), src, K(n), width));
    }
    ops
}

pub(in crate::mir6502) fn apply(input: &MirProgram, selected: &[Site]) -> Option<MirProgram> {
    let mut program = input.clone();
    let mut applied = 0;
    for r in &mut program.routines {
        if !selected.iter().any(|s| s.owner == r.id) {
            continue;
        }
        narrowing::narrow_discarded_high_arithmetic(r);
        let mut fresh = FreshTemps::new(&r.temps);
        for (site, at) in scan(r).into_iter().rev() {
            if !selected.contains(&site) {
                continue;
            }
            let b = r.blocks.iter_mut().find(|b| b.id == site.block)?;
            let ops = expand(&site, || MirDef::VTemp(fresh.fresh(&mut r.temps)));
            b.ops.splice(
                at - usize::from(site.extension)..=at + usize::from(site.truncate),
                ops,
            );
            applied += 1;
        }
    }
    (applied != 0 && applied == selected.len()).then_some(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{self as mir, Mir6502Config};
    fn input(body: &str) -> MirProgram {
        mir::lower_program(&crate::mir6502::byte_products::tests::nir(body)).unwrap()
    }

    #[test]
    fn captured_products_materialize_without_calls() {
        for body in [
            "c=7*CARD(a) d=CARD(b)*20 e=255*a f=b*40",
            "b=a*20",
            "b=a*20+1",
        ] {
            let p = input(body);
            assert!(possible(&p));
            let sites = discover(&p);
            assert_eq!(sites.len(), body.matches('*').count(), "{sites:?}");
            assert_eq!(sites[0].low, body.starts_with("b="), "{sites:?}");
            let new = apply(&p, &sites).unwrap();
            mir::verify_program(&new, MirPhase::PreMaterialization).unwrap();
            let out = mir::materialize_program(new, &Mir6502Config::optimized()).unwrap();
            assert!(
                !out.routines
                    .iter()
                    .flat_map(|r| &r.blocks)
                    .flat_map(|b| &b.ops)
                    .any(|op| matches!(op, MirOp::RuntimeHelper { .. }))
            );
        }
    }

    #[test]
    fn reject_changed_inputs_and_unproved_operands() {
        let p = input("c=CARD(a)*7");
        let s = discover(&p);
        assert!(apply(&input("c=CARD(a)*9"), &s).is_none());
        for body in ["c=w*7", "c=a*b", "c=a*8", "c=a*11"] {
            assert!(discover(&input(body)).is_empty());
        }
    }

    #[test]
    fn both_orders_and_widths_stay_native_for_every_selected_factor() {
        for k in 2u8..=255 {
            if !matches!(
                scales::forms(k).next(),
                Some(Scale::Add { .. } | Scale::Sub { .. })
            ) {
                continue;
            }
            let p = input(&format!("c=CARD(a)*{k} d={k}*b b=a*{k} a={k}*CARD(b)"));
            let sites = discover(&p);
            assert_eq!(
                sites.iter().map(|s| s.low).collect::<Vec<_>>(),
                [false, false, true, true]
            );
            let new = apply(&p, &sites).unwrap();
            let out = mir::materialize_program(new, &Mir6502Config::optimized()).unwrap();
            assert!(out.runtime_helpers.is_empty(), "{k}");
        }
    }
}
