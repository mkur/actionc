//! The selected core input travels with its materialized result. Speculative
//! branches own their artifacts; diagnostics never select a checkpoint.
use super::{Mir6502Config, ir::*};
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CoreInput {
    pub pool: Option<Arc<super::parameter_homes::Pool>>,
    pub program: MirProgram,
    pub config: Mir6502Config,
    pub helpers: Vec<MirRuntimeHelper>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Checkpoint {
    pub input: CoreInput,
    /// Exact output after helper resolution. Untracked outer mutations make
    /// this checkpoint unusable instead of silently resuming stale input.
    output: MirProgram,
}

impl Checkpoint {
    pub(super) fn resolved(&self) -> &MirProgram { &self.output }
}

#[derive(Clone, Debug)]
pub(super) struct PreparedProgram {
    pub guarded: bool,
    pub choice: Option<std::rc::Rc<super::selection::Choice>>,
    pub prefix: super::materialize::prefix::Seed,
    program: MirProgram,
    revision: Option<std::rc::Rc<super::selection::revisions::Revision>>,
    checkpoint: Option<Arc<Checkpoint>>,
}

// Comparisons concern the actual product and continuation. Reusable
// lowering work is independent of the executable and conveys no proof.
impl PartialEq for PreparedProgram {
    fn eq(&self, other: &Self) -> bool {
        self.program == other.program && self.checkpoint == other.checkpoint
    }
}
impl Eq for PreparedProgram {}

impl PreparedProgram {
    pub fn new(program: MirProgram, input: Option<CoreInput>) -> Self {
        let checkpoint = input.map(|input| {
            Arc::new(Checkpoint {
                input,
                output: program.clone(),
            })
        });
        Self {
            program,
            revision: None,
            checkpoint,
            prefix: None,
            choice: None,
            guarded: false,
        }
    }
    pub fn into_program(self) -> MirProgram {
        self.program
    }

    pub fn identify(&mut self, trace: &super::trace::Trace, origin: u16) {
        self.revision = trace.transaction.as_ref()
            .filter(|tx| trace.policy.procedures() && tx.revisions.mode != super::selection::revisions::Mode::Fresh)
            .map(|tx| tx.revisions.issue(origin));
    }

    pub fn revision(&self, trace: &super::trace::Trace, origin: u16)
        -> Option<&super::selection::revisions::Revision>
    {
        let tx = trace.transaction.as_ref()?;
        self.revision.as_deref().filter(|r| trace.policy.procedures()
            && tx.revisions.owns(r, origin))
    }

    pub fn checkpoint(&self) -> Option<Arc<Checkpoint>> {
        self.checkpoint
            .as_ref()
            .filter(|c| c.output == self.program)
            .cloned()
    }
    /// An accepted pre-home rewrite with an untracked placement/callee proof
    /// cannot approve a later parameter placement change. Keep its executable.
    pub fn guard_checkpoint(mut self, untracked_proof: bool) -> Self {
        if untracked_proof {
            self.guarded = true;
            self.checkpoint = None;
        }
        self
    }
}
impl Deref for PreparedProgram {
    type Target = MirProgram;
    fn deref(&self) -> &MirProgram {
        &self.program
    }
}
impl DerefMut for PreparedProgram {
    fn deref_mut(&mut self) -> &mut MirProgram {
        self.revision = None;
        &mut self.program
    }
}
impl std::borrow::Borrow<MirProgram> for PreparedProgram {
    fn borrow(&self) -> &MirProgram {
        &self.program
    }
}

pub(super) struct SelectedCore {
    pub prefix: super::materialize::prefix::Seed,
    pub counters: super::analysis::counted_loops::rotated::CounterHomes,
    pub checkpoint: Arc<Checkpoint>,
    pub staging_routines: std::collections::BTreeSet<RoutineId>,
}

pub(super) struct Resume {
    pub core: SelectedCore,
    pub range_source: Option<MirProgram>,
}

/// The accepted input and executable advance together. A later placement trial
/// must start here, including prior reservations and removed absent-home stores.
pub(super) struct SelectedPlacement {
    pub input: Arc<MirProgram>,
    pub executable: Executable,
}

/// Offsets belong to the finalized payload, including any leading storage.
/// Kept with the winning image, never with a resumable input checkpoint.
pub(super) struct LinkedLayout {
    pub outline_sites: super::outline::Sites,
    pub sharing: Option<super::outline::Operations>,
    pub calls: super::outline::CallLayout,
    pub occupied_end: Option<u32>,
    pub storage: super::emit::MirStorageLayoutProof,
    pub blocks: Vec<(RoutineId, MirBlockId, std::ops::Range<usize>)>,
    pub terminators: Vec<Option<usize>>,
}

impl LinkedLayout {
    pub fn take(summary: &mut super::emit::MirEmissionSummary) -> Option<Arc<Self>> {
        (summary.block_ranges.len() == summary.terminators.len()).then_some(())?;
        Some(Arc::new(Self {
            outline_sites: std::mem::take(&mut summary.outline_sites),
            sharing: summary.sharing.take(),
            calls: std::mem::take(&mut summary.calls),
            occupied_end: summary.occupied_end,
            storage: summary.storage_layout.take()?,
            blocks: std::mem::take(&mut summary.block_ranges),
            terminators: std::mem::take(&mut summary.terminators),
        }))
    }
}

#[derive(Clone)]
pub(super) struct Executable {
    #[cfg(test)]
    pub placement_id: Option<usize>,
    pub outline_proof: Option<Arc<super::outline::Proof>>,
    pub layout: Option<Arc<LinkedLayout>>,
    pub program: MirProgram,
    pub memory: super::analysis::record_bases::MirPhysicalMemory,
    /// Metadata is available after validation. The immutable selected
    /// forms remain with this owner until a byte consumer requests them.
    pub pending: Option<std::sync::Arc<crate::codegen::tracked_emitter::TrackedEmitter>>,
    pub output: crate::codegen::CodegenOutput,
    /// Routine inventory and diagnostic costs, not a per-routine growth veto.
    pub costs: std::collections::BTreeMap<RoutineId, usize>,
    /// Diagnostic identity only; never consulted for acceptance or rollback.
    pub trace_snapshot: Option<u64>,
}

impl Executable {
    pub fn image_len(&self) -> usize {
        match &self.pending {
            Some(forms) => self.program.load_file_len(forms.position()),
            None => self.output.load_file_len(),
        }
    }

    pub fn encode(mut self, trace: &super::trace::Trace, reason: &'static str)
        -> Result<Self, Vec<super::MirDiagnostic>>
    {
        if let Some(forms) = self.pending.take() {
            let request = trace.child("emission-request", reason);
            let result = super::emit::encode_checked(
                std::sync::Arc::unwrap_or_clone(forms), &self.program, &request,
            )?;
            if self.output.relocations != result.relocations {
                return Err(vec![super::MirDiagnostic {
                    routine: None, block: None,
                    message: "internal MIR6502 plan disagreement: relocation table".into(),
                }]);
            }
            self.output.bytes = result.bytes;
        }
        Ok(self)
    }

    pub fn improves(&self, baseline: &Self) -> bool {
        self.image_len() < baseline.image_len()
            && self.costs.keys().eq(baseline.costs.keys())
    }
}

mod leaf;
pub(super) use leaf::{place_leaf,place_procedures,bind_initial};

pub(super) fn resume_output(
    nir: &crate::nir::NirProgram,
    resume: &Resume,
    proposal: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &super::trace::Trace,
    spill_fallback: Option<&Executable>,
) -> Result<Executable, Vec<super::MirDiagnostic>> {
    #[cfg(test)]
    trace.inject_failure("reserved")?;
    trace.work("parameter_home_trials");
    let original = &resume.core.checkpoint.input;
    let input = CoreInput {
        pool: None,
        program: proposal,
        config: original.config.clone(),
        helpers: original.helpers.clone(),
    };
    resume_image(nir, resume, input, config, origin, runtime, &trace.for_core("core_entry_placement"), spill_fallback, false)
}

impl SelectedCore {
    /// Preserve the settings chosen by the earlier cost searches. Only the
    /// product policy changes, even when the caller supplied a broader config.
    pub fn product_input(&self, program: &MirProgram, config: &Mir6502Config) -> CoreInput {
        let original = &self.checkpoint.input;
        let mut settings = original.config.clone();
        settings.enable_widened_byte_products = config.enable_widened_byte_products;
        settings.select_widening_byte_multiply |= config.enable_widened_byte_products;
        settings.byte_product_shift = config.byte_product_shift;
        settings.peephole_report = config.peephole_report;
        CoreInput {
            pool: None,
            program: program.clone(),
            config: settings,
            helpers: original.helpers.clone(),
        }
    }
}

pub(super) fn resume_resolved(
    seed: super::materialize::prefix::Seed,
    input: CoreInput,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &super::trace::Trace,
    report: bool,
) -> Result<MirProgram, Vec<super::MirDiagnostic>> {
    let mut trial = super::materialize::prefix::Trial::new(runtime, seed, false);
    let mut program = super::materialize::resume_core(&mut trial, input, origin, report, trace)?;
    super::verify::verify_before_helper_resolution(&program, MirPhase::PostMaterialization, origin)?;
    super::runtime::resolve_helpers(&mut program, runtime)?;
    super::verify::verify_program_at_origin(&program, MirPhase::PostMaterialization, origin)?;
    Ok(program)
}

pub(super) fn resume_products(
    nir: &crate::nir::NirProgram,
    resume: &Resume,
    retained: &MirProgram,
    selected: &MirProgram,
    control: &Executable,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &super::trace::Trace,
) -> Result<Executable, Vec<super::MirDiagnostic>> {
    // The accepted input already contains the chosen object homes. Spill
    // homes are added after core lowering and cannot be copied by ID.
    let spills = control.program.routines.iter().any(|r| !r.frame.spill_zp_slots.is_empty());
    let input = resume.core.product_input(selected, config);
    let mut candidate = resume_image(nir, resume, input, config, origin, runtime, &trace.for_core("core_entry_product"),
        spills.then_some(control), true)?;
    trace.work("product_relocation_replays");
    super::parameter_homes::verify_relocation(control, &candidate, retained, selected)?;
    if candidate.outline_proof.is_some() {
        super::outline::Proof::placement(&mut candidate, Arc::new(selected.clone()), retained != selected);
    }
    Ok(candidate)
}

fn resume_image(
    nir: &crate::nir::NirProgram,
    resume: &Resume,
    input: CoreInput,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &super::trace::Trace,
    spill_fallback: Option<&Executable>,
    report: bool,
) -> Result<Executable, Vec<super::MirDiagnostic>> {
    let spill_source = spill_fallback.map(|_| input.program.clone());
    let mut program = resume_resolved(resume.core.prefix.clone(), input, origin, runtime, trace, report)?;
    #[cfg(test)]
    trace.inject_failure("allocated")?;
    // Discover against this materialization: spill IDs are not stable across
    // core replay or coloring. Retain its unmodified layout for observation checks.
    // A spill witness needs the original addresses after coloring. The
    // transaction cannot insert a third layout between two placements.
    let spill_fallback = spill_fallback.filter(|known| {
        if trace.transaction.is_none() || known.program == program { return true; }
        trace.skipped("cross-call-spills", "unproved-recolored-reference");
        false
    });
    let spill_baseline = spill_fallback.map(|_| program.clone());
    let spill_homes = if spill_fallback.is_some() {
        super::parameter_homes::spills::place_at(&mut program, config.enable_multiple_leaf_call_homes, origin, trace)
    } else { Vec::new() };
    super::verify::verify_program_at_origin(&program, MirPhase::PostMaterialization, origin)?;
    if trace.policy.regional() && trace.transaction.is_some() {
        super::emit::plan::freeze(&program, origin, trace)?;
    }
    let candidate = finish_resume(nir, resume, program, config, origin, runtime, trace)?;
    if let Some(before) = spill_baseline.filter(|_| !spill_homes.is_empty()) {
        // Re-emitting the unmodified core provides authoritative addresses for
        // the original spill identities, before downstream cleanup can retire them.
        let measured;
        let old = if trace.transaction.is_some() {
            spill_fallback.unwrap()
        } else {
            measured = trace.work_scope("spill-reference", || {
                super::finalize_output(nir, before, origin, runtime, trace)
            })?;
            &measured
        };
        trace.work("spill_proof_replays");
        super::parameter_homes::spills::verify_at(&spill_homes, old, &candidate,
            spill_source.as_ref().unwrap(), spill_fallback.unwrap(), origin)?;
    }
    Ok(candidate)
}

pub(super) fn finish_resume(
    nir: &crate::nir::NirProgram, resume: &Resume, program: MirProgram, config: &Mir6502Config,
    origin: u16, runtime: crate::runtime::Runtime, trace: &super::trace::Trace,
) -> Result<Executable, Vec<super::MirDiagnostic>> {
    finish_bound_resume(nir, resume, super::LateProgram::new(program, origin), config, runtime, trace)
}

fn finish_bound_resume(
    nir: &crate::nir::NirProgram, resume: &Resume, program: super::LateProgram, config: &Mir6502Config,
    runtime: crate::runtime::Runtime, trace: &super::trace::Trace,
) -> Result<Executable, Vec<super::MirDiagnostic>> {
    let mut preservation = super::late_cleanup::preservation::Preservation::new(
        config.enable_peepholes && (config.enable_late_private_store_cleanup || config.enable_sargs_specialization || super::branch_sharing::enabled(config)),
    );
    preservation.counters = resume.core.counters.clone().for_runtime(runtime);
    finish_late(nir, resume, program, config, runtime, trace, preservation)
}

pub(super) fn finish_late(
    nir: &crate::nir::NirProgram, resume: &Resume, program: super::LateProgram, config: &Mir6502Config,
    runtime: crate::runtime::Runtime, trace: &super::trace::Trace,
    mut preservation: super::late_cleanup::preservation::Preservation,
) -> Result<Executable, Vec<super::MirDiagnostic>> {
    let program = super::begin_materialization(
        program,
        config,
        runtime,
        trace,
        &mut preservation,
        &resume.core.staging_routines,
    )?;
    let program = preservation.with_pointer_trial(program, trace, |input, history| {
        let selected = super::finish_late_selectors(input, config, runtime, trace, history)?;
        super::finish_emission_preparation(
            nir, selected, &resume.range_source, config, runtime, trace, history,
        )
    })?;
    let proof = super::outline::Proof::retain(config, program.program(), preservation, &resume.range_source);
    let mut candidate = super::finalize_owned_image(
        nir, program, runtime, trace, if proof.as_ref().is_some_and(|p| p.collect_operations) { super::FinalImage::SharingInput } else { super::FinalImage::Prepared },
    )?;
    candidate.outline_proof = proof;
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn empty() -> MirProgram {
        MirProgram {
            statics: vec![],
            globals: vec![],
            routines: vec![],
            machine_blocks: vec![],
            runtime_helpers: vec![],
        }
    }
    #[test]
    fn selected_result_owns_its_checkpoint_and_mutation_invalidates_it() {
        let p = empty();
        let input = CoreInput {
            pool: None,
            program: p.clone(),
            config: Mir6502Config::default(),
            helpers: vec![],
        };
        let selected = PreparedProgram::new(p.clone(), Some(input));
        let mut rejected = selected.clone();
        rejected.globals.push(MirGlobal {
            id: crate::nir::SymbolId(0),
            name: "trial".into(),
            kind: "byte".into(),
            width: Some(MirWidth::Byte),
            storage_size: 1,
            backing: MirGlobalBacking::Absolute(0x600),
            init: None,
        });
        assert!(rejected.checkpoint().is_none());
        assert!(selected.checkpoint().is_some());
        assert!(
            selected
                .clone()
                .guard_checkpoint(true)
                .checkpoint()
                .is_none()
        );
        assert!(
            selected
                .clone()
                .guard_checkpoint(false)
                .checkpoint()
                .is_some()
        );
        assert_eq!(selected.checkpoint().unwrap().input.program, p);
    }

    pub(super) fn nir(text: &str) -> crate::nir::NirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model),
        ))
        .unwrap()
    }

    #[test]
    fn whole_image_cost_allows_local_growth_but_requires_saving_and_compatible_routines() {
        let n = nir("BYTE FUNC Value() RETURN(7)");
        let config = Mir6502Config::default();
        let trace = super::super::trace::Trace::disabled();
        let runtime = crate::runtime::Runtime::ActionCart;
        let (program, _) =
            super::super::prepare_program_for_emission(&n, 0x3000, &config, runtime, &trace)
                .unwrap();
        let baseline =
            super::super::finalize_output(&n, program, 0x3000, runtime, &trace).unwrap();
        assert!(!baseline.costs.is_empty());

        // Isolate the cost boundary; transaction tests cover validity and replay.
        let mut candidate = baseline.clone();
        candidate.output.bytes.pop().unwrap();
        *candidate.costs.values_mut().next().unwrap() += 1;
        assert!(candidate.improves(&baseline));

        candidate.costs.clear();
        assert!(!candidate.improves(&baseline), "routine inventory must match");

        candidate = baseline.clone();
        *candidate.costs.values_mut().next().unwrap() -= 1;
        assert!(!candidate.improves(&baseline), "equal image despite local saving");
        candidate.output.bytes.push(0);
        assert!(!candidate.improves(&baseline), "larger image despite local saving");
    }

    #[test]
    fn finalization_preserves_raw_and_prepared_verification_boundaries() {
        use crate::mir6502::{FinalImage, LateProgram, finalize_image, phase_diagnostics};
        let n = nir("BYTE FUNC Value() RETURN(7)");
        let runtime = crate::runtime::Runtime::ActionCart;
        let origin = 0x3000;
        let checked = LateProgram::new(empty(), origin);
        checked.view().verify().unwrap();
        let mut edited = checked.into_program();
        edited.runtime_helpers.push(MirRuntimeHelperDecl {
            binding: None,
            additional_results: vec![],
            helper: MirRuntimeHelper::Mul,
            target: MirRuntimeHelperTarget::Deferred,
            abi: super::super::materialize::helper_abi_for(MirRuntimeHelper::Mul),
            effects: super::super::materialize::helper_effects(&MirRuntimeHelper::Mul),
        });
        let errors = super::super::verify_program_at_origin(&edited, MirPhase::PreEmission, origin)
            .unwrap_err();
        for (image, expected, has_snapshot) in [
            (FinalImage::Prepared, phase_diagnostics("pre-emission", errors.clone()), false),
            (FinalImage::Raw, errors, true),
        ] {
            let session = super::super::trace::Mir6502Trace::new(Default::default());
            let actual = finalize_image(&n, edited.clone(), origin, runtime, &session.context(), image)
                .err().expect("unbound helper must fail verification");
            assert_eq!(actual, expected);
            assert_eq!(
                session.events().iter().any(|e| {
                    e.kind == "snapshot" && e.data["stage"] == "pre-emission"
                }),
                has_snapshot,
            );
        }
    }

    #[test]
    fn checkpoint_resume_reproduces_final_output_without_an_upstream_search() {
        let n = nir("CARD FUNC Echo(CARD x) x==+1 RETURN(x)");
        for runtime in [
            crate::runtime::Runtime::ActionCart,
            crate::runtime::Runtime::Standalone,
        ] {
            let config = Mir6502Config {
                enable_parameter_home_selection: true,
                enable_placement_consolidation: runtime == crate::runtime::Runtime::ActionCart,
                enable_delayed_callee_analysis: runtime == crate::runtime::Runtime::Standalone,
                ..Mir6502Config::optimized()
            };
            let session = super::super::trace::Mir6502Trace::new(Default::default());
            let trace = session.context();
            let (program, resume) =
                super::super::prepare_program_for_emission(&n, 0x3000, &config, runtime, &trace)
                    .unwrap();
            let baseline =
                super::super::finalize_output(&n, program, 0x3000, runtime, &trace).unwrap();
            let resume = resume.expect("unmodified selected checkpoint");
            let retained = &resume.core.checkpoint.input.config;
            assert_eq!(retained.enable_placement_consolidation, config.enable_placement_consolidation);
            assert_eq!(retained.enable_delayed_callee_analysis, config.enable_delayed_callee_analysis);
            let proposal = resume.core.checkpoint.input.program.clone();
            let before = session.manifest()["work"]["materializations"]
                .as_u64()
                .unwrap();
            let event_start = session.events().len();
            let result =
                resume_output(&n, &resume, proposal, &config, 0x3000, runtime, &trace, None).unwrap();
            assert_eq!(baseline.output, result.output);
            assert_eq!(baseline.costs, result.costs);
            assert!(!result.improves(&baseline));
            assert_eq!(
                session.manifest()["work"]["materializations"]
                    .as_u64()
                    .unwrap(),
                before + 1
            );
            assert!(
                !session.events()[event_start..]
                    .iter()
                    .any(|e| e.kind == "attempt-start"
                        && matches!(
                            e.data["stage"].as_str(),
                            Some(
                                "inlining"
                                    | "copy_values"
                                    | "scalar_captures"
                                    | "address_values"
                                    | "captured_comparisons"
                            )
                        ))
            );
        }
    }

    #[test]
    fn no_candidate_keeps_output_and_materialization_count_identical() {
        let n = nir("BYTE FUNC Echo(BYTE x) RETURN(x)");
        let mut off = super::super::trace::Mir6502Trace::new(Default::default());
        let config = Mir6502Config {
            enable_parameter_home_selection: false,
            ..Mir6502Config::optimized()
        };
        let expected = super::super::generate_output_with_trace(
            &n,
            0x3000,
            &config,
            crate::runtime::Runtime::ActionCart,
            &mut off,
        )
        .unwrap();
        let mut on = super::super::trace::Mir6502Trace::new(Default::default());
        let config = Mir6502Config {
            enable_parameter_home_selection: true,
            ..config
        };
        let actual = super::super::generate_output_with_trace(
            &n,
            0x3000,
            &config,
            crate::runtime::Runtime::ActionCart,
            &mut on,
        )
        .unwrap();
        assert_eq!(actual, expected);
        assert_eq!(
            off.manifest()["work"]["materializations"],
            on.manifest()["work"]["materializations"]
        );
        assert!(
            !on.events()
                .iter()
                .any(|e| e.kind == "parameter-home-result")
        );
    }
}

