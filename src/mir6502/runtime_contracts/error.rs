//! Separate the selected error vector from the routine which dispatches it.
//! Normal-return facts never remove reporting effects from the call itself.
use crate::callee6502::{
    sys_cio::{CioBuffer, accesses_bank_controls},
    sys_error::ErrorEntry,
    sys_graphics::GraphicsRoutine,
    sys_hardware::HardwareRoutine,
    sys_review::SysReview,
};
use crate::mir6502::analysis::{
    cfg::MirCfg,
    effects::classify_op,
    known_callees::{
        MirKnownCalleeSummaries, MirKnownMemoryReads, MirKnownMemoryWrites, fixed_storage_address,
    },
    machine_values::MirMachineValueAvailability,
    sites::MirSite,
};
use crate::mir6502::ir::*;
use crate::runtime::Runtime;
use std::collections::{BTreeSet, HashMap};

pub(in crate::mir6502) fn entry(
    program: &MirProgram,
    call: &MirOp,
) -> Option<(ErrorEntry, Runtime)> {
    let MirOp::Call { abi, args, .. } = call else {
        return None;
    };
    let SysReview::Error(entry) = abi.library.as_ref()?.sys_review? else {
        return None;
    };
    let binding = super::library::current_binding(program, call)?;
    let interface = &binding.interface;
    let params = interface.frame.direct_parameter_abi.as_ref()?;
    if interface.direct_result_abi != Some(MirDirectResultAbi::Void)
        || params.len() != entry.arity()
        || !params
            .iter()
            .all(|p| *p == MirDirectParamAbi::Scalar(MirAbiIntegerWidth::Byte))
        || !crate::mir6502::abi::direct_parameter_frame_matches(interface)
    {
        return None;
    }
    if !abi.params.iter().eq(args.iter().map(|arg| &arg.home)) {
        return None;
    }
    // Action permits omitted trailing argument slots. A returning handler's
    // entry proof still checks which register inputs these arguments supply.
    crate::mir6502::abi::canonical_argument_lanes(params.get(..args.len())?, args).ok()?;
    crate::mir6502::abi::validate_direct_call_result(interface, call).ok()?;
    Some((entry, binding.runtime))
}

/// Add the dispatcher's accesses on a path through a returning handler.
/// These are possible writes, never definite definitions on the no-key path.
pub(in crate::mir6502) fn returning_dispatch(
    kind: ErrorEntry,
    runtime: Runtime,
    inputs: &mut BTreeSet<u8>,
    writes: &mut Vec<MirMem>,
) {
    if runtime == Runtime::Standalone {
        inputs.extend([0x0a, 0x0b]);
    }
    if kind == ErrorEntry::CheckBreak {
        let key = crate::codegen::runtime_zp::BRKKEY.address();
        inputs.insert(key);
        writes.push(MirMem::FixedZeroPage(MirFixedZpSlot(key)));
    }
    if matches!(kind, ErrorEntry::Break | ErrorEntry::CheckBreak) {
        writes.push(MirMem::Absolute(0x04c1));
    }
}

fn vector(runtime: Runtime) -> &'static [u16] {
    match runtime {
        Runtime::ActionCart => &[0x04cb, 0x04cc, 0x04cd],
        Runtime::Standalone => &[0x000a, 0x000b],
    }
}

/// A root declaration covers opaque paths. An explicit store to the
/// selected vector takes precedence and goes through installation analysis.
pub(in crate::mir6502) fn contract(
    program: &MirProgram,
    runtime: Runtime,
    config: &crate::mir6502::Mir6502Config,
) -> ErrorVectorContract {
    if config.default_error_vector {
        let vector = vector(runtime);
        let writes_vector = program
            .routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| &b.ops)
            .any(|op| {
                classify_op(op).memory.direct_writes.iter().any(|w| {
                    fixed_storage_address(program, &w.base)
                        .is_some_and(|start| vector.iter().any(|v| v.wrapping_sub(start) < w.bytes))
                })
            });
        if !writes_vector {
            return ErrorVectorContract::FixedDefault;
        }
    }
    if config.default_error_vector || config.initial_error_handler_exits {
        ErrorVectorContract::InitiallyExits
    } else {
        ErrorVectorContract::Dynamic
    }
}

