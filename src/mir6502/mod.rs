mod abi;
mod analysis;
mod branch_sharing;
mod byte_products;
mod call_plan;
mod checked_results;
mod classify;
mod diagnostics;
mod emit;
mod goal;
mod interfaces;
mod card_output;
mod ir;
mod lower;
mod loop_layout;
mod late_cleanup;
mod late_rewrite;
use late_rewrite::RewriteInput;
mod materialize;
mod outline;
mod passes;
mod parameter_homes;
mod preparation;
mod selection;
mod pre_emission;
use pre_emission::{LateProgram, PreEmission};
mod printer;
mod rewrite;
mod runtime;
mod row_address;
mod sargs;
mod runtime_contracts;
pub mod trace;
pub(crate) mod standalone;
mod verify;

pub use diagnostics::MirDiagnostic;
pub use ir::{
    MirAbiIntegerWidth, MirAddr, MirAddressConsumer, MirArgHome, MirAtariFppService, MirBinaryOp, MirBlock, MirBlockId,
    MirBlockParam, MirCallAbi, MirCallArg, MirCallResult, MirCallTarget, MirCarryIn, MirCarryOut,
    MirCompareOp, MirCond, MirCondDest, MirDataImage, MirDataRelocation, MirDataRelocationKind,
    MirDataRelocationTarget, MirDef, MirDirectParamAbi, MirDirectResultAbi, MirEdge, MirEdgeArg, MirEffects, MirFixedZpSlot, MirFlag,
    MirFlagTest, MirFrame, MirGlobal, MirGlobalBacking, MirLabel, MirMachineBlockId, MirMem,
    MirMemoryEffect, MirMemoryRegion, MirMemoryRegionKind, MirOp, MirOpRef, MirPhase, MirWordLowInput,
    MirParamBinding, MirParamHome, MirParamLane, MirParamHandoff, MirLocalBinding, MirLocalHome,
    MirPointerPair, MirProgram, MirReg, MirRegisterSet, MirResultHome, MirRoutine, MirRoutineAbi,
    MirMulFactor, MirRuntimeHelper, MirRuntimeHelperDecl, MirRuntimeHelperTarget, MirSpillId, MirStatic,
    MirStoragePurpose, MirStorageBase, MirStorageClass, MirStorageId, MirStorageSlot, MirTemp, MirTempId,
    MirTerminator, MirUnaryOp, MirUpdateOp, MirValue, MirWidth, MirZpAllocation, MirZpSlot,
    RoutineId,
};
pub use passes::{Mir6502Config, MirPeepholeReportMode};

use std::collections::BTreeSet;

use crate::backend::{BackendLoweringError, NirBackend, VerifiedNir};
use crate::nir::NirProgram;
use crate::target::TargetId;

#[derive(Debug, Default, Clone, Copy)]
pub struct Mir6502Backend;

impl NirBackend for Mir6502Backend {
    type Output = MirProgram;
    type Diagnostic = MirDiagnostic;

    fn supports_target(&self, target: TargetId) -> bool {
        target == TargetId::Atari6502
    }

    fn lower(&self, input: VerifiedNir<'_>) -> Result<Self::Output, Vec<Self::Diagnostic>> {
        if !self.supports_target(input.target()) {
            return Err(vec![MirDiagnostic {
                routine: None,
                block: None,
                message: format!("MIR6502 cannot lower target `{}`", input.target()),
            }]);
        }
        lower::lower_program(input)
    }
}

pub fn lower_program(nir: &NirProgram) -> Result<MirProgram, Vec<MirDiagnostic>> {
    match crate::backend::lower_program(&Mir6502Backend, nir) {
        Ok(program) => Ok(program),
        Err(BackendLoweringError::InvalidNir(diagnostics)) => Err(diagnostics
            .into_iter()
            .map(|diagnostic| MirDiagnostic {
                routine: diagnostic.routine,
                block: diagnostic.block,
                message: format!("NIR verification failed: {}", diagnostic.message),
            })
            .collect()),
        Err(BackendLoweringError::UnsupportedTarget(target)) => Err(vec![MirDiagnostic {
            routine: None,
            block: None,
            message: format!("MIR6502 cannot lower target `{target}`"),
        }]),
        Err(BackendLoweringError::Backend(diagnostics)) => Err(diagnostics),
    }
}

/// Inspect the same logical input selected for configured emission.
pub(crate) fn lower_configured(
    nir: &NirProgram, config: &Mir6502Config, runtime: crate::runtime::Runtime,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    let selected = checked_results::select(nir, config, runtime, &trace::Trace::disabled())?;
    lower_program(selected.as_ref().unwrap_or(nir))
}

pub fn lower_verified(input: VerifiedNir<'_>) -> Result<MirProgram, Vec<MirDiagnostic>> {
    match crate::backend::lower_verified(&Mir6502Backend, input) {
        Ok(program) => Ok(program),
        Err(BackendLoweringError::UnsupportedTarget(target)) => Err(vec![MirDiagnostic {
            routine: None,
            block: None,
            message: format!("MIR6502 cannot lower target `{target}`"),
        }]),
        Err(BackendLoweringError::Backend(diagnostics)) => Err(diagnostics),
        Err(BackendLoweringError::InvalidNir(_)) => {
            unreachable!("a VerifiedNir token cannot contain unverified NIR")
        }
    }
}

#[doc(hidden)]
pub fn generate_embedded_sys_link_manifest() -> Result<String, Vec<MirDiagnostic>> {
    standalone::generate_resident_link_manifest()
}

pub fn verify_program(program: &MirProgram, phase: MirPhase) -> Result<(), Vec<MirDiagnostic>> {
    verify::verify_program(program, phase)
}

/// Check origin-dependent home proofs against the layout used for emission.
pub fn verify_program_at_origin(program: &MirProgram, phase: MirPhase, origin: u16) -> Result<(), Vec<MirDiagnostic>> {
    verify::verify_program_at_origin(program, phase, origin)
}

pub fn materialize_program(
    program: MirProgram,
    config: &Mir6502Config,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    materialize_program_with_origin(program, config, crate::codegen::CODE_ORIGIN)
}

pub fn materialize_program_with_origin(
    program: MirProgram,
    config: &Mir6502Config,
    origin: u16,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    materialize_program_with_origin_and_runtime(
        program,
        config,
        origin,
        crate::runtime::Runtime::ActionCart,
    )
}

#[allow(dead_code)]
pub fn materialize_program_with_origin_and_runtime(
    program: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    materialize_program_with_origin_and_runtime_traced(program, config, origin, runtime, &crate::mir6502::trace::Trace::disabled())
}

fn materialize_program_with_origin_and_runtime_traced(
    program: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirProgram, Vec<MirDiagnostic>> {
    let trace = &trace.for_runtime(runtime);
    byte_products::select(
        program, config, trace,
        |program, config, capture| {
            let mut core = None;
            let program = materialize_program_with_origin_and_runtime_preserving(
                program, config, origin, runtime, trace,
                &mut late_cleanup::preservation::Preservation::new(config.enable_peepholes && config.enable_sargs_specialization),
                capture.then_some(&mut core),
            )?;
            Ok((program.into_program(), core))
        },
        |core| &core.checkpoint.input.program,
        |core, _, config, changed| {
            let input = core.product_input(changed.unwrap_or(&core.checkpoint.input.program), config);
            let resolved = preparation::resume_resolved(core.prefix.clone(), input, origin, runtime, &trace.for_core("core_entry_product"), true)?;
            let mut preservation = late_cleanup::preservation::Preservation::new(config.enable_peepholes && config.enable_sargs_specialization);
            preservation.counters = core.counters.clone();
            finish_materialization(
                resolved, config, origin, runtime, trace,
                &mut preservation, &core.staging_routines,
            ).map(LateProgram::into_program)
        },
        |program| program,
        |program| PreEmission::new(program, origin).image_size(runtime, trace),
        |program, check| {
            let input = PreEmission::new(program, origin);
            let view = input.measure(trace).ok_or("missing layout")?;
            check.prove(program, &view.protected_memory(&[program], trace), trace)
        },
    )
}

fn materialize_program_with_origin_and_runtime_preserving(
    program: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &crate::mir6502::trace::Trace,
    preservation: &mut late_cleanup::preservation::Preservation,
    selected_core: Option<&mut Option<preparation::SelectedCore>>,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    let (baseline, staging) = select_materialized_core(
        program, config, origin, runtime, trace, preservation, selected_core)?;
    finish_materialization(baseline, config, origin, runtime, trace, preservation, &staging)
}

fn select_materialized_core(
    program: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &crate::mir6502::trace::Trace,
    preservation: &mut late_cleanup::preservation::Preservation,
    selected_core: Option<&mut Option<preparation::SelectedCore>>,
) -> Result<(MirProgram, BTreeSet<RoutineId>), Vec<MirDiagnostic>> {
    verify::verify_program(&program, MirPhase::PreMaterialization)
        .map_err(|diagnostics| phase_diagnostics("pre-materialization", diagnostics))?;
    let dependencies = |program: &MirProgram, preservation: &mut late_cleanup::preservation::Preservation| {
        if config.enable_peepholes && config.enable_pointer_loop_retention {
            preservation.counters = analysis::counted_loops::rotated::CounterHomes::collect(program).for_runtime(runtime);
        }
        if config.enable_peepholes && config.enable_argument_staging_reduction {
            materialize::argument_staging::eligible_routines_traced(program, trace)
        } else {
            BTreeSet::new()
        }
    };
    let original = (!trace.ordered()).then(|| dependencies(&program, preservation));
    let mut program = program;
    let inline_census = (config.enable_peepholes && config.enable_small_leaf_inlining)
        .then(|| analysis::leaf_routines::analyze(&program));
    let error_vector = runtime_contracts::error::contract(&program, runtime, config);
    interfaces::resolve_interfaces(&mut program, runtime, error_vector, config.integer_card_output)
        .map_err(|diagnostics| phase_diagnostics("runtime interface resolution", diagnostics))?;
    verify::verify_program(&program, MirPhase::PreMaterialization)
        .map_err(|diagnostics| phase_diagnostics("resolved pre-materialization", diagnostics))?;
    runtime_contracts::error::apply(&mut program, runtime, origin, error_vector);
    trace.snapshot("resolved-interfaces", &program);
    let mut materialize_config = config.clone();
    materialize_config.enable_parameter_home_selection &= selected_core.is_some();
    // Keep inlining, home selection and their cost trials identical to the
    // feature-off pipeline. Record reuse is a final transaction over that
    // complete materialized result, with its own final placement/image gate.
    materialize_config.enable_record_base_reuse = false;
    materialize_config.enable_register_copy_forwarding = false;
    materialize_config.enable_pointer_call_retention = false;
    materialize_config.enable_pointer_loop_retention = false;
    materialize_config.enable_pointer_promotion = false;
    materialize_config.select_widening_byte_multiply =
        runtime == crate::runtime::Runtime::Standalone || config.enable_widened_byte_products;
    trace.count("selection_schedules", 1);
    let driver = selection::Driver::new(selection::REUSE && config.enable_peepholes);
    let baseline = if selection::BOUNDED && config.enable_peepholes {
        driver.bounded(&selection::Family::ORDER, inline_census, program, &materialize_config,
            origin, runtime, trace)?
    } else if let Some(census) = inline_census {
        materialize::inlining::materialize_traced(
            &driver,
            program,
            census,
            &materialize_config,
            origin,
            runtime,
            trace,
        )?
    } else {
        driver.after(
            selection::Family::Inline,
            program,
            &materialize_config,
            origin,
            runtime,
            true,
            trace,
        )?
    };
    // Structural edits can remove calls and change counted loop inputs.
    let staging_routines = original.unwrap_or_else(|| {
        dependencies(&baseline.choice.as_ref().unwrap().source, preservation)
    });
    if let Some(selected_core) = selected_core {
        *selected_core = baseline.checkpoint().map(|checkpoint| preparation::SelectedCore {
            prefix: baseline.prefix.clone(),
            checkpoint, staging_routines: staging_routines.clone(), counters: preservation.counters.clone(),
        });
    }
    Ok((baseline.into_program(), staging_routines))
}

fn finish_materialization(
    baseline: MirProgram, config: &Mir6502Config, origin: u16, runtime: crate::runtime::Runtime,
    trace: &trace::Trace, preservation: &mut late_cleanup::preservation::Preservation,
    staging_routines: &BTreeSet<RoutineId>,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    let baseline = begin_materialization(
        LateProgram::new(baseline, origin), config, runtime, trace, preservation, staging_routines,
    )?;
    finish_late_selectors(baseline, config, runtime, trace, preservation)
}

fn begin_materialization(
    baseline: LateProgram, config: &Mir6502Config, runtime: crate::runtime::Runtime,
    trace: &trace::Trace, preservation: &mut late_cleanup::preservation::Preservation,
    staging_routines: &BTreeSet<RoutineId>,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    #[cfg(test)]
    trace.early(|run| run.entries[usize::from(run.binding)][0] += 1);
    trace.count("late_materialization_entries", 1);
    use late_cleanup::preservation::Family;
    use selection::transaction::Edit;
    if !trace.replaying_late() {
        preservation.start_history(trace);
        preservation.begin(baseline.program());
    }
    let baseline = if trace.may_try(Edit::Late(Family::RecordBases)) && config.enable_peepholes && config.enable_record_base_reuse {
        preservation.select_late(config, trace, Family::RecordBases, baseline, |baseline| materialize::record_bases::select_costed_traced(baseline, config, true, &trace.for_edit(Edit::Late(Family::RecordBases))))?
    } else {
        trace.skipped("record-base-reuse", "disabled-or-ineligible");
        baseline
    };
    let baseline = if trace.may_try(Edit::Late(Family::RegisterCopies)) && config.enable_peepholes && config.enable_register_copy_forwarding {
        preservation.select_late(config, trace, Family::RegisterCopies, baseline, |baseline| materialize::register_copies::select_costed_traced(baseline, config, true, &trace.for_edit(Edit::Late(Family::RegisterCopies))))?
    } else {
        trace.skipped("register-copy-forwarding", "disabled-or-ineligible");
        baseline
    };
    let baseline = if trace.may_try(Edit::Late(Family::PointerRetention)) && config.enable_peepholes
        && (config.enable_pointer_call_retention || config.enable_pointer_loop_retention)
    {
        let counters = preservation.counters.clone();
        preservation.select_late(config, trace, Family::PointerRetention, baseline, |baseline| {
            materialize::pointer_retention::select_costed_traced(baseline, config, true, &counters, &trace.for_edit(Edit::Late(Family::PointerRetention)))
        })?
    } else {
        trace.skipped("pointer-retention", "disabled-or-ineligible");
        baseline
    };
    let baseline = if trace.may_try(Edit::Late(Family::PointerPromotion)) && config.enable_peepholes && config.enable_pointer_promotion {
        preservation.select_late(config, trace, Family::PointerPromotion, baseline, |baseline| materialize::pointer_retention::select_promotion_costed_traced(
            baseline, config, true, &trace.for_edit(Edit::Late(Family::PointerPromotion)),
        ))?
    } else {
        trace.skipped("pointer-promotion", "disabled-or-ineligible");
        baseline
    };
    let baseline = if trace.may_try(Edit::Late(Family::ArgumentStaging)) && !staging_routines.is_empty() {
        preservation.select_late(config, trace, Family::ArgumentStaging, baseline, |baseline| materialize::argument_staging::select_costed_traced(
            baseline,
            config,
            runtime,
            &staging_routines,
            &trace.for_edit(Edit::Late(Family::ArgumentStaging)),
        ))?
    } else {
        trace.skipped("argument-staging", "disabled-or-ineligible");
        baseline
    };
    Ok(baseline)
}

fn pointer_followers(
    baseline: LateProgram, config: &Mir6502Config, runtime: crate::runtime::Runtime,
    trace: &trace::Trace, preservation: &mut late_cleanup::preservation::Preservation,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    use late_cleanup::preservation::Family;
    use selection::transaction::Edit;
    let baseline = if trace.may_try(Edit::Late(Family::PointerBytePlusOne)) && config.enable_peepholes && config.enable_pointer_byte_plus_one_fusion {
        preservation.select_late(config, trace, Family::PointerBytePlusOne, baseline, |baseline| materialize::pointer_byte_plus_one::select_costed_traced(
            baseline, config, runtime, &trace.for_edit(Edit::Late(Family::PointerBytePlusOne)),
        ))?
    } else {
        trace.skipped("pointer-byte-plus-one", "disabled-or-ineligible");
        baseline
    };
    let baseline = if trace.may_try(Edit::Late(Family::PointerLoadSharing)) && config.enable_peepholes && config.enable_pointer_load_sharing {
        preservation.select_late(config, trace, Family::PointerLoadSharing, baseline, |baseline| materialize::pointer_load_sharing::select_costed_traced(
            baseline, config, runtime, &trace.for_edit(Edit::Late(Family::PointerLoadSharing)),
        ))?
    } else {
        trace.skipped("pointer-load-sharing", "disabled-or-ineligible");
        baseline
    };
    let baseline = if trace.may_try(Edit::Late(Family::ArgumentXForwarding)) && config.enable_peepholes && config.enable_argument_x_forwarding {
        preservation.select_late(config, trace, Family::ArgumentXForwarding, baseline, |baseline| materialize::argument_staging::select_x_forwarding_costed_traced(
            baseline, config, runtime, &trace.for_edit(Edit::Late(Family::ArgumentXForwarding)),
        ))?
    } else {
        trace.skipped("argument-x-forwarding", "disabled-or-ineligible");
        baseline
    };
    let baseline = if trace.may_try(Edit::Late(Family::WordLoadSharing)) && config.enable_peepholes && config.enable_word_load_sharing {
        preservation.select_late(config, trace, Family::WordLoadSharing, baseline, |baseline| materialize::word_load_sharing::select_costed_traced(
            baseline, config, runtime, &trace.for_edit(Edit::Late(Family::WordLoadSharing)),
        ))?
    } else {
        trace.skipped("word-load-sharing", "disabled-or-ineligible");
        baseline
    };
    Ok(baseline)
}

fn finish_late_selectors(
    baseline: LateProgram, config: &Mir6502Config, runtime: crate::runtime::Runtime,
    trace: &trace::Trace, preservation: &mut late_cleanup::preservation::Preservation,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    use late_cleanup::preservation::Family;
    use selection::transaction::Edit;
    let baseline = pointer_followers(baseline, config, runtime, trace, preservation)?;
    #[cfg(test)]
    if trace.in_pointer_trial() {
        trace.inject_failure("pointer-last")?;
    }
    let baseline = if trace.may_try(Edit::Late(Family::ConstantSelection)) && config.enable_peepholes && config.enable_branchless_constant_selection
        && baseline.program().routines.iter().any(analysis::constant_selection::possible)
    {
        preservation.settle_pointer(baseline.program(), config, baseline.origin(), trace)?;
        preservation.select_late(config, trace, Family::ConstantSelection, baseline, |baseline| {
            materialize::constant_selection::select(baseline, config, &trace.for_edit(Edit::Late(Family::ConstantSelection)))
        })
    } else {
        trace.skipped("constant-selection", "disabled-or-ineligible");
        Ok(baseline)
    }?;
    let baseline = if trace.may_try(Edit::Late(Family::RowAddress)) && config.enable_peepholes && config.enable_row_address
        && baseline.program().routines.iter().any(row_address::possible)
    {
        preservation.settle_pointer(baseline.program(), config, baseline.origin(), trace)?;
        preservation.select_with_history(Family::RowAddress, baseline, |input, history| {
            row_address::select_with_history(input, config, &trace.for_edit(Edit::Late(Family::RowAddress)), history)
        })
    } else {
        Ok(baseline)
    }?;
    if trace.may_try(Edit::Late(Family::SArgs)) && config.enable_peepholes && config.enable_sargs_specialization
        && sargs::possible(baseline.program())
    {
        preservation.settle_pointer(baseline.program(), config, baseline.origin(), trace)?;
        let t = trace.for_edit(Edit::Late(Family::SArgs));
        let selected = preservation.select_with_history(Family::SArgs, baseline, |input, history| {
            sargs::select(input, config, &t, history)
        })?;
        t.retain_measurement(selected.program());
        Ok(selected)
    } else {
        Ok(baseline)
    }
}

#[cfg(test)]
fn materialize_resolved_program_without_address_costing(
    program: MirProgram, config: &Mir6502Config, origin: u16,
    runtime: crate::runtime::Runtime, report: bool,
) -> Result<preparation::PreparedProgram, Vec<MirDiagnostic>> {
    selection::Driver::default().after(selection::Family::Address, program, config, origin,
        runtime, report, &trace::Trace::disabled())
}

pub fn format_program(program: &MirProgram) -> String {
    printer::format_program(program)
}

#[cfg(test)]
fn emit_program(
    mir: &MirProgram,
    emitter: &mut crate::codegen::tracked_emitter::TrackedEmitter,
) -> Result<emit::MirEmissionSummary, Vec<MirDiagnostic>> {
    emit::emit_program(mir, emitter_origin(emitter), emitter)
}

pub fn generate_output(
    nir: &NirProgram,
    origin: u16,
) -> Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    generate_output_with_config(nir, origin, &Mir6502Config::default())
}

pub fn generate_output_with_config(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
) -> Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    generate_output_with_config_and_runtime(
        nir,
        origin,
        config,
        crate::runtime::Runtime::ActionCart,
    )
}

pub fn generate_output_with_config_and_runtime(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
) -> Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    generate_output_impl(nir, origin, config, runtime, &trace::Trace::disabled())
}

/// Generate the identical executable while collecting compilation-local diagnostics.
/// The trace never participates in optimization or owns filesystem paths.
pub fn generate_output_with_trace(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    session: &mut trace::Mir6502Trace,
) -> Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    session.reset();
    let trace = session.context();
    trace.event("compilation", || serde_json::json!({
        "origin": origin, "runtime": format!("{runtime:?}"),
        "config": format!("{config:?}"),
        "nir_identity": trace::identity(&format!("{nir:?}")),
        "nir_optimization": "caller-owned"
    }));
    let result = generate_output_impl(nir, origin, config, runtime, &trace);
    session.finish(&result);
    result
}

// Preparation-only consumers still get a verified program.
#[cfg(test)]
fn prepare_program_for_emission(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
) -> Result<(MirProgram, Option<preparation::Resume>), Vec<MirDiagnostic>> {
    let prepared = prepare_emission_input(nir, lower_program(nir)?, origin, config, runtime, trace)?;
    prepared.0.view().verify_prepared()?;
    Ok((prepared.0.into_program(), prepared.1))
}

// Keep the verified core and everything needed by its late continuation
// together. Only the exact retained input can be used to change homes.
struct EmissionCore {
    program: MirProgram,
    staging: BTreeSet<RoutineId>,
    preservation: late_cleanup::preservation::Preservation,
    core: Option<preparation::SelectedCore>,
    range_source: Option<MirProgram>,
}

fn prepare_emission_core(
    mir: MirProgram, origin: u16, config: &Mir6502Config,
    runtime: crate::runtime::Runtime, trace: &trace::Trace,
) -> Result<EmissionCore, Vec<MirDiagnostic>> {
    trace.bind_routines(&mir);
    trace.snapshot("lowered", &mir);
    let range_source = (config.enable_peepholes && config.enable_pointer_call_retention
        && config.enable_checked_range_pointer_retention && !mir.machine_blocks.is_empty()).then(|| mir.clone());
    let mut preservation = late_cleanup::preservation::Preservation::new(
        config.enable_peepholes && (config.enable_late_private_store_cleanup || config.enable_sargs_specialization || branch_sharing::enabled(config)));
    let mut core = None;
    let (program, staging) = select_materialized_core(
        mir, config, origin, runtime, trace, &mut preservation, Some(&mut core))?;
    #[cfg(test)]
    trace.early(|run| run.boundary(trace, &program, origin, config, core.as_ref()));
    Ok(EmissionCore { program, staging, preservation, core, range_source })
}

fn prepare_emission_input(
    nir: &NirProgram,
    mir: MirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
) -> Result<(LateProgram, Option<preparation::Resume>, Option<std::sync::Arc<outline::Proof>>), Vec<MirDiagnostic>> {
    let EmissionCore { program, staging, mut preservation, core, range_source } =
        prepare_emission_core(mir, origin, config, runtime, trace)?;
    let mir = finish_materialization(program, config, origin, runtime, trace, &mut preservation, &staging)?;
    let mir = finish_emission_preparation(nir, mir, &range_source, config, runtime, trace, &mut preservation)?;
    if core.is_some() {
        trace.retain_late(mir.program(), &preservation);
    }
    let proof = outline::Proof::retain(config, mir.program(), preservation, &range_source);
    Ok((mir, core.map(|core| preparation::Resume { core, range_source }), proof))
}

fn finish_emission_preparation(
    nir: &NirProgram, input: LateProgram, range_source: &Option<MirProgram>,
    config: &Mir6502Config, runtime: crate::runtime::Runtime,
    trace: &trace::Trace, preservation: &mut late_cleanup::preservation::Preservation,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    #[cfg(test)]
    trace.early(|run| run.entries[usize::from(run.binding)][1] += 1);
    trace.count("late_cleanup_entries", 1);
    use selection::transaction::Edit;
    let mir = input.program();
    let address_ranges = range_source.as_ref().filter(|_| materialize::pointer_retention::checked_ranges::has_candidate(mir)).map(|source| {
        analysis::address_ranges::MirAddressRanges::project(nir, source, mir)
    }).transpose()?;
    let checked = Edit::Late(late_cleanup::preservation::Family::CheckedRanges);
    let selected = if let Some(ranges) = &address_ranges && trace.may_try(checked) {
        preservation.settle_pointer(mir, config, input.origin(), trace)?;
        preservation.select(late_cleanup::preservation::Family::CheckedRanges, input, |program|
            materialize::pointer_retention::checked_ranges::select_costed_traced(program, ranges, config, &trace.for_edit(checked)))?
    } else { trace.skipped("checked-range-retention", "feature-gated-or-no-range-candidate"); input };
    let origin = selected.origin();
    let selected = if config.enable_peepholes && config.enable_late_private_store_cleanup && trace.may_try(Edit::Cleanup) {
        late_cleanup::select_for_emission(selected, preservation, address_ranges.as_ref(), config, runtime, &trace.for_edit(Edit::Cleanup))?
    } else {
        trace.skipped("late-private-store-cleanup", "disabled");
        selected
    };
    preservation.settle_pointer(selected.program(), config, origin, trace)?;
    Ok(selected)
}

fn generate_output_impl(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
) -> Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    let selected = checked_results::select(nir, config, runtime, trace)?;
    let nir = selected.as_ref().unwrap_or(nir);
    let selection = option_env!("ACTIONC_MIR6502_SELECTION");
    let initial_zp = matches!(selection, None | Some("pool" | "timing" | "order" | "callee-first"))
        && runtime == crate::runtime::Runtime::Standalone
        && parameter_homes::initial::eligible(nir, config, selection == Some("callee-first"));
    generate_request(nir, origin, config, runtime, &trace.output_request(runtime, initial_zp))
}

fn generate_request(
    nir: &NirProgram, origin: u16, config: &Mir6502Config, runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
) -> Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    let result = run_request(nir, origin, config, runtime, trace);
    if trace.initial_zp && let Err(errors) = &result {
        trace.count("zp_fallbacks", 1);
        trace.event("zp-fallback", || serde_json::json!({"reason": errors.first().map(|e| &e.message)}));
        // Only accounting is shared. Recreate the transaction, form store,
        // rewrite proofs and MIR from the caller's unchanged verified NIR.
        let mut clean = trace.child("zp-fallback", "checked-request");
        if trace.scheduled_size(config.optimization_goal) {
            // A failed size request gets the full ordinary -Os search.
            clean = clean.established();
        } else {
            clean.initial_zp = false;
            clean.transaction = Some(Default::default());
        }
        return run_request(nir, origin, config, runtime, &clean);
    }
    result
}

fn run_request(
    nir: &NirProgram, origin: u16, config: &Mir6502Config, runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
) -> Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    let _validation = late_cleanup::preservation::validation::Report(trace);
    let _census = analysis::known_callees::census::observe(trace);
    let study;
    let config = if trace.policy.procedures() && option_env!("ACTIONC_PROCEDURE_MATRIX") == Some("1") {
        let disabled = std::env::var("ACTIONC_PROCEDURE_DISABLE").unwrap_or_default();
        study = selection::planning::study(config, &disabled);
        trace.event("procedure-study", || serde_json::json!({"disabled":disabled}));
        &study
    } else { config };
    let selected = materialize::direct_aggregate::select(
        lower_program(nir)?, config, trace,
        |input, settings| linked_image(nir, origin, settings, runtime, trace, input),
    )?;
    if let Some(data) = selected.register_reuse {
        trace.event("register-reuse-selection", || data);
    }
    let selected = selected.executable;
    #[cfg(test)]
    trace.early(|run| run.finish(&selected));
    #[cfg(test)]
    if let Some(tx) = &trace.transaction && let Some(run) = &mut *tx.validation.fixed.lock().unwrap() {
        run.selected(&selected.program);
    }
    row_address::inventory(&selected.program, trace);
    sargs::inventory(&selected.program, trace);
    if let Some(tx) = &trace.transaction { tx.work.borrow().finish(&selected.program, trace); }
    trace.select_final_artifact(selected.trace_snapshot);
    selected.output.validate_load_ranges().map_err(|message| vec![MirDiagnostic::routine("load ranges", message)])?;
    Ok(selected.output)
}

struct LinkedImage {
    executable: preparation::Executable,
    placed: bool,
    register_reuse: Option<serde_json::Value>,
}

fn linked_image(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
    input: MirProgram,
) -> Result<LinkedImage, Vec<MirDiagnostic>> {
    let initial = std::cell::OnceCell::new();
    let (selected, placed) = select_lowered_image(nir, origin, config, runtime, trace, input, &initial)?;
    // Sharing and rotation inspect patched instruction paths. Discarded
    // placement and product trials have never needed those bytes.
    #[cfg(test)]
    let placement_id = selected.placement_id;
    let selected = selected.encode(trace, "final-artifact")?;
    // These three grouped edits only relink an already lowered program.
    // Keep the original transaction for the final storage checks below.
    let size = trace.scheduled_size(config.optimization_goal).then(|| trace.established());
    let linked = size.as_ref().unwrap_or(trace);
    // Price loop rotations at the final helper and branch addresses.
    let (selected, outline) = outline::select(selected, nir, config, runtime, linked);
    let (selected, branches) = branch_sharing::select(
        selected, outline.as_ref(), nir, config, runtime, linked,
    );
    let register_reuse = config.enable_register_value_reuse
        .then(|| trace.register_reuse_selection(&selected.program)).flatten();
    let selected = if config.enable_peepholes && config.enable_loop_layout {
        loop_layout::select(
            selected, config.optimization_goal, linked, outline.as_ref().map(|s| s.plan.as_ref()),
            branches.as_ref().map(|s| s.plan.as_ref()), |program, trial| {
                let image = match (&branches, &outline) {
                    (Some(group), _) => group.final_image(outline.as_ref()),
                    (None, Some(plan)) => FinalImage::Outlined(plan),
                    (None, None) => FinalImage::Raw,
                };
                finalize_image(nir, program, origin, runtime, trial, image)
            },
        )
    } else {
        selected
    };
    #[cfg(test)]
    let selected = preparation::Executable { placement_id, ..selected };
    if let Some(frozen) = initial.get() {
        frozen.validate(&selected, origin, trace)?;
        trace.count("zp_verified_images", 1);
    }
    Ok(LinkedImage { executable: selected, placed, register_reuse })
}

#[cfg(test)]
fn select_image(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
) -> Result<preparation::Executable, Vec<MirDiagnostic>> {
    select_lowered_image(nir, origin, config, runtime, trace, lower_program(nir)?, &Default::default()).map(|p| p.0)
}