#[cfg(test)]
mod planned {
    use crate::mir6502::{self as mir, Mir6502Config, trace::Trace};
    use crate::runtime::Runtime;

    #[test]
    fn standalone_budget_bounds_actual_entries_across_nested_requests() {
        for sites in [0, 1, 3, 32] {
            let code = if sites == 0 { "PROC Main() RETURN".into() } else {
                format!("BYTE input,output BYTE FUNC Map(BYTE v) IF (v AND $80)#0 THEN RETURN((v LSH 1) XOR $1B) FI RETURN(v LSH 1) PROC Main() {} RETURN",
                        "output=Map(input) ".repeat(sites))
            };
            let nir = super::tests::nir(&code);
            let config = Mir6502Config::optimized();
            let counts = std::rc::Rc::default();
            let mut context = Trace::with_counts(std::rc::Rc::clone(&counts));
            context.planned = true;
            context.transaction = Some(Default::default());
            let output = mir::generate_request(&nir, 0x3000, &config, Runtime::Standalone, &context).unwrap();
            assert!(!output.bytes.is_empty());
            let counts = counts.borrow();
            let n = |key| counts.get(key).copied().unwrap_or(0);
            let allowed = 1 + n("budget_admissions");
            assert!(allowed <= 2);
            for name in ["materializations", "plan_layout_solves", "byte_encodings"] {
                assert!((1..=allowed).contains(&n(name)), "{name} at {sites} sites");
            }
            assert_eq!(n("plan_form_passes"), n("plan_layout_solves"));
            assert_eq!(n("inner_emission_probes") + n("layout_solves"), 0);
            if sites == 0 { assert_eq!(allowed, 1); }
            if sites == 1 { assert_eq!(n("materializations"), 2); }
        }
    }