pub(in crate::mir6502) fn fixed_default_call(call: &MirOp) -> bool {
    matches!(call, MirOp::Call { abi, .. }
        if abi.library.as_ref().is_some_and(|b| b.error_vector == ErrorVectorContract::FixedDefault))
}

fn fixed_write_is_safe(
    program: &MirProgram,
    routine: &MirRoutine,
    base: &MirMem,
    bytes: u16,
    vector: &[u16],
    origin: u16,
) -> bool {
    if let Some(address) = fixed_storage_address(program, base) {
        // An absolute write into executable space could also patch the handler itself.
        return address
            .checked_add(bytes.saturating_sub(1))
            .is_some_and(|end| {
                // Stack edits and OS interrupt-vector installs can introduce
                // control flow outside the statically reachable routines.
                // COLOR is the single-byte pixel value consumed by Plot.
                end < origin.min(0xd000)
                    && (end < 0x0100 || address >= 0x0300 || (address == 0x02fd && bytes == 1))
            })
            && !vector.iter().any(|byte| byte.wrapping_sub(address) < bytes);
    }
    match *base {
        MirMem::ZeroPage(slot) => routine.frame.zero_page_allocations.iter().any(|a| {
            a.slot == slot
                && bytes <= u16::from(a.size)
                && !vector
                    .iter()
                    .any(|v| v.wrapping_sub(u16::from(a.start.0)) < bytes)
        }),
        MirMem::Spill { id, offset: 0 } => bytes == 1 && routine.frame.spills.contains(&id),
        _ => {
            crate::mir6502::analysis::bounded_pointers::Pointer::named(program, routine, base)
                .is_some_and(|p| p.covers(bytes))
                && (0..bytes).all(|i| {
                    !matches!(routine.frame.object_lane(base, i),
                    Some(MirParamLane::ZeroPage(slot)) if vector.contains(&u16::from(slot.0)))
                })
        }
    }
}

fn can_replace(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
    vector: &[u16],
    origin: u16,
) -> bool {
    let m = classify_op(op).memory;
    // An Atari bank-select read can change which cartridge services are visible.
    m.indirect_reads
        || !matches!(m.structured_reads, MirMemoryEffect::None)
        || m.direct_reads.iter().any(|r| {
            fixed_storage_address(program, &r.base)
                .is_some_and(|a| accesses_bank_controls(a, r.bytes))
        })
        || m.indirect_writes
        || m.opaque
        || m.may_write_any
        || !matches!(m.structured_writes, MirMemoryEffect::None)
        || m.direct_writes
            .iter()
            .any(|r| !fixed_write_is_safe(program, routine, &r.base, r.bytes, vector, origin))
}

/// SetColor and Rand have no error dispatch. Use the reviewed invocation
/// and its exact writes, including the multiplier workspace for a dynamic
/// Rand input. SetColor needs a proven index into the five color registers.
fn leaf_preserves_vector(
    program: &MirProgram,
    routine: &MirRoutine,
    call: &MirOp,
    values: Option<(&MirMachineValueAvailability, MirSite)>,
    vector: &[u16],
    origin: u16,
) -> bool {
    let Some(invocation) = super::library_invocation(program, call) else {
        return false;
    };
    let MirKnownMemoryWrites::Exact(writes) = invocation.normal_writes(program, call, values) else {
        return false;
    };
    writes.iter().all(|mem| match mem {
        MirMem::Absolute(0x02c4..=0x02c8) => origin > 0x02c8,
        MirMem::Absolute(0xd016..=0xd01a) => true, // GTIA color registers
        _ => fixed_write_is_safe(program, routine, mem, 1, vector, origin),
    })
}

