//! Compose a reviewed native buffer bound with the selected MIR scratch.
//! The bound comes from the embedded Action! source. Physical writes come
//! from the current selection, including the actual helper bindings.

use super::*;
use crate::callee6502::{
    ArgumentBuffer, BufferLength, sys_real_decimal::RealDecimal, sys_review::SysReview,
};
use crate::runtime::Runtime;
use crate::mir6502::abi::{
    action_arg_home, canonical_call_lanes, direct_parameter_frame_matches, parameter_bytes,
    validate_direct_call_result,
};
use crate::mir6502::analysis::{
    effects::classify_op,
    known_callees::{MirKnownCalleeSummaries, MirKnownMemoryWrites, fixed_storage_address,
        record_physical_writes, scheduled_compare},
    machine_values::MirMachineValueAvailability,
    sites::MirSite,
    use_def::local_word_temp_definition,
};

fn checked_binding(op: &MirOp) -> Option<(SysReview, &MirLibraryBinding, RoutineId)> {
    let MirOp::Call {
        target: MirCallTarget::Routine(target),
        abi,
        args,
        ..
    } = op
    else {
        return None;
    };
    let binding = abi.library.as_deref()?;
    let review = binding.sys_review?;
    if binding.implementation.as_ref()?.target != MirRuntimeHelperTarget::Routine(*target)
        || !abi.params.iter().eq(args.iter().map(|arg| &arg.home))
        || canonical_call_lanes(&binding.interface, args).is_err()
        || validate_direct_call_result(&binding.interface, op).is_err()
    {
        return None;
    }
    Some((review, binding, *target))
}

pub(super) fn binding(op: &MirOp) -> Option<(SysReview, &MirLibraryBinding, RoutineId)> {
    checked_binding(op).filter(|(review, _, _)| {
        matches!(review, SysReview::WideDecimal(_) | SysReview::RealDecimal(_))
    })
}

pub(super) fn observation_binding(op: &MirOp) -> Option<(SysReview, &MirLibraryBinding, RoutineId)> {
    checked_binding(op).filter(|(review, _, _)| match review {
        SysReview::WideDecimal(_) | SysReview::RealDecimal(_) => true,
        SysReview::NativeNumericIo(io) => io.real_buffer().is_some(),
        _ => false,
    })
}

#[cfg(test)]
pub(super) fn buffers_at(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
    values: Option<(&MirMachineValueAvailability, MirSite)>,
) -> Vec<(u16, u16, bool)> {
    let Some((review, binding, _)) = observation_binding(op) else {
        return Vec::new();
    };
    let Some(facts) = facts_at(program, routine, op, review, binding, values) else {
        return Vec::new();
    };
    facts
        .buffers
        .into_iter()
        .filter_map(|buffer| buffer_at(program, routine, op, values, binding, buffer))
        .collect()
}

/// An unterminated OS-B result can make the wrapper observe memory beyond the
/// FPP workspace. A redirected output pointer can likewise escape its buffer.
pub(in crate::mir6502) fn observations_at(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
    values: Option<(&MirMachineValueAvailability, MirSite)>,
    memory: Option<&crate::mir6502::analysis::record_bases::MirPhysicalMemory>,
) -> Vec<(u16, u16)> {
    let Some((review, binding, _)) = observation_binding(op) else {
        return Vec::new();
    };
    let all_memory = || vec![(0, u16::MAX), (u16::MAX, 1)];
    let Some(facts) = facts_at(program, routine, op, review, binding, values) else {
        return all_memory();
    };
    let mut ranges: Vec<_> = facts
        .reads
        .unwrap_or_default()
        .into_iter()
        .map(|range| (range.start, range.end - range.start + 1))
        .collect();
    for buffer in facts.buffers {
        if let Some((address, bytes, output)) =
            buffer_at(program, routine, op, values, binding, buffer)
        {
            if output && (address < 0x100 || address.checked_add(bytes - 1).is_none()) {
                return all_memory();
            }
            if review == SysReview::RealDecimal(RealDecimal::StrR)
                && memory.is_some_and(|layout| {
                    (0..bytes).any(|i| !layout.execution_disjoint(address + i))
                })
            {
                return all_memory();
            }
            ranges.push((address, bytes));
        }
    }
    ranges
}

