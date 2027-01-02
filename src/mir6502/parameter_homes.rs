//! One parameter binding owns entry capture, working storage, and layout.
//! Each placement batch resumes one core continuation and requires a smaller image.
use super::analysis::known_callees::MirCalleeEntryStage;
use super::analysis::record_bases::MirPhysicalMemory;
use super::analysis::storage_ownership::ObjectAddressControl;
use super::preparation::{Executable, Resume, SelectedPlacement};
use super::{diagnostics::MirDiagnostic, ir::*};
use std::collections::BTreeSet;
use std::sync::Arc;
mod abi_only;
pub(super) mod unused;
mod admission;
mod direct;
#[cfg(test)]
pub(super) use direct::elide as replay_direct_capture;
mod lifetimes;
mod price;
pub(super) mod pressure;
pub(super) mod fixed_sharing;
mod logical;
mod observations;
pub(super) use observations::InvocationHomes;
mod locals;
mod calls;
mod cross_call;
mod consolidation;
mod inventory;
pub(super) mod initial;
#[cfg(test)]
pub(super) mod early;
pub(super) mod spills;
mod handoff;
#[cfg(test)]
mod mixed_tests;
#[cfg(test)]
mod handoff_tests;
mod zero_page;
pub(super) use zero_page::Pool;
mod physical;
mod indirect_subtraction;
pub(super) mod persistent;
pub(super) use physical::{check as check_source_home, named_observations, verify as verify_physical, verify_relocation};

pub(super) fn resolve_sources(sources: &[(&MirProgram, &MirPhysicalMemory)]) -> Result<Vec<(u16, u16)>, Vec<MirDiagnostic>> {
    physical::resolve_sources(sources)
}

pub(super) fn unobserved_stack_page(p: &MirProgram, memory: &MirPhysicalMemory) -> bool {
    memory.no_direct_observer(0x100..0x200)
        && physical::numeric_observations(p, Some(memory)).is_ok_and(|ranges| {
            ranges.into_iter().all(|(base, len)| {
                len == 0 || (base >= 0x200 && u32::from(base) + u32::from(len) <= 0x10100)
                    || u32::from(base) + u32::from(len) <= 0x100
            })
        })
}
#[cfg(test)]
pub(super) use lifetimes::verify as verify_lifetimes;
pub(super) use lifetimes::verify_with_address_control as verify_residence;
pub(super) use calls::{BoundHomes, ResidenceCalls};

#[cfg(test)]
pub(super) fn check_replay_installation(input: &MirProgram, output: &MirProgram, trace: &super::trace::Trace)
    -> Result<(), Vec<MirDiagnostic>> {
    inventory::check_installation(input, output, trace)
}

// Run after the request so replay cannot see the ordinary map or its cost.
#[cfg(test)]
pub(super) fn verify_replay(
    old: &SelectedPlacement, proposal: &MirProgram, candidate: &Executable,
    config: &super::Mir6502Config, core: &super::Mir6502Config, origin: u16, trace: &super::trace::Trace,
) -> Result<(), Vec<MirDiagnostic>> {
    let shares = if config.enable_fixed_local_parameter_sharing && config.enable_parameter_home_selection {
        fixed_sharing::candidates(&old.input, &old.executable.program, &old.executable.memory, trace)
    } else { Default::default() };
    let (predicted, stage) = inventory::joint(old, config, core, &shares, origin, trace)
        .expect("recorded proposal no longer admitted");
    assert_eq!(stage, "cross-call-homes");
    assert!(predicted == *proposal, "changed joint assignment");
    physical::check_entering_homes(old, proposal)?;
    physical::verify_relocation(&old.executable, candidate, &old.input, proposal)?;
    assert!(candidate.improves(&old.executable));
    Ok(())
}