fn select_lowered_image(
    nir: &NirProgram,
    origin: u16,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
    input: MirProgram,
    initial: &std::cell::OnceCell<parameter_homes::initial::Frozen>,
) -> Result<(preparation::Executable, bool), Vec<MirDiagnostic>> {
    byte_products::select(
        input, config, trace,
        |mir, config, _| {
            if trace.initial_zp {
                let core = prepare_emission_core(mir, origin, config, runtime, trace)?;
                return parameter_homes::initial::choose(nir, core, config, origin, runtime, trace, initial);
            }
            #[cfg(test)]
            if trace.fixed_placement(true) {
                let EmissionCore { core, range_source, .. } =
                    prepare_emission_core(mir, origin, config, runtime, trace)?;
                let resume = core.map(|core| preparation::Resume { core, range_source });
                return selection::early::replay::placed(nir, resume, config, origin, runtime, trace);
            }
            let (mir, resume, proof) = prepare_emission_input(nir, mir, origin, config, runtime, trace)?;
            let mut baseline = finalize_owned_image(nir, mir, runtime, trace, if proof.as_ref().is_some_and(|p| p.collect_operations) { FinalImage::SharingInput } else { FinalImage::Prepared })?;
            baseline.outline_proof = proof;
            #[cfg(test)]
            if trace.fixed_placement(false) {
                trace.early(|run| run.ordinary_plan = Some(selection::early::current_plan(trace, &baseline.program, origin)));
                return selection::early::replay::placed(nir, resume, config, origin, runtime, trace);
            }
            let (mut selected, input) = parameter_homes::select_output(
                nir, baseline, resume.as_ref(), config, origin, runtime, trace,
            );
            if let Some(input) = &input {
                outline::Proof::placement(&mut selected, std::sync::Arc::clone(input), false);
            }
            Ok(((selected, input.is_some()), resume.zip(input)))
        },
        |(_, input)| input,
        |(resume, input), control, config, changed| preparation::resume_products(
            nir, resume, input, changed.unwrap_or(input), &control.0, config, origin, runtime, trace,
        ).map(|candidate| (candidate, true)),
        |(executable, _)| &executable.program,
        |(executable, _)| Some(executable.image_len()),
        |(image, _), check| {
            let mut memory = image.memory.clone();
            memory.protect_execution_ranges(image.output.map.source_ranges.iter()
                .map(|r| (r.start, r.end)).collect());
            check.prove(&image.program, &memory, trace)
        },
    )
}

// Raw callers include independent spill images and edited trial programs.
// They have no pending preparation check and retain emission diagnostics.
fn finalize_output(
    nir: &NirProgram, mir: MirProgram, origin: u16, runtime: crate::runtime::Runtime,
    trace: &trace::Trace,
) -> Result<preparation::Executable, Vec<MirDiagnostic>> {
    finalize_image(nir, mir, origin, runtime, trace, FinalImage::Raw)
}

enum FinalImage<'a> {
    Outlined(&'a outline::Selected),
    Prepared,
    SharingInput,
    Branches {
        plan: &'a std::sync::Arc<branch_sharing::Plan>,
        outline: Option<&'a outline::Selected>,
        references: Vec<&'a MirProgram>,
    },
    Raw,
}

fn finalize_image(
    nir: &NirProgram, mir: MirProgram, origin: u16, runtime: crate::runtime::Runtime,
    trace: &trace::Trace, image: FinalImage,
) -> Result<preparation::Executable, Vec<MirDiagnostic>> {
    finalize_owned_image(nir, LateProgram::new(mir, origin), runtime, trace, image)
}

fn finalize_owned_image(
    nir: &NirProgram, owner: LateProgram, runtime: crate::runtime::Runtime,
    trace: &trace::Trace, image: FinalImage,
) -> Result<preparation::Executable, Vec<MirDiagnostic>> {
    let origin = owner.origin();
    let mir = owner.program();
    #[cfg(test)]
    trace.early(|run| run.entries[usize::from(run.binding)][2] += 1);
    trace.count("final_image_entries", 1);
    let defer = trace.planned && matches!(image, FinalImage::Prepared | FinalImage::SharingInput);
    let input = owner.view();
    // Keep preparation diagnostics before the artifact snapshot.
    if matches!(image, FinalImage::Prepared | FinalImage::SharingInput) {
        input.verify_prepared()?;
    }
    let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(origin);
    let trace_snapshot = trace.snapshot("pre-emission", mir);
    let final_emission = trace.child("final-emission", "final-artifact")
        .with_artifact_snapshot(trace_snapshot);
    let mut summary = match image {
        FinalImage::Outlined(selection) => {
            let mut sources = selection.proof.references().expect("checked outline history");
            sources.push(mir);
            emit::emit_sharing(&input, &mut emitter, &sources, &final_emission, Some(&selection.plan), None)?
        }
        FinalImage::SharingInput => emit::emit_sharing(&input, &mut emitter, &[mir], &final_emission, None, None)?,
        FinalImage::Branches { plan, outline, mut references } => {
            references.push(mir);
            emit::emit_sharing(&input, &mut emitter, &references, &final_emission,
                outline.map(|s| &s.plan), Some(plan))?
        }
        _ => emit::emit_input(&input, &mut emitter, true, &[mir], &final_emission)?,
    };
    let mir = owner.into_program();
    let (emission, pending) = if trace.planned {
        let relocations = emitter.checked_relocations().map_err(emit::patch_errors)?;
        let emission = crate::codegen::FinalizedEmission {
            additional: emitter.take_ranges(),
            bytes: Vec::new(),
            relocations,
        };
        (emission, Some(std::sync::Arc::new(emitter)))
    } else {
        (emitter.finish_with_relocations().map_err(emit::patch_errors)?, None)
    };
    let costs = emit::routine_costs(&mir, &summary);
    let layout = preparation::LinkedLayout::take(&mut summary);
    let memory = summary.physical_memory.clone();
    parameter_homes::verify_physical(&mir, &memory)?;
    let mut output = codegen_output(emission, origin, summary, runtime, &mir);
    populate_callable_signatures(nir, &mir, &mut output);
    // Routine identity survives MIR layout and inlining. Resolve its debug
    // location from verified NIR only after final address ranges are known.
    output.map.source_ranges.retain_mut(|range| {
        if range.kind != crate::codegen::CodegenSourceRangeKind::Routine {
            return true;
        }
        let span = nir
            .routines
            .iter()
            .find(|routine| Some(&routine.name) == range.name.as_ref())
            .and_then(|routine| routine.entry.source_span);
        if let Some(span) = span {
            range.source_span = span;
        }
        span.is_some()
    });
    let selected = preparation::Executable {
        #[cfg(test)]
        placement_id: None,
        layout, output, pending, costs, memory, program: mir, trace_snapshot, outline_proof: None,
    };
    if defer { Ok(selected) } else { selected.encode(trace, "final-artifact") }
}

/// Diagnostic metadata only. Callable meaning comes from verified NIR by ID;
/// neither emitted stores nor optimization-only scalar signatures define it.
fn populate_callable_signatures(
    nir: &NirProgram, mir: &MirProgram, output: &mut crate::codegen::CodegenOutput,
) {
    for routine in &mir.routines {
        let Some(source) = nir.routines.iter().find(|source| source.id.0 == routine.id.0) else {
            continue;
        };
        if source.params.len() != source.signature.params.len() { continue; }
        let Some(params) = source.params.iter().zip(&source.signature.params).map(|(param, ty)| {
            Some(crate::codegen::CodegenRoutineParam {
                name: param.name.clone(),
                // NIR retains readable source type names as display metadata.
                type_name: ty.summary.to_ascii_uppercase(),
                width: u16::try_from(ty.width?.get()).ok()?,
            })
        }).collect::<Option<Vec<_>>>() else { continue; };
        // The map is keyed by emitted display name; the source lookup above
        // deliberately does not depend on that name surviving unchanged.
        let Some(signature) = output.map.routine_signatures.iter_mut()
            .find(|signature| signature.name == routine.name) else { continue; };
        signature.kind = match source.signature.kind {
            crate::nir::NirCallableKind::Proc => "PROC",
            crate::nir::NirCallableKind::Func => "FUNC",
        }.into();
        signature.params = params;
        signature.return_type = source.signature.result.as_ref().map(|ty| ty.summary.to_ascii_uppercase());
        signature.return_width = source.signature.result.as_ref()
            .and_then(|ty| ty.width).and_then(|width| u16::try_from(width.get()).ok());
    }
}

fn codegen_output(
    emission: crate::codegen::FinalizedEmission,
    origin: u16,
    summary: emit::MirEmissionSummary,
    runtime: crate::runtime::Runtime,
    mir: &MirProgram,
) -> crate::codegen::CodegenOutput {
    let linked_runtime_routines = mir
        .routines
        .iter()
        .filter(|routine| routine.name.starts_with("ACTION.RUNTIME."))
        .map(|routine| routine.name.clone())
        .collect::<BTreeSet<_>>();
    let skipped_ranges = summary.skipped_ranges;
    let routine_addresses = summary.routine_addresses;
    let optimizations = Vec::new();
    let proofs = Vec::new();
    let proof_attempts = Vec::new();
    let program_entry = mir
        .routines
        .iter()
        .find(|routine| {
            matches!(
                routine.abi,
                MirRoutineAbi::ProgramEntry | MirRoutineAbi::ProgramEntryObservable
            )
        })
        .map(|routine| routine.name.as_str());
    let run_address = program_entry
        .and_then(|name| {
            routine_addresses
                .iter()
                .find(|routine| routine.name == name)
        })
        .or_else(|| routine_addresses.last())
        .map_or(origin, |routine| routine.address);
    let map = crate::codegen::CodegenMap {
        runtime,
        runtime_bindings: runtime_bindings(mir, &routine_addresses, runtime),
        runtime_routine_names: Default::default(),
        declaration_names: Default::default(),
        origin,
        run_address,
        skipped_ranges: skipped_ranges.clone(),
        routine_addresses: routine_addresses.clone(),
        routine_ranges: summary.routine_ranges,
        routine_signatures: summary.routine_signatures,
        storage_symbols: summary.storage_symbols,
        source_ranges: summary.source_ranges,
        routine_effects: summary.routine_effects,
        machine_blocks: summary.machine_blocks,
        optimizations: optimizations.clone(),
        proofs: proofs.clone(),
        proof_attempts: proof_attempts.clone(),
    };
    let mut output = crate::codegen::CodegenOutput {
        additional: emission.additional,
        bytes: emission.bytes,
        origin,
        run_address,
        relocations: emission.relocations,
        skipped_ranges,
        routine_addresses,
        optimizations,
        proofs,
        proof_attempts,
        map,
    };
    crate::codegen::suppress_source_ranges_for_routines(&mut output, &linked_runtime_routines);
    output
}

