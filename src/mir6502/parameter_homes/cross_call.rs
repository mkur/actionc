//! One bounded proposal for homes across supported native calls. Selected callee facts
//! filter candidates; the resumed executable must establish its own proofs.
use super::*;
use crate::mir6502::analysis::{known_callees::MirKnownMemoryWrites, sites::MirSite};
use std::collections::BTreeMap;
mod chains;
mod expanded;

#[derive(Clone, Copy)]
struct CallFailure {
    reason: &'static str,
    blocker: Option<(RoutineId, MirSite, &'static str)>,
}

impl CallFailure {
    fn summary_blocker(&self, program: &MirProgram) -> Option<serde_json::Value> {
        let (id, site, reason) = self.blocker?;
        let source = program.routines.iter().find(|r| r.id == id)?;
        Some(serde_json::json!({
            "routine": source.name, "routine_id": id.0,
            "site": format!("{site:?}"), "reason": reason,
        }))
    }
}

fn object_name<'a>(routine: &'a MirRoutine, mem: &MirMem) -> Option<&'a str> {
    let (slots, base) = match *mem {
        MirMem::Param { id, .. } => (&routine.frame.params, MirStorageBase::Param(id)),
        MirMem::Local { id, .. } => (&routine.frame.locals, MirStorageBase::Local(id)),
        _ => return None,
    };
    slots.iter().find(|slot| slot.base == base)?.name.as_deref()
}

#[cfg(test)]
pub(super) fn propose(
    input: &MirProgram,
    selected: &MirProgram,
    multiple: bool,
    lifetimes: bool,
    trace: &super::super::trace::Trace,
) -> Option<MirProgram> {
    propose_with_scope(input, selected, multiple, lifetimes, false, trace)
}

#[cfg(test)]
pub(super) fn propose_with_scope(
    input: &MirProgram, selected: &MirProgram, multiple: bool, lifetimes: bool,
    acyclic: bool, trace: &super::super::trace::Trace,
) -> Option<MirProgram> {
    let config = crate::mir6502::Mir6502Config {
        enable_multiple_leaf_call_homes: multiple,
        enable_zp_home_lifetimes: lifetimes,
        enable_acyclic_call_homes: acyclic,
        ..crate::mir6502::Mir6502Config::optimized()
    };
    propose_configured(input, selected, None, &config, 0x3000, trace)
}

// A resumed placement expands canonical captures again *before* terminal
// cleanup. A missing store in the selected image does not free its destination
// for a caller whose value is live across that expansion. Keep this footprint
// local to planning. ABI self-copies and register-only lanes have no store.
pub(super) fn resumed_captures(selected: &MirProgram) -> BTreeMap<RoutineId, BTreeSet<u8>> {
    let mut writes = BTreeMap::<_, BTreeSet<_>>::new();
    for r in &selected.routines {
        if r.abi != MirRoutineAbi::Action || r.frame.parameter_homes.is_none()
            || r.frame.parameter_handoff.is_some()
            || !matches!(r.frame.abi_parameter_bytes(), Some(1..=4))
        {
            continue;
        }
        let Some(entry) = r.blocks.first() else { continue };
        for capture in crate::mir6502::abi::direct_param_capture(r) {
            let MirOp::Store { dst: MirAddr::Direct(mem), .. } = capture else { continue };
            let Some(MirParamLane::ZeroPage(slot)) = r.frame.object_lane(&mem, 0) else { continue };
            if !entry.ops.iter().any(|op| matches!(op,
                MirOp::Store { dst: MirAddr::Direct(m), .. } if *m == mem))
            {
                writes.entry(r.id).or_default().insert(slot.0);
            }
        }
    }
    writes
}

pub(super) fn propose_configured(
    input: &MirProgram, selected: &MirProgram,
    memory: Option<&super::super::analysis::record_bases::MirPhysicalMemory>,
    config: &crate::mir6502::Mir6502Config, origin: u16, trace: &super::super::trace::Trace,
) -> Option<MirProgram> {
    assign(input,selected,memory,config,origin,trace,None)
}