/// Keep the accepted input paired with the executable, including when a later
/// proposal fails or the fixed-local comparison chooses the ordinary path.
pub(super) fn select_output(
    nir: &crate::nir::NirProgram,
    baseline: super::preparation::Executable,
    resume: Option<&Resume>,
    config: &super::Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &super::trace::Trace,
) -> (Executable, Option<Arc<MirProgram>>) {
    if !config.enable_peepholes {
        trace.linked_offers(&baseline, None, config);
        return (baseline, None);
    }
    let Some(resume) = resume else {
        #[cfg(test)]
        trace.early(|run| run.guarded = true);
        trace.linked_offers(&baseline, None, config);
        trace.skipped("parameter-homes", "no-current-checkpoint");
        return (baseline, None);
    };
    if !super::analysis::storage_ownership::local_aliases_bounded(&resume.core.checkpoint.input.program) {
        trace.linked_offers(&baseline, None, config);
        trace.skipped("parameter-homes", "local-alias-extent-unresolved");
        return (baseline, None);
    }
    let input = &resume.core.checkpoint.input.program;
    if trace.enabled() {
        fixed_sharing::diagnose(input, trace);
    }
    let initial = SelectedPlacement {input: Arc::new(input.clone()), executable: baseline};
    let shares = if config.enable_fixed_local_parameter_sharing && config.enable_parameter_home_selection {
        fixed_sharing::candidates(input, &initial.executable.program, &initial.executable.memory, trace)
    } else { Default::default() };
    if trace.policy == super::selection::planning::Policy::Observe {
        let _ = inventory::Requests::collect(&initial,config,&shares,origin,trace);
    }
    let selected = if trace.transaction.is_some() {
        use super::selection::transaction::{Edit, Proposal};
        let collect = if trace.policy.joint() {
            inventory::joint
        } else { consolidation::inventory };
        let placement = trace.may_try(Edit::Placement).then(|| collect(
            &initial, config, &resume.core.checkpoint.input.config, &shares, origin, trace)).flatten();
        if let Some((proposal, _)) = &placement && trace.policy.procedures() && trace.counting() {
            trace.event("procedure-pressure", || serde_json::json!({
                "before":pressure::estimate(&initial.input),"after":pressure::estimate(proposal)
            }));
            for (a,b) in initial.input.routines.iter().zip(&proposal.routines).filter(|(a,b)|a!=b) {
                if let Some(actual) = initial.executable.program.routines.iter().find(|r| r.id==a.id) {
                    let cost=price::estimate(&initial.input,actual,b,None);
                    trace.event("procedure-estimate",||serde_json::json!({
                        "routine":a.id.0,"bytes":cost.bytes,"cycles":cost.cycles,"unknown":cost.unknown,
                        "legacy":inventory::benefit(&initial.input,actual,b,None),
                    }));
                }
            }
        }
        if let Some((proposal, _)) = &placement && trace.collecting() {
            let changed: Vec<_> = initial.input.routines.iter().zip(&proposal.routines)
                .filter_map(|(a,b)| (a != b).then_some(b)).collect();
            let gain: i64 = changed.iter().filter_map(|b| initial.executable.program.routines.iter()
                .find(|a| a.id == b.id).map(|a| inventory::benefit(&initial.input, a, b, None))).sum();
            trace.offer(Edit::Placement, changed.iter().map(|r| r.id), Some(gain), None);
        }
        trace.linked_offers(&initial.executable, Some(input), config);
        if let Some(image) = trace.compare_group(nir, resume, config, origin, runtime) {
            return (image, None);
        }
        if let Some(image) = trace.compare_late(nir, resume, &initial.executable, config, origin, runtime) {
            return (image, Some(initial.input));
        }
        if let Some((proposal, stage)) = placement {
            if trace.policy.procedures() {
                let child = trace.child(stage,"procedure-binding");
                let input = Arc::new(proposal);
                #[cfg(test)]
                let pending = trace.early(|run| {
                    run.ordinary_plan = Some(super::selection::early::current_plan(trace, &initial.executable.program, origin));
                    run.binding = true;
                    run.stage(&initial, resume, &input, config, origin, runtime, stage)
                        .map(|id| (id, Arc::clone(&input)))
                }).flatten();
                let trial = super::preparation::place_procedures(nir,resume,&input,config,origin,runtime,&child);
                #[cfg(test)]
                trace.early(|run| run.binding = false);
                let result = select_trial_result(initial,input,trial,stage,&child);
                #[cfg(test)]
                let result = if let Some((id, input)) = pending {
                    let mut result = result;
                    if Arc::ptr_eq(&input, &result.input) {
                        result.executable.placement_id = Some(id);
                        trace.early(|run| run.accept(id, &result.executable));
                    }
                    result
                } else { result };
                result
            } else if trace.policy.regional() && stage == "parameter-homes" && trace.may_try(Edit::Placement)
                && let Some(candidate) = super::preparation::place_leaf(
                    nir, resume, &proposal, config, origin, runtime, trace)
            {
                trace.count("regional_placements", 1);
                select_trial_result(initial, Arc::new(proposal), Ok(candidate), stage, trace)
            } else if trace.permit(|| Proposal::new(Edit::Placement, &initial.input, &proposal)) {
                try_proposal(nir, initial, resume, proposal, stage, config, origin, runtime, trace)
            } else {
                initial
            }
        } else {
            initial
        }
    } else if shares.is_empty() {
        select_placements(nir, initial, resume, config, origin, runtime, trace, None)
    } else {
        let alternative = SelectedPlacement {
            input: Arc::clone(&initial.input), executable: initial.executable.clone(),
        };
        let normal = select_placements(
            nir, initial, resume, config, origin, runtime, trace, Some(&Default::default()),
        );
        let trial = select_placements(
            nir, alternative, resume, config, origin, runtime, trace, Some(&shares),
        );
        if trial.executable.improves(&normal.executable) { trial } else { normal }
    };
    (selected.executable, Some(selected.input))
}

fn select_placements(nir: &crate::nir::NirProgram, mut selected: SelectedPlacement, resume: &Resume,
    config: &super::Mir6502Config, origin: u16, runtime: crate::runtime::Runtime,
    trace: &super::trace::Trace, sharing_trial: Option<&fixed_sharing::Candidates>) -> SelectedPlacement {
    // Both sides of the fixed-local comparison stay staged, including the
    // ordinary sequence with no borrowed slots.
    let empty = fixed_sharing::Candidates::default();
    let shares = sharing_trial.unwrap_or(&empty);
    // Choose live homes while the entire ABI frame is still available to the
    // register and cross-call analyses. Then remove any unused ordinary cells.
    let elide_unused = |selected: SelectedPlacement| {
        if let Some(proposal) = unused::propose(&selected.input) {
            try_proposal(nir, selected, resume, proposal, "unused-parameter-capture",
                config, origin, runtime, trace)
        } else {
            selected
        }
    };
    if !config.enable_parameter_home_selection {
        return elide_unused(selected);
    }
    let leaf = propose_with_layout(
        &selected.input, &selected.executable.program, Some(&selected.executable.memory),
        config.enable_zp_home_lifetimes, origin, shares, trace,
    );
    if config.enable_placement_consolidation {
        let combined = match &leaf {
            _ if sharing_trial.is_some() => Err("fixed-local-comparison"),
            None => Err("no-leaf-bindings"),
            Some(proposal) => consolidation::propose(
                &selected, proposal, &resume.core.checkpoint.input.config, origin, trace,
            ),
        };
        trace.event("placement-consolidation", || serde_json::json!({
            "eligible": combined.is_ok(),
            "reason": combined.as_ref().err().copied().unwrap_or("covered"),
        }));
        if let Ok(proposal) = combined {
            drop(leaf);
            let result = try_proposal(
                nir, selected, resume, proposal, "cross-call-homes", config, origin, runtime, trace,
            );
            return elide_unused(result);
        }
    }
    if let Some(proposal) = leaf {
        selected = try_proposal(
            nir,
            selected,
            resume,
            proposal,
            "parameter-homes",
            config,
            origin,
            runtime,
            trace,
        );
    } else {
        trace.skipped("parameter-homes", "no-candidates");
    }
    if config.enable_parameter_argument_handoff {
        let current = if shares.is_empty() { Default::default() } else {
            fixed_sharing::candidates(&selected.input, &selected.executable.program, &selected.executable.memory, trace)
        };
        if let Some(proposal) = handoff::propose_sharing(&selected.input, &selected.executable.program, &current) {
            selected = try_proposal(nir, selected, resume, proposal,
                "parameter-argument-handoff", config, origin, runtime, trace);
        } else {
            trace.skipped("parameter-argument-handoff", "no-candidates");
        }
    }
    if let Some(proposal) = abi_only::propose(&selected.input, origin) {
        selected = try_proposal(
            nir, selected, resume, proposal, "abi-only-parameter-homes", config, origin, runtime,
            trace,
        );
    }
    if config.enable_cross_call_home_selection {
        if let Some(proposal) = cross_call::propose_configured(&selected.input, &selected.executable.program,
            Some(&selected.executable.memory), &resume.core.checkpoint.input.config, origin, trace).or_else(|| {
                (!spills::discover_at(&selected.executable.program, config.enable_multiple_leaf_call_homes, origin).is_empty())
                    .then(|| (*selected.input).clone())
            }) {
            selected = try_proposal(nir, selected, resume, proposal,
                "cross-call-homes", config, origin, runtime, trace);
        } else {
            trace.skipped("cross-call-homes", "no-candidates");
        }
    }
    elide_unused(selected)
}

