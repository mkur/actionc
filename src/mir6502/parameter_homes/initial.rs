//! Choose private storage from the retained input and its resolved core.
//! No ordinary executable, address map or recorded choice is an input.
pub(in crate::mir6502) mod ordered;
mod capture;
pub(super) use capture::matches_pending;
#[cfg(test)]
pub(in crate::mir6502) mod study;
use super::*;
use crate::mir6502::{
    self as mir, Mir6502Config,
    preparation::{self, Checkpoint},
    selection::transaction::Edit,
    trace::Trace,
};

// The callee-first default is limited to the balanced preset. Only an
// explicit callee-first build also schedules the size preset.
// Runtime facts and diagnostic verbosity do not change the pass switches.
// With no named objects or calls there is no joint placement to replace.
// In particular, keep the ordinary budget available for loop rotation.
pub(in crate::mir6502) fn eligible(
    nir: &crate::nir::NirProgram,
    config: &Mir6502Config,
    allow_scheduled_size: bool,
) -> bool {
    let mut standard = Mir6502Config {
        initial_error_handler_exits: config.initial_error_handler_exits,
        default_error_vector: config.default_error_vector,
        integer_card_output: config.integer_card_output,
        peephole_report: config.peephole_report,
        ..Mir6502Config::optimized()
    };
    if allow_scheduled_size && config.optimization_goal == crate::compiler::OptimizationGoal::Size {
        standard.optimization_goal = config.optimization_goal;
    }
    *config == standard
        && nir.routines.iter().any(|r| {
            !r.params.is_empty()
                || !r.locals.is_empty()
                || r.blocks
                    .iter()
                    .flat_map(|b| &b.ops)
                    .any(|op| matches!(op, crate::nir::NirOp::Call { .. }))
        })
}

pub(in crate::mir6502) fn discover(
    cp: &Checkpoint,
    cfg: &Mir6502Config,
    origin: u16,
    trace: &Trace,
) -> Result<Option<MirProgram>, &'static str> {
    let input = &cp.input.program;
    let core = &cp.input.config;
    if !cfg.enable_peepholes
        || !cfg.enable_parameter_home_selection
        || !cfg.enable_cross_call_home_selection
        || !core.acyclic_call_homes_enabled()
        || !core.enable_zp_home_lifetimes
    {
        return Ok(None);
    }
    if !super::super::analysis::storage_ownership::local_aliases_bounded(input)
        || cfg.enable_fixed_local_parameter_sharing
        || abi_only::propose(input, origin).is_some()
    {
        return Err("unsupported joint inventory");
    }
    if trace.initial_zp {
        let pool = cp
            .input
            .pool
            .as_deref()
            .ok_or("missing retained reservations")?;
        let tx = trace.transaction.as_ref().ok_or("missing transaction")?;
        if !matches!(tx.plans.borrow().as_slice(), [p] if p.input() == (cp.resolved(), origin)) {
            return Err("stale placement input");
        }
        if pool.missing.is_some() {
            return Err("unresolved program observation");
        }
    }
    Ok(inventory::joint_candidate(
        input,
        cp.resolved(),
        None,
        cfg,
        core,
        &Default::default(),
        origin,
        trace,
        cp.input.pool.as_deref(),
    ))
}

pub(in crate::mir6502) struct Frozen {
    checkpoint: Arc<Checkpoint>,
    chosen: Option<Arc<MirProgram>>,
    spills: Vec<spills::Placement>,
}

