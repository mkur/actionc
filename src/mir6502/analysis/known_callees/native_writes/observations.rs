use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BufferUse {
    Ordinary,
    CompoundDestination,
    Cio,
    CioDescriptorWrite,
}

impl BufferUse {
    fn can_redirect(self, base: u16, bytes: u16, carrier: Option<u8>) -> bool {
        // Accessing the cartridge bank controls can replace the code of the
        // selected wrapper during execution. Record input and NOTE can also
        // redirect later accesses by overwriting their own pointer bytes.
        self != Self::Ordinary && crate::callee6502::sys_cio::accesses_bank_controls(base, bytes)
            || self == Self::CioDescriptorWrite && (0xa1u16..=0xa6).any(|a| a.wrapping_sub(base) < bytes)
            || self == Self::CompoundDestination && carrier.is_some_and(|lo| {
                [lo, lo.wrapping_add(1)].into_iter()
                    .any(|byte| u16::from(byte).wrapping_sub(base) < bytes)
            })
    }
}


/// Collect explicit destinations independently of complete exit summaries.
/// Even a routine containing another, opaque operation can contain an explicit
/// address that a relocation must preserve. Each formal is visited once per
/// routine; concrete addresses stay local to the invocation that supplied them.
pub(in crate::mir6502) fn native_numeric_observations(
    program: &MirProgram,
) -> BTreeSet<(u16, u16)> {
    let known = MirKnownCalleeSummaries {
        fixed_storage: Arc::new(MirFixedStorage::new(program)),
        ..Default::default()
    };
    let mut ranges = BTreeSet::new();
    let mut pending = Vec::new();
    let mut seen = BTreeSet::new();
    let mut calls = BTreeMap::<_, Vec<_>>::new();
    let mut trackers = BTreeMap::new();
    for routine in &program.routines {
        let origins = std::cell::LazyCell::new(|| formal_origins(
            program, routine, &known, TracePurpose::NumericObservation));
        if routine
            .frame
            .callee_review
            .as_ref()
            .is_some_and(|r| !r.facts.buffers.is_empty())
            && let Some(facts) = super::super::reviewed_contract(program, routine)
            && let Some(buffers) = super::super::reviewed_buffers::buffer_accesses(routine, facts)
        {
            pending.extend(
                buffers
                    .iter()
                    .filter_map(|b| FormalWrite::from_reviewed(b, routine.id))
                    .map(|w| (routine.id, w, BufferUse::Ordinary)),
            );
        }
        for b in &routine.blocks {
            for (op_index, op) in b.ops.iter().enumerate() {
                let site = MirSite::Op {
                    block: b.id,
                    op_index,
                };
                if let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = op
                {
                    calls.entry(*id).or_default().push((routine, site, op));
                }
                if crate::mir6502::runtime_contracts::library::has_cio_entry(program, op) {
                    let values = trackers.entry(routine.id).or_insert_with(||
                        crate::mir6502::runtime_contracts::buffers::argument_values(program, routine)).as_ref();
                    let MirOp::Call { args, .. } = op else { unreachable!() };
                    let supplied = args.iter().map(|a| crate::mir6502::abi::action_arg_width_bytes(a.width)).sum();
                    // The entry contract has already checked the actual argument lanes.
                    let lanes = crate::mir6502::abi::argument_lanes(supplied).unwrap();
                    let fixed = crate::mir6502::runtime_contracts::library::cio_buffer_observations(
                        program, op, values.map(|v| (v, site)), |argument, bytes, descriptor| {
                            let access = FormalWrite { argument, offset: 0, bytes, indexed_global: None, carrier: None,
                                excluded_bases: Default::default(), count: None, reviewed_copy: None };
                            if let Some(base) = values.and_then(|values| known.call_argument_base(
                                TracePurpose::NumericObservation, program, routine, op, values, site, access, &lanes)) {
                                let usage = if descriptor { BufferUse::CioDescriptorWrite } else { BufferUse::Cio };
                                observe(base, access, routine.id, usage, &mut pending, &mut ranges);
                            }
                        });
                    for (base, bytes) in fixed {
                        if BufferUse::Cio.can_redirect(base, bytes, None) { ranges.extend([(0, u16::MAX), (u16::MAX, 1)]); }
                        else { ranges.insert((base, bytes)); }
                    }
                }
                if let Some(source) = compound_source(op) {
                    let values = trackers.entry(routine.id)
                        .or_insert_with(|| crate::mir6502::runtime_contracts::buffers::argument_values(program, routine))
                        .as_ref();
                    if let Some((base, mut read)) = values.and_then(|values| indirect_base(
                        TracePurpose::NumericObservation, program, routine, &known, values, site,
                        source, false, || origins.compound_sources.get(&site).copied(),
                    )) {
                        // Reading both bytes cannot retarget the source pair.
                        read.carrier = None;
                        observe(base, read, routine.id, BufferUse::Ordinary, &mut pending, &mut ranges);
                    }
                }
                let destination = if let MirOp::Store {
                    dst: MirAddr::Deref { ptr, offset },
                    width,
                    ..
                } = op
                {
                    let write = FormalWrite {
                        argument: 0,
                        offset: *offset,
                        bytes: crate::mir6502::abi::action_arg_width_bytes(*width),
                        indexed_global: None,
                        carrier: None,
                        excluded_bases: Default::default(),
                        count: None, reviewed_copy: None,
                    };
                    retained_base(program, routine, &known.fixed_storage, site, ptr, write).map(|base| (base, write))
                } else if destination(op).is_some() {
                    trackers
                        .entry(routine.id)
                        .or_insert_with(|| {
                            crate::mir6502::runtime_contracts::buffers::argument_values(
                                program, routine,
                            )
                        })
                        .as_ref()
                        .and_then(|values| {
                            store_base(
                                TracePurpose::NumericObservation,
                                program,
                                routine,
                                &known,
                                values,
                                site,
                                op,
                                || origins.destinations.get(&site).copied(),
                            )
                        })
                } else {
                    None
                };
                if let Some((base, write)) = destination {
                    let usage = if matches!(op, MirOp::IndirectWordCompound { .. } | MirOp::AbsoluteWordSubToIndirect { .. }) {
                        BufferUse::CompoundDestination
                    } else {
                        BufferUse::Ordinary
                    };
                    observe(base, write, routine.id, usage, &mut pending, &mut ranges);
                }
            }
        }
    }
    while let Some((id, write, usage)) = pending.pop() {
        if !seen.insert((id, write, usage)) {
            continue;
        }
        for &(routine, site, call) in calls.get(&id).into_iter().flatten() {
            let Some(values) = trackers
                .entry(routine.id)
                .or_insert_with(|| {
                    crate::mir6502::runtime_contracts::buffers::argument_values(program, routine)
                })
                .as_ref()
            else {
                continue;
            };
            let write = write.at_call(program, routine, call, &known, values, site);
            if write.bytes == 0 { continue; }
            if let Some(base) = known.call_base(
                TracePurpose::NumericObservation,
                program,
                routine,
                call,
                values,
                site,
                write,
            ) {
                observe(base, write, routine.id, usage, &mut pending, &mut ranges);
            }
        }
    }
    ranges
}

fn observe(
    base: Base,
    write: FormalWrite,
    owner: RoutineId,
    usage: BufferUse,
    pending: &mut Vec<(RoutineId, FormalWrite, BufferUse)>,
    ranges: &mut BTreeSet<(u16, u16)>,
) {
    match base {
        Base::Numeric(n) => {
            let start = n.wrapping_add(write.offset);
            if usage.can_redirect(start, write.bytes, write.carrier) {
                // A later iteration can reload the overwritten pointer and reach any address.
                ranges.extend([(0, u16::MAX), (u16::MAX, 1)]);
            } else {
                ranges.insert((start, write.bytes));
            }
        }
        Base::Formal(argument) => pending.push((owner, FormalWrite { argument, ..write }, usage)),
        Base::Image | Base::Object => {}
    }
}
