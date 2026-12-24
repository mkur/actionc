//! A physical entry fact describes a routine's incoming bytes. It cannot
//! rule out observing a changed capture executed inside that routine.
use super::*;
use crate::mir6502::runtime_contracts::observations;
use std::collections::BTreeSet;

fn affected(
    p: &MirProgram,
    providers: &BTreeSet<RoutineId>,
) -> Result<BTreeSet<RoutineId>, &'static str> {
    let callers = observations::native_callers(p, providers).ok_or("alternate-entry")?;
    for r in &p.routines {
        if providers.contains(&r.id) {
            continue;
        }
        if !matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry) {
            return Err("observable-entry");
        }
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    abi,
                    ..
                } if abi.library.is_none() && !providers.contains(id) => {}
                MirOp::Call {
                    target: MirCallTarget::AtariFpp(_),
                    ..
                } if MirAtariFppService::from_canonical_call(op).is_some() => {}
                MirOp::Call { .. }
                    if crate::mir6502::runtime_contracts::library_invocation(p, op).is_some() => {}
                MirOp::Call { .. } | MirOp::MachineBlock { .. } | MirOp::Barrier { .. } => {
                    return Err("unknown-edge");
                }
                _ => {}
            }
        }
    }
    let mut pending: Vec<_> = direct_owners(p).collect();
    let mut affected = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if affected.insert(id)
            && let Some(users) = callers.get(&id)
        {
            pending.extend(users);
        }
    }
    Ok(affected)
}

#[cfg(test)]
mod tests;
