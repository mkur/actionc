//! Local size rewrites after register reuse. No physical transfer choices here.
use super::*;
use crate::mir6502::analysis::{cfg::MirCfg, machine_liveness::MirMachineLiveness};

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Edits {
    pub comparisons: Vec<(RoutineId, MirBlockId, usize)>,
}

fn direct_a(op: &MirOp) -> bool {
    matches!(
        op,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(_),
            width: MirWidth::Byte
        }
    )
}

// The flag test specifies the logical true edge, even if a later layout
// inverts the physical branch. Only the exact final compare can be removed.
fn zero_test(b: &MirBlock) -> Option<MirFlagTest> {
    let [
        ..,
        load,
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt | MirCompareOp::Ge,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            signed: false,
        },
    ] = b.ops.as_slice()
    else {
        return None;
    };
    let MirTerminator::Branch {
        cond,
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    if !direct_a(load) || !then_edge.args.is_empty() || !else_edge.args.is_empty() {
        return None;
    }
    let test = match cond {
        MirCond::FlagTest(test) => test,
        MirCond::FusedCompare {
            producer,
            flag_test,
        } if producer.block == b.id && producer.op_index == b.ops.len() - 1 => flag_test,
        _ => return None,
    };
    match test {
        MirFlagTest::CClear => Some(MirFlagTest::ZSet),
        MirFlagTest::CSet => Some(MirFlagTest::ZClear),
        _ => None,
    }
}

fn possible(r: &MirRoutine) -> bool {
    r.blocks.iter().any(|b| zero_test(b).is_some())
}

fn liveness(
    r: &MirRoutine,
    known: &MirKnownCalleeSummaries,
) -> Result<MirMachineLiveness, Declined> {
    let cfg = MirCfg::from_routine(r).map_err(|_| Declined::Analysis)?;
    let protect = !matches!(r.direct_result_abi, Some(MirDirectResultAbi::Void));
    let returns = MirRegisterSet {
        a: protect,
        x: protect,
        y: protect,
        ..Default::default()
    };
    Ok(
        MirMachineLiveness::analyze_with_return_registers_and_known_callees(
            r, &cfg, returns, known,
        ),
    )
}

pub(super) fn apply(
    program: &mut MirProgram,
    config: &Mir6502Config,
    trace: &Trace,
) -> Result<Edits, Declined> {
    let mut edits = Edits::default();
    if !config.enable_peepholes
        || config.optimization_goal != crate::compiler::OptimizationGoal::Size
        || !program.routines.iter().any(possible)
    {
        return Ok(edits);
    }
    let known = MirKnownCalleeSummaries::analyze_for_rewriting(program);
    for r in program.routines.iter_mut().filter(|r| possible(r)) {
        let live = liveness(r, &known)?;
        // Each replacement consumes Z from the adjacent load. It cannot
        // introduce an incoming flag dependency in another block.
        for b in &mut r.blocks {
            let Some(test) = zero_test(b) else { continue };
            let flags = live.live_out(b.id).ok_or(Declined::Analysis)?.flags;
            if flags.c || flags.n || flags.z {
                trace.count("byte_compare_live_flags", 1);
                continue;
            }
            let MirTerminator::Branch { cond, .. } = &mut b.terminator else {
                unreachable!()
            };
            b.ops.pop();
            *cond = MirCond::FlagTest(test);
            edits.comparisons.push((r.id, b.id, b.ops.len()));
        }
    }
    Ok(edits)
}

#[cfg(test)]
mod tests;
