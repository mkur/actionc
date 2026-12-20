//! Instantiate indexed effects in the selected native invocation.
use super::*;
use crate::mir6502::ir::MirBlockId;

pub(in crate::mir6502::analysis::known_callees) fn dependent_routines(
    program: &MirProgram,
) -> BTreeSet<RoutineId> {
    dependent_accesses(program, false)
}

pub(in crate::mir6502::analysis::known_callees) fn observation_targets(
    program: &MirProgram,
) -> BTreeSet<RoutineId> {
    dependent_accesses(program, true)
}

fn dependent_accesses(program: &MirProgram, include_reads: bool) -> BTreeSet<RoutineId> {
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
                    _ if [
                        indexed_destination(op),
                        include_reads.then(|| indexed_source(op)).flatten(),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|(pair, _, _, live_y)| !live_y && preparations.contains(&pair)) =>
                    {
                        pending.push(routine.id)
                    }
                    _ => preparations.extend(pointer_cell_preparation(op)),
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

const UNRESOLVED: &str = "unresolved indexed cell writes";

pub(in crate::mir6502::analysis::known_callees) fn invocation_writes(
    program: &MirProgram,
    known: &MirKnownCalleeSummaries,
    caller: &MirRoutine,
    call: &MirOp,
    site: MirSite,
) -> Result<MirKnownMemoryWrites, &'static str> {
    IndexedInvocation {
        program,
        known,
        active: vec![caller.id],
        observations: None,
    }
    .call(caller, call, site, &IndexedWrites::default(), &|_| None)
}

pub(in crate::mir6502::analysis::known_callees) fn invocation_observations(
    program: &MirProgram,
    known: &MirKnownCalleeSummaries,
    caller: &MirRoutine,
    call: &MirOp,
    site: MirSite,
    indexed: &IndexedWrites,
    targets: &BTreeSet<RoutineId>,
    record: &mut dyn FnMut(u16, u16, bool),
) {
    let _ = IndexedInvocation {
        program,
        known,
        active: vec![caller.id],
        observations: Some(Observations { targets, record }),
    }
    .call(caller, call, site, indexed, &|_| None);
}

struct Observations<'a> {
    targets: &'a BTreeSet<RoutineId>,
    record: &'a mut dyn FnMut(u16, u16, bool),
}

struct IndexedInvocation<'a> {
    program: &'a MirProgram,
    known: &'a MirKnownCalleeSummaries,
    active: Vec<RoutineId>,
    observations: Option<Observations<'a>>,
}

impl IndexedInvocation<'_> {
    fn call(
        &mut self,
        caller: &MirRoutine,
        call: &MirOp,
        site: MirSite,
        indexed: &IndexedWrites,
        parent: &Entry<'_>,
    ) -> Result<MirKnownMemoryWrites, &'static str> {
        let MirOp::Call {
            target: MirCallTarget::Routine(target),
            args,
            ..
        } = call
        else {
            return Err(UNRESOLVED);
        };
        if self.active.contains(target) || args.iter().any(|a| a.width != MirWidth::Byte) {
            return Err(UNRESOLVED);
        }
        if self
            .observations
            .as_ref()
            .is_some_and(|o| !o.targets.contains(target))
        {
            return Err(UNRESOLVED);
        }
        let program = self.program;
        let known = self.known;
        let callee = program
            .routines
            .iter()
            .find(|r| r.id == *target)
            .ok_or(UNRESOLVED)?;
        if !matches!(
            callee.abi,
            crate::mir6502::ir::MirRoutineAbi::Action
                | crate::mir6502::ir::MirRoutineAbi::ActionObservable
        ) {
            return Err(UNRESOLVED);
        }
        let lanes =
            crate::mir6502::abi::canonical_call_lanes(callee, args).map_err(|_| UNRESOLVED)?;
        crate::mir6502::abi::validate_direct_call_result(callee, call).map_err(|_| UNRESOLVED)?;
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

    fn body(
        &mut self,
        routine: &MirRoutine,
        entry: &Entry<'_>,
    ) -> Result<MirKnownMemoryWrites, &'static str> {
        let cfg = MirCfg::from_routine(routine).map_err(|_| UNRESOLVED)?;
        let returning = self
            .observations
            .is_none()
            .then(|| returning_blocks(routine, &cfg));
        if returning.as_ref().is_some_and(BTreeSet::is_empty) {
            return Err(UNRESOLVED);
        }
        let mut indexed = IndexedWrites::default();
        let mut writes = MirKnownMemoryWrites::exact();
        for id in cfg
            .reverse_postorder()
            .iter()
            .filter(|id| returning.as_ref().is_none_or(|blocks| blocks.contains(id)))
        {
            let block = &routine.blocks[cfg.block_index(*id).ok_or(UNRESOLVED)?];
            for (op_index, op) in block.ops.iter().enumerate() {
                let site = MirSite::Op {
                    block: block.id,
                    op_index,
                };
                if let Some(observations) = self.observations.as_mut()
                    && let Some((base, bytes)) =
                        indexed.read_with_entry(self.program, routine, self.known, site, op, entry)
                {
                    (observations.record)(base, bytes, false);
                }
                let indirect =
                    indexed.record_with_entry(self.program, routine, self.known, site, op, entry);
                if let Some(observations) = self.observations.as_mut() {
                    if let Some((base, bytes)) = indexed.numeric(site, &self.known.fixed_storage) {
                        (observations.record)(base, bytes, true);
                    }
                    // An open effect at one operation does not erase an explicit
                    // observation at a different operation or on another path.
                    if matches!(op, MirOp::Call { .. }) {
                        let _ = self.call(routine, op, site, &indexed, entry);
                    }
                    continue;
                }
                if let Ok(ref indirect) = indirect {
                    writes.merge(indirect);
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
                    return Err(indirect.err().unwrap_or(UNRESOLVED));
                }
            }
        }
        Ok(writes)
    }
}

fn returning_blocks(routine: &MirRoutine, cfg: &MirCfg) -> BTreeSet<MirBlockId> {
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
    returning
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
