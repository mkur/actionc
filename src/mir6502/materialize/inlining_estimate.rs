//! Admission for the standalone planner. Costs use typed operations only.
//! A copied call gets no credit for removing the out-of-line procedure.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Estimate {
    pub growth: usize,
    pub reserve: usize,
    pub cycles: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ByteInput {
    CapturedLocal,
    Local,
    Global,
    Constant,
    Computed,
    Other,
}

/// Classify the actual input at this use, before expanding the call.
fn byte_input(before: &[MirOp], args: &[MirCallArg]) -> ByteInput {
    let [
        MirCallArg {
            value,
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::A),
        },
    ] = args
    else {
        return ByteInput::Other;
    };
    let MirValue::Def(MirDef::VTemp(temp)) = value else {
        return if matches!(value, MirValue::ConstU8(_)) {
            ByteInput::Constant
        } else {
            ByteInput::Other
        };
    };
    let (producer, captured) = match before {
        [
            ..,
            op,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local { .. }),
                src,
                width: MirWidth::Byte,
            },
        ] if src == value => (op, true),
        [.., op] => (op, false),
        [] => return ByteInput::Other,
    };
    match producer {
        MirOp::Load {
            dst: MirDef::VTemp(id),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if id == temp => match mem {
            MirMem::Local { .. } if captured => ByteInput::CapturedLocal,
            MirMem::Local { .. } => ByteInput::Local,
            MirMem::Global { .. } => ByteInput::Global,
            _ => ByteInput::Other,
        },
        MirOp::LoadImm {
            dst: MirDef::VTemp(id),
            ..
        } if id == temp => ByteInput::Constant,
        _ => ByteInput::Computed,
    }
}

/// Single-site groups only. A captured input and a published result leave
/// little call overhead to recover. A zero test can reuse the load's flags,
/// and bypassing an output write can make even a growing estimate win.
pub(super) fn size_candidate(
    caller: &MirRoutine,
    leaf: &LeafRoutine,
    plan: Option<&direct::Plan<'_>>,
) -> bool {
    let [body] = leaf.routine.blocks.as_slice() else {
        return false;
    };
    let [MirOp::Load { .. }, operation, MirOp::Store { .. }] = body.ops.as_slice() else {
        return false;
    };
    if let Some(plan) = plan
        && (plan.tree.is_none() || plan.sites.values().flat_map(|s| &s.exits).any(|e| e.omit()))
    {
        return false;
    }
    for block in &caller.blocks {
        for (i, op) in block.ops.iter().enumerate() {
            let MirOp::Call {
                target: MirCallTarget::Routine(id),
                args,
                result:
                    Some(MirCallResult {
                        dst: MirDef::VTemp(result),
                        width: MirWidth::Byte,
                        ..
                    }),
                additional_results,
                ..
            } = op
            else {
                continue;
            };
            if *id != leaf.routine.id {
                continue;
            }
            if !additional_results.is_empty()
                || byte_input(&block.ops[..i], args) != ByteInput::CapturedLocal
            {
                return false;
            }
            // A caller testing an arithmetic result can fold the test into
            // the operation. Only price arithmetic whose value is stored.
            return match (operation, block.ops.get(i + 1)) {
                (
                    MirOp::Binary {
                        width: MirWidth::Byte,
                        ..
                    },
                    Some(MirOp::Store {
                        dst: MirAddr::Direct(MirMem::Local { .. }),
                        src: MirValue::Def(MirDef::VTemp(src)),
                        width: MirWidth::Byte,
                    }),
                ) => src == result && plan.is_none(),
                (
                    MirOp::Compare {
                        right: MirValue::ConstU8(n),
                        width: MirWidth::Byte,
                        ..
                    },
                    Some(MirOp::Compare {
                        left: MirValue::Def(MirDef::VTemp(src)),
                        width: MirWidth::Byte,
                        ..
                    }),
                ) => *n != 0 && src == result,
                _ => false,
            };
        }
    }
    false
}

pub(super) fn trace_sites(caller: &MirRoutine, callee: RoutineId) -> Vec<serde_json::Value> {
    let mut sites = Vec::new();
    for block in &caller.blocks {
        for (i, op) in block.ops.iter().enumerate() {
            if let MirOp::Call {
                target: MirCallTarget::Routine(id),
                args,
                result,
                additional_results,
                ..
            } = op
                && *id == callee
            {
                sites.push(serde_json::json!({
                    "block": block.id.0, "op": i,
                    "input": format!("{:?}", byte_input(&block.ops[..i], args)),
                    "widths": args.iter().map(|a| format!("{:?}", a.width)).collect::<Vec<_>>(),
                    "result": result.as_ref().map(|r| format!("{:?}", r.width)),
                    "additional": additional_results.len(),
                    "last": i + 1 == block.ops.len()
                }));
            }
        }
    }
    sites
}

