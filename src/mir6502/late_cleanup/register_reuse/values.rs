//! Reuse short-lived indexed results after the existing fixed-pair pass.
use super::*;
use crate::mir6502::analysis::machine_values::{PagedIndex, paged_index, paged_y_result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Zero,
    Indexed,
    Low,
    Add,
}

impl Rule {
    fn name(self) -> &'static str {
        match self {
            Self::Zero => "late-paged-zero",
            Self::Indexed => "late-indexed-accumulator",
            Self::Low => "late-index-low-y",
            Self::Add => "late-word-add-y",
        }
    }

    fn replacement(self) -> &'static str {
        match self {
            Self::Zero | Self::Indexed => "delete",
            Self::Low => "tya",
            Self::Add => "add_byte_to_word_from_y",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::mir6502::late_cleanup) struct Edit {
    routine: RoutineId,
    producer: MirOpRef,
    consumer: MirOpRef,
    rule: Rule,
}

impl Edit {
    pub(in crate::mir6502::late_cleanup) fn placed(&self) -> bool {
        self.rule != Rule::Zero
    }

    pub(in crate::mir6502::late_cleanup) fn description(&self) -> serde_json::Value {
        serde_json::json!({
            "rule":self.rule.name(),"routine":self.routine.0,
            "producer":[self.producer.block.0,self.producer.op_index],
            "consumer":[self.consumer.block.0,self.consumer.op_index],
            "replacement":self.rule.replacement(),
        })
    }

    fn plan(
        self,
        r: &MirRoutine,
        c: &PostHomeRewriteContext<'_, '_>,
        trace: &Trace,
        proof: Result<(), ranges::Blocker>,
        replacement: Vec<MirOp>,
    ) -> Option<(Self, MirPostHomeRewritePlan)> {
        #[cfg(test)]
        if !qualification::allowed(self.rule) {
            return None;
        }
        let mut exit = MirExitStateChange::default();
        if self.rule == Rule::Indexed {
            // CMP sets N/Z from the difference, not from the loaded byte.
            exit.flags.n = true;
            exit.flags.z = true;
        }
        let k = self.consumer.op_index;
        let result = proof.and_then(|()| {
            structural_plan(
                r,
                c,
                self.consumer.block,
                k..k + 1,
                replacement,
                exit,
                self.rule.name(),
                0,
            )
            .ok_or(ranges::Blocker::LiveState)
        });
        trace.event("register-reuse-site", || {
            serde_json::json!({
                "site":self.description(), "generation":c.generation().number(),
                "reason":result.as_ref().err().map(|b|format!("{b:?}")),
            })
        });
        result.ok().map(|plan| (self, plan))
    }
}

pub(in crate::mir6502::late_cleanup) fn enabled(config: &Mir6502Config) -> bool {
    let on = config.enable_register_value_reuse;
    #[cfg(test)]
    let on = qualification::enabled(on);
    config.enable_peepholes
        && config.enable_late_private_store_cleanup
        && config.enable_late_register_reuse
        && on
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

pub(in crate::mir6502::late_cleanup) fn can_rebase(b: &MirBlock) -> bool {
    match &b.terminator {
        MirTerminator::Branch {
            cond: MirCond::FusedCompare { producer, .. },
            ..
        } => {
            producer.block == b.id
                && b.ops.get(producer.op_index).is_some_and(|op| {
                    matches!(
                        op,
                        MirOp::Compare {
                            dst: MirCondDest::Flags,
                            ..
                        } | MirOp::CompareDirectIndexedBytes {
                            dst: MirCondDest::Flags,
                            ..
                        } | MirOp::CompareIndirectBytes {
                            dst: MirCondDest::Flags,
                            ..
                        } | MirOp::CompareIndirectWords {
                            dst: MirCondDest::Flags,
                            ..
                        }
                    )
                })
        }
        _ => true,
    }
}

pub(in crate::mir6502::late_cleanup) fn possible_in(routine: &MirRoutine) -> bool {
    possible(routine) || possible_physical(routine)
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
    let candidate = |r: &MirRoutine| possible(r) || (memory.is_some() && possible_physical(r));
    if !program.routines.iter().any(candidate) {
        return Ok(edits);
    }
    let access = memory.map(|m| ranges::Access::from_parts(&program.globals, &program.routines, m));
    let known = MirKnownCalleeSummaries::analyze_for_rewriting(program);
    for routine in program.routines.iter_mut().filter(|r| candidate(r)) {
        // Each edit consumes one explicit or implicit load and creates none.
        let rounds = 1 + routine
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| {
                matches!(
                    op,
                    MirOp::LoadImm { .. }
                        | MirOp::Load { .. }
                        | MirOp::AddByteToWordMem {
                            low: MirWordLowInput::Memory,
                            ..
                        }
                )
            })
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
                    let Some((edit, plan)) = discover(r, c, access.as_ref(), trace) else {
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

// Match only the producer's left operand. The last compare and its
// branch preserve both A and the *current* index, even at a loop join.
fn indexed_match<'a>(
    pred: &'a MirBlock,
    body: &MirBlock,
) -> Option<(MirReg, &'a MirMem, &'a MirMem)> {
    let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        then_edge,
        else_edge,
    } = &pred.terminator
    else {
        return None;
    };
    if producer.block != pred.id
        || Some(producer.op_index) != pred.ops.len().checked_sub(1)
        || (then_edge.target != body.id && else_edge.target != body.id)
    {
        return None;
    }
    let MirOp::CompareDirectIndexedBytes {
        dst: MirCondDest::Flags,
        left,
        right,
        index,
        signed: false,
        ..
    } = pred.ops.last()?
    else {
        return None;
    };
    let MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src,
        width: MirWidth::Byte,
    } = body.ops.first()?
    else {
        return None;
    };
    let base = match (index, src) {
        (MirReg::X, MirAddr::AbsoluteIndexedX { base })
        | (MirReg::Y, MirAddr::AbsoluteIndexedY { base }) => base,
        _ => return None,
    };
    (base == left).then_some((*index, left, right))
}

