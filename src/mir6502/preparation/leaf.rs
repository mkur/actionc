//! Single private register parameter. Reproduce the old leaf first and
//! require every caller's published observations to survive the replacement.
use super::*;
use crate::mir6502::{
    analysis::known_callees::MirKnownCalleeSummaries as Summaries, materialize,
    pre_emission::{LateProgram, PreEmission}, trace::Trace, verify,
};

pub(in crate::mir6502) fn place_leaf(
    nir: &crate::nir::NirProgram,
    resume: &Resume,
    candidate: &MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Option<Executable> {
    let tx = trace.transaction.as_ref()?;
    let checkpoint = &resume.core.checkpoint;
    let input = &checkpoint.input.program;
    if input.routines.len() <= 2
        || input.routines.len() != candidate.routines.len()
        || !input.machine_blocks.is_empty()
        || input.globals != candidate.globals
        || input.statics != candidate.statics
        || input.runtime_helpers != candidate.runtime_helpers
        || !candidate.machine_blocks.is_empty()
        || !tx.available()
    {
        return None;
    }
    let mut changed = input
        .routines
        .iter()
        .zip(&candidate.routines)
        .filter(|(a, b)| a != b);
    let (a, b) = changed.next()?;
    if changed.next().is_some()
        || a.id != b.id
        || a.frame.params.iter().any(|slot| slot.storage_size != 1)
        || b.frame
            .parameter_homes
            .as_ref()?
            .iter()
            .filter(|binding| matches!(binding.home, MirParamHome::Registers(_)))
            .count()
            != 1
        || b.frame.parameter_homes.as_ref()?.iter().any(|binding| {
            !matches!(
                binding.home,
                MirParamHome::Absent | MirParamHome::Registers(_)
            )
        })
        || a.frame.parameter_homes.is_some()
        || a.blocks != b.blocks
        || b.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            matches!(
                op,
                MirOp::Call { .. } | MirOp::MachineBlock { .. } | MirOp::RuntimeHelper { .. }
            )
        })
    {
        return None;
    }
    verify::verify_program(candidate, MirPhase::PreMaterialization).ok()?;
    let expand = |r: &MirRoutine| {
        trace.regional_copy(input);
        let single = MirProgram {
            routines: vec![r.clone()],
            ..input.clone()
        };
        let mut part =
            materialize::expand_leaf(single, &checkpoint.input.config, origin, trace).ok()?;
        if part.routines.len() != 1 || part.runtime_helpers != input.runtime_helpers {
            return None;
        }
        part.routines.pop()
    };
    trace.regional_copy(&checkpoint.output);
    let mut core = checkpoint.output.clone();
    let leaf = core.routines.iter_mut().find(|r| r.id == a.id)?;
    if *leaf != expand(a)? {
        return None;
    }
    *leaf = expand(b)?;
    verify::verify_program_at_origin(&core, MirPhase::PostMaterialization, origin).ok()?;
    trace.count("regional_leaf_verified", 1);
    let old = Summaries::analyze_for_rewriting(&checkpoint.output);
    let new = Summaries::analyze_for_rewriting(&core);
    old.contracts_preserved_by(&core, &new).ok()?;
    if !old.entry_inputs_preserved_by(&core, &new) {
        return None;
    }

    trace.count("regional_leaf_contracts", 1);
    let plan = tx
        .plans
        .borrow()
        .first()?
        .revise(&PreEmission::new(&core, origin), trace)?;
    // Isolate speculative late decisions until the owner has checked both maps.
    let reference = tx.plans.replace(vec![plan]);
    let trial = materialize::inlining::replay::validate(&core, origin, trace)
        .then(|| finish_resume(nir, resume, core, config, origin, runtime, trace).ok())
        .flatten();
    tx.plans.replace(reference);
    trial
}