#[cfg(test)]
fn propose(input: &MirProgram, selected: &MirProgram, mixed: bool, origin: u16) -> Option<MirProgram> {
    propose_with_layout(input, selected, None, mixed, origin, &Default::default(), &super::trace::Trace::disabled())
}

fn propose_with_layout(
    input: &MirProgram, selected: &MirProgram, memory: Option<&MirPhysicalMemory>,
    mixed: bool, origin: u16, shares: &fixed_sharing::Candidates, trace: &super::trace::Trace,
) -> Option<MirProgram> {
    let mut proposal = input.clone();
    let mut changed = false;
    let pool = zero_page::Pool::collect(input, trace);
    leaf_requests(input,selected,memory,mixed,origin,shares,&pool,|index, bindings| {
        let routine=&mut proposal.routines[index];
        install_bindings(routine, bindings);
        fixed_sharing::record(routine, shares.get(&routine.id).unwrap_or(&BTreeSet::new()));
        changed=true;
    });
    changed.then_some(proposal)
}

fn leaf_requests(
    input: &MirProgram, selected: &MirProgram, memory: Option<&MirPhysicalMemory>,
    mixed: bool, origin: u16, shares: &fixed_sharing::Candidates, pool: &zero_page::Pool,
    mut request: impl FnMut(usize,Vec<MirParamBinding>),
) {
    let addresses = ObjectAddressControl::for_home_placement(input);
    let empty = BTreeSet::new();
    let layout = std::cell::LazyCell::new(|| super::materialize::MaterializeLayout::new(input, origin));
    let unproven = indirect_subtraction::unproven(selected, memory);
    for (index,routine) in input.routines.iter().enumerate() {
        let Some(actual) = selected.routines.iter().find(|r| r.id == routine.id) else {
            continue;
        };
        if unproven.contains(&routine.id) {
            continue;
        }
        let admitted = admission::check(&addresses, routine, false, mixed, Some(selected)).is_ok()
            || super::materialize::arithmetic_homes::reduced_constants(routine, &layout)
                .is_some_and(|view| admission::check(&addresses, &view, false, mixed, Some(selected)).is_ok());
        if !admitted { continue; }
        if pool.missing.is_some() && physical::needs_observation_proof(input, routine) { continue; }
        let allowed = shares.get(&routine.id).unwrap_or(&empty);
        if let Some(bindings) =
            routine.frame.params.iter().all(|p| eligible_parameter(&addresses, routine, p))
                .then(|| register_bindings(routine)).flatten()
                .or_else(|| zero_page::bindings(pool, routine, actual, &addresses, allowed))
        {
            request(index, bindings);
        }
    }
}

pub(super) fn install_bindings(routine: &mut MirRoutine, bindings: Vec<MirParamBinding>) {
    let absent: BTreeSet<_> = bindings
        .iter()
        .filter_map(|b| (b.home == MirParamHome::Absent).then_some(b.param))
        .collect();
    for block in &mut routine.blocks {
        super::rewrite::driver::remove_stores(block, |_, op| {
            matches!(op,
            MirOp::Store { dst: MirAddr::Direct(MirMem::Param { id, .. }), .. }
            if absent.contains(id))
        });
    }
    for binding in &bindings {
        if let MirParamHome::ZeroPage(start) = binding.home {
            let width = routine
                .frame
                .params
                .iter()
                .find(|p| p.base == MirStorageBase::Param(binding.param))
                .unwrap()
                .storage_size;
            for lane in 0..width {
                let slot = MirFixedZpSlot(start.0 + lane as u8);
                routine.frame.reserve_named_lane(slot);
            }
        }
    }
    routine.frame.parameter_homes = Some(bindings);
}

#[cfg(test)]
fn eligible_with_calls(addresses: &ObjectAddressControl<'_>, routine: &MirRoutine, calls: bool, mixed: bool) -> bool {
    admission::check(addresses, routine, calls, mixed, None).is_ok()
}

fn eligible_parameter(addresses: &ObjectAddressControl<'_>, routine: &MirRoutine, p: &MirStorageSlot) -> bool {
    matches!(p.base, MirStorageBase::Param(id) if addresses.compiler_controls_address(routine.id, &MirMem::Param { id, offset: 0 }))
        && scalar_parameter_cell(p) && p.offset == 0 && p.init.is_none()
        && matches!((p.scalar_width, p.storage_size),
            (Some(MirWidth::Byte), 1) | (Some(MirWidth::Word), 2))
}

fn scalar_parameter_cell(slot: &MirStorageSlot) -> bool {
    slot.storage == MirStorageClass::Scalar
        // An array parameter with a scalar word lane is its ABI pointer cell,
        // not the array object. No inline array storage gains eligibility.
        || (slot.storage == MirStorageClass::Array
            && slot.scalar_width == Some(MirWidth::Word) && slot.storage_size == 2)
}

fn native_address(addr: &MirAddr) -> bool {
    matches!(addr, MirAddr::Direct(_) | MirAddr::Deref { .. } | MirAddr::PointerCell { .. }
        | MirAddr::PointerIndex { .. } | MirAddr::ComputedIndex { .. }
        | MirAddr::AbsoluteIndexedX { base: MirMem::Global { .. } | MirMem::Static { .. } }
        | MirAddr::AbsoluteIndexedY { base: MirMem::Global { .. } | MirMem::Static { .. } })
}

fn has_pointer_reads(routine: &MirRoutine) -> bool {
    routine.blocks.iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            MirOp::Load {
                src: MirAddr::Deref { .. } | MirAddr::PointerCell { .. }
                    | MirAddr::PointerIndex { .. } | MirAddr::ComputedIndex { .. },
                ..
            }
        )
    })
}

