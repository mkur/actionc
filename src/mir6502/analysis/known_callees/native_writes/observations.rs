use super::*;
use super::indexed_cells::{invocation_observations, observation_targets};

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
    native_numeric_observations_with_layout(program, None)
}

pub(in crate::mir6502) fn native_numeric_observations_with_layout(
    program: &MirProgram,
    layout: Option<&super::super::super::record_bases::MirPhysicalMemory>,
) -> BTreeSet<(u16, u16)> {
    let known = MirKnownCalleeSummaries {
        fixed_storage: Arc::new(MirFixedStorage::at_origin(program,
            layout.and_then(|m| m.program_image.as_ref()).map_or(0, |r| r.start))),
        ..Default::default()
    };
    let indexed_targets = observation_targets(program);
    let mut ranges = BTreeSet::new();
    let mut pending = Vec::new();
    let mut seen = BTreeSet::new();
    let mut calls = BTreeMap::<_, Vec<_>>::new();
    let mut trackers = BTreeMap::new();
    for routine in &program.routines {
        let mut indexed = IndexedWrites::default();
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
                    if indexed_targets.contains(id) {
                        invocation_observations(program, &known, routine, op, site, &indexed, &indexed_targets,
                            &mut |base, bytes, write| record_indexed(&mut ranges, layout, base, bytes, write));
                    }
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
                                excluded_bases: Default::default(), count: None, reviewed_copy: None, ram_destination: false };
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
                if let Some(review) = block_reviews::reviewed_block_at(program, routine, op) {
                    if let Some(layout) = layout
                        && review.direct.writes.iter().any(|operand|
                            operand.resolve(program, routine.id, None).is_some_and(|ranges|
                                ranges.iter().any(|range| fixed_storage_address(program, &range.base)
                                    .is_some_and(|address| reviewed_write_aliases_image(layout, address, range.bytes)))))
                    {
                        ranges.extend([(0, u16::MAX), (u16::MAX, 1)]);
                    }
                    for (direction, buffer) in review.buffers.iter().enumerate() {
                        let Some((cell, bytes)) = buffer else { continue; };
                        let access = FormalWrite { argument: 0, offset: 0, bytes: *bytes, indexed_global: None,
                            carrier: if direction == 1 { review.carrier } else { None },
                            excluded_bases: Default::default(), count: None, reviewed_copy: None, ram_destination: false };
                        let mut bases = block_buffer_bases(program, routine, &known, site, cell.clone(), access);
                        if let Some(range) = reviewed_buffer_range(program, routine, &known, site, &review, direction)
                            && let Some(base) = fixed_storage_address(program, &range.base)
                        {
                            bases.push(Base::Numeric(base));
                        }
                        for base in bases {
                            let redirects = direction == 1 && matches!(base, Base::Numeric(start)
                                if reviewed_write_may_redirect(&review, start, *bytes)
                                    || layout.is_some_and(|m| reviewed_write_aliases_image(m, start, *bytes)));
                            if redirects {
                                ranges.extend([(0, u16::MAX), (u16::MAX, 1)]);
                            } else {
                                observe(base, access, routine.id, BufferUse::Ordinary, &mut pending, &mut ranges);
                            }
                        }
                    }
                }
                if let Some((base, bytes)) = indexed.numeric_read(program, routine, &known, site, op) {
                    record_indexed(&mut ranges, layout, base, bytes, false);
                }
                if indexed.record(program, routine, &known, site, op).is_some() {
                    if let Some((base, bytes)) = indexed.numeric(site, &known.fixed_storage) {
                        record_indexed(&mut ranges, layout, base, bytes, true);
                    }
                    continue;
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
                        count: None, reviewed_copy: None, ram_destination: false,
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

fn record_indexed(
    ranges: &mut BTreeSet<(u16, u16)>,
    layout: Option<&super::super::super::record_bases::MirPhysicalMemory>,
    base: u16,
    bytes: u16,
    write: bool,
) {
    if write && layout.is_some_and(|memory| reviewed_write_aliases_image(memory, base, bytes)) {
        ranges.extend([(0, u16::MAX), (u16::MAX, 1)]);
    } else {
        ranges.insert((base, bytes));
    }
}

fn reviewed_write_aliases_image(
    layout: &super::super::super::record_bases::MirPhysicalMemory,
    start: u16,
    bytes: u16,
) -> bool {
    // The image also contains the source pointer cell, which the block can
    // reload. Without placement the caller cannot eliminate that alias.
    layout.program_image.as_ref().is_none_or(|image|
        (0..bytes).any(|i| image.contains(&start.wrapping_add(i))))
}

/// An earlier opaque operation can hide the reaching definition. Include every
/// explicit word assignment to the named cell as well as its selected byte lanes.
fn block_buffer_bases(
    program: &MirProgram, routine: &MirRoutine, known: &MirKnownCalleeSummaries,
    site: MirSite, cell: MirMem, access: FormalWrite,
) -> Vec<Base> {
    let mut bases = Vec::new();
    for block in &routine.blocks {
        for (op_index, op) in block.ops.iter().enumerate() {
            if let MirOp::Store { dst: MirAddr::Direct(dst), src, width: MirWidth::Word } = op
                && *dst == cell
                && let Some(base) = retained_base(program, routine, &known.fixed_storage,
                    MirSite::Op { block: block.id, op_index }, src, access) {
                bases.push(base);
            }
        }
    }
    bases.extend(paired_origin(TracePurpose::NumericObservation, program, routine, known, site,
        [Lane::Cell(cell.clone()), Lane::Cell(offset_mem(&cell, 1))], 0, access.bytes));
    bases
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
            if usage.can_redirect(start, write.bytes, write.carrier) || write.bytes > 1 && write.carrier.is_some_and(|lo| [lo, lo.wrapping_add(1)]
                .into_iter().any(|byte| u16::from(byte).wrapping_sub(start) < write.bytes))
            {
                // A later iteration can reload the overwritten pointer and reach any address.
                ranges.extend([(0, u16::MAX), (u16::MAX, 1)]);
            } else {
                ranges.insert((start, write.bytes));
            }
        }
        Base::Formal(argument) => pending.push((owner, FormalWrite { argument, ..write }, usage)),
        Base::Image(_) | Base::Object => {}
    }
}
