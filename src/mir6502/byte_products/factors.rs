//! Two-set-bit byte products. The key fixes the unrolled tail. Each
//! invocation separately proves its nonzero loop count against the literal.
use crate::mir6502::ir::*;
use crate::mir6502::{Mir6502Config, runtime_contracts};

pub(in crate::mir6502) fn decode(literal: u8) -> Option<(MirMulFactor, u8)> {
    super::scales::forms(literal).find_map(|form| match form {
        super::scales::Scale::Add { p, q } => Some((MirMulFactor { literal, count: p }, q)),
        _ => None,
    })
}

pub(in crate::mir6502) fn valid(helper: MirRuntimeHelper, factor: Option<MirMulFactor>) -> bool {
    match (helper, factor) {
        (MirRuntimeHelper::MulByteShiftAdd { shift }, Some(factor)) => {
            decode(factor.literal) == Some((factor, shift))
        }
        (MirRuntimeHelper::MulByteShiftAdd { .. }, None) | (_, Some(_)) => false,
        (_, None) => true,
    }
}

pub(in crate::mir6502) fn arguments<'a>(
    left: &'a MirValue,
    right: &'a MirValue,
    shift: u8,
) -> Option<(&'a MirValue, MirMulFactor)> {
    let literal = |v: &MirValue| match v {
        MirValue::ConstU8(k) => Some(*k),
        MirValue::ConstU16(k) => u8::try_from(*k).ok(),
        _ => None,
    };
    let (value, k) = match (literal(left), literal(right)) {
        (Some(k), None) => (right, k),
        (None, Some(k)) => (left, k),
        _ => return None,
    };
    // Only transpose a literal and a captured value. Never change when
    // a register or a pointer cell is read.
    let low = match value {
        MirValue::Word { lo, hi }
            if matches!(**hi, MirValue::ConstU8(0) | MirValue::ConstU16(0)) =>
        {
            lo.as_ref()
        }
        other => other,
    };
    if !matches!(
        low,
        MirValue::Def(MirDef::VTemp(_) | MirDef::VTempByte { .. })
    ) {
        return None;
    }
    let (factor, q) = decode(k)?;
    (q == shift).then_some((value, factor))
}

pub(in crate::mir6502) fn choose(
    helper: MirRuntimeHelper,
    binary: &MirOp,
    config: &Mir6502Config,
) -> MirRuntimeHelper {
    if helper == MirRuntimeHelper::MulByte
        && let Some(shift @ 0..=3) = config.byte_product_shift
        && let MirOp::Binary {
            op: MirBinaryOp::Mul,
            width: MirWidth::Word,
            left,
            right,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
            ..
        } = binary
        && arguments(left, right, shift).is_some()
    {
        return MirRuntimeHelper::MulByteShiftAdd { shift };
    }
    helper
}

pub(in crate::mir6502) fn immediate(op: &MirOp, reg: MirReg) -> Option<u8> {
    match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(r),
            value,
            width: MirWidth::Byte,
        } if *r == reg => u8::try_from(*value).ok(),
        MirOp::Move {
            dst: MirDef::Reg(r),
            src: MirValue::ConstU8(k),
            width: MirWidth::Byte,
        } if *r == reg => Some(*k),
        _ => None,
    }
}

pub(in crate::mir6502) fn valid_site(
    helper: MirRuntimeHelper,
    factor: Option<MirMulFactor>,
    before: &[MirOp],
    program: &MirProgram,
    bindings_ready: bool,
    phase: MirPhase,
) -> bool {
    if !valid(helper, factor) {
        return false;
    }
    let Some(factor) = factor else { return true };
    phase != MirPhase::PreMaterialization
        && before.last().and_then(|op| immediate(op, MirReg::X)) == Some(factor.count)
        && (!bindings_ready || runtime_contracts::selected_helper(program, helper).is_some())
}