    #[test]
    fn standalone_final_image_carries_only_the_winning_verification() {
        use mir::pre_emission::VERIFICATIONS;
        use mir::{FinalImage, LateProgram, MirPhase};
        let nir = super::tests::nir("PROC Main() RETURN");
        let runtime = Runtime::Standalone;
        let trace = Trace::disabled();
        let (program, _) = mir::prepare_program_for_emission(
            &nir,
            0x3000,
            &Mir6502Config::optimized(),
            runtime,
            &trace,
        )
        .unwrap();
        let owner = LateProgram::new(program, 0x3000);
        owner.view().verify().unwrap();
        let mut invalid = owner.program().clone();
        let before = VERIFICATIONS.get();
        let image =
            mir::finalize_owned_image(&nir, owner, runtime, &trace, FinalImage::Prepared).unwrap();
        assert_eq!(VERIFICATIONS.get(), before);
        let fresh = mir::finalize_output(&nir, image.program.clone(), 0x3000, runtime, &trace).unwrap();
        assert_eq!(VERIFICATIONS.get(), before + 1);
        assert_eq!(image.output, fresh.output);
        assert_eq!(image.memory, fresh.memory);

        invalid.routines.push(invalid.routines[0].clone());
        let errors =
            mir::verify_program_at_origin(&invalid, MirPhase::PreEmission, 0x3000).unwrap_err();
        let raw = mir::finalize_output(&nir, invalid.clone(), 0x3000, runtime, &trace)
            .err()
            .unwrap();
        assert_eq!(raw, errors);
        let prepared =
            mir::finalize_image(&nir, invalid, 0x3000, runtime, &trace, FinalImage::Prepared)
                .err()
                .unwrap();
        assert_eq!(prepared, mir::phase_diagnostics("pre-emission", errors));
    }

