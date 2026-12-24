//! Forward canonical X/Y arguments through a closed dispatcher. The original
//! frame remains reserved even when all consumers of a saved byte disappear.
use super::*;
use crate::mir6502::{
    abi,
    analysis::{
        cfg::MirCfg, known_callees::MirAcyclicEntryAnalysis,
        storage_ownership::ObjectAddressControl,
    },
    runtime_contracts::observations::alternate_entries,
};

#[derive(Debug)]
struct Capture {
    index: usize,
    reg: MirReg,
    mem: MirMem,
    slot: MirFixedZpSlot,
}

#[derive(Debug)]
struct Tail {
    block: MirBlockId,
    target: RoutineId,
}

struct Dispatcher<'a> {
    routine: &'a MirRoutine,
    cfg: MirCfg,
    captures: Vec<Capture>,
    tails: Vec<Tail>,
}

fn possible(r: &MirRoutine) -> bool {
    r.abi == MirRoutineAbi::Action
        && r.frame.parameter_handoff.is_none()
        && r.frame.parameter_homes.is_some()
        && matches!(r.frame.abi_parameter_bytes(), Some(2..=4))
        && r.blocks
            .iter()
            .any(|b| matches!(b.terminator, MirTerminator::Branch { .. }))
        && r.blocks.iter().any(|b| {
            matches!(
                b.ops.last(),
                Some(MirOp::Call {
                    target: MirCallTarget::Routine(_),
                    ..
                })
            ) && b
                .ops
                .iter()
                .rev()
                .nth(1)
                .is_some_and(|op| reload(op).is_some())
        })
}

fn reload(op: &MirOp) -> Option<(MirReg, MirFixedZpSlot)> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(r @ (MirReg::X | MirReg::Y)),
            src: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
            width: MirWidth::Byte,
        } => Some((*r, *slot)),
        _ => None,
    }
}

// Direct capture expands the fourth byte's memory-to-memory copy through A.
fn prologue(r: &MirRoutine, addresses: &ObjectAddressControl<'_>) -> Option<(usize, Vec<Capture>)> {
    let mut ops = r.blocks.first()?.ops.iter().enumerate();
    let mut captures = vec![];
    let mut count = 0;
    for op in abi::direct_param_capture(r) {
        let MirOp::Store {
            dst: MirAddr::Direct(ref mem),
            ref src,
            ..
        } = op
        else {
            return None;
        };
        if !addresses.compiler_controls_address(r.id, mem) {
            return None;
        }
        let (index, actual) = ops.next()?;
        count += 1;
        if let MirValue::PointerCell(src) = src {
            if actual
                != &(MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(src.clone()),
                    width: MirWidth::Byte,
                })
                || ops.next()?.1
                    != &(MirOp::Store {
                        dst: MirAddr::Direct(mem.clone()),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    })
            {
                return None;
            }
            count += 1;
        } else if actual != &op {
            return None;
        } else if let MirValue::Def(MirDef::Reg(reg @ (MirReg::X | MirReg::Y))) = src
            && let Some(MirParamLane::ZeroPage(slot)) = r.frame.object_lane(mem, 0)
        {
            captures.push(Capture {
                index,
                reg: *reg,
                mem: mem.clone(),
                slot,
            });
        }
    }
    (!captures.is_empty()).then_some((count, captures))
}

fn tail(r: &MirRoutine, b: &MirBlock, entries: &mut MirAcyclicEntryAnalysis<'_>) -> Option<Tail> {
    let call = b.ops.last()?;
    let MirOp::Call {
        target: MirCallTarget::Routine(id),
        args,
        result: None,
        additional_results,
        abi: call_abi,
        ..
    } = call
    else {
        return None;
    };
    if !emit::is_tail_call(r, b) || call_abi.library.is_some() || !additional_results.is_empty() {
        return None;
    }
    let fact = entries.analyze(*id)?;
    let target = &fact.source;
    if target.abi != MirRoutineAbi::Action
        || target.frame.direct_parameter_abi != r.frame.direct_parameter_abi
        || target.direct_result_abi != r.direct_result_abi
        || !abi::direct_parameter_frame_matches(target)
        || !abi::direct_result_slots(r.direct_result_abi?)
            .iter()
            .all(|slot| fact.defined_results.contains(slot))
        || abi::validate_direct_call_result(target, call).is_err()
    {
        return None;
    }
    let lanes = abi::canonical_call_lanes(target, args).ok()?;
    if lanes.len() != args.len()
        || !lanes.iter().zip(args).all(|(lane, arg)| match lane {
            MirParamLane::Reg(reg) => arg.value == MirValue::Def(MirDef::Reg(*reg)),
            MirParamLane::ZeroPage(_) => true,
        })
    {
        return None;
    }
    Some(Tail {
        block: b.id,
        target: *id,
    })
}