impl Frozen {
    pub(in crate::mir6502) fn validate(
        &self,
        image: &Executable,
        origin: u16,
        trace: &Trace,
    ) -> Result<(), Vec<MirDiagnostic>> {
        #[cfg(test)]
        trace.inject_failure("late-conflict")?;
        // Moving the last inline object into ZP can remove the storage
        // relocation that exposed an overflowing origin. The final code
        // still has to fit, even when there are no storage addresses left.
        if trace.callee_first() && image.output.bytes.len() > 0x10000 - usize::from(origin) {
            return Err(vec![MirDiagnostic::routine(
                "<zero-page>",
                "scheduled image exceeds the 16-bit address space",
            )]);
        }
        let source = &self.checkpoint.input.program;
        let chosen = self.chosen.as_deref().unwrap_or(source);
        let homes = &self.spills;
        if trace.ordered() {
            let tx = trace.transaction.as_ref().unwrap();
            tx.structural.validate(&image.program)?;
            tx.assignment.get().unwrap().check(&image.program, trace)?;
            #[cfg(test)]
            if let Some(study) = &tx.homes {
                assert!(study.final_program.set(image.program.clone()).is_ok());
            }
        }
        inventory::check_installation(chosen, &image.program, trace)?;
        // An incomplete scan can only certify an empty assignment. Check the
        // final frames independently in case a late edit introduced a home.
        if trace.callee_first()
            && let Some(missing) = self.checkpoint.input.pool.as_ref().and_then(|p| p.missing.as_ref())
        {
            if self.chosen.is_some() || !homes.is_empty() || image.program.routines.iter().any(|r| {
                !r.frame.zero_page_allocations.is_empty() || !r.frame.resident_bytes().is_empty()
            }) {
                return Err(missing.clone().diagnostics());
            }
            return Ok(());
        }
        physical::verify_initial(source, &image.program, &image.memory, trace.callee_first())?;
        if !homes.is_empty() {
            let observations = physical::resolve_sources(&[
                (source, &image.memory),
                (&image.program, &image.memory),
            ])?;
            spills::verify_current(homes, &image.program, &image.memory, origin, &observations, None)?;
        }
        Ok(())
    }
}

// A body may change while all its callers' guarantees survive. Check the
// actual resident values and calls in the proposed program, without importing
// the earlier summaries. A failed optional edit leaves the previous body live.
pub(in crate::mir6502) fn preserves_bindings(
    before: &MirProgram,
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    origin: u16,
    trace: &Trace,
) -> bool {
    let Some(tx) = &trace.transaction else { return false };
    let Some(assignment) = tx.assignment.get() else { return false };
    let Some(spills) = assignment.promoted.get() else { return false };
    if tx.structural.validate(program).is_err() || assignment.check(program, &Trace::disabled()).is_err() {
        return false;
    }
    if !spills.is_empty() {
        let Ok(observations) = physical::resolve_sources(&[(before, memory), (program, memory)]) else {
            return false;
        };
        if spills::verify_current(spills, program, memory, origin, &observations, None).is_err() {
            return false;
        }
    }
    let Some(chosen) = &assignment.input else { return true };
    if inventory::check_installation(chosen, program, &Trace::disabled()).is_err() {
        return false;
    }
    let addresses = ObjectAddressControl::for_home_placement(program);
    let mut calls = None;
    for r in &program.routines {
        if r.frame.parameter_homes.is_none() && r.frame.local_homes.is_none() {
            continue;
        }
        let facts = calls.get_or_insert_with(||
            ResidenceCalls::at_origin(program, MirCalleeEntryStage::ActualEntry, origin));
        if !lifetimes::verify_with_address_control(r, Some(facts), Some(&addresses)).is_empty() {
            return false;
        }
    }
    true
}

type Selection = ((Executable, bool), Option<(Resume, Arc<MirProgram>)>);