/// Verify that the counted string lies in ordinary data. Reading cartridge
/// bank controls can switch out the wrapper before its status check.
fn counted_output_preserves_vector(
    program: &MirProgram,
    routine: &MirRoutine,
    state: (&MirMachineValueAvailability, MirSite),
    call: &MirOp,
    argument: u8,
    known: Option<&MirKnownCalleeSummaries>,
) -> Option<()> {
    let MirOp::Call { args, .. } = call else {
        return None;
    };
    // Print takes the pointer first. PrintD precedes it with one channel byte.
    if let Some(base) =
        super::buffers::argument_word(program, call, u16::from(argument), Some(state))
    {
        return (!accesses_bank_controls(base, 256)).then_some(());
    }
    let arg = args.get(usize::from(argument))?;
    let mem = match (&arg.width, &arg.value) {
        (MirWidth::Word, MirValue::StaticAddr(id)) => MirMem::Static { id: *id, offset: 0 },
        (MirWidth::Byte, _) => {
            let (MirArgHome::Reg(lo), MirArgHome::Reg(hi)) =
                (&arg.home, &args.get(usize::from(argument) + 1)?.home)
            else {
                return None;
            };
            known?.staged_argument_relocation(
                program, routine, state.1, MirParamLane::Reg(*lo), MirParamLane::Reg(*hi),
            )?
        }
        _ => return None,
    };
    let MirMem::Static { id, offset } = mem else {
        return None;
    };
    let data = program.statics.iter().find(|s| s.id == id)?;
    let string = data.image.bytes.get(usize::from(offset)..)?;
    (!data.mutable
        && data.image.relocations.is_empty()
        && usize::from(*string.first()?) < string.len())
    .then_some(())
}

fn program_entry(program: &MirProgram) -> Option<&MirRoutine> {
    let mut entries = program.routines.iter().filter(|r| {
        matches!(r.abi, MirRoutineAbi::ProgramEntry | MirRoutineAbi::ProgramEntryObservable)
    });
    let root = entries.next()?;
    entries.next().is_none().then_some(root)
}

/// Scheduling hint only. ErrorVector still checks reachability and all
/// potential replacements before the caller can use the callback's facts.
pub(in crate::mir6502) fn installed_handler(
    program: &MirProgram, runtime: Runtime, origin: u16,
) -> Option<RoutineId> {
    installation(program, program_entry(program)?, vector(runtime), origin).map(|(id, _)| id)
}

