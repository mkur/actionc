//! Instantiate indexed effects in the selected native invocation.
use super::*;

pub(in crate::mir6502::analysis::known_callees) fn dependent_routines(
    program: &MirProgram,
) -> BTreeSet<RoutineId> {
    let mut parents = BTreeMap::<_, Vec<_>>::new();
    let mut pending = Vec::new();
    for routine in &program.routines {
        for block in &routine.blocks {
            let mut preparations = Vec::new();
            for op in &block.ops {
                match op {
                    MirOp::Call {
                        target: MirCallTarget::Routine(target),
                        ..
                    } => {
                        parents.entry(*target).or_default().push(routine.id);
                    }
                    MirOp::MaterializeIndexedAddress {
                        consumer: MirAddressConsumer::IndirectIndexedY(pair),
                        base: MirValue::Word { lo, hi },
                        scale: 1 | 2,
                        ..
                    } if [lo, hi]
                        .into_iter()
                        .any(|v| matches!(v.as_ref(), MirValue::PointerCell(_))) =>
                    {
                        preparations.push(*pair);
                    }
                    _ if destination(op).is_some_and(|(pair, _, _, live_y)| {
                        !live_y && preparations.contains(&pair)
                    }) =>
                    {
                        pending.push(routine.id)
                    }
                    _ => {}
                }
            }
        }
    }
    let mut dependent = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if dependent.insert(id) {
            pending.extend(parents.get(&id).into_iter().flatten().copied());
        }
    }
    dependent
}

pub(in crate::mir6502::analysis::known_callees) fn invocation_writes(
    program: &MirProgram,
    known: &MirKnownCalleeSummaries,
    caller: &MirRoutine,
    call: &MirOp,
    site: MirSite,
) -> Option<MirKnownMemoryWrites> {
    IndexedInvocation {
        program,
        known,
        active: vec![caller.id],
    }
    .call(caller, call, site, &IndexedWrites::default(), &|_| None)
}

struct IndexedInvocation<'a> {
    program: &'a MirProgram,
    known: &'a MirKnownCalleeSummaries,
    active: Vec<RoutineId>,
}

impl IndexedInvocation<'_> {
    fn call(
        &mut self,
        caller: &MirRoutine,
        call: &MirOp,
        site: MirSite,
        indexed: &IndexedWrites,
        parent: &Entry<'_>,
    ) -> Option<MirKnownMemoryWrites> {
        let MirOp::Call {
            target: MirCallTarget::Routine(target),
            args,
            ..
        } = call
        else {
            return None;
        };
        if self.active.contains(target) || args.iter().any(|a| a.width != MirWidth::Byte) {
            return None;
        }
        let program = self.program;
        let known = self.known;
        let callee = program.routines.iter().find(|r| r.id == *target)?;
        if !matches!(
            callee.abi,
            crate::mir6502::ir::MirRoutineAbi::Action
                | crate::mir6502::ir::MirRoutineAbi::ActionObservable
        ) {
            return None;
        }
        let lanes = crate::mir6502::abi::canonical_call_lanes(callee, args).ok()?;
        crate::mir6502::abi::validate_direct_call_result(callee, call).ok()?;
        let values = std::cell::LazyCell::new(|| {
            crate::mir6502::runtime_contracts::buffers::argument_values(program, caller)
        });
        let entry = |origin| match origin {
            Origin::Input(byte) => {
                let lane = (*lanes.get(usize::from(byte))?).into();
                indexed
                    .lane(program, caller, known, site, lane, parent)
                    .or_else(|| {
                        let (argument, lane) = word_argument(callee, byte)?;
                        let max = paged_index::argument_upper_bound_with(
                            program,
                            caller,
                            callee,
                            known,
                            call,
                            values.as_ref()?,
                            site,
                            argument,
                            &|guard, cells, lanes| {
                                cells.iter().zip(lanes).all(|(cell, lane)| {
                                    let compare = indexed.lane_origin(
                                        program,
                                        caller,
                                        known,
                                        guard,
                                        Lane::Cell(cell.clone()),
                                    );
                                    let outgoing = indexed.lane_origin(
                                        program,
                                        caller,
                                        known,
                                        site,
                                        lane.into(),
                                    );
                                    matches!((compare, outgoing),
                                        (Some(Origin::Input(l)), Some(Origin::Input(r))) if l == r)
                                })
                            },
                        )?;
                        Some(Byte::BoundedArgument {
                            owner: *target,
                            argument,
                            lane,
                            max,
                        })
                    })
            }
            Origin::DataCell(mem) => {
                let lane = Lane::Cell(physical_cell(caller, known, &mem)?);
                indexed.lane(program, caller, known, site, lane, parent)
            }
            _ => None,
        };
        self.active.push(*target);
        let result = self.body(callee, &entry);
        self.active.pop();
        result
    }

    fn body(&mut self, routine: &MirRoutine, entry: &Entry<'_>) -> Option<MirKnownMemoryWrites> {
        let cfg = MirCfg::from_routine(routine).ok()?;
        let mut pending: Vec<_> = routine
            .blocks
            .iter()
            .filter_map(|b| matches!(b.terminator, MirTerminator::Return).then_some(b.id))
            .collect();
        let mut returning = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if cfg.reachable().contains(&id) && returning.insert(id) {
                pending.extend(cfg.predecessors(id));
            }
        }
        if returning.is_empty() {
            return None;
        }
        let mut indexed = IndexedWrites::default();
        let mut writes = MirKnownMemoryWrites::exact();
        for id in cfg
            .reverse_postorder()
            .iter()
            .filter(|id| returning.contains(id))
        {
            let block = &routine.blocks[cfg.block_index(*id)?];
            for (op_index, op) in block.ops.iter().enumerate() {
                let site = MirSite::Op {
                    block: block.id,
                    op_index,
                };
                if let Some(indirect) =
                    indexed.record_with_entry(self.program, routine, self.known, site, op, entry)
                {
                    writes.merge(&indirect);
                    record_physical_writes(routine, classify_op(op), &mut writes);
                } else if let Some(invocation) =
                    crate::mir6502::runtime_contracts::invocation(self.program, routine, op)
                {
                    writes.merge(&invocation.normal_writes(self.program, op, None));
                } else if matches!(op, MirOp::Call { .. }) {
                    writes.merge(&self.call(routine, op, site, &indexed, entry)?);
                } else {
                    summarize_op_writes(op, routine, self.known, &mut writes);
                }
                if matches!(writes, MirKnownMemoryWrites::Unknown) {
                    return None;
                }
            }
        }
        Some(writes)
    }
}

fn word_argument(callee: &MirRoutine, byte: u16) -> Option<(u16, u8)> {
    let mut start = 0;
    for param in callee.frame.direct_parameter_abi.as_ref()? {
        let width = param.width().bytes();
        if width == 2 && (start..start + width).contains(&byte) {
            return Some((start, (byte - start) as u8));
        }
        start += width;
    }
    None
}
