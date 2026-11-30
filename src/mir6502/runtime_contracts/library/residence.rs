//! Reviewed SYS effects for source homes at direct and nested call sites.
use super::{cio, graphics, *};
use crate::callee6502::sys_cio::{CioBuffer, CioTransfer};
use crate::mir6502::analysis::{
    effects::MirHomeByte,
    known_callees::{MirKnownCalleeSummaries, MirKnownMemoryWrites},
};
use crate::mir6502::runtime_contracts::invocation::InvocationEntry;
use crate::mir6502::runtime_contracts::error::{self, Continuation, HandlerContexts};
pub(in crate::mir6502) use super::file_cio::data_range as ram_destination;

pub(in crate::mir6502) fn ram_outputs(
    program: &MirProgram,
    caller: &MirRoutine,
    site: MirSite,
    call: &MirOp,
    origin: u16,
) -> Option<(MirKnownMemoryWrites, Vec<(u16, u16)>)> {
    if origin <= 0x05cf || !error::fixed_default_call(call) {
        return None;
    }
    let (SysReview::Cio(kind), runtime, params) = cio::checked_entry(program, call)? else {
        return None;
    };
    let transfer = kind.transfer(runtime);
    let offset = |arg: u8| crate::mir6502::abi::parameter_bytes(params.get(..usize::from(arg))?);
    let values = std::cell::LazyCell::new(|| super::super::buffers::argument_values(program, caller));
    let outputs = file_cio::ram_outputs(&transfer, |arg| {
        super::super::buffers::argument_byte_value(
            program, call, offset(arg)?, MirWidth::Byte, values.as_ref().map(|values| (values, site)),
        )
    })?;
    if outputs.is_empty() {
        return None;
    }
    let offsets = outputs.into_iter().map(|(arg, bytes)| {
        Some((offset(arg)?, bytes))
    }).collect::<Option<_>>()?;
    let scratch = std::iter::once(0x11).chain(transfer.scratch.iter().copied());
    Some((cio::cio_footprint(scratch, &[(0x05c0, 0x05cf)], vec![]), offsets))
}

pub(in crate::mir6502) fn cio_writes(
    transfer: &CioTransfer,
    workspace: &[(u16, u16)],
    origin: Option<u16>,
    handler: Vec<MirMem>,
) -> Option<MirKnownMemoryWrites> {
    workspace.iter().all(|&(_, end)| origin.is_some_and(|origin| end < origin))
        .then(|| cio::cio_home_writes(transfer, workspace, handler))
}

/// Return footprints independent of the call site's staged values.
pub(in crate::mir6502) fn fixed_writes(
    program: &MirProgram,
    call: &MirOp,
    origin: Option<u16>,
) -> Option<MirKnownMemoryWrites> {
    if !super::super::error::fixed_default_call(call) {
        return None;
    }
    if let Some(transfer) = cio::reviewed_cio_transfer(program, call)
        && !matches!(transfer.buffer, CioBuffer::StringOutput { .. })
        && let Some(workspace) = transfer.reviewed_return_workspace()
    {
        return cio_writes(&transfer, workspace, origin, vec![]);
    }
    graphics::graphics_return_writes(program, call, origin)
}

/// With an exiting handler, only a successful return can supply a result.
/// The workspace is still reserved for the whole invocation.
pub(in crate::mir6502) fn entry(
    program: &MirProgram,
    caller: &MirRoutine,
    call: &MirOp,
    origin: u16,
    handlers: &HandlerContexts,
) -> Option<InvocationEntry> {
    if let Some((kind, runtime)) = error::entry(program, call) {
        let continuation = handlers.continuation(caller.id, call);
        let (inputs, _) = dispatch_accesses(call, kind, runtime, continuation)?;
        return entry_from_lanes(call, inputs, &[]);
    }
    if error::fixed_default_call(call) {
        return cio_entry_with_handler(
            program, call, &[], fixed_writes(program, call, Some(origin)).is_some(),
        );
    }
    let transfer = cio::reviewed_cio_transfer(program, call)?;
    let workspace = transfer.reviewed_return_workspace()?;
    match handlers.continuation(caller.id, call)? {
        Continuation::Exits => cio_entry_with_handler(
            program, call, &[], workspace.iter().all(|&(_, end)| end < origin),
        ),
        Continuation::Returns(handler) => {
            let inputs: Vec<_> = handler.inputs.iter().copied().collect();
            cio_entry_with_handler(program, call, &inputs, false)
        }
    }
}