pub(super) fn estimate(
    caller: &MirRoutine,
    leaf: &LeafRoutine,
    sites: usize,
    predicate: Option<&direct::Plan<'_>>,
) -> Option<Estimate> {
    if sites == 0 || sites > MAX_SITES_PER_GROUP {
        return None;
    }
    // A transfer across an insertion can become an inverted branch + JMP.
    // Inter-procedure calls and jumps are absolute in the supported shapes.
    // Do not assume an opaque PC-relative transfer can be priced this way.
    let mut branches = 0;
    for block in &caller.blocks {
        branches += usize::from(matches!(block.terminator, MirTerminator::Branch { .. }));
        if block
            .ops
            .iter()
            .any(|op| matches!(op, MirOp::MachineBlock { .. }))
        {
            return None;
        }
    }
    let bytes = |w: MirWidth| if w == MirWidth::Byte { 1usize } else { 2 };
    let args: usize = leaf.params.iter().map(|p| bytes(p.width)).sum();
    let results: usize = leaf.return_widths.iter().copied().map(bytes).sum();
    let mut likely = 0usize;
    let mut maximum = 0usize;
    let mut temps = 0usize;
    // A full-width absolute load or store is three bytes. Reserve space
    // for both sides of each materialized copy and for its spill lanes.
    for block in &leaf.routine.blocks {
        if !block.params.is_empty() {
            return None;
        }
        for op in &block.ops {
            let (n, bound, live) = match op {
                MirOp::Load {
                    width,
                    src: MirAddr::Direct(MirMem::Param { .. }),
                    ..
                }
                | MirOp::LoadImm { width, .. }
                | MirOp::Move { width, .. } => {
                    (2 * bytes(*width), 6 * bytes(*width), bytes(*width))
                }
                MirOp::Store {
                    width,
                    dst: MirAddr::Direct(MirMem::FixedZeroPage(_)),
                    ..
                } => (2 * bytes(*width), 6 * bytes(*width), 0),
                MirOp::Binary {
                    width,
                    op:
                        MirBinaryOp::Add
                        | MirBinaryOp::Sub
                        | MirBinaryOp::And
                        | MirBinaryOp::Or
                        | MirBinaryOp::Xor,
                    ..
                } => (3 * bytes(*width), 10 * bytes(*width), bytes(*width)),
                MirOp::Compare {
                    width: MirWidth::Byte,
                    ..
                } => (4, 17, 1),
                // Unbounded helper inventory, carries through a runtime
                // kernel and wider conversions require a separate rule.
                _ => return None,
            };
            likely += n;
            maximum += bound;
            temps += live;
        }
        match &block.terminator {
            MirTerminator::Return => maximum += 3,
            MirTerminator::Jump(e) if e.args.is_empty() => {
                maximum += 3;
                likely += 3;
            }
            MirTerminator::Branch {
                then_edge,
                else_edge,
                ..
            } if then_edge.args.is_empty() && else_edge.args.is_empty() => {
                maximum += 8;
                likely += 2;
            }
            _ => return None,
        }
    }
    let mut pressure = temps.saturating_sub(args + 1);
    maximum += 7 * (args + results) + temps;
    if let Some((_, tests)) = predicate.and_then(|plan| plan.tree.as_ref()) {
        // Each test may reload, compare and branch in either direction.
        // Each result edge can still owe a public result-slot store.
        maximum = 7 * args + 14 * tests + 2 * (2 + 2 + 3);
        likely = 4 * tests + 4;
        pressure = tests.saturating_sub(1);
    }
    // Count JSR/RTS once on a path through a site. Never multiply a
    // cycle estimate by the static number of mutually exclusive sites.
    let transport = 12 + 2 * args.min(3);
    let overhead = 4 * pressure + 3 * leaf.routine.blocks.len().saturating_sub(1);
    Some(Estimate {
        growth: sites * (likely + pressure).saturating_sub(3 + 2 * args),
        reserve: sites * maximum + 3 * branches,
        cycles: u32::try_from(transport.saturating_sub(overhead)).ok()?,
    })
}

#[cfg(test)]
#[atari_test::case]
fn standalone_inline_reserves_growth_per_group() {
    let n = crate::mir6502::selection::transaction_tests::source(
        "BYTE input=$600,output=$601
         INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
         PROC Main() output=Map(input) RETURN",
    );
    let p = crate::mir6502::lower_program(&n).unwrap();
    let census = crate::mir6502::analysis::leaf_routines::analyze(&p);
    let leaf = census.leaves.values().next().unwrap();
    let caller = p.routines.last().unwrap();
    let per = estimate(caller, leaf, 1, None).unwrap();
    assert!(per.cycles >= 4 && per.reserve >= per.growth);
    assert_eq!(estimate(caller, leaf, 2, None).unwrap().cycles, per.cycles);
    assert!(estimate(caller, leaf, MAX_SITES_PER_GROUP + 1, None).is_none());
    let budget = growth_budget(OptimizationGoal::Balanced, true);
    let fits = |used| within_growth_budget(budget, 1, per.reserve, 0, 0, used, 0);
    assert!(fits(MAX_COMBINED_BYTES - per.reserve));
    assert!(!fits(MAX_COMBINED_BYTES - per.reserve + 1));
}