/// Only a prefilter. Late cleanup can change which products survive.
pub(super) fn possible(program: &MirProgram) -> bool {
    program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .any(|op| {
            let MirOp::Binary {
                op: MirBinaryOp::Mul,
                width: MirWidth::Word,
                left,
                right,
                ..
            } = op
            else {
                return false;
            };
            [left, right].into_iter().any(|value| {
                let k = match value {
                    MirValue::ConstU8(n) => Some(*n),
                    MirValue::ConstU16(n) => u8::try_from(*n).ok(),
                    _ => None,
                };
                matches!(k.and_then(decode), Some((_, 0..=3)))
            })
        })
}

// Compare surviving calls in order, never their op indices, spill IDs or
// resolved addresses. For a swap, a direct LDX becomes a direct LDA.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Group {
    pub shift: u8,
    pub sites: Vec<(RoutineId, MirBlockId, MirMulFactor)>,
}

pub(super) fn setup(before: &[MirOp]) -> Option<u8> {
    let (last, prefix) = before.split_last()?;
    if let Some(literal) = immediate(last, MirReg::X) {
        return Some(literal);
    }
    if matches!(
        last,
        MirOp::Load {
            src: MirAddr::Direct(_),
            dst: MirDef::Reg(MirReg::X),
            width: MirWidth::Byte,
        }
    ) {
        return immediate(prefix.last()?, MirReg::A);
    }
    None
}

pub(super) fn group(
    program: &MirProgram,
    expected: MirRuntimeHelper,
) -> Result<Group, &'static str> {
    let is_product = |h| {
        matches!(
            h,
            MirRuntimeHelper::MulByte | MirRuntimeHelper::MulByteShiftAdd { .. }
        )
    };
    let mut declarations = program
        .runtime_helpers
        .iter()
        .filter(|d| is_product(d.helper));
    if declarations.next().map(|d| d.helper) != Some(expected) || declarations.next().is_some() {
        return Err("missing or mixed generated multipliers");
    }
    let mut sites = Vec::new();
    let mut common = None;
    for routine in &program.routines {
        for block in &routine.blocks {
            for (at, op) in block.ops.iter().enumerate() {
                let MirOp::RuntimeHelper { helper, factor, .. } = op else {
                    continue;
                };
                if !is_product(*helper) {
                    continue;
                }
                if *helper != expected || !valid(*helper, *factor) {
                    return Err("incomplete replacement");
                }
                let (factor, shift) = match factor {
                    Some(factor) => decode(factor.literal),
                    None => setup(&block.ops[..at]).and_then(decode),
                }
                .ok_or("dynamic or unsupported factor")?;
                if shift > 3 || common.replace(shift).is_some_and(|q| q != shift) {
                    return Err("large or mixed trailing shifts");
                }
                sites.push((routine.id, block.id, factor));
            }
        }
    }
    Ok(Group {
        shift: common.ok_or("no remaining calls")?,
        sites,
    })
}