    #[test]
    fn standalone_preparation_matches_checked_ordinary_artifact() {
        let source = include_str!("../../docs/benchmarks/6502-selection-and-layout/forward.act").replace("\r\n","\n");
        let ast=crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
        let model=crate::semantic::analyze_with_options(&ast,crate::semantic::SemanticOptions::modern()).unwrap();
        let nir=crate::nir::optimize_program(&crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast,&model))).unwrap();
        let runtime=Runtime::Standalone;
        let (program,_) = mir::prepare_program_for_emission(&nir,0x3000,&Mir6502Config::optimized(),runtime,&Trace::disabled()).unwrap();
        let baseline = mir::finalize_output(&nir,program.clone(),0x3000,runtime,&Trace::disabled()).unwrap();
        let counts=std::rc::Rc::default();
        let mut trace=Trace::with_counts(std::rc::Rc::clone(&counts));
        trace.planned=true;
        let selected=mir::finalize_image(&nir,program,0x3000,runtime,&trace,mir::FinalImage::Prepared).unwrap();
        assert_eq!(baseline.image_len(),selected.image_len());
        assert_eq!(baseline.costs,selected.costs);
        assert_eq!(baseline.memory,selected.memory);
        assert!(selected.output.bytes.is_empty());
        assert!(!counts.borrow().contains_key("byte_encodings"));
        let mut damaged=selected.clone();
        damaged.output.relocations.clear();
        assert!(damaged.encode(&Trace::disabled(),"final-artifact").is_err());
        let selected=selected.encode(&trace,"final-artifact").unwrap();
        let selected=selected.encode(&trace,"final-artifact").unwrap();
        assert_eq!(baseline.output,selected.output);
        assert_eq!(counts.borrow()["byte_encodings"],1);
        assert!(!counts.borrow().contains_key("materializations"));
    }
}