pub(super) fn assign(
    input: &MirProgram, selected: &MirProgram, memory: Option<&MirPhysicalMemory>,
    config: &crate::mir6502::Mir6502Config, origin: u16, trace: &super::super::trace::Trace,
    joint: Option<&inventory::Requests>,
) -> Option<MirProgram> {
    walk(input, selected, memory, config, origin, trace, joint, None)
        .expect("an allocation without a lowering callback cannot fail")
}

pub(in crate::mir6502) struct Schedule<'a> {
    pub program: &'a mut MirProgram,
    pub inline_observed: bool,
    #[cfg(test)]
    pub provisional: Vec<(usize, MirFrame)>,
    pub published: &'a mut crate::mir6502::selection::interface::compiled::Published,
    pub compile: &'a mut dyn FnMut(&mut MirProgram,usize,Option<&crate::mir6502::materialize::arithmetic_homes::scheduled::Plan>) -> Result<(),Vec<MirDiagnostic>>,
}

pub(super) fn walk(
    input: &MirProgram, selected: &MirProgram, memory: Option<&MirPhysicalMemory>,
    config: &crate::mir6502::Mir6502Config, origin: u16, trace: &super::super::trace::Trace,
    joint: Option<&inventory::Requests>, mut schedule: Option<&mut Schedule<'_>>,
) -> Result<Option<MirProgram>,Vec<MirDiagnostic>> {
    let multiple = config.enable_multiple_leaf_call_homes;
    let lifetimes = config.enable_zp_home_lifetimes;
    let acyclic = config.acyclic_call_homes_enabled();
    let addresses = ObjectAddressControl::for_home_placement(input);
    let separate_pool;
    let pool = match joint {
        Some(requests) => &requests.pool,
        None => {
            separate_pool = zero_page::Pool::collect(input, trace);
            &separate_pool
        }
    };
    // Bindings and source exposure belong to the retained input. Only call
    // enumeration and site-based analyses use the expanded planning routine.
    let mut views = BTreeMap::new();
    let arithmetic = |id| joint.and_then(|requests| requests.arithmetic.get(&id));
    if lifetimes && config.select_runtime_helpers {
        let layout = std::cell::LazyCell::new(|| super::super::materialize::MaterializeLayout::new(input, origin));
        for actual in &selected.routines {
            if arithmetic(actual.id).is_some() { continue; }
            let Some(retained) = input.routines.iter().find(|r| r.id == actual.id) else { continue };
            if let Some(plan) = super::super::materialize::arithmetic_homes::plan(retained, actual, selected, config, &layout) {
                views.insert(retained.id, plan);
            }
        }
    }
    let unproven = indirect_subtraction::unproven(selected, memory);
    let candidates: Vec<_> = input
        .routines
        .iter()
        .enumerate()
        .filter_map(|(index, retained)| {
            let routine = views.get(&retained.id).map_or(retained, |plan| &plan.routine);
            let capture = schedule.as_ref().and(joint).and_then(|requests| requests.captures.get(&routine.id));
            if let Err(rejection) = admission::check_for_layout(&addresses, routine, true, lifetimes,
                lifetimes.then_some(selected), acyclic && lifetimes, capture, arithmetic(routine.id)) {
                if trace.enabled() && routine.blocks.iter().flat_map(|b| &b.ops)
                    .any(|op| matches!(op, MirOp::Call { .. } | MirOp::RuntimeHelper { .. }))
                {
                    trace.event("cross-call-ineligible", || serde_json::json!({
                        "routine": routine.name,
                        "reason": rejection.reason.description(),
                        "site": rejection.site.map(|site| format!("{site:?}")),
                        "operation": rejection.site.and_then(|site| match site {
                            MirSite::Op { block, op_index } => routine.blocks.iter().find(|b| b.id == block)
                                .and_then(|b| b.ops.get(op_index)).map(|op| format!("{op:?}")),
                            _ => None,
                        }),
                        "indirect_writes": routine.blocks.iter().flat_map(|b| &b.ops)
                            .any(|op| super::super::analysis::effects::classify_op(op).memory.indirect_writes),
                        "machine_blocks": routine.blocks.iter().flat_map(|b| &b.ops)
                            .any(|op| matches!(op, MirOp::MachineBlock { .. })),
                    }));
                }
                return None;
            }
            if unproven.contains(&routine.id)
                || (schedule.is_some()
                    && super::super::materialize::may_fuse_absolute_word_sub(input, routine))
            {
                trace.event("cross-call-ineligible", || serde_json::json!({
                    "routine": routine.name, "reason": "unproven indirect subtraction destination",
                }));
                return None;
            }
            let calls: Vec<_> = routine
                .blocks
                .iter()
                .flat_map(|b| b.ops.iter().enumerate().filter_map(|(op_index, op)| {
                    let site = MirSite::Op { block: b.id, op_index };
                    (matches!(op, MirOp::Call { .. } | MirOp::RuntimeHelper { .. })
                        || arithmetic(routine.id).and_then(|p| p.call(site)).is_some())
                        .then(|| (site, op, &b.ops[..op_index]))
                }))
                .collect();
            let default_leaf = acyclic && lifetimes && calls.is_empty();
            if !default_leaf && (calls.is_empty() || (!multiple && calls.len() != 1)) { return None; }
            if let Some(observation) = &pool.missing
                && physical::needs_observation_proof(input, retained)
            {
                trace.event("cross-call-ineligible", || serde_json::json!({
                    "routine": routine.name, "reason": "unresolved explicit observation",
                    "observation": observation,
                }));
                return None;
            }
            Some((index, routine, calls))
        })
        .collect();
    if candidates.is_empty() && schedule.is_none() {
        let mut proposal = None;
        // A dedicated home would change the program-wide reservations after
    // scratch was assigned. Keep existing persistent storage on this path.
    if pool.scratch.is_none() && acyclic && lifetimes { persistent::propose(input, selected, &addresses, &mut proposal, trace); }
        return Ok(proposal);
    }
    let chains = acyclic.then(|| chains::CallChains::new(input, selected));
    let order = if schedule.is_some() {
        joint.unwrap().calls.components.iter().flatten().copied().collect()
    } else { chains.as_ref().map(|c| c.order.clone())
        .unwrap_or_else(|| candidates.iter().map(|(_, r, _)| r.id).collect()) };
    let candidates: BTreeMap<_, _> = candidates.into_iter().map(|c| (c.1.id, c)).collect();
    let mut planned = resumed_captures(selected);
    if pool.scratch.is_some() {
        // Seed even ineligible vertices before propagating their descendants.
        // Calls that disappear during lowering can reappear when we bind homes.
        for r in &selected.routines {
            planned.entry(r.id).or_default().extend(zero_page::scratch_bytes(r));
        }
    }
    // Test-only replay can change the callee answers while retaining the
    // exact caller operations, requests, call sites and liveness.
    #[cfg(test)]
    let effects = trace.transaction.as_ref().and_then(|tx| tx.homes.as_ref())
        .and_then(|capture| capture.lowered.get()).unwrap_or(selected);
    #[cfg(not(test))]
    let effects = selected;
    let mut batch = schedule.is_none().then(|| if acyclic {
        ResidenceCalls::at_origin(effects, MirCalleeEntryStage::ActualEntry, origin)
    } else {
        ResidenceCalls::new(selected, MirCalleeEntryStage::ActualEntry)
    });
    let mut proposal = None;
    let scheduled = schedule.is_some();
    let choose = |id, short: bool, facts: &mut ResidenceCalls<'_>, planned: &mut BTreeMap<RoutineId,BTreeSet<u8>>| -> Option<(usize,MirRoutine)> {
        let fixed = facts.fixed_storage();
        // Propagate through inline/otherwise ineligible middle routines too.
        if let Some(chains) = &chains {
            let inherited = chains.inherited(id, &planned);
            planned.entry(id).or_default().extend(inherited);
        }
        let &(index, routine, ref calls) = candidates.get(&id)?;
        let logical = if lifetimes {
            Some(logical::LogicalHomes::new(routine)?)
        } else { None };
        let mut call_writes = Vec::new();
        let mut fixed_inputs = BTreeSet::new();
        // Retained and selected call sites have separate liveness, but both
        // must see the same bottom-up plan for a callee's physical writes.
        let pool_writes = |call: &MirOp, writes: MirKnownMemoryWrites| {
            let mut bytes: BTreeSet<_> = zero_page::pool_bytes()
                .filter(|slot| !writes.preserves_private_fixed_byte(MirFixedZpSlot(*slot), &fixed))
                .collect();
            if let Some(chains) = &chains
                && matches!(call, MirOp::Call { .. })
                && MirAtariFppService::from_canonical_call(call).is_none()
                && super::super::runtime_contracts::library_invocation(selected, call).is_none()
                && super::super::runtime_contracts::error::entry(selected, call).is_none()
                && !super::super::runtime_contracts::library::has_cio_entry(selected, call)
                && !super::super::runtime_contracts::library::requires_argument_proof(selected, call)
            {
                let MirOp::Call { target: MirCallTarget::Routine(target), .. } = call else {
                    return Err("unknown planning dependency");
                };
                if !chains.supports(*target) { return Err("recursive or missing retained call dependency"); }
                if let Some(subtree) = planned.get(target) { bytes.extend(subtree); }
            } else if chains.is_none()
                && let MirOp::Call { target: MirCallTarget::Routine(target), .. } = call
                && let Some(captures) = planned.get(target)
            {
                bytes.extend(captures);
            }
            Ok(bytes)
        };
        let conflicts = |facts: &mut ResidenceCalls<'_>, caller: &MirRoutine, site, call: &MirOp| {
            facts.home_writes_at(caller, site, call)
                .map_err(|reason| CallFailure {
                    reason,
                    blocker: if trace.enabled() { facts.write_blocker(call) } else { None },
                })
                .and_then(|writes| pool_writes(call, writes)
                    .map_err(|reason| CallFailure { reason, blocker: None }))
        };
        for (call_index, (site, call, before)) in calls.iter().enumerate() {
            if let Some(helper) = arithmetic(id).and_then(|p| p.call(*site)) {
                fixed_inputs.extend(&helper.setup);
                call_writes.push((*site, *call, Ok(helper.writes.clone()), helper.results.clone()));
                continue;
            }
            // Wide calls always write the fixed tail. Reserve A0..A2 as
            // staging too unless the scheduled caller loads A/X/Y directly.
            if trace.ordered() && let MirOp::Call { args, .. } = call {
                let bytes = args.iter().map(|a| crate::mir6502::abi::action_arg_width_bytes(a.width)).sum::<u16>();
                if bytes > 3 {
                    let direct = scheduled
                        && super::super::materialize::direct_action_call_setup(before, call);
                    let start = if direct { 3 } else { 0 };
                    fixed_inputs.extend((start..bytes).filter_map(|i| u8::try_from(0xa0 + i).ok()));
                }
            }
            if lifetimes {
                match facts.inputs_at(routine, *site, call) {
                    Ok(inputs) => fixed_inputs.extend(inputs),
                    Err(reason) => {
                        trace.event("cross-call-candidate", || serde_json::json!({
                            "routine": routine.name, "reason": reason,
                            "entry": facts.entry_description(call),
                            "call_count": calls.len(), "call_index": call_index,
                        }));
                        return None;
                    }
                }
            }
            // Candidate objects are checked individually below by the existing
            // ownership-aware binding selectors. Explicit ranges remain here.
            let writes = conflicts(facts, routine, *site, call);
            if acyclic && trace.enabled() {
                match &writes {
                    Err(failure) => {
                        trace.event("cross-call-dependency", || serde_json::json!({
                            "routine": routine.name, "site": format!("{site:?}"),
                            "callee": call_name(selected, call), "reason": failure.reason,
                            "summary_blocker": failure.summary_blocker(selected),
                            "entry": facts.entry_description(call),
                        }));
                    }
                    Ok(bytes) if SARGS_HOME_POOL.clone().all(|byte| bytes.contains(&byte)) => {
                        trace.event("cross-call-footprint", || serde_json::json!({
                            "routine": routine.name, "site": format!("{site:?}"),
                            "callee": call_name(selected, call),
                            "entry": facts.entry_description(call),
                            "sargs_pool_writes": SARGS_HOME_POOL.collect::<Vec<_>>(),
                        }));
                    }
                    Ok(_) => {}
                }
            }
            if !lifetimes && let Err(failure) = writes {
                trace.event("cross-call-candidate", || serde_json::json!({
                    "routine": routine.name, "reason": failure.reason,
                    "call_count": calls.len(), "call_index": call_index,
                }));
                return None;
            }
            let results: BTreeSet<_> = if matches!(call, MirOp::RuntimeHelper { .. }) {
                // Admission checked this retained operation against the selected
                // implementation. Candidate evidence is rebuilt after expansion.
                super::super::runtime_contracts::helper_invocation(selected,call)
                    .expect("admitted helper contract").definitions.into_iter().filter_map(|m| match m {
                        MirMem::FixedZeroPage(s) => Some(s.0), _ => None,
                    }).collect()
            } else {
                super::super::analysis::home_liveness::call_return_home_uses(input,call)
                    .iter().filter_map(|h| match h {
                        super::super::analysis::effects::MirHomeByte::FixedZeroPage(s) => Some(s.0), _ => None,
                    }).collect()
            };
            call_writes.push((*site, *call, writes, results));
        }
        let retained = &input.routines[index];
        let actual = selected.routines.iter().find(|r| r.id == id)?;
        let expanded = std::cell::LazyCell::new(|| expanded::ExpandedConflicts::new(actual, facts, arithmetic(id), conflicts));
        let forbidden = |mem: &MirMem, width: u16| {
            if !addresses.compiler_controls_address(routine.id, mem) { return None; }
            let mut forbidden = fixed_inputs.clone();
            if let Some(plan) = views.get(&id) {
                forbidden.extend(&plan.setup_writes);
            }
            // Only a trace needs more than the first failure. Reuse the
            // retained call facts and liveness without forcing expanded analysis.
            let mut blocked = Vec::new();
            for (site, call, writes, results) in &call_writes {
                let crosses = (0..width).any(|offset| {
                    let lane = match *mem {
                        MirMem::Param { id, .. } => MirMem::Param { id, offset },
                        MirMem::Local { id, .. } => MirMem::Local { id, offset },
                        _ => return true,
                    };
                    logical.as_ref().is_none_or(|l| l.live_after(&lane, *site) != Some(false))
                });
                if !crosses {
                    // Reusing a return slot needs an explicit value handoff:
                    // later physical result reads are not reads of this object.
                    // Keep that separate from ordinary lifetime-based sharing.
                    forbidden.extend(results);
                    continue;
                }
                match writes {
                    Ok(writes) => forbidden.extend(writes),
                    Err(_) if !trace.enabled() => return None,
                    Err(failure) => blocked.push((*site, *call, *failure)),
                }
            }
            if let Some(((site, call, failure), others)) = blocked.split_first() {
                trace.event("cross-call-home-ineligible", || serde_json::json!({
                    "routine": routine.name, "routine_id": id.0, "home": format!("{mem:?}"),
                    "object": object_name(retained, mem), "bytes": width,
                    "site": format!("{site:?}"), "callee": call_name(selected, call),
                    "reason": failure.reason, "summary_blocker": failure.summary_blocker(selected),
                    "other_blockers": others.iter().map(|(site, call, failure)| serde_json::json!({
                        "site": format!("{site:?}"), "callee": call_name(selected, call),
                        "reason": failure.reason, "summary_blocker": failure.summary_blocker(selected),
                    })).collect::<Vec<_>>(),
                    "excluded_pool_bytes": zero_page::pool_bytes()
                        .filter(|byte| forbidden.contains(byte)).collect::<Vec<_>>(),
                }));
                return None;
            }
            if acyclic && lifetimes {
                let result = match &*expanded {
                    Ok(evidence) => evidence.exclude(mem, width, &mut forbidden)
                        .map_err(|(site, failure)| (Some(site), failure)),
                    Err(why) => Err((None, CallFailure { reason: why, blocker: None })),
                };
                if let Err((site, failure)) = result {
                    trace.event("cross-call-home-ineligible", || serde_json::json!({
                        "routine": routine.name, "routine_id": id.0, "home": format!("{mem:?}"),
                        "object": object_name(retained, mem), "bytes": width,
                        "expanded_site": format!("{site:?}"), "reason": failure.reason,
                        "summary_blocker": failure.summary_blocker(selected),
                        "callee": site.and_then(|site| match site {
                            MirSite::Op { block, op_index } => actual.blocks.iter().find(|b| b.id == block)
                                .and_then(|b| b.ops.get(op_index)).and_then(|op| call_name(selected, op)),
                            _ => None,
                        }),
                    }));
                    return None;
                }
            }
            Some(forbidden)
        };
        let mut candidate = retained.clone();
        let reference;
        let pool = if !lifetimes && physical::needs_observation_proof(input, retained) {
            reference = zero_page::Pool::routine_only(input, retained);
            &reference
        } else { pool };
        let forwarded = short && direct::forward(&mut candidate);
        let mut changed = (acyclic && lifetimes && zero_page::allocate(pool, &mut candidate,
            actual, &addresses, &forbidden, trace)) || forwarded;
        if !(acyclic && lifetimes) && candidate.frame.parameter_homes.is_none()
            && let Some(bindings) = zero_page::bindings_avoiding(pool, &candidate, actual, &forbidden, &addresses, &BTreeSet::new())
        {
            install_bindings(&mut candidate, bindings);
            changed = true;
        }
        if !(acyclic && lifetimes) && candidate.frame.local_homes.is_none() && let Some(bindings) = zero_page::local_bindings(pool, &candidate, &forbidden, &addresses) {
            candidate.frame.local_homes = Some(bindings);
            for (_, slot) in candidate.frame.resident_bytes() {
                candidate.frame.reserve_named_lane(slot);
            }
            changed = true;
        }
        if let Some(requests)=joint {
            changed = requests.choose(input, retained, actual, &mut candidate, changed, trace);
        }
        if changed {
            trace.event("cross-call-candidate", || serde_json::json!({
                "routine": routine.name, "bindings": format!("{:?}", candidate.frame.parameter_homes),
                "local_bindings": format!("{:?}", candidate.frame.local_homes),
                "call_count": calls.len(),
            }));
            if acyclic && !scheduled && let Some(bytes) = planned.get_mut(&id) {
                facts.plan_writer_homes(actual, &candidate);
                bytes.extend(candidate.frame.resident_bytes().iter().map(|(_, slot)| slot.0));
                let displaced = super::super::materialize::displaced_scratch_bytes(input, &actual.frame, &candidate.frame, pool.scratch.as_deref());
                bytes.extend(&displaced);
                trace.event("cross-call-planned-subtree", || serde_json::json!({
                    "routine": routine.name, "routine_id": id.0, "resident_bytes": bytes, "replacement_scratch": displaced,
                }));
            }
            return Some((index,candidate));
        }
        None
    };
    let indices = scheduled.then(|| input.routines.iter().enumerate()
        .map(|(i,r)|(r.id,i)).collect::<BTreeMap<_,_>>());
    for id in order {
        if let Some(s) = &mut schedule && candidates.contains_key(&id) {
            for &callee in &joint.unwrap().calls.callees[&id] {
                s.published.require(s.program, callee, trace);
            }
        }
        let direct = indices.as_ref().is_some_and(|indices|
            direct::eligible(&addresses, &input.routines[indices[&id]]));
        let choice = match &schedule {
            None => choose(id,false,batch.as_mut().unwrap(),&mut planned),
            Some(s) => {
                let mut facts = ResidenceCalls::compiled(s.program, s.published, origin);
                choose(id, direct, &mut facts, &mut planned)
            }
        };
        let placed = choice.is_some();
        if let Some((index, candidate)) = choice {
            proposal.get_or_insert_with(|| input.clone()).routines[index] = candidate;
        }
        if let Some(s) = &mut schedule {
            let index = indices.as_ref().unwrap()[&id];
            // A routine can decline ZP placement and still have a private
            // unused argument. Bind the same frame for lowering and replay.
            let omitted = if s.inline_observed {
                0
            } else {
                unused::elide(input, index, || &addresses, &mut proposal)
            };
            if placed || omitted != 0 {
                let expected = &proposal.as_ref().unwrap().routines[index].frame;
                s.program.routines[index].frame.clone_from(expected);
            }
            if omitted != 0 {
                trace.count("scheduled_unused_captures", omitted);
            }
            trace.count("callee_first_bindings",1);
            let frame = &s.program.routines[index].frame;
            let installed = frame.parameter_homes.is_some() || frame.local_homes.is_some();
            let plan = arithmetic(id);
            (s.compile)(s.program,index,plan)?;
            if direct && installed && let Some(candidate) = &mut proposal {
                let expected = &mut candidate.routines[index].frame;
                #[cfg(test)]
                s.provisional.push((index, expected.clone()));
                direct::elide(&mut s.program.routines[index], Some(expected), trace);
            }
            let matches = plan.is_some_and(|p| p.matches(s.program, &s.program.routines[index], false));
            if matches {
                arithmetic(id).unwrap().count(trace);
                s.published.exits.pending.entry(id).or_default().arithmetic = true;
            } else if installed && plan.is_some() {
                return Err(vec![MirDiagnostic::routine(&s.program.routines[index].name,
                    "lowered arithmetic differs from storage plan")]);
            }
            if let Some(expected) = joint.and_then(|requests| requests.captures.get(&id))
                && initial::matches_pending(s.program, &s.program.routines[index], expected)
            {
                trace.count("scheduled_sargs_entries", 1);
                s.published.exits.pending.entry(id).or_default().capture = true;
            }
            if !matches && trace.counting() {
                let unresolved = s.program.routines[index].blocks.iter().flat_map(|b| &b.ops)
                    .filter(|op| matches!(op, MirOp::RuntimeHelper { .. })).count();
                trace.count("scheduled_unmatched_calls", unresolved);
            }
            let r = &s.program.routines[index];
            let remaining_spills = s.published.queue(s.program, index, trace);
            let bytes = planned.entry(id).or_default();
            // The scheduled body has real scratch locations and a finalized
            // capture. Add those to inherited bytes, never subtract from a
            // subtree where a descendant might need the same lane.
            bytes.extend(r.frame.resident_bytes().iter().map(|(_, slot)| slot.0));
            bytes.extend(zero_page::scratch_bytes(r));
            // Only branch-exclusive slots can leave this body's spill budget.
            // Descendants and assigned scratch above keep their own reservations.
            let scratch = super::super::materialize::spill_reservations(
                &r.frame, pool.scratch.as_deref().unwrap_or_default(), remaining_spills,
            );
            bytes.extend(scratch);
            if installed {
                trace.event("cross-call-planned-subtree", || serde_json::json!({
                    "routine": r.name, "routine_id": id.0, "resident_bytes": bytes,
                    "provisional_spills": r.frame.spills.len(), "remaining_spills": remaining_spills,
                    "replacement_scratch": zero_page::scratch_bytes(r).collect::<Vec<_>>(),
                }));
            }
        }
    }
    if let Some(s) = schedule {
        s.published.finish(s.program, trace);
    }
    // A dedicated home would change the program-wide reservations after
    // scratch was assigned. Keep existing persistent storage on this path.
    if pool.scratch.is_none() && acyclic && lifetimes { persistent::propose(input, selected, &addresses, &mut proposal, trace); }
    Ok(proposal)
}

fn call_name(program: &MirProgram, call: &MirOp) -> Option<String> {
    match call {
        MirOp::Call { target: MirCallTarget::Routine(id), .. } =>
            program.routines.iter().find(|r| r.id == *id).map(|r| r.name.clone()),
        MirOp::Call { target, .. } => Some(format!("{target:?}")),
        MirOp::RuntimeHelper { helper, .. } => Some(format!("{helper:?}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
