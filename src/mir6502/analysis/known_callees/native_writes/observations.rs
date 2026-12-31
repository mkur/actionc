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


/// Collect explicit addresses independently of complete exit summaries.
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
    retained_pointer_observations(program, &mut ranges);
    let mut pending = Vec::new();
    let mut seen = BTreeSet::new();
    let mut calls = BTreeMap::<_, Vec<_>>::new();
    let mut trackers = BTreeMap::new();
    for routine in &program.routines {
        let mut indexed = IndexedWrites::default();
        let origins = std::cell::LazyCell::new(|| formal_origins(
            program, routine, &known, TracePurpose::NumericObservation, &BTreeSet::new()));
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
                            let access = FormalWrite { argument, offset: 0, bytes, carrier: None,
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
                for (i, source) in indirect_sources(op).into_iter().enumerate() {
                    let Some(source) = source else { continue; };
                    let values = trackers.entry(routine.id)
                        .or_insert_with(|| crate::mir6502::runtime_contracts::buffers::argument_values(program, routine))
                        .as_ref();
                    if let Some((base, mut read)) = values.and_then(|values| indirect_base(
                        TracePurpose::NumericObservation, program, routine, &known, values, site,
                        source, false, || origins.sources.get(&site)?[i],
                    )) {
                        // A read alone cannot retarget the source pair.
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
                        let access = FormalWrite { argument: 0, offset: 0, bytes: *bytes,
                            carrier: if direction == 1 { review.carrier } else { None },
                            excluded_bases: Default::default(), count: None, reviewed_copy: None, ram_destination: false };
                        let mut bases = block_buffer_bases(program, routine, &known, site, cell.clone(), access);
                        if let Some(ReviewedBuffer::Physical { start, .. }) =
                            reviewed_buffer(program, routine, &known, site, &review, direction)
                        {
                            bases.push(Base::Numeric(start));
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
                let access = if let MirOp::Store { dst: MirAddr::Deref { ptr, offset }, width, .. }
                    | MirOp::Load { src: MirAddr::Deref { ptr, offset }, width, .. } = op
                {
                    let write = FormalWrite {
                        argument: 0,
                        offset: *offset,
                        bytes: crate::mir6502::abi::action_arg_width_bytes(*width),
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
                if let Some((base, write)) = access {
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

/// Before selection splits words into lanes, follow copies backwards from
/// indirect accesses to literal assignments. Keep all alternatives at joins
/// and across calls through shared cells. This is only an exclusion list:
/// no assignment is assumed to reach a use or prove that a byte is safe.
fn retained_pointer_observations(program: &MirProgram, ranges: &mut BTreeSet<(u16, u16)>) {
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
    enum Word {
        Literal(u16),
        Temp(RoutineId, crate::mir6502::ir::MirTempId),
        Cell(Option<RoutineId>, MirMem),
    }
    let mut sources = BTreeMap::<Word, Vec<Word>>::new();
    let mut pending = Vec::new();
    for r in &program.routines {
        let cell = |mem: &MirMem| {
            if let Some(address) = fixed_storage_address(program, mem) {
                Word::Cell(None, MirMem::Absolute(address))
            } else {
                let shared = matches!(mem, MirMem::Global { .. } | MirMem::Static { .. });
                Word::Cell((!shared).then_some(r.id), mem.clone())
            }
        };
        let value = |v: &MirValue| match v {
            MirValue::ConstU8(n) => Some(Word::Literal(u16::from(*n))),
            MirValue::ConstU16(n) => Some(Word::Literal(*n)),
            MirValue::Def(MirDef::VTemp(temp)) => Some(Word::Temp(r.id, *temp)),
            _ => None,
        };
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            let (addr, width) = match op {
                MirOp::Extend { dst: MirDef::VTemp(temp), src: MirValue::ConstU8(n),
                    from_width: MirWidth::Byte, to_width: MirWidth::Word, signed } => {
                    let n = if *signed { *n as i8 as u16 } else { u16::from(*n) };
                    sources.entry(Word::Temp(r.id, *temp)).or_default().push(Word::Literal(n));
                    continue;
                }
                MirOp::Load { dst: MirDef::VTemp(temp), src: MirAddr::Direct(mem), width: MirWidth::Word } => {
                    sources.entry(Word::Temp(r.id, *temp)).or_default().push(cell(mem));
                    continue;
                }
                MirOp::Store { dst: MirAddr::Direct(mem), src, width: MirWidth::Word } => {
                    if let Some(source) = value(src) {
                        sources.entry(cell(mem)).or_default().push(source);
                    }
                    continue;
                }
                MirOp::Load { src, width, .. } => (src, width),
                MirOp::Store { dst, width, .. } => (dst, width),
                _ => continue,
            };
            let (base, offset) = match addr {
                MirAddr::Deref { ptr, offset } => (value(ptr), *offset),
                MirAddr::PointerCell { ptr, offset } => (Some(cell(ptr)), *offset),
                MirAddr::ComputedIndex { base, offset, .. } => (value(base), *offset),
                MirAddr::PointerIndex { ptr, offset, .. } => (Some(cell(ptr)), *offset),
                _ => continue,
            };
            let Some(base) = base else { continue; };
            let offset = match addr {
                MirAddr::ComputedIndex { index, elem_size, .. }
                | MirAddr::PointerIndex { index, elem_size, .. } => {
                    // The indexed site analysis handles nonliteral bounds.
                    let Some(Word::Literal(i)) = value(index) else { continue; };
                    offset.wrapping_add(i.wrapping_mul(*elem_size))
                }
                _ => offset,
            };
            pending.push((base, offset, crate::mir6502::abi::action_arg_width_bytes(*width)));
        }
    }
    let mut seen = BTreeSet::new();
    while let Some((base, offset, bytes)) = pending.pop() {
        if let Word::Literal(n) = base {
            ranges.insert((n.wrapping_add(offset), bytes));
        } else if let Some(values) = sources.get(&base)
            && seen.insert((base, offset, bytes))
        {
            pending.extend(values.iter().cloned().map(|v| (v, offset, bytes)));
        }
    }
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