fn facts_at(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
    review: SysReview,
    binding: &MirLibraryBinding,
    values: Option<(&MirMachineValueAvailability, MirSite)>,
) -> Option<crate::callee6502::CallFacts<()>> {
    if review != SysReview::RealDecimal(RealDecimal::StrR) {
        return Some(review.facts(|_| None, None));
    }
    let facts = RealDecimal::StrR.facts(true);
    // A store to ROM or banked memory cannot witness the bytes FASC reads.
    // Output over FPP scratch could also overwrite its own terminator.
    let ordinary = |buffer| {
        let (address, bytes, _) = buffer_at(program, routine, op, values, binding, buffer)?;
        (address >= 0x0600 && address.checked_add(bytes - 1)? < 0x4000).then_some(address)
    };
    let source = ordinary(facts.buffers[0])?;
    ordinary(facts.buffers[1])?;
    let (_, site) = values?;
    normalized_real_at(program, routine, site, source).then_some(facts)
}

/// Only cross register argument setup and stores to the outgoing ZP lanes.
/// Any other operation between the complete literal copy and the call leaves
/// the source unproven, including alias writes, predecessor joins and calls.
fn normalized_real_at(
    program: &MirProgram,
    routine: &MirRoutine,
    site: MirSite,
    address: u16,
) -> bool {
    let MirSite::Op { block, op_index } = site else {
        return false;
    };
    let Some(ops) = routine
        .blocks
        .iter()
        .find(|b| b.id == block)
        .and_then(|block| block.ops.get(..op_index))
    else {
        return false;
    };
    for op in ops.iter().rev() {
        match op {
            MirOp::PackedRealCopy {
                source: MirAddr::Direct(MirMem::Static { id, offset: 0 }),
                destination: MirAddr::Direct(dest),
                source_offset: 0,
                destination_offset: 0,
                ..
            } if fixed_storage_address(program, dest) == Some(address) => {
                let Some(data) = program.statics.iter().find(|data| data.id == *id) else {
                    return false;
                };
                if data.mutable || !data.image.relocations.is_empty() {
                    return false;
                }
                let Ok(bytes) = <[u8; 6]>::try_from(data.image.bytes.as_slice()) else {
                    return false;
                };
                return crate::atari_real::AtariReal::from_bytes(bytes).is_normalized();
            }
            MirOp::Move {
                src:
                    MirValue::StorageAddrByte { .. }
                    | MirValue::Def(_)
                    | MirValue::ConstU8(_)
                    | MirValue::ConstU16(_),
                ..
            }
            | MirOp::LoadImm { .. }
            | MirOp::LeaAddr { .. } => {}
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                width: MirWidth::Byte,
                src: MirValue::Def(_) | MirValue::StorageAddrByte { .. } | MirValue::ConstU8(_),
            } if (0xa3..=0xaf).contains(&slot.0) => {}
            _ => return false,
        }
    }
    false
}

