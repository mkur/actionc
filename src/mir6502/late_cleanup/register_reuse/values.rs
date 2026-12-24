//! Reuse short-lived indexed results after the existing fixed-pair pass.
use super::*;
use crate::mir6502::analysis::machine_values::paged_y_result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::mir6502::late_cleanup) struct Edit {
    pub routine: RoutineId,
    pub producer: MirOpRef,
    pub consumer: MirOpRef,
    pub rule: &'static str,
}

pub(in crate::mir6502::late_cleanup) fn enabled(config: &Mir6502Config) -> bool {
    config.enable_peepholes
        && config.enable_late_private_store_cleanup
        && config.enable_late_register_reuse
        && config.enable_register_value_reuse
}

fn zero_store(ops: &[MirOp]) -> bool {
    let [
        prep,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            value: 0,
        },
        MirOp::StoreIndirect {
            consumer,
            offset: 0,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
        },
        ..,
    ] = ops
    else {
        return false;
    };
    paged_y_result(prep) == Some((*consumer, MirMachineValue::ConstU8(0)))
}

fn possible(routine: &MirRoutine) -> bool {
    routine
        .blocks
        .iter()
        .any(|b| b.ops.windows(3).any(zero_store))
}

pub(in crate::mir6502::late_cleanup) fn apply(
    program: &mut MirProgram,
    memory: Option<&MirPhysicalMemory>,
    trace: &Trace,
) -> Result<Vec<Edit>, Declined> {
    let mut edits = Vec::new();
    if !program.routines.iter().any(possible) {
        return Ok(edits);
    }
    let known = MirKnownCalleeSummaries::analyze_for_rewriting(program);
    for routine in program.routines.iter_mut().filter(|r| possible(r)) {
        // Each rewrite consumes exactly one load and creates none.
        let rounds = 1 + routine
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::LoadImm { .. } | MirOp::Load { .. }))
            .count();
        let start = edits.len();
        let result = MirPostHomeRewriteDriver::with_max_rounds(rounds)
            .with_trace(trace)
            .run_fixed_point_with_memory_map(
                routine,
                &known,
                |r| {
                    MirMachineMemoryMap::from_routine(r, |m| {
                        memory.and_then(|map| map.address(r.id, m))
                    })
                },
                |r, c| {
                    let Some((edit, plan)) = discover(r, c) else {
                        return vec![];
                    };
                    edits.push(edit);
                    vec![plan]
                },
            )
            .map_err(|_| Declined::Analysis)?;
        if result.applied != edits.len() - start {
            return Err(Declined::InvalidChange);
        }
    }
    Ok(edits)
}

fn discover(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
) -> Option<(Edit, MirPostHomeRewritePlan)> {
    for b in &r.blocks {
        for (i, ops) in b.ops.windows(3).enumerate() {
            if zero_store(ops) {
                let rule = "late-paged-zero";
                let k = i + 1;
                if let Some(plan) = structural_plan(
                    r,
                    c,
                    b.id,
                    k..k + 1,
                    vec![],
                    MirExitStateChange::default(),
                    rule,
                    0,
                ) {
                    return Some((
                        Edit {
                            routine: r.id,
                            producer: MirOpRef {
                                block: b.id,
                                op_index: i,
                            },
                            consumer: MirOpRef {
                                block: b.id,
                                op_index: k,
                            },
                            rule,
                        },
                        plan,
                    ));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::late_cleanup::tests::{imm, program};

    fn paged(base: u16) -> Vec<MirOp> {
        let consumer = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xac),
        });
        vec![
            MirOp::MaterializeIndexedAddress {
                consumer,
                base: MirValue::ConstU16(base),
                index: MirValue::ConstU16(255),
                scale: 1,
            },
            imm(0),
            MirOp::StoreIndirect {
                consumer,
                offset: 0,
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
            },
        ]
    }

    #[test]
    fn zero_needs_the_exact_paged_store_and_no_intervening_effects() {
        for base in [0x8000, 0x80ff] {
            let ops = paged(base);
            assert!(zero_store(&ops));
            let mut p = program(ops.clone());
            assert_eq!(apply(&mut p, None, &Trace::disabled()).unwrap().len(), 1);
            assert_eq!(
                p.routines[0].blocks[0].ops,
                [ops[0].clone(), ops[2].clone()]
            );
            crate::mir6502::verify_program(&p, MirPhase::PreEmission).unwrap();
            let mut wrong = ops.clone();
            wrong[1] = imm(1);
            assert!(!zero_store(&wrong));
            wrong.insert(1, imm(0));
            assert!(!possible(&program(wrong).routines[0]));
            let mut wrong = ops.clone();
            if let MirOp::StoreIndirect { offset, .. } = &mut wrong[2] {
                *offset = 1;
            }
            assert!(!zero_store(&wrong));
            let mut wrong = ops.clone();
            if let MirOp::StoreIndirect { consumer, .. } = &mut wrong[2] {
                *consumer = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
                    lo: MirFixedZpSlot(0xae),
                });
            }
            assert!(!zero_store(&wrong));
            for scale in [1, 2] {
                let mut wrong = ops.clone();
                let pair = MirPointerPair::Fixed {
                    lo: MirFixedZpSlot(0xac),
                };
                let other = if scale == 1 {
                    MirAddressConsumer::LiveIndirectIndexedY(pair)
                } else {
                    MirAddressConsumer::ScaledIndirectIndexedY(pair)
                };
                if let MirOp::MaterializeIndexedAddress {
                    consumer, scale: s, ..
                } = &mut wrong[0]
                {
                    *consumer = other;
                    *s = scale;
                }
                if let MirOp::StoreIndirect { consumer, .. } = &mut wrong[2] {
                    *consumer = other;
                }
                assert!(!zero_store(&wrong));
            }
        }
    }
}
