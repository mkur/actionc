//! Forward canonical X/Y arguments through a closed dispatcher. The original
//! frame remains reserved even when all consumers of a saved byte disappear.
use super::*;
use crate::mir6502::{
    abi,
    analysis::{
        cfg::MirCfg,
        effects::MirFlagSet,
        entry_flags::MirKnownCalleeEntryFlags,
        known_callees::MirAcyclicEntryAnalysis,
        machine_values::{MirMachineMemoryMap, MirMachineValue, MirMachineValueAvailability},
        param_availability::{MirParamHomeByte, MirParamRegisterAvailability},
        record_bases::SourceObject,
        sites::MirSite,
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

// Edits use indices only within a single immutable input. Repeat discovery
// against the final placement, including the target bodies, on replay.
type Edits = BTreeMap<(RoutineId, MirBlockId), BTreeSet<usize>>;

fn observes_nz(target: &MirRoutine) -> bool {
    !MirKnownCalleeEntryFlags::analyze(target).unobserved(MirFlagSet {
        n: true,
        z: true,
        ..Default::default()
    })
}

fn reloads(
    p: &MirProgram,
    ds: &[Dispatcher<'_>],
    memory: &MirPhysicalMemory,
    precise: bool,
    trace: &Trace,
) -> Edits {
    let mut edits = Edits::new();
    let mut flags = BTreeMap::new();
    for d in ds {
        let r = d.routine;
        let params = MirParamRegisterAvailability::analyze(r, &d.cfg);
        let map = MirMachineMemoryMap::from_routine(r, |m| memory.address(r.id, m));
        // No calls precede a tail, so no callee exit summaries are needed.
        let values = MirMachineValueAvailability::analyze_with_known_callees_and_memory_map(
            r,
            &d.cfg,
            &MirKnownCalleeSummaries::default(),
            &map,
        );
        for tail in &d.tails {
            let block = tail.block;
            let b = &r.blocks[d.cfg.block_index(block).unwrap()];
            let mut observed = !precise
                || *flags.entry(tail.target).or_insert_with(|| {
                    let Some(target) = p.routines.iter().find(|r| r.id == tail.target) else {
                        return true;
                    };
                    observes_nz(target)
                });
            // Only a contiguous suffix of native loads. A retained load
            // supplies both N and Z. Deleted loads supply neither.
            for (op_index, op) in b.ops[..b.ops.len() - 1].iter().enumerate().rev() {
                let Some((reg, slot)) = reload(op) else { break };
                let site = MirSite::Op { block, op_index };
                let address = u16::from(slot.0);
                let proved = d.captures.iter().any(|c| {
                    c.reg == reg
                        && c.slot == slot
                        && memory.address(r.id, &c.mem) == Some(address)
                        && memory.execution_disjoint(address)
                        && MirParamHomeByte::from_mem(&c.mem)
                            .is_some_and(|home| params.register_at(home, site) == Ok(Some(reg)))
                        && matches!(values.register_at(site, reg),
                            Ok(Some(MirMachineValue::DirectMem(ref mem))) if mem == &c.mem)
                });
                let reason = if observed {
                    "entry-flags"
                } else if !proved {
                    "unavailable-byte"
                } else {
                    "forward"
                };
                trace.event("tail-reload", || {
                    serde_json::json!({
                        "owner": r.id.0, "target": tail.target.0, "block": block.0,
                        "op": op_index, "register": format!("{reg:?}"),
                        "byte": address, "outcome": reason
                    })
                });
                if proved && !observed {
                    edits.entry((r.id, block)).or_default().insert(op_index);
                } else {
                    observed = false;
                }
            }
        }
    }
    edits
}

fn erase(p: &mut MirProgram, edits: &Edits) {
    for r in &mut p.routines {
        for b in &mut r.blocks {
            let Some(indices) = edits.get(&(r.id, b.id)) else {
                continue;
            };
            if let MirTerminator::Branch {
                cond: MirCond::FusedCompare { producer, .. },
                ..
            } = &mut b.terminator
            {
                producer.op_index -= indices.range(..producer.op_index).count();
            }
            for &i in indices.iter().rev() {
                b.ops.remove(i);
            }
        }
    }
}

// Keep the address reserved. Only a store with a proved forwarded consumer
// is eligible. All other reads (including surviving reloads) are observers.
type Stores = BTreeMap<u8, Vec<(RoutineId, MirBlockId, usize)>>;

fn candidates(ds: &[Dispatcher<'_>], loads: &Edits, memory: &MirPhysicalMemory) -> Stores {
    let mut stores = Stores::new();
    let Some(records) = memory.source_storage() else {
        return stores;
    };
    for d in ds {
        let r = d.routine;
        for c in &d.captures {
            let MirMem::Param { id, offset } = c.mem else {
                continue;
            };
            let byte = u16::from(c.slot.0);
            let owner = records.iter().any(|o| {
                matches!(o.object, SourceObject::Routine { owner, base: MirStorageBase::Param(param), .. }
                    if owner == r.id && param == id)
                    && o.address.checked_add(offset) == Some(byte)
                    && o.contains(byte)
            });
            if owner
                && r.blocks.iter().any(|b| {
                    loads.get(&(r.id, b.id)).is_some_and(|indices| {
                        indices
                            .iter()
                            .any(|&i| reload(&b.ops[i]) == Some((c.reg, c.slot)))
                    })
                })
            {
                stores
                    .entry(c.slot.0)
                    .or_default()
                    .push((r.id, r.blocks[0].id, c.index));
            }
        }
    }
    stores
}

// A second, local proof for programs with unrelated opaque providers.
// The closed wrapper has only direct byte loads and flag tests before its
// jump. If every target overwrites the byte in its initial register stores,
// the old value cannot escape through a later call or a returning caller.
fn overwritten(rows: &row_reads::RowReads<'_>, owner: RoutineId, byte: u8) -> bool {
    let a = u16::from(byte);
    if !rows.unexposed(a)
        || rows
            .lane_sites(a)
            .any(|(id, site, _)| id == owner || site.is_none())
    {
        return false;
    }
    let Some(r) = rows.program.routines.iter().find(|r| r.id == owner) else {
        return false;
    };
    for b in &r.blocks {
        for op in &b.ops {
            match op {
                MirOp::Load {
                    src: MirAddr::Direct(m),
                    ..
                } if rows
                    .memory
                    .address(owner, m)
                    .is_none_or(|address| address == a) =>
                {
                    return false;
                }
                MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    args,
                    ..
                } => {
                    let Some(callee) = rows.program.routines.iter().find(|c| c.id == *id) else {
                        return false;
                    };
                    if !abi::canonical_call_lanes(callee, args)
                        .is_ok_and(|ls| !ls.contains(&MirParamLane::ZeroPage(MirFixedZpSlot(byte))))
                    {
                        return false;
                    }
                    let Some(entry) = callee.blocks.first() else {
                        return false;
                    };
                    let mut defined = false;
                    for op in &entry.ops {
                        let MirOp::Store {
                            dst: MirAddr::Direct(m @ MirMem::Param { .. }),
                            src: MirValue::Def(MirDef::Reg(_)),
                            width: MirWidth::Byte,
                        } = op
                        else {
                            break;
                        };
                        if rows.memory.address(*id, m) == Some(a)
                            && callee.frame.object_lane(m, 0)
                                == Some(MirParamLane::ZeroPage(MirFixedZpSlot(byte)))
                        {
                            defined = true;
                            break;
                        }
                    }
                    if !defined {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    true
}

fn check_stores(
    p: &MirProgram,
    stores: &Stores,
    memory: &MirPhysicalMemory,
    trace: &Trace,
) -> BTreeSet<(RoutineId, u8)> {
    let aliases = scratch_read_aliases(p, memory, trace);
    let rows = row_reads::RowReads::new(p, memory, &aliases);
    let mut blocked = BTreeSet::new();
    for (&byte, sites) in stores {
        let owners = sites.iter().map(|(owner, _, _)| *owner).collect();
        let decision = crate::mir6502::sargs::unobserved_capture(&rows, byte, owners);
        let private = decision.is_err() && crate::mir6502::sargs::private_capture(&rows, byte);
        for &(owner, _, _) in sites {
            let outcome = match decision {
                Ok(()) => "unobserved",
                Err(_) if private && overwritten(&rows, owner, byte) => "overwritten",
                Err(reason) => {
                    blocked.insert((owner, byte));
                    reason
                }
            };
            trace.event("tail-captures", || {
                serde_json::json!({
                    "byte": byte, "owner": owner.0, "outcome": outcome,
                    "private": decision.is_ok() || private, "unexposed": rows.unexposed(byte.into())
                })
            });
        }
    }
    blocked
}

fn remove_stores(p: &mut MirProgram, stores: &Stores) {
    let mut edits = Edits::new();
    for &(id, b, i) in stores.values().flatten() {
        edits.entry((id, b)).or_default().insert(i);
    }
    erase(p, &edits);
}

pub(super) fn possible_in(program: &MirProgram, origin: u16) -> bool {
    !dispatchers(program, origin).is_empty()
}

pub(super) fn forward(
    program: &mut MirProgram,
    memory: &MirPhysicalMemory,
    config: &Mir6502Config,
    trace: &Trace,
) -> Result<(usize, usize), Declined> {
    let origin = memory.program_image.as_ref().map_or(0, |image| image.start);
    let ds = dispatchers(program, origin);
    let loads = reloads(
        program,
        &ds,
        memory,
        config.enable_precise_callee_entry_flags,
        trace,
    );
    if loads.is_empty() {
        return Ok((0, 0));
    }
    let stores = if config.enable_scoped_storage_observation {
        candidates(&ds, &loads, memory)
    } else {
        Stores::new()
    };
    // A dispatcher can itself be another dispatcher's destination. Remember
    // which jumps lost the final flag producer before editing either body.
    let mut jumps = Vec::new();
    for d in &ds {
        for t in &d.tails {
            if let Some(indices) = loads.get(&(d.routine.id, t.block)) {
                let b = &d.routine.blocks[d.cfg.block_index(t.block).ok_or(Declined::Analysis)?];
                jumps.push((
                    d.routine.id,
                    t.block,
                    t.target,
                    indices.contains(&(b.ops.len() - 2)),
                ));
            }
        }
    }
    let count = loads.values().map(BTreeSet::len).sum();
    erase(program, &loads);
    let removed = prune_captures(program, stores, memory, trace);
    let mut entries = MirAcyclicEntryAnalysis::at_origin(program, origin);
    for (owner, block, target, changed_flags) in jumps {
        let r = program
            .routines
            .iter()
            .find(|r| r.id == owner)
            .ok_or(Declined::InvalidChange)?;
        let b = r
            .blocks
            .iter()
            .find(|b| b.id == block)
            .ok_or(Declined::InvalidChange)?;
        if tail(r, b, &mut entries).is_none_or(|t| t.target != target)
            || (changed_flags
                && program
                    .routines
                    .iter()
                    .find(|r| r.id == target)
                    .is_none_or(observes_nz))
        {
            return Err(Declined::CalleeContract);
        }
    }
    Ok((count, removed))
}

fn prune_captures(
    program: &mut MirProgram,
    mut stores: Stores,
    memory: &MirPhysicalMemory,
    trace: &Trace,
) -> usize {
    if stores.is_empty() {
        return 0;
    }
    // No outgoing load precedes the entry prefix. Removing loads leaves
    // the capture indices intact. Rebuild the exact subset once if a store was refused.
    let mut candidate = program.clone();
    remove_stores(&mut candidate, &stores);
    let blocked = check_stores(&candidate, &stores, memory, trace);
    if !blocked.is_empty() {
        stores.retain(|byte, sites| {
            sites.retain(|(owner, _, _)| !blocked.contains(&(*owner, *byte)));
            !sites.is_empty()
        });
        if stores.is_empty() {
            return 0;
        }
        candidate.clone_from(program);
        remove_stores(&mut candidate, &stores);
        if !check_stores(&candidate, &stores, memory, trace).is_empty() {
            return 0;
        }
    }
    *program = candidate;
    stores.values().map(Vec::len).sum()
}

#[cfg(test)]
mod tests;