/// A sufficient whole-image proof for the first constant family. Check
/// *every* block (including successor and return paths). Only the bound
/// multiplier may see these bytes. An unknown address, foreign effect or
/// opaque call is a veto, even if a later overwrite looks likely.
pub(in crate::mir6502) fn scratch_private(
    program: &MirProgram,
    helper: MirRuntimeHelper,
    memory: &crate::mir6502::analysis::record_bases::MirPhysicalMemory,
) -> bool {
    use crate::mir6502::analysis::effects::{MirMemoryEffects, classify_op, classify_terminator};
    const CHANGED: [u16; 5] = [0x82, 0x83, 0x84, 0x86, 0x87];
    let Some(decl) = runtime_contracts::selected_helper(program, helper) else {
        return false;
    };
    let MirRuntimeHelperTarget::Routine(body) = decl.target else {
        return false;
    };
    if memory
        .program_image
        .as_ref()
        .is_none_or(|image| image.start < 0x100)
        || CHANGED.iter().any(|&a| !memory.source_storage_disjoint(a))
    {
        return false;
    }
    let safe = |id, m: MirMemoryEffects| {
        !m.blocks_motion()
            && !m.indirect_reads
            && !m.indirect_writes
            && matches!(m.structured_reads, MirMemoryEffect::None)
            && matches!(m.structured_writes, MirMemoryEffect::None)
            && m.direct_reads.iter().chain(&m.direct_writes).all(|range| {
                memory
                    .address(id, &range.base)
                    .is_some_and(|base| CHANGED.iter().all(|a| a.wrapping_sub(base) >= range.bytes))
            })
    };
    program.routines.iter().filter(|r| r.id != body).all(|r| {
        r.blocks.iter().all(|b| {
            b.ops.iter().all(|op| match op {
                MirOp::RuntimeHelper { helper: h, .. } => {
                    *h == helper && runtime_contracts::helper_invocation(program, op).is_some()
                }
                MirOp::LoadImm { .. }
                | MirOp::Move { .. }
                | MirOp::Load {
                    src: MirAddr::Direct(_),
                    ..
                }
                | MirOp::Store {
                    dst: MirAddr::Direct(_),
                    ..
                }
                | MirOp::Binary { .. }
                | MirOp::Unary { .. }
                | MirOp::UpdateReg { .. }
                | MirOp::UpdateMem { op: MirUpdateOp::Asl, width: MirWidth::Byte, .. }
                | MirOp::Compare { .. } => safe(r.id, classify_op(op).memory),
                _ => false,
            }) && safe(r.id, classify_terminator(&b.terminator).memory)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{materialize, runtime};

    #[test]
    fn binding_literal_and_immediate_must_agree() {
        let helper = MirRuntimeHelper::MulByteShiftAdd { shift: 3 };
        let factor = MirMulFactor {
            literal: 40,
            count: 2,
        };
        assert!(!valid(helper, None));
        assert!(!valid(MirRuntimeHelper::MulByte, Some(factor)));
        assert!(!valid(
            helper,
            Some(MirMulFactor {
                literal: 24,
                ..factor
            })
        ));
        assert!(!valid(helper, Some(MirMulFactor { count: 0, ..factor })));
        assert!(!valid(
            MirRuntimeHelper::MulByteShiftAdd { shift: 255 },
            Some(factor)
        ));

        for provider in [
            crate::runtime::Runtime::Standalone,
            crate::runtime::Runtime::ActionCart,
        ] {
            let mut program = MirProgram {
                routines: vec![],
                globals: vec![],
                statics: vec![],
                machine_blocks: vec![],
                runtime_helpers: vec![materialize::deferred_helper_decl(helper)],
            };
            runtime::resolve_helpers(&mut program, provider).unwrap();
            let setup = MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value: 2,
                width: MirWidth::Byte,
            };
            let check = |p: &MirProgram, ops: &[MirOp]| {
                valid_site(helper, Some(factor), ops, p, true, MirPhase::PreEmission)
            };
            assert!(check(&program, std::slice::from_ref(&setup)));
            assert!(!check(&program, &[]));
            assert!(!check(
                &program,
                &[
                    setup.clone(),
                    MirOp::LoadImm {
                        dst: MirDef::Reg(MirReg::X),
                        value: 40,
                        width: MirWidth::Byte,
                    }
                ]
            ));
            let mut wrong = program.clone();
            wrong.runtime_helpers[0].abi.params.swap(0, 1);
            assert!(!check(&wrong, std::slice::from_ref(&setup)));
            let mut wrong = program.clone();
            wrong.runtime_helpers[0].binding = None;
            assert!(!check(&wrong, std::slice::from_ref(&setup)));
            let mut wrong = program.clone();
            wrong.runtime_helpers[0].effects.clobbers.flags = false;
            assert!(!check(&wrong, std::slice::from_ref(&setup)));
            let mut wrong = program.clone();
            wrong.runtime_helpers[0].abi.result = Some(MirResultHome::Reg(MirReg::A));
            assert!(!check(&wrong, std::slice::from_ref(&setup)));
            program.machine_blocks[0].items.pop();
            assert!(!check(&program, &[setup]));
        }
    }
}
