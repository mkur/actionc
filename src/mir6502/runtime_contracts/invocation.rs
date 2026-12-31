//! Entry transfers and successful-return writes. These are deliberately not
//! full observation summaries for deletion or motion.
use super::*;
use crate::mir6502::analysis::{
    effects::{MirFlagSet, MirHomeByte},
    home_liveness::MirHomeTransfer,
    machine_liveness::MirMachineLiveSet,
};

pub(in crate::mir6502) struct InvocationSummary {
    pub sys_review: Option<crate::callee6502::sys_review::SysReview>,
    pub inputs: Vec<MirArgHome>,
    pub definitions: Vec<MirMem>,
    pub register_definitions: MirRegisterSet,
    pub writes: Vec<MirMem>,
    pub buffers: Vec<super::buffers::BufferAccess>,
}

impl InvocationSummary {
    pub fn home_transfer(&self) -> MirHomeTransfer {
        MirHomeTransfer {
            reads: self.inputs.iter().filter_map(|h| match h {
                MirArgHome::FixedZeroPage(s) => Some(MirHomeByte::FixedZeroPage(*s)),
                _ => None,
            }).collect(),
            writes: self.definitions.iter().filter_map(|m| match m {
                MirMem::FixedZeroPage(s) => Some(MirHomeByte::FixedZeroPage(*s)),
                _ => None,
            }).collect(),
        }
    }

    pub fn machine_transfer(&self) -> (MirMachineLiveSet, MirMachineLiveSet) {
        let mut registers = MirRegisterSet::default();
        for home in &self.inputs {
            match home {
                MirArgHome::Reg(MirReg::A) => registers.a = true,
                MirArgHome::Reg(MirReg::X) => registers.x = true,
                MirArgHome::Reg(MirReg::Y) => registers.y = true,
                _ => {},
            }
        }
        (MirMachineLiveSet { registers, flags: MirFlagSet::default() },
            MirMachineLiveSet { registers: self.register_definitions, flags: MirFlagSet::default() })
    }
}

pub(in crate::mir6502) fn invocation(program: &MirProgram, routine: &MirRoutine, op: &MirOp) -> Option<InvocationSummary> {
    Pending::default().invocation(program, routine, op)
}

#[derive(Default)]
pub(in crate::mir6502) struct InvocationEntry {
    pub homes: MirHomeTransfer,
    pub machine: (MirMachineLiveSet, MirMachineLiveSet),
}

/// Only the callee-first walk can opt in, after matching the lowered
/// routine. Resolved analyses always start with the empty policy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct Pending {
    pub arithmetic: bool,
    pub capture: bool,
}

impl Pending {
    pub fn capture(self, program: &MirProgram, routine: &MirRoutine, op: &MirOp) -> Option<CaptureSummary> {
        if !self.capture { return sargs_capture(program, routine, op); }
        let MirOp::SArgsCapture { byte_count, generated: None, .. } = op else { return None };
        if !super::pending_default(program, MirRuntimeHelper::SArgs)
            || !canonical_sargs_capture(routine, op) || !routine.frame.sargs_layout_valid()
        {
            return None;
        }
        super::capture_bytes(routine, *byte_count, super::copy_scratch())
    }

    pub fn invocation(self, program: &MirProgram, routine: &MirRoutine, op: &MirOp) -> Option<InvocationSummary> {
        if self.arithmetic && matches!(op, MirOp::RuntimeHelper { .. }) {
            return pending_helper(program, op);
        }
        if let Some(capture) = self.capture(program, routine, op) {
            return Some(InvocationSummary {
                sys_review: None,
                inputs: capture.inputs,
                writes: capture.definitions.iter().cloned().chain(capture.scratch).collect(),
                definitions: capture.definitions,
                register_definitions: MirRegisterSet::default(),
                buffers: Vec::new(),
            });
        }
        helper_invocation(program, op).or_else(|| super::library_invocation(program, op))
    }
}

