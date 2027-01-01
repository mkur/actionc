use std::collections::{BTreeMap, BTreeSet};

use super::abi::{action_arg_home, action_arg_width_bytes};
use super::analysis::cfg::MirCfg;
use super::analysis::effects::{MirHomeByte, classify_op};
use super::analysis::home_definitions::MirHomeDefinitions;
use super::analysis::sites::MirSite;
use super::diagnostics::MirDiagnostic;
use super::ir::{
    MirAddr, MirAddressConsumer, MirBinaryOp, MirBlockId, MirByteIndexedSource, MirCarryIn,
    MirCondDest, MirDataImage, MirDataRelocationTarget, MirDef, MirEdge, MirFrame, MirGlobal,
    MirGlobalInit, MirMachineBlockId, MirMem, MirOp, MirPhase, MirPointerPair, MirProgram, MirReg,
    MirRoutine, MirRoutineAbi, MirRuntimeHelperTarget, MirStorageBase, MirStorageInit,
    MirStorageSlot, MirTerminator, MirValue, MirWidth, RoutineId,
};
use crate::nir::{LocalId, ParamId, SymbolId};

/// A high-byte ROL consumes the preceding low shift, even when storing
/// that byte and loading the high byte are separate MIR operations.
fn left_shift_carry(before: &[MirOp]) -> bool {
    use super::ir::{MirCarryOut, MirUpdateOp};
    for op in before.iter().rev() {
        match op {
            MirOp::LoadImm { width: MirWidth::Byte, .. }
            | MirOp::Load { src: MirAddr::Direct(_), width: MirWidth::Byte, .. }
            | MirOp::Store { dst: MirAddr::Direct(_), width: MirWidth::Byte, .. } => {}
            MirOp::UpdateMem { op: MirUpdateOp::Asl, width: MirWidth::Byte, .. }
            | MirOp::Binary {
                op: MirBinaryOp::Lsh, width: MirWidth::Byte,
                right: MirValue::ConstU8(1), carry_out: MirCarryOut::Produce, ..
            } => return true,
            _ => return false,
        }
    }
    false
}

pub(super) fn verify_program(
    program: &MirProgram,
    phase: MirPhase,
) -> Result<(), Vec<MirDiagnostic>> {
    verify_program_at_origin(program, phase, 0)
}

pub(super) fn verify_program_at_origin(program: &MirProgram, phase: MirPhase, origin: u16) -> Result<(), Vec<MirDiagnostic>> {
    verify_with_binding_phase(program, phase, true, origin, None)
}

/// Internal core boundary only: structural/storage checks still run here.
/// Call-dependent residence is mandatory again immediately after resolution.
pub(super) fn verify_before_helper_resolution(program: &MirProgram, phase: MirPhase, origin: u16) -> Result<(), Vec<MirDiagnostic>> {
    verify_with_binding_phase(program, phase, false, origin, None)
}

pub(super) fn verify_with_binding_phase(
    program: &MirProgram, phase: MirPhase, bindings_ready: bool, origin: u16,
    homes: Option<&super::parameter_homes::BoundHomes<'_>>,
) -> Result<(), Vec<MirDiagnostic>> {
    let mut verifier = MirVerifier {
        program,
        diagnostics: Vec::new(),
        phase,
        bindings_ready,
        homes,
        origin,
        global_ids: BTreeSet::new(),
        static_ids: BTreeSet::new(),
        routine_ids: BTreeSet::new(),
        local_ids: BTreeSet::new(),
        param_ids: BTreeSet::new(),
        scalar_signatures: BTreeMap::new(),
        declared_zero_page: program.declared_zero_page(),
    };
    verifier.verify_program();
    verifier.diagnostics.extend(super::parameter_homes::fixed_sharing::verify_claims(program));
    if verifier.diagnostics.is_empty() {
        Ok(())
    } else {
        Err(verifier.diagnostics)
    }
}

struct MirVerifier<'a> {
    program: &'a MirProgram,
    diagnostics: Vec<MirDiagnostic>,
    phase: MirPhase,
    bindings_ready: bool,
    homes: Option<&'a super::parameter_homes::BoundHomes<'a>>,
    origin: u16,
    global_ids: BTreeSet<SymbolId>,
    static_ids: BTreeSet<SymbolId>,
    routine_ids: BTreeSet<RoutineId>,
    local_ids: BTreeSet<(RoutineId, LocalId)>,
    param_ids: BTreeSet<(RoutineId, ParamId)>,
    scalar_signatures: BTreeMap<RoutineId, super::ir::MirScalarSignature>,
    declared_zero_page: BTreeSet<u8>,
}