fn register_bindings(routine: &MirRoutine) -> Option<Vec<MirParamBinding>> {
    use super::analysis::effects::{classify_op, classify_terminator};
    // One entry consumer ends the incoming parameter lifetime. This avoids
    // reserving registers through a temporary plan that has not yet expanded.
    if routine.blocks.len() != 1
        || !routine.frame.abi_parameter_bytes().is_some_and(|n|
            (3..=crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES).contains(&n))
    {
        return None;
    }
    let block = &routine.blocks[0];
    let mut offset = 0;
    let mut live = 0;
    let mut bindings = Vec::new();
    for slot in &routine.frame.params {
        let MirStorageBase::Param(id) = slot.base else {
            return None;
        };
        let home = if absent_parameter(routine, id) {
            MirParamHome::Absent
        } else {
            live += 1;
            if live > 1 {
                return None;
            }
            let first = block.ops.first()?;
            if !matches!(first, MirOp::Load { src: MirAddr::Direct(MirMem::Param { id: p, offset: 0 }), width, .. }
                if *p == id && Some(*width) == slot.scalar_width)
            {
                return None;
            }
            let refers = |e: super::analysis::effects::MirMemoryEffects| {
                e.direct_references
                    .iter()
                    .chain(e.direct_reads.iter().map(|r| &r.base))
                    .chain(e.direct_writes.iter().map(|r| &r.base))
                    .any(|m| matches!(m, MirMem::Param { id: p, .. } if *p == id))
            };
            if block
                .ops
                .iter()
                .skip(1)
                .any(|o| refers(classify_op(o).memory))
                || refers(classify_terminator(&block.terminator).memory)
            {
                return None;
            }
            let regs = (0..slot.storage_size)
                .map(
                    |lane| match super::abi::action_arg_home(offset + lane, MirWidth::Byte) {
                        MirArgHome::Reg(r) => Some(r),
                        _ => None,
                    },
                )
                .collect::<Option<Vec<_>>>()?;
            MirParamHome::Registers(regs)
        };
        offset += slot.abi_byte_width()?;
        bindings.push(MirParamBinding { param: id, home });
    }
    Some(bindings)
}

fn absent_parameter(routine: &MirRoutine, id: crate::nir::ParamId) -> bool {
    // Reuse the legacy proof, but never delete an observable source read along
    // with an unused destination. Producers remain in the executable body.
    super::materialize::absent_parameter_stores(routine, id)
}

fn try_proposal(
    nir: &crate::nir::NirProgram,
    selected: SelectedPlacement,
    resume: &Resume,
    proposal: MirProgram,
    stage: &'static str,
    config: &super::Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    trace: &super::trace::Trace,
) -> SelectedPlacement {
    trace.observe_change(super::selection::transaction::Edit::Placement, &selected.input, &proposal);
    let child = trace.child(stage, "batch-trial");
    if stage == "parameter-argument-handoff" {
        child.count("parameter_argument_handoff_trials", 1);
    }
    if stage == "cross-call-homes" {
        child.count("cross_call_home_trials", 1);
    }
    let input = Arc::new(proposal);
    let trial = super::preparation::resume_output(
        nir,
        resume,
        (*input).clone(),
        config,
        origin,
        runtime,
        &child,
        (stage == "cross-call-homes").then_some(&selected.executable),
    );
    select_trial_result(selected, input, trial, stage, &child)
}

fn select_trial_result(
    selected: SelectedPlacement,
    input: Arc<MirProgram>,
    trial: Result<Executable, Vec<MirDiagnostic>>,
    stage: &'static str,
    child: &super::trace::Trace,
) -> SelectedPlacement {
    let baseline = &selected.executable;
    let trial = trial.and_then(|candidate| {
        if child.policy.joint() {
            inventory::check_installation(&input, &candidate.program, child)?;
        }
        #[cfg(test)]
        child.inject_failure("replayed")?;
        child.work("placement_relocation_replays");
        physical::verify_relocation(baseline, &candidate, &selected.input, &input)?;
        #[cfg(test)]
        child.inject_failure("relocated")?;
        Ok(candidate)
    });
    let accepted = trial.as_ref().is_ok_and(|p| p.improves(baseline));
    if child.policy.procedures() && child.counting() {
        for (old,new) in selected.input.routines.iter().zip(&input.routines).filter(|(a,b)|a!=b) {
            let Some(before) = baseline.costs.get(&old.id) else { continue };
            let delta = trial.as_ref().ok().and_then(|p|p.costs.get(&new.id))
                .map(|after|*before as i64 - *after as i64);
            child.event("procedure-price-result",||serde_json::json!({
                "routine":old.id.0, "bytes":delta, "accepted":accepted
            }));
        }
    }
    child.event(match stage {
        "parameter-homes" => "parameter-home-result",
        "cross-call-homes" => "cross-call-home-result",
        "abi-only-parameter-homes" => "abi-only-parameter-home-result",
        "unused-parameter-capture" => "unused-parameter-capture-result",
        _ => "parameter-argument-handoff-result",
    }, || serde_json::json!({
        "accepted": accepted,
        "routine_cost_changes": trial.as_ref().ok().map(|p| p.program.routines.iter().filter_map(|r| {
            let before = baseline.costs.get(&r.id)?;
            let after = p.costs.get(&r.id)?;
            (before != after).then(|| serde_json::json!({"routine": r.name, "before": before, "after": after}))
        }).collect::<Vec<_>>()),
        "diagnostics": trial.as_ref().err().map(|errors| format!("{errors:?}")),
        "before_bytes": baseline.image_len(),
        "after_bytes": trial.as_ref().ok().map(|p| p.image_len()),
        "reason": match &trial {
            Err(_) => "invalid-trial",
            Ok(p) if !p.costs.keys().eq(baseline.costs.keys()) => "incompatible-routine-inventory",
            Ok(_) if accepted => "smaller-image",
            Ok(_) => "no-final-saving",
        },
    }));
    if accepted {
        SelectedPlacement {
            input,
            executable: trial.unwrap(),
        }
    } else {
        selected
    }
}

/// Explicit source storage wins over compiler reservations, including absolute
/// locals and numeric direct accesses that do not have a global declaration.
fn source_zero_page(program: &MirProgram, routine: &MirRoutine) -> BTreeSet<u8> {
    source_zero_page_except(program, routine, &BTreeSet::new())
}

fn source_zero_page_except(program: &MirProgram, routine: &MirRoutine, allowed: &BTreeSet<u8>) -> BTreeSet<u8> {
    let mut owned = program.declared_zero_page();
    owned.retain(|b| !allowed.contains(b));
    reserve_routine_bytes(routine, &mut owned, true);
    owned
}