fn buffer_at(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
    values: Option<(&MirMachineValueAvailability, MirSite)>,
    binding: &MirLibraryBinding,
    buffer: ArgumentBuffer,
) -> Option<(u16, u16, bool)> {
    let BufferLength::Fixed(bytes) = buffer.length else {
        return None;
    };
    let index = usize::from(buffer.pointer.checked_sub(1)?);
    let parameters = binding.interface.frame.direct_parameter_abi.as_deref()?;
    if parameters.get(index) != Some(&MirDirectParamAbi::Pointer) {
        return None;
    }
    let offset = parameter_bytes(&parameters[..index])?;
    let address = buffers::argument_word(program, op, offset, values).or_else(|| {
        let (_, site) = values?;
        let MirOp::Call { args, .. } = op else {
            return None;
        };
        let home = action_arg_home(offset, MirWidth::Word);
        let arg = args
            .iter()
            .find(|arg| arg.width == MirWidth::Word && arg.home == home)?;
        let MirValue::Def(MirDef::VTemp(temp)) = arg.value else {
            return None;
        };
        // A retained address-of is still a complete word. Once expanded,
        // only the actual staged byte values can authorize the call.
        let (
            _,
            MirOp::LeaAddr {
                target,
                width: MirWidth::Word,
                ..
            },
        ) = local_word_temp_definition(routine, site, temp)?
        else {
            return None;
        };
        fixed_storage_address(program, target)
    })?;
    Some((address, bytes, buffer.write))
}

pub(super) fn invocation_at(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
    values: (&MirMachineValueAvailability, MirSite),
    origin: u16,
    scheduled: Option<&MirKnownCalleeSummaries>,
) -> Option<invocation::InvocationSummary> {
    let (review, binding, target) = binding(op)?;
    let facts = facts_at(program, routine, op, review, binding, Some(values))?;
    let decimal_buffers = facts
        .buffers
        .into_iter()
        .map(|buffer| {
            let (address, bytes, output) =
                buffer_at(program, routine, op, Some(values), binding, buffer)?;
            let last = address.checked_add(bytes - 1)?;
            // RAM below the program excludes the callee's captures, spills,
            // local arrays, stack, hardware and fixed address carriers.
            (address >= 0x0600 && last < origin && last < 0xd000)
                .then_some((address..=last, output))
        })
        .collect::<Option<Vec<_>>>()?;
    let implementation = binding.implementation.as_ref()?;
    let mut writes = MirKnownMemoryWrites::Exact(Vec::new());
    record_selected_writes(
        program,
        implementation,
        target,
        review,
        None,
        scheduled,
        &mut BTreeSet::new(),
        &mut writes,
    )?;
    for mem in buffers::absolute_writes(facts.writes.unwrap_or_default()) {
        writes.record(mem);
    }
    let MirKnownMemoryWrites::Exact(mut writes) = writes else {
        return None;
    };
    if writes
        .iter()
        .filter_map(|mem| fixed_storage_address(program, mem))
        .any(|byte| {
            decimal_buffers
                .iter()
                .any(|(buffer, _)| buffer.contains(&byte))
        })
    {
        return None;
    }
    for (buffer, output) in decimal_buffers {
        if output {
            writes.extend(buffer.map(MirMem::Absolute));
        }
    }
    let slots = facts.defines_on_return;
    let selected = program
        .routines
        .iter()
        .find(|routine| routine.id == target)?;
    if !slots.is_empty() && !defines_on_all_returns(selected, &slots) {
        return None;
    }
    let MirOp::Call { abi, .. } = op else {
        return None;
    };
    Some(invocation::InvocationSummary {
        sys_review: Some(review),
        inputs: abi.params.clone(),
        writes,
        definitions: slots
            .into_iter()
            .map(|slot| MirMem::FixedZeroPage(MirFixedZpSlot(slot)))
            .collect(),
        register_definitions: MirRegisterSet::default(),
        buffers: Vec::new(),
    })
}