fn runtime_bindings(
    mir: &MirProgram,
    routine_addresses: &[crate::codegen::RoutineAddress],
    runtime: crate::runtime::Runtime,
) -> Vec<crate::codegen::CodegenRuntimeBinding> {
    let mut bindings = mir
        .runtime_helpers
        .iter()
        .map(|declaration| {
            let helper = runtime::helper_name(declaration.helper);
            let reason = runtime_selection_reason(declaration.helper).to_string();
            let (implementation, address, origin, suppressed_default, kind, license) =
                match declaration.target {
                    MirRuntimeHelperTarget::KnownAbsolute(address)
                        if declaration.helper == MirRuntimeHelper::SArgs => (
                            format!("${address:04X}"),
                            Some(address),
                            "application source".to_string(),
                            Some("ACTION.RUNTIME.ACTIONC::SArgs".to_string()),
                            crate::codegen::CodegenRuntimeBindingKind::LocalOverride,
                            None,
                        ),
                    MirRuntimeHelperTarget::KnownAbsolute(address) => (
                        "absolute runtime entry".to_string(),
                        Some(address),
                        "Action! cartridge or explicit absolute override".to_string(),
                        None,
                        crate::codegen::CodegenRuntimeBindingKind::CompilerHelper,
                        None,
                    ),
                    MirRuntimeHelperTarget::Routine(id) => {
                        let name = mir
                            .routines
                            .iter()
                            .find(|routine| routine.id == id)
                            .map(|routine| routine.name.clone())
                            .unwrap_or_else(|| format!("r{}", id.0));
                        let address = routine_addresses
                            .iter()
                            .find(|routine| routine.name == name)
                            .map(|routine| routine.address);
                        if name.starts_with("ACTION.RUNTIME.ACTIONC::") {
                            (
                                name,
                                address,
                                "compiler-generated runtime".to_string(),
                                None,
                                crate::codegen::CodegenRuntimeBindingKind::CompilerHelper,
                                None,
                            )
                        } else if name.starts_with("ACTION.RUNTIME.SYSLIB::") {
                            (
                                name,
                                address,
                                "<runtime:SYSLIB.ACT>".to_string(),
                                None,
                                crate::codegen::CodegenRuntimeBindingKind::CompilerHelper,
                                Some(crate::codegen::CodegenRuntimeLicense::Gpl3OrLater),
                            )
                        } else {
                            (
                                name,
                                address,
                                "application source".to_string(),
                                Some(if declaration.helper == MirRuntimeHelper::SArgs {
                                    "ACTION.RUNTIME.ACTIONC::SArgs".to_string()
                                } else {
                                    format!("ACTION.RUNTIME.SYSLIB::{helper}")
                                }),
                                crate::codegen::CodegenRuntimeBindingKind::LocalOverride,
                                None,
                            )
                        }
                    }
                    MirRuntimeHelperTarget::Deferred => (
                        "deferred".to_string(),
                        None,
                        "unresolved".to_string(),
                        None,
                        crate::codegen::CodegenRuntimeBindingKind::CompilerHelper,
                        None,
                    ),
                };
            crate::codegen::CodegenRuntimeBinding {
                helper: helper.to_string(),
                implementation,
                address,
                reason,
                origin,
                suppressed_default,
                kind,
                license,
            }
        })
        .collect::<Vec<_>>();
    if mir
        .runtime_helpers
        .iter()
        .any(|declaration| runtime::requires_error(declaration.helper))
    {
        let standalone = runtime == crate::runtime::Runtime::Standalone;
        let linked = standalone.then(|| {
            routine_addresses
                .iter()
                .find(|routine| {
                    matches!(
                        routine.name.as_str(),
                        "ACTION.RUNTIME.SYSLIB::Error" | "ACTION.RUNTIME.RESIDENT::Error"
                    )
                })
                .expect("standalone division links Error")
        });
        bindings.push(crate::codegen::CodegenRuntimeBinding {
            helper: "Error".to_string(),
            implementation: linked.map_or_else(
                || "Action! cartridge Error".to_string(),
                |routine| routine.name.clone(),
            ),
            address: Some(linked.map_or(
                crate::integer6502::CARTRIDGE_ERROR,
                |routine| routine.address,
            )),
            reason: if mir.runtime_helpers.iter().any(|decl| matches!(decl.helper, MirRuntimeHelper::Fault(_))) {
                "runtime fault (specific Error code identifies the reason)"
            } else { "integer division/remainder by zero" }.to_string(),
            origin: if standalone {
                "<runtime:SYSLIB.ACT>"
            } else {
                "Action! cartridge"
            }.to_string(),
            suppressed_default: None,
            kind: crate::codegen::CodegenRuntimeBindingKind::CompilerHelper,
            license: standalone.then_some(crate::codegen::CodegenRuntimeLicense::Gpl3OrLater),
        });
    }
    let services = mir
        .routines
        .iter()
        .flat_map(|routine| &routine.blocks)
        .flat_map(|block| &block.ops)
        .filter_map(|op| match op {
            MirOp::Call {
                target: MirCallTarget::AtariFpp(service),
                ..
            } => Some(*service),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    bindings.extend(
        services
            .into_iter()
            .map(|service| crate::codegen::CodegenRuntimeBinding {
                helper: format!("ATARI_FPP_{}", service.name()),
                implementation: format!("Atari OS FPP {}", service.name()),
                address: Some(service.address()),
                reason: "native REAL arithmetic/conversion".to_string(),
                origin: "Atari OS ROM".to_string(),
                suppressed_default: None,
                kind: crate::codegen::CodegenRuntimeBindingKind::AtariFpp,
                license: None,
            }),
    );
    bindings
}

fn runtime_selection_reason(helper: MirRuntimeHelper) -> &'static str {
    match helper {
        MirRuntimeHelper::Mul32 | MirRuntimeHelper::Div32 | MirRuntimeHelper::Mod32
        | MirRuntimeHelper::UDiv32 | MirRuntimeHelper::UMod32 | MirRuntimeHelper::Lsh32 | MirRuntimeHelper::Rsh32 => "32-bit arithmetic legalized to a compiler-owned helper",
        MirRuntimeHelper::SArgs => "call frame exceeds four direct argument bytes",
        MirRuntimeHelper::MulByteShiftAdd { .. } => "shared shift/add multiplication by a two-bit constant",
        MirRuntimeHelper::MulByte => "unsigned byte multiplication produces a word result",
        MirRuntimeHelper::Mul => "integer multiplication requires a runtime helper",
        MirRuntimeHelper::Div => "integer division requires a runtime helper",
        MirRuntimeHelper::Mod => "integer remainder requires a runtime helper",
        MirRuntimeHelper::UDiv => "unsigned division requires a runtime helper",
        MirRuntimeHelper::UMod => "unsigned remainder requires a runtime helper",
        MirRuntimeHelper::DivU8 | MirRuntimeHelper::ModU8 => "costed unsigned byte division/remainder",
        MirRuntimeHelper::DivU16U8 | MirRuntimeHelper::ModU16U8 => "costed unsigned word/byte division/remainder",
        MirRuntimeHelper::DivMod | MirRuntimeHelper::UDivMod => "shared quotient/remainder of captured operands",
        MirRuntimeHelper::Lsh => "word left shift requires a runtime helper",
        MirRuntimeHelper::Rsh => "word right shift requires a runtime helper",
        MirRuntimeHelper::Fault(_) => "runtime fault requires a nonreturning Error handler",
    }
}

#[cfg(test)]
fn emitter_origin(_emitter: &crate::codegen::tracked_emitter::TrackedEmitter) -> u16 {
    crate::codegen::CODE_ORIGIN
}

fn phase_diagnostics(phase: &str, diagnostics: Vec<MirDiagnostic>) -> Vec<MirDiagnostic> {
    diagnostics
        .into_iter()
        .map(|mut diagnostic| {
            diagnostic.message = format!("{phase}: {}", diagnostic.message);
            diagnostic
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::ir::{
        MirEdge, MirGlobalInit, MirMachineAtom, MirMachineBlock, MirMachineByteSelector,
        MirMachineItem,
    };
    use super::*;
    use crate::nir::{
        BlockId, LocalId, NirBlock, NirMachineAtom as NirAtom,
        NirMachineByteSelector as NirByteSelector, NirMachineEffects, NirMachineItem,
        NirMemoryAccess, NirMemoryEffects, NirMemoryRegion, NirMemoryRegionKind, NirOp, NirProgram,
        NirRoutine, NirStorageId, NirTerminator, ParamId, SymbolId,
    };

    #[test]
    fn large_absolute_array_uses_descriptor_storage() {
        let output = generate_mir6502_source(
            r#"
            BYTE ARRAY allocbuf($800)=$2000
            CARD POINTER allocp
            CARD p

            PROC Main()
              allocp = CARD POINTER(@allocbuf)
              p = allocbuf
            RETURN
            "#,
        );

        assert_eq!(&output.bytes[0..4], &[0x00, 0x20, 0x00, 0x20]);
        assert!(bytes_contain(&output.bytes, &[0xA9, 0x00]));
        assert!(bytes_contain(&output.bytes, &[0xA9, 0x20]));
        assert!(bytes_contain(&output.bytes, &[0x8D, 0x06, 0x30]));
        assert!(bytes_contain(&output.bytes, &[0x8D, 0x07, 0x30]));
        assert!(!bytes_contain(&output.bytes, &[0xAD, 0x00, 0x30]));
        assert!(!bytes_contain(&output.bytes, &[0xAD, 0x01, 0x30]));
        assert!(!bytes_contain(&output.bytes, &[0xAD, 0x00, 0x20]));
        assert!(!bytes_contain(&output.bytes, &[0xAD, 0x01, 0x20]));
    }

    #[test]
    fn absolute_array_index_uses_initializer_address_as_element_base() {
        let output = generate_mir6502_source(
            r#"
            BYTE drive=$70B
            BYTE ARRAY dktype_1(8)=$7C3
            BYTE flag

            PROC Main()
              flag = dktype_1(drive) & $02
            RETURN
            "#,
        );

        assert!(!bytes_contain(
            &output.bytes,
            &[0xAD, 0xC3, 0x07, 0x85, 0xAC, 0xAD, 0xC4, 0x07]
        ));
        assert!(
            bytes_contain(&output.bytes, &[0xBD, 0xC3, 0x07])
                || bytes_contain(&output.bytes, &[0xB9, 0xC3, 0x07])
                || bytes_contain(&output.bytes, &[0xA9, 0xC3, 0x85, 0xAC])
        );
    }

    #[test]
    fn scalar_initializer_aliases_prior_storage_symbol() {
        let output = generate_mir6502_source(
            r#"
            CHAR ARRAY fname(15)
            BYTE fnamelen=fname

            PROC Main()
              fnamelen = 7
            RETURN
            "#,
        );

        let fname = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "fname")
            .expect("fname storage symbol");
        let fnamelen = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "fnamelen")
            .expect("fnamelen storage symbol");

        assert_eq!(fnamelen.address, fname.address);
        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA9,
                0x07,
                0x8D,
                fname.address as u8,
                (fname.address >> 8) as u8
            ]
        ));
    }

    #[test]
    fn scalar_initializer_aliases_absolute_backed_global_storage() {
        let output = generate_mir6502_source(
            r#"
            SET $E=$CB
            SET $F=0
            BYTE ARRAY line
            SET $E=$3000
            SET $491=$3000
            BYTE low=line, high=line+1

            PROC Main()
              low=$12
              high=$34
            RETURN
            "#,
        );

        let low = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "low")
            .expect("low storage symbol");
        let high = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "high")
            .expect("high storage symbol");

        assert_eq!(low.address, 0x00CB);
        assert_eq!(high.address, 0x00CC);
        assert!(bytes_contain(&output.bytes, &[0x85, 0xCB]));
        assert!(bytes_contain(&output.bytes, &[0x85, 0xCC]));
    }

    #[test]
    fn current_location_routine_calls_use_only_canonical_register_homes() {
        let output = generate_mir6502_source(
            r#"
            BYTE observedX=$0600, observedY=$0601

            PROC Capture=*(BYTE x,y)
              observedX=x
              observedY=y
            RETURN

            PROC Main()
              Capture($12,$34)
            RETURN
            "#,
        );
        let main = output
            .map
            .routine_ranges
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine range");
        let start = usize::from(main.start.wrapping_sub(output.origin));
        let end = usize::from(main.end.wrapping_sub(output.origin));
        let main_bytes = &output.bytes[start..end];

        assert!(bytes_contain(main_bytes, &[0xA9, 0x12]));
        assert!(bytes_contain(main_bytes, &[0xA2, 0x34]));
        assert!(!bytes_contain(main_bytes, &[0x85, 0xA0]));
        assert!(!bytes_contain(main_bytes, &[0x85, 0xA1]));
    }

    #[test]
    fn current_location_machine_a0_read_does_not_invent_a_caller_home() {
        let output = generate_mir6502_source(
            r#"
            BYTE observed=$0600

            PROC Capture=*(BYTE value)
            [$A5 $A0 $8D $00 $06 $60]

            PROC Main()
              Capture($12)
            RETURN
            "#,
        );
        let main = output
            .map
            .routine_ranges
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine range");
        let start = usize::from(main.start.wrapping_sub(output.origin));
        let end = usize::from(main.end.wrapping_sub(output.origin));
        let main_bytes = &output.bytes[start..end];

        assert!(bytes_contain(main_bytes, &[0xA9, 0x12]));
        assert!(!bytes_contain(main_bytes, &[0x85, 0xA0]));
    }

    #[test]
    fn current_location_machine_routine_can_explicitly_save_register_arg() {
        let output = generate_mir6502_source(
            r#"
            BYTE observed=$0600

            PROC Capture=*(BYTE value)
            [$85 $A0 $A5 $A0 $8D $00 $06 $60]

            PROC Main()
              Capture($12)
            RETURN
            "#,
        );
        let main = output
            .map
            .routine_ranges
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine range");
        let start = usize::from(main.start.wrapping_sub(output.origin));
        let end = usize::from(main.end.wrapping_sub(output.origin));
        let main_bytes = &output.bytes[start..end];

        assert!(bytes_contain(main_bytes, &[0xA9, 0x12]));
        assert!(!bytes_contain(main_bytes, &[0x85, 0xA0]));
        assert!(bytes_contain(
            &output.bytes,
            &[0x85, 0xA0, 0xA5, 0xA0, 0x8D, 0x00, 0x06]
        ));
    }

    #[test]
    fn symbolic_array_initializer_uses_routine_label_descriptor() {
        let output = generate_mir6502_source(
            r#"
            PROC Target=*()
            RETURN

            CARD ARRAY adr(2)=Target

            PROC Main()
            RETURN
            "#,
        );

        assert_eq!(&output.bytes[0..4], &[0x04, 0x30, 0x04, 0x30]);
    }

    #[test]
    fn predefined_variables_use_absolute_builtin_storage() {
        let output = generate_mir6502_source(
            "BYTE d PROC Main() color=3 LIST=1 TRACE=0 d=device d=EOF(1) RETURN",
        );

        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::STA_ABS, 0xFD, 0x02]
        ));
        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::LDA_ZP, 0xB7]
        ));
        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::STA_ABS, 0x9A, 0x04]
        ));
        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::STA_ABS, 0xC3, 0x04]
        ));
        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::LDA_IMM, 0xC0]
        ));
        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::LDA_IMM, 0x05]
        ));
        assert!(
            output
                .bytes
                .windows(2)
                .any(|bytes| bytes[0] == crate::codegen::opcode::LDA_IZY)
        );
    }

    #[test]
    fn source_generation_uses_optimized_nir_for_zero_identity_arithmetic() {
        let output = generate_mir6502_source("CARD x,y PROC Main() y=x+0 RETURN");

        assert!(!bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::ADC_IMM, 0x00]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::SBC_IMM, 0x00]
        ));
    }

    #[test]
    fn source_generation_removes_load_overwritten_in_compare_successor() {
        let materialized = materialize_mir6502_source(
            "
            PROC Check(CARD target,nbytes,current)
              IF target+nbytes=current THEN
                target=0
              FI
            RETURN
            ",
        );
        let check = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Check")
            .expect("Check routine");

        assert!(
            check.blocks.iter().all(|block| {
                !matches!(
                    block.ops.last(),
                    Some(MirOp::Load {
                        dst: MirDef::Reg(MirReg::A),
                        src: MirAddr::Direct(MirMem::Param {
                            id: ParamId(2),
                            offset: 0,
                        }),
                        width: MirWidth::Byte,
                    })
                )
            }),
            "the compare expansion must not retain a pure accumulator load \
             overwritten at the start of its successor:\n{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_generation_tests_word_zero_with_one_or_branch() {
        let output = generate_mir6502_source(
            "
            CARD value
            BYTE result
            PROC Main()
              IF value=0 THEN
                result=1
              FI
            RETURN
            ",
        );

        assert!(
            output.bytes.contains(&crate::codegen::opcode::ORA_ABS),
            "word-zero testing should combine both bytes with ORA"
        );
        assert_eq!(
            output
                .bytes
                .iter()
                .filter(|opcode| {
                    matches!(
                        **opcode,
                        crate::codegen::opcode::BEQ_REL | crate::codegen::opcode::BNE_REL
                    )
                })
                .count(),
            1,
            "word-zero testing should require only one conditional branch"
        );
    }

    #[test]
    fn source_generation_selects_direct_unsigned_word_compare_branch() {
        let materialized = materialize_mir6502_source(
            "
            CARD left,right
            BYTE result
            PROC Main()
              IF left<right THEN
                result=1
              FI
            RETURN
            ",
        );
        let main = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");

        assert!(
            main.blocks.iter().any(|block| {
                block.ops.windows(4).any(|ops| {
                    matches!(
                        ops,
                        [
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::A),
                                width: MirWidth::Byte,
                                ..
                            },
                            MirOp::Compare {
                                dst: MirCondDest::Flags,
                                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                                ..
                            },
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::A),
                                width: MirWidth::Byte,
                                ..
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Sub,
                                dst: MirDef::Reg(MirReg::A),
                                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                                carry_in: Some(MirCarryIn::FromPrevious),
                                ..
                            }
                        ]
                    )
                }) && matches!(
                    block.terminator,
                    MirTerminator::Branch {
                        cond: MirCond::FlagTest(MirFlagTest::CClear),
                        ..
                    }
                )
            }),
            "direct CARD comparison should select CMP/SBC and branch on carry:\n{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_generation_selects_local_backed_dual_pointer_word_copy() {
        let materialized = materialize_mir6502_source(
            "
            PROC Copy()
              CARD POINTER source,destination
              destination^=source^
            RETURN
            ",
        );
        let copy = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Copy")
            .expect("Copy routine");

        assert!(
            copy.blocks.iter().any(|block| {
                block.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::CopyIndirectWord {
                            source_offset: 0,
                            destination_offset: 0,
                            ..
                        }
                    )
                })
            }),
            "local-backed pointer copy should select the dual-pointer transfer:\n{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_generation_selects_parameter_backed_dual_pointer_word_copy() {
        let materialized = materialize_mir6502_source(
            "
            PROC Copy(CARD POINTER destination,source)
              destination^=source^
            RETURN
            ",
        );
        let copy = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Copy")
            .expect("Copy routine");

        assert!(
            copy.blocks.iter().any(|block| {
                block.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::CopyIndirectWord {
                            source_offset: 0,
                            destination_offset: 0,
                            ..
                        }
                    )
                })
            }),
            "parameter-backed pointer copy should select the dual-pointer transfer:\n{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_generation_selects_direct_word_to_indirect_copy() {
        let materialized = materialize_mir6502_source(
            "
            TYPE CELL=[CARD value]
            PROC Copy(CELL POINTER destination CARD source BYTE ignored)
              destination.value=source
            RETURN
            ",
        );
        let copy = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Copy")
            .expect("Copy routine");

        assert!(
            copy.blocks.iter().any(|block| {
                block.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::CopyDirectWordToIndirect {
                            source: MirMem::Param { .. },
                            destination_offset: 0,
                            ..
                        }
                    )
                })
            }),
            "direct parameter word should select the overlap-safe indirect transfer:\n{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_generation_selects_ordered_absolute_word_subtraction() {
        let materialized = materialize_mir6502_source(
            "
            CARD top=$4000
            CARD ordinaryValue
            TYPE CELL=[CARD size]
            PROC Fixed(CELL POINTER p)
              p.size=top-p
            RETURN
            PROC Dynamic(CELL POINTER p)
              p.size=ordinaryValue-p
            RETURN
            ",
        );
        let fixed = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Fixed")
            .expect("Fixed routine");
        let ordinary = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Dynamic")
            .expect("Dynamic routine");

        assert!(
            fixed.blocks.iter().any(|block| {
                block.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::AbsoluteWordSubToIndirect {
                            source: MirMem::Global { .. },
                            rhs: MirMem::Param { .. },
                            destination_offset: 0,
                            ..
                        }
                    )
                })
            }),
            "absolute-backed word should select the ordered indirect subtraction:\n{}",
            format_program(&materialized)
        );
        assert!(
            ordinary.blocks.iter().all(|block| {
                block
                    .ops
                    .iter()
                    .all(|op| !matches!(op, MirOp::AbsoluteWordSubToIndirect { .. }))
            }),
            "ordinary globals must retain the general word-arithmetic path:\n{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_generation_stages_adjacent_indirect_call_fields_before_abi_writes() {
        let materialized = materialize_mir6502_source(
            "
            TYPE CELL=[CARD first,second]
            CELL POINTER p
            PROC Capture(CARD tag,p,first,second)
            RETURN
            PROC Main()
              Capture($1234,p,p.first,p.second)
              p=$0000
            RETURN
            ",
        );
        let main = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");

        assert!(
            main.blocks.iter().any(|block| {
                block.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::CopyIndirectBytesToFixedZp {
                            source_offset: 0,
                            destinations,
                            ..
                        } if destinations
                            == &[
                                MirFixedZpSlot(0xA4),
                                MirFixedZpSlot(0xA5),
                                MirFixedZpSlot(0xA6),
                                MirFixedZpSlot(0xA7),
                            ]
                    )
                })
            }),
            "adjacent indirect word arguments should stage before ABI writes:\n{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_generation_preserves_expected_word_unary_negation() {
        let literal = generate_mir6502_source("INT s PROC Main() s=-1 RETURN");
        assert!(bytes_contain(
            &literal.bytes,
            &[
                crate::codegen::opcode::LDA_IMM,
                0xFF,
                crate::codegen::opcode::STA_ABS,
                0x00,
                0x30,
                crate::codegen::opcode::STA_ABS,
                0x01,
                0x30,
            ]
        ));

        let variable = generate_mir6502_source("BYTE x=[5] INT s PROC Main() s=-x RETURN");
        assert!(bytes_contain(
            &variable.bytes,
            &[
                crate::codegen::opcode::LDA_IMM,
                0x00,
                crate::codegen::opcode::SEC,
                crate::codegen::opcode::SBC_ABS,
                0x00,
                0x30,
                crate::codegen::opcode::STA_ABS,
                0x01,
                0x30,
                crate::codegen::opcode::LDA_IMM,
                0x00,
                crate::codegen::opcode::SBC_IMM,
                0x00,
                crate::codegen::opcode::STA_ABS,
                0x02,
                0x30,
            ]
        ));
    }

    #[test]
    fn source_generation_evaluates_byte_literal_product_in_expected_word_width() {
        let output = generate_mir6502_source("CARD n PROC Main() n=40*90 RETURN");

        assert!(bytes_contain(
            &output.bytes,
            &[
                crate::codegen::opcode::LDA_IMM,
                0x10,
                crate::codegen::opcode::STA_ABS,
                0x00,
                0x30,
                crate::codegen::opcode::LDA_IMM,
                0x0E,
                crate::codegen::opcode::STA_ABS,
                0x01,
                0x30,
            ]
        ));
    }

    #[test]
    fn source_generation_zero_extends_byte_global_in_word_arithmetic() {
        let output = generate_mir6502_source("BYTE b=[252] CARD n PROC Main() n=CARD(4)+b RETURN");

        assert!(bytes_contain(
            &output.bytes,
            &[
                crate::codegen::opcode::LDA_IMM,
                0x00,
                crate::codegen::opcode::ADC_IMM,
                0x00,
            ]
        ));
    }

    #[test]
    fn source_generation_stores_widened_byte_shift_without_a_scratch_word() {
        let output =
            generate_mir6502_source("BYTE b=[252] CARD n PROC Main() n=CARD(b) LSH 1 RETURN");

        assert!(bytes_contain(
            &output.bytes,
            &[
                crate::codegen::opcode::LDA_ABS,
                0x00,
                0x30,
                crate::codegen::opcode::ASL_A,
                crate::codegen::opcode::STA_ABS,
                0x01,
                0x30,
                crate::codegen::opcode::LDA_IMM,
                0x00,
                crate::codegen::opcode::ADC_IMM,
                0x00,
                crate::codegen::opcode::STA_ABS,
                0x02,
                0x30,
            ]
        ));
    }

    #[test]
    fn byte_actual_word_call_arg_is_zero_extended() {
        let source = "
            PROC Take(CARD value)
            RETURN

            PROC Main()
              BYTE n
              n=7
              Take(n)
            RETURN
        ";
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze(&program).expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let mir = lower_program(&nir).expect("lower MIR6502");
        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let formatted = format_program(&materialized);

        assert!(formatted.contains("x =.b #0"));
        assert!(
            !formatted.contains("local l0+1"),
            "byte local should not be read as a word high byte:\n{formatted}"
        );
    }

    #[test]
    fn lowering_preserves_structured_local_storage_classes() {
        let source = "BYTE sink PROC Main() BYTE scalar BYTE ARRAY items(4) scalar=items(0) sink=scalar RETURN";
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze(&program).expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir = crate::nir::lower_program(&semir);
        let mir = lower_program(&nir).expect("lower MIR6502");
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        let storage = |name: &str| {
            main.frame
                .locals
                .iter()
                .find(|slot| slot.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("{name} local"))
                .storage
        };

        assert_eq!(storage("scalar"), MirStorageClass::Scalar);
        assert_eq!(storage("items"), MirStorageClass::Array);
    }

    #[test]
    fn byte_actual_word_runtime_helper_arg_is_zero_extended() {
        let source = "
            BYTE n, mode
            CARD result
            CARD ARRAY sizes=[0 $100 $80]

            PROC Main()
              result=n*sizes(mode)
            RETURN
        ";
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze(&program).expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let mir = lower_program(&nir).expect("lower MIR6502");
        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let formatted = format_program(&materialized);

        assert!(formatted.contains("helper mul"));
        assert!(formatted.contains("x =.b #0"));
        assert!(
            !formatted.contains("x =.b load spill"),
            "byte helper operand should not read an invented high-byte spill:\n{formatted}"
        );
    }

    #[test]
    fn source_generation_uses_optimized_nir_for_constant_offset_cancellation() {
        let output = generate_mir6502_source("CARD x,y PROC Main() y=x+2-2 RETURN");

        assert!(!bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::ADC_IMM, 0x02]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::SBC_IMM, 0x02]
        ));
    }

    #[test]
    fn byte_compare_to_byte_sized_word_literal_materializes_in_bool_chain() {
        let output =
            generate_mir6502_source("BYTE x,y,z PROC Main() IF y=0 AND x=$FF THEN z=1 FI RETURN");

        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::CMP_IMM, 0xFF]
        ));
    }

    #[test]
    fn lowers_shell_program() {
        let nir = NirProgram {
            target_layout: crate::target::TargetLayout::atari_6502(),
            runtime_bindings: Vec::new(),
            globals: Vec::new(),
            statics: Vec::new(),
            routines: vec![NirRoutine {
                inline: Default::default(),
                id: crate::nir::RoutineId(0),
                signature: crate::nir::NirCallableSignature::default(),
                convention: crate::nir::NirCallConvention::TargetPublic,
                activation: crate::nir::NirActivationModel::ClassicStatic,
                entry: crate::nir::NirRoutineEntry::default(),
                name: "Main".to_string(),
                params: Vec::new(),
                locals: Vec::new(),
                temps: Vec::new(),
                notes: Vec::new(),
                blocks: vec![NirBlock {
                    id: BlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: Vec::new(),
                    terminator: NirTerminator::Return(None),
                }],
            }],
        };

        let mir = lower_program(&nir).expect("lower shell MIR6502");
        assert_eq!(mir.routines[0].name, "Main");
        assert_eq!(mir.routines[0].blocks[0].label, "bb0");
        assert_eq!(mir.routines[0].id, RoutineId(0));
        assert_eq!(mir.routines[0].blocks[0].id, MirBlockId(0));
        assert!(mir.routines[0].blocks[0].ops.is_empty());
        assert!(matches!(
            mir.routines[0].blocks[0].terminator,
            MirTerminator::Return
        ));
    }

    #[test]
    fn lowers_nir_block_arguments_through_target_parallel_copies() {
        let ty = crate::nir::NirType {
            kind: crate::nir::NirTypeKind::U8,
            summary: "Byte".to_string(),
            width: Some(crate::target::ByteSize::ONE),
            pointer: false,
        };
        let nir = NirProgram {
            target_layout: crate::target::TargetLayout::atari_6502(),
            runtime_bindings: Vec::new(),
            globals: Vec::new(),
            statics: Vec::new(),
            routines: vec![NirRoutine {
                inline: Default::default(),
                id: crate::nir::RoutineId(0),
                signature: crate::nir::NirCallableSignature::default(),
                convention: crate::nir::NirCallConvention::TargetPublic,
                activation: crate::nir::NirActivationModel::ClassicStatic,
                entry: crate::nir::NirRoutineEntry::default(),
                name: "Main".to_string(),
                params: Vec::new(),
                locals: Vec::new(),
                temps: vec![crate::nir::NirTemp {
                    id: crate::nir::TempId(0),
                    ty: ty.clone(),
                    def: crate::nir::NirTempDef {
                        block: BlockId(1),
                        op_index: None,
                    },
                }],
                notes: Vec::new(),
                blocks: vec![
                    NirBlock {
                        id: BlockId(0),
                        label: "entry".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: NirTerminator::Goto(crate::nir::NirEdge {
                            target: BlockId(1),
                            args: vec![crate::nir::NirValue::ConstU8(1)],
                        }),
                    },
                    NirBlock {
                        id: BlockId(1),
                        label: "join".to_string(),
                        params: vec![crate::nir::NirBlockParam {
                            dest: crate::nir::TempId(0),
                            ty,
                        }],
                        ops: Vec::new(),
                        terminator: NirTerminator::Return(None),
                    },
                ],
            }],
        };

        let mir = lower_program(&nir).expect("lower typed block arguments");
        assert_eq!(
            mir.routines[0].blocks[1].params,
            vec![MirBlockParam {
                dest: MirTempId(0),
                width: MirWidth::Byte,
            }]
        );
        assert_eq!(
            mir.routines[0].blocks[0].terminator,
            MirTerminator::Jump(MirEdge {
                target: MirBlockId(1),
                args: vec![MirEdgeArg {
                    value: MirValue::ConstU8(1),
                    width: MirWidth::Byte,
                }],
            })
        );
        let printed = format_program(&mir);
        assert!(printed.contains("b1 join(v0:byte):"));
        assert!(printed.contains("jump b1(#$01:byte)"));

        let materialized = materialize_program(mir, &Mir6502Config::default())
            .expect("materialize typed block arguments");
        assert!(
            materialized
                .routines
                .iter()
                .flat_map(|routine| &routine.blocks)
                .all(|block| block.params.is_empty())
        );
    }

    #[test]
    fn internal_calls_retain_exact_nir_memory_regions() {
        let byte = crate::nir::NirType {
            kind: crate::nir::NirTypeKind::U8,
            summary: "Byte".to_string(),
            width: Some(crate::target::ByteSize::ONE),
            pointer: false,
        };
        let empty_routine = |name: &str, routine_id: u32, block_id: u32| NirRoutine {
            inline: Default::default(),
            id: crate::nir::RoutineId(routine_id),
            signature: crate::nir::NirCallableSignature::default(),
            convention: crate::nir::NirCallConvention::TargetPublic,
            activation: crate::nir::NirActivationModel::ClassicStatic,
            entry: crate::nir::NirRoutineEntry::default(),
            name: name.to_string(),
            params: Vec::new(),
            locals: Vec::new(),
            temps: Vec::new(),
            notes: Vec::new(),
            blocks: vec![NirBlock {
                id: BlockId(block_id),
                label: format!("{name}.entry"),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: NirTerminator::Return(None),
            }],
        };
        let mut main = empty_routine("Main", 1, 0);
        main.blocks[0].ops.push(NirOp::Call {
            aggregate_result: None,
            callee: crate::nir::NirCallee::User {
                id: crate::nir::RoutineId(0),
                name: "Touch".to_string(),
            },
            args: Vec::new(),
            result: None,
            signature: Some(crate::nir::NirCallableSignature::default()),
            effects: crate::nir::NirCallEffects {
                memory: NirMemoryEffects {
                    reads: NirMemoryAccess::None,
                    writes: NirMemoryAccess::Regions(vec![NirMemoryRegion {
                        kind: NirMemoryRegionKind::Storage(NirStorageId::Global(SymbolId(0))),
                        offset: crate::target::ByteOffset::ZERO,
                        size: crate::target::ByteSize::ONE,
                    }]),
                },
                may_call_external: false,
                opaque: false,
            },
        });
        let nir = NirProgram {
            target_layout: crate::target::TargetLayout::atari_6502(),
            runtime_bindings: Vec::new(),
            globals: vec![crate::nir::NirGlobal {
                id: SymbolId(0),
                name: "g".to_string(),
                kind: "Byte".to_string(),
                ty: Some(byte),
                storage_size: crate::target::ByteSize::ONE,
                array: None,
                init: None,
                backing: crate::nir::NirGlobalBacking::Ordinary,
            }],
            statics: Vec::new(),
            routines: vec![empty_routine("Touch", 0, 0), main],
        };

        let mir = lower_program(&nir).expect("lower exact call effects");
        let call = mir.routines[1].blocks[0]
            .ops
            .iter()
            .find_map(|op| match op {
                MirOp::Call { effects, .. } => Some(effects),
                _ => None,
            })
            .expect("lowered call");
        assert_eq!(
            call.memory_writes,
            MirMemoryEffect::Regions(vec![MirMemoryRegion {
                kind: MirMemoryRegionKind::Global(SymbolId(0)),
                offset: 0,
                size: 1,
            }])
        );
    }

    #[test]
    fn lowers_structured_machine_block_address_items() {
        let nir = NirProgram {
            target_layout: crate::target::TargetLayout::atari_6502(),
            runtime_bindings: Vec::new(),
            globals: Vec::new(),
            statics: Vec::new(),
            routines: vec![NirRoutine {
                inline: Default::default(),
                id: crate::nir::RoutineId(0),
                signature: crate::nir::NirCallableSignature::default(),
                convention: crate::nir::NirCallConvention::TargetPublic,
                activation: crate::nir::NirActivationModel::ClassicStatic,
                entry: crate::nir::NirRoutineEntry::default(),
                name: "Main".to_string(),
                params: Vec::new(),
                locals: Vec::new(),
                temps: Vec::new(),
                notes: Vec::new(),
                blocks: vec![NirBlock {
                    id: BlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![NirOp::ForeignCode {
                        code: crate::nir::NirForeignCode {
                            target: crate::target::TargetId::Atari6502,
                            kind: crate::nir::NirForeignCodeKind::LegacyMachineBlock,
                            payload: crate::nir::NirForeignCodePayload::Structured(vec![
                                NirMachineItem::AddressExpr {
                                    selector: Some(NirByteSelector::Low),
                                    explicit_address: true,
                                    atom: NirAtom::Name("TARGET".to_string()),
                                    offset: 1,
                                    text: "<@TARGET+1".to_string(),
                                },
                            ]),
                            source: String::new(),
                            span: crate::source::Span::new(0, 0),
                        },
                        effects: NirMachineEffects {
                            memory: NirMemoryEffects {
                                reads: NirMemoryAccess::None,
                                writes: NirMemoryAccess::None,
                            },
                            may_call_external: false,
                            opaque: true,
                        },
                    }],
                    terminator: NirTerminator::Return(None),
                }],
            }],
        };

        let mir = lower_program(&nir).expect("lower structured machine item");
        assert_eq!(
            mir.machine_blocks[0].items,
            vec![MirMachineItem::AddressExpr {
                selector: Some(MirMachineByteSelector::Low),
                explicit_address: true,
                atom: MirMachineAtom::Name("TARGET".to_string()),
                offset: 1,
                text: "<@TARGET+1".to_string(),
            }]
        );
    }

    #[test]
    fn formats_values_defs_and_direct_addresses() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: vec![MirTemp { id: MirTempId(0) }],
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(MirMem::Absolute(0x3000)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Move {
                            dst: MirDef::VTemp(MirTempId(0)),
                            src: MirValue::ConstU8(7),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let formatted = format_program(&mir);
        assert!(formatted.contains("a =.b load $3000"));
        assert!(formatted.contains("v0 =.b #$07"));
    }

    #[test]
    fn materializes_word_store_and_add_to_byte_lanes() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "g".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::ConstU16(0x1234),
                                width: MirWidth::Word,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::VTemp(MirTempId(0)),
                                left: MirValue::ConstU16(1),
                                right: MirValue::ConstU16(2),
                                width: MirWidth::Word,
                                carry_in: None,
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize word ops");

        let formatted = format_program(&mir);
        assert!(formatted.contains("a =.b #52"));
        assert!(formatted.contains("store.b global g0+0, a"));
        assert!(formatted.contains("a =.b #18"));
        assert!(formatted.contains("store.b global g0+1, a"));
        assert!(formatted.contains("a =.b #1"));
        assert!(formatted.contains("a =.b a add #$02 carry_in=clear carry_out=produce"));
        assert!(formatted.contains("a =.b #0"));
        assert!(formatted.contains("a =.b a add #$00 carry_in=previous"));
        assert!(!formatted.contains("spill"));
    }

    #[test]
    fn materializes_copy_store_consumers_without_spills() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "byte_src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "byte_dst".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(2),
                        name: "word_src".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 2 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(3),
                        name: "word_dst".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 4 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(4),
                        name: "const_dst".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 6 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![
                        MirTemp { id: MirTempId(0) },
                        MirTemp { id: MirTempId(1) },
                        MirTemp { id: MirTempId(2) },
                        MirTemp { id: MirTempId(3) },
                        MirTemp { id: MirTempId(4) },
                    ],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Move {
                                dst: MirDef::VTemp(MirTempId(1)),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(2)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(2),
                                    offset: 0,
                                }),
                                width: MirWidth::Word,
                            },
                            MirOp::Move {
                                dst: MirDef::VTemp(MirTempId(3)),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(3),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(3))),
                                width: MirWidth::Word,
                            },
                            MirOp::Move {
                                dst: MirDef::VTemp(MirTempId(4)),
                                src: MirValue::ConstU16(0x1234),
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(4),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(4))),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize direct copy store consumers");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"), "{formatted}");
        assert!(formatted.contains("a =.b load global g0+0"), "{formatted}");
        assert!(formatted.contains("store.b global g1+0, a"), "{formatted}");
        assert!(formatted.contains("a =.b load global g2+0"), "{formatted}");
        assert!(formatted.contains("store.b global g3+0, a"), "{formatted}");
        assert!(formatted.contains("a =.b load global g2+1"), "{formatted}");
        assert!(formatted.contains("store.b global g3+1, a"), "{formatted}");
        assert!(formatted.contains("a =.b #52"), "{formatted}");
        assert!(formatted.contains("store.b global g4+0, a"), "{formatted}");
        assert!(formatted.contains("a =.b #18"), "{formatted}");
        assert!(formatted.contains("store.b global g4+1, a"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("copy store consumers are ready");
    }

    #[test]
    fn materializes_indexed_word_copy_with_two_pointer_pairs() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "CardArray".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 8,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "CardArray".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 8,
                        backing: MirGlobalBacking::Ordinary { offset: 8 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(2),
                        name: "i".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 16 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(3),
                        name: "j".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 17 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![
                        MirTemp { id: MirTempId(0) },
                        MirTemp { id: MirTempId(1) },
                        MirTemp { id: MirTempId(2) },
                    ],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(2),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(1)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(3),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(2)),
                                src: MirAddr::ComputedIndex {
                                    base: MirValue::GlobalAddr(SymbolId(0)),
                                    index: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    elem_size: 2,
                                    offset: 0,
                                },
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::ComputedIndex {
                                    base: MirValue::GlobalAddr(SymbolId(1)),
                                    index: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                    elem_size: 2,
                                    offset: 0,
                                },
                                src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize indexed word copy");

        let formatted = format_program(&mir);
        assert!(
            formatted.contains("materialize_indexed (zp$AE),y"),
            "{formatted}"
        );
        assert!(
            formatted.contains("materialize_indexed (zp$AC),y"),
            "{formatted}"
        );
        assert!(
            formatted.contains("a =.b load_indirect (zp$AC),y+0"),
            "{formatted}"
        );
        assert!(
            formatted.contains("store_indirect (zp$AE),y+0 a"),
            "{formatted}"
        );
        assert!(
            formatted.contains("a =.b load_indirect (zp$AC),y+1"),
            "{formatted}"
        );
        assert!(
            formatted.contains("store_indirect (zp$AE),y+1 a"),
            "{formatted}"
        );
        assert!(!formatted.contains("advance (zp$AC),y"), "{formatted}");
        assert!(!formatted.contains("advance (zp$AE),y"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("indexed word copy is ready");
    }

    #[test]
    fn materializes_indexed_word_copy_without_base_pointer_staging() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "CardArray".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 8,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst_ptr".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 8 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(2),
                        name: "i".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 10 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(3),
                        name: "j".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 11 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![
                        MirTemp { id: MirTempId(0) },
                        MirTemp { id: MirTempId(1) },
                        MirTemp { id: MirTempId(2) },
                        MirTemp { id: MirTempId(3) },
                    ],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                width: MirWidth::Word,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(1)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(3),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(2)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(2),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(3)),
                                src: MirAddr::ComputedIndex {
                                    base: MirValue::GlobalAddr(SymbolId(0)),
                                    index: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                    elem_size: 2,
                                    offset: 0,
                                },
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::ComputedIndex {
                                    base: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    index: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                    elem_size: 2,
                                    offset: 0,
                                },
                                src: MirValue::Def(MirDef::VTemp(MirTempId(3))),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize indexed word copy with recovered pointer base");

        let formatted = format_program(&mir);
        assert!(
            formatted.contains(
                "materialize_indexed (zp$AE),y <- word(*global g1+0, *global g1+1) + a*2"
            ),
            "{formatted}"
        );
        assert!(
            formatted.contains("materialize_indexed (zp$AC),y <- global_addr g0 + a*2"),
            "{formatted}"
        );
        assert!(!formatted.contains("spill"), "{formatted}");
        assert!(!formatted.contains("store.b zp"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("indexed word copy is ready");
    }

    #[test]
    fn elides_capture_only_param_homes_after_forwarding_initial_reloads() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "ptr".to_string(),
                    kind: "Card".to_string(),
                    width: Some(MirWidth::Word),
                    storage_size: 2,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "FreeLike".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame {
                        params: vec![MirStorageSlot {
                            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                            id: MirStorageId(0),
                            name: Some("p".to_string()),
                            storage: MirStorageClass::Scalar,
                            storage_size: 2,
                            scalar_width: Some(MirWidth::Word),
                            base: MirStorageBase::Param(ParamId(0)),
                            offset: 0,
                            mutable: true,
                            init: None,
                        }],
                        ..MirFrame::default()
                    },
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Param {
                                    id: ParamId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize forwarded param homes");

        let formatted = format_program(&mir);
        assert!(matches!(
            mir.routines[0].frame.params[0].base,
            MirStorageBase::ParamAbiOnly(ParamId(0))
        ));
        assert!(!formatted.contains("store.b param p0+1, x"), "{formatted}");
        assert!(!formatted.contains("store.b param p0+0, a"), "{formatted}");
        assert!(!formatted.contains("a =.b load param p0+0"), "{formatted}");
        assert!(!formatted.contains("a =.b load param p0+1"), "{formatted}");
        assert!(formatted.contains("store.b global g0+0, a"), "{formatted}");
        assert!(!formatted.contains("a =.b x"), "{formatted}");
        assert!(formatted.contains("store.b global g0+1, x"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("forwarded params are ready");

        let mut invalid = mir.clone();
        invalid.routines[0].blocks[0].ops.insert(
            0,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                }),
                width: MirWidth::Byte,
            },
        );
        let diagnostics = verify_program(&invalid, MirPhase::PreEmission)
            .expect_err("ABI-only home has no memory");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("param storage `p0` does not exist")
        }));
    }

    #[test]
    fn observable_action_entry_keeps_direct_param_homes() {
        let mir = materialize_mir6502_source(
            "
            CARD sink

            PROC Keep=*(CARD value)
              sink=value
            RETURN
            ",
        );
        let keep = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Keep")
            .expect("Keep routine");
        let formatted = format_program(&mir);

        assert_eq!(keep.abi, MirRoutineAbi::ProgramEntryObservable);
        assert!(matches!(
            keep.frame.params[0].base,
            MirStorageBase::Param(ParamId(0))
        ));
        assert!(formatted.contains("store.b param p0+1, x"), "{formatted}");
        assert!(formatted.contains("store.b param p0+0, a"), "{formatted}");
    }

    #[test]
    fn callee_facts_callable_maps_use_verified_identity_without_changing_emission() {
        use crate::runtime::Runtime;
        let ast = crate::parser::parse(&crate::lexer::tokenize(r#"
            CARD sink
            PROC NoResult(BYTE b, CARD w) sink=b+w RETURN
            BYTE FUNC ByteResult(BYTE x) RETURN(x)
            CARD FUNC WordResult(BYTE POINTER p) RETURN(p+1)
            BYTE POINTER FUNC PointerResult(BYTE POINTER p) RETURN(p)
            BYTE FUNC ArrayResult(CHAR ARRAY s, BYTE c) RETURN(s(0)+c)
            PROC Main() RETURN
        "#).unwrap()).unwrap();
        let model = crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern()).unwrap();
        let nir = crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model))).unwrap();
        let config = Mir6502Config::optimized();
        let trace = trace::Trace::disabled();
        let (mut mir, _) = prepare_program_for_emission(&nir, 0x3000, &config, Runtime::ActionCart, &trace).unwrap();
        let word = mir.routines.iter_mut().find(|r| r.name == "WordResult").unwrap();
        assert!(word.scalar_signature.is_none());
        word.name = "RenamedWord".into();
        let mut generated = word.clone();
        generated.id = RoutineId(9000);
        generated.name = "Generated".into();
        mir.routines.push(generated);
        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        let summary = emit::emit_program(&mir, 0x3000, &mut emitter).unwrap();
        let mut output = codegen_output(emitter.finish_with_relocations().unwrap(),
            0x3000, summary, Runtime::ActionCart, &mir);
        let before = output.clone();
        populate_callable_signatures(&nir, &mir, &mut output);
        for (name, kind, result, width) in [
            ("NoResult", "PROC", None, None), ("ByteResult", "FUNC", Some("BYTE"), Some(1)),
            ("RenamedWord", "FUNC", Some("CARD"), Some(2)),
            ("PointerResult", "FUNC", Some("BYTE*"), Some(2)),
            ("ArrayResult", "FUNC", Some("BYTE"), Some(1)),
            ("Generated", "UNKNOWN", None, None),
        ] {
            let s = output.map.routine_signatures.iter().find(|s| s.name == name).unwrap();
            assert_eq!((&*s.kind, s.return_type.as_deref(), s.return_width), (kind, result, width), "{name}");
        }
        let array = output.map.routine_signatures.iter().find(|s| s.name == "ArrayResult").unwrap();
        assert_eq!((array.params[0].name.as_str(), array.params[0].type_name.as_str(), array.params[0].width),
            ("s", "CHAR*", 2));
        let proc = output.map.routine_signatures.iter().find(|s| s.name == "NoResult").unwrap();
        assert_eq!(proc.params.iter().map(|p| (p.type_name.as_str(), p.width)).collect::<Vec<_>>(),
            vec![("BYTE", 1), ("CARD", 2)]);
        output.map.routine_signatures = before.map.routine_signatures.clone();
        assert_eq!(output, before, "only diagnostic signatures may change");
        // The normal public generation path must apply the same metadata repair.
        let output = generate_output_with_config_and_runtime(&nir, 0x3000, &config, Runtime::ActionCart).unwrap();
        let word = output.map.routine_signatures.iter().find(|s| s.name == "WordResult").unwrap();
        assert_eq!((word.kind.as_str(), word.return_type.as_deref(), word.return_width), ("FUNC", Some("CARD"), Some(2)));
    }

    #[test]
    fn elided_param_home_preserves_signature_without_storage_symbol() {
        let output = generate_mir6502_source(
            "
            CARD sink

            PROC Forward(CARD value)
              sink=value
            RETURN
            ",
        );
        let signature = output
            .map
            .routine_signatures
            .iter()
            .find(|signature| signature.name == "Forward")
            .expect("Forward signature");

        assert_eq!(signature.params.len(), 1);
        assert_eq!(signature.params[0].name, "value");
        assert_eq!(signature.params[0].width, 2);
        assert!(
            !output.map.storage_symbols.iter().any(|symbol| {
                symbol.name == "value"
                    && symbol.scope
                        == crate::codegen::CodegenSymbolScope::Routine("Forward".to_string())
            }),
            "elided formal must not retain a storage symbol"
        );
    }

    #[test]
    fn elides_reassigned_write_only_param_home_and_all_its_stores() {
        let mir = materialize_mir6502_source(
            "
            BYTE FUNC Rewrite(BYTE POINTER p)
              p ==+ p^ + 3
            RETURN(p^)
            ",
        );
        let rewrite = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Rewrite")
            .expect("Rewrite routine");
        let formatted = format_program(&mir);

        assert!(matches!(
            rewrite.frame.params[0].base,
            MirStorageBase::ParamAbiOnly(ParamId(0))
        ));
        assert!(!formatted.contains("param p0"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("write-only param is ready");
    }

    #[test]
    fn elides_write_only_param_homes_in_routine_with_local_storage() {
        let mir = materialize_mir6502_source(
            "
            BYTE sink

            PROC WithLocal(BYTE n, other)
              BYTE ARRAY scratch(4)
              sink=n
              scratch(0)=other
            RETURN
            ",
        );
        let routine = mir
            .routines
            .iter()
            .find(|routine| routine.name == "WithLocal")
            .expect("WithLocal routine");
        let formatted = format_program(&mir);

        assert!(!routine.frame.locals.is_empty());
        assert!(
            routine
                .frame
                .params
                .iter()
                .all(|param| matches!(param.base, MirStorageBase::ParamAbiOnly(_)))
        );
        assert!(!formatted.contains("param p0"), "{formatted}");
        assert!(!formatted.contains("param p1"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("local-backed routine is ready");
    }

    #[test]
    fn parameter_address_escape_keeps_physical_home() {
        let mir = materialize_mir6502_source(
            "
            CARD sink

            PROC KeepAddress(BYTE value)
              sink=@value
            RETURN
            ",
        );
        let routine = mir
            .routines
            .iter()
            .find(|routine| routine.name == "KeepAddress")
            .expect("KeepAddress routine");

        assert!(matches!(
            routine.frame.params[0].base,
            MirStorageBase::Param(ParamId(0))
        ));
    }

    #[test]
    fn materialization_keeps_distinct_lea_values_when_spill_homes_are_reused() {
        let mir = materialize_mir6502_source(
            r#"
            CARD ARRAY out
            CHAR ARRAY first(0)="A"
            CHAR ARRAY second(0)="B"
            CHAR ARRAY third(0)="C"

            PROC Main()
              out=$7000
              out(0)=@first
              out(1)=@second
              out(2)=@third
            RETURN
            "#,
        );
        let formatted = format_program(&mir);

        for global in ["first", "second", "third"] {
            let id = mir
                .globals
                .iter()
                .find(|candidate| candidate.name == global)
                .map(|candidate| candidate.id)
                .expect("string global");
            assert!(
                formatted.contains(&format!("storage_addr_lo global g{}+0", id.0)),
                "missing low address byte for {global}:\n{formatted}"
            );
            assert!(
                formatted.contains(&format!("storage_addr_hi global g{}+0", id.0)),
                "missing high address byte for {global}:\n{formatted}"
            );
        }
        assert_eq!(
            mir.routines[0].frame.zero_page_allocations.len(),
            2,
            "the three non-overlapping word values should still share two byte homes"
        );
    }

    #[test]
    fn materializes_lea_word_array_index_read_without_temp_staging() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "words".to_string(),
                        kind: "CardArray".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 8,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "i".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 8 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(2),
                        name: "out".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 9 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![
                        MirTemp { id: MirTempId(0) },
                        MirTemp { id: MirTempId(1) },
                        MirTemp { id: MirTempId(2) },
                    ],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LeaAddr {
                                dst: MirDef::VTemp(MirTempId(0)),
                                target: MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                },
                                width: MirWidth::Word,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(1)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(2)),
                                src: MirAddr::ComputedIndex {
                                    base: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    index: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                    elem_size: 2,
                                    offset: 0,
                                },
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(2),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize lea word array read");

        let formatted = format_program(&mir);
        assert!(formatted.contains(
            "materialize_indexed (zp$AC),scaled_y <- word(storage_addr_lo global g0+0, storage_addr_hi global g0+0) + a*2"
        ));
        assert!(formatted.contains("a =.b load global g1+0"));
        assert!(formatted.contains("a =.b load_indirect (zp$AC),scaled_y+0"));
        assert!(formatted.contains("a =.b load_indirect (zp$AC),scaled_y+1"));
        assert!(formatted.contains("store.b global g2+0, a"));
        assert!(formatted.contains("store.b global g2+1, a"));
        assert!(!formatted.contains("store.b zp0"));
        assert!(!formatted.contains("advance (zp$AC),y"));
        assert!(!formatted.contains("lea"));
    }

    #[test]
    fn materializes_lea_word_array_index_write_without_temp_staging() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "words".to_string(),
                        kind: "CardArray".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 8,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "i".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 8 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LeaAddr {
                                dst: MirDef::VTemp(MirTempId(0)),
                                target: MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                },
                                width: MirWidth::Word,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(1)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::ComputedIndex {
                                    base: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    index: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                    elem_size: 2,
                                    offset: 0,
                                },
                                src: MirValue::ConstU16(0x1234),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize lea word array write");

        let formatted = format_program(&mir);
        assert!(formatted.contains(
            "materialize_indexed (zp$AC),scaled_y <- word(storage_addr_lo global g0+0, storage_addr_hi global g0+0) + a*2"
        ));
        assert!(formatted.contains("a =.b load global g1+0"));
        assert!(formatted.contains("store_indirect (zp$AC),scaled_y+0 a"));
        assert!(formatted.contains("store_indirect (zp$AC),scaled_y+1 a"));
        assert!(!formatted.contains("store.b zp0"));
        assert!(!formatted.contains("advance (zp$AC),y"));
        assert!(!formatted.contains("lea"));
    }

    #[test]
    fn folds_materialized_direct_byte_add_one_to_inc() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "x".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Move {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirValue::PointerCell(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::Reg(MirReg::A),
                                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                right: MirValue::ConstU8(1),
                                width: MirWidth::Byte,
                                carry_in: Some(MirCarryIn::Clear),
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize byte inc");

        let formatted = format_program(&mir);
        assert!(formatted.contains("inc.b global g0+0"));
        assert!(!formatted.contains("a =.b a add #$01"));
    }

    #[test]
    fn folds_byte_add_one_to_inc_before_call_clobbers_flags() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "x".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Take".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Move {
                                    dst: MirDef::Reg(MirReg::A),
                                    src: MirValue::PointerCell(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Byte,
                                },
                                MirOp::Binary {
                                    op: MirBinaryOp::Add,
                                    dst: MirDef::Reg(MirReg::A),
                                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                    right: MirValue::ConstU8(1),
                                    width: MirWidth::Byte,
                                    carry_in: Some(MirCarryIn::Clear),
                                    carry_out: MirCarryOut::Ignore,
                                },
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                    width: MirWidth::Byte,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: Vec::new(),
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: Vec::new(),
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize inc before call");

        let formatted = format_program(&mir);
        assert!(formatted.contains("inc.b global g0+0"), "{formatted}");
        assert!(!formatted.contains("a =.b a add #$01"), "{formatted}");
        assert!(formatted.contains("call r0"), "{formatted}");
    }

    #[test]
    fn does_not_fold_low_byte_add_one_when_carry_is_consumed() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "w".to_string(),
                    kind: "Card".to_string(),
                    width: Some(MirWidth::Word),
                    storage_size: 2,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Move {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirValue::PointerCell(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::Reg(MirReg::A),
                                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                right: MirValue::ConstU8(1),
                                width: MirWidth::Byte,
                                carry_in: Some(MirCarryIn::Clear),
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::Move {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirValue::PointerCell(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 1,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::Reg(MirReg::A),
                                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                right: MirValue::ConstU8(0),
                                width: MirWidth::Byte,
                                carry_in: Some(MirCarryIn::FromPrevious),
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 1,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize word add carry chain");

        let formatted = format_program(&mir);
        assert!(formatted.contains("a =.b a add #$01 carry_in=clear"));
        assert!(formatted.contains("a =.b a add #$00 carry_in=previous"));
        assert!(!formatted.contains("inc.b global g0+0"));
    }

    #[test]
    fn materializes_byte_add_sub_carry_facts() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "sum".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "diff".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::VTemp(MirTempId(0)),
                                left: MirValue::ConstU8(1),
                                right: MirValue::ConstU8(2),
                                width: MirWidth::Byte,
                                carry_in: None,
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Sub,
                                dst: MirDef::VTemp(MirTempId(1)),
                                left: MirValue::ConstU8(4),
                                right: MirValue::ConstU8(3),
                                width: MirWidth::Byte,
                                carry_in: None,
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize byte arithmetic");

        let formatted = format_program(&mir);
        assert!(formatted.contains("a =.b #1"));
        assert!(formatted.contains("a =.b a add #$02 carry_in=clear"));
        assert!(formatted.contains("a =.b #4"));
        assert!(formatted.contains("a =.b a sub #$03 carry_in=set"));
        assert!(!formatted.contains("spill"));
        verify_program(&mir, MirPhase::PreEmission).expect("byte arithmetic is emission-ready");
    }

    fn byte_update_program(
        op: MirBinaryOp,
        carry_in: Option<MirCarryIn>,
        carry_out: MirCarryOut,
        mem: MirMem,
        store_addr: MirAddr,
        extra_ops: Vec<MirOp>,
        terminator: MirTerminator,
    ) -> MirProgram {
        let globals = match mem {
            MirMem::Global { id, .. } => vec![MirGlobal {
                id,
                name: "g".to_string(),
                kind: "Byte".to_string(),
                width: Some(MirWidth::Byte),
                storage_size: 1,
                backing: MirGlobalBacking::Ordinary { offset: 0 },
                init: None,
            }],
            _ => Vec::new(),
        };
        let mut ops = vec![
            MirOp::Binary {
                op,
                dst: MirDef::VTemp(MirTempId(0)),
                left: MirValue::PointerCell(mem),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in,
                carry_out,
            },
            MirOp::Store {
                dst: store_addr,
                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                width: MirWidth::Byte,
            },
        ];
        ops.extend(extra_ops);
        let mut blocks = vec![MirBlock {
            id: MirBlockId(0),
            label: "bb0".to_string(),
            params: Vec::new(),
            ops,
            terminator: terminator.clone(),
        }];
        if matches!(terminator, MirTerminator::Branch { .. }) {
            blocks.push(MirBlock {
                id: MirBlockId(1),
                label: "bb1".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            });
            blocks.push(MirBlock {
                id: MirBlockId(2),
                label: "bb2".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            });
        }

        MirProgram {
            statics: Vec::new(),
            globals,
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                blocks,
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        }
    }

    fn global_byte_mem() -> MirMem {
        MirMem::Global {
            id: SymbolId(0),
            offset: 0,
        }
    }

    #[test]
    fn materializes_dead_byte_increment_to_inc() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Add,
                None,
                MirCarryOut::Ignore,
                mem.clone(),
                MirAddr::Direct(mem),
                Vec::new(),
                MirTerminator::Return,
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize byte increment");

        let formatted = format_program(&mir);
        assert!(formatted.contains("inc.b global g0+0"));
        assert!(!formatted.contains(" add #$01"));
        verify_program(&mir, MirPhase::PreEmission).expect("increment materialization is ready");
    }

    #[test]
    fn materializes_dead_byte_decrement_to_dec() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Sub,
                None,
                MirCarryOut::Ignore,
                mem.clone(),
                MirAddr::Direct(mem),
                Vec::new(),
                MirTerminator::Return,
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize byte decrement");

        let formatted = format_program(&mir);
        assert!(formatted.contains("dec.b global g0+0"));
        assert!(!formatted.contains(" sub #$01"));
        verify_program(&mir, MirPhase::PreEmission).expect("decrement materialization is ready");
    }

    #[test]
    fn materializes_byte_increment_before_z_branch_to_inc() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Add,
                None,
                MirCarryOut::Ignore,
                mem.clone(),
                MirAddr::Direct(mem),
                Vec::new(),
                MirTerminator::Branch {
                    cond: MirCond::FlagTest(MirFlagTest::ZSet),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize byte increment before z branch");

        assert!(format_program(&mir).contains("inc.b global g0+0"));
    }

    #[test]
    fn materializes_carry_producing_decrement_before_z_branch_to_dec() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Sub,
                Some(MirCarryIn::Set),
                MirCarryOut::Produce,
                mem.clone(),
                MirAddr::Direct(mem),
                Vec::new(),
                MirTerminator::Branch {
                    cond: MirCond::FlagTest(MirFlagTest::ZClear),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize carry-producing decrement before z branch");

        let formatted = format_program(&mir);
        assert!(formatted.contains("dec.b global g0+0"));
        assert!(!formatted.contains(" sub #$01"));
    }

    #[test]
    fn materializes_loaded_byte_increment_when_next_op_clobbers_flags() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "g".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "next".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(mem.clone()),
                                width: MirWidth::Byte,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::VTemp(MirTempId(1)),
                                left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                right: MirValue::ConstU8(1),
                                width: MirWidth::Byte,
                                carry_in: None,
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(mem),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize loaded byte increment");

        let formatted = format_program(&mir);
        assert!(formatted.contains("inc.b global g0+0"));
        assert!(!formatted.contains(" add #$01"));
    }

    #[test]
    fn does_not_materialize_increment_when_carry_is_live() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Add,
                None,
                MirCarryOut::Produce,
                mem.clone(),
                MirAddr::Direct(mem),
                Vec::new(),
                MirTerminator::Return,
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize carry-live increment");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("inc.b"));
        assert!(formatted.contains(" add #$01"));
    }

    #[test]
    fn materializes_increment_when_result_can_be_reloaded_from_store() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Add,
                None,
                MirCarryOut::Ignore,
                mem.clone(),
                MirAddr::Direct(mem),
                vec![MirOp::Move {
                    dst: MirDef::VTemp(MirTempId(1)),
                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                    width: MirWidth::Byte,
                }],
                MirTerminator::Return,
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize result-live increment");

        let formatted = format_program(&mir);
        assert!(formatted.contains("inc.b global g0+0"));
        assert!(!formatted.contains(" add #$01"));
    }

    #[test]
    fn does_not_materialize_increment_for_absolute_memory() {
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Add,
                None,
                MirCarryOut::Ignore,
                MirMem::Absolute(0xD000),
                MirAddr::Direct(MirMem::Absolute(0xD000)),
                Vec::new(),
                MirTerminator::Return,
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize absolute increment");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("inc.b"));
        assert!(formatted.contains("store.b $D000"));
    }

    #[test]
    fn does_not_materialize_increment_for_indirect_store() {
        let mem = global_byte_mem();
        let mir = materialize_program(
            byte_update_program(
                MirBinaryOp::Add,
                None,
                MirCarryOut::Ignore,
                mem,
                MirAddr::Deref {
                    ptr: MirValue::ConstU16(0x4000),
                    offset: 0,
                },
                Vec::new(),
                MirTerminator::Return,
            ),
            &Mir6502Config::default(),
        )
        .expect("materialize indirect increment");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("inc.b"));
        assert!(formatted.contains("store_indirect"));
    }

    #[test]
    fn materializes_one_use_load_store_without_spill() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize one-use load/store");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(formatted.contains("a =.b load global g0+0"));
        assert!(formatted.contains("store.b global g1+0, a"));
        assert_eq!(
            materialize::spill_accounting_for_routine(&mir.routines[0]).allocated,
            0
        );
        verify_program(&mir, MirPhase::PreEmission).expect("direct materialization is ready");
    }

    #[test]
    fn materializes_multi_use_load_store_without_spill() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst1".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(2),
                        name: "dst2".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 2 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 0,
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(2),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize multi-use load/store");

        let accounting = materialize::spill_accounting_for_routine(&mir.routines[0]);
        assert_eq!(accounting.allocated, 0);
        assert_eq!(accounting.written, 0);
        assert_eq!(accounting.read, 0);
        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(formatted.contains("store.b global g1+0, a"));
        assert!(formatted.contains("store.b global g2+0, a"));
        verify_program(&mir, MirPhase::PreEmission).expect("multi-use materialization is ready");
    }

    #[test]
    fn removes_unused_temp_producers_before_spilling() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: Vec::new(),
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::Binary {
                            op: MirBinaryOp::Add,
                            dst: MirDef::VTemp(MirTempId(0)),
                            left: MirValue::ConstU8(1),
                            right: MirValue::ConstU8(2),
                            width: MirWidth::Byte,
                            carry_in: None,
                            carry_out: MirCarryOut::Ignore,
                        }],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize unused temp cleanup");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(!formatted.contains(" add "));
        verify_program(&mir, MirPhase::PreEmission).expect("unused temp cleanup is ready");
    }

    #[test]
    fn collapses_single_use_temp_producers_before_spilling() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LoadImm {
                                dst: MirDef::VTemp(MirTempId(0)),
                                value: 7,
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize single-use temp cleanup");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(formatted.contains("a =.b #7"));
        assert!(formatted.contains("store.b global g0+0, a"));
        verify_program(&mir, MirPhase::PreEmission).expect("single-use temp cleanup is ready");
    }

    #[test]
    fn sinks_single_use_arithmetic_after_unrelated_call() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "dst".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Noop".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(1),
                            label: "noop".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Binary {
                                    op: MirBinaryOp::Add,
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    left: MirValue::ConstU8(1),
                                    right: MirValue::ConstU8(2),
                                    width: MirWidth::Byte,
                                    carry_in: None,
                                    carry_out: MirCarryOut::Ignore,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: Vec::new(),
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: Vec::new(),
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize sunk arithmetic");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"), "{formatted}");
        assert!(formatted.contains("call r0"), "{formatted}");
        assert!(formatted.contains("a =.b #1"), "{formatted}");
        assert!(
            formatted.contains("a =.b a add #$02 carry_in=clear"),
            "{formatted}"
        );
        assert!(formatted.contains("store.b global g0+0, a"), "{formatted}");
        assert!(
            formatted.find("call r0").unwrap() < formatted.find("a =.b #1").unwrap(),
            "{formatted}"
        );
        verify_program(&mir, MirPhase::PreEmission).expect("sunk arithmetic is ready");
    }

    #[test]
    fn reuses_non_overlapping_basic_block_homes() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: (0..4)
                    .map(|id| MirGlobal {
                        id: SymbolId(id),
                        name: format!("g{id}"),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: id as u16 },
                        init: None,
                    })
                    .collect(),
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame {
                        spills: vec![MirSpillId(0), MirSpillId(2)],
                        ..MirFrame::default()
                    },
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 1,
                                width: MirWidth::Byte,
                            },
                            MirOp::Barrier {
                                effects: MirEffects::default(),
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Spill {
                                    id: MirSpillId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 9,
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(2),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirAddr::Direct(MirMem::Spill {
                                    id: MirSpillId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 2,
                                width: MirWidth::Byte,
                            },
                            MirOp::Barrier {
                                effects: MirEffects::default(),
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Spill {
                                    id: MirSpillId(2),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 9,
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(3),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirAddr::Direct(MirMem::Spill {
                                    id: MirSpillId(2),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize block-local spill coloring");

        let accounting = materialize::spill_accounting_for_routine(&mir.routines[0]);
        let formatted = format_program(&mir);
        assert_eq!(accounting.allocated, 0, "{formatted}");
        assert!(formatted.contains("zp0 -> $E0 size=1"), "{formatted}");
        assert!(formatted.contains("store.b zp0, a"), "{formatted}");
        assert!(formatted.contains("a =.b load zp0"), "{formatted}");
        assert!(!formatted.contains("spill"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("colored spills are ready");
    }

    #[test]
    fn forwards_accumulator_for_repeated_spill_loads() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "dst0".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst1".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LoadImm {
                                dst: MirDef::VTemp(MirTempId(0)),
                                value: 7,
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize accumulator spill forwarding");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(!formatted.contains("a =.b load spill sp0+0"));
        assert!(formatted.contains("store.b global g0+0, a"));
        assert!(formatted.contains("store.b global g1+0, a"));
        verify_program(&mir, MirPhase::PreEmission).expect("forwarded spills are ready");
    }

    #[test]
    fn removes_dead_spill_store_after_accumulator_forwarding() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "src".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame {
                        spills: vec![MirSpillId(0)],
                        fixed_zero_page: vec![MirFixedZpSlot(0xE6)],
                        ..MirFrame::default()
                    },
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Spill {
                                    id: MirSpillId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::A),
                                src: MirAddr::Direct(MirMem::Spill {
                                    id: MirSpillId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::Y),
                                value: 0,
                                width: MirWidth::Byte,
                            },
                            MirOp::StoreIndirect {
                                consumer: MirAddressConsumer::IndirectIndexedY(
                                    MirPointerPair::Fixed {
                                        lo: MirFixedZpSlot(0xE6),
                                    },
                                ),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                offset: 0,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize dead spill store pruning");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(formatted.contains("a =.b load global g0+0"));
        assert!(formatted.contains("store_indirect (zp$E6),y+0 a"));
        verify_program(&mir, MirPhase::PreEmission).expect("dead spill store pruning is ready");
    }

    #[test]
    fn forwards_accumulator_across_short_byte_op_chain() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![
                        MirTemp { id: MirTempId(0) },
                        MirTemp { id: MirTempId(1) },
                        MirTemp { id: MirTempId(2) },
                    ],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::VTemp(MirTempId(1)),
                                left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                right: MirValue::ConstU8(1),
                                width: MirWidth::Byte,
                                carry_in: Some(MirCarryIn::Clear),
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::And,
                                dst: MirDef::VTemp(MirTempId(2)),
                                left: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                right: MirValue::ConstU8(0x0f),
                                width: MirWidth::Byte,
                                carry_in: None,
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize accumulator op chain");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(!formatted.contains("zp0"));
        assert!(formatted.contains("a =.b load global g0+0"));
        assert!(formatted.contains("a =.b a add #$01"));
        assert!(formatted.contains("a =.b a and #$0F"));
        assert!(formatted.contains("store.b global g1+0, a"));
        verify_program(&mir, MirPhase::PreEmission).expect("forwarded op chain is ready");
    }

    #[test]
    fn keeps_byte_op_chain_home_when_intermediate_is_reused() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst0".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(2),
                        name: "dst1".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 2 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![
                        MirTemp { id: MirTempId(0) },
                        MirTemp { id: MirTempId(1) },
                        MirTemp { id: MirTempId(2) },
                    ],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::VTemp(MirTempId(1)),
                                left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                right: MirValue::ConstU8(1),
                                width: MirWidth::Byte,
                                carry_in: Some(MirCarryIn::Clear),
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Xor,
                                dst: MirDef::VTemp(MirTempId(2)),
                                left: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                right: MirValue::ConstU8(0x80),
                                width: MirWidth::Byte,
                                carry_in: None,
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(2),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize reused byte op chain");

        let formatted = format_program(&mir);
        assert!(formatted.contains("store.b zp0, a"));
        assert!(formatted.contains("a =.b load zp0"));
        assert!(formatted.contains("store.b global g1+0, a"));
        assert!(formatted.contains("store.b global g2+0, a"));
        verify_program(&mir, MirPhase::PreEmission).expect("reused chain home is ready");
    }

    #[test]
    fn rematerializes_zero_page_pointer_temp_for_deref_after_call() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "screen".to_string(),
                    kind: "BytePointer".to_string(),
                    width: Some(MirWidth::Word),
                    storage_size: 2,
                    backing: MirGlobalBacking::Absolute(0x00E6),
                    init: None,
                }],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Word,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(1)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: Vec::new(),
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: Vec::new(),
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                                MirOp::Store {
                                    dst: MirAddr::Deref {
                                        ptr: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                        offset: 0,
                                    },
                                    src: MirValue::ConstU8(0x41),
                                    width: MirWidth::Byte,
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Noop".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(1),
                            label: "bb1".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize zero page pointer deref after call");

        let formatted = format_program(&mir);
        assert!(formatted.contains("call r1"));
        assert!(formatted.contains("store_indirect (zp$E6),y+0 a"));
        assert!(!formatted.contains("spill"));
        assert!(!formatted.contains("fixed_zp $AC"));
        assert!(!formatted.contains("fixed_zp $AD"));
        verify_program(&mir, MirPhase::PreEmission).expect("zero page pointer deref is ready");
    }

    #[test]
    fn sinks_chain_after_original_temp_last_use_without_spill() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "dst0".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst1".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LoadImm {
                                dst: MirDef::VTemp(MirTempId(0)),
                                value: 7,
                                width: MirWidth::Byte,
                            },
                            MirOp::Binary {
                                op: MirBinaryOp::Add,
                                dst: MirDef::VTemp(MirTempId(1)),
                                left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                right: MirValue::ConstU8(1),
                                width: MirWidth::Byte,
                                carry_in: Some(MirCarryIn::Clear),
                                carry_out: MirCarryOut::Ignore,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize reused accumulator op chain");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("store.b zp0, a"));
        assert!(!formatted.contains("load zp0"));
        assert!(!formatted.contains("spill"));
        let first_store = formatted
            .find("store.b global g0+0, a")
            .expect("original value is stored first");
        let add = formatted
            .find("a =.b a add #$01")
            .expect("the chain producer remains in A");
        let second_store = formatted
            .find("store.b global g1+0, a")
            .expect("chain result is stored last");
        assert!(first_store < add && add < second_store);
        verify_program(&mir, MirPhase::PreEmission).expect("reused chain spill is ready");
    }

    #[test]
    fn forwards_immediate_temp_consumer_to_x_register() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "src".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Byte,
                                },
                                MirOp::Move {
                                    dst: MirDef::Reg(MirReg::X),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                                MirOp::LoadImm {
                                    dst: MirDef::Reg(MirReg::A),
                                    value: 0,
                                    width: MirWidth::Byte,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(1)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: vec![
                                            MirArgHome::Reg(MirReg::A),
                                            MirArgHome::Reg(MirReg::X),
                                        ],
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: vec![
                                        MirCallArg {
                                            value: MirValue::Def(MirDef::Reg(MirReg::A)),
                                            width: MirWidth::Byte,
                                            home: MirArgHome::Reg(MirReg::A),
                                        },
                                        MirCallArg {
                                            value: MirValue::Def(MirDef::Reg(MirReg::X)),
                                            width: MirWidth::Byte,
                                            home: MirArgHome::Reg(MirReg::X),
                                        },
                                    ],
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Sink".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize X register temp consumer");

        let formatted = format_program(&mir);
        assert!(formatted.contains("x =.b load global g0+0"));
        assert!(!formatted.contains("spill"));
        assert!(!formatted.contains("zp"));
        verify_program(&mir, MirPhase::PreEmission).expect("X consumer forwarding is ready");
    }

    #[test]
    fn does_not_forward_spill_load_across_call() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Callee".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Byte,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: Vec::new(),
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: Vec::new(),
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(1),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize call barrier spill forwarding");

        assert!(format_program(&mir).contains("a =.b load spill sp0+0"));
        verify_program(&mir, MirPhase::PreEmission).expect("call barrier spill reload is ready");
    }

    #[test]
    fn does_not_forward_spill_load_after_a_clobber() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Byte,
                            },
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 9,
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize A clobber spill forwarding");

        let formatted = format_program(&mir);
        assert!(formatted.contains("a =.b load global g0+0"), "{formatted}");
        assert!(formatted.contains("store.b global g1+0, a"), "{formatted}");
        assert!(!formatted.contains("spill"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("A clobber spill reload is ready");
    }

    #[test]
    fn preserves_temp_values_used_across_blocks() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "g".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                    blocks: vec![
                        MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![MirOp::LoadImm {
                                dst: MirDef::VTemp(MirTempId(0)),
                                value: 1,
                                width: MirWidth::Byte,
                            }],
                            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
                        },
                        MirBlock {
                            id: MirBlockId(1),
                            label: "bb1".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                                MirOp::LoadImm {
                                    dst: MirDef::VTemp(MirTempId(1)),
                                    value: 2,
                                    width: MirWidth::Byte,
                                },
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                    width: MirWidth::Byte,
                                },
                            ],
                            terminator: MirTerminator::Return,
                        },
                    ],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize cross-block spill coloring guard");

        let accounting = materialize::spill_accounting_for_routine(&mir.routines[0]);
        // Keeping the entry definition permits the existing edge propagation
        // to carry #1 in A. Previously cleanup removed that definition and
        // left a single allocated-but-unwritten spill in its successor.
        assert_eq!(accounting.allocated, 0);
        let formatted = format_program(&mir);
        assert!(formatted.contains("a =.b #1"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("cross-block spills are ready");
    }

    #[test]
    fn materializes_one_use_call_result_store_without_spill() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "dst".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Callee".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: Vec::new(),
                                        result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: Vec::new(),
                                    result: Some(MirCallResult {
                                        dst: MirDef::VTemp(MirTempId(0)),
                                        width: MirWidth::Byte,
                                        home: MirResultHome::ReturnSlot { offset: 0 },
                                    }),
                                    effects: MirEffects::default(),
                                },
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize call-result store");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(formatted.contains("call r0"));
        assert!(formatted.contains("a =.b load fixed_zp $A0"));
        assert!(formatted.contains("store.b global g0+0, a"));
        assert_eq!(
            materialize::spill_accounting_for_routine(&mir.routines[1]).allocated,
            0
        );
        verify_program(&mir, MirPhase::PreEmission).expect("call-result materialization is ready");
    }

    #[test]
    fn materializes_one_use_call_result_indirect_store_without_spill() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "ptr".to_string(),
                    kind: "Byte Pointer".to_string(),
                    width: Some(MirWidth::Word),
                    storage_size: 2,
                    backing: MirGlobalBacking::Absolute(0x00E6),
                    init: None,
                }],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Callee".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: Vec::new(),
                                        result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: Vec::new(),
                                    result: Some(MirCallResult {
                                        dst: MirDef::VTemp(MirTempId(0)),
                                        width: MirWidth::Byte,
                                        home: MirResultHome::ReturnSlot { offset: 0 },
                                    }),
                                    effects: MirEffects::default(),
                                },
                                MirOp::Store {
                                    dst: MirAddr::PointerCell {
                                        ptr: MirMem::Global {
                                            id: SymbolId(0),
                                            offset: 0,
                                        },
                                        offset: 2,
                                    },
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize call-result indirect store");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"));
        assert!(formatted.contains("call r0"));
        assert!(formatted.contains("a =.b load fixed_zp $A0"));
        assert!(
            formatted.contains("store_indirect (zp$E6),y+2 a"),
            "{formatted}"
        );
        assert_eq!(
            materialize::spill_accounting_for_routine(&mir.routines[1]).allocated,
            0
        );
        verify_program(&mir, MirPhase::PreEmission)
            .expect("call-result indirect materialization is ready");
    }

    #[test]
    fn materializes_one_use_call_arg_producers_without_spill() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Card Pointer".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "Byte Array".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 16,
                        backing: MirGlobalBacking::Ordinary { offset: 2 },
                        init: None,
                    },
                ],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Take".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![
                            MirTemp { id: MirTempId(0) },
                            MirTemp { id: MirTempId(1) },
                            MirTemp { id: MirTempId(2) },
                        ],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Word,
                                },
                                MirOp::LeaAddr {
                                    dst: MirDef::VTemp(MirTempId(1)),
                                    target: MirMem::Global {
                                        id: SymbolId(1),
                                        offset: 0,
                                    },
                                    width: MirWidth::Word,
                                },
                                MirOp::LoadImm {
                                    dst: MirDef::VTemp(MirTempId(2)),
                                    value: 8,
                                    width: MirWidth::Byte,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: vec![
                                            MirArgHome::RegisterPair {
                                                lo: MirReg::A,
                                                hi: MirReg::X,
                                            },
                                            MirArgHome::BytePair {
                                                lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                                                hi: Box::new(MirArgHome::FixedZeroPage(
                                                    MirFixedZpSlot(0xA3),
                                                )),
                                            },
                                            MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA4)),
                                        ],
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: vec![
                                        MirCallArg {
                                            value: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                            width: MirWidth::Word,
                                            home: MirArgHome::RegisterPair {
                                                lo: MirReg::A,
                                                hi: MirReg::X,
                                            },
                                        },
                                        MirCallArg {
                                            value: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                            width: MirWidth::Word,
                                            home: MirArgHome::BytePair {
                                                lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                                                hi: Box::new(MirArgHome::FixedZeroPage(
                                                    MirFixedZpSlot(0xA3),
                                                )),
                                            },
                                        },
                                        MirCallArg {
                                            value: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                            width: MirWidth::Byte,
                                            home: MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA4)),
                                        },
                                    ],
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize call-arg producer folding");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"), "{formatted}");
        assert!(formatted.contains("a =.b load global g0+0"), "{formatted}");
        assert!(formatted.contains("x =.b load global g0+1"), "{formatted}");
        assert!(
            formatted.contains("y =.b storage_addr_lo global g1+0"),
            "{formatted}"
        );
        assert!(
            formatted.contains("a =.b storage_addr_hi global g1+0"),
            "{formatted}"
        );
        assert!(formatted.contains("store.b fixed_zp $A3, a"), "{formatted}");
        assert!(formatted.contains("a =.b #8"), "{formatted}");
        assert!(formatted.contains("store.b fixed_zp $A4, a"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("call args are emission-ready");
    }

    #[test]
    fn materializes_one_use_binary_call_arg_producers_without_spill() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "x".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "y".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 2 },
                        init: None,
                    },
                ],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Take".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: (0..6).map(|id| MirTemp { id: MirTempId(id) }).collect(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Word,
                                },
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(1)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(1),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Word,
                                },
                                MirOp::Binary {
                                    op: MirBinaryOp::Add,
                                    dst: MirDef::VTemp(MirTempId(2)),
                                    left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    right: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                    width: MirWidth::Word,
                                    carry_in: None,
                                    carry_out: MirCarryOut::Ignore,
                                },
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(3)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Word,
                                },
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(4)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(1),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Word,
                                },
                                MirOp::Binary {
                                    op: MirBinaryOp::Sub,
                                    dst: MirDef::VTemp(MirTempId(5)),
                                    left: MirValue::Def(MirDef::VTemp(MirTempId(3))),
                                    right: MirValue::Def(MirDef::VTemp(MirTempId(4))),
                                    width: MirWidth::Word,
                                    carry_in: None,
                                    carry_out: MirCarryOut::Ignore,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: vec![
                                            MirArgHome::RegisterPair {
                                                lo: MirReg::A,
                                                hi: MirReg::X,
                                            },
                                            MirArgHome::Reg(MirReg::Y),
                                        ],
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: vec![
                                        MirCallArg {
                                            value: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                                            width: MirWidth::Word,
                                            home: MirArgHome::RegisterPair {
                                                lo: MirReg::A,
                                                hi: MirReg::X,
                                            },
                                        },
                                        MirCallArg {
                                            value: MirValue::Def(MirDef::VTemp(MirTempId(5))),
                                            width: MirWidth::Byte,
                                            home: MirArgHome::Reg(MirReg::Y),
                                        },
                                    ],
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize binary call-arg producer folding");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"), "{formatted}");
        assert!(formatted.contains("y =.b a"), "{formatted}");
        assert!(formatted.contains("store.b fixed_zp $A0, a"), "{formatted}");
        assert!(formatted.contains("x =.b a"), "{formatted}");
        assert!(formatted.contains("a =.b load fixed_zp $A0"), "{formatted}");
        assert!(formatted.contains("call r0 args=[a.b -> a, x.b -> x, y.b -> y]"));
        verify_program(&mir, MirPhase::PreEmission).expect("binary call args are emission-ready");
    }

    #[test]
    fn rematerializes_later_call_arg_address_after_call() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "dst".to_string(),
                    kind: "Byte Array".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 16,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Noop".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(1),
                            label: "noop".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Take".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(2),
                            label: "take".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(2),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::LeaAddr {
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    target: MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    },
                                    width: MirWidth::Word,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: Vec::new(),
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: Vec::new(),
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(1)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: vec![MirArgHome::RegisterPair {
                                            lo: MirReg::A,
                                            hi: MirReg::X,
                                        }],
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: vec![MirCallArg {
                                        value: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                        width: MirWidth::Word,
                                        home: MirArgHome::RegisterPair {
                                            lo: MirReg::A,
                                            hi: MirReg::X,
                                        },
                                    }],
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize call-arg address rematerialization");

        let formatted = format_program(&mir);
        assert!(!formatted.contains("spill"), "{formatted}");
        assert!(formatted.contains("call r0"), "{formatted}");
        assert!(
            formatted.contains("a =.b storage_addr_lo global g0+0"),
            "{formatted}"
        );
        assert!(
            formatted.contains("x =.b storage_addr_hi global g0+0"),
            "{formatted}"
        );
        assert!(formatted.contains("call r1"), "{formatted}");
        assert!(
            formatted.find("call r0").unwrap()
                < formatted.find("a =.b storage_addr_lo global g0+0").unwrap(),
            "{formatted}"
        );
        verify_program(&mir, MirPhase::PreEmission).expect("call arg address is emission-ready");
    }

    #[test]
    fn keeps_call_arg_producer_spilled_when_reused_after_call() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "src".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "dst".to_string(),
                        kind: "Byte".to_string(),
                        width: Some(MirWidth::Byte),
                        storage_size: 1,
                        backing: MirGlobalBacking::Ordinary { offset: 1 },
                        init: None,
                    },
                ],
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Take".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: vec![MirTemp { id: MirTempId(0) }],
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Load {
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    src: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    width: MirWidth::Byte,
                                },
                                MirOp::Call {
                                    additional_results: Vec::new(),
                                    target: MirCallTarget::Routine(RoutineId(0)),
                                    abi: MirCallAbi {
                                        library: None,
                                        additional_results: Vec::new(),
                                        params: vec![MirArgHome::Reg(MirReg::A)],
                                        result: None,
                                        clobbers: MirRegisterSet::default(),
                                        preserves: MirRegisterSet::default(),
                                    },
                                    args: vec![MirCallArg {
                                        value: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                        width: MirWidth::Byte,
                                        home: MirArgHome::Reg(MirReg::A),
                                    }],
                                    result: None,
                                    effects: MirEffects::default(),
                                },
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(1),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                            ],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize reused call arg producer");

        let formatted = format_program(&mir);
        assert!(formatted.contains("spill"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("reused call arg remains valid");
    }

    #[test]
    fn materializes_word_call_arg_to_canonical_register_pair() {
        let mir = materialize_program(
            MirProgram {
                statics: vec![MirStatic {
                    id: SymbolId(0),
                    name: "__str".to_string(),
                    ty: "Char*".to_string(),
                    image: MirDataImage {
                        bytes: b"HI\0".to_vec(),
                        relocations: Vec::new(),
                    },
                    display: "\"HI\"".to_string(),
                    alignment: 1,
                    mutable: false,
                    section: "rodata".to_string(),
                }],
                globals: Vec::new(),
                routines: vec![
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(0),
                        name: "Take".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                    MirRoutine {
                        direct_result_abi: None,
                        scalar_signature: None,
                        inline: Default::default(),
                        id: RoutineId(1),
                        name: "Main".to_string(),
                        abi: MirRoutineAbi::Action,
                        frame: MirFrame::default(),
                        temps: Vec::new(),
                        blocks: vec![MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![MirOp::Call {
                                additional_results: Vec::new(),
                                target: MirCallTarget::Routine(RoutineId(0)),
                                abi: MirCallAbi {
                                    library: None,
                                    additional_results: Vec::new(),
                                    params: vec![MirArgHome::RegisterPair {
                                        lo: MirReg::A,
                                        hi: MirReg::X,
                                    }],
                                    result: None,
                                    clobbers: MirRegisterSet::default(),
                                    preserves: MirRegisterSet::default(),
                                },
                                args: vec![MirCallArg {
                                    value: MirValue::StaticAddr(SymbolId(0)),
                                    width: MirWidth::Word,
                                    home: MirArgHome::RegisterPair {
                                        lo: MirReg::A,
                                        hi: MirReg::X,
                                    },
                                }],
                                result: None,
                                effects: MirEffects::default(),
                            }],
                            terminator: MirTerminator::Return,
                        }],
                        effects: MirEffects::default(),
                    },
                ],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize canonical word call arg");

        let formatted = format_program(&mir);
        assert!(
            formatted.contains("a =.b storage_addr_lo static s0+0"),
            "{formatted}"
        );
        assert!(
            formatted.contains("x =.b storage_addr_hi static s0+0"),
            "{formatted}"
        );
        assert!(formatted.contains("call r0 args=[a.b -> a, x.b -> x]"));
        assert!(!formatted.contains("stack $0000"), "{formatted}");
        verify_program(&mir, MirPhase::PreEmission).expect("call arg is emission-ready");
    }

    #[test]
    fn materializes_word_pointer_deref_read_to_indirect_y() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![
                    MirGlobal {
                        id: SymbolId(0),
                        name: "p".to_string(),
                        kind: "Card Pointer".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 0 },
                        init: None,
                    },
                    MirGlobal {
                        id: SymbolId(1),
                        name: "x".to_string(),
                        kind: "Card".to_string(),
                        width: Some(MirWidth::Word),
                        storage_size: 2,
                        backing: MirGlobalBacking::Ordinary { offset: 2 },
                        init: None,
                    },
                ],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::ConstU16(0x0580),
                                width: MirWidth::Word,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Word,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(1)),
                                src: MirAddr::Deref {
                                    ptr: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    offset: 0,
                                },
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(1),
                                    offset: 0,
                                }),
                                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize pointer deref read");

        verify_program(&mir, MirPhase::PreEmission).expect("pointer deref is emission-ready");

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit pointer deref read");
        let bytes = emitter.finish().expect("finish emitter");
        assert!(bytes.windows(2).any(|bytes| bytes == [0xB1, 0xAC]));
        assert!(bytes.windows(2).any(|bytes| bytes == [0xA0, 0x00]));
        assert!(bytes.windows(2).any(|bytes| bytes == [0xC8, 0xB1]));
    }

    #[test]
    fn materializes_word_pointer_deref_write_to_indirect_y() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "p".to_string(),
                    kind: "Card Pointer".to_string(),
                    width: Some(MirWidth::Word),
                    storage_size: 2,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }],
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                src: MirValue::ConstU16(0x0580),
                                width: MirWidth::Word,
                            },
                            MirOp::Load {
                                dst: MirDef::VTemp(MirTempId(0)),
                                src: MirAddr::Direct(MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                }),
                                width: MirWidth::Word,
                            },
                            MirOp::Store {
                                dst: MirAddr::Deref {
                                    ptr: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    offset: 0,
                                },
                                src: MirValue::ConstU16(0x1234),
                                width: MirWidth::Word,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize pointer deref write");

        verify_program(&mir, MirPhase::PreEmission).expect("pointer deref write is emission-ready");

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit pointer deref write");
        let bytes = emitter.finish().expect("finish emitter");
        assert!(
            bytes
                .windows(5)
                .any(|bytes| bytes == [0xAD, 0x00, 0x30, 0x85, 0xAC])
        );
        assert!(
            bytes
                .windows(5)
                .any(|bytes| bytes == [0xAD, 0x01, 0x30, 0x85, 0xAD])
        );
        assert!(
            !bytes
                .windows(5)
                .any(|bytes| bytes == [0xAD, 0x02, 0x30, 0x85, 0xAC])
        );
        assert!(
            !bytes
                .windows(5)
                .any(|bytes| bytes == [0xAD, 0x03, 0x30, 0x85, 0xAD])
        );
        assert!(
            bytes
                .windows(4)
                .any(|bytes| bytes == [0xA0, 0x00, 0x91, 0xAC])
        );
        assert!(bytes.windows(3).any(|bytes| bytes == [0xC8, 0x91, 0xAC]));
        assert!(bytes.windows(2).any(|bytes| bytes == [0x91, 0xAC]));
        assert!(bytes.windows(2).any(|bytes| bytes == [0xA9, 0x34]));
        assert!(bytes.windows(2).any(|bytes| bytes == [0xA9, 0x12]));
    }

    #[test]
    fn materializes_helper_binary_and_byte_eq_branch() {
        let mir = materialize_program(
            MirProgram {
                statics: Vec::new(),
                globals: vec![MirGlobal {
                    id: SymbolId(0),
                    name: "product".to_string(),
                    kind: "Byte".to_string(),
                    width: Some(MirWidth::Byte),
                    storage_size: 1,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: None,
                }],
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }],
                    blocks: vec![
                        MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::Binary {
                                    op: MirBinaryOp::Mul,
                                    dst: MirDef::VTemp(MirTempId(0)),
                                    left: MirValue::ConstU8(3),
                                    right: MirValue::ConstU8(5),
                                    width: MirWidth::Byte,
                                    carry_in: None,
                                    carry_out: MirCarryOut::Ignore,
                                },
                                MirOp::Store {
                                    dst: MirAddr::Direct(MirMem::Global {
                                        id: SymbolId(0),
                                        offset: 0,
                                    }),
                                    src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                                    width: MirWidth::Byte,
                                },
                                MirOp::Compare {
                                    dst: MirCondDest::Temp(MirTempId(1)),
                                    op: MirCompareOp::Eq,
                                    left: MirValue::ConstU8(1),
                                    right: MirValue::ConstU8(1),
                                    width: MirWidth::Byte,
                                    signed: false,
                                },
                            ],
                            terminator: MirTerminator::Branch {
                                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(
                                    1,
                                )))),
                                then_edge: MirEdge::plain(MirBlockId(1)),
                                else_edge: MirEdge::plain(MirBlockId(2)),
                            },
                        },
                        MirBlock {
                            id: MirBlockId(1),
                            label: "then".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        },
                        MirBlock {
                            id: MirBlockId(2),
                            label: "else".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        },
                    ],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            },
            &Mir6502Config::default(),
        )
        .expect("materialize helper and branch");

        let formatted = format_program(&mir);
        assert!(formatted.contains("helper mul"));
        assert!(
            formatted.contains("branch fused b0:") && formatted.contains("z_set ? b1 : b2"),
            "{formatted}"
        );
        assert_eq!(mir.runtime_helpers.len(), 1);
        assert!(matches!(
            mir.runtime_helpers[0].target,
            MirRuntimeHelperTarget::KnownAbsolute(0xA000)
        ));
        verify_program(&mir, MirPhase::PreEmission).expect("resolved helper target verifies");
    }

    #[test]
    fn peephole_compare_branch_fusion_can_be_disabled() {
        let config = Mir6502Config {
            enable_peepholes: false,
            ..Mir6502Config::default()
        };
        let mir = materialize_program(compare_branch_program(Vec::new()), &config)
            .expect("materialize without peepholes");

        let formatted = format_program(&mir);
        assert!(formatted.contains("branch bool v0 ? b1 : b2"));
        assert!(!formatted.contains("branch fused"));
    }

    #[test]
    fn peephole_compare_branch_fusion_preserves_barriers() {
        let mir = materialize_program(
            compare_branch_program(vec![MirOp::Barrier {
                effects: MirEffects::default(),
            }]),
            &Mir6502Config::default(),
        )
        .expect("materialize with barrier");

        let formatted = format_program(&mir);
        assert!(formatted.contains("barrier effects="));
        // The captured Boolean now has an explicit load/test after the barrier;
        // it must not borrow the original compare's flags across that barrier.
        assert!(formatted.contains("branch flag z_clear"), "{formatted}");
        assert!(!formatted.contains("branch fused"));
    }

    fn compare_branch_program(mut extra_ops: Vec<MirOp>) -> MirProgram {
        let mut ops = vec![MirOp::Compare {
            dst: MirCondDest::Temp(MirTempId(0)),
            op: MirCompareOp::Eq,
            left: MirValue::ConstU8(1),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            signed: false,
        }];
        ops.append(&mut extra_ops);
        MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: vec![MirTemp { id: MirTempId(0) }],
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops,
                        terminator: MirTerminator::Branch {
                            cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                            then_edge: MirEdge::plain(MirBlockId(1)),
                            else_edge: MirEdge::plain(MirBlockId(2)),
                        },
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "then".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(2),
                        label: "else".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        }
    }

    #[test]
    fn pre_emission_rejects_abstract_values_and_conditions() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: vec![MirTemp { id: MirTempId(0) }],
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::LoadImm {
                            dst: MirDef::VTemp(MirTempId(0)),
                            value: 1,
                            width: MirWidth::Word,
                        }],
                        terminator: MirTerminator::Branch {
                            cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                            then_edge: MirEdge::plain(MirBlockId(1)),
                            else_edge: MirEdge::plain(MirBlockId(1)),
                        },
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "done".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: vec![MirRuntimeHelperDecl {
                binding: None,
                additional_results: Vec::new(),
                helper: MirRuntimeHelper::Mul,
                target: MirRuntimeHelperTarget::Deferred,
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                effects: MirEffects::default(),
            }],
        };

        let diagnostics = verify_program(&mir, MirPhase::PreEmission)
            .expect_err("pre-emission rejects pseudo MIR");
        let messages = diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(messages.contains("deferred runtime helper targets"));
        assert!(messages.contains("abstract bool branch conditions"));
        assert!(messages.contains("virtual temp `v0`"));
        assert!(messages.contains("word-width pseudo ops"));
    }

    #[test]
    fn emits_simple_pre_emission_byte_program() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: vec![MirGlobal {
                id: SymbolId(0),
                name: "b".to_string(),
                kind: "Byte".to_string(),
                width: Some(MirWidth::Byte),
                storage_size: 1,
                backing: MirGlobalBacking::Ordinary { offset: 0 },
                init: None,
            }],
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 7,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Global {
                                id: SymbolId(0),
                                offset: 0,
                            }),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        let summary = emit_program(&mir, &mut emitter).expect("emit pre-emission MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x00, 0xA9, 0x07, 0x8D, 0x00, 0x30, 0x60]);
        assert_eq!(summary.routine_addresses[0].address, 0x3001);
        assert_eq!(summary.routine_ranges[0].start, 0x3001);
        assert_eq!(summary.routine_ranges[0].end, 0x3007);
        assert_eq!(summary.storage_symbols[0].name, "b");
        assert_eq!(summary.storage_symbols[0].address, 0x3000);
        assert_eq!(summary.storage_symbols[0].size, 1);
        assert_eq!(
            summary.source_ranges[0].kind,
            crate::codegen::CodegenSourceRangeKind::Routine
        );
        assert_eq!(summary.source_ranges[0].start, 0x3001);
    }

    #[test]
    fn mir6502_emission_preserves_absolute_global_aliases() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: vec![MirGlobal {
                id: SymbolId(0),
                name: "COLOR".to_string(),
                kind: "Byte".to_string(),
                width: Some(MirWidth::Byte),
                storage_size: 1,
                backing: MirGlobalBacking::Absolute(0x02C8),
                init: None,
            }],
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 10,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Global {
                                id: SymbolId(0),
                                offset: 0,
                            }),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit absolute alias MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xA9, 0x0A, 0x8D, 0xC8, 0x02, 0x60]);
    }

    #[test]
    fn mir6502_emission_writes_static_bytes_once() {
        let mir = MirProgram {
            statics: vec![MirStatic {
                id: SymbolId(0),
                name: "s".to_string(),
                ty: "Byte[]".to_string(),
                image: MirDataImage {
                    bytes: vec![1, 2, 3],
                    relocations: Vec::new(),
                },
                display: "[$01,$02,$03]".to_string(),
                alignment: 1,
                mutable: false,
                section: "rodata".to_string(),
            }],
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::Load {
                        dst: MirDef::Reg(MirReg::A),
                        src: MirAddr::Direct(MirMem::Static {
                            id: SymbolId(0),
                            offset: 1,
                        }),
                        width: MirWidth::Byte,
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit static MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![1, 2, 3, 0xAD, 0x01, 0x30, 0x60]);
    }

    #[test]
    fn mir6502_emission_uses_direct_fixed_zero_page_opcodes() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x80)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 0x55,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x80))),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit fixed zero-page MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xA9, 0x55, 0x85, 0x80, 0x60]);
    }

    #[test]
    fn mir6502_emission_places_direct_local_storage() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    locals: vec![MirStorageSlot {
                        purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                        id: MirStorageId(0),
                        name: Some("local".to_string()),
                        storage: MirStorageClass::Scalar,
                        storage_size: 1,
                        scalar_width: Some(MirWidth::Byte),
                        base: MirStorageBase::Local(LocalId(0)),
                        offset: 0,
                        mutable: true,
                        init: None,
                    }],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 4,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Local {
                                id: LocalId(0),
                                offset: 0,
                            }),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit local storage MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x00, 0xA9, 0x04, 0x8D, 0x00, 0x30, 0x60]);
    }

    #[test]
    fn mir6502_emission_emits_direct_byte_arithmetic() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 4,
                            width: MirWidth::Byte,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::Add,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::ConstU8(3),
                            width: MirWidth::Byte,
                            carry_in: Some(MirCarryIn::Clear),
                            carry_out: MirCarryOut::Ignore,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit direct arithmetic MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(
            bytes,
            vec![0xA9, 0x04, 0x18, 0x69, 0x03, 0x8D, 0x00, 0x40, 0x60]
        );
    }

    #[test]
    fn mir6502_emission_emits_byte_sub_and_logic() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 0x10,
                            width: MirWidth::Byte,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::Sub,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::ConstU8(0x03),
                            width: MirWidth::Byte,
                            carry_in: Some(MirCarryIn::Set),
                            carry_out: MirCarryOut::Ignore,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::And,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::ConstU8(0x0F),
                            width: MirWidth::Byte,
                            carry_in: None,
                            carry_out: MirCarryOut::Ignore,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::Or,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::ConstU8(0x80),
                            width: MirWidth::Byte,
                            carry_in: None,
                            carry_out: MirCarryOut::Ignore,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::Xor,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::ConstU8(0xFF),
                            width: MirWidth::Byte,
                            carry_in: None,
                            carry_out: MirCarryOut::Ignore,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit byte sub/logic MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(
            bytes,
            vec![
                0xA9, 0x10, 0x38, 0xE9, 0x03, 0x29, 0x0F, 0x09, 0x80, 0x49, 0xFF, 0x60,
            ]
        );
    }

    #[test]
    fn mir6502_emission_emits_eq_ne_and_carry_flag_branches() {
        fn branch_program(test: MirFlagTest) -> Vec<u8> {
            let mir = MirProgram {
                statics: Vec::new(),
                globals: Vec::new(),
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![
                        MirBlock {
                            id: MirBlockId(0),
                            label: "bb0".to_string(),
                            params: Vec::new(),
                            ops: vec![
                                MirOp::LoadImm {
                                    dst: MirDef::Reg(MirReg::A),
                                    value: 5,
                                    width: MirWidth::Byte,
                                },
                                MirOp::Compare {
                                    dst: MirCondDest::Flags,
                                    op: MirCompareOp::Eq,
                                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                    right: MirValue::ConstU8(5),
                                    width: MirWidth::Byte,
                                    signed: false,
                                },
                            ],
                            terminator: MirTerminator::Branch {
                                cond: MirCond::FlagTest(test),
                                then_edge: MirEdge::plain(MirBlockId(1)),
                                else_edge: MirEdge::plain(MirBlockId(2)),
                            },
                        },
                        MirBlock {
                            id: MirBlockId(1),
                            label: "then".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        },
                        MirBlock {
                            id: MirBlockId(2),
                            label: "else".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        },
                    ],
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            };

            let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
            emit_program(&mir, &mut emitter).expect("emit branch MIR");
            emitter.finish().expect("finish emitter")
        }

        assert_eq!(
            branch_program(MirFlagTest::ZSet),
            vec![0xA9, 0x05, 0xC9, 0x05, 0xD0, 0x01, 0x60, 0x60]
        );
        assert_eq!(
            branch_program(MirFlagTest::ZClear),
            vec![0xA9, 0x05, 0xC9, 0x05, 0xF0, 0x01, 0x60, 0x60]
        );
        assert_eq!(
            branch_program(MirFlagTest::CClear),
            vec![0xA9, 0x05, 0xC9, 0x05, 0xB0, 0x01, 0x60, 0x60]
        );
        assert_eq!(
            branch_program(MirFlagTest::CSet),
            vec![0xA9, 0x05, 0xC9, 0x05, 0x90, 0x01, 0x60, 0x60]
        );
    }

    #[test]
    fn mir6502_emission_omits_cmp_zero_for_z_branches() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 0,
                                width: MirWidth::Byte,
                            },
                            MirOp::Compare {
                                dst: MirCondDest::Flags,
                                op: MirCompareOp::Eq,
                                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                                right: MirValue::ConstU8(0),
                                width: MirWidth::Byte,
                                signed: false,
                            },
                        ],
                        terminator: MirTerminator::Branch {
                            cond: MirCond::FlagTest(MirFlagTest::ZSet),
                            then_edge: MirEdge::plain(MirBlockId(1)),
                            else_edge: MirEdge::plain(MirBlockId(2)),
                        },
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "then".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(2),
                        label: "else".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit zero compare branch MIR");
        assert_eq!(
            emitter.finish().expect("finish emitter"),
            vec![0xA9, 0x00, 0xD0, 0x01, 0x60, 0x60]
        );
    }

    #[test]
    fn mir6502_emission_omits_jump_to_next_block() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 1,
                            width: MirWidth::Byte,
                        }],
                        terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "bb1".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 2,
                            width: MirWidth::Byte,
                        }],
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit fallthrough jump MIR");
        assert_eq!(
            emitter.finish().expect("finish emitter"),
            vec![0xA9, 0x01, 0xA9, 0x02, 0x60]
        );
    }

    #[test]
    fn mir6502_emission_emits_materialized_word_byte_lanes() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: vec![
                MirGlobal {
                    id: SymbolId(0),
                    name: "src".to_string(),
                    kind: "Card".to_string(),
                    width: Some(MirWidth::Word),
                    storage_size: 2,
                    backing: MirGlobalBacking::Ordinary { offset: 0 },
                    init: Some(MirGlobalInit::Bytes {
                        image: MirDataImage {
                            bytes: vec![0x34, 0x12],
                            relocations: Vec::new(),
                        },
                        zero_fill: 0,
                        mutable: true,
                        section: "data".to_string(),
                        array: None,
                    }),
                },
                MirGlobal {
                    id: SymbolId(1),
                    name: "dst".to_string(),
                    kind: "Card".to_string(),
                    width: Some(MirWidth::Word),
                    storage_size: 2,
                    backing: MirGlobalBacking::Ordinary { offset: 2 },
                    init: None,
                },
            ],
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(MirMem::Global {
                                id: SymbolId(0),
                                offset: 0,
                            }),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Global {
                                id: SymbolId(1),
                                offset: 0,
                            }),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(MirMem::Global {
                                id: SymbolId(0),
                                offset: 1,
                            }),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Global {
                                id: SymbolId(1),
                                offset: 1,
                            }),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit byte-lane word MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(
            bytes,
            vec![
                0x34, 0x12, 0x00, 0x00, 0xAD, 0x00, 0x30, 0x8D, 0x02, 0x30, 0xAD, 0x01, 0x30, 0x8D,
                0x03, 0x30, 0x60,
            ]
        );
    }

    #[test]
    fn mir6502_emission_resolves_virtual_zero_page_direct_memory() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    virtual_zero_page: vec![MirZpSlot(0)],
                    zero_page_allocations: vec![MirZpAllocation {
                        slot: MirZpSlot(0),
                        start: MirFixedZpSlot(0xE0),
                        size: 1,
                    }],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 0x22,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(0))),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(0))),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit virtual zero-page MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xA9, 0x22, 0x85, 0xE0, 0xA5, 0xE0, 0x60]);
    }

    #[test]
    fn mir6502_emission_emits_absolute_indexed_address_forms() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: vec![MirGlobal {
                id: SymbolId(0),
                name: "arr".to_string(),
                kind: "Byte[]".to_string(),
                width: Some(MirWidth::Byte),
                storage_size: 4,
                backing: MirGlobalBacking::Ordinary { offset: 0 },
                init: Some(MirGlobalInit::Bytes {
                    image: MirDataImage {
                        bytes: vec![1, 2, 3, 4],
                        relocations: Vec::new(),
                    },
                    zero_fill: 0,
                    mutable: true,
                    section: "data".to_string(),
                    array: None,
                }),
            }],
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::AbsoluteIndexedX {
                                base: MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 0,
                                },
                            },
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::AbsoluteIndexedY {
                                base: MirMem::Global {
                                    id: SymbolId(0),
                                    offset: 1,
                                },
                            },
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit indexed absolute MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(
            bytes,
            vec![1, 2, 3, 4, 0xBD, 0x00, 0x30, 0x99, 0x01, 0x30, 0x60]
        );
    }

    #[test]
    fn mir6502_emission_emits_zero_page_indexed_x_address_forms() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    virtual_zero_page: vec![MirZpSlot(0)],
                    zero_page_allocations: vec![MirZpAllocation {
                        slot: MirZpSlot(0),
                        start: MirFixedZpSlot(0xE0),
                        size: 1,
                    }],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::ZeroPageIndexedX { base: MirZpSlot(0) },
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::ZeroPageIndexedX { base: MirZpSlot(0) },
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit indexed zero-page MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xB5, 0xE0, 0x95, 0xE0, 0x60]);
    }

    #[test]
    fn mir6502_emission_emits_fixed_indirect_indexed_y_address_forms() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    // An externally supplied pointer is a fixed home, not
                    // allocated-but-undefined compiler-private virtual ZP.
                    fixed_zero_page: vec![MirFixedZpSlot(0xE2), MirFixedZpSlot(0xE3)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::FixedIndirectIndexedY {
                                zp: MirFixedZpSlot(0xE2),
                            },
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::FixedIndirectIndexedY {
                                zp: MirFixedZpSlot(0xE2),
                            },
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit indirect indexed MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xB1, 0xE2, 0x91, 0xE2, 0x60]);
    }

    #[test]
    fn mir6502_emission_uses_stack_carry_for_word_index_address_advance() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::MaterializeAddress {
                            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                                lo: MirFixedZpSlot(0xAC),
                            }),
                            value: MirValue::ConstU16(0x4000),
                        },
                        MirOp::AdvanceAddress {
                            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                                lo: MirFixedZpSlot(0xAC),
                            }),
                            index: MirValue::ConstU8(0x82),
                            scale: 2,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit word index address advance");
        let bytes = emitter.finish().expect("finish emitter");

        assert!(bytes.windows(15).any(|window| window
            == [
                0x0A, 0x08, 0x18, 0x65, 0xAC, 0x85, 0xAC, 0xA9, 0x00, 0x2A, 0x28, 0x65, 0xAD, 0x85,
                0xAD
            ]));
        assert!(
            !bytes
                .windows(2)
                .any(|window| window == [0x85, 0xAE] || window == [0x85, 0xAF])
        );
    }

    #[test]
    fn mir6502_emission_materializes_indexed_address_directly() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::MaterializeIndexedAddress {
                        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                            lo: MirFixedZpSlot(0xAC),
                        }),
                        base: MirValue::ConstU16(0x40F0),
                        index: MirValue::ConstU8(0x10),
                        scale: 2,
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit indexed address materialization");
        let bytes = emitter.finish().expect("finish emitter");

        let mut memory = [0u8; 65536];
        memory[0x3000..0x3000 + bytes.len()].copy_from_slice(&bytes);
        memory[0xAE] = 0xA5;
        memory[0xAF] = 0x5A;
        materialize::leaf_test_cpu::run_memory(&mut memory, 0x3000);
        assert_eq!(u16::from_le_bytes([memory[0xAC], memory[0xAD]]), 0x4110);
        assert_eq!(&memory[0xAE..0xB0], &[0xA5, 0x5A]);
    }

    #[test]
    fn mir6502_emission_adjusts_scaled_word_index_in_both_directions() {
        let consumer = MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::MaterializeIndexedAddress {
                            consumer,
                            base: MirValue::ConstU16(0x40F0),
                            index: MirValue::ConstU8(0x82),
                            scale: 2,
                        },
                        MirOp::LoadIndirect {
                            consumer,
                            dst: MirDef::Reg(MirReg::A),
                            offset: 1,
                        },
                        MirOp::LoadIndirect {
                            consumer,
                            dst: MirDef::Reg(MirReg::A),
                            offset: 0,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit scaled-Y indexed address");
        let bytes = emitter.finish().expect("finish emitter");

        assert_eq!(
            bytes,
            vec![
                0xA9, 0x82, 0x0A, 0xA8, 0xA9, 0xF0, 0x85, 0xAC, 0xA9, 0x40, 0x69, 0x00, 0x85, 0xAD,
                0xC8, 0xB1, 0xAC, 0x88, 0xB1, 0xAC, 0x60,
            ]
        );
    }

    #[test]
    fn mir6502_emission_shares_scaled_y_offset_between_pointer_pairs() {
        let source = MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        let destination = MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAE),
        });
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::MaterializeIndexedAddress {
                            consumer: destination,
                            base: MirValue::ConstU16(0x5000),
                            index: MirValue::ConstU8(3),
                            scale: 2,
                        },
                        MirOp::MaterializeIndexedAddress {
                            consumer: source,
                            base: MirValue::ConstU16(0x4000),
                            index: MirValue::ConstU8(3),
                            scale: 2,
                        },
                        MirOp::LoadIndirect {
                            consumer: source,
                            dst: MirDef::Reg(MirReg::A),
                            offset: 0,
                        },
                        MirOp::StoreIndirect {
                            consumer: destination,
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            offset: 0,
                        },
                        MirOp::LoadIndirect {
                            consumer: source,
                            dst: MirDef::Reg(MirReg::A),
                            offset: 1,
                        },
                        MirOp::StoreIndirect {
                            consumer: destination,
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            offset: 1,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit shared scaled-Y word copy");
        let bytes = emitter.finish().expect("finish emitter");

        assert_eq!(bytes.iter().filter(|byte| **byte == 0xC8).count(), 1);
        assert!(
            bytes
                .windows(9)
                .any(|window| { window == [0xB1, 0xAC, 0x91, 0xAE, 0xC8, 0xB1, 0xAC, 0x91, 0xAE] })
        );
    }

    #[test]
    fn mir6502_emission_emits_direct_routine_calls() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Touch".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(1),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::Call {
                            additional_results: Vec::new(),
                            target: MirCallTarget::Routine(RoutineId(0)),
                            abi: MirCallAbi {
                                library: None,
                                additional_results: Vec::new(),
                                params: Vec::new(),
                                result: None,
                                clobbers: MirRegisterSet::default(),
                                preserves: MirRegisterSet::default(),
                            },
                            args: Vec::new(),
                            result: None,
                            effects: MirEffects::default(),
                        }],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
            ],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit direct call MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x60, 0x4C, 0x00, 0x30]);
    }

    #[test]
    fn mir6502_emission_emits_runtime_helper_calls() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::RuntimeHelper {
                        factor: None,
                        additional_results: Vec::new(),
                        helper: MirRuntimeHelper::Mul,
                        args: materialize::helper_args(&MirRuntimeHelper::Mul),
                        result: None,
                        effects: materialize::helper_effects(&MirRuntimeHelper::Mul),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: vec![MirRuntimeHelperDecl {
                binding: None,
                additional_results: Vec::new(),
                helper: MirRuntimeHelper::Mul,
                target: MirRuntimeHelperTarget::KnownAbsolute(0xA000),
                abi: materialize::helper_abi_for(MirRuntimeHelper::Mul),
                effects: materialize::helper_effects(&MirRuntimeHelper::Mul),
            }],
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit runtime helper MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x4C, 0x00, 0xA0]);
    }

    #[test]
    fn mir6502_emission_keeps_non_tail_direct_calls_as_jsr() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Callee".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(1),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::Call {
                                additional_results: Vec::new(),
                                target: MirCallTarget::Routine(RoutineId(0)),
                                abi: MirCallAbi {
                                    library: None,
                                    additional_results: Vec::new(),
                                    params: Vec::new(),
                                    result: None,
                                    clobbers: MirRegisterSet::default(),
                                    preserves: MirRegisterSet::default(),
                                },
                                args: Vec::new(),
                                result: None,
                                effects: MirEffects::default(),
                            },
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 1,
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
            ],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit non-tail call MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x60, 0x20, 0x00, 0x30, 0xA9, 0x01, 0x60]);
    }

    #[test]
    fn mir6502_emission_tail_calls_through_pure_return_blocks() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Callee".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(1),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![
                        MirBlock {
                            id: MirBlockId(0),
                            label: "call".to_string(),
                            params: Vec::new(),
                            ops: vec![MirOp::Call {
                                additional_results: Vec::new(),
                                target: MirCallTarget::Routine(RoutineId(0)),
                                abi: MirCallAbi {
                                    library: None,
                                    additional_results: Vec::new(),
                                    params: Vec::new(),
                                    result: None,
                                    clobbers: MirRegisterSet::default(),
                                    preserves: MirRegisterSet::default(),
                                },
                                args: Vec::new(),
                                result: None,
                                effects: MirEffects::default(),
                            }],
                            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
                        },
                        MirBlock {
                            id: MirBlockId(1),
                            label: "return".to_string(),
                            params: Vec::new(),
                            ops: Vec::new(),
                            terminator: MirTerminator::Return,
                        },
                    ],
                    effects: MirEffects::default(),
                },
            ],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit return-edge tail call");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x60, 0x4C, 0x00, 0x30, 0x60]);
    }

    #[test]
    fn mir6502_emission_replaces_non_fallthrough_jumps_to_pure_returns() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "jump".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(2))),
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "other_return".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(2),
                        label: "target_return".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit direct return edge");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x60, 0x60, 0x60]);
    }

    #[test]
    fn mir6502_emission_keeps_pure_return_fallthrough_implicit() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "fallthrough".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "return".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit implicit return fallthrough");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x60]);
    }

    #[test]
    fn mir6502_emission_accepts_byte_sized_word_constants_for_index_register_moves() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Move {
                            dst: MirDef::Reg(MirReg::X),
                            src: MirValue::ConstU16(0x009B),
                            width: MirWidth::Byte,
                        },
                        MirOp::Move {
                            dst: MirDef::Reg(MirReg::Y),
                            src: MirValue::ConstU16(0x007D),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit byte-sized word constants");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xA2, 0x9B, 0xA0, 0x7D, 0x60]);
    }

    #[test]
    fn mir6502_emission_emits_absolute_builtin_calls() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::Call {
                        additional_results: Vec::new(),
                        target: MirCallTarget::Builtin {
                            name: "Put".to_string(),
                            address: Some(0xE456),
                        },
                        abi: MirCallAbi {
                            library: None,
                            additional_results: Vec::new(),
                            params: Vec::new(),
                            result: None,
                            clobbers: MirRegisterSet::default(),
                            preserves: MirRegisterSet::default(),
                        },
                        args: Vec::new(),
                        result: None,
                        effects: MirEffects::default(),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit builtin call MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x4C, 0x56, 0xE4]);
    }

    #[test]
    fn mir6502_user_system_address_calls_emit_jsr_absolute() {
        let output =
            generate_mir6502_source("BYTE x PROC CIO=$E456() PROC Main() CIO() x=1 RETURN");

        assert!(
            output
                .bytes
                .windows(3)
                .any(|bytes| bytes == [crate::codegen::opcode::JSR_ABS, 0x56, 0xE4])
        );
    }

    #[test]
    fn mir6502_emission_reports_unmodeled_builtin_targets() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::Call {
                        additional_results: Vec::new(),
                        target: MirCallTarget::Builtin {
                            name: "NotAThing".to_string(),
                            address: None,
                        },
                        abi: MirCallAbi {
                            library: None,
                            additional_results: Vec::new(),
                            params: Vec::new(),
                            result: None,
                            clobbers: MirRegisterSet::default(),
                            preserves: MirRegisterSet::default(),
                        },
                        args: Vec::new(),
                        result: None,
                        effects: MirEffects::default(),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        let diagnostics = emit_program(&mir, &mut emitter).expect_err("unmodeled builtin");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("builtin call target `NotAThing` is not modeled by MIR6502")
        }));
    }

    #[test]
    fn mir6502_emission_emits_structured_machine_block_bytes() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::MachineBlock {
                        id: MirMachineBlockId(0),
                        effects: MirEffects::default(),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects {
                    opaque: true,
                    ..MirEffects::default()
                },
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![MirMachineItem::Byte(0xEA), MirMachineItem::Word(0x1234)],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        let summary = emit_program(&mir, &mut emitter).expect("emit machine block MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xEA, 0x34, 0x12, 0x60]);
        assert_eq!(summary.machine_blocks[0].address, 0x3000);
        assert_eq!(summary.machine_blocks[0].routine.as_deref(), Some("Main"));
        assert!(summary.machine_blocks[0].summary.contains("2 structured"));
        assert_eq!(summary.routine_effects[0].routine, "Main");
        assert_eq!(summary.routine_effects[0].summary, "opaque");
        assert!(
            summary
                .source_ranges
                .iter()
                .any(|range| range.kind == crate::codegen::CodegenSourceRangeKind::MachineBlock)
        );
    }

    #[test]
    fn mir6502_emission_relocates_machine_block_label_offsets() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Target".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(1),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::MachineBlock {
                            id: MirMachineBlockId(0),
                            effects: MirEffects::default(),
                        }],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
            ],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![
                    MirMachineItem::AddressExpr {
                        selector: None,
                        explicit_address: false,
                        atom: MirMachineAtom::Name("Target".to_string()),
                        offset: 1,
                        text: "Target+1".to_string(),
                    },
                    MirMachineItem::AddressExpr {
                        selector: Some(MirMachineByteSelector::Low),
                        explicit_address: false,
                        atom: MirMachineAtom::Name("Target".to_string()),
                        offset: 2,
                        text: "<Target+2".to_string(),
                    },
                    MirMachineItem::AddressExpr {
                        selector: Some(MirMachineByteSelector::High),
                        explicit_address: false,
                        atom: MirMachineAtom::Name("Target".to_string()),
                        offset: 2,
                        text: ">Target+2".to_string(),
                    },
                ],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit machine block label offsets");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x60, 0x01, 0x30, 0x02, 0x30, 0x60]);
    }

    #[test]
    fn mir6502_emission_emits_machine_block_literal_bytes() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::MachineBlock {
                        id: MirMachineBlockId(0),
                        effects: MirEffects::default(),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects {
                    opaque: true,
                    ..MirEffects::default()
                },
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![
                    MirMachineItem::StringLiteral("AB".to_string()),
                    MirMachineItem::CharLiteral('C'),
                ],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit machine block literals");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0x02, 0x41, 0x42, 0x00, 0x30, 0x43, 0x9A, 0x60]);
    }

    #[test]
    fn mir6502_constant_negation_fold_is_deferred_until_flag_liveness() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::Unary {
                        op: MirUnaryOp::Neg,
                        dst: MirDef::Reg(MirReg::A),
                        src: MirValue::ConstU8(1),
                        width: MirWidth::Byte,
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit byte unary negation");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xA9, 0x01, 0x49, 0xFF, 0x18, 0x69, 0x01, 0x60]);
    }

    #[test]
    fn mir6502_emission_emits_byte_constant_shifts() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Binary {
                            op: MirBinaryOp::Rsh,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::ConstU8(4),
                            right: MirValue::ConstU8(1),
                            width: MirWidth::Byte,
                            carry_in: None,
                            carry_out: MirCarryOut::Ignore,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::Lsh,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::ConstU8(3),
                            right: MirValue::ConstU8(2),
                            width: MirWidth::Byte,
                            carry_in: None,
                            carry_out: MirCarryOut::Ignore,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit byte constant shifts");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xA9, 0x04, 0x4A, 0xA9, 0x03, 0x0A, 0x0A, 0x60]);
    }

    #[test]
    fn mir6502_emission_relaxes_conditional_branches() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Branch {
                            cond: MirCond::FlagTest(MirFlagTest::ZSet),
                            then_edge: MirEdge::plain(MirBlockId(1)),
                            else_edge: MirEdge::plain(MirBlockId(2)),
                        },
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "bb1".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(2),
                        label: "bb2".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit relaxed branch");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(bytes, vec![0xD0, 0x01, 0x60, 0x60]);
    }

    #[test]
    fn mir6502_emission_relaxes_any_flag_forward_branches() {
        fn branch_program(then_is_next: bool) -> Vec<u8> {
            let then_block = MirBlock {
                id: MirBlockId(1),
                label: "then".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            };
            let else_block = MirBlock {
                id: MirBlockId(2),
                label: "else".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            };
            let mut blocks = vec![MirBlock {
                id: MirBlockId(0),
                label: "branch".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Branch {
                    cond: MirCond::AnyFlagTest([MirFlagTest::CClear, MirFlagTest::ZSet]),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            }];
            if then_is_next {
                blocks.extend([then_block, else_block]);
            } else {
                blocks.extend([else_block, then_block]);
            }
            let mir = MirProgram {
                statics: Vec::new(),
                globals: Vec::new(),
                routines: vec![MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks,
                    effects: MirEffects::default(),
                }],
                machine_blocks: Vec::new(),
                runtime_helpers: Vec::new(),
            };

            let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
            emit_program(&mir, &mut emitter).expect("emit any-flag forward branch");
            emitter.finish().expect("finish emitter")
        }

        assert_eq!(
            branch_program(false),
            vec![0x90, 0x03, 0xF0, 0x01, 0x60, 0x60]
        );
        assert_eq!(
            branch_program(true),
            vec![0x90, 0x02, 0xD0, 0x01, 0x60, 0x60]
        );
    }

    #[test]
    fn mir6502_emission_uses_rts_for_far_forward_pure_return_arm() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "branch".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Branch {
                            cond: MirCond::FlagTest(MirFlagTest::ZSet),
                            then_edge: MirEdge::plain(MirBlockId(2)),
                            else_edge: MirEdge::plain(MirBlockId(1)),
                        },
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "padding".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::MachineBlock {
                            id: MirMachineBlockId(0),
                            effects: MirEffects::default(),
                        }],
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(2),
                        label: "then".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![MirMachineItem::Byte(0xEA); 127],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit far forward branch MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(&bytes[..3], &[0xD0, 0x01, 0x60]);
    }

    fn self_enabling_branch() -> MirProgram {
        MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(0),
                        label: "branch".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Branch {
                            cond: MirCond::FlagTest(MirFlagTest::ZSet),
                            then_edge: MirEdge::plain(MirBlockId(2)),
                            else_edge: MirEdge::plain(MirBlockId(1)),
                        },
                    },
                    MirBlock {
                        id: MirBlockId(1),
                        label: "padding".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::MachineBlock {
                            id: MirMachineBlockId(0),
                            effects: MirEffects::default(),
                        }],
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(2),
                        label: "then".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![MirMachineItem::Byte(0xEA); 125],
            }],
            runtime_helpers: Vec::new(),
        }
    }

    #[test]
    fn selector_measurement_resolves_each_witness_at_the_final_placement() {
        use crate::codegen::tracked_emitter::TrackedEmitter;

        let mir = self_enabling_branch();
        let mut before = mir.clone();
        before.routines[0].blocks[1].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x6000)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        for origin in [0x3000, 0x41c7] {
            let input = PreEmission::new(&mir, origin);
            let counts = std::rc::Rc::default();
            let trace = trace::Trace::with_counts(std::rc::Rc::clone(&counts));
            let measured = input.measure(&trace).unwrap();
            let mut views = Vec::new();
            for refs in [&mir, &before] {
                let mut out = TrackedEmitter::with_origin(origin);
                let mut expected = emit::emit_program_with_physical_references(
                    &mir, origin, &mut out, true, refs,
                ).unwrap();
                let bytes = out.finish().unwrap();
                assert_eq!(&bytes[..2], &[0xf0, 0x7e]);
                assert_eq!(measured.bytes(), bytes.len());
                assert_eq!(measured.block_ranges(), expected.block_ranges);
                let ordinary = measured.physical_memory(&[refs], &trace);
                assert_eq!(ordinary, expected.physical_memory);
                expected.physical_memory.protect_execution_ranges(
                    expected.source_ranges.iter().map(|r| (r.start, r.end)).collect(),
                );
                let actual = input.measure(&trace).unwrap().protected_memory(&[refs], &trace);
                assert_eq!(actual, expected.physical_memory);
                assert_ne!(ordinary, actual);
                assert_eq!(measured.physical_memory(&[refs], &trace), ordinary);
                assert_eq!(
                    actual.machine_block_byte(RoutineId(0), MirMachineBlockId(0), 0),
                    Some(vec![origin + 2]),
                );
                views.push(actual);
            }
            assert_ne!(views[0], views[1]);
            assert_eq!(counts.borrow()["emission_invocations"], 1);
            assert_eq!(counts.borrow()["source_storage_inventory_builds"], 6);
        }
    }

    #[test]
    fn selector_measurement_does_not_publish_failed_fixups() {
        let mut mir = self_enabling_branch();
        mir.machine_blocks[0].items = vec![MirMachineItem::Relocation {
            kind: crate::asm6502::InlineAsmRelocationKind::Absolute16,
            target: super::ir::MirInlineAsmTarget::Routine(RoutineId(123)),
            addend: 0,
            requires_zero_page: false,
            symbol_use: None,
            span: crate::source::Span::new(0, 0),
        }];
        let mut out = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut out).unwrap();
        assert!(out.finish_with_relocations().is_err());
        let owner = super::LateProgram::new(mir, 0x3000);
        let counts = std::rc::Rc::default();
        let trace = trace::Trace::with_counts(std::rc::Rc::clone(&counts));
        for _ in 0..2 {
            let input = owner.view();
            assert!(input.measure(&trace).is_none());
            assert!(owner.verified());
            assert!(!input.measured());
        }
        assert_eq!(counts.borrow()["emission_invocations"], 2);
    }

    #[test]
    fn mir6502_emission_relaxes_self_enabling_forward_branch() {
        let mir = self_enabling_branch();
        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit self-enabling forward branch MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(&bytes[..2], &[0xF0, 0x7E]);
    }

    #[test]
    fn mir6502_emission_uses_rts_for_two_far_pure_return_arms() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![
                    MirBlock {
                        id: MirBlockId(1),
                        label: "then".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(2),
                        label: "else".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    },
                    MirBlock {
                        id: MirBlockId(3),
                        label: "padding".to_string(),
                        params: Vec::new(),
                        ops: vec![MirOp::MachineBlock {
                            id: MirMachineBlockId(0),
                            effects: MirEffects::default(),
                        }],
                        terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(4))),
                    },
                    MirBlock {
                        id: MirBlockId(4),
                        label: "branch".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Branch {
                            cond: MirCond::FlagTest(MirFlagTest::ZSet),
                            then_edge: MirEdge::plain(MirBlockId(1)),
                            else_edge: MirEdge::plain(MirBlockId(2)),
                        },
                    },
                ],
                effects: MirEffects::default(),
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![MirMachineItem::Byte(0xEA); 140],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit far branch MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert!(bytes.ends_with(&[0xD0, 0x01, 0x60, 0x60]));
    }

    #[test]
    fn mir6502_emission_applies_machine_block_byte_stream_width_rules() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: vec![MirGlobal {
                id: SymbolId(0),
                name: "ZP_LABEL".to_string(),
                kind: "byte".to_string(),
                width: Some(MirWidth::Byte),
                storage_size: 1,
                backing: MirGlobalBacking::Absolute(0x00E4),
                init: None,
            }],
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::MachineBlock {
                        id: MirMachineBlockId(0),
                        effects: MirEffects::default(),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![
                    MirMachineItem::Byte(0x34),
                    MirMachineItem::Word(0x0348),
                    MirMachineItem::Word(0xF2F8),
                    MirMachineItem::Word(0xFFFF),
                    MirMachineItem::AddressExpr {
                        selector: Some(MirMachineByteSelector::Low),
                        explicit_address: false,
                        atom: MirMachineAtom::Number(0x0348),
                        offset: 0,
                        text: "<$0348".to_string(),
                    },
                    MirMachineItem::AddressExpr {
                        selector: Some(MirMachineByteSelector::High),
                        explicit_address: false,
                        atom: MirMachineAtom::Number(0x0348),
                        offset: 0,
                        text: ">$0348".to_string(),
                    },
                    MirMachineItem::Name("ZP_LABEL".to_string()),
                    MirMachineItem::AddressExpr {
                        selector: Some(MirMachineByteSelector::High),
                        explicit_address: true,
                        atom: MirMachineAtom::Name("ZP_LABEL".to_string()),
                        offset: 1,
                        text: ">@ZP_LABEL+1".to_string(),
                    },
                ],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        emit_program(&mir, &mut emitter).expect("emit machine block MIR");
        let bytes = emitter.finish().expect("finish emitter");
        assert_eq!(
            bytes,
            vec![
                0x34, 0x48, 0x03, 0xF8, 0xF2, 0xFF, 0xFF, 0x48, 0x03, 0xE4, 0x00, 0x60,
            ]
        );
    }

    #[test]
    fn source_machine_block_caret_symbol_emits_compile_time_address() {
        let output = generate_mir6502_source(
            "BYTE ARRAY screen=$8010,text=$9E80 PROC DL15=*() [78 screen^ 66 text^ 65 DL15]",
        );
        let routine = output
            .routine_addresses
            .iter()
            .find(|routine| routine.name == "DL15")
            .expect("expected DL15 routine address");
        let expected = [
            0x4E,
            0x10,
            0x80,
            0x42,
            0x80,
            0x9E,
            0x41,
            (routine.address & 0x00FF) as u8,
            (routine.address >> 8) as u8,
        ];

        assert!(bytes_contain(&output.bytes, &expected));
    }

    #[test]
    fn source_machine_block_caret_symbol_accepts_named_offset() {
        let output = generate_mir6502_source(
            "DEFINE OFF=\"2\" BYTE ARRAY screen=$8010 PROC Main() [screen^+OFF >screen^-OFF]",
        );

        assert!(
            bytes_contain(&output.bytes, &[0x12, 0x80, 0x80]),
            "{:02X?}",
            output.bytes
        );
    }

    #[test]
    fn source_machine_block_resolves_system_and_predefined_symbols() {
        let output = generate_mir6502_source(
            "PROC Rom=$A326()[] PROC Main() [$20Rom $ADRom+1 $A5device $A9 EOL $AD EOF] RETURN",
        );

        assert!(
            bytes_contain(
                &output.bytes,
                &[
                    0x20, 0x26, 0xA3, 0xAD, 0x27, 0xA3, 0xA5, 0xB7, 0xA9, 0x9B, 0xAD, 0xC0, 0x05,
                ],
            ),
            "{:02X?}",
            output.bytes
        );
    }

    #[test]
    fn source_machine_block_resolves_current_address_expression() {
        let output = generate_mir6502_source_with_origin("PROC Main() [$39*+5] RETURN", 0x3000);

        assert!(bytes_contain(&output.bytes, &[0x39, 0x06, 0x30]));
    }

    #[test]
    fn mir6502_emission_rejects_unresolved_machine_block_names() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::MachineBlock {
                        id: MirMachineBlockId(0),
                        effects: MirEffects::default(),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![MirMachineItem::Name("TARGET".to_string())],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        let diagnostics = emit_program(&mir, &mut emitter).expect_err("machine name is unresolved");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("machine block reference `TARGET` is not emit-ready")
        }));
    }

    #[test]
    fn mir6502_emission_rejects_unresolved_machine_block_address_exprs() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame::default(),
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![MirOp::MachineBlock {
                        id: MirMachineBlockId(0),
                        effects: MirEffects::default(),
                    }],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: vec![MirMachineBlock {
                source_span: None,
                id: MirMachineBlockId(0),
                items: vec![MirMachineItem::AddressExpr {
                    selector: None,
                    explicit_address: true,
                    atom: MirMachineAtom::Name("MISSING".to_string()),
                    offset: 0,
                    text: "@MISSING".to_string(),
                }],
            }],
            runtime_helpers: Vec::new(),
        };

        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        let diagnostics =
            emit_program(&mir, &mut emitter).expect_err("machine address expr is unresolved");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains(
                "machine block item `@MISSING` cannot be resolved to a compile-time address",
            )
        }));
    }

    #[test]
    fn materialization_allocates_virtual_zero_page_slots() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    virtual_zero_page: vec![MirZpSlot(0), MirZpSlot(1)],
                    fixed_zero_page: vec![MirFixedZpSlot(0xE0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: Vec::new(),
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let allocations = &materialized.routines[0].frame.zero_page_allocations;
        assert_eq!(allocations.len(), 2);
        assert_eq!(allocations[0].slot, MirZpSlot(0));
        assert_eq!(allocations[0].start, MirFixedZpSlot(0xE1));
        assert_eq!(allocations[1].slot, MirZpSlot(1));
        assert_eq!(allocations[1].start, MirFixedZpSlot(0xE2));
        verify_program(&materialized, MirPhase::PreEmission).unwrap();
    }

    #[test]
    fn pre_emission_rejects_missing_zero_page_allocation() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    virtual_zero_page: vec![MirZpSlot(0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: Vec::new(),
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let diagnostics = verify_program(&mir, MirPhase::PreEmission).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("is not allocated"))
        );
    }

    #[test]
    fn verifier_rejects_overlapping_zero_page_allocations() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    virtual_zero_page: vec![MirZpSlot(0), MirZpSlot(1)],
                    zero_page_allocations: vec![
                        MirZpAllocation {
                            slot: MirZpSlot(0),
                            start: MirFixedZpSlot(0xE0),
                            size: 2,
                        },
                        MirZpAllocation {
                            slot: MirZpSlot(1),
                            start: MirFixedZpSlot(0xE1),
                            size: 1,
                        },
                    ],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: Vec::new(),
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let diagnostics = verify_program(&mir, MirPhase::PreEmission).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("overlaps byte $E1"))
        );
    }

    #[test]
    fn materialization_uses_deferred_local_address_values() {
        let output = generate_mir6502_source_with_origin(
            "CARD r=$86 PROC Main() CHAR ARRAY fnam(4) r=fnam RETURN",
            0x2C00,
        );
        let fnam = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "fnam")
            .expect("fnam storage symbol");
        let emitted_end = output.origin.wrapping_add(output.bytes.len() as u16);
        let [low, high] = fnam.address.to_le_bytes();

        assert_eq!(fnam.address, emitted_end);
        assert_eq!(
            output.skipped_ranges,
            vec![crate::codegen::SkippedRange {
                start: fnam.address,
                len: 4
            }]
        );
        assert!(bytes_contain(&output.bytes, &[0xA9, low, 0x85, 0x86]));
        assert!(bytes_contain(&output.bytes, &[0xA9, high, 0x85, 0x87]));
    }

    #[test]
    fn materialization_fuses_loaded_byte_word_compound_store() {
        let output = generate_mir6502_source_with_origin(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen BYTE dx=$EF, out SET $491=$3000 SET $E=$3000 PROC Main() screen==+dx screen^=out RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x18, 0x65, 0xEF, 0x85, 0xE6, 0xA5, 0xE7, 0x69, 0x00, 0x85, 0xE7
            ]
        ));
        assert!(!bytes_contain(&output.bytes, &[0x85, 0xED]));
    }

    #[test]
    fn optimized_materialization_uses_word_inc_for_plus_one() {
        let output = generate_mir6502_source_with_config(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen SET $491=$3000 SET $E=$3000 PROC Main() screen==+1 screen^=$11 RETURN",
            0x3000,
            &Mir6502Config::optimized(),
        );

        assert!(bytes_contain(
            &output.bytes,
            &[0xE6, 0xE6, 0xD0, 0x02, 0xE6, 0xE7]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x18, 0x69, 0x01, 0x85, 0xE6, 0xA5, 0xE7, 0x69, 0x00, 0x85, 0xE7
            ]
        ));
    }

    #[test]
    fn optimized_materialization_uses_carry_inc_for_byte_word_add() {
        let output = generate_mir6502_source_with_config(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen BYTE h=$EF SET $491=$3000 SET $E=$3000 PROC Main() screen==+h screen^=$11 RETURN",
            0x3000,
            &Mir6502Config::optimized(),
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x18, 0x65, 0xEF, 0x85, 0xE6, 0x90, 0x02, 0xE6, 0xE7
            ]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x18, 0x65, 0xEF, 0x85, 0xE6, 0xA5, 0xE7, 0x69, 0x00, 0x85, 0xE7
            ]
        ));
    }

    #[test]
    fn optimized_materialization_uses_carry_inc_for_const_byte_word_add() {
        let output = generate_mir6502_source_with_config(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen SET $491=$3000 SET $E=$3000 PROC Main() screen==+40 screen^=$11 RETURN",
            0x3000,
            &Mir6502Config::optimized(),
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x18, 0x69, 0x28, 0x85, 0xE6, 0x90, 0x02, 0xE6, 0xE7
            ]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x18, 0x69, 0x28, 0x85, 0xE6, 0xA5, 0xE7, 0x69, 0x00, 0x85, 0xE7
            ]
        ));
    }

    #[test]
    fn optimized_materialization_uses_carry_inc_for_call_byte_word_add() {
        let output = generate_mir6502_source_with_config(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen BYTE a=$EF SET $491=$3000 SET $E=$3000 BYTE FUNC F(BYTE x) RETURN(x+3) PROC Main() screen==+F(a) screen^=$11 RETURN",
            0x3000,
            &Mir6502Config::optimized(),
        );

        assert!(bytes_contain_jsr_to_routine(&output, "F"));
        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x18, 0x65, 0xA0, 0x85, 0xE6, 0x90, 0x02, 0xE6, 0xE7
            ]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[0xA5, 0xE6, 0x85, 0xE0, 0xA5, 0xE7, 0x85, 0xE2, 0xA5, 0xE0]
        ));
        assert!(!bytes_contain(&output.bytes, &[0xA5, 0xA0, 0x85, 0xE0]));
    }

    #[test]
    fn optimized_materialization_uses_borrow_dec_for_call_byte_word_sub() {
        let output = generate_mir6502_source_with_config(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen BYTE a=$EF SET $491=$3000 SET $E=$3000 BYTE FUNC F(BYTE x) RETURN(x+3) PROC Main() screen==-F(a) screen^=$11 RETURN",
            0x3000,
            &Mir6502Config::optimized(),
        );

        assert!(bytes_contain_jsr_to_routine(&output, "F"));
        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x38, 0xE5, 0xA0, 0x85, 0xE6, 0xB0, 0x02, 0xC6, 0xE7
            ]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[0xA5, 0xE6, 0x85, 0xE0, 0xA5, 0xE7, 0x85, 0xE2, 0xA5, 0xE0]
        ));
        assert!(!bytes_contain(&output.bytes, &[0xA5, 0xA0, 0x85, 0xE0]));
    }

    #[test]
    fn optimized_materialization_uses_borrow_dec_for_byte_word_sub() {
        let output = generate_mir6502_source_with_config(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen BYTE h=$EF SET $491=$3000 SET $E=$3000 PROC Main() screen==-h screen^=$11 RETURN",
            0x3000,
            &Mir6502Config::optimized(),
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x38, 0xE5, 0xEF, 0x85, 0xE6, 0xB0, 0x02, 0xC6, 0xE7
            ]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x38, 0xE5, 0xEF, 0x85, 0xE6, 0xA5, 0xE7, 0xE9, 0x00, 0x85, 0xE7
            ]
        ));
    }

    #[test]
    fn optimized_materialization_uses_borrow_dec_for_const_byte_word_sub() {
        let output = generate_mir6502_source_with_config(
            "SET $491=$E6 SET $492=$00 SET $E=$E6 SET $F=$00 BYTE POINTER screen SET $491=$3000 SET $E=$3000 PROC Main() screen==-40 screen^=$11 RETURN",
            0x3000,
            &Mir6502Config::optimized(),
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA5, 0xE6, 0x38, 0xE9, 0x28, 0x85, 0xE6, 0xB0, 0x02, 0xC6, 0xE7
            ]
        ));
    }

    #[test]
    fn materialization_uses_indirect_source_for_deref_byte_add() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER s,t PROC Main() s=$4000 t=$4100 s^==+t^ RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xAD, 0x02, 0x30, 0x85,
                0xAE, 0xAD, 0x03, 0x30, 0x85, 0xAF, 0xA0, 0x00, 0xB1, 0xAC, 0x18, 0x71, 0xAE, 0x91,
                0xAC
            ]
        ));
        assert!(!bytes_contain(&output.bytes, &[0xB1, 0xAC, 0x85, 0xE2]));
    }

    #[test]
    fn materialization_uses_indirect_source_for_deref_byte_sub() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER s,t PROC Main() s=$4000 t=$4100 s^==-t^ RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xAD, 0x02, 0x30, 0x85,
                0xAE, 0xAD, 0x03, 0x30, 0x85, 0xAF, 0xA0, 0x00, 0xB1, 0xAC, 0x38, 0xF1, 0xAE, 0x91,
                0xAC
            ]
        ));
        assert!(!bytes_contain(&output.bytes, &[0xB1, 0xAC, 0x85, 0xE2]));
    }

    #[test]
    fn materialization_uses_direct_source_for_deref_byte_add() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p BYTE x=$5C PROC Main() p=$4000 x=3 p^==+x RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xA0, 0x00, 0xB1, 0xAC,
                0x18, 0x65, 0x5C, 0xA0, 0x00, 0x91, 0xAC
            ]
        ));
        assert!(!bytes_contain(&output.bytes, &[0xA5, 0x5C, 0x85, 0xE2]));
    }

    #[test]
    fn materialization_uses_direct_source_for_deref_byte_sub() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p BYTE x=$5C PROC Main() p=$4000 x=3 p^==-x RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xA0, 0x00, 0xB1, 0xAC,
                0x38, 0xE5, 0x5C, 0xA0, 0x00, 0x91, 0xAC
            ]
        ));
        assert!(!bytes_contain(&output.bytes, &[0xA5, 0x5C, 0x85, 0xE2]));
    }

    #[test]
    fn materialization_keeps_deref_byte_rhs_when_it_aliases_pointer_scratch() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p BYTE x=$AC PROC Main() p=$4000 x=3 p^==+x RETURN",
            0x3000,
        );

        assert!(bytes_contain(&output.bytes, &[0xA5, 0xAC, 0x85, 0xE2]));
        assert!(!bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xA0, 0x00, 0xB1, 0xAC,
                0x18, 0x65, 0xAC, 0x91, 0xAC
            ]
        ));
    }

    #[test]
    fn materialization_uses_const_source_for_deref_byte_add() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p PROC Main() p=$4000 p^==+3 RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xA0, 0x00, 0xB1, 0xAC,
                0x18, 0x69, 0x03, 0xA0, 0x00, 0x91, 0xAC
            ]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[0xAD, 0x00, 0x30, 0x85, 0xE0, 0xAD, 0x01, 0x30, 0x85, 0xE1]
        ));
    }

    #[test]
    fn materialization_uses_const_source_for_deref_byte_sub() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p PROC Main() p=$4000 p^==-3 RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xA0, 0x00, 0xB1, 0xAC,
                0x38, 0xE9, 0x03, 0xA0, 0x00, 0x91, 0xAC
            ]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[0xAD, 0x00, 0x30, 0x85, 0xE0, 0xAD, 0x01, 0x30, 0x85, 0xE1]
        ));
    }

    #[test]
    fn materialization_uses_direct_source_for_deref_byte_store() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p BYTE x=$5C PROC Main() p=$4000 p^=x RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xA5, 0x5C, 0xA0, 0x00,
                0x91, 0xAC
            ]
        ));
        assert!(!bytes_contain(&output.bytes, &[0xA5, 0x5C, 0x85, 0xE0]));
    }

    #[test]
    fn materialization_reloads_recent_store_for_deref_byte_store() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p BYTE x=$5C PROC Main() p=$4000 x=3 p^=x RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[
                0xA9, 0x03, 0x85, 0x5C, 0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD,
                0xA5, 0x5C, 0xA0, 0x00, 0x91, 0xAC
            ]
        ));
        assert!(!bytes_contain(&output.bytes, &[0x85, 0x5C, 0x85, 0xE0]));
    }

    #[test]
    fn materialization_keeps_deref_byte_store_rhs_when_it_aliases_pointer_scratch() {
        let output = generate_unoptimized_nir_mir6502_source_with_origin(
            "SET $491=$3000 SET $E=$3000 BYTE POINTER p BYTE x=$AC PROC Main() p=$4000 p^=x RETURN",
            0x3000,
        );

        assert!(bytes_contain(&output.bytes, &[0xA5, 0xAC, 0x85, 0xE0]));
        assert!(!bytes_contain(
            &output.bytes,
            &[
                0xAD, 0x00, 0x30, 0x85, 0xAC, 0xAD, 0x01, 0x30, 0x85, 0xAD, 0xA5, 0xAC, 0xA0, 0x00,
                0x91, 0xAC
            ]
        ));
    }

    #[test]
    fn materialization_removes_zero_page_self_store() {
        let output =
            generate_mir6502_source_with_origin("BYTE x=$5C PROC Main() x=x RETURN", 0x3000);

        assert!(bytes_contain(&output.bytes, &[0x60]));
        assert!(!bytes_contain(&output.bytes, &[0xA5, 0x5C]));
        assert!(!bytes_contain(&output.bytes, &[0xA5, 0x5C, 0x85, 0x5C]));
    }

    #[test]
    fn materialization_keeps_arbitrary_absolute_self_store() {
        let output =
            generate_mir6502_source_with_origin("BYTE x=$0600 PROC Main() x=x RETURN", 0x3000);

        assert!(bytes_contain(
            &output.bytes,
            &[0xAD, 0x00, 0x06, 0x8D, 0x00, 0x06]
        ));
    }

    #[test]
    fn materialization_removes_adjacent_zero_page_store_reload() {
        let output = generate_mir6502_source_with_origin(
            "BYTE x=$5C,y=$5D PROC Main() x=7 y=x RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[0xA9, 0x07, 0x85, 0x5C, 0x85, 0x5D]
        ));
        assert!(!bytes_contain(&output.bytes, &[0x85, 0x5C, 0xA5, 0x5C]));
    }

    #[test]
    fn materialization_keeps_arbitrary_absolute_store_reload() {
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x5D)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 7,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Absolute(0x0600)),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(MirMem::Absolute(0x0600)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x5D))),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        assert!(materialized.routines[0].blocks[0].ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(MirMem::Absolute(0x0600)),
                    width: MirWidth::Byte,
                }
            )
        }));
    }

    #[test]
    fn materialization_uses_direct_rhs_for_staged_byte_compare() {
        let scratch = MirMem::ZeroPage(MirZpSlot(0));
        let rhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let lhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5D));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x5C), MirFixedZpSlot(0x5D)],
                    virtual_zero_page: vec![MirZpSlot(0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(rhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(scratch.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(lhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Compare {
                            dst: MirCondDest::Flags,
                            op: MirCompareOp::Lt,
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::PointerCell(scratch.clone()),
                            width: MirWidth::Byte,
                            signed: false,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    ..
                } if *mem == scratch
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Compare {
                    right: MirValue::PointerCell(mem),
                    ..
                } if *mem == rhs
            )
        }));
    }

    #[test]
    fn materialization_keeps_live_staged_byte_compare_rhs() {
        let scratch = MirMem::ZeroPage(MirZpSlot(0));
        let rhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let lhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5D));
        let sink = MirMem::FixedZeroPage(MirFixedZpSlot(0x5E));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![
                        MirFixedZpSlot(0x5C),
                        MirFixedZpSlot(0x5D),
                        MirFixedZpSlot(0x5E),
                    ],
                    virtual_zero_page: vec![MirZpSlot(0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(rhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(scratch.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(lhs),
                            width: MirWidth::Byte,
                        },
                        MirOp::Compare {
                            dst: MirCondDest::Flags,
                            op: MirCompareOp::Lt,
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::PointerCell(scratch.clone()),
                            width: MirWidth::Byte,
                            signed: false,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(scratch.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(sink.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    ..
                } if *mem == scratch
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Compare {
                    right: MirValue::PointerCell(mem),
                    ..
                } if *mem == rhs
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == rhs
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                } if *mem == sink
            )
        }));
    }

    #[test]
    fn materialization_removes_fully_staged_byte_compare_temps() {
        let lhs_slot = MirMem::ZeroPage(MirZpSlot(0));
        let rhs_slot = MirMem::ZeroPage(MirZpSlot(1));
        let lhs = MirMem::FixedZeroPage(MirFixedZpSlot(0xE0));
        let rhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0xE0), MirFixedZpSlot(0x5C)],
                    virtual_zero_page: vec![MirZpSlot(0), MirZpSlot(1)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(lhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(lhs_slot.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(rhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(rhs_slot.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(lhs_slot.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Compare {
                            dst: MirCondDest::Flags,
                            op: MirCompareOp::Lt,
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::PointerCell(rhs_slot.clone()),
                            width: MirWidth::Byte,
                            signed: false,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    ..
                } if *mem == lhs_slot || *mem == rhs_slot
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    src: MirAddr::Direct(mem),
                    ..
                } if *mem == lhs
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Compare {
                    right: MirValue::PointerCell(mem),
                    ..
                } if *mem == rhs
            )
        }));
    }

    #[test]
    fn materialization_uses_direct_rhs_for_staged_byte_binary() {
        let scratch = MirMem::ZeroPage(MirZpSlot(0));
        let rhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let lhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5D));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x5C), MirFixedZpSlot(0x5D)],
                    virtual_zero_page: vec![MirZpSlot(0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(rhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(scratch.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(lhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::Add,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::PointerCell(scratch.clone()),
                            width: MirWidth::Byte,
                            carry_in: Some(MirCarryIn::Clear),
                            carry_out: MirCarryOut::Ignore,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    ..
                } if *mem == scratch
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Binary {
                    right: MirValue::PointerCell(mem),
                    ..
                } if *mem == rhs
            )
        }));
    }

    #[test]
    fn materialization_keeps_live_staged_byte_binary_rhs() {
        let scratch = MirMem::ZeroPage(MirZpSlot(0));
        let rhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let lhs = MirMem::FixedZeroPage(MirFixedZpSlot(0x5D));
        let sink = MirMem::FixedZeroPage(MirFixedZpSlot(0x5E));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![
                        MirFixedZpSlot(0x5C),
                        MirFixedZpSlot(0x5D),
                        MirFixedZpSlot(0x5E),
                    ],
                    virtual_zero_page: vec![MirZpSlot(0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(rhs.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(scratch.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(lhs),
                            width: MirWidth::Byte,
                        },
                        MirOp::Binary {
                            op: MirBinaryOp::Add,
                            dst: MirDef::Reg(MirReg::A),
                            left: MirValue::Def(MirDef::Reg(MirReg::A)),
                            right: MirValue::PointerCell(scratch.clone()),
                            width: MirWidth::Byte,
                            carry_in: Some(MirCarryIn::Clear),
                            carry_out: MirCarryOut::Ignore,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(scratch.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(sink.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    ..
                } if *mem == scratch
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Binary {
                    right: MirValue::PointerCell(mem),
                    ..
                } if *mem == rhs
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == rhs
            )
        }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                } if *mem == sink
            )
        }));
    }

    #[test]
    fn materialization_uses_ssa_lite_source_for_staged_x_load() {
        let scratch = MirMem::ZeroPage(MirZpSlot(0));
        let src = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x5C), MirFixedZpSlot(0x5D)],
                    virtual_zero_page: vec![MirZpSlot(0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(src.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(scratch.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::X),
                            src: MirAddr::Direct(scratch.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x5D))),
                            src: MirValue::Def(MirDef::Reg(MirReg::X)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::X),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == src
            )
        }));
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::X),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == scratch
            )
        }));
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(mem),
                    ..
                } if *mem == scratch
            )
        }));
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == src
            )
        }));
    }

    #[test]
    fn materialization_keeps_non_private_staged_x_load() {
        let local = MirMem::Local {
            id: LocalId(0),
            offset: 0,
        };
        let src = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x5C), MirFixedZpSlot(0x5D)],
                    locals: vec![MirStorageSlot {
                        purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                        id: MirStorageId(0),
                        name: Some("local".to_string()),
                        storage: MirStorageClass::Scalar,
                        base: MirStorageBase::Local(LocalId(0)),
                        offset: 0,
                        storage_size: 1,
                        scalar_width: Some(MirWidth::Byte),
                        mutable: true,
                        init: None,
                    }],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(src),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(local.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::X),
                            src: MirAddr::Direct(local.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x5D))),
                            src: MirValue::Def(MirDef::Reg(MirReg::X)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        assert!(materialized.routines[0].blocks[0].ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::X),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == local
            )
        }));
    }

    #[test]
    fn materialization_uses_ssa_lite_const_for_staged_y_load() {
        let scratch = MirMem::ZeroPage(MirZpSlot(0));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x5C)],
                    virtual_zero_page: vec![MirZpSlot(0)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 7,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(scratch.clone()),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::Y),
                            src: MirAddr::Direct(scratch.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x5C))),
                            src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::Y),
                    value: 7,
                    width: MirWidth::Byte,
                }
            )
        }));
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::Y),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == scratch
            )
        }));
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                }
            )
        }));
    }

    #[test]
    fn materialization_keeps_a_load_live_across_y_load() {
        let src = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
        let dst = MirMem::FixedZeroPage(MirFixedZpSlot(0x5D));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    fixed_zero_page: vec![MirFixedZpSlot(0x5C), MirFixedZpSlot(0x5D)],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "bb0".to_string(),
                    params: Vec::new(),
                    ops: vec![
                        MirOp::Load {
                            dst: MirDef::Reg(MirReg::A),
                            src: MirAddr::Direct(src.clone()),
                            width: MirWidth::Byte,
                        },
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::Y),
                            value: 0,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(dst),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    ],
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        assert!(materialized.routines[0].blocks[0].ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == src
            )
        }));
    }

    #[test]
    fn materialization_does_not_forward_ssa_lite_const_across_call() {
        let scratch = MirMem::ZeroPage(MirZpSlot(0));
        let mir = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Main".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame {
                        fixed_zero_page: vec![MirFixedZpSlot(0x5C)],
                        virtual_zero_page: vec![MirZpSlot(0)],
                        ..MirFrame::default()
                    },
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: vec![
                            MirOp::LoadImm {
                                dst: MirDef::Reg(MirReg::A),
                                value: 7,
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(scratch.clone()),
                                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                                width: MirWidth::Byte,
                            },
                            MirOp::Call {
                                additional_results: Vec::new(),
                                target: MirCallTarget::Routine(RoutineId(1)),
                                abi: MirCallAbi {
                                    library: None,
                                    additional_results: Vec::new(),
                                    params: Vec::new(),
                                    result: None,
                                    clobbers: MirRegisterSet {
                                        a: true,
                                        x: true,
                                        y: true,
                                        flags: true,
                                        ..MirRegisterSet::default()
                                    },
                                    preserves: MirRegisterSet::default(),
                                },
                                args: Vec::new(),
                                result: None,
                                effects: MirEffects::default(),
                            },
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::Y),
                                src: MirAddr::Direct(scratch.clone()),
                                width: MirWidth::Byte,
                            },
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x5C))),
                                src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                                width: MirWidth::Byte,
                            },
                        ],
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(1),
                    name: "Callee".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: vec![MirBlock {
                        id: MirBlockId(0),
                        label: "bb0".to_string(),
                        params: Vec::new(),
                        ops: Vec::new(),
                        terminator: MirTerminator::Return,
                    }],
                    effects: MirEffects::default(),
                },
            ],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        let materialized = materialize_program(mir, &Mir6502Config::default()).unwrap();
        let ops = &materialized.routines[0].blocks[0].ops;
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::Y),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == scratch
            )
        }));
    }

    #[test]
    fn materialization_fuses_two_loaded_byte_compare() {
        let output = generate_mir6502_source_with_origin(
            "BYTE i=$E0, n=$5C PROC Main() i=2 n=5 WHILE i<n DO i==+1 OD RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[0xA5, 0xE0, 0xC5, 0x5C, 0xB0]
        ));
    }

    #[test]
    fn uninitialized_local_arrays_are_deferred_after_mir_code() {
        let output = generate_mir6502_source_with_origin(
            "BYTE sink PROC LocalOnly() BYTE ARRAY small(4), big(257), initialized(4)=[1 2 3 4] sink=small(0)+big(0)+initialized(0) RETURN PROC Main() LocalOnly() RETURN",
            0x3000,
        );

        let small = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "small")
            .expect("small storage symbol");
        let big = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "big")
            .expect("big storage symbol");
        let initialized = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "initialized")
            .expect("initialized storage symbol");
        let emitted_end = output.origin.wrapping_add(output.bytes.len() as u16);

        assert_eq!(
            output.skipped_ranges,
            vec![
                crate::codegen::SkippedRange {
                    start: small.address,
                    len: 4
                },
                crate::codegen::SkippedRange {
                    start: big.address,
                    len: 257
                }
            ]
        );
        assert!(initialized.address < emitted_end);
        assert!(small.address >= emitted_end);
        assert!(big.address >= emitted_end);
    }

    #[test]
    fn local_sized_byte_array_absolute_initializer_binds_mir_index_base() {
        let output = generate_mir6502_source_with_origin(
            "PROC SetColor(BYTE i) BYTE ARRAY colors(4)=$2C0 colors(i)=$42 RETURN PROC Main() SetColor(1) RETURN",
            0x3000,
        );

        let direct_absolute_store =
            bytes_contain(
                &output.bytes,
                &[0xAC, 0x00, 0x30, 0xA9, 0x42, 0x99, 0xC0, 0x02],
            ) || bytes_contain(&output.bytes, &[0xA9, 0x42, 0x99, 0xC0, 0x02]);
        let indirect_store_through_absolute_base = bytes_contain(
            &output.bytes,
            &[0xA9, 0xC0, 0x85, 0xAC, 0xA9, 0x02, 0x85, 0xAD],
        );

        assert!(
            direct_absolute_store || indirect_store_through_absolute_base,
            "local absolute array did not target $02C0: {:02X?}",
            output.bytes
        );
    }

    #[test]
    fn card_indexed_page_aligned_static_byte_array_uses_paged_indirect_y() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY data(512)=$6000 CARD i=$E0 BYTE out=$E2 PROC Main() out=data(i) RETURN",
            0x3000,
        );

        assert!(
            bytes_contain(
                &output.bytes,
                &[
                    crate::codegen::opcode::LDY_ZP,
                    0xE0,
                    crate::codegen::opcode::LDA_IMM,
                    0x60,
                    crate::codegen::opcode::CLC,
                    crate::codegen::opcode::ADC_ZP,
                    0xE1,
                    crate::codegen::opcode::STA_ZP,
                    0xAD,
                    crate::codegen::opcode::LDA_IMM,
                    0x00,
                    crate::codegen::opcode::STA_ZP,
                    0xAC,
                    crate::codegen::opcode::LDA_IZY,
                    0xAC,
                ],
            ),
            "CARD-indexed aligned static byte load did not use paged indirect-Y: {:02X?}",
            output.bytes
        );
    }

    #[test]
    fn card_indexed_unaligned_static_byte_array_carries_low_sum_into_page() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY data(512)=$6081 CARD i=$E0 BYTE out=$E2 PROC Main() out=data(i) RETURN",
            0x3000,
        );

        assert!(
            bytes_contain(
                &output.bytes,
                &[
                    crate::codegen::opcode::LDA_IMM,
                    0x81,
                    crate::codegen::opcode::CLC,
                    crate::codegen::opcode::ADC_ZP,
                    0xE0,
                    crate::codegen::opcode::TAY,
                    crate::codegen::opcode::LDA_IMM,
                    0x60,
                    crate::codegen::opcode::ADC_ZP,
                    0xE1,
                    crate::codegen::opcode::STA_ZP,
                    0xAD,
                    crate::codegen::opcode::LDA_IMM,
                    0x00,
                    crate::codegen::opcode::STA_ZP,
                    0xAC,
                    crate::codegen::opcode::LDA_IZY,
                    0xAC,
                ],
            ),
            "CARD-indexed unaligned static byte load lost the low-byte carry path: {:02X?}",
            output.bytes
        );
    }

    #[test]
    fn global_inline_byte_array_computed_index_uses_absolute_y() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY colors(0)=[$68 $0C $96 $38] BYTE i,j,out PROC Main() out=colors((i+j)&3) RETURN",
            0x3000,
        );
        let colors = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "colors")
            .expect("colors storage symbol");
        let [lo, hi] = colors.address.to_le_bytes();

        assert!(bytes_contain(&output.bytes, &[0xB9, lo, hi]));
    }

    #[test]
    fn global_byte_array_inc_dec_uses_native_absolute_x_updates() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY colors(4) BYTE i PROC Main() colors(i)=colors(i)+1 colors(i)=colors(i)-1 RETURN",
            0x3000,
        );
        let colors = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "colors")
            .expect("colors storage symbol");
        let [lo, hi] = colors.address.to_le_bytes();

        assert!(bytes_contain(&output.bytes, &[0xFE, lo, hi]));
        assert!(bytes_contain(&output.bytes, &[0xDE, lo, hi]));
    }

    #[test]
    fn absolute_byte_array_update_avoids_native_read_modify_write() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY colors(4)=$D000 BYTE i PROC Main() colors(i)=colors(i)+1 RETURN",
            0x3000,
        );

        assert!(!bytes_contain(&output.bytes, &[0xFE, 0x00, 0xD0]));
        assert!(!bytes_contain(&output.bytes, &[0xDE, 0x00, 0xD0]));
    }

    #[test]
    fn local_inline_byte_array_computed_index_uses_absolute_y() {
        let output = generate_mir6502_source_with_origin(
            "BYTE i,j,out PROC Main() BYTE ARRAY colors(0)=[$68 $0C $96 $38] out=colors((i+j)&3) RETURN",
            0x3000,
        );
        let colors = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "colors")
            .expect("colors storage symbol");
        let [lo, hi] = colors.address.to_le_bytes();

        assert!(output.skipped_ranges.is_empty());
        assert!(bytes_contain(&output.bytes, &[0xB9, lo, hi]));
    }

    #[test]
    fn local_record_scalars_reserve_full_storage() {
        let output = generate_mir6502_source_with_origin(
            "TYPE REAL=[CARD r1,r2,r3] PROC Main() REAL x,y RETURN",
            0x3000,
        );

        let x = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "x"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Main".into())
            })
            .expect("x local storage symbol");
        let y = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "y"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Main".into())
            })
            .expect("y local storage symbol");

        assert_eq!(x.size, 6);
        assert_eq!(y.size, 6);
        assert_eq!(y.address, x.address.wrapping_add(6));
        assert!(output.skipped_ranges.is_empty());
    }

    #[test]
    fn define_sized_global_arrays_preserve_logical_sizes_with_deferred_nonbyte_storage() {
        let output = generate_mir6502_source_with_origin(
            "DEFINE max=\"255\" BYTE rb INT ARRAY xd(max) BYTE ARRAY alive(max), expl(max) PROC Main() alive(0)=1 expl(1)=2 RETURN",
            0x3000,
        );

        let symbol = |name: &str| {
            output
                .map
                .storage_symbols
                .iter()
                .find(|symbol| {
                    symbol.name == name
                        && symbol.scope == crate::codegen::CodegenSymbolScope::Global
                })
                .unwrap_or_else(|| panic!("{name} storage symbol"))
        };
        let rb = symbol("rb");
        let xd = symbol("xd");
        let alive = symbol("alive");
        let expl = symbol("expl");

        assert_eq!(rb.size, 1);
        assert_eq!(xd.size, 255 * 2);
        assert_eq!(alive.size, 255);
        assert_eq!(expl.size, 255);
        assert_eq!(alive.address, rb.address.wrapping_add(1));
        assert_eq!(expl.address, alive.address.wrapping_add(255));
        assert_eq!(
            output.skipped_ranges,
            vec![crate::codegen::SkippedRange {
                start: xd.address,
                len: 255 * 2,
            }]
        );
        assert!(xd.address >= output.origin.wrapping_add(output.bytes.len() as u16));
    }

    #[test]
    fn sized_byte_array_char_initializer_preserves_atascii_bytes_in_mir_output() {
        let output = generate_mir6502_source_with_origin(
            r#"BYTE ARRAY shape(6)=['\{$00}'@'\{INV: }'\{$02}'A'\{$FF}] PROC Main() RETURN"#,
            0x3000,
        );
        let shape = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "shape" && symbol.scope == crate::codegen::CodegenSymbolScope::Global
            })
            .expect("shape storage symbol");
        let start = usize::from(shape.address.wrapping_sub(output.origin));

        assert_eq!(
            &output.bytes[start..start + 6],
            &[0x00, b'@', 0xA0, 0x02, b'A', 0xFF]
        );
    }

    #[test]
    fn sized_byte_array_screen_escape_emits_screen_codes_in_mir_output() {
        let output = generate_mir6502_source_with_origin(
            r#"BYTE ARRAY shape(6)=['\{SCREEN: }'\{SCREEN:A}'\{SCREEN:_}'\{SCREEN:`}'\{SCREEN:a}'\{SCREEN:~}] PROC Main() RETURN"#,
            0x3000,
        );
        let shape = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "shape" && symbol.scope == crate::codegen::CodegenSymbolScope::Global
            })
            .expect("shape storage symbol");
        let start = usize::from(shape.address.wrapping_sub(output.origin));

        assert_eq!(
            &output.bytes[start..start + 6],
            &[0x00, 0x21, 0x3f, 0x60, 0x61, 0x7e]
        );
    }

    #[test]
    fn unsized_byte_array_initializer_emits_pointer_descriptor_in_mir_output() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY data=[1 2 3 4] BYTE i,out PROC Main() i=1 out=data(i) RETURN",
            0x3000,
        );
        let data = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "data" && symbol.scope == crate::codegen::CodegenSymbolScope::Global
            })
            .expect("data storage symbol");
        let descriptor = usize::from(data.address.wrapping_sub(output.origin));
        let backing = u16::from_le_bytes([output.bytes[descriptor], output.bytes[descriptor + 1]]);
        let backing_start = usize::from(backing.wrapping_sub(output.origin));

        assert_eq!(
            &output.bytes[backing_start..backing_start + 4],
            &[1, 2, 3, 4]
        );
        assert_eq!(data.size, 2);
    }

    #[test]
    fn large_global_byte_arrays_are_deferred_after_mir_code() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY small(256), big(257) BYTE sink PROC Main() sink=small(0)+big(0) RETURN",
            0x3000,
        );

        let small = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "small")
            .expect("small storage symbol");
        let big = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "big")
            .expect("big storage symbol");

        assert_eq!(
            output.skipped_ranges,
            vec![crate::codegen::SkippedRange {
                start: big.address,
                len: 257
            }]
        );
        assert!(small.address < output.origin.wrapping_add(output.bytes.len() as u16));
        assert!(big.address >= output.origin.wrapping_add(output.bytes.len() as u16));
    }

    #[test]
    fn uninitialized_sized_nonbyte_global_arrays_are_deferred_after_mir_code() {
        let output = generate_mir6502_source_with_origin(
            "CARD ARRAY cards(2) INT ARRAY ints(3) PROC Main() cards(0)=1 ints(0)=-1 RETURN",
            0x3000,
        );
        let emitted_end = output.origin.wrapping_add(output.bytes.len() as u16);
        let symbol = |name| {
            output
                .map
                .storage_symbols
                .iter()
                .find(|symbol| symbol.name == name)
                .expect("array storage symbol")
        };
        let cards = symbol("cards");
        let ints = symbol("ints");

        assert_eq!(
            output.skipped_ranges,
            vec![
                crate::codegen::SkippedRange {
                    start: cards.address,
                    len: 4,
                },
                crate::codegen::SkippedRange {
                    start: ints.address,
                    len: 6,
                },
            ]
        );
        assert!(cards.address >= emitted_end);
        assert_eq!(ints.address, cards.address.wrapping_add(cards.size));
        assert_eq!(output.map.skipped_ranges, output.skipped_ranges);
    }

    #[test]
    fn initialized_nonbyte_global_arrays_remain_in_the_load_image() {
        let output = generate_mir6502_source_with_origin(
            "CARD ARRAY cards(2)=[1 2] PROC Main() cards(0)=cards(1) RETURN",
            0x3000,
        );
        let cards = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "cards")
            .expect("initialized array storage symbol");

        assert!(output.skipped_ranges.is_empty());
        assert!(cards.address < output.origin.wrapping_add(output.bytes.len() as u16));
    }

    #[test]
    fn program_end_word_follows_nonbyte_arrays_declared_across_modules() {
        let output = generate_mir6502_source_with_origin(
            "CARD endprog CARD ARRAY cards(2) MODULE INT ARRAY ints(3) PROC Main() cards(0)=1 ints(0)=-1 RETURN SET endprog=*",
            0x3000,
        );
        let endprog = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "endprog")
            .expect("program end word");
        let offset = usize::from(endprog.address.wrapping_sub(output.origin));
        let patched = u16::from_le_bytes([output.bytes[offset], output.bytes[offset + 1]]);
        let skipped_end = output
            .skipped_ranges
            .iter()
            .map(|range| range.start.wrapping_add(range.len))
            .max()
            .expect("deferred non-byte arrays");

        assert_eq!(
            output
                .skipped_ranges
                .iter()
                .map(|range| range.len)
                .collect::<Vec<_>>(),
            vec![4, 6]
        );
        assert_eq!(patched, skipped_end);
    }

    #[test]
    fn mir_program_end_word_uses_deferred_storage_high_water() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY buffer PROC UsesBacking() BYTE ARRAY temp(300) temp(0)=1 RETURN PROC Main() UsesBacking() RETURN SET buffer=*",
            0x3000,
        );

        let buffer = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "buffer")
            .expect("buffer storage symbol");
        let offset = usize::from(buffer.address.wrapping_sub(output.origin));
        let patched = u16::from_le_bytes([output.bytes[offset], output.bytes[offset + 1]]);
        let skipped_end = output
            .skipped_ranges
            .iter()
            .map(|range| range.start.wrapping_add(range.len))
            .max()
            .expect("skipped range");

        assert_eq!(patched, skipped_end);
        assert_eq!(output.map.skipped_ranges, output.skipped_ranges);
        assert_eq!(
            crate::codegen::format_load_file(&output).len(),
            6 + output.bytes.len() + 6
        );
    }

    #[test]
    fn mir_program_end_word_follows_all_deferred_storage() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY buffer, global_big(300) BYTE sink PROC UsesBacking() BYTE ARRAY local_big(301) local_big(0)=global_big(0) sink=local_big(0) RETURN PROC Main() UsesBacking() RETURN SET buffer=*",
            0x3000,
        );

        let buffer = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "buffer")
            .expect("buffer storage symbol");
        let offset = usize::from(buffer.address.wrapping_sub(output.origin));
        let patched = u16::from_le_bytes([output.bytes[offset], output.bytes[offset + 1]]);
        let emitted_end = output.origin.wrapping_add(output.bytes.len() as u16);
        let skipped_end = output
            .skipped_ranges
            .iter()
            .map(|range| range.start.wrapping_add(range.len))
            .max()
            .expect("skipped ranges");

        assert_eq!(output.skipped_ranges.len(), 2);
        assert!(
            output
                .skipped_ranges
                .iter()
                .all(|range| range.start >= emitted_end)
        );
        assert_eq!(patched, skipped_end);
    }

    #[test]
    fn mir_program_end_word_applies_to_scalar_card_set_current_location() {
        let output = generate_mir6502_source_with_origin(
            "CARD endprog BYTE ARRAY global_big(300) PROC Main() global_big(0)=1 RETURN SET endprog=*",
            0x3000,
        );

        let endprog = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "endprog")
            .expect("endprog storage symbol");
        let offset = usize::from(endprog.address.wrapping_sub(output.origin));
        let patched = u16::from_le_bytes([output.bytes[offset], output.bytes[offset + 1]]);
        let skipped_end = output
            .skipped_ranges
            .iter()
            .map(|range| range.start.wrapping_add(range.len))
            .max()
            .expect("skipped ranges");

        assert_eq!(patched, skipped_end);
        assert_ne!(patched, 0);
    }

    #[test]
    fn mir_compile_time_sets_emit_no_runtime_initializer() {
        let output = generate_mir6502_source_with_origin(
            "SET $22F=0 SET $E=$E6 SET $F=0 SET $491=$E6 SET $492=0 SET $E=$3000 SET $491=$3000 PROC Main() RETURN",
            0x3000,
        );

        assert_eq!(output.bytes, [crate::codegen::opcode::RTS]);
        assert_eq!(output.run_address, 0x3000);
        assert!(
            output
                .map
                .routine_addresses
                .iter()
                .all(|routine| routine.name != "<program>")
        );
    }

    #[test]
    fn mir_numeric_helper_set_changes_compile_time_call_target() {
        let output = generate_mir6502_source_with_origin(
            "SET $4E8=$4000 CARD left,right,result PROC Main() result=left*right RETURN",
            0x3000,
        );

        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::JSR_ABS, 0x00, 0x40]
        ));
        assert!(!bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::JSR_ABS, 0x00, 0xA0]
        ));
    }

    #[test]
    fn mir_segment_high_water_spans_modules() {
        let output = generate_mir6502_source_with_origin(
            "BYTE ARRAY buffer, first_big(300) MODULE BYTE sink PROC UsesBacking() BYTE ARRAY second_big(301) second_big(0)=first_big(0) sink=second_big(0) RETURN MODULE PROC Main() UsesBacking() RETURN SET buffer=*",
            0x3000,
        );

        let buffer = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "buffer")
            .expect("buffer storage symbol");
        let offset = usize::from(buffer.address.wrapping_sub(output.origin));
        let patched = u16::from_le_bytes([output.bytes[offset], output.bytes[offset + 1]]);
        let skipped_end = output
            .skipped_ranges
            .iter()
            .map(|range| range.start.wrapping_add(range.len))
            .max()
            .expect("skipped ranges");

        assert_eq!(output.skipped_ranges.len(), 2);
        assert_eq!(patched, skipped_end);
        assert_eq!(output.map.skipped_ranges, output.skipped_ranges);
    }

    #[test]
    fn tn_deferred_storage_starts_after_final_mir_bytes() {
        let output = generate_mir6502_sample("samples/tn/modern/TN.ACT", 0x2C00);
        let emitted_end = output.origin.wrapping_add(output.bytes.len() as u16);
        let mut skipped_lengths = output
            .skipped_ranges
            .iter()
            .map(|range| range.len)
            .collect::<Vec<_>>();
        skipped_lengths.sort_unstable();

        assert_eq!(
            skipped_lengths,
            vec![16, 32, 40, 47, 47, 130, 130, 1171, 1171],
            "TN should defer every eligible uninitialized global and local array backing range"
        );
        // Path-name pointers are initialized once for each panel. They must
        // relocate to the deferred path buffers, beyond the final code/data.
        for prefix in ["lp", "rp"] {
            let storage = |name: &str| {
                output
                    .map
                    .storage_symbols
                    .iter()
                    .find(|symbol| symbol.name == name)
                    .unwrap_or_else(|| panic!("missing TN storage {name}"))
            };
            let names = storage(&format!("{prefix}_names"));
            let path = storage(&format!("{prefix}_PathBuf"));
            let descriptor = usize::from(names.address - output.origin);
            let backing =
                u16::from_le_bytes(output.bytes[descriptor..descriptor + 2].try_into().unwrap());
            assert!(backing >= output.origin && backing + 10 <= emitted_end);
            let offset = usize::from(backing - output.origin);
            for (i, displacement) in [10u16, 11, 20, 29, 38].into_iter().enumerate() {
                let entry = offset + i * 2;
                assert_eq!(
                    u16::from_le_bytes(output.bytes[entry..entry + 2].try_into().unwrap()),
                    path.address + displacement,
                    "{prefix}_names[{i}] must address its panel's path buffer"
                );
            }
        }
        // The active and saved panels include their own tagged-file count.
        for name in ["active", "leftPanel", "rightPanel"] {
            let symbol = output
                .map
                .storage_symbols
                .iter()
                .find(|symbol| symbol.name == name)
                .unwrap_or_else(|| panic!("missing TN panel record {name}"));
            assert_eq!(symbol.size, 9, "{name} must preserve the panel layout");
            assert!(symbol.array.is_none(), "{name} should be a record value");
            assert!(symbol.address >= output.origin);
            assert!(symbol.address + symbol.size <= emitted_end);
        }
        assert!(
            output
                .skipped_ranges
                .iter()
                .all(|range| range.start >= emitted_end),
            "skipped ranges must not overlap final code: emitted_end=${emitted_end:04X}, skipped={:?}",
            output.skipped_ranges
        );
        let mut reserved = output.skipped_ranges.clone();
        reserved.sort_by_key(|range| range.start);
        assert!(
            reserved
                .windows(2)
                .all(|pair| pair[0].start + pair[0].len <= pair[1].start)
        );
        let storage_end = reserved
            .iter()
            .map(|r| r.start + r.len)
            .max()
            .unwrap()
            .max(emitted_end);
        let buffer = output
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name == "buffer")
            .unwrap();
        let offset = usize::from(buffer.address - output.origin);
        let copy_start = u16::from_le_bytes(output.bytes[offset..offset + 2].try_into().unwrap());
        assert_eq!(
            copy_start, storage_end,
            "SET BUFFER=* follows code, homes and deferred arrays"
        );
        assert!(
            copy_start < 0xA000 - 4096,
            "retain at least 4K below the cartridge window"
        );
        for (name, address) in [("screen", 0xE6), ("allocp", 0xE8)] {
            assert_eq!(
                output
                    .map
                    .storage_symbols
                    .iter()
                    .find(|s| s.name == name)
                    .unwrap()
                    .address,
                address
            );
        }
    }

    #[test]
    fn nir_data_relocations_lower_to_stable_mir_targets() {
        let source = "BYTE ARRAY dlist(3)=[$41 <dlist >dlist] CARD ARRAY handlers(1)=[@Draw] PROC Draw() RETURN";
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze(&program).expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir = crate::nir::lower_program(&semir);
        let mir = lower_program(&nir).expect("lower relocatable MIR data");

        verify_program(&mir, MirPhase::PreMaterialization).expect("verify MIR relocations");
        let dlist = mir
            .globals
            .iter()
            .find(|global| global.name == "dlist")
            .expect("dlist global");
        let Some(MirGlobalInit::Bytes { image, .. }) = &dlist.init else {
            panic!("expected dlist data image");
        };
        assert_eq!(image.bytes, [0x41, 0, 0]);
        assert!(matches!(
            image.relocations.as_slice(),
            [
                MirDataRelocation {
                    kind: MirDataRelocationKind::Low8,
                    target: MirDataRelocationTarget::Global(id0),
                    ..
                },
                MirDataRelocation {
                    kind: MirDataRelocationKind::High8,
                    target: MirDataRelocationTarget::Global(id1),
                    ..
                }
            ] if id0 == id1 && *id0 == dlist.id
        ));
        let handlers = mir
            .globals
            .iter()
            .find(|global| global.name == "handlers")
            .expect("handlers global");
        let Some(MirGlobalInit::Descriptor { backing, .. }) = &handlers.init else {
            panic!("expected handler descriptor");
        };
        assert!(matches!(
            backing.image.relocations.as_slice(),
            [MirDataRelocation {
                kind: MirDataRelocationKind::Word16,
                target: MirDataRelocationTarget::Routine(RoutineId(0)),
                ..
            }]
        ));
        let printed = format_program(&mir);
        assert!(printed.contains("relocs=[1:lo(g"), "{printed}");
        assert!(printed.contains("word(r0)"), "{printed}");
    }

    #[test]
    fn mir_data_relocations_follow_final_storage_layout() {
        for origin in [0x3000, 0x4200] {
            let output = generate_mir6502_source_with_origin(
                "BYTE ARRAY dlist(4)=[$41 <dlist+2 >dlist $70] PROC Main() RETURN",
                origin,
            );
            let dlist = output
                .map
                .storage_symbols
                .iter()
                .find(|symbol| symbol.name == "dlist")
                .expect("dlist storage symbol");
            let offset = usize::from(dlist.address.wrapping_sub(output.origin));

            assert_eq!(
                &output.bytes[offset..offset + 4],
                &[
                    0x41,
                    dlist.address.wrapping_add(2) as u8,
                    (dlist.address >> 8) as u8,
                    0x70,
                ]
            );
        }
    }

    #[test]
    fn mir_word_data_relocation_targets_routine_address() {
        let output = generate_mir6502_source_with_origin(
            "CARD ARRAY handlers(1)=[@Draw] PROC Draw() RETURN",
            0x3000,
        );
        let handlers = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "handlers")
            .expect("handler descriptor");
        let draw = output
            .map
            .routine_addresses
            .iter()
            .find(|routine| routine.name == "Draw")
            .expect("Draw routine");
        let backing_address = handlers.address.wrapping_sub(2);
        let offset = usize::from(backing_address.wrapping_sub(output.origin));

        assert_eq!(
            u16::from_le_bytes([output.bytes[offset], output.bytes[offset + 1]]),
            draw.address
        );
    }

    #[test]
    fn mir_data_relocations_resolve_fixed_local_and_parameter_storage() {
        let fixed = generate_mir6502_source_with_origin(
            "BYTE hscrol=$D404 BYTE ARRAY refs(2)=[<hscrol >hscrol] PROC Main() RETURN",
            0x3000,
        );
        assert_eq!(&fixed.bytes[..2], &[0x04, 0xD4]);

        let local_source = "PROC Main(BYTE param) BYTE local BYTE ARRAY refs(4)=[<local >local <param >param] local=param RETURN";
        let output = generate_mir6502_source_with_origin(local_source, 0x3000);
        let local = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "local"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Main".into())
            })
            .expect("local storage");
        let param = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "param"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Main".into())
            })
            .expect("parameter storage");
        let refs = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.name == "refs"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Main".into())
            })
            .expect("local relocation array");
        let offset = usize::from(refs.address.wrapping_sub(output.origin));

        assert_eq!(
            &output.bytes[offset..offset + 4],
            &[
                local.address as u8,
                (local.address >> 8) as u8,
                param.address as u8,
                (param.address >> 8) as u8,
            ]
        );
    }

    #[test]
    fn classifier_rejects_deref_before_pointer_support() {
        let place = crate::nir::NirPlace {
            kind: crate::nir::NirPlaceKind::Deref {
                addr: crate::nir::NirValue::ConstU16(0x4000),
            },
            ty: Some(crate::nir::NirType {
                kind: crate::nir::NirTypeKind::U8,
                summary: "Byte".to_string(),
                width: Some(crate::target::ByteSize::ONE),
                pointer: false,
            }),
        };
        assert!(matches!(
            super::classify::classify_place(&place),
            super::classify::MirPlaceShape::PointerDeref { .. }
        ));
    }

    #[test]
    fn direct_native_real_branch_uses_packed_flag_compare() {
        let source = r#"
            REAL left, right
            BYTE stored, branched

            PROC StoreValue()
              stored=left<right
            RETURN

            PROC Main()
              IF left<right THEN
                branched=1
              ELSE
                branched=2
              FI
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let mir = lower_program(&nir).expect("lower MIR6502");
        let formatted = format_program(&mir);
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        let packed_block = main
            .blocks
            .iter()
            .find(|block| {
                block
                    .ops
                    .iter()
                    .any(|op| matches!(op, MirOp::PackedRealCompare { .. }))
            })
            .expect("packed compare block");

        assert_eq!(
            formatted
                .matches("packed_real_cmp.flags FR0 lt FR1")
                .count(),
            1
        );
        assert!(
            !packed_block
                .ops
                .iter()
                .any(|op| matches!(op, MirOp::Compare { .. })),
            "the direct branch must not also contain the bytewise Boolean DAG"
        );
        assert!(
            formatted.matches("cmp.b").count() > 6,
            "the value-producing REAL comparison must retain Boolean lowering:\n{formatted}"
        );
    }

    #[test]
    fn native_real_copy_and_negation_use_compact_packed_ops() {
        let source = r#"
            REAL source_value, copied, negated

            PROC Main()
              copied=source_value
              negated=-source_value
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let mir = lower_program(&nir).expect("lower MIR6502");
        let ops = mir
            .routines
            .iter()
            .flat_map(|routine| &routine.blocks)
            .flat_map(|block| &block.ops)
            .collect::<Vec<_>>();

        assert!(
            ops.iter()
                .any(|op| matches!(op, MirOp::PackedRealCopy { negate: false, .. }))
        );
        assert!(
            ops.iter()
                .any(|op| matches!(op, MirOp::PackedRealCopy { negate: true, .. }))
        );
        assert!(ops.iter().all(|op| !matches!(
            op,
            MirOp::Call {
                target: MirCallTarget::AtariFpp(MirAtariFppService::Subtract),
                ..
            }
        )));
    }

    #[test]
    fn atari_fpp_calls_use_the_audited_workspace_contract() {
        let workspace = MirMemoryEffect::Regions(vec![MirMemoryRegion {
            kind: MirMemoryRegionKind::ZeroPage,
            offset: 0x00D4,
            size: 0x002C,
        }]);
        for service in [
            MirAtariFppService::IntegerToFloat,
            MirAtariFppService::FloatToInteger,
            MirAtariFppService::Add,
            MirAtariFppService::Subtract,
            MirAtariFppService::Multiply,
            MirAtariFppService::Divide,
        ] {
            let effects = service.effects();
            assert_eq!(effects.memory_reads, workspace);
            assert_eq!(effects.memory_writes, workspace);
            assert_eq!(
                effects.clobbers,
                MirRegisterSet {
                    a: true,
                    x: true,
                    y: true,
                    flags: true,
                    sp: false,
                }
            );
            assert_eq!(effects.stack_depth_delta, Some(0));
            assert!(!effects.may_call_os);
            assert!(!effects.opaque);
        }

        let source = r#"
            REAL left, right, result

            PROC Main()
              result=left*right
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir = crate::nir::lower_program(&semir);
        let mir = lower_program(&nir).expect("lower MIR6502");
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        for address in 0xD4..=0xFF {
            assert!(
                main.frame
                    .fixed_zero_page
                    .contains(&MirFixedZpSlot(address)),
                "FPP workspace byte ${address:02X} must be allocator-reserved"
            );
        }
        assert!(main.blocks.iter().flat_map(|block| &block.ops).any(|op| {
            matches!(
                op,
                MirOp::Call {
                    target: MirCallTarget::AtariFpp(MirAtariFppService::Multiply),
                    effects,
                    ..
                } if effects == &MirAtariFppService::Multiply.effects()
            )
        }));
        verify_program(&mir, MirPhase::PreMaterialization)
            .expect("audited FPP effect verifies before materialization");

        let mut invalid = mir.clone();
        let invalid_effects = invalid
            .routines
            .iter_mut()
            .flat_map(|routine| &mut routine.blocks)
            .flat_map(|block| &mut block.ops)
            .find_map(|op| match op {
                MirOp::Call {
                    target: MirCallTarget::AtariFpp(MirAtariFppService::Multiply),
                    effects,
                    ..
                } => Some(effects),
                _ => None,
            })
            .expect("lowered multiply call");
        invalid_effects.memory_writes = MirMemoryEffect::None;
        let diagnostics = verify_program(&invalid, MirPhase::PreMaterialization)
            .expect_err("the verifier must reject weakened FPP effects");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains(
            "Atari FPP service call effects must match the audited register and workspace contract"
        )
        }));
    }

    #[test]
    fn adjacent_native_real_arithmetic_keeps_the_intermediate_in_fr0() {
        let source = r#"
            REAL x, y, result

            PROC Main()
              result=x*y+0.5
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let chained_local = nir.routines[0]
            .blocks
            .iter()
            .flat_map(|block| block.ops.windows(2))
            .find_map(|pair| match (&pair[0], &pair[1]) {
                (
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Binary {
                        destination:
                            crate::nir::NirPlace {
                                kind: crate::nir::NirPlaceKind::Local { id, .. },
                                ..
                            },
                        ..
                    }),
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Binary {
                        left:
                            crate::nir::NirRealSource::Place(crate::nir::NirPlace {
                                kind: crate::nir::NirPlaceKind::Local { id: consumer, .. },
                                ..
                            }),
                        ..
                    }),
                ) if id == consumer => Some(*id),
                _ => None,
            })
            .expect("adjacent REAL arithmetic result");

        let mir = lower_program(&nir).expect("lower MIR6502");
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        assert!(main.frame.locals.iter().all(|slot| {
            !matches!(slot.base, MirStorageBase::Local(id) if id == chained_local)
        }));
        assert_eq!(
            main.blocks
                .iter()
                .flat_map(|block| &block.ops)
                .filter(|op| matches!(op, MirOp::PackedRealCopy { .. }))
                .count(),
            6
        );
    }

    #[test]
    fn native_real_arithmetic_does_not_chain_across_rhs_evaluation() {
        let source = r#"
            REAL x, y, result

            PROC Main()
              result=x*y+y
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let inner_result = nir.routines[0]
            .blocks
            .iter()
            .flat_map(|block| &block.ops)
            .find_map(|op| match op {
                crate::nir::NirOp::Real(crate::nir::NirRealOp::Binary {
                    operation: crate::nir::NirBinaryOp::Mul,
                    destination:
                        crate::nir::NirPlace {
                            kind: crate::nir::NirPlaceKind::Local { id, .. },
                            ..
                        },
                    ..
                }) => Some(*id),
                _ => None,
            })
            .expect("inner multiplication result");

        let mir = lower_program(&nir).expect("lower MIR6502");
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        assert!(
            main.frame.locals.iter().any(|slot| {
                matches!(slot.base, MirStorageBase::Local(id) if id == inner_result)
            })
        );
    }

    #[test]
    fn adjacent_native_real_copy_is_forwarded_into_integer_conversion() {
        let source = r#"
            REAL value
            INT result

            PROC Main()
              result=INT(value)
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let forwarded_local = nir.routines[0]
            .blocks
            .iter()
            .flat_map(|block| block.ops.windows(2))
            .find_map(|pair| match (&pair[0], &pair[1]) {
                (
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Copy {
                        destination:
                            crate::nir::NirPlace {
                                kind: crate::nir::NirPlaceKind::Local { id, .. },
                                ..
                            },
                        ..
                    }),
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::RealToInteger {
                        source:
                            crate::nir::NirPlace {
                                kind: crate::nir::NirPlaceKind::Local { id: consumer, .. },
                                ..
                            },
                        ..
                    }),
                ) if id == consumer => Some(*id),
                _ => None,
            })
            .expect("adjacent REAL copy and integer conversion");

        let mir = lower_program(&nir).expect("lower MIR6502");
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        assert!(main.frame.locals.iter().all(|slot| {
            !matches!(slot.base, MirStorageBase::Local(id) if id == forwarded_local)
        }));
        assert_eq!(
            main.blocks
                .iter()
                .flat_map(|block| &block.ops)
                .filter(|op| matches!(op, MirOp::PackedRealCopy { .. }))
                .count(),
            1
        );
    }

    #[test]
    fn native_real_right_copy_is_forwarded_across_static_fr0_staging() {
        let source = r#"
            REAL value, result

            PROC Main()
              result=1.25-value
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let forwarded_local = nir.routines[0]
            .blocks
            .iter()
            .flat_map(|block| block.ops.windows(2))
            .find_map(|pair| match (&pair[0], &pair[1]) {
                (
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Copy {
                        destination:
                            crate::nir::NirPlace {
                                kind: crate::nir::NirPlaceKind::Local { id, .. },
                                ..
                            },
                        ..
                    }),
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Binary {
                        operation: crate::nir::NirBinaryOp::Sub,
                        left: crate::nir::NirRealSource::Static { .. },
                        right:
                            crate::nir::NirRealSource::Place(crate::nir::NirPlace {
                                kind: crate::nir::NirPlaceKind::Local { id: consumer, .. },
                                ..
                            }),
                        ..
                    }),
                ) if id == consumer => Some(*id),
                _ => None,
            })
            .expect("copied REAL right operand");

        let mir = lower_program(&nir).expect("lower MIR6502");
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        assert!(main.frame.locals.iter().all(|slot| {
            !matches!(slot.base, MirStorageBase::Local(id) if id == forwarded_local)
        }));
        assert!(
            main.blocks
                .iter()
                .flat_map(|block| block.ops.windows(2))
                .any(|pair| matches!(
                    pair,
                    [
                        MirOp::PackedRealCopy {
                            destination: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                                0xE0
                            ))),
                            ..
                        },
                        MirOp::PackedRealCopy {
                            source: MirAddr::Direct(MirMem::Static { .. }),
                            destination: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                                0xD4
                            ))),
                            ..
                        }
                    ]
                ))
        );
    }

    #[test]
    fn adjacent_native_real_right_results_stay_in_fpp_workspaces() {
        for (source, consumer_operation, expect_workspace_copy) in [
            (
                "REAL x,result INT n PROC Main() result=x/n RETURN",
                crate::nir::NirBinaryOp::Div,
                true,
            ),
            (
                "REAL x,y,z,result PROC Main() result=x+y*z RETURN",
                crate::nir::NirBinaryOp::Add,
                false,
            ),
        ] {
            let tokens = crate::lexer::tokenize(source).expect("tokenize source");
            let program = crate::parser::parse(&tokens).expect("parse source");
            let model = crate::semantic::analyze_with_options(
                &program,
                crate::semantic::SemanticOptions::modern(),
            )
            .expect("analyze source");
            let semir = crate::semantic::ir::lower_program(&program, &model);
            let nir = crate::nir::optimize_program(&crate::nir::lower_program(&semir))
                .expect("optimize NIR");
            let chained_local = nir.routines[0]
                .blocks
                .iter()
                .flat_map(|block| block.ops.windows(2))
                .find_map(|pair| {
                    let producer = match &pair[0] {
                        crate::nir::NirOp::Real(crate::nir::NirRealOp::Binary {
                            destination,
                            ..
                        })
                        | crate::nir::NirOp::Real(crate::nir::NirRealOp::IntegerToReal {
                            destination,
                            ..
                        }) => destination,
                        _ => return None,
                    };
                    let crate::nir::NirPlaceKind::Local { id, .. } = producer.kind else {
                        return None;
                    };
                    match &pair[1] {
                        crate::nir::NirOp::Real(crate::nir::NirRealOp::Binary {
                            operation,
                            right:
                                crate::nir::NirRealSource::Place(crate::nir::NirPlace {
                                    kind: crate::nir::NirPlaceKind::Local { id: consumer, .. },
                                    ..
                                }),
                            ..
                        }) if *operation == consumer_operation && id == *consumer => Some(id),
                        _ => None,
                    }
                })
                .expect("adjacent right-hand FPP result");

            let mir = lower_program(&nir).expect("lower MIR6502");
            let main = mir
                .routines
                .iter()
                .find(|routine| routine.name == "Main")
                .expect("Main routine");
            assert!(main.frame.locals.iter().all(|slot| {
                !matches!(slot.base, MirStorageBase::Local(id) if id == chained_local)
            }));
            let has_workspace_copy = main.blocks.iter().flat_map(|block| &block.ops).any(|op| {
                matches!(
                    op,
                    MirOp::PackedRealCopy {
                        source: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xD4))),
                        destination: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xE0))),
                        ..
                    }
                )
            });
            assert_eq!(has_workspace_copy, expect_workspace_copy, "{source}");
        }
    }

    #[test]
    fn one_use_static_real_negation_is_forwarded_to_its_consumer() {
        let source = r#"
            REAL value
            BYTE flag

            PROC Main()
              IF value < -1.25 THEN
                flag=1
              FI
            RETURN
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let negated_local = nir.routines[0]
            .blocks
            .iter()
            .flat_map(|block| &block.ops)
            .find_map(|op| match op {
                crate::nir::NirOp::Real(crate::nir::NirRealOp::Unary {
                    operation: crate::nir::NirUnaryOp::Neg,
                    destination:
                        crate::nir::NirPlace {
                            kind: crate::nir::NirPlaceKind::Local { id, .. },
                            ..
                        },
                    operand: crate::nir::NirRealSource::Static { .. },
                }) => Some(*id),
                _ => None,
            })
            .expect("negated static REAL temporary");
        let copied_local = nir.routines[0]
            .blocks
            .iter()
            .flat_map(|block| block.ops.windows(3))
            .find_map(|ops| match ops {
                [
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Copy {
                        destination:
                            crate::nir::NirPlace {
                                kind: crate::nir::NirPlaceKind::Local { id, .. },
                                ..
                            },
                        ..
                    }),
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Unary {
                        operation: crate::nir::NirUnaryOp::Neg,
                        ..
                    }),
                    crate::nir::NirOp::Real(crate::nir::NirRealOp::Compare { .. }),
                ] => Some(*id),
                _ => None,
            })
            .expect("REAL copy separated from its consumer by static negation");

        let mir = lower_program(&nir).expect("lower MIR6502");
        let main = mir
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        assert!(main.frame.locals.iter().all(|slot| {
            !matches!(slot.base, MirStorageBase::Local(id) if id == negated_local)
        }));
        assert!(
            main.frame.locals.iter().all(|slot| {
                !matches!(slot.base, MirStorageBase::Local(id) if id == copied_local)
            })
        );
        assert!(
            main.blocks
                .iter()
                .flat_map(|block| &block.ops)
                .any(|op| matches!(
                    op,
                    MirOp::PackedRealCopy {
                        source: MirAddr::Direct(MirMem::Static { .. }),
                        destination: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xE0))),
                        negate: true,
                        ..
                    }
                ))
        );
    }

    #[test]
    fn source_nested_step_minus_one_loops_select_direct_dec_latches() {
        let source = "
            BYTE outer,inner=$E0,sample=$D20A,result
            PROC Main()
              FOR outer=2 TO 0 STEP -1 DO
                FOR inner=2 TO 0 STEP -1 DO
                  result=sample
                OD
              OD
            RETURN
            ";
        let materialized = materialize_mir6502_source(source);
        let main = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        let dec_mems = main
            .blocks
            .iter()
            .flat_map(|block| &block.ops)
            .filter_map(|op| match op {
                MirOp::UpdateMem {
                    op: MirUpdateOp::Dec,
                    mem,
                    width: MirWidth::Byte,
                } => Some(mem),
                _ => None,
            })
            .collect::<Vec<_>>();
        let outer = materialized
            .globals
            .iter()
            .find(|global| global.name == "outer")
            .expect("outer global");
        let inner = materialized
            .globals
            .iter()
            .find(|global| global.name == "inner")
            .expect("inner global");

        assert_eq!(dec_mems.len(), 2, "{}", format_program(&materialized));
        assert_eq!(inner.backing, MirGlobalBacking::Absolute(0x00e0));
        for expected in [outer.id, inner.id] {
            assert!(
                dec_mems.iter().any(|mem| {
                    matches!(mem, MirMem::Global { id, offset: 0 } if *id == expected)
                })
            );
        }

        let output = generate_mir6502_source(source);
        let outer_address = output
            .map
            .storage_symbols
            .iter()
            .find(|symbol| symbol.name == "outer")
            .expect("outer storage symbol")
            .address;
        assert!(bytes_contain(
            &output.bytes,
            &[crate::codegen::opcode::DEC_ZP, 0xe0]
        ));
        assert!(bytes_contain(
            &output.bytes,
            &[
                crate::codegen::opcode::DEC_ABS,
                outer_address as u8,
                (outer_address >> 8) as u8,
            ]
        ));
    }

    #[test]
    fn source_nested_byte_underflow_while_loops_select_dec_bpl_latches() {
        let source = "
            CONST BYTE UNDERFLOW=$FF
            BYTE outer,inner,total,observed
            PROC Main()
              outer=1
              WHILE outer#UNDERFLOW DO
                inner=9
                WHILE inner#UNDERFLOW DO
                  total==+1
                  inner==-1
                OD
                outer==-1
              OD
              total=0
              observed=outer+inner
            RETURN
            ";
        let materialized = materialize_mir6502_source(source);
        let main = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        let n_clear_latches = main
            .blocks
            .iter()
            .filter(|block| {
                matches!(
                    block.ops.last(),
                    Some(MirOp::UpdateMem {
                        op: MirUpdateOp::Dec,
                        width: MirWidth::Byte,
                        ..
                    })
                ) && matches!(
                    block.terminator,
                    MirTerminator::Branch {
                        cond: MirCond::FlagTest(MirFlagTest::NClear),
                        ..
                    }
                )
            })
            .count();

        assert_eq!(n_clear_latches, 2, "{}", format_program(&materialized));
        assert_eq!(
            main.blocks
                .iter()
                .flat_map(|block| &block.ops)
                .filter(|op| matches!(op, MirOp::Compare { .. }))
                .count(),
            0,
            "underflow loop guards should be eliminated:\n{}",
            format_program(&materialized)
        );

        let output = generate_mir6502_source(source);
        assert!(
            output
                .bytes
                .iter()
                .filter(|byte| **byte == crate::codegen::opcode::BPL_REL)
                .count()
                >= 2
        );
    }

    #[test]
    fn source_range_proven_countdown_uses_bpl_and_restores_final_zero() {
        let materialized = materialize_mir6502_source(
            "
            BYTE counter,total
            PROC Main()
              FOR counter=3 TO 0 STEP -1 DO
                total==+1
              OD
            RETURN
            ",
        );
        let main = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        let counter = materialized
            .globals
            .iter()
            .find(|global| global.name == "counter")
            .expect("counter global");
        let is_counter =
            |mem: &MirMem| matches!(mem, MirMem::Global { id, offset: 0 } if *id == counter.id);

        assert!(
            main.blocks.iter().any(|block| {
                matches!(
                    block.ops.as_slice(),
                    [MirOp::UpdateMem {
                        op: MirUpdateOp::Dec,
                        mem,
                        width: MirWidth::Byte,
                    }] if is_counter(mem)
                ) && matches!(
                    block.terminator,
                    MirTerminator::Branch {
                        cond: MirCond::FlagTest(MirFlagTest::NClear),
                        ..
                    }
                )
            }),
            "{}",
            format_program(&materialized)
        );
        assert!(
            main.blocks.iter().any(|block| {
                matches!(
                    block.ops.as_slice(),
                    [
                        MirOp::LoadImm {
                            dst: MirDef::Reg(MirReg::A),
                            value: 0,
                            width: MirWidth::Byte,
                        },
                        MirOp::Store {
                            dst: MirAddr::Direct(mem),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        }
                    ] if is_counter(mem)
                ) || matches!(
                    block.ops.as_slice(),
                    [MirOp::UpdateMem {
                        op: MirUpdateOp::Inc,
                        mem,
                        width: MirWidth::Byte,
                    }] if block.label == "countdown.restore" && is_counter(mem)
                )
            }),
            "{}",
            format_program(&materialized)
        );
    }

    #[test]
    fn source_step_minus_one_constant_bound_uses_dec_but_hardware_counter_does_not() {
        let materialized = materialize_mir6502_source(
            "
            BYTE counter,hardware=$D000,total
            PROC Main()
              FOR counter=9 TO 3 STEP -1 DO
                total==+counter
              OD
              FOR hardware=2 TO 0 STEP -1 DO
                total==+hardware
              OD
            RETURN
            ",
        );
        let main = materialized
            .routines
            .iter()
            .find(|routine| routine.name == "Main")
            .expect("Main routine");
        let counter = materialized
            .globals
            .iter()
            .find(|global| global.name == "counter")
            .expect("counter global");
        let hardware = materialized
            .globals
            .iter()
            .find(|global| global.name == "hardware")
            .expect("hardware global");
        let dec_mems = main
            .blocks
            .iter()
            .flat_map(|block| &block.ops)
            .filter_map(|op| match op {
                MirOp::UpdateMem {
                    op: MirUpdateOp::Dec,
                    mem: MirMem::Global { id, offset: 0 },
                    width: MirWidth::Byte,
                } => Some(*id),
                _ => None,
            })
            .collect::<Vec<_>>();

        assert!(
            dec_mems.contains(&counter.id),
            "{}",
            format_program(&materialized)
        );
        assert!(
            !dec_mems.contains(&hardware.id),
            "{}",
            format_program(&materialized)
        );
    }

    fn generate_mir6502_source(source: &str) -> crate::codegen::CodegenOutput {
        generate_mir6502_source_with_origin(source, crate::codegen::CODE_ORIGIN)
    }

    fn generate_mir6502_source_with_origin(
        source: &str,
        origin: u16,
    ) -> crate::codegen::CodegenOutput {
        generate_mir6502_source_with_config(source, origin, &Mir6502Config::default())
    }

    fn generate_mir6502_source_with_config(
        source: &str,
        origin: u16,
        config: &Mir6502Config,
    ) -> crate::codegen::CodegenOutput {
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze(&program).expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        generate_output_with_config(&nir, origin, config).expect("generate mir6502 output")
    }

    fn materialize_mir6502_source(source: &str) -> MirProgram {
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze(&program).expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        let mir = lower_program(&nir).expect("lower MIR6502");
        materialize_program(mir, &Mir6502Config::default()).expect("materialize MIR6502")
    }

    fn generate_unoptimized_nir_mir6502_source_with_origin(
        source: &str,
        origin: u16,
    ) -> crate::codegen::CodegenOutput {
        let tokens = crate::lexer::tokenize(source).expect("tokenize source");
        let program = crate::parser::parse(&tokens).expect("parse source");
        let model = crate::semantic::analyze(&program).expect("analyze source");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir = crate::nir::lower_program(&semir);
        crate::nir::verify_program(&nir).expect("verify lowered NIR");
        generate_output_with_config(&nir, origin, &Mir6502Config::default())
            .expect("generate mir6502 output")
    }

    fn generate_mir6502_sample(path: &str, origin: u16) -> crate::codegen::CodegenOutput {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
        let program = crate::includes::load_program_with_includes(&path).expect("load sample");
        let model = crate::semantic::analyze_with_options(
            &program,
            crate::semantic::SemanticOptions::modern(),
        )
        .expect("analyze modern sample");
        let semir = crate::semantic::ir::lower_program(&program, &model);
        let nir =
            crate::nir::optimize_program(&crate::nir::lower_program(&semir)).expect("optimize NIR");
        generate_output(&nir, origin).expect("generate mir6502 output")
    }

    fn bytes_contain(bytes: &[u8], needle: &[u8]) -> bool {
        bytes.windows(needle.len()).any(|window| window == needle)
    }

    fn bytes_contain_jsr_to_routine(output: &crate::codegen::CodegenOutput, name: &str) -> bool {
        let Some(address) = output
            .routine_addresses
            .iter()
            .find_map(|routine| (routine.name == name).then_some(routine.address))
        else {
            return false;
        };
        bytes_contain(
            &output.bytes,
            &[0x20, (address & 0x00FF) as u8, (address >> 8) as u8],
        )
    }
}