fn reserve_routine_bytes(routine: &MirRoutine, owned: &mut BTreeSet<u8>, include_direct: bool) {
    use super::analysis::effects::{classify_op, classify_terminator};
    for block in &routine.blocks {
        for op in &block.ops {
            match op {
                // FR0/FR1 contain implicit operands and results between calls.
                MirOp::Call { target: MirCallTarget::AtariFpp(_), .. } =>
                    owned.extend(MirAtariFppService::workspace()),
                MirOp::PackedRealCopy { .. } => {
                    let memory = classify_op(op).memory;
                    for range in memory.direct_reads.iter().chain(&memory.direct_writes) {
                        if let MirMem::FixedZeroPage(slot) = range.base {
                            owned.extend((0..range.bytes).map(|i| slot.0.wrapping_add(i as u8)));
                        }
                    }
                }
                _ => {}
            }
        }
        if !include_direct { continue; }
        for memory in block.ops.iter().map(|op| classify_op(op).memory)
            .chain(std::iter::once(classify_terminator(&block.terminator).memory)) {
            for range in memory.direct_reads.iter().chain(&memory.direct_writes) {
                if let MirMem::Absolute(address) = range.base {
                    for offset in 0..range.bytes {
                        let byte = address.wrapping_add(offset);
                        if byte < 256 {
                            owned.insert(byte as u8);
                        }
                    }
                }
            }
            for mem in memory.address_references {
                if let MirMem::Absolute(address) = mem
                    && address < 256
                {
                    owned.insert(address as u8);
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) fn verify_storage(program: &MirProgram, routine: &MirRoutine, stage: MirCalleeEntryStage) -> Vec<MirDiagnostic> {
    verify_storage_with_address_control(program, routine, stage, &ObjectAddressControl::new(program))
}

pub(super) fn verify_storage_with_address_control(program: &MirProgram, routine: &MirRoutine,
    stage: MirCalleeEntryStage, addresses: &ObjectAddressControl<'_>) -> Vec<MirDiagnostic> {
    if !addresses.is_current(program) {
        return vec![MirDiagnostic::routine(&routine.name, "stale source-object address facts")];
    }
    let mut errors = handoff::verify(program, routine, stage);
    errors.extend(locals::verify_storage_with_address_control(program, routine, addresses));
    let Some(bindings) = &routine.frame.parameter_homes else {
        return errors;
    };
    let allowed = routine.frame.shared_fixed_parameter_lanes.iter().map(|(_, slot)| slot.0).collect();
    let owned = source_zero_page_except(program, routine, &allowed);
    for b in bindings {
        if b.home == MirParamHome::Inline {
            continue;
        }
        if !addresses.compiler_controls_address(routine.id, &MirMem::Param { id: b.param, offset: 0 })
            || !matches!(
                routine.abi,
                MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry
            )
        {
            errors.push(MirDiagnostic::routine(
                &routine.name,
                "exposed parameter cannot change its inline home",
            ));
        }
        if routine.frame.parameter_lanes(b.param).is_some_and(|lanes| {
            lanes
                .iter()
                .any(|lane| matches!(lane, MirParamLane::ZeroPage(slot) if owned.contains(&slot.0)))
        }) {
            errors.push(MirDiagnostic::routine(
                &routine.name,
                "parameter binding overlaps source-owned storage",
            ));
        }
    }
    errors
}

pub(super) fn verify_bindings(routine: &MirRoutine) -> Vec<MirDiagnostic> {
    verify_bindings_with_sharing(routine, &spills::shared_frame_bytes(routine))
}

pub(super) fn verify_bindings_with_sharing(routine: &MirRoutine, shared: &BTreeSet<u8>) -> Vec<MirDiagnostic> {
    let mut errors = locals::verify_bindings_with_sharing(routine, shared);
    let Some(bindings) = &routine.frame.parameter_homes else {
        return errors;
    };
    let mut fail = |message: &str| errors.push(MirDiagnostic::routine(&routine.name, message));
    if routine.frame.abi_parameter_bytes().is_none_or(|n| n > crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES)
        && !routine.frame.sargs_layout_valid() {
        fail("SArgs parameter bindings require one contiguous zero-page frame in ABI order");
    }
    let mut ids = BTreeSet::new();
    let mut occupied = BTreeSet::new();
    for binding in bindings {
        if !ids.insert(binding.param) {
            fail("duplicate parameter binding");
        }
        let Some(slot) = routine
            .frame
            .params
            .iter()
            .find(|s| s.base == MirStorageBase::Param(binding.param))
        else {
            fail(
                "parameter binding has no matching Param declaration or conflicts with legacy ABI-only metadata",
            );
            continue;
        };
        let width = slot.storage_size;
        if binding.home == MirParamHome::Inline { continue; }
        if slot.offset != 0
            || slot.init.is_some()
            || !scalar_parameter_cell(slot)
            || !matches!(
                (slot.scalar_width, width),
                (Some(MirWidth::Byte), 1) | (Some(MirWidth::Word), 2)
            )
        {
            fail("parameter binding requires an uninitialized scalar byte or word at offset zero");
        }
        if matches!(binding.home, MirParamHome::Inline | MirParamHome::Absent) {
            continue;
        }
        let Some(lanes) = binding.home.lanes(width) else {
            fail("parameter binding requires exactly one physical lane per byte within zero page");
            continue;
        };
        let start = routine
            .frame
            .params
            .iter()
            .take_while(|p| p.base != slot.base)
            .map(|p| p.abi_byte_width().unwrap_or(0))
            .sum::<u16>();
        let mut registers = Vec::new();
        for (offset, lane) in lanes.into_iter().enumerate() {
            match lane {
                MirParamLane::Reg(reg) => {
                    if super::abi::physical_lanes(
                        &super::abi::action_arg_home(start + offset as u16, MirWidth::Byte),
                        MirWidth::Byte,
                    ) != Some(vec![MirParamLane::Reg(reg)])
                    {
                        fail("register binding must retain its canonical incoming ABI lanes");
                    }
                    if registers.contains(&reg) {
                        fail("parameter register lanes overlap");
                    }
                    registers.push(reg);
                }
                MirParamLane::ZeroPage(slot) => {
                    let byte = u16::from(slot.0);
                    if !occupied.insert(byte) {
                        fail("parameter zero-page bindings overlap");
                    }
                    if !routine.frame.fixed_zero_page.contains(&slot) {
                        fail("parameter zero-page binding is not reserved");
                    }
                    if routine.frame.zero_page_allocations.iter().any(|a| {
                        byte >= u16::from(a.start.0)
                            && byte < u16::from(a.start.0) + u16::from(a.size)
                    }) && !shared.contains(&(byte as u8)) {
                        fail("parameter zero-page binding overlaps a virtual allocation");
                    }
                }
            }
        }
    }
    for slot in &routine.frame.params {
        match slot.base {
            MirStorageBase::Param(id) if ids.contains(&id) => {}
            _ => {
                fail("bound routine has a missing parameter binding or legacy allocation metadata")
            }
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nir::ParamId;
    fn input() -> MirProgram {
        source("CARD FUNC Echo(CARD x) x==+1 RETURN(x)")
    }
    fn source(text: &str) -> MirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
        let model = crate::semantic::analyze(&ast).unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        super::super::lower_program(&nir).unwrap()
    }
    fn bind(p: &mut MirProgram, home: MirParamHome) -> ParamId {
        let r = &mut p.routines[0];
        let MirStorageBase::Param(id) = r.frame.params[0].base else {
            panic!()
        };
        r.frame.parameter_homes = Some(vec![MirParamBinding { param: id, home }]);
        id
    }
    #[test]
    fn inline_binding_preserves_planning_addresses_and_prints_identity() {
        let mut p = input();
        let old = super::super::materialize::MaterializeLayout::new(&p, 0x3000);
        let id = bind(&mut p, MirParamHome::Inline);
        assert!(verify_bindings(&p.routines[0]).is_empty());
        let new = super::super::materialize::MaterializeLayout::new(&p, 0x3000);
        let mem = MirMem::Param { id, offset: 0 };
        assert_eq!(
            old.mem_address(p.routines[0].id, &mem),
            new.mem_address(p.routines[0].id, &mem)
        );
        assert!(super::super::format_program(&p).contains("x -> Inline"));
    }
    #[test]
    fn physical_clobber_cannot_kill_its_own_parameter_liveness_proof() {
        let mut p = input();
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xa0)));
        assert!(verify_lifetimes(&p.routines[0], None).is_empty());
        p.routines[0].blocks[0].ops.insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))),
                src: MirValue::ConstU8(99),
                width: MirWidth::Byte,
            },
        );
        assert!(!verify_lifetimes(&p.routines[0], None).is_empty());
    }

    #[test]
    fn source_owned_zero_page_excludes_wrapping_absolute_storage() {
        let mut p = input();
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xa0)));
        p.globals.push(MirGlobal {
            id: crate::nir::SymbolId(99),
            name: "wrapped".into(),
            kind: "bytes".into(),
            width: None,
            storage_size: 258,
            backing: MirGlobalBacking::Absolute(0xffff),
            init: None,
        });
        assert!(!verify_storage(&p, &p.routines[0], MirCalleeEntryStage::PlannedCapture).is_empty());
    }

    #[test]
    fn physical_clobber_is_rejected_when_parameter_is_live_on_a_backedge() {
        let mut p = input();
        let id = bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xaa)));
        let r = &mut p.routines[0];
        let entry = r.blocks[0].id;
        r.blocks.truncate(1);
        r.blocks[0].ops = vec![MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)),
            src: MirAddr::Direct(MirMem::Param { id, offset: 0 }),
            width: MirWidth::Word,
        }];
        r.blocks[0].terminator = MirTerminator::Jump(MirEdge {
            target: entry,
            args: vec![],
        });
        assert!(verify_lifetimes(r, None).is_empty());
        r.blocks[0].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xab))),
            src: MirValue::ConstU8(99),
            width: MirWidth::Byte,
        });
        assert!(!verify_lifetimes(r, None).is_empty());
    }

    #[test]
    fn absolute_locals_and_numeric_accesses_exclude_parameter_storage() {
        let mut p = input();
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xa0)));
        let mut local = p.routines[0].frame.params[0].clone();
        local.base = MirStorageBase::Absolute(0xa0);
        p.routines[0].frame.locals.push(local);
        assert!(!verify_storage(&p, &p.routines[0], MirCalleeEntryStage::PlannedCapture).is_empty());
        p.routines[0].frame.locals.clear();
        p.routines[0].blocks[0].ops.insert(
            0,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Absolute(0xa0)),
                width: MirWidth::Byte,
            },
        );
        assert!(!verify_storage(&p, &p.routines[0], MirCalleeEntryStage::PlannedCapture).is_empty());
    }

    #[test]
    fn fragmented_pool_does_not_split_a_word_home() {
        let mut p = input();
        p.routines[0].frame.fixed_zero_page.extend(
            (0xa0..=0xa3)
                .chain((0xe0..=0xef).step_by(2))
                .map(MirFixedZpSlot),
        );
        // The two result bytes may be reused only when source storage permits.
        p.globals.push(MirGlobal {
            id: crate::nir::SymbolId(99),
            name: "reserved_results".into(),
            kind: "word".into(),
            width: Some(MirWidth::Word),
            storage_size: 2,
            backing: MirGlobalBacking::Absolute(0xa0),
            init: None,
        });
        let pool = zero_page::Pool::collect(&p, &super::super::trace::Trace::disabled());
        assert!(zero_page::bindings(
            &pool, &p.routines[0], &p.routines[0], &ObjectAddressControl::new(&p), &BTreeSet::new(),
        ).is_none());
    }

    #[test]
    fn malformed_bindings_are_rejected() {
        let mut p = input();
        bind(&mut p, MirParamHome::Registers(vec![MirReg::A]));
        assert!(!verify_bindings(&p.routines[0]).is_empty());
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xff)));
        assert!(!verify_bindings(&p.routines[0]).is_empty());
        let id = bind(&mut p, MirParamHome::Inline);
        p.routines[0]
            .frame
            .parameter_homes
            .as_mut()
            .unwrap()
            .push(MirParamBinding {
                param: id,
                home: MirParamHome::Absent,
            });
        assert!(!verify_bindings(&p.routines[0]).is_empty());
        p.routines[0].frame.parameter_homes = Some(vec![]);
        assert!(!verify_bindings(&p.routines[0]).is_empty());
        bind(&mut p, MirParamHome::Inline);
        p.routines[0].frame.params[0].base = MirStorageBase::ParamAbiOnly(id);
        assert!(!verify_bindings(&p.routines[0]).is_empty());
    }

    fn materialize(p: MirProgram) -> MirProgram {
        super::super::materialize_program_with_origin_and_runtime(
            p,
            &super::super::Mir6502Config {
                enable_peepholes: false,
                ..Default::default()
            },
            0x3000,
            crate::compiler::Runtime::ActionCart,
        )
        .unwrap()
    }
    fn emit(p: &MirProgram) -> (Vec<u8>, super::super::emit::MirEmissionSummary) {
        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        let summary =
            super::super::emit::emit_program_with_physical_memory(p, 0x3000, &mut emitter, true)
                .unwrap();
        (emitter.finish_with_relocations().unwrap().bytes, summary)
    }
    #[test]
    fn inline_and_zero_page_layouts_agree_with_final_emission() {
        let mut p = input();
        let baseline = emit(&materialize(p.clone()));
        let id = bind(&mut p, MirParamHome::Inline);
        let inline = emit(&materialize(p.clone()));
        assert_eq!(baseline.0, inline.0);
        assert_eq!(baseline.1.storage_symbols, inline.1.storage_symbols);
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xe2)));
        p.routines[0]
            .frame
            .fixed_zero_page
            .extend([MirFixedZpSlot(0xe2), MirFixedZpSlot(0xe3)]);
        let p = materialize(p);
        let (_, summary) = emit(&p);
        let layout = super::super::materialize::MaterializeLayout::new(&p, 0x3000);
        for offset in 0..2 {
            let mem = MirMem::Param { id, offset };
            assert_eq!(
                layout.mem_address(p.routines[0].id, &mem),
                Some(0xe2 + offset)
            );
            assert_eq!(
                summary.physical_memory.address(p.routines[0].id, &mem),
                Some(0xe2 + offset)
            );
        }
        let symbol = summary
            .storage_symbols
            .iter()
            .find(|s| s.name == "x")
            .unwrap();
        assert_eq!((symbol.address, symbol.size), (0xe2, 2));
    }

    #[test]
    fn register_binding_never_invents_a_memory_address() {
        let mut p = input();
        let id = bind(&mut p, MirParamHome::Registers(vec![MirReg::A, MirReg::X]));
        let layout = super::super::materialize::MaterializeLayout::new(&p, 0x3000);
        assert_eq!(
            layout.mem_address(p.routines[0].id, &MirMem::Param { id, offset: 0 }),
            None
        );
        let errors = super::super::verify_program(&p, MirPhase::PostHome).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("residual memory reference"))
        );
    }

    #[test]
    fn exposure_and_source_owned_zero_page_reject_relocation() {
        let mut p = source("CARD FUNC Echo(CARD x) RETURN(@x)");
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xe2)));
        p.routines[0]
            .frame
            .fixed_zero_page
            .extend([MirFixedZpSlot(0xe2), MirFixedZpSlot(0xe3)]);
        let errors = super::super::verify_program(&p, MirPhase::PreMaterialization).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("exposed parameter"))
        );

        let mut p = input();
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xe2)));
        p.routines[0]
            .frame
            .fixed_zero_page
            .extend([MirFixedZpSlot(0xe2), MirFixedZpSlot(0xe3)]);
        p.globals.push(MirGlobal {
            id: crate::nir::SymbolId(999),
            name: "reserved".into(),
            kind: "byte".into(),
            width: Some(MirWidth::Byte),
            storage_size: 1,
            backing: MirGlobalBacking::Absolute(0xe3),
            init: None,
        });
        let errors = super::super::verify_program(&p, MirPhase::PreMaterialization).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("source-owned storage"))
        );
    }

    #[test]
    fn deferred_helpers_still_require_disjoint_parameter_storage() {
        let mut p = source("PROC Echo(CARD x) RETURN");
        bind(&mut p, MirParamHome::ZeroPage(MirFixedZpSlot(0xe2)));
        p.routines[0].frame.fixed_zero_page.extend([
            MirFixedZpSlot(0xe2), MirFixedZpSlot(0xe3),
        ]);
        p.runtime_helpers.push(super::super::materialize::deferred_helper_decl(
            MirRuntimeHelper::Mul,
        ));
        let verify = |program: &MirProgram| super::super::verify::verify_before_helper_resolution(
            program, MirPhase::PostMaterialization, 0x3000,
        );
        verify(&p).unwrap();
        p.globals.push(MirGlobal {
            id: crate::nir::SymbolId(999),
            name: "reserved".into(),
            kind: "byte".into(),
            width: Some(MirWidth::Byte),
            storage_size: 1,
            backing: MirGlobalBacking::Absolute(0xe3),
            init: None,
        });
        let errors = verify(&p).unwrap_err();
        assert!(errors.iter().any(|e| e.message.contains("source-owned storage")));
    }

    #[test]
    fn later_trials_keep_the_exact_selected_input_and_executable() {
        check_later_trials_keep_the_exact_selected_input_and_executable(crate::runtime::Runtime::ActionCart);
    }

    #[atari_test::case]
    fn later_trials_keep_the_exact_selected_input_and_executable_standalone() {
        check_later_trials_keep_the_exact_selected_input_and_executable(crate::runtime::Runtime::Standalone);
    }

    fn check_later_trials_keep_the_exact_selected_input_and_executable(runtime: crate::runtime::Runtime) {
        let ast = crate::parser::parse(
            &crate::lexer::tokenize(
                &include_str!("../../fixtures/runtime/parameter_registers.act")
                    .replace("\r\n", "\n"),
            )
            .unwrap(),
        )
        .unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let nir = crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model),
        ))
        .unwrap();
        let config = super::super::Mir6502Config {
            enable_small_leaf_inlining: false,
            enable_parameter_argument_handoff: true,
            ..super::super::Mir6502Config::optimized()
        };
        for leaf_path in 0..3 {
            let session = super::super::trace::Mir6502Trace::default();
            let trace = session.context();
            let (program, resume) =
                super::super::prepare_program_for_emission(&nir, 0x3000, &config, runtime, &trace)
                    .unwrap();
            let resume = resume.unwrap();
            let baseline =
                super::super::finalize_output(&nir, program, 0x3000, runtime, &trace).unwrap();
            let original_size = baseline.output.bytes.len();
            let mut selected = SelectedPlacement {
                input: Arc::new(resume.core.checkpoint.input.program.clone()),
                executable: baseline,
            };
            if leaf_path != 0 {
                let mut proposal = propose(&selected.input, &selected.executable.program, false, 0x3000).expect("leaf controls qualify");
                // This control must still take the staged path. A rejected
                // later trial must preserve even the earlier removed stores.
                assert!(consolidation::propose(
                    &selected, &proposal, &config, 0x3000, &trace,
                ).is_err());
                if leaf_path == 2 {
                    proposal.routines[0].frame.parameter_homes = Some(vec![]);
                }
                selected = try_proposal(
                    &nir,
                    selected,
                    &resume,
                    proposal,
                    "parameter-homes",
                    &config,
                    0x3000,
                    runtime,
                    &trace,
                );
            }
            assert_eq!(
                selected.executable.output.bytes.len() < original_size,
                leaf_path == 1
            );
            // The accepted leaf input includes its removed absent stores, not
            // just a copied binding table. Exact resumption must reproduce it.
            for trial_kind in 0..3 {
                let expected_input = Arc::clone(&selected.input);
                let expected = selected.executable.clone();
                let mut proposal = (*selected.input).clone();
                if trial_kind == 1 {
                    proposal.routines[0].frame.parameter_homes = Some(vec![]);
                } else if trial_kind == 2 {
                    for i in 0..20 {
                        proposal.routines[0].blocks[0].ops.insert(
                            0,
                            MirOp::Store {
                                dst: MirAddr::Direct(MirMem::Absolute(0x600 + i)),
                                src: MirValue::ConstU8(i as u8),
                                width: MirWidth::Byte,
                            },
                        );
                    }
                }
                let before = session.manifest()["work"]["materializations"]
                    .as_u64()
                    .unwrap();
                let event_start = session.events().len();
                selected = try_proposal(
                    &nir,
                    selected,
                    &resume,
                    proposal,
                    "parameter-argument-handoff",
                    &config,
                    0x3000,
                    runtime,
                    &trace,
                );
                assert!(Arc::ptr_eq(&selected.input, &expected_input));
                assert_eq!(selected.executable.output, expected.output);
                assert_eq!(selected.executable.program, expected.program);
                assert_eq!(selected.executable.costs, expected.costs);
                assert_eq!(selected.executable.memory, expected.memory);
                assert_eq!(selected.executable.trace_snapshot, expected.trace_snapshot);
                let after = session.manifest()["work"]["materializations"]
                    .as_u64()
                    .unwrap();
                assert!(after <= before + 1);
                assert!(
                    !session.events()[event_start..]
                        .iter()
                        .any(|e| e.kind == "attempt-start"
                            && matches!(
                                e.data["stage"].as_str(),
                                Some(
                                    "inlining"
                                        | "loop_motion"
                                        | "comparison_loops"
                                        | "call_predicates"
                                        | "address_values"
                                        | "copy_values"
                                        | "scalar_captures"
                                        | "captured_comparisons"
                                )
                            ))
                );
            }
        }
    }

    #[test]
    fn invalid_and_growing_trials_restore_the_complete_fallback() {
        check_invalid_and_growing_trials_restore_the_complete_fallback(crate::runtime::Runtime::ActionCart);
    }

    #[atari_test::case]
    fn invalid_and_growing_trials_restore_the_complete_fallback_standalone() {
        check_invalid_and_growing_trials_restore_the_complete_fallback(crate::runtime::Runtime::Standalone);
    }

    fn check_invalid_and_growing_trials_restore_the_complete_fallback(runtime: crate::runtime::Runtime) {
        let ast = crate::parser::parse(
            &crate::lexer::tokenize("CARD FUNC Echo(CARD x) RETURN(x)").unwrap(),
        )
        .unwrap();
        let model = crate::semantic::analyze(&ast).unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let config = super::super::Mir6502Config {
            enable_parameter_home_selection: true,
            ..Default::default()
        };
        let trace = super::super::trace::Trace::disabled();
        for invalid in [false, true] {
            let (program, resume) = super::super::prepare_program_for_emission(
                &nir,
                0x3000,
                &config,
                runtime,
                &trace,
            )
            .unwrap();
            let baseline = super::super::finalize_output(
                &nir,
                program,
                0x3000,
                runtime,
                &trace,
            )
            .unwrap();
            let expected = baseline.output.clone();
            let resume = resume.unwrap();
            let mut proposal = resume.core.checkpoint.input.program.clone();
            if invalid {
                proposal.routines[0].frame.parameter_homes = Some(vec![]);
            } else {
                bind(&mut proposal, MirParamHome::Inline);
            }
            let result = try_proposal(
                &nir,
                SelectedPlacement {
                    input: Arc::new(resume.core.checkpoint.input.program.clone()),
                    executable: baseline,
                },
                &resume,
                proposal,
                "parameter-homes",
                &config,
                0x3000,
                runtime,
                &trace,
            );
            assert_eq!(result.executable.output, expected);
        }
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_local_forwarding_survives_rejected_placement() {
    use crate::mir6502::{self as mir, selection::transaction::{Edit, Proposal}};
    use crate::runtime::Runtime::Standalone;
    let source = include_str!("../../docs/benchmarks/6502-selection-and-layout/forward.act")
        .replace("\r\n", "\n");
    let ast = crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
    let model = crate::semantic::analyze_with_options(&ast,crate::semantic::SemanticOptions::modern()).unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast,&model))).unwrap();
    let config = mir::Mir6502Config {
        enable_small_leaf_inlining: false,
        enable_parameter_home_selection: true,
        enable_late_private_store_cleanup: false,
        enable_argument_x_forwarding: true,
        ..mir::Mir6502Config::optimized()
    };
    let session = mir::trace::Mir6502Trace::default();
    let mut trace = session.context();
    trace.planned = true;
    trace.transaction = Some(Default::default());
    let (program, resume) = mir::prepare_program_for_emission(&nir,0x3000,&config,Standalone,&trace).unwrap();
    assert_eq!(session.manifest()["work"]["local_acceptances"], 1);
    let mut reference = mir::finalize_image(&nir, program, 0x3000, Standalone, &trace, mir::FinalImage::Prepared).unwrap();
    let expected = reference.clone().encode(&mir::trace::Trace::disabled(),"control").unwrap();
    let resume = resume.unwrap();
    let input = Arc::new(resume.core.checkpoint.input.program.clone());
    let mut proposal = (*input).clone();
    proposal.routines[0].frame.parameter_homes = Some(vec![]);
    assert!(trace.permit(|| Proposal::new(Edit::Placement,&input,&proposal)));

    let snapshot = reference.trace_snapshot;
    let selected = try_proposal(&nir,
        SelectedPlacement {input: Arc::clone(&input),executable:reference},
        &resume,proposal,"parameter-homes",&config,0x3000,Standalone,&trace);
    assert!(Arc::ptr_eq(&input,&selected.input));
    reference = selected.executable.encode(&trace,"final-artifact").unwrap();
    assert_eq!(reference.output,expected.output);
    assert_eq!(reference.memory,expected.memory);
    assert_eq!(reference.costs,expected.costs);
    assert_eq!(reference.trace_snapshot,snapshot);
    assert!(!trace.may_try(Edit::Rotation));
    assert_eq!(session.manifest()["work"]["plan_layout_solves"],1);
}