pub(in crate::mir6502::late_cleanup) fn possible_physical(r: &MirRoutine) -> bool {
    r.blocks.iter().any(|b| {
        if y_candidate(b).is_some() {
            return true;
        }
        if !matches!(
            b.ops.last(),
            Some(MirOp::CompareDirectIndexedBytes {
                dst: MirCondDest::Flags,
                signed: false,
                ..
            })
        ) {
            return false;
        }
        let MirTerminator::Branch {
            then_edge,
            else_edge,
            ..
        } = &b.terminator
        else {
            return false;
        };
        r.blocks.iter().any(|body| {
            (body.id == then_edge.target || body.id == else_edge.target)
                && indexed_match(b, body).is_some()
        })
    })
}

fn indexed(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    body: &MirBlock,
    a: &ranges::Access<'_>,
    trace: &Trace,
) -> Option<(Edit, MirPostHomeRewritePlan)> {
    let pred = ranges::predecessor(r, c.cfg(), body)?;
    let (index, left, right) = indexed_match(pred, body)?;
    let edit = Edit {
        routine: r.id,
        producer: MirOpRef {
            block: pred.id,
            op_index: pred.ops.len() - 1,
        },
        consumer: MirOpRef {
            block: body.id,
            op_index: 0,
        },
        rule: Rule::Indexed,
    };
    // Only the first instruction can use a bound from this guard.
    let max = if pred.ops.len() == 1 {
        ranges::byte_max(r, c.cfg(), pred, index)
    } else {
        None
    }
    .unwrap_or(255);
    let proof = a
        .indexed(r.id, left, max)
        .and_then(|_| a.indexed(r.id, right, max));
    edit.plan(r, c, trace, proof, vec![])
}

fn y_candidate(b: &MirBlock) -> Option<PagedIndex<'_>> {
    let index = paged_index(&b.ops)?;
    let mem = match b.ops.get(index.next)? {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }
        | MirOp::AddByteToWordMem {
            mem,
            low: MirWordLowInput::Memory,
            ..
        } => mem,
        _ => return None,
    };
    (mem == index.lo).then_some(index)
}

fn preserves_index(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    b: &MirBlock,
    a: &ranges::Access<'_>,
    index: &PagedIndex<'_>,
) -> Result<(), ranges::Blocker> {
    let word = a.word(r.id, index.lo, index.hi)?;
    let max = ranges::word_max(r, c.cfg(), b, index.hi)?;
    let writes = ranges::span(index.base, max)?;
    let scratch = ranges::span(u16::from(index.pair), 1)?;
    if word
        .clone()
        .any(|byte| writes.contains(&byte) || scratch.contains(&byte))
    {
        return Err(ranges::Blocker::Overlap);
    }
    a.ram(&writes)
}

fn from_y(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    b: &MirBlock,
    a: &ranges::Access<'_>,
    trace: &Trace,
) -> Option<(Edit, MirPostHomeRewritePlan)> {
    let index = y_candidate(b)?;
    let k = index.next;
    let (rule, replacement) = match &b.ops[k] {
        MirOp::AddByteToWordMem { mem, value, .. } => (
            Rule::Add,
            MirOp::AddByteToWordMem {
                mem: mem.clone(),
                value: value.clone(),
                low: MirWordLowInput::Y,
            },
        ),
        _ => (
            Rule::Low,
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                width: MirWidth::Byte,
            },
        ),
    };
    let edit = Edit {
        routine: r.id,
        producer: MirOpRef {
            block: b.id,
            op_index: 0,
        },
        consumer: MirOpRef {
            block: b.id,
            op_index: k,
        },
        rule,
    };
    edit.plan(
        r,
        c,
        trace,
        preserves_index(r, c, b, a, &index),
        vec![replacement],
    )
}

fn discover(
    r: &MirRoutine,
    c: &PostHomeRewriteContext<'_, '_>,
    access: Option<&ranges::Access<'_>>,
    trace: &Trace,
) -> Option<(Edit, MirPostHomeRewritePlan)> {
    for b in &r.blocks {
        if !can_rebase(b) {
            continue;
        }
        if let Some(edit) =
            access.and_then(|a| indexed(r, c, b, a, trace).or_else(|| from_y(r, c, b, a, trace)))
        {
            return Some(edit);
        }
        for (i, ops) in b.ops.windows(3).enumerate() {
            if zero_store(ops) {
                let edit = Edit {
                    routine: r.id,
                    producer: MirOpRef {
                        block: b.id,
                        op_index: i,
                    },
                    consumer: MirOpRef {
                        block: b.id,
                        op_index: i + 1,
                    },
                    rule: Rule::Zero,
                };
                if let Some(plan) = edit.plan(r, c, trace, Ok(()), vec![]) {
                    return Some(plan);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod qualification;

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

#[cfg(test)]
mod indexed_tests;