fn discover<'a>(
    r: &'a MirRoutine,
    addresses: &ObjectAddressControl<'_>,
    entries: &mut MirAcyclicEntryAnalysis<'_>,
) -> Option<Dispatcher<'a>> {
    if !possible(r)
        || !abi::direct_parameter_frame_matches(r)
        || !matches!(
            r.direct_result_abi,
            Some(MirDirectResultAbi::Void | MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Byte))
        )
        || !r
            .frame
            .direct_parameter_abi
            .as_ref()?
            .iter()
            .all(|p| matches!(p, MirDirectParamAbi::Scalar(_)))
    {
        return None;
    }
    let (prefix, captures) = prologue(r, addresses)?;
    let cfg = MirCfg::from_routine(r).ok()?;
    if cfg.reachable().len() != r.blocks.len() {
        return None;
    }
    let mut visited = BTreeSet::new();
    let mut tails = vec![];
    let mut returns = BTreeSet::new();
    for &id in cfg.reverse_postorder() {
        let b = &r.blocks[cfg.block_index(id)?];
        if !b.params.is_empty() || !cfg.predecessors(id).is_subset(&visited) {
            return None;
        }
        visited.insert(id);
        let start = if Some(id) == cfg.entry() { prefix } else { 0 };
        let call = matches!(b.ops.last(), Some(MirOp::Call { .. }));
        let body = b.ops.get(start..b.ops.len() - usize::from(call))?;
        for op in body {
            match op {
                MirOp::Load {
                    dst: MirDef::Reg(_),
                    src: MirAddr::Direct(_),
                    width: MirWidth::Byte,
                }
                | MirOp::LoadImm {
                    dst: MirDef::Reg(_),
                    width: MirWidth::Byte,
                    ..
                }
                | MirOp::Compare {
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(_),
                    width: MirWidth::Byte,
                    ..
                } => {}
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::FixedZeroPage(s)),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                } if call
                    && r.frame.abi_parameter_bytes() == Some(4)
                    && abi::action_arg_home(3, MirWidth::Byte) == MirArgHome::FixedZeroPage(*s) => {
                }
                _ => return None,
            }
        }
        if call {
            tails.push(tail(r, b, entries)?);
            if let MirTerminator::Jump(e) = &b.terminator {
                returns.insert(e.target);
            }
        } else {
            match &b.terminator {
                MirTerminator::Jump(e) if e.args.is_empty() => {}
                MirTerminator::Branch {
                    cond: MirCond::FlagTest(_) | MirCond::FusedCompare { .. },
                    then_edge,
                    else_edge,
                } if then_edge.args.is_empty() && else_edge.args.is_empty() => {}
                MirTerminator::Return
                    if returns.contains(&id)
                        && cfg
                            .predecessors(id)
                            .iter()
                            .all(|p| tails.iter().any(|t| t.block == *p)) => {}
                _ => return None,
            }
        }
    }
    Some(Dispatcher {
        routine: r,
        cfg,
        captures,
        tails,
    })
}

fn dispatchers(program: &MirProgram, origin: u16) -> Vec<Dispatcher<'_>> {
    if !program.routines.iter().any(possible) {
        return vec![];
    }
    let alternate = alternate_entries(program);
    let addresses = ObjectAddressControl::new(program);
    let mut entries = MirAcyclicEntryAnalysis::at_origin(program, origin);
    program
        .routines
        .iter()
        .filter(|r| !alternate.contains(&r.id))
        .filter_map(|r| discover(r, &addresses, &mut entries))
        .collect()
}

#[cfg(test)]
mod tests;