/// Entry composition can also use the narrower source-home proof of a CIO call.
pub(in crate::mir6502) fn entry_invocation(
    program: &MirProgram, routine: &MirRoutine, op: &MirOp, origin: Option<u16>,
    handlers: &super::error::HandlerContexts, pending: Pending,
) -> Option<InvocationEntry> {
    let origin = origin.filter(|&o| o >= 0x100);
    if let Some(origin) = origin
        && let Some(entry) = super::library::residence::entry(program, routine, op, origin, handlers)
    {
        return Some(entry);
    }
    let invocation = if let Some(invocation) = pending.invocation(program, routine, op) {
        invocation
    } else {
        let origin = origin?;
        let MirOp::Call { abi, .. } = op else { return None; };
        abi.library.as_ref()?;
        let site = routine.blocks.iter().find_map(|block| {
            block.ops.iter().position(|candidate| std::ptr::eq(candidate, op))
                .map(|op_index| crate::mir6502::analysis::sites::MirSite::Op { block: block.id, op_index })
        })?;
        if let Some(entry) = super::library::residence::native_io_entry_at(program, routine, site, op, origin, None) {
            return Some(entry);
        }
        super::library::library_invocation_at(program, routine, site, op, Some(origin))?
    };
    Some(InvocationEntry {
        homes: invocation.home_transfer(),
        machine: invocation.machine_transfer(),
    })
}

pub(in crate::mir6502) fn helper_invocation(program: &MirProgram, op: &MirOp) -> Option<InvocationSummary> {
    let MirOp::RuntimeHelper { helper, .. } = op else { return None };
    selected_helper(program, *helper)?;
    canonical_helper(op)
}

/// Conditional on resolving to the compiler's standalone implementation.
/// Keep this separate from all queries about bound code.
pub(in crate::mir6502) fn pending_helper(program: &MirProgram, op: &MirOp) -> Option<InvocationSummary> {
    let MirOp::RuntimeHelper { helper, .. } = op else { return None };
    if !super::pending_default(program, *helper) { return None; }
    canonical_helper(op)
}

fn canonical_helper(op: &MirOp) -> Option<InvocationSummary> {
    let MirOp::RuntimeHelper { factor, helper, args, result, additional_results, effects } = op else { return None; };
    if !crate::mir6502::byte_products::factors::valid(*helper, *factor) { return None; }
    if !matches!(helper, MirRuntimeHelper::MulByte | MirRuntimeHelper::MulByteShiftAdd { .. } | MirRuntimeHelper::Mul | MirRuntimeHelper::Lsh | MirRuntimeHelper::Rsh
        | MirRuntimeHelper::Mul32 | MirRuntimeHelper::Lsh32 | MirRuntimeHelper::Rsh32
        | MirRuntimeHelper::Div | MirRuntimeHelper::Mod | MirRuntimeHelper::UDiv | MirRuntimeHelper::UMod
        | MirRuntimeHelper::DivMod | MirRuntimeHelper::UDivMod
        | MirRuntimeHelper::DivU8 | MirRuntimeHelper::ModU8 | MirRuntimeHelper::DivU16U8 | MirRuntimeHelper::ModU16U8
        | MirRuntimeHelper::Div32 | MirRuntimeHelper::Mod32 | MirRuntimeHelper::UDiv32 | MirRuntimeHelper::UMod32) { return None; }
    if *args != signatures::helper_args(helper) || *effects != signatures::helper_effects(helper)
        || *additional_results != signatures::helper_additional_results(*helper)
        || result.as_ref().is_some_and(|h| signatures::primary_result(*helper).as_ref().map(|r| &r.home) != Some(h)) {
        return None;
    }
    let mut definitions = Vec::new();
    let mut register_definitions = MirRegisterSet::default();
    for lane in signatures::result_lanes(*helper) {
        match lane {
            MirParamLane::Reg(MirReg::A) => register_definitions.a = true,
            MirParamLane::Reg(MirReg::X) => register_definitions.x = true,
            MirParamLane::Reg(MirReg::Y) => register_definitions.y = true,
            MirParamLane::ZeroPage(slot) => definitions.push(MirMem::FixedZeroPage(slot)),
        }
    }
    let writes = match signatures::helper_return_effects(helper).memory_writes {
        MirMemoryEffect::None => Vec::new(),
        MirMemoryEffect::Regions(regions) => {
            let mut bytes = Vec::new();
            for region in regions {
                if region.kind != MirMemoryRegionKind::ZeroPage { return None; }
                for offset in region.offset..region.offset.checked_add(region.size)? {
                    bytes.push(MirMem::FixedZeroPage(MirFixedZpSlot(u8::try_from(offset).ok()?)));
                }
            }
            bytes
        },
        _ => return None,
    };
    Some(InvocationSummary { inputs: args.clone(), definitions, register_definitions, writes, buffers: Vec::new(), sys_review: None })
}