impl MirVerifier<'_> {
    fn physical_homes_required(&self) -> bool {
        matches!(self.phase, MirPhase::PostHome | MirPhase::PreEmission)
    }

    fn abstract_conditions_forbidden(&self) -> bool {
        matches!(self.phase, MirPhase::PreEmission)
    }

    fn physical_home_phase_name(&self) -> &'static str {
        match self.phase {
            MirPhase::PostHome => "post-home",
            MirPhase::PreEmission => "pre-emission",
            MirPhase::PreMaterialization | MirPhase::PostMaterialization => "materialized",
        }
    }

    fn verify_direct_abi_contracts(&mut self, program: &MirProgram) {
        use super::ir::{MirDirectParamAbi, MirDirectResultAbi};
        let routines: BTreeMap<_, _> = program.routines.iter().map(|r| (r.id, r)).collect();
        for r in &program.routines {
            if r.frame.direct_parameter_abi.is_some() && !super::abi::direct_parameter_frame_matches(r) {
                self.diagnostics.push(MirDiagnostic::routine(&r.name, "direct parameter ABI does not match its logical frame"));
            }
            if let Some(scalar) = &r.scalar_signature {
                let params_match = r.frame.direct_parameter_abi.as_ref().is_none_or(|ps|
                    ps.len() == scalar.params.len() && ps.iter().zip(&scalar.params).all(|(p, lanes)|
                        matches!(p, MirDirectParamAbi::Scalar(w) if w.transfers() == lanes)));
                let result_match = r.direct_result_abi.is_none_or(|result| match result {
                    MirDirectResultAbi::Void => scalar.result.is_empty(),
                    MirDirectResultAbi::Scalar(w) => w.transfers() == scalar.result,
                    MirDirectResultAbi::Pointer => false,
                });
                if !params_match || !result_match {
                    self.diagnostics.push(MirDiagnostic::routine(&r.name, "scalar and direct ABI descriptions disagree"));
                }
            }
            for b in &r.blocks {
                for op in &b.ops {
                    let MirOp::Call { target: super::ir::MirCallTarget::Routine(id), args, .. } = op else { continue; };
                    let Some(callee) = routines.get(id) else { continue; };
                    if self.phase == MirPhase::PreMaterialization {
                        if let Some(parameters) = &callee.frame.direct_parameter_abi {
                            let widths: Vec<_> = args.iter().map(|a| a.width).collect();
                            if !super::abi::complete_parameter_prefix(parameters, &widths) {
                                self.diagnostics.push(MirDiagnostic::block(&r.name, &b.label, "call arguments must supply complete logical direct parameter groups"));
                            }
                        }
                    }
                    if let Err(reason) = super::abi::validate_direct_call_result(callee, op) {
                        self.diagnostics.push(MirDiagnostic::block(&r.name, &b.label, reason));
                    }
                }
            }
        }
    }

    fn verify_program(&mut self) {
        let program = self.program;
        self.verify_direct_abi_contracts(program);
        let static_ids = program
            .statics
            .iter()
            .map(|static_data| static_data.id)
            .collect::<BTreeSet<_>>();
        let global_ids = program
            .globals
            .iter()
            .map(|global| global.id)
            .collect::<BTreeSet<_>>();
        self.static_ids = static_ids.clone();
        self.global_ids = global_ids.clone();
        self.routine_ids = program.routines.iter().map(|routine| routine.id).collect();
        self.scalar_signatures = program.routines.iter().filter_map(|r|
            r.scalar_signature.clone().map(|signature| (r.id, signature))).collect();
        self.local_ids = program
            .routines
            .iter()
            .flat_map(|routine| {
                routine
                    .frame
                    .locals
                    .iter()
                    .filter_map(move |slot| match slot.base {
                        MirStorageBase::Local(id) | MirStorageBase::LocalAlias { id, .. } => {
                            Some((routine.id, id))
                        }
                        _ => None,
                    })
            })
            .collect();
        self.param_ids = program
            .routines
            .iter()
            .flat_map(|routine| {
                routine
                    .frame
                    .params
                    .iter()
                    .filter_map(move |slot| match slot.base {
                        MirStorageBase::Param(id) | MirStorageBase::ParamAbiOnly(id) => {
                            Some((routine.id, id))
                        }
                        _ => None,
                    })
            })
            .collect();
        for global in &program.globals {
            if global.name.is_empty() {
                self.diagnostics.push(MirDiagnostic::routine(
                    "globals",
                    "global name must not be empty",
                ));
            }
            if let Some(init) = &global.init {
                self.verify_global_init(global, init);
            }
        }
        for static_data in &program.statics {
            if static_data.name.is_empty() {
                self.diagnostics.push(MirDiagnostic::routine(
                    "statics",
                    "static name must not be empty",
                ));
            }
            if static_data.alignment == 0 {
                self.diagnostics.push(MirDiagnostic::routine(
                    "statics",
                    format!("static `s{}` has zero alignment", static_data.id.0),
                ));
            }
            self.verify_data_image(
                &format!("static `s{}`", static_data.id.0),
                &static_data.image,
            );
        }
        let all_routine_ids = program
            .routines
            .iter()
            .map(|routine| routine.id)
            .collect::<BTreeSet<_>>();
        let mut machine_ids = BTreeSet::new();
        for machine in &program.machine_blocks {
            if !machine_ids.insert(machine.id) {
                self.diagnostics.push(MirDiagnostic::routine(
                    "machine_blocks",
                    format!("duplicate machine block id `m{}`", machine.id.0),
                ));
            }
            if machine.items.is_empty() {
                self.diagnostics.push(MirDiagnostic::routine(
                    "machine_blocks",
                    format!("machine block `m{}` has no payload items", machine.id.0),
                ));
            }
        }
        let mut routine_ids = BTreeSet::new();
        let entry_count = program
            .routines
            .iter()
            .filter(|routine| {
                matches!(
                    routine.abi,
                    MirRoutineAbi::ProgramEntry | MirRoutineAbi::ProgramEntryObservable
                )
            })
            .count();
        if entry_count > 1 {
            self.diagnostics.push(MirDiagnostic::routine(
                "program",
                "MIR contains more than one program-entry routine",
            ));
        }
        if matches!(self.phase, MirPhase::PreEmission) {
            for helper in &program.runtime_helpers {
                if matches!(helper.target, MirRuntimeHelperTarget::Deferred) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "runtime_helpers",
                        "pre-emission MIR cannot contain deferred runtime helper targets",
                    ));
                }
            }
        }
        for helper in &program.runtime_helpers {
            if matches!(helper.helper, super::ir::MirRuntimeHelper::MulByteShiftAdd { shift: 7.. }) {
                self.diagnostics.push(MirDiagnostic::routine("runtime_helpers",
                    "two-set-bit byte factor cannot have more than six trailing zeros"));
            }
            if helper.abi != super::materialize::helper_abi_for(helper.helper)
                || helper.effects != super::materialize::helper_effects(&helper.helper) {
                self.diagnostics.push(MirDiagnostic::routine("runtime_helpers",
                    "runtime helper declaration ABI/effects do not match its private signature"));
            }
            if helper.additional_results != super::materialize::helper_additional_results(helper.helper) {
                self.diagnostics.push(MirDiagnostic::routine("runtime_helpers",
                    "runtime helper additional result homes/widths do not match its signature"));
            }
            if helper.abi != super::materialize::helper_abi_for(helper.helper) {
                self.diagnostics.push(MirDiagnostic::routine("runtime_helpers",
                    "runtime helper argument/result homes do not match its private signature"));
            }
            if helper.effects != super::materialize::helper_effects(&helper.helper) {
                self.diagnostics.push(MirDiagnostic::routine("runtime_helpers",
                    "runtime helper effects do not match its declared contract"));
            }
        }
        for routine in &program.routines {
            if !routine_ids.insert(routine.id) {
                self.diagnostics.push(MirDiagnostic::routine(
                    &routine.name,
                    format!("duplicate routine id `r{}`", routine.id.0),
                ));
            }
            self.verify_routine(
                routine,
                &static_ids,
                &global_ids,
                &all_routine_ids,
                &machine_ids,
            );
        }
        if self.diagnostics.is_empty() {
            self.diagnostics.extend(super::parameter_homes::persistent::verify(program));
        }
        // Structural verification precedes analyses of candidate storage/callees.
        if self.diagnostics.is_empty() {
            use super::analysis::known_callees::MirCalleeEntryStage;
            let stage = if self.phase == MirPhase::PreMaterialization {
                MirCalleeEntryStage::PlannedCapture
            } else { MirCalleeEntryStage::ActualEntry };
            // Before helper resolution the structural and storage checks still
            // run, but deferred bindings cannot supply residence facts yet.
            let check_residence = self.phase != MirPhase::PreMaterialization
                && (self.bindings_ready || !program.runtime_helpers.iter()
                    .any(|d| matches!(d.target, MirRuntimeHelperTarget::Deferred)));
            let needs_calls = check_residence && program.routines.iter().any(|r|
                (r.frame.parameter_homes.is_some() || r.frame.local_homes.is_some()) && r.frame.parameter_handoff.is_none()
                && (!r.frame.block_reviews.is_empty() || r.blocks.iter().flat_map(|b| &b.ops)
                    .any(|op| matches!(op, MirOp::Call { .. } | MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. }))));
            let mut calls = needs_calls.then(|| {
                if self.bindings_ready && let Some(homes) = self.homes {
                    return homes.calls(program, stage, self.origin);
                }
                super::parameter_homes::ResidenceCalls::at_origin(program, stage, self.origin)
            });
            let addresses = super::analysis::storage_ownership::ObjectAddressControl::for_home_placement(program);
            for routine in &program.routines {
                self.diagnostics.extend(super::parameter_homes::verify_storage_with_address_control(program, routine, stage, &addresses));
                if check_residence {
                    self.diagnostics.extend(super::parameter_homes::verify_residence(routine, calls.as_mut(), Some(&addresses)));
                }
            }
        }
    }

    fn verify_global_init(&mut self, global: &MirGlobal, init: &MirGlobalInit) {
        match init {
            MirGlobalInit::Placed { image, descriptor, address } => {
                self.verify_data_image(&format!("placed g{}", global.id.0), image);
                let storage = if *descriptor {
                    matches!(global.backing, super::ir::MirGlobalBacking::Ordinary { .. }) && global.storage_size == 4
                } else {
                    global.backing == super::ir::MirGlobalBacking::Absolute(*address)
                        && usize::from(global.storage_size) == image.bytes.len()
                };
                if !storage || image.bytes.is_empty() || usize::from(*address) + image.bytes.len() > 65536 {
                    self.diagnostics.push(MirDiagnostic::routine("globals", "invalid placed image or descriptor"));
                }
            }
            MirGlobalInit::Bytes {
                image,
                zero_fill,
                section,
                ..
            } => {
                if section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!("global `g{}` init section must not be empty", global.id.0),
                    ));
                }
                self.verify_data_image(&format!("global `g{}`", global.id.0), image);
                if (image.bytes.len() as u16).saturating_add(*zero_fill) < global.storage_size {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` init payload is smaller than storage size",
                            global.id.0
                        ),
                    ));
                }
            }
            MirGlobalInit::Descriptor {
                backing,
                descriptor_size,
                section,
                ..
            } => {
                if !matches!(*descriptor_size, 2 | 4) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` descriptor init has unsupported size {}",
                            global.id.0, descriptor_size
                        ),
                    ));
                }
                if backing.owner != global.id {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` descriptor backing owner does not match global id",
                            global.id.0
                        ),
                    ));
                }
                self.verify_data_image(
                    &format!("global `g{}` descriptor backing", global.id.0),
                    &backing.image,
                );
                if backing.image.bytes.is_empty() && backing.zero_fill == 0 {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!("global `g{}` descriptor backing is empty", global.id.0),
                    ));
                }
                if backing.section.is_empty() || section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` descriptor sections must not be empty",
                            global.id.0
                        ),
                    ));
                }
            }
            MirGlobalInit::ZeroFill { bytes, section, .. } => {
                if *bytes < global.storage_size {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` zero-fill is smaller than storage size",
                            global.id.0
                        ),
                    ));
                }
                if section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` zero-fill section must not be empty",
                            global.id.0
                        ),
                    ));
                }
            }
            MirGlobalInit::ProgramEndWord { section, .. } => {
                if global.storage_size < 2 {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` program-end word init needs at least 2 bytes of storage",
                            global.id.0
                        ),
                    ));
                }
                if section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` program-end word section must not be empty",
                            global.id.0
                        ),
                    ));
                }
            }
            MirGlobalInit::RoutineAddress {
                descriptor_size,
                section,
                ..
            } => {
                if !matches!(*descriptor_size, 2 | 4) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` routine-address init has unsupported size {}",
                            global.id.0, descriptor_size
                        ),
                    ));
                }
                if section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        "globals",
                        format!(
                            "global `g{}` routine-address section must not be empty",
                            global.id.0
                        ),
                    ));
                }
            }
        }
    }

    fn verify_routine(
        &mut self,
        routine: &MirRoutine,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
        machine_ids: &BTreeSet<MirMachineBlockId>,
    ) {
        let shared = super::parameter_homes::spills::shared_frame_bytes(routine);
        self.verify_frame_inits(routine, &shared);
        self.diagnostics.extend(super::parameter_homes::verify_bindings_with_sharing(routine, &shared));
        if !self.declared_zero_page.is_empty() {
            for (home, slot) in routine.frame.resident_bytes() {
                if self.declared_zero_page.contains(&slot.0) && !routine.frame.shared_fixed_parameter_lanes.contains(&(home.clone(), slot)) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        &routine.name,
                        format!(
                            "zero-page home {home:?} overlaps source-owned storage at ${:02X}",
                            slot.0
                        ),
                    ));
                }
            }
        }
        if self.phase != MirPhase::PreMaterialization && routine.frame.parameter_homes.is_some()
            && routine.frame.abi_parameter_bytes().is_some_and(|n| n > crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES)
            && (!matches!(routine.blocks.first().and_then(|b| b.ops.first()), Some(MirOp::SArgsCapture { .. }))
                || routine.blocks.iter().flat_map(|b| &b.ops).filter(|op| matches!(op, MirOp::SArgsCapture { .. })).count() != 1)
        {
            self.diagnostics.push(MirDiagnostic::routine(&routine.name,
                "bound SArgs frame requires one capture at routine entry"));
        }
        if let Some(signature) = &routine.scalar_signature {
            let scalar = |lanes: &[MirWidth]| matches!(lanes,
                [MirWidth::Byte] | [MirWidth::Word] | [MirWidth::Word, MirWidth::Word]);
            if signature.params.iter().any(|p| !scalar(p))
                || (!signature.result.is_empty() && !scalar(&signature.result))
            {
                self.diagnostics.push(MirDiagnostic::routine(&routine.name,
                    "scalar signature requires complete byte, word or LONG lane groups"));
            }
        }
        if routine.inline.requested() && routine.abi == MirRoutineAbi::ExternalInterface {
            self.diagnostics.push(MirDiagnostic::routine(
                &routine.name,
                "external routine cannot request inlining",
            ));
        }
        self.verify_private_home_definitions(routine);
        let mut block_ids = BTreeSet::new();
        for block in &routine.blocks {
            if !block_ids.insert(block.id) {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    &block.label,
                    format!("duplicate block id `b{}`", block.id.0),
                ));
            }
        }

        for id in super::analysis::live_y::invalid_uses(routine) {
            let block = routine.blocks.iter().find(|b| b.id == id).unwrap();
            self.diagnostics.push(MirDiagnostic::block(&routine.name,&block.label,
                "live-Y access requires complete bases and Y initialized on every entry path"));
        }

        let mut predecessor_counts = routine
            .blocks
            .iter()
            .map(|block| (block.id, 0usize))
            .collect::<std::collections::BTreeMap<_, _>>();
        for block in &routine.blocks {
            let edges: [Option<&MirEdge>; 2] = match &block.terminator {
                MirTerminator::Jump(edge) => [Some(edge), None],
                MirTerminator::Branch {
                    then_edge,
                    else_edge,
                    ..
                } => [Some(then_edge), Some(else_edge)],
                MirTerminator::Return | MirTerminator::Exit | MirTerminator::Unreachable => {
                    [None, None]
                }
            };
            for edge in edges.into_iter().flatten() {
                if let Some(count) = predecessor_counts.get_mut(&edge.target) {
                    *count = count.saturating_add(1);
                }
            }
        }

        let mut block_param_defs = BTreeSet::new();
        for block in &routine.blocks {
            let mut param_temps = BTreeSet::new();
            for param in &block.params {
                if !param_temps.insert(param.dest) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        &block.label,
                        format!("duplicate block parameter `v{}`", param.dest.0),
                    ));
                }
                if !block_param_defs.insert(param.dest) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        &block.label,
                        format!(
                            "block parameter temp `v{}` is defined by more than one block",
                            param.dest.0
                        ),
                    ));
                }
                self.verify_def(routine, block.label.as_str(), &MirDef::VTemp(param.dest));
            }
            if !block.params.is_empty()
                && predecessor_counts.get(&block.id).copied().unwrap_or(0) == 0
            {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    &block.label,
                    "block parameters require at least one predecessor contribution",
                ));
            }
            if !matches!(self.phase, MirPhase::PreMaterialization) && !block.params.is_empty() {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    &block.label,
                    "materialized MIR cannot contain block parameters",
                ));
            }
            for (at, op) in block.ops.iter().enumerate() {
                if self.phase != MirPhase::PreMaterialization
                    && let MirOp::Binary {
                        op: MirBinaryOp::Lsh, width: MirWidth::Byte, right,
                        carry_in: Some(MirCarryIn::FromPrevious), ..
                    } = op
                    && (*right != MirValue::ConstU8(1) || !left_shift_carry(&block.ops[..at]))
                {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, &block.label,
                        "byte rotate left requires carry from the preceding one-bit left shift"));
                }
                if let MirOp::RuntimeHelper { helper, factor, .. } = op
                    && !super::byte_products::factors::valid_site(
                        *helper, *factor, &block.ops[..at], self.program, self.bindings_ready, self.phase,
                    )
                {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, &block.label,
                        "invalid multiplication factor, count setup or helper binding"));
                }
                self.verify_op(
                    routine,
                    block.label.as_str(),
                    op,
                    static_ids,
                    global_ids,
                    routine_ids,
                    machine_ids,
                );
            }
            if let Some(index) = block
                .ops
                .iter()
                .position(|op| matches!(op, MirOp::PackedRealCompare { .. }))
            {
                if index + 1 != block.ops.len() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        &block.label,
                        "packed REAL compare must be the final operation in its block",
                    ));
                }
                if !matches!(
                    &block.terminator,
                    MirTerminator::Branch {
                        cond: super::ir::MirCond::FlagTest(
                            super::ir::MirFlagTest::ZClear | super::ir::MirFlagTest::ZSet
                        ),
                        ..
                    }
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        &block.label,
                        "packed REAL compare requires an immediate Z-flag branch",
                    ));
                }
            }
            self.verify_scaled_y_protocol(routine, block);

            match &block.terminator {
                MirTerminator::Jump(edge) => self.verify_edge(
                    routine,
                    block.label.as_str(),
                    &block_ids,
                    edge,
                    static_ids,
                    global_ids,
                    routine_ids,
                    "jump",
                ),
                MirTerminator::Branch {
                    cond,
                    then_edge,
                    else_edge,
                } => {
                    self.verify_cond(
                        routine,
                        block,
                        cond,
                        static_ids,
                        global_ids,
                        routine_ids,
                    );
                    self.verify_edge(
                        routine,
                        block.label.as_str(),
                        &block_ids,
                        then_edge,
                        static_ids,
                        global_ids,
                        routine_ids,
                        "branch then",
                    );
                    self.verify_edge(
                        routine,
                        block.label.as_str(),
                        &block_ids,
                        else_edge,
                        static_ids,
                        global_ids,
                        routine_ids,
                        "branch else",
                    );
                }
                MirTerminator::Return | MirTerminator::Exit | MirTerminator::Unreachable => {}
            }
        }
    }

    fn verify_private_home_definitions(&mut self, routine: &MirRoutine) {
        // Before home assignment, logical temps/block parameters still own
        // definitions. Check concrete homes at both post-home boundaries.
        if !self.physical_homes_required() {
            return;
        }
        let Ok(cfg) = MirCfg::from_routine(routine) else {
            return;
        };
        let missing = if matches!(option_env!("ACTIONC_PRIVATE_READS"), None | Some("private")) {
            let reads = super::analysis::private_reads::undefined_private_reads(routine, &cfg);
            #[cfg(test)]
            assert_eq!(
                reads,
                MirHomeDefinitions::analyze(routine, &cfg).undefined_private_reads(),
                "private reads in {} during {:?}",
                routine.name, self.phase
            );
            reads
        } else {
            MirHomeDefinitions::analyze(routine, &cfg).undefined_private_reads()
        };
        for (site, home) in missing {
            let block = &routine.blocks[cfg.block_index(site.block()).expect("verified CFG site")];
            let point = match site {
                MirSite::Op { op_index, .. } => format!("op {op_index}"),
                MirSite::Terminator { .. } => "terminator".to_string(),
                MirSite::BlockEntry { .. } => {
                    unreachable!("reads occur at operations or terminators")
                }
            };
            let byte = match home {
                MirHomeByte::Spill { id, offset } => format!("spill sp{}+{offset}", id.0),
                MirHomeByte::VirtualZeroPage { slot, offset } => {
                    format!("virtual zero-page zp{}+{offset}", slot.0)
                }
                MirHomeByte::FixedZeroPage(_) => unreachable!("only private homes are checked"),
            };
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                &block.label,
                format!(
                    "b{} {point}: compiler-private {byte} may be read before definition",
                    block.id.0
                ),
            ));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_edge(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        block_ids: &BTreeSet<MirBlockId>,
        edge: &MirEdge,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
        label: &str,
    ) {
        self.require_named_block_target(routine, block, block_ids, edge.target, label);
        let Some(target) = routine
            .blocks
            .iter()
            .find(|candidate| candidate.id == edge.target)
        else {
            return;
        };
        if edge.args.len() != target.params.len() {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                format!(
                    "{label} edge supplies {} argument(s), expected {}",
                    edge.args.len(),
                    target.params.len()
                ),
            ));
        }
        for (index, arg) in edge.args.iter().enumerate() {
            self.verify_value(
                routine,
                block,
                &arg.value,
                static_ids,
                global_ids,
                routine_ids,
            );
            if let Some(param) = target.params.get(index)
                && arg.width != param.width
            {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("{label} edge argument {index} width does not match target parameter"),
                ));
            }
        }
        if !matches!(self.phase, MirPhase::PreMaterialization) && !edge.args.is_empty() {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                "materialized MIR cannot contain edge arguments",
            ));
        }
    }

    fn verify_frame_inits(&mut self, routine: &MirRoutine, shared: &BTreeSet<u8>) {
        for param in &routine.frame.params {
            self.verify_storage_slot(&routine.name, &format!("p{}", param.id.0), param);
            if param.abi_byte_width().is_none() {
                self.diagnostics.push(MirDiagnostic::routine(
                    &routine.name,
                    format!(
                        "parameter storage `p{}` has no byte/word ABI width",
                        param.id.0
                    ),
                ));
            }
        }
        for local in &routine.frame.locals {
            self.verify_storage_slot(&routine.name, &format!("l{}", local.id.0), local);
        }
        let virtual_slots = routine
            .frame
            .virtual_zero_page
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        let mut allocated_slots = BTreeSet::new();
        let mut used_bytes = BTreeSet::new();
        for fixed in &routine.frame.fixed_zero_page {
            used_bytes.insert(fixed.0);
        }
        for allocation in &routine.frame.zero_page_allocations {
            if allocation.size == 0 {
                self.diagnostics.push(MirDiagnostic::routine(
                    &routine.name,
                    format!(
                        "zero-page allocation `zp{}` has zero size",
                        allocation.slot.0
                    ),
                ));
                continue;
            }
            if !virtual_slots.contains(&allocation.slot) {
                self.diagnostics.push(MirDiagnostic::routine(
                    &routine.name,
                    format!(
                        "zero-page allocation `zp{}` does not name a virtual slot",
                        allocation.slot.0
                    ),
                ));
            }
            if !allocated_slots.insert(allocation.slot) {
                self.diagnostics.push(MirDiagnostic::routine(
                    &routine.name,
                    format!(
                        "duplicate zero-page allocation for `zp{}`",
                        allocation.slot.0
                    ),
                ));
            }
            let Some(end) = allocation.start.0.checked_add(allocation.size - 1) else {
                self.diagnostics.push(MirDiagnostic::routine(
                    &routine.name,
                    format!("zero-page allocation `zp{}` wraps", allocation.slot.0),
                ));
                continue;
            };
            for byte in allocation.start.0..=end {
                if self.declared_zero_page.contains(&byte) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        &routine.name,
                        format!(
                            "zero-page allocation `zp{}` overlaps source-declared byte ${byte:02X}",
                            allocation.slot.0
                        ),
                    ));
                }
                if !used_bytes.insert(byte) && !shared.contains(&byte) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        &routine.name,
                        format!(
                            "zero-page allocation `zp{}` overlaps byte ${byte:02X}",
                            allocation.slot.0
                        ),
                    ));
                }
            }
        }
        if matches!(self.phase, MirPhase::PreEmission) {
            for slot in virtual_slots {
                if !allocated_slots.contains(&slot) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        &routine.name,
                        format!("virtual zero-page slot `zp{}` is not allocated", slot.0),
                    ));
                }
            }
        }
        for local in &routine.frame.locals {
            let Some(init) = &local.init else {
                continue;
            };
            self.verify_storage_init(&routine.name, &format!("l{}", local.id.0), init);
        }
    }

    fn verify_storage_slot(&mut self, routine: &str, name: &str, slot: &MirStorageSlot) {
        if matches!(slot.purpose, super::ir::MirStoragePurpose::ArgumentCapture | super::ir::MirStoragePurpose::PatternBinding)
            && (slot.storage != super::ir::MirStorageClass::Scalar
                || !matches!(slot.base, MirStorageBase::Local(_))
                || slot.offset != 0 || slot.init.is_some()
                || slot.abi_byte_width().is_none())
        {
            self.diagnostics.push(MirDiagnostic::routine(routine,
                format!("scalar value storage `{name}` must be ordinary, uninitialized scalar local storage")));
        }
        if slot.purpose == super::ir::MirStoragePurpose::AggregateCapture
            && (slot.storage != super::ir::MirStorageClass::Record
                || !matches!(slot.base, MirStorageBase::Local(_))
                || slot.offset != 0 || slot.init.is_some() || slot.scalar_width.is_some())
        {
            self.diagnostics.push(MirDiagnostic::routine(routine,
                format!("aggregate capture `{name}` must be ordinary, uninitialized aggregate local storage")));
        }
        if slot.storage_size == 0 {
            self.diagnostics.push(MirDiagnostic::routine(
                routine,
                format!("storage `{name}` has zero allocation size"),
            ));
        }
        if let Some(width) = slot.scalar_width {
            let width = match width {
                MirWidth::Byte => 1,
                MirWidth::Word => 2,
            };
            if slot.storage_size < width {
                self.diagnostics.push(MirDiagnostic::routine(
                    routine,
                    format!(
                        "storage `{name}` size {} is smaller than its {width}-byte scalar width",
                        slot.storage_size
                    ),
                ));
            }
        }
        if let Some(init) = &slot.init {
            let initialized_size = storage_init_size(init);
            if initialized_size < slot.storage_size {
                self.diagnostics.push(MirDiagnostic::routine(
                    routine,
                    format!(
                        "storage `{name}` initializer covers {initialized_size} byte(s), expected at least {}",
                        slot.storage_size
                    ),
                ));
            }
        }
    }

    fn verify_storage_init(&mut self, routine: &str, slot: &str, init: &MirStorageInit) {
        match init {
            MirStorageInit::Bytes { image, section, .. } => {
                if section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        routine,
                        format!("storage `{slot}` init section must not be empty"),
                    ));
                }
                self.verify_data_image(&format!("storage `{slot}` in `{routine}`"), image);
            }
            MirStorageInit::ZeroFill { section, .. } => {
                if section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        routine,
                        format!("storage `{slot}` init section must not be empty"),
                    ));
                }
            }
            MirStorageInit::Descriptor {
                backing,
                descriptor_size,
                section,
                ..
            } => {
                if !matches!(*descriptor_size, 2 | 4) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        routine,
                        format!(
                            "storage `{slot}` descriptor init has unsupported size {descriptor_size}"
                        ),
                    ));
                }
                self.verify_data_image(
                    &format!("storage `{slot}` descriptor backing in `{routine}`"),
                    &backing.image,
                );
                if backing.image.bytes.is_empty() && backing.zero_fill == 0 {
                    self.diagnostics.push(MirDiagnostic::routine(
                        routine,
                        format!("storage `{slot}` descriptor backing is empty"),
                    ));
                }
                if backing.section.is_empty() || section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        routine,
                        format!("storage `{slot}` descriptor sections must not be empty"),
                    ));
                }
            }
            MirStorageInit::RoutineAddress {
                routine: _target,
                descriptor_size,
                section,
                ..
            } => {
                if !matches!(*descriptor_size, 2 | 4) {
                    self.diagnostics.push(MirDiagnostic::routine(
                        routine,
                        format!(
                            "storage `{slot}` routine address init has unsupported size {descriptor_size}"
                        ),
                    ));
                }
                if section.is_empty() {
                    self.diagnostics.push(MirDiagnostic::routine(
                        routine,
                        format!("storage `{slot}` routine address init section must not be empty"),
                    ));
                }
            }
        }
    }

    fn verify_data_image(&mut self, owner: &str, image: &MirDataImage) {
        let mut occupied = vec![false; image.bytes.len()];
        for relocation in &image.relocations {
            let width = relocation.kind.width();
            let start = usize::from(relocation.offset);
            let end = start.saturating_add(usize::from(width));
            if end > image.bytes.len() {
                self.diagnostics.push(MirDiagnostic::routine(
                    "data",
                    format!(
                        "{owner} relocation at {} with width {width} exceeds {} initialized bytes",
                        relocation.offset,
                        image.bytes.len()
                    ),
                ));
                continue;
            }
            if occupied[start..end].iter().any(|occupied| *occupied) {
                self.diagnostics.push(MirDiagnostic::routine(
                    "data",
                    format!(
                        "{owner} has overlapping relocation at {}",
                        relocation.offset
                    ),
                ));
            }
            occupied[start..end].fill(true);
            if !(-65535..=65535).contains(&relocation.addend) {
                self.diagnostics.push(MirDiagnostic::routine(
                    "data",
                    format!(
                        "{owner} relocation addend {} is outside the supported 16-bit address range",
                        relocation.addend
                    ),
                ));
            }
            let target_exists = match relocation.target {
                MirDataRelocationTarget::Static(id) => self.static_ids.contains(&id),
                MirDataRelocationTarget::Global(id) => self.global_ids.contains(&id),
                MirDataRelocationTarget::Local { routine, id } => {
                    self.local_ids.contains(&(routine, id))
                }
                MirDataRelocationTarget::Param { routine, id } => {
                    self.param_ids.contains(&(routine, id))
                }
                MirDataRelocationTarget::Routine(id) => self.routine_ids.contains(&id),
                MirDataRelocationTarget::Absolute(address) => {
                    let value = i32::from(address).saturating_add(relocation.addend);
                    if !(0..=i32::from(u16::MAX)).contains(&value) {
                        self.diagnostics.push(MirDiagnostic::routine(
                            "data",
                            format!(
                                "{owner} absolute relocation result is outside the 16-bit address range"
                            ),
                        ));
                    }
                    true
                }
            };
            if !target_exists {
                self.diagnostics.push(MirDiagnostic::routine(
                    "data",
                    format!("{owner} relocation references an unknown target"),
                ));
            }
        }
    }

    fn verify_cond(
        &mut self,
        routine: &MirRoutine,
        body: &super::ir::MirBlock,
        cond: &super::ir::MirCond,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
    ) {
        let block = body.label.as_str();
        match cond {
            super::ir::MirCond::Deferred => {
                if self.abstract_conditions_forbidden() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!(
                            "{} MIR cannot contain deferred branch conditions",
                            self.physical_home_phase_name()
                        ),
                    ));
                }
            }
            super::ir::MirCond::BoolValue(value) => {
                if matches!(self.phase, MirPhase::PostHome)
                    && let MirValue::Def(def @ (MirDef::VTemp(_) | MirDef::VTempByte { .. })) =
                        value
                {
                    self.verify_condition_temp_use(routine, block, def);
                } else {
                    self.verify_value(routine, block, value, static_ids, global_ids, routine_ids);
                }
                if self.abstract_conditions_forbidden() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!(
                            "{} MIR cannot contain abstract bool branch conditions",
                            self.physical_home_phase_name()
                        ),
                    ));
                }
            }
            super::ir::MirCond::FlagTest(_) | super::ir::MirCond::AnyFlagTest(_) => {}
            super::ir::MirCond::FusedCompare { producer, flag_test } => {
                if let Err(reason) = check_fused_compare(body, *producer, flag_test) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("fused compare b{}:{} {reason}", producer.block.0, producer.op_index),
                    ));
                }
            }
        }
    }

    fn verify_op(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        op: &MirOp,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
        machine_ids: &BTreeSet<MirMachineBlockId>,
    ) {
        if routine.frame.local_homes.is_some() {
            let memory = super::analysis::effects::classify_op(op).memory;
            for range in memory.direct_reads.iter().chain(&memory.direct_writes) {
                if let MirMem::Local { id, offset } = range.base
                    && local_slot(&routine.frame, id).is_none_or(|slot| {
                        offset.checked_add(range.bytes).is_none_or(|end| end > slot.logical_size(slot.storage_size))
                    })
                {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "bound local memory access exceeds its declared width"));
                }
            }
        }
        if !matches!(self.phase, MirPhase::PreMaterialization) && routine.frame.parameter_homes.is_some() {
            let memory = super::analysis::effects::classify_op(op).memory;
            for range in memory.direct_reads.iter().chain(&memory.direct_writes) {
                if let MirMem::Param { id, offset } = range.base
                    && (0..range.bytes).any(|lane| offset.checked_add(lane).is_none_or(|byte|
                        !routine.frame.parameter_byte_has_memory(id, byte)))
                {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "parameter memory access spans a register/absent lane"));
                }
            }
        }
        match op {
            MirOp::LoadImm { dst, width, .. } => {
                self.verify_pre_emission_width(routine, block, *width);
                self.verify_def(routine, block, dst);
            }
            MirOp::Load { dst, src, width } => {
                self.verify_pre_emission_width(routine, block, *width);
                self.verify_def(routine, block, dst);
                if let MirDef::Reg(reg @ (MirReg::X | MirReg::Y)) = dst {
                    let legal = match src {
                        MirAddr::AbsoluteIndexedX { .. } => *reg == MirReg::Y && *width == MirWidth::Byte,
                        MirAddr::AbsoluteIndexedY { .. } => *reg == MirReg::X && *width == MirWidth::Byte,
                        _ => true,
                    };
                    if !legal {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "indexed register load requires LDX absolute,Y or LDY absolute,X",
                        ));
                    }
                }
                self.verify_addr(routine, block, src, static_ids, global_ids, routine_ids);
            }
            MirOp::Store { dst, src, width } => {
                self.verify_pre_emission_width(routine, block, *width);
                self.verify_addr(routine, block, dst, static_ids, global_ids, routine_ids);
                self.verify_value(routine, block, src, static_ids, global_ids, routine_ids);
            }
            MirOp::CopyBytes {
                destination,
                source,
                size,
                ..
            } => {
                self.verify_addr(
                    routine,
                    block,
                    destination,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
                self.verify_addr(routine, block, source, static_ids, global_ids, routine_ids);
                if *size == 0 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "aggregate copy extent must be nonzero",
                    ));
                } else {
                    for (role, addr) in [("source", source), ("destination", destination)] {
                        if !aggregate_copy_extent_fits(addr, *size) {
                            self.diagnostics.push(MirDiagnostic::block(
                                &routine.name,
                                block,
                                format!(
                                    "aggregate copy {role} offset plus extent exceeds 16-bit address space"
                                ),
                            ));
                        }
                    }
                }
                if !matches!(self.phase, MirPhase::PreMaterialization) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "aggregate copy must be selected before materialized MIR",
                    ));
                }
            }
            MirOp::PackedRealCopy {
                source,
                destination,
                source_offset,
                destination_offset,
                ..
            } => {
                self.verify_addr(routine, block, source, static_ids, global_ids, routine_ids);
                self.verify_addr(
                    routine,
                    block,
                    destination,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
                if matches!(self.phase, MirPhase::PreEmission) {
                    for (role, addr, offset) in [
                        ("source", source, *source_offset),
                        ("destination", destination, *destination_offset),
                    ] {
                        if !matches!(
                            addr,
                            MirAddr::Direct(_)
                                | MirAddr::IndirectIndexedY { .. }
                                | MirAddr::FixedIndirectIndexedY { .. }
                        ) {
                            self.diagnostics.push(MirDiagnostic::block(
                                &routine.name,
                                block,
                                format!("packed REAL copy {role} is not emit-ready"),
                            ));
                        }
                        if matches!(
                            addr,
                            MirAddr::IndirectIndexedY { .. }
                                | MirAddr::FixedIndirectIndexedY { .. }
                        ) && offset.saturating_add(5) > u16::from(u8::MAX)
                        {
                            self.diagnostics.push(MirDiagnostic::block(
                                &routine.name,
                                block,
                                format!(
                                    "packed REAL copy {role} offset must leave room for six bytes"
                                ),
                            ));
                        }
                    }
                }
            }
            MirOp::UpdateMem { op, mem, width } => {
                if matches!(op, super::ir::MirUpdateOp::Asl | super::ir::MirUpdateOp::Lsr | super::ir::MirUpdateOp::Ror)
                    && !matches!(
                        self.phase,
                        MirPhase::PostHome | MirPhase::PostMaterialization | MirPhase::PreEmission
                    )
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "memory shift/rotate is a post-home BYTE operation",
                    ));
                }
                if !matches!(
                    (op, width),
                    (super::ir::MirUpdateOp::Inc, super::ir::MirWidth::Word)
                        | (super::ir::MirUpdateOp::Dec, super::ir::MirWidth::Word)
                ) {
                    self.verify_pre_emission_width(routine, block, *width);
                }
                self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids);
                if !matches!(width, super::ir::MirWidth::Byte | super::ir::MirWidth::Word) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "memory update must be byte or word width",
                    ));
                }
                if matches!(width, super::ir::MirWidth::Word)
                    && !matches!(
                        op,
                        super::ir::MirUpdateOp::Inc | super::ir::MirUpdateOp::Dec
                    )
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "word memory update only supports increment or decrement",
                    ));
                }
            }
            MirOp::UpdateReg { op, reg } => {
                if !matches!(op, super::ir::MirUpdateOp::Inc | super::ir::MirUpdateOp::Dec) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "register update only supports increment or decrement",
                    ));
                }
                if !matches!(reg, MirReg::X | MirReg::Y) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "register update requires X or Y",
                    ));
                }
            }
            MirOp::UpdateIndexedMem { op, base } => {
                if !matches!(op, super::ir::MirUpdateOp::Inc | super::ir::MirUpdateOp::Dec) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indexed update only supports increment or decrement",
                    ));
                }
                self.verify_mem(routine, block, &routine.frame, base, static_ids, global_ids);
                if matches!(base, MirMem::ZeroPage(_) | MirMem::FixedZeroPage(_)) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indexed memory update requires an absolute-addressable base",
                    ));
                }
            }
            MirOp::AddByteToWordMem { mem, value, .. } | MirOp::SubByteFromWordMem { mem, value } => {
                self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids);
                if let super::ir::MirValue::PointerCell(value_mem) = value {
                    self.verify_mem(
                        routine,
                        block,
                        &routine.frame,
                        value_mem,
                        static_ids,
                        global_ids,
                    );
                } else {
                    self.verify_value(routine, block, value, static_ids, global_ids, routine_ids);
                }
            }
            MirOp::OffsetPointerByIndirectByte {
                op,
                dst,
                source,
                offset,
            } => {
                self.verify_mem(routine, block, &routine.frame, dst, static_ids, global_ids);
                self.verify_address_consumer(routine, block, source);
                self.verify_scaled_y_offset(routine, block, source, *offset);
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    source,
                    "pointer indirect-byte offset source",
                );
                if !matches!(
                    op,
                    super::ir::MirBinaryOp::Add | super::ir::MirBinaryOp::Sub
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pointer indirect-byte offset only supports add and subtract",
                    ));
                }
                match (dst, source.pointer_pair()) {
                    (
                        super::ir::MirMem::FixedZeroPage(dst),
                        super::ir::MirPointerPair::Fixed { lo },
                    ) if u16::from(dst.0) < u16::from(lo.0) + 2
                        && u16::from(lo.0) < u16::from(dst.0) + 2 =>
                    {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "pointer indirect-byte offset destination overlaps its source pointer",
                        ));
                    }
                    (
                        super::ir::MirMem::FixedZeroPage(_),
                        super::ir::MirPointerPair::Fixed { .. },
                    ) => {}
                    _ => {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "pointer indirect-byte offset requires fixed zero-page homes",
                        ));
                    }
                }
            }
            MirOp::OffsetPointerByIndirectBytePlusOne { dst, source, offset } => {
                self.verify_op(routine, block, &MirOp::OffsetPointerByIndirectByte {
                    op: MirBinaryOp::Add, dst: dst.clone(), source: *source, offset: *offset,
                }, static_ids, global_ids, routine_ids, machine_ids);
                if !self.physical_homes_required() || !matches!(dst, MirMem::FixedZeroPage(lo)
                    if super::analysis::pointer_byte_plus_one::valid_pairs(*lo,*source,*offset)) {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "pointer byte plus one requires post-home disjoint non-wrapping fixed pairs and a byte Y offset"));
                }
            }
            MirOp::CopyIndirectWord {
                source,
                destination,
                source_offset,
                destination_offset,
            } => {
                self.verify_address_consumer(routine, block, source);
                self.verify_address_consumer(routine, block, destination);
                self.verify_scaled_y_offset(routine, block, source, *source_offset);
                if source.uses_paged_y() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word-copy source cannot use a paged-Y address consumer",
                    ));
                }
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    destination,
                    "indirect word-copy destination",
                );
                if *source_offset > u16::from(u8::MAX - 1)
                    || *destination_offset > u16::from(u8::MAX - 1)
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word-copy offsets must leave room for the high byte",
                    ));
                }
            }
            MirOp::CopyDirectWordToIndirect {
                source,
                destination,
                destination_offset,
            } => {
                self.verify_mem(
                    routine,
                    block,
                    &routine.frame,
                    source,
                    static_ids,
                    global_ids,
                );
                self.verify_address_consumer(routine, block, destination);
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    destination,
                    "direct-to-indirect word-copy destination",
                );
                if !matches!(
                    source,
                    MirMem::Global { .. }
                        | MirMem::Local { .. }
                        | MirMem::Param { .. }
                        | MirMem::Spill { .. }
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct-to-indirect word-copy requires ordinary direct source storage",
                    ));
                }
                if !matches!(
                    destination.pointer_pair(),
                    super::ir::MirPointerPair::Fixed { .. }
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct-to-indirect word-copy requires a fixed zero-page destination pair",
                    ));
                }
                if *destination_offset > u16::from(u8::MAX - 1) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct-to-indirect word-copy offset must leave room for the high byte",
                    ));
                }
            }
            MirOp::CopyIndirectBytesToFixedZp {
                source,
                source_offset,
                destinations,
            } => {
                self.verify_address_consumer(routine, block, source);
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    source,
                    "indirect-to-fixed-ZP byte-copy source",
                );
                if !matches!(
                    source.pointer_pair(),
                    super::ir::MirPointerPair::Fixed { .. }
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect-to-fixed-ZP byte-copy requires a fixed zero-page source pair",
                    ));
                }
                if !(2..=8).contains(&destinations.len()) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect-to-fixed-ZP byte-copy requires two through eight destinations",
                    ));
                }
                if destinations
                    .windows(2)
                    .any(|pair| pair[1].0 != pair[0].0.wrapping_add(1))
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect-to-fixed-ZP byte-copy destinations must be consecutive",
                    ));
                }
                let span = destinations.len().saturating_sub(1) as u16;
                if source_offset.saturating_add(span) > u16::from(u8::MAX) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect-to-fixed-ZP byte-copy source range must fit in Y",
                    ));
                }
            }
            MirOp::AbsoluteWordSubToIndirect {
                source,
                rhs,
                destination,
                destination_offset,
            } => {
                self.verify_mem(
                    routine,
                    block,
                    &routine.frame,
                    source,
                    static_ids,
                    global_ids,
                );
                self.verify_mem(routine, block, &routine.frame, rhs, static_ids, global_ids);
                self.verify_address_consumer(routine, block, destination);
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    destination,
                    "absolute word subtraction destination",
                );
                if matches!(source, MirMem::Absolute(u16::MAX)) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "absolute word subtraction source must leave room for the high byte",
                    ));
                }
                if !matches!(
                    rhs,
                    MirMem::Local { .. } | MirMem::Param { .. } | MirMem::Spill { .. }
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "absolute word subtraction requires ordinary local RHS storage",
                    ));
                }
                if !matches!(
                    destination.pointer_pair(),
                    super::ir::MirPointerPair::Fixed { .. }
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "absolute word subtraction requires a fixed zero-page destination pair",
                    ));
                }
                if *destination_offset > u16::from(u8::MAX - 1) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "absolute word subtraction offset must leave room for the high byte",
                    ));
                }
            }
            MirOp::Move { dst, src, width } => {
                self.verify_pre_emission_width(routine, block, *width);
                self.verify_def(routine, block, dst);
                self.verify_value(routine, block, src, static_ids, global_ids, routine_ids);
            }
            MirOp::ComputeAddress { dst, base, index, .. } => {
                fn captured(value: &MirValue) -> bool {
                    match value {
                        MirValue::PointerCell(_) | MirValue::Def(MirDef::Reg(_)) => false,
                        MirValue::Word { lo, hi } => captured(lo) && captured(hi),
                        _ => true,
                    }
                }
                if self.phase != MirPhase::PreMaterialization || !matches!(dst, MirDef::VTemp(_)) {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name,block,
                        "computed address requires a complete virtual word before emission"));
                }
                if !captured(base) || index.as_ref().is_some_and(|value| !captured(value)) {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "computed address inputs must be captured values, not mutable pointer cells or registers"));
                }
                self.verify_def(routine,block,dst);
                self.verify_value(routine,block,base,static_ids,global_ids,routine_ids);
                if let Some(index)=index {self.verify_value(routine,block,index,static_ids,global_ids,routine_ids);}
            }
            MirOp::LeaAddr { dst, target, width } => {
                self.verify_def(routine, block, dst);
                self.verify_mem(
                    routine,
                    block,
                    &routine.frame,
                    target,
                    static_ids,
                    global_ids,
                );
                if !matches!(width, super::ir::MirWidth::Word) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "address materialization must produce word width",
                    ));
                }
            }
            MirOp::AdvanceAddress {
                consumer,
                index,
                scale,
            } => {
                self.verify_address_consumer(routine, block, consumer);
                self.reject_scaled_y_consumer(routine, block, consumer, "address advance");
                // Like indexed materialization, address advance consumes
                // stored index bytes itself, including a word-valued index.
                self.verify_value_allow_pointer_cell(
                    routine, block, index, static_ids, global_ids, routine_ids);
                if *scale == 0 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "address advance scale must be nonzero",
                    ));
                }
            }
            MirOp::Extend { dst, src, .. } | MirOp::Truncate { dst, src, .. } => {
                self.verify_def(routine, block, dst);
                self.verify_value(routine, block, src, static_ids, global_ids, routine_ids);
            }
            MirOp::Unary { dst, src, width, .. } => {
                self.verify_pre_emission_width(routine, block, *width);
                self.verify_def(routine, block, dst);
                self.verify_value(routine, block, src, static_ids, global_ids, routine_ids);
            }
            MirOp::Binary {
                op,
                dst,
                left,
                right,
                carry_in,
                width,
                ..
            } => {
                self.verify_pre_emission_width(routine, block, *width);
                if matches!(op, MirBinaryOp::Div | MirBinaryOp::Mod) && *width != MirWidth::Word {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "signed integer division/remainder requires word width"));
                }
                self.verify_def(routine, block, dst);
                self.verify_value(routine, block, left, static_ids, global_ids, routine_ids);
                self.verify_rhs_value(routine, block, right, static_ids, global_ids, routine_ids);
                if matches!(
                    self.phase,
                    MirPhase::PostHome | MirPhase::PostMaterialization | MirPhase::PreEmission
                ) && matches!(op, MirBinaryOp::Add | MirBinaryOp::Sub)
                    && matches!(width, super::ir::MirWidth::Byte)
                    && carry_in.is_none()
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pre-emission add/sub cannot have unspecified carry_in",
                    ));
                }
                if matches!(
                    self.phase,
                    MirPhase::PostHome | MirPhase::PostMaterialization | MirPhase::PreEmission
                ) && matches!(op, MirBinaryOp::Lsh | MirBinaryOp::Rsh)
                    && matches!(width, super::ir::MirWidth::Byte)
                    && matches!(carry_in, Some(MirCarryIn::Clear | MirCarryIn::Set))
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pre-emission byte shifts may only use carry_in=FromPrevious",
                    ));
                }
            }
            MirOp::BinaryDirectIndexedByte {
                op,
                source,
                carry_in,
                carry_out,
            } => {
                match source {
                    MirByteIndexedSource::Absolute { base, index } => {
                        self.verify_mem(
                            routine,
                            block,
                            &routine.frame,
                            base,
                            static_ids,
                            global_ids,
                        );
                        if !matches!(index, MirReg::X | MirReg::Y) {
                            self.diagnostics.push(MirDiagnostic::block(
                                &routine.name,
                                block,
                                "direct indexed byte binary requires X or Y",
                            ));
                        }
                    }
                    MirByteIndexedSource::FixedIndirectY { zp } => self.verify_addr(
                        routine,
                        block,
                        &MirAddr::FixedIndirectIndexedY { zp: *zp },
                        static_ids,
                        global_ids,
                        routine_ids,
                    ),
                }
                let valid = match source {
                    MirByteIndexedSource::Absolute { index, .. } => {
                        *carry_out == super::ir::MirCarryOut::Ignore
                            && matches!((op, index, carry_in),
                                (MirBinaryOp::Add, _, Some(MirCarryIn::Clear))
                                | (MirBinaryOp::And | MirBinaryOp::Or, MirReg::X, None))
                    }
                    MirByteIndexedSource::FixedIndirectY { zp } => {
                        zp.0 < 255 && match (op, carry_in) {
                            (MirBinaryOp::Add, Some(MirCarryIn::Clear))
                            | (MirBinaryOp::Sub, Some(MirCarryIn::Set)) => true,
                            (MirBinaryOp::Or | MirBinaryOp::Xor, None) =>
                                *carry_out == super::ir::MirCarryOut::Ignore,
                            _ => false,
                        }
                    }
                };
                if !valid {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct indexed byte binary requires add, clear carry input, and ignored carry output, or carry-free AND/OR with X and ignored carry output; fixed indirect permits initialized add/sub carry chains or carry-free OR/XOR with a non-wrapping pair",
                    ));
                }
                if !matches!(
                    self.phase,
                    MirPhase::PostHome | MirPhase::PostMaterialization | MirPhase::PreEmission
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct indexed byte binary is only valid after home assignment",
                    ));
                }
            }
            MirOp::Compare {
                dst,
                left,
                right,
                width,
                ..
            } => {
                self.verify_pre_emission_width(routine, block, *width);
                self.verify_cond_dest(routine, block, dst);
                self.verify_value(routine, block, left, static_ids, global_ids, routine_ids);
                self.verify_rhs_value(routine, block, right, static_ids, global_ids, routine_ids);
            }
            MirOp::CompareDirectIndexedBytes {
                dst,
                op,
                left,
                right,
                index,
                signed,
            } => {
                self.verify_cond_dest(routine, block, dst);
                self.verify_mem(routine, block, &routine.frame, left, static_ids, global_ids);
                self.verify_mem(
                    routine,
                    block,
                    &routine.frame,
                    right,
                    static_ids,
                    global_ids,
                );
                if !matches!(index, MirReg::X | MirReg::Y) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct indexed byte compare requires X or Y",
                    ));
                }
                if *signed {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct indexed byte compare only supports unsigned comparisons",
                    ));
                }
                if matches!(
                    op,
                    super::ir::MirCompareOp::Le | super::ir::MirCompareOp::Gt
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "direct indexed byte compare requires a single-test comparison operator",
                    ));
                }
                if matches!(self.phase, MirPhase::PreEmission)
                    && matches!(dst, MirCondDest::Temp(_))
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pre-emission direct indexed byte compare must target flags",
                    ));
                }
            }
            MirOp::CompareIndirectBytes {
                dst,
                op,
                left,
                right,
                offset,
                signed,
            } => {
                self.verify_cond_dest(routine, block, dst);
                self.verify_address_consumer(routine, block, left);
                self.verify_address_consumer(routine, block, right);
                if left.uses_live_y() || right.uses_live_y() {
                    if !left.uses_live_y() || !right.uses_live_y() || *offset!=0 || !matches!(dst,MirCondDest::Flags) {
                        self.diagnostics.push(MirDiagnostic::block(&routine.name,block,
                            "live-Y compare requires two live consumers, offset zero and flags destination"));
                    }
                } else {
                    self.reject_scaled_y_consumer(routine,block,left,"left indirect compare operand");
                    self.reject_scaled_y_consumer(routine,block,right,"right indirect compare operand");
                }
                if left.pointer_pair() == right.pointer_pair() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect byte compare requires distinct pointer pairs",
                    ));
                }
                if *offset > u16::from(u8::MAX) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect byte compare offset must fit in Y",
                    ));
                }
                if *signed {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect byte compare only supports unsigned comparisons",
                    ));
                }
                if matches!(
                    op,
                    super::ir::MirCompareOp::Le | super::ir::MirCompareOp::Gt
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect byte compare requires a single-test comparison operator",
                    ));
                }
                if matches!(self.phase, MirPhase::PreEmission)
                    && matches!(dst, MirCondDest::Temp(_))
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pre-emission indirect byte compare must target flags",
                    ));
                }
            }
            MirOp::CompareIndirectWords {
                dst,
                op,
                left,
                right,
                offset,
                signed,
            } => {
                self.verify_cond_dest(routine, block, dst);
                self.verify_address_consumer(routine, block, left);
                self.verify_address_consumer(routine, block, right);
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    left,
                    "left indirect word compare operand",
                );
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    right,
                    "right indirect word compare operand",
                );
                if left.pointer_pair() == right.pointer_pair() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word compare requires distinct pointer pairs",
                    ));
                }
                if *offset > u16::from(u8::MAX) - 1 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word compare offset plus high byte must fit in Y",
                    ));
                }
                if *signed {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word compare only supports unsigned comparisons",
                    ));
                }
                if !matches!(
                    op,
                    super::ir::MirCompareOp::Lt | super::ir::MirCompareOp::Ge
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word compare requires a single-test comparison operator",
                    ));
                }
                if matches!(self.phase, MirPhase::PreEmission)
                    && matches!(dst, MirCondDest::Temp(_))
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pre-emission indirect word compare must target flags",
                    ));
                }
            }
            MirOp::Call {
                additional_results,
                target,
                abi,
                args,
                result,
                effects,
            } => {
                if self.phase == MirPhase::PreMaterialization
                    && let super::ir::MirCallTarget::Routine(id) = target
                    && let Some(signature) = self.scalar_signatures.get(id)
                {
                    let widths: Vec<_> = signature.params.iter().flatten().copied().collect();
                    let complete_prefix = args.is_empty() || signature.params.iter()
                        .scan(0, |n, p| { *n += p.len(); Some(*n) }).any(|n| n == args.len());
                    if !complete_prefix || args.iter().map(|a| a.width)
                        .ne(widths.iter().take(args.len()).copied())
                    {
                        self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                            "call arguments must supply complete logical scalar parameter lanes"));
                    }
                    let expected: Vec<_> = signature.result.iter().enumerate().skip(1)
                        .map(|(i, &width)| super::ir::MirHelperResult {
                            home: super::ir::MirResultHome::ReturnSlot { offset: i as u16 * 2 }, width,
                        }).collect();
                    if abi.additional_results != expected
                        || result.as_ref().is_some_and(|r| signature.result.first() != Some(&r.width))
                    {
                        self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                            "call result ABI must describe every scalar result lane of its target"));
                    }
                }
                match target {
                    super::ir::MirCallTarget::Routine(id) if !routine_ids.contains(id) => {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!("call target `r{}` does not exist", id.0),
                        ));
                    }
                    super::ir::MirCallTarget::Indirect { target, width } => {
                        if !matches!(width, super::ir::MirWidth::Word) {
                            self.diagnostics.push(MirDiagnostic::block(
                                &routine.name,
                                block,
                                "indirect call target must be word-width",
                            ));
                        }
                        self.verify_indirect_call_target(
                            routine,
                            block,
                            target,
                            static_ids,
                            global_ids,
                            routine_ids,
                        );
                    }
                    _ => {}
                }
                if let super::ir::MirCallTarget::AtariFpp(service) = target {
                    let expected_effects = service.effects();
                    if !args.is_empty()
                        || result.is_some()
                        || !additional_results.is_empty()
                        || !abi.params.is_empty()
                        || abi.result.is_some()
                        || !abi.additional_results.is_empty()
                    {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "Atari FPP service calls must use the implicit FR0/FR1 ABI",
                        ));
                    }
                    if abi.clobbers != expected_effects.clobbers
                        || abi.preserves != expected_effects.preserves
                        || effects != &expected_effects
                    {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "Atari FPP service call effects must match the audited register and workspace contract",
                        ));
                    }
                }
                if args.len() != abi.params.len() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "call ABI parameter count does not match argument bindings",
                    ));
                }
                let mut arg_offset = 0u16;
                for (index, arg) in args.iter().enumerate() {
                    if abi.params.get(index) != Some(&arg.home) {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!("call argument {index} home does not match ABI"),
                        ));
                    }
                    let expected_home = action_arg_home(arg_offset, arg.width);
                    if arg.home != expected_home {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "call argument {index} does not use the canonical Action ABI home at byte offset {arg_offset}"
                            ),
                        ));
                    }
                    arg_offset = arg_offset.saturating_add(action_arg_width_bytes(arg.width));
                    if arg_offset > 96 {
                        self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                            "call argument extent exceeds the Action ZP ABI area"));
                    }
                    self.verify_value(
                        routine,
                        block,
                        &arg.value,
                        static_ids,
                        global_ids,
                        routine_ids,
                    );
                    self.verify_pre_emission_width(routine, block, arg.width);
                }
                match (result, &abi.result) {
                    (Some(result), Some(home)) if &result.home == home => {
                        self.verify_def(routine, block, &result.dst);
                        self.verify_pre_emission_width(routine, block, result.width);
                    }
                    (None, _) => {}
                    _ => {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "call result home does not match ABI",
                        ));
                    }
                }
                // The only additional public scalar lane is the high word of
                // a LONG result. Validate its ABI independently of live uses.
                let wide_abi = abi.additional_results.as_slice() == [super::ir::MirHelperResult {
                    home: super::ir::MirResultHome::ReturnSlot { offset: 2 },
                    width: super::ir::MirWidth::Word,
                }];
                if !abi.additional_results.is_empty()
                    && (!wide_abi
                        || abi.result != Some(super::ir::MirResultHome::ReturnSlot { offset: 0 })
                        || result.as_ref().is_some_and(|r| r.width != super::ir::MirWidth::Word
                            || !matches!(r.dst, MirDef::VTemp(_))))
                {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "additional call result ABI requires non-overlapping LONG word lanes at return offsets 0 and 2"));
                }
                let mut destinations = Vec::new();
                if let Some(result) = result { destinations.push(&result.dst); }
                let mut homes = Vec::new();
                for lane in additional_results {
                    self.verify_def(routine, block, &lane.dst);
                    self.verify_pre_emission_width(routine, block, lane.width);
                    if !abi.additional_results.iter().any(|declared|
                        declared.home == lane.home && declared.width == lane.width)
                    {
                        self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                            "additional call result does not match a declared ABI lane"));
                    }
                    if destinations.contains(&&lane.dst) || homes.contains(&&lane.home) {
                        self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                            "call result lanes must have unique destinations and ABI homes"));
                    }
                    if !matches!(lane.dst, super::ir::MirDef::VTemp(_)) {
                        self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                            "additional call result must define a complete logical temp"));
                    }
                    destinations.push(&lane.dst);
                    homes.push(&lane.home);
                }
                if !matches!(self.phase, MirPhase::PreMaterialization)
                    && !additional_results.is_empty()
                {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "materialized calls must have placed all additional result captures"));
                }
            }
            MirOp::MaterializeAddress { consumer, value } => {
                self.verify_address_consumer(routine, block, consumer);
                self.reject_scaled_y_consumer(routine, block, consumer, "materialize address");
                // This operation consumes the logical pointer-cell bytes and
                // writes them to the selected address pair. The indexed form
                // already admits the same input representation.
                self.verify_value_allow_pointer_cell(
                    routine,
                    block,
                    value,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
            }
            MirOp::MaterializeIndexedAddress {
                consumer,
                base,
                index,
                scale,
            } => {
                self.verify_address_consumer(routine, block, consumer);
                if !matches!(*scale, 1 | 2 | 3) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indexed address materialization requires scale one, two or three",
                    ));
                }
                if *scale == 3
                    && (!matches!(consumer, MirAddressConsumer::IndirectIndexedY(_))
                        || !super::ir::byte_triple_address_inputs(base, index))
                {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "scale-three address requires an immediate base, a byte index and a complete pointer consumer",
                    ));
                }
                if consumer.uses_live_y() {
                    self.reject_scaled_y_consumer(routine,block,consumer,"indexed address construction");
                }
                if consumer.uses_paged_y() && *scale != 1 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "paged-Y address materialization requires scale one",
                    ));
                }
                if consumer.uses_scaled_y() && *scale != 2 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "scaled-Y address materialization requires scale two",
                    ));
                }
                self.verify_value_allow_pointer_cell(
                    routine,
                    block,
                    base,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
                self.verify_value_allow_pointer_cell(
                    routine,
                    block,
                    index,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
            }
            MirOp::LoadIndirect {
                consumer,
                dst,
                offset,
            } => {
                self.verify_address_consumer(routine, block, consumer);
                self.verify_scaled_y_offset(routine, block, consumer, *offset);
                self.verify_def(routine, block, dst);
            }
            MirOp::StoreIndirect {
                consumer,
                src,
                offset,
            } => {
                self.verify_address_consumer(routine, block, consumer);
                self.verify_scaled_y_offset(routine, block, consumer, *offset);
                if consumer.uses_live_y() {
                    self.reject_scaled_y_consumer(routine,block,consumer,"indirect store");
                }
                self.verify_value(routine, block, src, static_ids, global_ids, routine_ids);
            }
            MirOp::IndirectByteCompound {
                op, target, source, ..
            } => {
                self.verify_address_consumer(routine, block, target);
                self.verify_address_consumer(routine, block, source);
                self.reject_scaled_y_consumer(routine, block, target, "indirect compound target");
                self.reject_scaled_y_consumer(routine, block, source, "indirect compound source");
                if !matches!(
                    op,
                    super::ir::MirBinaryOp::Add | super::ir::MirBinaryOp::Sub
                ) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect byte compound only supports add and subtract",
                    ));
                }
            }
            MirOp::IndirectWordCompound {
                op,
                target,
                source,
                offset,
            } => {
                self.verify_address_consumer(routine, block, target);
                self.verify_address_consumer(routine, block, source);
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    target,
                    "indirect word compound target",
                );
                self.reject_scaled_y_consumer(
                    routine,
                    block,
                    source,
                    "indirect word compound source",
                );
                if *op != super::ir::MirBinaryOp::Add {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word compound currently supports addition only",
                    ));
                }
                if *offset >= u16::from(u8::MAX) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect word compound offset must leave room for the high byte",
                    ));
                }
                let target_lo = match target.pointer_pair() {
                    super::ir::MirPointerPair::Fixed { lo } => Some(lo.0),
                    super::ir::MirPointerPair::Virtual(_) => None,
                };
                let source_lo = match source.pointer_pair() {
                    super::ir::MirPointerPair::Fixed { lo } => Some(lo.0),
                    super::ir::MirPointerPair::Virtual(_) => None,
                };
                let disjoint = |left: u8, right: u8| {
                    u16::from(left) + 2 <= u16::from(right)
                        || u16::from(right) + 2 <= u16::from(left)
                };
                match (target_lo, source_lo) {
                    (Some(target_lo), Some(source_lo))
                        if disjoint(target_lo, source_lo)
                            && disjoint(target_lo, 0xAE)
                            && disjoint(source_lo, 0xAE) => {}
                    (Some(_), Some(_)) => {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "indirect word compound requires three disjoint fixed-ZP pairs",
                        ));
                    }
                    _ => {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            "indirect word compound requires fixed zero-page pointer pairs",
                        ));
                    }
                }
            }
            MirOp::SArgsCapture { generated, .. } => {
                if self.phase == MirPhase::PreMaterialization
                    || generated.as_ref().is_some_and(|g| !self.bindings_ready
                        || self.phase != MirPhase::PreEmission || !g.valid(routine))
                    || !super::runtime_contracts::canonical_sargs_capture(routine, op)
                {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "SArgs capture requires a contiguous ABI frame, valid target/count and canonical effects after materialization"));
                }
            }
            MirOp::RuntimeHelper { helper, args, result, effects, additional_results, .. } => {
                if self.phase == MirPhase::PreEmission
                    && (*args != super::materialize::helper_args(helper)
                        || *effects != super::materialize::helper_effects(helper)) {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "runtime helper call inputs/effects do not match its private signature"));
                }
                if result.as_ref().is_some_and(|home|
                    super::runtime_contracts::signatures::primary_result(*helper).as_ref().map(|r| &r.home) != Some(home)) {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "runtime helper primary result does not match its private signature"));
                }
                if *additional_results != super::materialize::helper_additional_results(*helper) {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "runtime helper call additional result homes/widths do not match its signature"));
                }
            }
            MirOp::ReadVolatileByte { source } => {
                if super::analysis::known_callees::fixed_storage_address(self.program, source).is_none() {
                    self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                        "volatile byte read requires a source-fixed address"));
                }
            }
            MirOp::WriteVolatileByte { destination, source } => {
                let address = super::analysis::known_callees::fixed_storage_address(
                    self.program, destination,
                );
                let post_home = matches!(
                    self.phase,
                    MirPhase::PostHome | MirPhase::PostMaterialization | MirPhase::PreEmission
                );
                if address.is_none() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "volatile byte write requires a source-fixed destination",
                    ));
                } else if *source != MirReg::A && (!post_home || address.is_some_and(|a| a < 0x100)) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "volatile index-register store requires a post-home absolute destination",
                    ));
                }
            }
            MirOp::PackedRealCompare { .. } | MirOp::Barrier { .. } => {}
            MirOp::MachineBlock { id, .. } => {
                if !machine_ids.contains(id) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("machine block `m{}` does not exist", id.0),
                    ));
                }
            }
        }
    }

    fn verify_cond_dest(&mut self, routine: &MirRoutine, block: &str, dst: &MirCondDest) {
        match dst {
            MirCondDest::Temp(id) if !routine.temps.iter().any(|temp| temp.id == *id) => {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("condition temp `v{}` does not exist", id.0),
                ));
            }
            MirCondDest::Temp(_) | MirCondDest::Flags => {}
        }
    }

    fn verify_condition_temp_use(&mut self, routine: &MirRoutine, block: &str, def: &MirDef) {
        let id = match def {
            MirDef::VTemp(id) | MirDef::VTempByte { id, .. } => *id,
            MirDef::Reg(_) => unreachable!("condition temp helper called with a register"),
        };
        // The retained compare selector is the sole post-home exception.
        // Other Boolean values must expose their physical reads before coloring.
        if !routine.blocks.iter().flat_map(|block| &block.ops).any(|op| matches!(op,
            MirOp::Compare { dst: MirCondDest::Temp(actual), .. }
            | MirOp::CompareIndirectBytes { dst: MirCondDest::Temp(actual), .. }
            | MirOp::CompareDirectIndexedBytes { dst: MirCondDest::Temp(actual), .. }
            | MirOp::CompareIndirectWords { dst: MirCondDest::Temp(actual), .. } if *actual == id))
        {
            self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                "post-home Boolean temp requires a retained compare producer; other branch reads must have explicit homes"));
        }
        match def {
            MirDef::VTemp(id) => {
                if !routine.temps.iter().any(|temp| temp.id == *id) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("condition temp `v{}` does not exist", id.0),
                    ));
                }
            }
            MirDef::VTempByte { id, byte } => {
                if !routine.temps.iter().any(|temp| temp.id == *id) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("condition temp `v{}` does not exist", id.0),
                    ));
                }
                if *byte > 1 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("condition temp byte `v{}.b{}` is out of range", id.0, byte),
                    ));
                }
            }
            MirDef::Reg(_) => unreachable!("condition temp helper called with a register"),
        }
    }

    fn verify_address_consumer(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        consumer: &MirAddressConsumer,
    ) {
        if consumer.uses_live_y() && matches!(consumer.pointer_pair(),MirPointerPair::Fixed{lo:super::ir::MirFixedZpSlot(255)}) {
            self.diagnostics.push(MirDiagnostic::block(&routine.name,block,
                "live-Y base requires a contiguous zero-page pair without lane wrap"));
        }
        match consumer.pointer_pair() {
            MirPointerPair::Fixed { .. } => {}
            MirPointerPair::Virtual(slot) => {
                let message = format!(
                    "virtual address pair `zp{}` is not supported before emission",
                    slot.0
                );
                if matches!(self.phase, MirPhase::PreEmission) {
                    self.diagnostics
                        .push(MirDiagnostic::block(&routine.name, block, message));
                }
            }
        }
    }

    fn verify_scaled_y_protocol(&mut self, routine: &MirRoutine, body: &super::ir::MirBlock) {
        let block = body.label.as_str();
        let ops = &body.ops;
        let mut prepared = Vec::<(MirPointerPair, MirValue)>::new();
        let mut active_index = None::<MirValue>;
        let mut active_offset = 0u16;

        for (op_index, op) in ops.iter().enumerate() {
            if let MirOp::AddByteToWordMem { mem, low: super::MirWordLowInput::Y, .. } = op
                && (self.phase != MirPhase::PreEmission
                    || !super::late_cleanup::guarded_word_input(routine, body, op_index, mem))
            {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name, block, "Y word input needs an adjacent matching paged store",
                ));
            }
            match op {
                MirOp::MaterializeIndexedAddress {
                    consumer: MirAddressConsumer::PagedIndirectIndexedY(pair),
                    index,
                    ..
                } => {
                    prepared.retain(|(candidate, _)| candidate != pair);
                    prepared.push((*pair, index.clone()));
                    active_index = Some(index.clone());
                    active_offset = 0;
                    continue;
                }
                MirOp::LoadIndirect {
                    consumer: MirAddressConsumer::PagedIndirectIndexedY(pair),
                    offset,
                    ..
                }
                | MirOp::StoreIndirect {
                    consumer: MirAddressConsumer::PagedIndirectIndexedY(pair),
                    offset,
                    ..
                } => {
                    let prepared_index = prepared
                        .iter()
                        .find_map(|(candidate, index)| (candidate == pair).then_some(index));
                    if prepared_index.is_none() || prepared_index != active_index.as_ref() {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "paged-Y access at op #{op_index} has no active matching index"
                            ),
                        ));
                    }
                    if *offset != 0 {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "paged-Y access at op #{op_index} uses unsupported byte offset {offset}"
                            ),
                        ));
                    }
                    if matches!(
                        op,
                        MirOp::StoreIndirect {
                            src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                            ..
                        }
                    ) {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!("paged-Y store at op #{op_index} cannot source Y"),
                        ));
                    }
                    continue;
                }
                MirOp::MaterializeIndexedAddress {
                    consumer: MirAddressConsumer::ScaledIndirectIndexedY(pair),
                    index,
                    ..
                } => {
                    prepared.retain(|(candidate, _)| candidate != pair);
                    prepared.push((*pair, index.clone()));
                    active_index = Some(index.clone());
                    active_offset = 0;
                    continue;
                }
                MirOp::LoadIndirect {
                    consumer: MirAddressConsumer::ScaledIndirectIndexedY(pair),
                    offset,
                    ..
                }
                | MirOp::StoreIndirect {
                    consumer: MirAddressConsumer::ScaledIndirectIndexedY(pair),
                    offset,
                    ..
                } => {
                    let prepared_index = prepared
                        .iter()
                        .find_map(|(candidate, index)| (candidate == pair).then_some(index));
                    if prepared_index.is_none() || prepared_index != active_index.as_ref() {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "scaled-Y access at op #{op_index} has no active matching index"
                            ),
                        ));
                    }
                    if *offset > 1 {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "scaled-Y access at op #{op_index} uses unsupported byte offset {offset}"
                            ),
                        ));
                    } else if matches!(op, MirOp::StoreIndirect { .. }) && *offset < active_offset {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "scaled-Y store at op #{op_index} moves backward from offset {active_offset} to {offset}"
                            ),
                        ));
                    } else {
                        active_offset = *offset;
                    }
                    if matches!(
                        op,
                        MirOp::StoreIndirect {
                            src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                            ..
                        }
                    ) {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!("scaled-Y store at op #{op_index} cannot source Y"),
                        ));
                    }
                    continue;
                }
                MirOp::CopyIndirectWord {
                    source: MirAddressConsumer::ScaledIndirectIndexedY(pair),
                    source_offset,
                    ..
                } => {
                    let prepared_index = prepared
                        .iter()
                        .find_map(|(candidate, index)| (candidate == pair).then_some(index));
                    if prepared_index.is_none() || prepared_index != active_index.as_ref() {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "scaled-Y word copy at op #{op_index} has no active matching index"
                            ),
                        ));
                    }
                    if *source_offset < active_offset {
                        self.diagnostics.push(MirDiagnostic::block(
                            &routine.name,
                            block,
                            format!(
                                "scaled-Y word copy at op #{op_index} moves backward from offset {active_offset} to {source_offset}"
                            ),
                        ));
                    }
                    active_index = None;
                    active_offset = 0;
                    continue;
                }
                _ => {}
            }

            let effects = classify_op(op);
            prepared.retain(|(pair, _)| {
                pointer_pair_homes(*pair).iter().all(|home| {
                    !effects.homes.writes.contains(home)
                        && !effects.addresses.pair_writes.contains(home)
                })
            });
            if effects.may_clobber_reg_compat(MirReg::Y) {
                active_index = None;
                active_offset = 0;
            }
        }
    }

    fn reject_scaled_y_consumer(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        consumer: &MirAddressConsumer,
        operation: &str,
    ) {
        let consumer_kind = if consumer.uses_live_y() {
            Some("live-Y")
        } else if consumer.uses_paged_y() {
            Some("paged-Y")
        } else if consumer.uses_scaled_y() {
            Some("scaled-Y")
        } else {
            None
        };
        if let Some(consumer_kind) = consumer_kind {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                format!("{operation} cannot use a {consumer_kind} address consumer"),
            ));
        }
    }

    fn verify_scaled_y_offset(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        consumer: &MirAddressConsumer,
        offset: u16,
    ) {
        if consumer.uses_live_y() && offset != 0 {
            self.diagnostics.push(MirDiagnostic::block(&routine.name,block,
                "live-Y indirect access only supports offset zero"));
        } else if consumer.uses_paged_y() && offset != 0 {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                "paged-Y indirect access only supports offset zero",
            ));
        } else if consumer.uses_scaled_y() && offset > 1 {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                "scaled-Y indirect access only supports offsets zero and one",
            ));
        } else if !consumer.preserves_index_in_y() && offset > u16::from(u8::MAX) {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name, block,
                "indirect-Y byte offset must fit in Y; advance the pointer first",
            ));
        }
    }

    fn verify_def(&mut self, routine: &MirRoutine, block: &str, def: &MirDef) {
        match def {
            MirDef::VTemp(id) => {
                if !routine.temps.iter().any(|temp| temp.id == *id) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("temp definition `v{}` does not exist", id.0),
                    ));
                }
                if self.physical_homes_required() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!(
                            "{} MIR cannot contain virtual temp `v{}`",
                            self.physical_home_phase_name(),
                            id.0
                        ),
                    ));
                }
            }
            MirDef::VTempByte { id, byte } => {
                if !routine.temps.iter().any(|temp| temp.id == *id) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("temp byte definition `v{}` does not exist", id.0),
                    ));
                }
                if *byte > 1 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("temp byte definition `v{}.b{}` is out of range", id.0, byte),
                    ));
                }
                if self.physical_homes_required() {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!(
                            "{} MIR cannot contain virtual temp byte `v{}.b{}`",
                            self.physical_home_phase_name(),
                            id.0,
                            byte
                        ),
                    ));
                }
            }
            MirDef::Reg(_) => {}
        }
    }

    fn verify_pre_emission_width(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        width: super::ir::MirWidth,
    ) {
        if matches!(self.phase, MirPhase::PreEmission) && matches!(width, super::ir::MirWidth::Word)
        {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                "pre-emission MIR cannot contain word-width pseudo ops",
            ));
        }
    }

    fn verify_value(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        value: &MirValue,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
    ) {
        match value {
            MirValue::ConstU8(_) | MirValue::ConstU16(_) => {}
            MirValue::Def(def) => self.verify_def(routine, block, def),
            MirValue::Word { lo, hi } => {
                self.verify_value(routine, block, lo, static_ids, global_ids, routine_ids);
                self.verify_value(routine, block, hi, static_ids, global_ids, routine_ids);
            }
            MirValue::StaticAddr(id) => {
                self.require_symbol(routine, block, static_ids, *id, "static")
            }
            MirValue::GlobalAddr(id) => {
                self.require_symbol(routine, block, global_ids, *id, "global")
            }
            MirValue::RoutineAddr(id) if !routine_ids.contains(id) => {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("routine address `r{}` does not exist", id.0),
                ));
            }
            MirValue::RoutineAddr(_) => {}
            MirValue::RoutineAddrByte { id, byte } => {
                if !routine_ids.contains(id) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("routine address `r{}` does not exist", id.0),
                    ));
                }
                if *byte > 1 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("routine address byte `{byte}` is invalid"),
                    ));
                }
            }
            MirValue::StorageAddrByte { mem, byte } => {
                self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids);
                if *byte > 1 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("storage address byte `{byte}` is invalid"),
                    ));
                }
            }
            MirValue::PointerCell(mem) => {
                self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids);
                if matches!(self.phase, MirPhase::PreEmission) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("pointer-cell value {mem:?} must be materialized before emission"),
                    ));
                }
            }
        }
    }

    fn verify_value_allow_pointer_cell(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        value: &MirValue,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
    ) {
        match value {
            MirValue::Word { lo, hi } => {
                self.verify_value_allow_pointer_cell(
                    routine,
                    block,
                    lo,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
                self.verify_value_allow_pointer_cell(
                    routine,
                    block,
                    hi,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
            }
            MirValue::PointerCell(mem) => {
                self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids);
            }
            _ => self.verify_value(routine, block, value, static_ids, global_ids, routine_ids),
        }
    }

    fn verify_indirect_call_target(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        value: &MirValue,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
    ) {
        match value {
            MirValue::Word { lo, hi } => {
                self.verify_indirect_call_target_byte(
                    routine,
                    block,
                    lo,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
                self.verify_indirect_call_target_byte(
                    routine,
                    block,
                    hi,
                    static_ids,
                    global_ids,
                    routine_ids,
                );
            }
            MirValue::ConstU16(_) | MirValue::RoutineAddr(_) => {
                if matches!(self.phase, MirPhase::PreEmission) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indirect call target must be materialized into a callable home",
                    ));
                }
            }
            other => self.verify_value(routine, block, other, static_ids, global_ids, routine_ids),
        }
    }

    fn verify_indirect_call_target_byte(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        value: &MirValue,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
    ) {
        match value {
            MirValue::PointerCell(mem) => {
                self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids);
            }
            MirValue::ConstU8(_) => {}
            other => self.verify_value(routine, block, other, static_ids, global_ids, routine_ids),
        }
    }

    fn verify_rhs_value(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        value: &MirValue,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
    ) {
        if matches!(self.phase, MirPhase::PreEmission)
            && let MirValue::PointerCell(mem) = value
        {
            self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids);
            return;
        }
        self.verify_value(routine, block, value, static_ids, global_ids, routine_ids);
    }

    fn verify_addr(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        addr: &MirAddr,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
        routine_ids: &BTreeSet<RoutineId>,
    ) {
        match addr {
            MirAddr::Direct(mem) => {
                self.verify_mem(routine, block, &routine.frame, mem, static_ids, global_ids)
            }
            MirAddr::Label(_) => self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                "label addresses are not supported before materialization",
            )),
            MirAddr::ZeroPageIndexedX { base } => {
                if !routine.frame.virtual_zero_page.contains(base) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("zero-page slot `zp{}` does not exist", base.0),
                    ));
                }
                if matches!(self.phase, MirPhase::PreMaterialization) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indexed addresses are not supported before materialization",
                    ));
                }
            }
            MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base } => {
                self.verify_mem(routine, block, &routine.frame, base, static_ids, global_ids);
                if matches!(self.phase, MirPhase::PreMaterialization) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indexed addresses are not supported before materialization",
                    ));
                }
            }
            MirAddr::IndirectIndexedY { zp } => {
                if !routine.frame.virtual_zero_page.contains(zp) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("zero-page slot `zp{}` does not exist", zp.0),
                    ));
                }
                if matches!(self.phase, MirPhase::PreMaterialization) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indexed addresses are not supported before materialization",
                    ));
                }
            }
            MirAddr::FixedIndirectIndexedY { zp } => {
                if !routine.frame.fixed_zero_page.contains(zp) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        format!("fixed zero-page slot `${:02X}` does not exist", zp.0),
                    ));
                }
                if matches!(self.phase, MirPhase::PreMaterialization) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "indexed addresses are not supported before materialization",
                    ));
                }
            }
            MirAddr::ComputedIndex {
                base,
                index,
                elem_size,
                offset: _,
            } => {
                if *elem_size == 0 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "computed index address has zero element size",
                    ));
                }
                self.verify_value(routine, block, base, static_ids, global_ids, routine_ids);
                self.verify_value(routine, block, index, static_ids, global_ids, routine_ids);
                if matches!(self.phase, MirPhase::PreEmission) {
                    let message = if *elem_size > 1 {
                        "dynamic word index addresses must be materialized before emission"
                    } else {
                        "computed index addresses must be materialized before emission"
                    };
                    self.diagnostics
                        .push(MirDiagnostic::block(&routine.name, block, message));
                }
            }
            MirAddr::PointerCell { ptr, .. } => {
                self.verify_mem(routine, block, &routine.frame, ptr, static_ids, global_ids);
                if matches!(self.phase, MirPhase::PreEmission) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pointer-cell addresses must be materialized before emission",
                    ));
                }
            }
            MirAddr::PointerIndex {
                ptr,
                index,
                elem_size,
                offset: _,
            } => {
                if *elem_size == 0 {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "pointer index address has zero element size",
                    ));
                }
                self.verify_mem(routine, block, &routine.frame, ptr, static_ids, global_ids);
                self.verify_value(routine, block, index, static_ids, global_ids, routine_ids);
                if matches!(self.phase, MirPhase::PreEmission) {
                    let message = if *elem_size > 1 {
                        "dynamic pointer word index addresses must be materialized before emission"
                    } else {
                        "pointer index addresses must be materialized before emission"
                    };
                    self.diagnostics
                        .push(MirDiagnostic::block(&routine.name, block, message));
                }
            }
            MirAddr::Deref { ptr, .. } => {
                self.verify_value(routine, block, ptr, static_ids, global_ids, routine_ids);
                if matches!(self.phase, MirPhase::PreEmission) {
                    self.diagnostics.push(MirDiagnostic::block(
                        &routine.name,
                        block,
                        "dereference addresses must be materialized before emission",
                    ));
                }
            }
        }
    }

    fn verify_mem(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        frame: &MirFrame,
        mem: &MirMem,
        static_ids: &BTreeSet<SymbolId>,
        global_ids: &BTreeSet<SymbolId>,
    ) {
        if let MirMem::Param { id, offset } = mem
            && frame.parameter_homes.is_some()
        {
            let slot = frame.params.iter().find(|s| s.base == MirStorageBase::Param(*id));
            if slot.is_none_or(|s| *offset >= s.storage_size) {
                self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                    "parameter binding reference is outside its declared width"));
            }
            if !matches!(self.phase, MirPhase::PreMaterialization) && !frame.parameter_byte_has_memory(*id, *offset) {
                self.diagnostics.push(MirDiagnostic::block(&routine.name, block,
                    "register/absent parameter has a residual memory reference"));
            }
        }
        match mem {
            MirMem::Absolute(_) => {}
            MirMem::Static { id, .. } => {
                self.require_symbol(routine, block, static_ids, *id, "static")
            }
            MirMem::Global { id, .. } => {
                self.require_symbol(routine, block, global_ids, *id, "global")
            }
            MirMem::Local { id, .. } if local_slot(frame, *id).is_none() => {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("local storage `l{}` does not exist", id.0),
                ));
            }
            MirMem::Param { id, .. } if !has_param_slot(frame, *id) => {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("param storage `p{}` does not exist", id.0),
                ));
            }
            MirMem::Spill { id, .. } if !frame.spills.contains(id) => {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("spill storage `sp{}` does not exist", id.0),
                ));
            }
            MirMem::ZeroPage(id) if !frame.virtual_zero_page.contains(id) => {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("zero-page slot `zp{}` does not exist", id.0),
                ));
            }
            MirMem::FixedZeroPage(id) if !frame.fixed_zero_page.contains(id) => {
                self.diagnostics.push(MirDiagnostic::block(
                    &routine.name,
                    block,
                    format!("fixed zero-page slot `${:02X}` does not exist", id.0),
                ));
            }
            MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
            | MirMem::FixedZeroPage(_) => {}
        }
    }

    fn require_symbol(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        symbols: &BTreeSet<SymbolId>,
        id: SymbolId,
        kind: &str,
    ) {
        if !symbols.contains(&id) {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                format!(
                    "{kind} storage `{}{}` does not exist",
                    symbol_prefix(kind),
                    id.0
                ),
            ));
        }
    }

    fn require_named_block_target(
        &mut self,
        routine: &MirRoutine,
        block: &str,
        block_ids: &BTreeSet<MirBlockId>,
        target: MirBlockId,
        edge: &str,
    ) {
        if !block_ids.contains(&target) {
            self.diagnostics.push(MirDiagnostic::block(
                &routine.name,
                block,
                format!("{edge} target `b{}` does not exist", target.0),
            ));
        }
    }
}

fn check_fused_compare(
    block: &super::ir::MirBlock,
    producer: super::ir::MirOpRef,
    test: &super::ir::MirFlagTest,
) -> Result<(), &'static str> {
    if producer.block != block.id {
        return Err("must refer to the branch's own block");
    }
    let Some(op) = block.ops.get(producer.op_index) else {
        return Err("producer index is out of bounds");
    };
    if !matches!(
        op,
        MirOp::Compare { dst: MirCondDest::Flags, .. }
            | MirOp::CompareDirectIndexedBytes { dst: MirCondDest::Flags, .. }
            | MirOp::CompareIndirectBytes { dst: MirCondDest::Flags, .. }
            | MirOp::CompareIndirectWords { dst: MirCondDest::Flags, .. }
    ) {
        return Err("must refer to a compare with a flags destination");
    }
    let flag = super::analysis::effects::tested_flag(test);
    if !classify_op(op).machine.flag_writes.contains(flag) {
        return Err("producer does not define the tested flag");
    }
    if block.ops[producer.op_index + 1..].iter().any(|op| {
        classify_op(op).machine.possible_flag_writes().contains(flag)
    }) {
        return Err("tested flag may be overwritten before the branch");
    }
    Ok(())
}

fn aggregate_copy_extent_fits(addr: &MirAddr, size: u16) -> bool {
    let offset = match addr {
        MirAddr::Direct(mem) => match mem {
            MirMem::Absolute(address) => *address,
            MirMem::Static { offset, .. }
            | MirMem::Global { offset, .. }
            | MirMem::Local { offset, .. }
            | MirMem::Param { offset, .. }
            | MirMem::Spill { offset, .. } => *offset,
            MirMem::ZeroPage(_) | MirMem::FixedZeroPage(_) => 0,
        },
        MirAddr::ComputedIndex { offset, .. }
        | MirAddr::PointerCell { offset, .. }
        | MirAddr::PointerIndex { offset, .. }
        | MirAddr::Deref { offset, .. } => *offset,
        MirAddr::Label(_)
        | MirAddr::ZeroPageIndexedX { .. }
        | MirAddr::AbsoluteIndexedX { .. }
        | MirAddr::AbsoluteIndexedY { .. }
        | MirAddr::IndirectIndexedY { .. }
        | MirAddr::FixedIndirectIndexedY { .. } => 0,
    };
    offset.checked_add(size - 1).is_some()
}

fn storage_init_size(init: &MirStorageInit) -> u16 {
    match init {
        MirStorageInit::Bytes {
            image, zero_fill, ..
        } => (image.bytes.len() as u16).saturating_add(*zero_fill),
        MirStorageInit::ZeroFill { bytes, .. } => *bytes,
        MirStorageInit::Descriptor {
            backing,
            descriptor_size,
            ..
        } => (backing.image.bytes.len() as u16)
            .saturating_add(backing.zero_fill)
            .saturating_add(*descriptor_size),
        MirStorageInit::RoutineAddress {
            descriptor_size, ..
        } => *descriptor_size,
    }
}

fn pointer_pair_homes(pair: MirPointerPair) -> Vec<MirHomeByte> {
    match pair {
        MirPointerPair::Fixed { lo } => vec![
            MirHomeByte::FixedZeroPage(lo),
            MirHomeByte::FixedZeroPage(super::ir::MirFixedZpSlot(lo.0.saturating_add(1))),
        ],
        MirPointerPair::Virtual(slot) => vec![
            MirHomeByte::VirtualZeroPage { slot, offset: 0 },
            MirHomeByte::VirtualZeroPage { slot, offset: 1 },
        ],
    }
}

fn symbol_prefix(kind: &str) -> &'static str {
    match kind {
        "static" => "s",
        "global" => "g",
        _ => "",
    }
}

fn has_param_slot(frame: &MirFrame, id: crate::nir::ParamId) -> bool {
    frame
        .params
        .iter()
        .any(|slot| matches!(slot.base, MirStorageBase::Param(param) if param == id))
}

fn local_slot(frame: &MirFrame, id: crate::nir::LocalId) -> Option<&MirStorageSlot> {
    frame.locals.iter().find(|slot| matches!(slot.base,
        MirStorageBase::Local(local) | MirStorageBase::LocalAlias { id: local, .. } if local == id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{
        MirArgHome, MirBlock, MirCallAbi, MirCallArg, MirCallTarget, MirCarryOut, MirCompareOp,
        MirEffects, MirFixedZpSlot, MirFrame, MirGlobal, MirProgram, MirRegisterSet, MirRoutine,
        MirRoutineAbi, MirRuntimeHelper, MirRuntimeHelperDecl, MirRuntimeHelperTarget, MirStatic,
        MirTemp, MirTempId, MirWidth, RoutineId,
    };
    use crate::nir::SymbolId;

    #[test]
    fn accepts_valid_shell_program() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block(MirBlockId(0), "bb0", MirTerminator::Return)],
        )]);

        assert!(verify_program(&program, MirPhase::PreMaterialization).is_ok());
    }

    fn private_spill(offset: u16) -> MirMem {
        MirMem::Spill {
            id: crate::mir6502::MirSpillId(0),
            offset,
        }
    }

    fn private_store(mem: MirMem) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::ConstU8(7),
            width: MirWidth::Byte,
        }
    }

    fn private_load(mem: MirMem) -> MirOp {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }
    }

    fn scratch_program(blocks: Vec<MirBlock>) -> MirProgram {
        let mut main = routine(RoutineId(0), "Scratch", blocks);
        main.frame.spills.push(crate::mir6502::MirSpillId(0));
        main.frame
            .virtual_zero_page
            .extend([crate::mir6502::MirZpSlot(0), crate::mir6502::MirZpSlot(1)]);
        main.frame.zero_page_allocations.extend((0..2).map(|slot| {
            crate::mir6502::MirZpAllocation {
                slot: crate::mir6502::MirZpSlot(slot),
                start: MirFixedZpSlot(0xE0 + 2 * slot as u8),
                size: if slot == 0 { 2 } else { 1 },
            }
        }));
        main.frame
            .fixed_zero_page
            .extend([MirFixedZpSlot(0xA0), MirFixedZpSlot(0xA1)]);
        program_with_routines(vec![main])
    }

    #[test]
    fn private_scratch_verifier_checks_each_index_and_base_lane() {
        for missing in 0..2 {
            for in_base in [false, true] {
                let value = MirValue::Word {
                    lo: Box::new(MirValue::PointerCell(private_spill(0))),
                    hi: Box::new(MirValue::PointerCell(private_spill(1))),
                };
                let (base, index) = if in_base {
                    (value, MirValue::ConstU8(0))
                } else {
                    (MirValue::ConstU16(0x5000), value)
                };
                let program = scratch_program(vec![block_with_ops(
                    MirBlockId(0),
                    "entry",
                    vec![
                        private_store(private_spill(1 - missing)),
                        MirOp::MaterializeIndexedAddress {
                            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                                lo: MirFixedZpSlot(0xAC),
                            }),
                            base,
                            index,
                            scale: 2,
                        },
                    ],
                    MirTerminator::Return,
                )]);
                for phase in [MirPhase::PostHome, MirPhase::PreEmission] {
                    let diagnostics = verify_program(&program, phase).unwrap_err();
                    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
                    assert_eq!(diagnostics[0].routine.as_deref(), Some("Scratch"));
                    assert_eq!(diagnostics[0].block.as_deref(), Some("entry"));
                    assert_eq!(
                        diagnostics[0].message,
                        format!(
                            "b0 op 1: compiler-private spill sp0+{missing} may be read before definition"
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn private_scratch_verifier_requires_both_virtual_pointer_bytes() {
        use crate::mir6502::MirZpSlot;
        for missing in 0..2 {
            let program = scratch_program(vec![block_with_ops(
                MirBlockId(0),
                "entry",
                vec![
                    private_store(MirMem::ZeroPage(MirZpSlot(1 - missing))),
                    MirOp::LoadIndirect {
                        dst: MirDef::Reg(MirReg::A),
                        offset: 0,
                        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(
                            MirZpSlot(0),
                        )),
                    },
                ],
                MirTerminator::Return,
            )]);
            let diagnostics = verify_program(&program, MirPhase::PostHome).unwrap_err();
            // A store to another virtual allocation does not initialize this
            // pair. A byte store to its base initializes only the low byte.
            assert_eq!(
                diagnostics.len(),
                if missing == 0 { 2 } else { 1 },
                "{diagnostics:?}"
            );
            assert!(
                diagnostics
                    .last()
                    .unwrap()
                    .message
                    .contains("virtual zero-page zp0+1 may be read")
            );
        }
        let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(0)));
        let program = scratch_program(vec![block_with_ops(
            MirBlockId(0),
            "entry",
            vec![
                MirOp::MaterializeAddress {
                    consumer,
                    value: MirValue::ConstU16(0x5000),
                },
                MirOp::LoadIndirect {
                    dst: MirDef::Reg(MirReg::A),
                    consumer,
                    offset: 0,
                },
            ],
            MirTerminator::Return,
        )]);
        verify_program(&program, MirPhase::PostHome)
            .expect("address setup defines both private pointer bytes");
    }

    #[test]
    fn private_scratch_verifier_requires_definitions_on_both_branch_paths() {
        use crate::mir6502::{MirCond, MirFlagTest};
        for initialize_else in [false, true] {
            let program = scratch_program(vec![
                block(
                    MirBlockId(0),
                    "entry",
                    MirTerminator::Branch {
                        cond: MirCond::FlagTest(MirFlagTest::ZSet),
                        then_edge: MirEdge::plain(MirBlockId(1)),
                        else_edge: MirEdge::plain(MirBlockId(2)),
                    },
                ),
                block_with_ops(
                    MirBlockId(1),
                    "then",
                    vec![private_store(private_spill(0))],
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
                ),
                block_with_ops(
                    MirBlockId(2),
                    "else",
                    if initialize_else {
                        vec![private_store(private_spill(0))]
                    } else {
                        Vec::new()
                    },
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
                ),
                block_with_ops(
                    MirBlockId(3),
                    "join",
                    vec![private_load(private_spill(0))],
                    MirTerminator::Return,
                ),
            ]);
            let result = verify_program(&program, MirPhase::PreEmission);
            assert_eq!(result.is_ok(), initialize_else, "{result:?}");
            if let Err(diagnostics) = result {
                assert_eq!(diagnostics.len(), 1);
                assert_eq!(diagnostics[0].block.as_deref(), Some("join"));
            }
        }
    }

    #[test]
    fn private_scratch_verifier_tracks_allocated_byte_aliases_and_fixed_setup() {
        use crate::mir6502::MirZpSlot;
        for fixed_setup in [false, true] {
            for define_high in [false, true] {
                let mut ops = if fixed_setup && define_high {
                    vec![MirOp::MaterializeAddress {
                        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                            lo: MirFixedZpSlot(0xE0),
                        }),
                        value: MirValue::ConstU16(0x5000),
                    }]
                } else {
                    vec![private_store(MirMem::ZeroPage(MirZpSlot(0)))]
                };
                if define_high && !fixed_setup {
                    ops.push(private_store(MirMem::ZeroPage(MirZpSlot(1))));
                }
                ops.push(MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::IndirectIndexedY { zp: MirZpSlot(0) },
                    width: MirWidth::Byte,
                });
                let mut program = scratch_program(vec![block_with_ops(
                    MirBlockId(0),
                    "entry",
                    ops,
                    MirTerminator::Return,
                )]);
                let frame = &mut program.routines[0].frame;
                frame.zero_page_allocations[0].size = 1;
                frame.zero_page_allocations[1].start = MirFixedZpSlot(0xE1);
                for phase in [MirPhase::PostHome, MirPhase::PreEmission] {
                    let result = verify_program(&program, phase);
                    assert_eq!(result.is_ok(), define_high, "{result:?}");
                    if let Err(diagnostics) = result {
                        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
                        assert!(
                            diagnostics[0]
                                .message
                                .contains("virtual zero-page zp0+1 may be read")
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn private_scratch_verifier_tracks_projected_boolean_definitions_and_uses() {
        use crate::mir6502::{MirCond, MirZpSlot};
        let mut program = scratch_program(vec![
            block_with_ops(
                MirBlockId(0),
                "entry",
                vec![MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(0)),
                    op: MirCompareOp::Eq,
                    left: MirValue::ConstU8(1),
                    right: MirValue::ConstU8(2),
                    width: MirWidth::Byte,
                    signed: false,
                }],
                MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(1)),
                },
            ),
            block(MirBlockId(1), "exit", MirTerminator::Return),
        ]);
        program.routines[0].temps.push(MirTemp { id: MirTempId(0) });
        verify_program(&program, MirPhase::PostHome).expect("compare defines its projected spill");
        let compare = program.routines[0].blocks[0].ops[0].clone();
        program.routines[0].blocks[0].ops[0] = MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id: super::super::ir::MirSpillId(0), offset: 0 }),
            src: MirValue::ConstU8(1), width: MirWidth::Byte,
        };
        assert!(verify_program(&program, MirPhase::PostHome).unwrap_err().iter()
            .any(|d| d.message.contains("retained compare producer")));
        program.routines[0].blocks[0].ops[0] = compare;
        program.routines[0].blocks[0].ops.clear();
        let diagnostics = verify_program(&program, MirPhase::PostHome).unwrap_err();
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("terminator: compiler-private spill sp0+0 may be read")
        }));
        // Explicit pointer-cell Boolean operands are reads as well.
        if let MirTerminator::Branch { cond, .. } = &mut program.routines[0].blocks[0].terminator {
            *cond = MirCond::BoolValue(MirValue::PointerCell(MirMem::ZeroPage(MirZpSlot(0))));
        }
        let diagnostics = verify_program(&program, MirPhase::PostHome).unwrap_err();
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("terminator: compiler-private virtual zero-page zp0+0 may be read")
        }));
    }

    #[test]
    fn private_scratch_verifier_does_not_initialize_first_iteration_from_backedge() {
        for initialize_entry in [false, true] {
            let program = scratch_program(vec![
                block_with_ops(
                    MirBlockId(0),
                    "entry",
                    if initialize_entry {
                        vec![private_store(private_spill(0))]
                    } else {
                        Vec::new()
                    },
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
                ),
                block_with_ops(
                    MirBlockId(1),
                    "loop",
                    vec![
                        private_load(private_spill(0)),
                        private_store(private_spill(0)),
                    ],
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
                ),
                // Unreachable reads do not contribute paths or diagnostics.
                block_with_ops(
                    MirBlockId(2),
                    "dead",
                    vec![private_load(private_spill(1))],
                    MirTerminator::Return,
                ),
            ]);
            let result = verify_program(&program, MirPhase::PreEmission);
            assert_eq!(result.is_ok(), initialize_entry, "{result:?}");
            if let Err(diagnostics) = result {
                assert_eq!(diagnostics.len(), 1);
                assert_eq!(diagnostics[0].block.as_deref(), Some("loop"));
            }
        }
        let program = scratch_program(vec![block_with_ops(
            MirBlockId(0),
            "entry-loop",
            vec![
                private_load(private_spill(0)),
                private_store(private_spill(0)),
            ],
            MirTerminator::Jump(MirEdge::plain(MirBlockId(0))),
        )]);
        assert!(
            verify_program(&program, MirPhase::PostHome).is_err(),
            "entry boundary also applies with a backedge to entry"
        );
    }

    #[test]
    fn private_scratch_verifier_checks_read_modify_write_before_its_write() {
        let program = scratch_program(vec![block_with_ops(
            MirBlockId(0),
            "entry",
            vec![MirOp::Store {
                dst: MirAddr::Direct(private_spill(0)),
                src: MirValue::PointerCell(private_spill(0)),
                width: MirWidth::Byte,
            }],
            MirTerminator::Return,
        )]);
        assert!(
            verify_program(&program, MirPhase::PostHome).unwrap_err()[0]
                .message
                .contains("read before definition")
        );
    }

    #[test]
    fn private_scratch_verifier_keeps_abi_homes_external_and_unknown_writes_are_not_definitions() {
        use crate::mir6502::{MirResultHome, MirZpSlot};
        let helper = MirOp::RuntimeHelper {
            factor: None,
            additional_results: Vec::new(),
            helper: MirRuntimeHelper::UDiv,
            args: super::super::materialize::helper_args(&MirRuntimeHelper::UDiv),
            result: Some(MirResultHome::RegisterPair { lo: MirReg::A, hi: MirReg::X }),
            effects: super::super::materialize::helper_effects(&MirRuntimeHelper::UDiv),
        };
        let mut program = scratch_program(vec![block_with_ops(
            MirBlockId(0),
            "entry",
            vec![
                private_load(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                helper,
                MirOp::Store { dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(0))),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte },
                private_load(MirMem::ZeroPage(MirZpSlot(0))),
            ],
            MirTerminator::Return,
        )]);
        verify_program(&program, MirPhase::PostHome)
            .expect("public ABI input and explicit helper result are available");
        program.routines[0].blocks[0]
            .ops
            .push(private_load(private_spill(0)));
        let diagnostics = verify_program(&program, MirPhase::PostHome).unwrap_err();
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(
            diagnostics[0]
                .message
                .contains("spill sp0+0 may be read before definition")
        );
    }

    #[test]
    fn indirect_bitwise_requires_contiguous_lanes_and_no_carry_contract() {
        let check = |addr, op, carry_in, carry_out| {
            let operation = MirOp::BinaryDirectIndexedByte {
                op,
                source: MirByteIndexedSource::FixedIndirectY { zp: MirFixedZpSlot(addr) },
                carry_in,
                carry_out,
            };
            let mut r = routine(RoutineId(0), "Main", vec![block_with_ops(
                MirBlockId(0), "bb0", vec![operation], MirTerminator::Return,
            )]);
            r.frame.fixed_zero_page = vec![MirFixedZpSlot(0xFE), MirFixedZpSlot(0xFF)];
            verify_program(&program_with_routines(vec![r]), MirPhase::PostHome).is_ok()
        };
        for op in [MirBinaryOp::Or, MirBinaryOp::Xor] {
            assert!(check(0xFE, op, None, MirCarryOut::Ignore));
            assert!(!check(0xFF, op, None, MirCarryOut::Ignore));
            assert!(!check(0xFE, op, Some(MirCarryIn::Clear), MirCarryOut::Ignore));
            assert!(!check(0xFE, op, None, MirCarryOut::Produce));
        }
    }

    #[test]
    fn indexed_register_loads_and_ordered_stores_require_native_register_pairs() {
        let check = |operation, phase| {
            let block = block_with_ops(
                MirBlockId(0),
                "entry",
                vec![operation],
                MirTerminator::Return,
            );
            let program = program_with_routines(vec![routine(RoutineId(0), "Main", vec![block])]);
            verify_program(&program, phase).is_ok()
        };
        for reg in [MirReg::X, MirReg::Y] {
            for index in [MirReg::X, MirReg::Y] {
                let base = MirMem::Absolute(0x50ff);
                let op = MirOp::Load {
                    dst: MirDef::Reg(reg),
                    src: if index == MirReg::X {
                        MirAddr::AbsoluteIndexedX { base }
                    } else {
                        MirAddr::AbsoluteIndexedY { base }
                    },
                    width: MirWidth::Byte,
                };
                assert_eq!(check(op, MirPhase::PreEmission), reg != index);
            }
            let store = |a| MirOp::WriteVolatileByte {
                destination: MirMem::Absolute(a),
                source: reg,
            };
            assert!(check(store(0x600), MirPhase::PreEmission));
            assert!(!check(store(0x80), MirPhase::PreEmission));
            assert!(!check(store(0x600), MirPhase::PreMaterialization));
        }
    }

    #[test]
    fn indexed_logic_requires_absolute_x_and_no_carry_dependency() {
        for op in [MirBinaryOp::And, MirBinaryOp::Or] {
            let check = |base, index, carry_in, carry_out, phase| {
                let operation = MirOp::BinaryDirectIndexedByte {
                    op, source: MirByteIndexedSource::Absolute { base, index }, carry_in, carry_out,
                };
                let block = block_with_ops(MirBlockId(0), "entry", vec![operation], MirTerminator::Return);
                let program = program_with_routines(vec![routine(RoutineId(0), "Main", vec![block])]);
                verify_program(&program, phase).is_ok()
            };
            let base = || MirMem::Absolute(0x40fe);
            let ignore = MirCarryOut::Ignore;
            let post = MirPhase::PostHome;
            assert!(check(base(), MirReg::X, None, ignore, post));
            for reg in [MirReg::A, MirReg::Y] {
                assert!(!check(base(), reg, None, ignore, post));
            }
            assert!(!check(base(), MirReg::X, Some(MirCarryIn::Clear), ignore, post));
            assert!(!check(base(), MirReg::X, None, MirCarryOut::Produce, post));
            assert!(!check(base(), MirReg::X, None, ignore, MirPhase::PreMaterialization));
            assert!(!check(private_spill(7), MirReg::X, None, ignore, post));
        }
    }

    #[test]
    fn direct_indexed_byte_binary_requires_its_posthome_add_contract() {
        let operation = |carry_in| MirOp::BinaryDirectIndexedByte {
            op: MirBinaryOp::Add,
            source: MirByteIndexedSource::Absolute {
                base: MirMem::Absolute(0x4000),
                index: MirReg::Y,
            },
            carry_in,
            carry_out: MirCarryOut::Ignore,
        };
        let program_for = |op| {
            program_with_routines(vec![routine(
                RoutineId(0),
                "Main",
                vec![block_with_ops(
                    MirBlockId(0),
                    "bb0",
                    vec![op],
                    MirTerminator::Return,
                )],
            )])
        };

        verify_program(
            &program_for(operation(Some(MirCarryIn::Clear))),
            MirPhase::PostHome,
        )
        .expect("verified post-home indexed add");

        let diagnostics = verify_program(&program_for(operation(None)), MirPhase::PostHome)
            .expect_err("unspecified carry rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("requires add, clear carry input, and ignored carry output")
        }));
    }

    #[test]
    fn dual_indirect_compare_requires_distinct_unscaled_pointer_pairs() {
        let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::CompareIndirectBytes {
                    dst: MirCondDest::Flags,
                    op: MirCompareOp::Eq,
                    left: consumer,
                    right: consumer,
                    offset: 0,
                    signed: false,
                }],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("aliased comparison pointers rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("requires distinct pointer pairs")
        }));
    }

    #[test]
    fn accepts_indirect_word_compound_contract() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::IndirectWordCompound {
                    op: crate::mir6502::MirBinaryOp::Add,
                    target: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAA),
                    }),
                    source: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAC),
                    }),
                    offset: 254,
                }],
                MirTerminator::Return,
            )],
        )]);

        verify_program(&program, MirPhase::PreEmission)
            .expect("three disjoint fixed pairs and the last valid offset are accepted");
    }

    #[test]
    fn accepts_direct_to_indirect_word_copy_contract() {
        let spill = crate::mir6502::MirSpillId(0);
        let mut main = routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::CopyDirectWordToIndirect {
                    source: MirMem::Spill {
                        id: spill,
                        offset: 0,
                    },
                    destination: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAC),
                    }),
                    destination_offset: 254,
                }],
                MirTerminator::Return,
            )],
        );
        main.frame.spills.push(spill);

        main.blocks[0].ops.splice(
            0..0,
            [
                private_store(private_spill(0)),
                private_store(private_spill(1)),
            ],
        );
        verify_program(&program_with_routines(vec![main]), MirPhase::PreEmission)
            .expect("ordinary source, fixed destination, and the last valid offset are accepted");
    }

    #[test]
    fn rejects_invalid_direct_to_indirect_word_copy_contract() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::CopyDirectWordToIndirect {
                    source: MirMem::Absolute(0xD200),
                    destination: MirAddressConsumer::ScaledIndirectIndexedY(
                        MirPointerPair::Virtual(crate::mir6502::MirZpSlot(0)),
                    ),
                    destination_offset: 255,
                }],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission).expect_err(
            "absolute source, scaled virtual destination, and overflowing offset reject",
        );
        for expected in [
            "direct-to-indirect word-copy destination cannot use a scaled-Y address consumer",
            "direct-to-indirect word-copy requires ordinary direct source storage",
            "direct-to-indirect word-copy requires a fixed zero-page destination pair",
            "direct-to-indirect word-copy offset must leave room for the high byte",
        ] {
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "missing diagnostic containing {expected:?}: {diagnostics:#?}"
            );
        }
    }

    #[test]
    fn verifies_ordered_absolute_word_subtraction_contract() {
        let spill = crate::mir6502::MirSpillId(0);
        let mut main = routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::AbsoluteWordSubToIndirect {
                    source: MirMem::Absolute(0x4000),
                    rhs: MirMem::Spill {
                        id: spill,
                        offset: 0,
                    },
                    destination: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAC),
                    }),
                    destination_offset: 254,
                }],
                MirTerminator::Return,
            )],
        );
        main.frame.spills.push(spill);
        main.blocks[0].ops.splice(
            0..0,
            [
                private_store(private_spill(0)),
                private_store(private_spill(1)),
            ],
        );
        verify_program(&program_with_routines(vec![main]), MirPhase::PreEmission).expect(
            "fixed source, ordinary RHS, fixed destination, and last valid offset are accepted",
        );

        let invalid = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::AbsoluteWordSubToIndirect {
                    source: MirMem::Absolute(u16::MAX),
                    rhs: MirMem::Absolute(0x4100),
                    destination: MirAddressConsumer::ScaledIndirectIndexedY(
                        MirPointerPair::Virtual(crate::mir6502::MirZpSlot(0)),
                    ),
                    destination_offset: 255,
                }],
                MirTerminator::Return,
            )],
        )]);
        let diagnostics = verify_program(&invalid, MirPhase::PreEmission)
            .expect_err("overflowing source/offset and unsupported homes reject");
        for expected in [
            "absolute word subtraction source must leave room for the high byte",
            "absolute word subtraction requires ordinary local RHS storage",
            "absolute word subtraction destination cannot use a scaled-Y address consumer",
            "absolute word subtraction requires a fixed zero-page destination pair",
            "absolute word subtraction offset must leave room for the high byte",
        ] {
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "missing diagnostic containing {expected:?}: {diagnostics:#?}"
            );
        }
    }

    #[test]
    fn verifies_bounded_indirect_byte_range_to_fixed_zp_contract() {
        let valid = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::CopyIndirectBytesToFixedZp {
                    source: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAC),
                    }),
                    source_offset: 252,
                    destinations: vec![
                        MirFixedZpSlot(0xA4),
                        MirFixedZpSlot(0xA5),
                        MirFixedZpSlot(0xA6),
                        MirFixedZpSlot(0xA7),
                    ],
                }],
                MirTerminator::Return,
            )],
        )]);
        verify_program(&valid, MirPhase::PreEmission)
            .expect("fixed source, consecutive homes, and in-range Y span are valid");

        let invalid = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::CopyIndirectBytesToFixedZp {
                    source: MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Virtual(
                        crate::mir6502::MirZpSlot(0),
                    )),
                    source_offset: 253,
                    destinations: vec![MirFixedZpSlot(0xA4), MirFixedZpSlot(0xA6)],
                }],
                MirTerminator::Return,
            )],
        )]);
        let diagnostics = verify_program(&invalid, MirPhase::PreEmission)
            .expect_err("scaled virtual source, gapped homes, and overflowing span reject");
        for expected in [
            "indirect-to-fixed-ZP byte-copy source cannot use a scaled-Y address consumer",
            "indirect-to-fixed-ZP byte-copy requires a fixed zero-page source pair",
            "indirect-to-fixed-ZP byte-copy destinations must be consecutive",
        ] {
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "missing diagnostic containing {expected:?}: {diagnostics:#?}"
            );
        }
    }

    #[test]
    fn rejects_invalid_indirect_word_compound_contract() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::IndirectWordCompound {
                    op: crate::mir6502::MirBinaryOp::Sub,
                    target: MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAA),
                    }),
                    source: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAB),
                    }),
                    offset: 255,
                }],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("unsupported operation, scaled Y, offset, and pair overlap are rejected");
        for expected in [
            "indirect word compound target cannot use a scaled-Y address consumer",
            "indirect word compound currently supports addition only",
            "indirect word compound offset must leave room for the high byte",
            "indirect word compound requires three disjoint fixed-ZP pairs",
        ] {
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "missing diagnostic containing {expected:?}: {diagnostics:#?}"
            );
        }
    }

    #[test]
    fn rejects_duplicate_routine_ids() {
        let program = program_with_routines(vec![
            routine(
                RoutineId(0),
                "One",
                vec![block(MirBlockId(0), "bb0", MirTerminator::Return)],
            ),
            routine(
                RoutineId(0),
                "Two",
                vec![block(MirBlockId(0), "bb0", MirTerminator::Return)],
            ),
        ]);

        let diagnostics = verify_program(&program, MirPhase::PreMaterialization)
            .expect_err("duplicate routine id rejected");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate routine id `r0`"))
        );
    }

    #[test]
    fn rejects_duplicate_block_ids() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![
                block(MirBlockId(0), "bb0", MirTerminator::Return),
                block(MirBlockId(0), "bb1", MirTerminator::Return),
            ],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreMaterialization)
            .expect_err("duplicate block id rejected");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate block id `b0`"))
        );
    }

    #[test]
    fn rejects_missing_jump_target() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block(
                MirBlockId(0),
                "bb0",
                MirTerminator::Jump(MirEdge::plain(MirBlockId(99))),
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreMaterialization)
            .expect_err("missing jump target rejected");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("jump target `b99`"))
        );
    }

    #[test]
    fn fused_compare_needs_the_current_local_flags_producer() {
        use crate::mir6502::ir::{MirCond, MirFlagTest, MirOpRef};

        let compare = MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(7),
            width: MirWidth::Byte,
            signed: false,
        };
        let load = MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 1,
            width: MirWidth::Byte,
        };
        let check = |ops, owner, op_index, flag_test| {
            let branch = MirTerminator::Branch {
                cond: MirCond::FusedCompare {
                    producer: MirOpRef { block: MirBlockId(owner), op_index },
                    flag_test,
                },
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            };
            let program = program_with_routines(vec![routine(
                RoutineId(0), "Main", vec![
                    block_with_ops(MirBlockId(0), "test", ops, branch),
                    block_with_ops(MirBlockId(1), "yes", vec![compare.clone()], MirTerminator::Return),
                    block(MirBlockId(2), "no", MirTerminator::Return),
                ],
            )]);
            verify_program(&program, MirPhase::PreEmission)
        };
        let mut boolean = compare.clone();
        if let MirOp::Compare { dst, .. } = &mut boolean {
            *dst = MirCondDest::Temp(MirTempId(0));
        }
        use MirFlagTest::{CClear, VSet, ZClear};
        check(vec![load.clone(), compare.clone()], 0, 1, ZClear).unwrap();
        // A load preserves C but replaces Z. A second compare replaces both.
        check(vec![compare.clone(), load.clone()], 0, 0, CClear).unwrap();
        for (ops, owner, index, test, reason) in [
            (vec![compare.clone()], 1, 0, CClear, "own block"),
            (vec![compare.clone()], 9, 0, CClear, "own block"),
            (vec![compare.clone()], 0, 1, CClear, "out of bounds"),
            (vec![load.clone(), compare.clone()], 0, 0, CClear, "flags destination"),
            (vec![boolean], 0, 0, CClear, "flags destination"),
            (vec![compare.clone()], 0, 0, VSet, "does not define"),
            (vec![compare.clone(), load], 0, 0, ZClear, "overwritten"),
            (vec![compare.clone(), compare.clone()], 0, 0, CClear, "overwritten"),
        ] {
            let diagnostics = check(ops, owner, index, test).unwrap_err();
            assert!(diagnostics.iter().any(|d| d.message.contains("fused compare")
                && d.message.contains(reason)), "{diagnostics:?}");
        }
    }

    #[test]
    fn fused_compare_recognizes_indexed_and_indirect_comparisons() {
        use crate::mir6502::ir::{MirFlagTest, MirOpRef};
        let pair = |lo| MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(lo),
        });
        let producer = MirOpRef { block: MirBlockId(0), op_index: 0 };
        for op in [
            MirOp::CompareDirectIndexedBytes {
                dst: MirCondDest::Flags, op: MirCompareOp::Lt, index: MirReg::X,
                left: MirMem::Absolute(0x8000), right: MirMem::Absolute(0x8001), signed: false,
            },
            MirOp::CompareIndirectBytes {
                dst: MirCondDest::Flags, op: MirCompareOp::Lt,
                left: pair(0xAC), right: pair(0xAE), offset: 0, signed: false,
            },
            MirOp::CompareIndirectWords {
                dst: MirCondDest::Flags, op: MirCompareOp::Lt,
                left: pair(0xAC), right: pair(0xAE), offset: 0, signed: false,
            },
        ] {
            let block = block_with_ops(producer.block, "test", vec![op], MirTerminator::Return);
            check_fused_compare(&block, producer, &MirFlagTest::CSet).unwrap();
        }
    }

    #[test]
    fn rejects_missing_branch_target() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block(
                MirBlockId(0),
                "bb0",
                MirTerminator::Branch {
                    cond: crate::mir6502::MirCond::Deferred,
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreMaterialization)
            .expect_err("missing branch target rejected");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("branch then target `b1`"))
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("branch else target `b2`"))
        );
    }

    #[test]
    fn rejects_block_argument_arity_mismatch() {
        let mut main = routine(
            RoutineId(0),
            "Main",
            vec![
                block(
                    MirBlockId(0),
                    "entry",
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
                ),
                block(MirBlockId(1), "join", MirTerminator::Return),
            ],
        );
        main.temps.push(MirTemp { id: MirTempId(0) });
        main.blocks[1].params.push(crate::mir6502::MirBlockParam {
            dest: MirTempId(0),
            width: MirWidth::Byte,
        });

        let diagnostics = verify_program(
            &program_with_routines(vec![main]),
            MirPhase::PreMaterialization,
        )
        .expect_err("missing block argument rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("supplies 0 argument(s), expected 1")
        }));
    }

    #[test]
    fn rejects_block_argument_width_mismatch() {
        let mut main = routine(
            RoutineId(0),
            "Main",
            vec![
                block(
                    MirBlockId(0),
                    "entry",
                    MirTerminator::Jump(MirEdge {
                        target: MirBlockId(1),
                        args: vec![crate::mir6502::MirEdgeArg {
                            value: MirValue::ConstU16(1),
                            width: MirWidth::Word,
                        }],
                    }),
                ),
                block(MirBlockId(1), "join", MirTerminator::Return),
            ],
        );
        main.temps.push(MirTemp { id: MirTempId(0) });
        main.blocks[1].params.push(crate::mir6502::MirBlockParam {
            dest: MirTempId(0),
            width: MirWidth::Byte,
        });

        let diagnostics = verify_program(
            &program_with_routines(vec![main]),
            MirPhase::PreMaterialization,
        )
        .expect_err("mismatched block argument width rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("argument 0 width does not match target parameter")
        }));
    }

    #[test]
    fn rejects_block_parameters_without_predecessor_contribution() {
        let mut main = routine(
            RoutineId(0),
            "Main",
            vec![block(MirBlockId(0), "entry", MirTerminator::Return)],
        );
        main.temps.push(MirTemp { id: MirTempId(0) });
        main.blocks[0].params.push(crate::mir6502::MirBlockParam {
            dest: MirTempId(0),
            width: MirWidth::Byte,
        });

        let diagnostics = verify_program(
            &program_with_routines(vec![main]),
            MirPhase::PreMaterialization,
        )
        .expect_err("orphan block parameter rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("require at least one predecessor contribution")
        }));
    }

    #[test]
    fn rejects_unknown_static_address() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::Load {
                    dst: MirDef::Reg(crate::mir6502::MirReg::A),
                    src: MirAddr::Direct(MirMem::Static {
                        id: SymbolId(99),
                        offset: 0,
                    }),
                    width: MirWidth::Byte,
                }],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreMaterialization)
            .expect_err("unknown static rejected");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("static storage `s99`"))
        );
    }

    #[test]
    fn aggregate_copy_is_pre_materialization_only() {
        let copy = MirOp::CopyBytes {
            destination: MirAddr::Direct(MirMem::Absolute(0x3000)),
            source: MirAddr::Direct(MirMem::Absolute(0x3100)),
            size: 12,
            destination_volatile: false,
            source_volatile: false,
        };
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![copy],
                MirTerminator::Return,
            )],
        )]);

        verify_program(&program, MirPhase::PreMaterialization)
            .expect("pre-materialization aggregate copy is valid");
        for phase in [
            MirPhase::PostMaterialization,
            MirPhase::PostHome,
            MirPhase::PreEmission,
        ] {
            let diagnostics = verify_program(&program, phase)
                .expect_err("aggregate copy must not survive target selection");
            assert!(diagnostics.iter().any(|diagnostic| {
                diagnostic
                    .message
                    .contains("aggregate copy must be selected before materialized MIR")
            }));
        }
    }

    #[test]
    fn aggregate_copy_rejects_zero_and_overflowing_extents() {
        for (source, size, message) in [
            (
                MirAddr::Direct(MirMem::Absolute(0x3000)),
                0,
                "aggregate copy extent must be nonzero",
            ),
            (
                MirAddr::Direct(MirMem::Absolute(0xffff)),
                2,
                "aggregate copy source offset plus extent exceeds 16-bit address space",
            ),
        ] {
            let program = program_with_routines(vec![routine(
                RoutineId(0),
                "Main",
                vec![block_with_ops(
                    MirBlockId(0),
                    "bb0",
                    vec![MirOp::CopyBytes {
                        destination: MirAddr::Direct(MirMem::Absolute(0x3200)),
                        source,
                        size,
                        destination_volatile: false,
                        source_volatile: false,
                    }],
                    MirTerminator::Return,
                )],
            )]);
            let diagnostics = verify_program(&program, MirPhase::PreMaterialization)
                .expect_err("invalid aggregate extent rejected");
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(message))
            );
        }
    }

    #[test]
    fn accepts_direct_absolute_address() {
        let mut main = routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![
                    MirOp::Load {
                        dst: MirDef::Reg(crate::mir6502::MirReg::A),
                        src: MirAddr::Direct(MirMem::Absolute(0x3000)),
                        width: MirWidth::Byte,
                    },
                    MirOp::Move {
                        dst: MirDef::VTemp(MirTempId(0)),
                        src: MirValue::Def(MirDef::Reg(crate::mir6502::MirReg::A)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            )],
        );
        main.temps.push(MirTemp { id: MirTempId(0) });
        let program = program_with_routines(vec![main]);

        assert!(verify_program(&program, MirPhase::PreMaterialization).is_ok());
    }

    #[test]
    fn post_home_phase_rejects_surviving_virtual_temp() {
        let mut main = routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::LoadImm {
                    dst: MirDef::VTemp(MirTempId(0)),
                    value: 1,
                    width: MirWidth::Byte,
                }],
                MirTerminator::Return,
            )],
        );
        main.temps.push(MirTemp { id: MirTempId(0) });
        let program = program_with_routines(vec![main]);

        assert!(verify_program(&program, MirPhase::PostMaterialization).is_ok());
        let diagnostics = verify_program(&program, MirPhase::PostHome)
            .expect_err("post-home phase rejects virtual temps");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("post-home MIR cannot contain virtual temp `v0`")
        }));
    }

    #[test]
    fn rejects_deferred_runtime_helper_target_before_emission() {
        let mut program = program_with_routines(Vec::new());
        program.runtime_helpers.push(MirRuntimeHelperDecl {
            binding: None,
            additional_results: Vec::new(),
            helper: MirRuntimeHelper::Mul,
            target: MirRuntimeHelperTarget::Deferred,
            abi: super::super::materialize::helper_abi_for(MirRuntimeHelper::Mul),
            effects: super::super::materialize::helper_effects(&MirRuntimeHelper::Mul),
        });

        assert!(verify_program(&program, MirPhase::PreMaterialization).is_ok());
        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("deferred helper target rejected before emission");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("deferred runtime helper"))
        );
    }

    #[test]
    fn rejects_unspecified_add_sub_carry_before_emission() {
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::Binary {
                    op: MirBinaryOp::Add,
                    dst: MirDef::Reg(crate::mir6502::MirReg::A),
                    left: MirValue::Def(MirDef::Reg(crate::mir6502::MirReg::A)),
                    right: MirValue::ConstU8(1),
                    width: MirWidth::Byte,
                    carry_in: None,
                    carry_out: crate::mir6502::MirCarryOut::Ignore,
                }],
                MirTerminator::Return,
            )],
        )]);

        assert!(verify_program(&program, MirPhase::PreMaterialization).is_ok());
        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("unspecified add/sub carry rejected before emission");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("pre-emission add/sub cannot have unspecified carry_in")
        }));
    }

    #[test]
    fn rejects_explicit_clear_or_set_carry_for_byte_shifts() {
        for carry_in in [MirCarryIn::Clear, MirCarryIn::Set] {
            let program = program_with_routines(vec![routine(
                RoutineId(0),
                "Main",
                vec![block_with_ops(
                    MirBlockId(0),
                    "bb0",
                    vec![MirOp::Binary {
                        op: MirBinaryOp::Rsh,
                        dst: MirDef::Reg(crate::mir6502::MirReg::A),
                        left: MirValue::Def(MirDef::Reg(crate::mir6502::MirReg::A)),
                        right: MirValue::ConstU8(1),
                        width: MirWidth::Byte,
                        carry_in: Some(carry_in),
                        carry_out: crate::mir6502::MirCarryOut::Ignore,
                    }],
                    MirTerminator::Return,
                )],
            )]);

            assert!(verify_program(&program, MirPhase::PreMaterialization).is_ok());
            let diagnostics = verify_program(&program, MirPhase::PreEmission)
                .expect_err("clear/set shift carry rejected before emission");
            assert!(diagnostics.iter().any(|diagnostic| {
                diagnostic
                    .message
                    .contains("byte shifts may only use carry_in=FromPrevious")
            }));
        }
    }

    #[test]
    fn rejects_noncanonical_action_call_shadow_home() {
        let shadow = MirArgHome::FixedZeroPage(MirFixedZpSlot(0xa0));
        let primary = MirArgHome::Reg(MirReg::A);
        let call = MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![shadow.clone(), primary.clone()],
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![
                MirCallArg {
                    value: MirValue::ConstU8(0x12),
                    width: MirWidth::Byte,
                    home: shadow,
                },
                MirCallArg {
                    value: MirValue::ConstU8(0x12),
                    width: MirWidth::Byte,
                    home: primary,
                },
            ],
            result: None,
            effects: MirEffects::default(),
        };
        let program = program_with_routines(vec![
            routine(
                RoutineId(0),
                "Main",
                vec![block_with_ops(
                    MirBlockId(0),
                    "bb0",
                    vec![call],
                    MirTerminator::Return,
                )],
            ),
            routine(
                RoutineId(1),
                "Capture",
                vec![block(MirBlockId(0), "bb0", MirTerminator::Return)],
            ),
        ]);

        let diagnostics = verify_program(&program, MirPhase::PreMaterialization)
            .expect_err("caller-side A0 shadow rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains(
                "call argument 0 does not use the canonical Action ABI home at byte offset 0",
            )
        }));
    }

    #[test]
    fn rejects_scaled_y_access_without_matching_materialization() {
        let pair = MirPointerPair::Fixed {
            lo: crate::mir6502::MirFixedZpSlot(0xac),
        };
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::LoadIndirect {
                    dst: MirDef::Reg(MirReg::A),
                    consumer: MirAddressConsumer::ScaledIndirectIndexedY(pair),
                    offset: 0,
                }],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("unprepared scaled-Y access rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("scaled-Y access at op #0 has no active matching index")
        }));
    }

    #[test]
    fn rejects_paged_y_access_beyond_selected_byte() {
        let pair = MirPointerPair::Fixed {
            lo: crate::mir6502::MirFixedZpSlot(0xac),
        };
        let consumer = MirAddressConsumer::PagedIndirectIndexedY(pair);
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![
                    MirOp::MaterializeIndexedAddress {
                        consumer,
                        base: MirValue::ConstU16(0x4081),
                        index: MirValue::ConstU16(0x0102),
                        scale: 1,
                    },
                    MirOp::LoadIndirect {
                        dst: MirDef::Reg(MirReg::A),
                        consumer,
                        offset: 1,
                    },
                ],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("paged-Y offsets beyond the selected byte are rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("paged-Y access at op #1 uses unsupported byte offset 1")
        }));
    }

    #[test]
    fn rejects_scaled_paged_y_materialization() {
        let consumer = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
            lo: crate::mir6502::MirFixedZpSlot(0xac),
        });
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![MirOp::MaterializeIndexedAddress {
                    consumer,
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::ConstU16(3),
                    scale: 2,
                }],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("paged-Y materialization is restricted to byte indexing");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("paged-Y address materialization requires scale one")
        }));
    }

    #[test]
    fn scale_three_address_requires_immediate_base_byte_index_and_complete_pair() {
        let pair = MirPointerPair::Fixed {
            lo: crate::mir6502::MirFixedZpSlot(0xAC),
        };
        for (base, index, consumer, scale, accepted) in [
            (
                MirValue::ConstU16(0x50FF),
                MirValue::ConstU8(255),
                MirAddressConsumer::IndirectIndexedY(pair),
                3,
                true,
            ),
            (
                MirValue::ConstU16(0x50FF),
                MirValue::ConstU16(256),
                MirAddressConsumer::IndirectIndexedY(pair),
                3,
                false,
            ),
            (
                MirValue::Word {
                    lo: Box::new(MirValue::PointerCell(MirMem::Absolute(0x600))),
                    hi: Box::new(MirValue::ConstU8(0x50)),
                },
                MirValue::ConstU8(1),
                MirAddressConsumer::IndirectIndexedY(pair),
                3,
                false,
            ),
            (
                MirValue::ConstU16(0x50FF),
                MirValue::ConstU8(1),
                MirAddressConsumer::PagedIndirectIndexedY(pair),
                3,
                false,
            ),
            (
                MirValue::ConstU16(0x50FF),
                MirValue::ConstU8(1),
                MirAddressConsumer::ScaledIndirectIndexedY(pair),
                3,
                false,
            ),
            (
                MirValue::ConstU16(0x50FF),
                MirValue::ConstU8(1),
                MirAddressConsumer::IndirectIndexedY(pair),
                4,
                false,
            ),
        ] {
            let program = program_with_routines(vec![routine(
                RoutineId(0),
                "Main",
                vec![block_with_ops(
                    MirBlockId(0),
                    "bb0",
                    vec![MirOp::MaterializeIndexedAddress {
                        consumer,
                        base,
                        index,
                        scale,
                    }],
                    MirTerminator::Return,
                )],
            )]);
            let result = verify_program(&program, MirPhase::PreEmission);
            assert_eq!(result.is_ok(), accepted, "{program:?}: {result:?}");
        }
    }

    #[test]
    fn accepts_scaled_y_high_then_low_access() {
        let pair = MirPointerPair::Fixed {
            lo: crate::mir6502::MirFixedZpSlot(0xac),
        };
        let consumer = MirAddressConsumer::ScaledIndirectIndexedY(pair);
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![
                    MirOp::MaterializeIndexedAddress {
                        consumer,
                        base: MirValue::ConstU16(0x4000),
                        index: MirValue::ConstU8(3),
                        scale: 2,
                    },
                    MirOp::LoadIndirect {
                        dst: MirDef::Reg(MirReg::A),
                        consumer,
                        offset: 1,
                    },
                    MirOp::LoadIndirect {
                        dst: MirDef::Reg(MirReg::A),
                        consumer,
                        offset: 0,
                    },
                ],
                MirTerminator::Return,
            )],
        )]);

        verify_program(&program, MirPhase::PreEmission)
            .expect("scaled-Y word lanes may be read high-first");
    }

    #[test]
    fn accepts_stored_word_index_in_address_advance() {
        let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xac),
        });
        let program = program_with_routines(vec![routine(
            RoutineId(0), "Main", vec![block_with_ops(
                MirBlockId(0), "bb0", vec![
                    MirOp::MaterializeAddress { consumer, value: MirValue::ConstU16(0x4000) },
                    MirOp::AdvanceAddress {
                        consumer,
                        index: MirValue::Word {
                            lo: Box::new(MirValue::PointerCell(MirMem::Absolute(0x0600))),
                            hi: Box::new(MirValue::PointerCell(MirMem::Absolute(0x0601))),
                        },
                        scale: 6,
                    },
                    MirOp::LoadIndirect { consumer, dst: MirDef::Reg(MirReg::A), offset: 0 },
                ], MirTerminator::Return,
            )],
        )]);
        verify_program(&program, MirPhase::PreEmission).expect("address selector consumes stored index lanes");
    }

    #[test]
    fn rejects_unmaterialized_wide_indirect_y_offset() {
        let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xac),
        });
        for access in [
            MirOp::LoadIndirect { consumer, dst: MirDef::Reg(MirReg::A), offset: 256 },
            MirOp::StoreIndirect { consumer, src: MirValue::ConstU8(1), offset: 256 },
        ] {
            let program = program_with_routines(vec![routine(
                RoutineId(0), "Main", vec![block_with_ops(
                    MirBlockId(0), "bb0", vec![access], MirTerminator::Return,
                )],
            )]);
            let diagnostics = verify_program(&program, MirPhase::PreEmission).unwrap_err();
            assert!(diagnostics.iter().any(|diagnostic| diagnostic.message.contains("advance the pointer first")));
        }
    }

    #[test]
    fn rejects_scaled_y_access_beyond_word_lanes() {
        let pair = MirPointerPair::Fixed {
            lo: crate::mir6502::MirFixedZpSlot(0xac),
        };
        let consumer = MirAddressConsumer::ScaledIndirectIndexedY(pair);
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![
                    MirOp::MaterializeIndexedAddress {
                        consumer,
                        base: MirValue::ConstU16(0x4000),
                        index: MirValue::ConstU8(3),
                        scale: 2,
                    },
                    MirOp::LoadIndirect {
                        dst: MirDef::Reg(MirReg::A),
                        consumer,
                        offset: 2,
                    },
                ],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("scaled-Y offsets beyond the word lanes are rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("scaled-Y access at op #1 uses unsupported byte offset 2")
        }));
    }

    #[test]
    fn rejects_scaled_y_store_that_moves_offset_backward() {
        let pair = MirPointerPair::Fixed {
            lo: crate::mir6502::MirFixedZpSlot(0xac),
        };
        let consumer = MirAddressConsumer::ScaledIndirectIndexedY(pair);
        let program = program_with_routines(vec![routine(
            RoutineId(0),
            "Main",
            vec![block_with_ops(
                MirBlockId(0),
                "bb0",
                vec![
                    MirOp::MaterializeIndexedAddress {
                        consumer,
                        base: MirValue::ConstU16(0x4000),
                        index: MirValue::ConstU8(3),
                        scale: 2,
                    },
                    MirOp::StoreIndirect {
                        consumer,
                        src: MirValue::ConstU8(1),
                        offset: 1,
                    },
                    MirOp::StoreIndirect {
                        consumer,
                        src: MirValue::ConstU8(2),
                        offset: 0,
                    },
                ],
                MirTerminator::Return,
            )],
        )]);

        let diagnostics = verify_program(&program, MirPhase::PreEmission)
            .expect_err("backward scaled-Y stores are rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("scaled-Y store at op #2 moves backward from offset 1 to 0")
        }));
    }

    #[test]
    fn rejects_invalid_storage_sizes_and_initializer_coverage() {
        let mut routine = routine(
            RoutineId(0),
            "Main",
            vec![block(MirBlockId(0), "bb0", MirTerminator::Return)],
        );
        routine.frame.params.push(MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: crate::mir6502::MirStorageId(0),
            name: Some("wide".to_string()),
            storage: crate::mir6502::MirStorageClass::Scalar,
            storage_size: 6,
            scalar_width: None,
            base: MirStorageBase::Param(ParamId(0)),
            offset: 0,
            mutable: true,
            init: None,
        });
        routine.frame.locals.push(MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: crate::mir6502::MirStorageId(0),
            name: Some("base".to_string()),
            storage: crate::mir6502::MirStorageClass::Record,
            storage_size: 4,
            scalar_width: None,
            base: MirStorageBase::Local(LocalId(0)),
            offset: 0,
            mutable: true,
            init: Some(MirStorageInit::ZeroFill {
                bytes: 3,
                mutable: true,
                section: "local".to_string(),
            }),
        });
        routine.frame.locals.push(MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: crate::mir6502::MirStorageId(1),
            name: Some("undersized".to_string()),
            storage: crate::mir6502::MirStorageClass::Scalar,
            storage_size: 1,
            scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::Local(LocalId(1)),
            offset: 0,
            mutable: true,
            init: None,
        });

        let diagnostics = verify_program(
            &program_with_routines(vec![routine]),
            MirPhase::PreMaterialization,
        )
        .expect_err("invalid frame storage must be rejected");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("parameter storage `p0` has no byte/word ABI width")
        }));
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("initializer covers 3 byte(s), expected at least 4")
        }));
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("storage `l1` size 1 is smaller than its 2-byte scalar width")
        }));
    }

    #[test]
    fn computed_addresses_require_captured_inputs_and_a_complete_prehome_word() {
        let op = MirOp::ComputeAddress {
            dst: MirDef::VTemp(MirTempId(0)), base: MirValue::ConstU16(0xFFF0),
            index: Some(MirValue::ConstU16(257)), elem_size: 256, offset: 38,
        };
        let mut r = routine(RoutineId(0), "Main", vec![block_with_ops(
            MirBlockId(0), "bb0", vec![op], MirTerminator::Return)]);
        r.temps.push(MirTemp { id: MirTempId(0) });
        let p = program_with_routines(vec![r]);
        assert!(verify_program(&p, MirPhase::PreMaterialization).is_ok());
        for phase in [MirPhase::PostMaterialization, MirPhase::PreEmission] {
            assert!(verify_program(&p, phase).unwrap_err().iter().any(|d|
                d.message.contains("complete virtual word")));
        }
        let mut bad = p.clone();
        let MirOp::ComputeAddress { base, .. } = &mut bad.routines[0].blocks[0].ops[0] else { unreachable!() };
        *base = MirValue::Word { lo: Box::new(MirValue::PointerCell(MirMem::Absolute(0x600))), hi: Box::new(MirValue::ConstU8(0)) };
        assert!(verify_program(&bad, MirPhase::PreMaterialization).unwrap_err().iter().any(|d|
            d.message.contains("captured values")));
        let MirOp::ComputeAddress { dst, .. } = &mut bad.routines[0].blocks[0].ops[0] else { unreachable!() };
        *dst = MirDef::VTempByte { id: MirTempId(0), byte: 0 };
        assert!(verify_program(&bad, MirPhase::PreMaterialization).unwrap_err().iter().any(|d|
            d.message.contains("complete virtual word")));
    }

    fn program_with_routines(routines: Vec<MirRoutine>) -> MirProgram {
        MirProgram {
            statics: Vec::<MirStatic>::new(),
            globals: Vec::<MirGlobal>::new(),
            routines,
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::<MirRuntimeHelperDecl>::new(),
        }
    }

    fn routine(id: RoutineId, name: &str, blocks: Vec<MirBlock>) -> MirRoutine {
        MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id,
            name: name.to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks,
            effects: MirEffects::default(),
        }
    }

    fn block(id: MirBlockId, label: &str, terminator: MirTerminator) -> MirBlock {
        block_with_ops(id, label, Vec::new(), terminator)
    }

    fn block_with_ops(
        id: MirBlockId,
        label: &str,
        ops: Vec<MirOp>,
        terminator: MirTerminator,
    ) -> MirBlock {
        MirBlock {
            id,
            label: label.to_string(),
            params: Vec::new(),
            ops,
            terminator,
        }
    }
}