pub(in crate::mir6502) fn choose(
    nir: &crate::nir::NirProgram,
    prefix: mir::EmissionCore,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
    frozen: &std::cell::OnceCell<Frozen>,
) -> Result<Selection, Vec<MirDiagnostic>> {
    let reject = |reason| vec![MirDiagnostic::routine("<zero-page>", reason)];
    if frozen.get().is_some() || !trace.may_try(Edit::Placement) {
        return Err(reject("placement unavailable"));
    }
    let core = prefix.core.ok_or_else(|| reject("no current checkpoint"))?;
    let checkpoint = Arc::clone(&core.checkpoint);
    let resume = Resume {
        core,
        range_source: prefix.range_source,
    };
    trace.count("zp_decisions", 1);
    #[cfg(test)]
    trace.inject_failure("unresolved-address")?;
    if trace.ordered() {
        let tx = trace.transaction.as_ref().unwrap();
        let assignment = tx.assignment.get().ok_or_else(|| reject("missing early assignment"))?;
        let chosen = assignment.input.clone();
        let placed = chosen.is_some();
        #[cfg(test)]
        trace.inject_failure("symbolic")?;
        let mut program = prefix.program;
        let spills = if trace.callee_first() {
            #[cfg(test)]
            if let Some(tx) = &trace.transaction && tx.fault.get() == Some("stale-helper")
                && let Some(decl) = program.runtime_helpers.iter_mut().find(|d| d.helper == MirRuntimeHelper::Mul)
            {
                tx.fault.set(None);
                decl.binding = None;
            }
            assignment.check_captures(&program, true)?;
            for (id, plan) in &assignment.arithmetic {
                let r = program.routines.iter().find(|r| r.id == *id)
                    .ok_or_else(|| reject("missing planned arithmetic routine"))?;
                if !plan.matches(&program, r, true) {
                    return Err(vec![MirDiagnostic::routine(&r.name, "resolved arithmetic differs from storage plan")]);
                }
            }
            let pool = checkpoint.input.pool.as_deref().ok_or_else(|| reject("missing spill pool"))?;
            let homes = spills::scheduled(&program, config.enable_multiple_leaf_call_homes, origin, pool);
            trace.count("zp_cross_call_spills", homes.len());
            if !homes.is_empty() {
                spills::install(&mut program, &homes, trace);
                mir::verify::verify_program_at_origin(&program, MirPhase::PostMaterialization, origin)?;
            }
            assignment.promoted.set(homes.clone()).map_err(|_| reject("duplicate spill assignment"))?;
            homes
        } else {
            vec![]
        };
        #[cfg(test)]
        if let Some(study) = &tx.homes {
            assert!(study.lowered.set(program.clone()).is_ok());
        }
        #[cfg(test)]
        let program = {
            let mut input = std::borrow::Cow::Borrowed(chosen.as_deref().unwrap_or(&checkpoint.input.program));
            // Fresh lowering starts with the same provisional cells and
            // independently proves which of them can be removed.
            for (index, frame) in &assignment.provisional {
                input.to_mut().routines[*index].frame.clone_from(frame);
            }
            if trace.fixed_assignment(&input, &checkpoint.input, origin) {
                let mut fixed = checkpoint.input.clone();
                fixed.program = input.into_owned();
                // Recreate the inventory and lower the same assigned program
                // without the production prefix, transaction or form cache.
                let mut fresh_trace = Trace::disabled();
                fresh_trace.initial_zp = true;
                fresh_trace.replay_direct_entries = assignment.provisional.iter().map(|(i, _)| *i).collect();
                let mut fresh = preparation::resume_resolved(
                    None, fixed, origin, runtime, &fresh_trace, false,
                )?;
                if trace.callee_first() {
                    let fresh_spills = spills::scheduled(
                        &fresh, config.enable_multiple_leaf_call_homes, origin,
                        checkpoint.input.pool.as_deref().unwrap(),
                    );
                    spills::install(&mut fresh, &fresh_spills, &fresh_trace);
                }
                assert!(fresh == program, "changed instruction selection with identical homes");
                fresh
            } else {
                program
            }
        };
        let mut image = preparation::finish_resume(
            nir, &resume, program, config, origin, runtime, trace,
        )?;
        if let Some(input) = &chosen {
            mir::outline::Proof::placement(&mut image, Arc::clone(input), false);
        }
        frozen.set(Frozen { checkpoint, chosen, spills })
            .map_err(|_| reject("duplicate allocation"))?;
        return Ok(((image, placed), None));
    }
    let decision = discover(&checkpoint, config, origin, trace).map_err(reject)?;
    let Some(proposal) = decision else {
        trace.count("zp_unchanged", 1);
        let image = preparation::finish_resume(
            nir,
            &resume,
            prefix.program,
            config,
            origin,
            runtime,
            trace,
        )?;
        frozen
            .set(Frozen {
                checkpoint,
                chosen: None,
                spills: vec![],
            })
            .map_err(|_| reject("duplicate allocation"))?;
        return Ok(((image, false), None));
    };
    let tx = trace.transaction.as_ref().unwrap();
    if proposal.routines.iter().any(|r| {
        (r.frame.parameter_homes.is_some() || r.frame.local_homes.is_some())
            && !tx.reservations.borrow().allows(r)
    }) {
        return Err(reject("invalid home reservation"));
    }
    let input = Arc::new(proposal);
    let child = trace.child("cross-call-homes", "procedure-binding");
    #[cfg(test)]
    trace.early(|run| run.binding = true);
    let result = preparation::bind_initial(nir, &resume, &input, config, origin, runtime, &child);
    #[cfg(test)]
    trace.early(|run| run.binding = false);
    let (mut image, spills) = result?;
    mir::outline::Proof::placement(&mut image, Arc::clone(&input), false);
    frozen
        .set(Frozen {
            checkpoint,
            chosen: Some(Arc::clone(&input)),
            spills,
        })
        .map_err(|_| reject("duplicate allocation"))?;
    Ok(((image, true), Some((resume, input))))
}