/// The reviewed native wrappers pass a private text array to CIO and compose
/// the same converter bounds used by the direct SYS decimal entries.
pub(in crate::mir6502) fn native_io_return_writes(
    program: &MirProgram,
    caller: &MirRoutine,
    site: MirSite,
    op: &MirOp,
    origin: Option<u16>,
    scheduled: Option<&MirKnownCalleeSummaries>,
) -> Option<MirKnownMemoryWrites> {
    let (review @ SysReview::NativeNumericIo(io), binding, target) = checked_binding(op)? else {
        return None;
    };
    if !error::fixed_default_call(op) {
        return None;
    }
    let origin = origin.filter(|&origin| origin > 0x05ff)?;
    let implementation = binding.implementation.as_ref()?;
    let mut workspace = vec![(0x05c0, 0x05cf)];
    if let Some(buffer) = io.real_buffer() {
        let values = buffers::argument_values(program, caller)?;
        let (address, bytes, output) =
            buffer_at(program, caller, op, Some((&values, site)), binding, buffer)?;
        let end = address.checked_add(bytes - 1)?;
        if address < 0x0600 || end >= origin.min(if output { 0x8000 } else { 0x4000 }) {
            return None;
        }
        if output {
            workspace.push((address, end));
        } else if !normalized_real_at(program, caller, site, address) {
            return None;
        }
        workspace.extend(crate::callee6502::sys_decimal::FPP_ASCII_WORKSPACE);
    }
    let (entry, eol) = io.cio_entries(binding.runtime);
    let scratch = std::iter::once(0x11).chain(
        std::iter::once(entry).chain(eol).flat_map(|kind| kind.transfer(binding.runtime).scratch.iter().copied())
    );
    let mut selected = MirKnownMemoryWrites::Exact(Vec::new());
    record_selected_writes(
        program, implementation, target, review, Some(binding.runtime), scheduled, &mut BTreeSet::new(), &mut selected,
    )?;
    let MirKnownMemoryWrites::Exact(selected) = selected else { return None; };
    Some(library::cio_footprint(scratch, &workspace, selected))
}