fn dispatch_accesses(
    call: &MirOp,
    kind: crate::callee6502::sys_error::ErrorEntry,
    runtime: crate::runtime::Runtime,
    continuation: Option<Continuation<'_>>,
) -> Option<(BTreeSet<u8>, Vec<MirMem>)> {
    use crate::callee6502::sys_error::ErrorEntry;
    match continuation {
        Some(Continuation::Returns(handler)) if kind != ErrorEntry::Error || handler.accepts(call) => {
            let mut inputs = handler.inputs.clone();
            if runtime == crate::runtime::Runtime::Standalone {
                inputs.extend([0x0a, 0x0b]);
            }
            let mut writes = if kind == ErrorEntry::Panic { vec![] } else { handler.writes.clone() };
            if kind == ErrorEntry::Break {
                writes.push(MirMem::Absolute(0x04c1));
            }
            Some((inputs, writes))
        }
        Some(Continuation::Exits) => Some(((0..=u8::MAX).collect(), vec![])),
        _ if kind == ErrorEntry::Panic => Some(((0..=u8::MAX).collect(), vec![])),
        _ => None,
    }
}

pub(in crate::mir6502) fn cio_entry_with_handler(
    program: &MirProgram,
    call: &MirOp,
    handler_inputs: &[u8],
    exits_on_error: bool,
) -> Option<InvocationEntry> {
    let workspace = cio::cio_entry_workspace(program, call)?;
    let results = if exits_on_error {
        let (review, _, _) = cio::checked_entry(program, call)?;
        match review {
            SysReview::Graphics(crate::callee6502::sys_graphics::GraphicsRoutine::Locate) => &[0xa0][..],
            SysReview::Cio(_) => cio::reviewed_cio_transfer(program, call)?.successful_result,
            _ => &[],
        }
    } else {
        &[]
    };
    entry_from_lanes(
        call,
        workspace.into_iter().chain(handler_inputs.iter().copied()),
        results,
    )
}

pub(super) fn entry_from_lanes(
    call: &MirOp,
    fixed: impl IntoIterator<Item = u8>,
    results: &[u8],
) -> Option<InvocationEntry> {
    let MirOp::Call { args, .. } = call else { return None; };
    let mut entry = InvocationEntry::default();
    entry.homes.reads.extend(
        fixed.into_iter().map(|byte| MirHomeByte::FixedZeroPage(MirFixedZpSlot(byte))),
    );
    for arg in args {
        for lane in crate::mir6502::abi::physical_lanes(&arg.home, arg.width)? {
            match lane {
                MirParamLane::Reg(MirReg::A) => entry.machine.0.registers.a = true,
                MirParamLane::Reg(MirReg::X) => entry.machine.0.registers.x = true,
                MirParamLane::Reg(MirReg::Y) => entry.machine.0.registers.y = true,
                MirParamLane::ZeroPage(slot) => {
                    entry.homes.reads.insert(MirHomeByte::FixedZeroPage(slot));
                }
            }
        }
    }
    entry.homes.writes.extend(
        results.iter().map(|&byte| MirHomeByte::FixedZeroPage(MirFixedZpSlot(byte))),
    );
    Some(entry)
}

pub(in crate::mir6502) fn native_io_entry_at(
    program: &MirProgram,
    caller: &MirRoutine,
    site: MirSite,
    call: &MirOp,
    origin: u16,
) -> Option<InvocationEntry> {
    use crate::codegen::runtime_zp::{BRKKEY, DEVICE};
    super::super::native_decimal::native_io_return_writes(program, caller, site, call, Some(origin))?;
    // Keep result definitions conservative for the selected native body.
    entry_from_lanes(call, [BRKKEY.address() as u8, DEVICE.address() as u8], &[])
}

pub(in crate::mir6502) fn writes_at(
    program: &MirProgram,
    caller: &MirRoutine,
    site: MirSite,
    call: &MirOp,
    origin: Option<u16>,
    known: &MirKnownCalleeSummaries,
) -> Option<MirKnownMemoryWrites> {
    if let Some(writes) = fixed_writes(program, call, origin) {
        return Some(writes);
    }
    let continuation = || known.handlers().continuation(caller.id, call);
    if let Some((kind, runtime)) = error::entry(program, call) {
        let (_, writes) = dispatch_accesses(call, kind, runtime, continuation())?;
        return Some(MirKnownMemoryWrites::Exact(writes));
    }
    if let Some(transfer) = cio::reviewed_cio_transfer(program, call)
        && let Some(workspace) = transfer.reviewed_return_workspace()
    {
        let handler = match continuation()? {
            Continuation::Exits => vec![],
            Continuation::Returns(handler) => handler.writes.clone(),
        };
        return cio_writes(&transfer, workspace, origin, handler);
    }
    if let Some(writes) = formatted::formatted_return_writes(program, caller, site, call, origin, known)
        .or_else(|| file_cio::file_return_writes(program, caller, site, call, origin, known))
        .or_else(|| super::super::native_decimal::native_io_return_writes(program, caller, site, call, origin))
    {
        return Some(writes);
    }
    let invocation = super::library_invocation_at(program, caller, site, call, origin)?;
    let values = super::super::buffers::argument_values(program, caller);
    Some(invocation.normal_writes(program, call, values.as_ref().map(|values| (values, site))))
}