// Recognize a complete dominating installation in the program entry. The word
// before expansion and the two physical byte stores must select the same ID.
// On cart the JMP opcode is writable too. A partial patch cannot certify it.
fn installation(
    program: &MirProgram,
    root: &MirRoutine,
    vector: &[u16],
    origin: u16,
) -> Option<(RoutineId, usize)> {
    let pointer = vector[vector.len() - 2];
    let mut jmp = vector.len() == 2;
    let mut lanes = [None; 2];
    let mut values: Vec<(MirDef, MirValue)> = Vec::new();
    let value_of = |values: &[(MirDef, MirValue)], from: &MirDef| {
        values
            .iter()
            .rev()
            .find(|(dst, _)| dst == from)
            .map(|(_, v)| v.clone())
    };
    for (index, op) in root.blocks.first()?.ops.iter().enumerate() {
        match op {
            // Independent initialization may precede the vector stores. Only
            // skip plain stores with known operands and no register definitions.
            MirOp::Store {
                dst: MirAddr::Direct(_),
                src: MirValue::ConstU8(_) | MirValue::ConstU16(_) | MirValue::Def(_),
                ..
            } if !can_replace(program, root, op, vector, origin) => continue,
            MirOp::LoadImm {
                dst,
                value,
                width: MirWidth::Byte,
            } => {
                values.push((dst.clone(), MirValue::ConstU8(u8::try_from(*value).ok()?)));
            }
            MirOp::Move {
                dst,
                src:
                    src @ (MirValue::ConstU8(_)
                    | MirValue::ConstU16(_)
                    | MirValue::Def(_)
                    | MirValue::RoutineAddr(_)
                    | MirValue::RoutineAddrByte { .. }),
                ..
            } => {
                let value = if let MirValue::Def(from) = src {
                    value_of(&values, from)?
                } else {
                    src.clone()
                };
                values.push((dst.clone(), value));
            }
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                src,
                width,
            } => {
                let address = fixed_storage_address(program, mem)?;
                let value = if let MirValue::Def(from) = src {
                    value_of(&values, from)?
                } else {
                    src.clone()
                };
                match (address, width, &value) {
                    (a, MirWidth::Byte, MirValue::ConstU8(0x4c))
                        if vector.len() == 3 && a == vector[0] =>
                    {
                        jmp = true
                    }
                    (a, MirWidth::Word, MirValue::RoutineAddr(id)) if a == pointer => {
                        lanes = [Some(*id); 2]
                    }
                    (a, MirWidth::Byte, MirValue::RoutineAddrByte { id, byte })
                        if *byte < 2 && a == pointer + u16::from(*byte) =>
                    {
                        lanes[usize::from(*byte)] = Some(*id)
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
        if jmp && lanes[0].is_some() && lanes[0] == lanes[1] {
            return Some((lanes[0]?, index + 1));
        }
    }
    None
}

pub(in crate::mir6502) struct ErrorVector {
    pub handler: Option<RoutineId>, // None inherits the launch vector.
    pub reachable: BTreeSet<RoutineId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct HandlerContexts(HashMap<Runtime, HandlerContext>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct HandlerContext {
    reachable: BTreeSet<RoutineId>,
    handler: Option<ReturningHandler>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::mir6502) struct ReturningHandler {
    id: RoutineId,
    pub inputs: BTreeSet<u8>,
    pub writes: Vec<MirMem>,
    registers: MirRegisterSet,
}

pub(in crate::mir6502) enum Continuation<'a> {
    Exits,
    Returns(&'a ReturningHandler),
}

/// Calls whose entry or return obligations can depend on the program vector.
pub(in crate::mir6502) fn context_runtime(op: &MirOp) -> Option<Runtime> {
    let MirOp::Call { abi, .. } = op else { return None };
    let binding = abi.library.as_ref()?;
    (binding.error_vector != ErrorVectorContract::FixedDefault
        && matches!(binding.sys_review,
            Some(SysReview::Error(_) | SysReview::Cio(_) | SysReview::IntegerCardOutput { .. }
                | SysReview::Graphics(GraphicsRoutine::Plot))))
        .then_some(binding.runtime)
}

impl HandlerContexts {
    /// Resolve handlers against the settled summaries from the first pass.
    /// Callback evidence cannot depend on the new continuation guarantees.
    pub fn analyze(program: &MirProgram, origin: u16, known: &MirKnownCalleeSummaries) -> Self {
        let mut contexts = HashMap::new();
        for op in program.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops) {
            let Some(runtime) = context_runtime(op) else { continue };
            contexts.entry(runtime).or_insert_with(|| Self::context(program, runtime, origin, known));
        }
        Self(contexts.into_iter().filter_map(|(runtime, context)| Some((runtime, context?))).collect())
    }

    fn context(
        program: &MirProgram,
        runtime: Runtime,
        origin: u16,
        known: &MirKnownCalleeSummaries,
    ) -> Option<HandlerContext> {
        let proof = ErrorVector::analyze(program, runtime, origin, Some(known))?;
        let handler = if let Some(id) = proof.handler {
            use crate::mir6502::analysis::known_callees::MirAcyclicEntryAnalysis;
            let entry = MirAcyclicEntryAnalysis::at_origin(program, origin).analyze(id)?;
            if entry.inputs.flags.any() || entry.inputs.registers.sp {
                return None;
            }
            let (reads, writes) = exact_accesses(known, id)?;
            let mut inputs: BTreeSet<_> = entry.observed_zp().collect();
            for mem in reads {
                inputs.extend(handler_zp_byte(known, mem, origin).ok()?);
            }
            for mem in writes {
                handler_zp_byte(known, mem, origin).ok()?;
            }
            Some(ReturningHandler { id, inputs, writes: writes.to_vec(), registers: entry.inputs.registers })
        } else {
            None
        };
        Some(HandlerContext { reachable: proof.reachable, handler })
    }

    pub fn is_empty(&self) -> bool { self.0.is_empty() }

    pub fn continuation(&self, caller: RoutineId, call: &MirOp) -> Option<Continuation<'_>> {
        let MirOp::Call { abi, .. } = call else { return None; };
        let binding = abi.library.as_ref()?;
        if binding.error_vector == ErrorVectorContract::FixedDefault {
            return Some(Continuation::Exits);
        }
        let context = self.0.get(&binding.runtime)?;
        if !context.reachable.contains(&caller) {
            return None;
        }
        match &context.handler {
            Some(handler) if handler.id != caller => Some(Continuation::Returns(handler)),
            None if binding.error_vector == ErrorVectorContract::InitiallyExits => Some(Continuation::Exits),
            _ => None,
        }
    }
}

impl ReturningHandler {
    // Error permits omitted trailing register arguments.
    pub fn accepts(&self, call: &MirOp) -> bool {
        let MirOp::Call { args, .. } = call else { return false; };
        let lanes: Vec<_> = args.iter().filter_map(|arg|
            crate::mir6502::abi::physical_lanes(&arg.home, arg.width)).flatten().collect();
        [(MirReg::A, self.registers.a), (MirReg::X, self.registers.x), (MirReg::Y, self.registers.y)]
            .into_iter().all(|(reg, read)| !read || lanes.contains(&MirParamLane::Reg(reg)))
    }
}

impl ErrorVector {
    pub(in crate::mir6502) fn analyze(
        program: &MirProgram,
        runtime: Runtime,
        origin: u16,
        known: Option<&MirKnownCalleeSummaries>,
    ) -> Option<Self> {
        let vector = vector(runtime);
        if origin <= *vector.last()? {
            return None;
        }
        let root = program_entry(program)?;
        let installed = installation(program, root, vector, origin);
        let handler = installed.map(|(id, _)| id);
        let mut pending = vec![root.id];
        let mut reachable = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !reachable.insert(id) {
                continue;
            }
            let r = program.routines.iter().find(|r| r.id == id)?;
            let cfg = MirCfg::from_routine(r).ok()?;
            let values = std::cell::LazyCell::new(|| super::buffers::argument_values(program, r));
            for b in r.blocks.iter().filter(|b| cfg.reachable().contains(&b.id)) {
                let skip = if id == root.id && b.id == r.blocks[0].id {
                    installed.map_or(0, |(_, end)| end)
                } else {
                    0
                };
                for (op_index, op) in b.ops.iter().enumerate().skip(skip) {
                    if let Some((entry, _)) = entry(program, op) {
                        if let Some(handler) = handler {
                            pending.push(handler);
                        }
                        // The inherited case is a conditional proof for an exiting launch vector.
                        if entry.exits(handler.is_none()) {
                            break;
                        }
                        continue;
                    }
                    // CIO preserves the vector. Check the wrapper's additional
                    // writes and reads, and include the handler in the walk.
                    if let Some(transfer) = super::library::reviewed_cio_transfer(program, op)
                        && let Some(workspace) = transfer.reviewed_return_workspace()
                    {
                        if workspace.iter().any(|&(start, end)| {
                            end >= origin || vector.iter().any(|byte| (start..=end).contains(byte))
                        }) {
                            return None;
                        }
                        if let CioBuffer::StringOutput { argument, .. } = transfer.buffer {
                            let site = MirSite::Op {
                                block: b.id,
                                op_index,
                            };
                            counted_output_preserves_vector(
                                program,
                                r,
                                (values.as_ref()?, site),
                                op,
                                argument,
                                known,
                            )?;
                        }
                        if let Some(id) = handler {
                            pending.push(id);
                        }
                        continue;
                    }
                    if let MirOp::Call { abi, .. } = op
                        && let Some(binding) = &abi.library
                        && binding.runtime == runtime
                    {
                        let staged = match binding.sys_review {
                            Some(SysReview::Graphics(GraphicsRoutine::SetColor)) => {
                                let site = MirSite::Op { block: b.id, op_index };
                                Some((values.as_ref()?, site))
                            }
                            Some(SysReview::Hardware(HardwareRoutine::Rand)) => None,
                            // Graphics can dispatch ChkErr during either open.
                            // The launch guarantee cannot cover an installed callback.
                            Some(SysReview::Graphics(GraphicsRoutine::Graphics))
                                if handler.is_none()
                                    && super::library::graphics::graphics_preserves_vector(
                                        program, op, runtime, origin,
                                    ) => continue,
                            _ => return None,
                        };
                        if !leaf_preserves_vector(program, r, op, staged, vector, origin) {
                            return None;
                        }
                        continue;
                    }
                    if matches!(op, MirOp::SArgsCapture { .. }) {
                        // A verified copy cannot dispatch. Its stores must still
                        // preserve the vector and the installed callback.
                        let capture = super::sargs_capture(program, r, op)?;
                        if !capture.definitions.iter().chain(&capture.scratch)
                            .all(|mem| fixed_write_is_safe(program, r, mem, 1, vector, origin))
                        {
                            return None;
                        }
                        continue;
                    }
                    if handler == Some(id) && matches!(op, MirOp::MachineBlock { .. }) {
                        // A fully bounded machine leaf can take part in the same
                        // installation proof as an ordinary native handler.
                        let (reads, writes) = exact_accesses(known?, id)?;
                        if reads
                            .iter()
                            .chain(writes)
                            .all(|mem| fixed_write_is_safe(program, r, mem, 1, vector, origin))
                        {
                            continue;
                        }
                        return None;
                    }
                    match op {
                        MirOp::Call {
                            target: MirCallTarget::Routine(child),
                            abi,
                            ..
                        } if abi.library.is_none() => pending.push(*child),
                        MirOp::Call { .. }
                        | MirOp::RuntimeHelper { .. }
                        | MirOp::MachineBlock { .. }
                        | MirOp::Barrier { .. } => return None,
                        _ if can_replace(program, r, op, vector, origin) => return None,
                        _ => {}
                    }
                }
            }
        }
        Some(Self { handler, reachable })
    }
}

pub(in crate::mir6502) fn exact_accesses(
    known: &MirKnownCalleeSummaries,
    id: RoutineId,
) -> Option<(&[MirMem], &[MirMem])> {
    let summary = known.get(id)?;
    match (summary.reads(), summary.writes()) {
        (MirKnownMemoryReads::Exact(reads), MirKnownMemoryWrites::Exact(writes)) => {
            Some((reads, writes))
        }
        _ => None,
    }
}

// Only source-owned image bytes and addresses below the image are disjoint
// from the caller's old inline home. A numeric address in the image needs an
// additional final-layout proof before a source home can move.
pub(in crate::mir6502) fn handler_zp_byte(
    known: &MirKnownCalleeSummaries,
    mem: &MirMem,
    origin: u16,
) -> Result<Option<u8>, &'static str> {
    let fixed = known.fixed_storage();
    if fixed.is_ordinary_image_byte(mem) {
        return Ok(None);
    }
    let address = fixed
        .address(mem)
        .filter(|&a| a < origin)
        .ok_or("unresolved error handler storage")?;
    Ok(u8::try_from(address).ok())
}

pub(in crate::mir6502) fn apply(
    program: &mut MirProgram,
    runtime: Runtime,
    origin: u16,
    contract: ErrorVectorContract,
) {
    let mut calls = Vec::new();
    for (r, routine) in program.routines.iter().enumerate() {
        for (b, block) in routine.blocks.iter().enumerate() {
            for (i, op) in block.ops.iter().enumerate() {
                if let Some((entry, _)) = entry(program, op)
                    && entry.exits(true)
                {
                    calls.push((r, b, i, entry));
                }
            }
        }
    }
    if calls.is_empty() {
        return;
    }
    let inherited = (contract == ErrorVectorContract::InitiallyExits)
        .then(|| ErrorVector::analyze(program, runtime, origin, None))
        .flatten()
        .filter(|proof| proof.handler.is_none());
    let mut modified = BTreeSet::new();
    for (r, b, i, entry) in calls {
        let routine = &mut program.routines[r];
        if !entry.exits(
            contract == ErrorVectorContract::FixedDefault
                || inherited
                    .as_ref()
                    .is_some_and(|p| p.reachable.contains(&routine.id)),
        ) {
            continue;
        }
        let block = &mut routine.blocks[b];
        if i >= block.ops.len() {
            continue;
        }
        block.ops.truncate(i + 1);
        block.terminator = MirTerminator::Unreachable;
        modified.insert(r);
    }
    for r in modified {
        let routine = &mut program.routines[r];
        let cfg = MirCfg::from_routine(routine).expect("verified CFG with edges removed");
        routine.blocks.retain(|b| cfg.reachable().contains(&b.id));
    }
}