fn record_selected_writes(
    program: &MirProgram,
    implementation: &MirRuntimeImplementation,
    target: RoutineId,
    review: SysReview,
    runtime: Option<Runtime>,
    scheduled: Option<&MirKnownCalleeSummaries>,
    visited: &mut BTreeSet<RoutineId>,
    writes: &mut MirKnownMemoryWrites,
) -> Option<()> {
    if !visited.insert(target) {
        return Some(());
    }
    let selected = program
        .routines
        .iter()
        .find(|routine| routine.id == target)?;
    let planned = implementation
        .routines
        .iter()
        .find(|routine| routine.id == target)?;
    if selected.name != planned.name
        || selected.frame.direct_parameter_abi != planned.frame.direct_parameter_abi
        || selected.direct_result_abi != planned.direct_result_abi
        || !direct_parameter_frame_matches(selected)
        || selected.blocks.is_empty()
    {
        return None;
    }
    let name = selected.name.rsplit("::").next()?;
    let native = match (review, runtime) {
        (SysReview::NativeNumericIo(io), Some(runtime)) => {
            let (entry, eol) = io.cio_entries(runtime);
            Some((runtime, [Some(entry), eol]))
        }
        _ => None,
    };
    if let Some((Runtime::Standalone, entries)) = native
        && entries.into_iter().flatten().any(|kind| kind.name().eq_ignore_ascii_case(name))
    {
        // The checked-in CIO wrapper writes its private buffer or reads it
        // and dispatches through the reviewed status and error tail.
        let actual = MirRuntimeImplementation::capture(
            program, &MirRuntimeHelperTarget::Routine(target), None, None,
        )?;
        return (actual.routines.iter().all(|r| implementation.routines.contains(r))
            && actual.machines.iter().all(|m| implementation.machines.contains(m))
            && actual.adjacent_entries.iter().all(|pair| implementation.adjacent_entries.contains(pair)))
            .then_some(());
    }
    if (matches!(review, SysReview::WideDecimal(_)) || native.is_some())
        && matches!(name, "SysLongError" | "CartLongError")
    {
        // The independently matched source uses an opaque terminal shim. If
        // Error returns, the shim stops in its own loop. Its machine bytes
        // must remain current and its observations stay outside a returning
        // caller's preservation footprint.
        let [block] = selected.blocks.as_slice() else {
            return None;
        };
        let [MirOp::MachineBlock { id, .. }] = block.ops.as_slice() else {
            return None;
        };
        let witness = implementation
            .machines
            .iter()
            .find(|machine| machine.id == *id)?;
        let current = program
            .machine_blocks
            .iter()
            .find(|machine| machine.id == *id)?;
        return (selected.blocks == planned.blocks && witness == current).then_some(());
    }
    let direct_targets: BTreeSet<_> = planned
        .blocks
        .iter()
        .flat_map(|block| &block.ops)
        .filter_map(|op| match op {
            MirOp::Call {
                target: MirCallTarget::Routine(id),
                ..
            } => Some(*id),
            _ => None,
        })
        .collect();
    let mut retained_targets = BTreeSet::new();
    let real = match (review, name) {
        (SysReview::RealDecimal(real), _) => Some(real),
        (SysReview::NativeNumericIo(_), "SysStrR") => Some(RealDecimal::StrR),
        (SysReview::NativeNumericIo(_), "SysValR") => Some(RealDecimal::ValR),
        _ => None,
    };
    let fpp_entry = real.map(RealDecimal::fpp_entry);
    let cartridge_entries = native.filter(|(runtime, _)| *runtime == Runtime::ActionCart)
        .into_iter().flat_map(|(_, entries)| entries.into_iter().flatten()).collect::<Vec<_>>();
    let cartridge_cio = |op: &MirOp| {
        let MirOp::Call {
            target: MirCallTarget::Runtime { address: Some(addr), .. }
                | MirCallTarget::Builtin { address: Some(addr), .. }, ..
        } = op else { return false; };
        cartridge_entries.iter().any(|kind| kind.address() == *addr)
    };
    let mut planned_cio = planned.blocks.iter().flat_map(|b| &b.ops).filter(|op| cartridge_cio(op));
    let mut next_cio = planned_cio.next();
    let mut saw_fpp = false;
    let reviewed_fpp = fpp_entry.and_then(|entry| {
        planned
            .blocks
            .iter()
            .flat_map(|block| &block.ops)
            .find_map(|op| fpp_call_target(op, entry))
    });
    // Pending evidence belongs to this exact selected body. Bound analyses
    // still require current helper bindings and actual physical destinations.
    let pending = scheduled.and_then(|facts| facts.pending.get(&target)).copied().unwrap_or_default();
    let flags = scheduled.and_then(|facts| facts.pending_flags.get(&target));
    for (site, op) in selected.blocks.iter().flat_map(|block| block.ops.iter().enumerate()
        .map(move |(op_index, op)| (MirSite::Op { block: block.id, op_index }, op))) {
        match op {
            MirOp::Call {
                target: MirCallTarget::Routine(id),
                args,
                ..
            } if direct_targets.contains(id) => {
                let callee = program.routines.iter().find(|routine| routine.id == *id)?;
                canonical_call_lanes(callee, args).ok()?;
                validate_direct_call_result(callee, op).ok()?;
                retained_targets.insert(*id);
                record_selected_writes(program, implementation, *id, review, runtime, scheduled, visited, writes)?;
            }
            MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. } => {
                let summary = pending.invocation(program, selected, op)?;
                for mem in summary.writes {
                    writes.record(mem);
                }
            }
            MirOp::Call { .. }
                if !saw_fpp
                    && reviewed_fpp.is_some()
                    && fpp_entry.and_then(|entry| fpp_call_target(op, entry)) == reviewed_fpp =>
            {
                saw_fpp = true;
            }
            MirOp::Call { target, abi, args, result, additional_results, .. } if cartridge_cio(op) => {
                let MirOp::Call { target: witness, args: planned_args, result: None, additional_results: planned_results, .. } =
                    next_cio?
                else { return None; };
                let physical_lanes = |args: &[MirCallArg]| {
                    let mut lanes = Vec::new();
                    for arg in args {
                        lanes.extend(crate::mir6502::abi::physical_lanes(&arg.home, arg.width)?);
                    }
                    Some(lanes)
                };
                if target != witness || physical_lanes(planned_args)? != physical_lanes(args)?
                    || !abi.params.iter().eq(args.iter().map(|arg| &arg.home))
                    || result.is_some() || !additional_results.is_empty() || !planned_results.is_empty()
                {
                    return None;
                }
                next_cio = planned_cio.next();
            }
            MirOp::Call { .. } | MirOp::MachineBlock { .. } | MirOp::Barrier { .. } => return None,
            _ => {
                let projected = flags.and_then(|flags| scheduled_compare(op, site, flags));
                let effects = classify_op(projected.as_ref().unwrap_or(op));
                // The source review covers the string access and private
                // indexed stores. The selected body must still use an ordinary
                // indirect recipe and expose every additional physical write.
                let bounded_store = matches!(
                    op,
                    MirOp::StoreIndirect { .. }
                        | MirOp::Store {
                            dst: MirAddr::FixedIndirectIndexedY { .. }
                                | MirAddr::IndirectIndexedY { .. },
                            ..
                        }
                        | MirOp::Store {
                            dst: MirAddr::AbsoluteIndexedX {
                                base: MirMem::Local { .. }
                            } | MirAddr::AbsoluteIndexedY {
                                base: MirMem::Local { .. }
                            },
                            ..
                        }
                ) || real == Some(RealDecimal::ValR)
                    && matches!(op, MirOp::PackedRealCopy {
                    source: MirAddr::Direct(mem), destination: MirAddr::FixedIndirectIndexedY { .. } | MirAddr::IndirectIndexedY { .. },
                    source_offset: 0, destination_offset: 0, negate: false,
                } if fixed_storage_address(program, mem) == Some(0xd4));
                if effects.memory.opaque
                    || !effects.logical.temp_defs.is_empty()
                    || (effects.memory.indirect_writes || effects.memory.may_write_any)
                        && !bounded_store
                    || effects.homes.unknown_writes && !bounded_store
                {
                    return None;
                }
                record_physical_writes(selected, effects, writes);
            }
        }
    }
    if retained_targets != direct_targets || fpp_entry.is_some() && !saw_fpp || next_cio.is_some() {
        return None;
    }
    Some(())
}

