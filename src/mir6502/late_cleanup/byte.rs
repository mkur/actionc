//! Local byte rewrites after register reuse. No physical transfer choices here.
use super::*;
use crate::mir6502::analysis::{cfg::MirCfg, machine_liveness::MirMachineLiveness};
use crate::mir6502::analysis::{effects::MirFlagSet, entry_flags::MirKnownCalleeEntryFlags};

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Edits {
    pub indices: Vec<(RoutineId, MirBlockId, usize, Step)>,
    pub comparisons: Vec<(RoutineId, MirBlockId, usize)>,
}

impl Edits {
    pub(super) fn accepted_trial(&self, trace: &Trace) {
        if self.comparisons.is_empty() && self.indices.is_empty() {
            return;
        }
        trace.count("byte_trial_comparisons", self.comparisons.len());
        trace.count("byte_trial_comparison_bytes", 2 * self.comparisons.len());
        trace.count("byte_trial_indices", self.indices.len());
        trace.count(
            "byte_trial_index_bytes",
            self.indices
                .iter()
                .map(|(_, _, _, s)| 3 + usize::from(s.direct) - usize::from(s.count))
                .sum(),
        );
    }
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

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) struct Step {
    direct: bool,
    op: MirUpdateOp,
    count: u8,
}

fn indexed(addr: &MirAddr) -> bool {
    matches!(
        addr,
        MirAddr::AbsoluteIndexedY { .. }
            | MirAddr::IndirectIndexedY { .. }
            | MirAddr::FixedIndirectIndexedY { .. }
    )
}

fn step(ops: &[MirOp], i: usize) -> Option<Step> {
    let [
        MirOp::Binary {
            op,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(count),
            width: MirWidth::Byte,
            carry_in: Some(carry),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        rest @ ..,
    ] = &ops[i..]
    else {
        return None;
    };
    let op = match (op, carry) {
        (MirBinaryOp::Add, MirCarryIn::Clear) => MirUpdateOp::Inc,
        (MirBinaryOp::Sub, MirCarryIn::Set) => MirUpdateOp::Dec,
        _ => return None,
    };
    match rest {
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src,
                width: MirWidth::Byte,
            },
            ..,
        ] if indexed(src) => {}
        [
            load,
            MirOp::Store {
                dst,
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            ..,
        ] if direct_a(load) && indexed(dst) => {}
        _ => return None,
    }
    let before = ops[..i].last();
    if matches!(
        before,
        Some(MirOp::ReadVolatileByte { .. } | MirOp::WriteVolatileByte { .. })
    ) {
        return None;
    }
    // Direct LDA and LDY have equal widths and timing for each ResolvedMem.
    // CLC/ADC #k/TAY (or SEC/SBC #k/TAY) costs six cycles. Each step
    // costs two, as does TAY when the input is already in A. The limits
    // below save at least one byte and never add cycles.
    let direct = before.is_some_and(direct_a);
    (1..=if direct { 3 } else { 2 })
        .contains(count)
        .then_some(Step {
            direct,
            op,
            count: *count,
        })
}

fn adjust_y(b: &mut MirBlock, i: usize, step: Step) {
    let first = if step.direct {
        let mut load = b.ops[i - 1].clone();
        let MirOp::Load { dst, .. } = &mut load else {
            unreachable!()
        };
        *dst = MirDef::Reg(MirReg::Y);
        load
    } else {
        b.ops[i + 1].clone()
    };
    let range = i - usize::from(step.direct)..i + 2;
    let count = usize::from(step.count);
    crate::mir6502::rewrite::driver::shift_fused_compare_producer_after_splice(
        b.id,
        &mut b.terminator,
        &range,
        1 + count,
    );
    let steps = std::iter::repeat_n(
        MirOp::UpdateReg {
            op: step.op,
            reg: MirReg::Y,
        },
        count,
    );
    b.ops.splice(range, std::iter::once(first).chain(steps));
}

pub(super) fn liveness(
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
    let comparisons = config.optimization_goal == crate::compiler::OptimizationGoal::Size;
    let possible = |r: &MirRoutine| {
        r.blocks.iter().any(|b| {
            (comparisons && zero_test(b).is_some())
                || (0..b.ops.len()).any(|i| step(&b.ops, i).is_some())
        })
    };
    if !config.enable_peepholes || !program.routines.iter().any(possible) {
        return Ok(edits);
    }
    let known = MirKnownCalleeSummaries::analyze_for_rewriting(program);
    for r in program.routines.iter_mut().filter(|r| possible(r)) {
        trace.count("byte_liveness_builds", 1);
        let live = liveness(r, &known)?;
        // The published entry contract treats *every* nested call as
        // observing flags. Local liveness can use narrower callee facts.
        // Do not expose incoming C or V by removing its last definition.
        let checkpoint = match MirKnownCalleeEntryFlags::analyze(r) {
            MirKnownCalleeEntryFlags::Known { may_observe: f } if !f.c || !f.v => Some((
                r.clone(),
                MirFlagSet {
                    c: !f.c,
                    v: !f.v,
                    ..Default::default()
                },
            )),
            _ => None,
        };
        let start = (edits.indices.len(), edits.comparisons.len());
        for b in &mut r.blocks {
            // The input shapes cannot overlap. Apply from the end so
            // all liveness queries refer to untouched original positions.
            for i in (0..b.ops.len()).rev() {
                let Some(change) = step(&b.ops, i) else {
                    continue;
                };
                trace.count("byte_index_candidates", 1);
                let after = live
                    .live_after(crate::mir6502::analysis::sites::MirSite::Op {
                        block: b.id,
                        op_index: i + 1,
                    })
                    .map_err(|_| Declined::Analysis)?;
                if after.registers.a || after.flags.c || after.flags.v {
                    trace.count("byte_index_live_outputs", 1);
                    continue;
                }
                adjust_y(b, i, change);
                edits.indices.push((r.id, b.id, i, change));
            }
            if !comparisons {
                continue;
            }
            let Some(test) = zero_test(b) else { continue };
            trace.count("byte_compare_candidates", 1);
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
        if let Some((original, required)) = checkpoint
            && start != (edits.indices.len(), edits.comparisons.len())
            && !MirKnownCalleeEntryFlags::analyze(r).unobserved(required)
        {
            trace.count("byte_index_entry_flags", edits.indices.len() - start.0);
            trace.count(
                "byte_compare_entry_flags",
                edits.comparisons.len() - start.1,
            );
            edits.indices.truncate(start.0);
            edits.comparisons.truncate(start.1);
            *r = original;
        }
    }
    Ok(edits)
}

#[cfg(test)]
mod tests;