pub(in crate::mir6502) fn place_procedures(
    nir: &crate::nir::NirProgram,
    resume: &Resume,
    candidate: &MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Result<Executable, Vec<super::super::MirDiagnostic>> {
    bind_initial(nir, resume, candidate, config, origin, runtime, trace).map(|p| p.0)
}

pub(in crate::mir6502) fn bind_initial(
    nir: &crate::nir::NirProgram,
    resume: &Resume,
    candidate: &MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> Result<(Executable, Vec<super::super::parameter_homes::spills::Placement>), Vec<super::super::MirDiagnostic>> {
    let tx = trace.transaction.as_ref().unwrap();
    let checkpoint = &resume.core.checkpoint;
    let reject = |reason| vec![super::super::MirDiagnostic::routine("<binding>", reason)];
    #[cfg(test)]
    trace.inject_failure("reserved")?;
    trace.count("procedure_binding_trials", 1);
    let mut core =
        materialize::rebind_procedures(candidate.clone(), &checkpoint.input, origin, trace)?;
    super::super::runtime::resolve_helpers(&mut core, runtime)?;
    // Spill identities are local to this coloring. Bind before freezing
    // the forms and keep these exact identities through the late passes.
    let mut homes = Vec::new();
    if trace.initial_zp {
        use super::super::parameter_homes::spills;
        let pool = checkpoint.input.pool.as_deref().ok_or_else(|| reject("missing retained reservations"))?;
        homes = spills::discover_with_pool(&core, config.enable_multiple_leaf_call_homes, origin, Some(pool));
        spills::install(&mut core, &homes, trace);
        trace.count("zp_cross_call_spills", homes.len());
    }
    #[cfg(test)]
    trace.early(|run| run.bound_core = Some(core.clone()));
    let core = LateProgram::new(core, origin);
    let bound = core.after_resolution(trace)?;
    #[cfg(test)]
    trace.inject_failure("allocated")?;
    if option_env!("ACTIONC_VERIFY_PROCEDURES") == Some("1") {
        let mut input = checkpoint.input.clone();
        input.program = candidate.clone();
        let fresh = resume_resolved(None, input, origin, runtime, &Trace::disabled(), false)?;
        assert_eq!(core.program(), &fresh);
        trace.count("fixed_procedure_bindings_checked", 1);
    }
    #[cfg(test)]
    let replacement = if trace.fixed_assignment(candidate, &checkpoint.input, origin) {
        let mut input = checkpoint.input.clone();
        input.program = candidate.clone();
        let fresh = resume_resolved(None, input, origin, runtime, &Trace::disabled(), false)?;
        assert!(core.program() == &fresh, "changed procedure assignment");
        Some(core.proposal(fresh))
    } else {
        None
    };
    #[cfg(test)]
    let bound = match &replacement {
        Some(fresh) => fresh.view(),
        None => bound,
    };
    // Unlike the isolated leaf substitution above, rebind_procedures
    // replays the *entire* callee scope after reusing only independent
    // local lowering. No entry, exit or late decision is borrowed. The
    // checkpoint guard and retained inline proof cover the earlier edits.
    if trace.counting() {
        let _phase = crate::mir6502::analysis::known_callees::census::phase("diagnostic");
        let old=Summaries::analyze_for_rewriting(&checkpoint.output);
        let new=Summaries::analyze_for_rewriting(core.program());
        if !old.entry_inputs_preserved_by(core.program(),&new)
            || old.contracts_preserved_by(core.program(),&new).is_err() {
            trace.count("procedure_binding_contract_refreshes",1);
        }
    }
    let binding=trace.for_edit(crate::mir6502::selection::transaction::Edit::Placement);
    let plan = tx
        .plans
        .borrow()
        .first()
        .and_then(|p| p.revise(&bound, &binding))
        .ok_or_else(|| reject("unresolved binding layout"))?;
    drop(bound);
    #[cfg(test)]
    let core = replacement.unwrap_or(core);
    #[cfg(test)]
    trace.inject_failure("symbolic")?;
    let reference = tx.plans.replace(vec![plan]);
    let trial = if materialize::inlining::replay::validate(core.program(), origin, trace) {
        finish_bound_resume(nir, resume, core, config, runtime, trace)
    } else {
        Err(reject("changed inline paths"))
    };
    tx.plans.replace(reference);
    trial.map(|image| (image, homes))
}