fn fpp_call_target(op: &MirOp, entry: u16) -> Option<&MirCallTarget> {
    let MirOp::Call {
        target,
        abi,
        args,
        result: None,
        additional_results,
        ..
    } = op
    else {
        return None;
    };
    (matches!(
        target,
        MirCallTarget::Runtime {
            address: Some(address),
            ..
        } | MirCallTarget::Builtin {
            address: Some(address),
            ..
        }
        if *address == entry
    ) && args.is_empty()
        && abi.params.is_empty()
        && abi.result.is_none()
        && abi.additional_results.is_empty()
        && additional_results.is_empty())
    .then_some(target)
}

fn defines_on_all_returns(routine: &MirRoutine, slots: &BTreeSet<u8>) -> bool {
    let mut returns = routine
        .blocks
        .iter()
        .filter(|block| matches!(block.terminator, MirTerminator::Return));
    let defines_result = |block: &MirBlock| {
        let mut remaining = slots.clone();
        // Current decimal parsers write their four result lanes in their
        // return block, after all calls. A different selected shape is open.
        for op in block.ops.iter().rev() {
            if matches!(
                op,
                MirOp::Call { .. } | MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. }
            ) {
                return false;
            }
            if let MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                width: MirWidth::Byte,
                ..
            } = op
            {
                remaining.remove(&slot.0);
            }
            if remaining.is_empty() {
                return true;
            }
        }
        false
    };
    returns.next().is_some_and(defines_result) && returns.all(defines_result)
}
