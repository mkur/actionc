//! Collect binding requests against one retained input and its actual expansion.
//! A request carries no authority to change the callee or to allocate a lane.
use super::*;
use crate::mir6502::{Mir6502Config, selection::graph::Calls, trace::Trace};
use std::collections::BTreeMap;

#[cfg_attr(test, derive(PartialEq))]
pub(super) struct Frame {
    pub bindings: Vec<MirParamBinding>,
    pub handoff: Option<MirParamHandoff>,
    pub reserved: Vec<MirFixedZpSlot>,
}

pub(super) struct Requests {
    pub pool: zero_page::Pool,
    pub calls: Calls,
    pub frames: BTreeMap<RoutineId, Frame>,
    pub arithmetic: BTreeMap<RoutineId, crate::mir6502::materialize::arithmetic_homes::scheduled::Plan>,
    pub captures: BTreeMap<RoutineId, super::super::runtime_contracts::CaptureSummary>,
    pub cross: BTreeSet<RoutineId>,
}

impl Requests {
    pub fn collect(
        selected: &SelectedPlacement,
        config: &Mir6502Config,
        shares: &fixed_sharing::Candidates,
        origin: u16,
        trace: &Trace,
    ) -> Self {
        let actual = &selected.executable;
        Self::collect_from(
            &selected.input,
            &actual.program,
            Some(&actual.memory),
            config,
            shares,
            origin,
            trace,
            None,
        )
    }

    pub(super) fn collect_from(
        input: &MirProgram,
        program: &MirProgram,
        memory: Option<&MirPhysicalMemory>,
        config: &Mir6502Config,
        shares: &fixed_sharing::Candidates,
        origin: u16,
        trace: &Trace,
        shared: Option<&Pool>,
    ) -> Self {
        let pool = shared.cloned().unwrap_or_else(|| Pool::collect(input, trace));
        let calls = if trace.callee_first() {
            let handler = crate::mir6502::runtime_contracts::error::installed_handler(
                input, crate::runtime::Runtime::Standalone, origin,
            );
            Calls::collect_with_handler(input, handler)
        } else {
            Calls::collect(input)
        };
        let mut frames = BTreeMap::new();
        let mut arithmetic = BTreeMap::new();
        let mut captures = BTreeMap::new();
        let mut cross = BTreeSet::new();
        if config.enable_parameter_home_selection {
            leaf_requests(
                input,
                program,
                memory,
                config.enable_zp_home_lifetimes,
                origin,
                shares,
                &pool,
                |i, bindings| {
                    frames.insert(
                        input.routines[i].id,
                        Frame {
                            bindings,
                            handoff: None,
                            reserved: vec![],
                        },
                    );
                },
            );
            if config.enable_parameter_argument_handoff {
                handoff::requests(
                    input,
                    Some(program),
                    shares,
                    || &pool,
                    |i, bindings, reserved, contract| {
                        frames.entry(input.routines[i].id).or_insert(Frame {
                            bindings,
                            reserved,
                            handoff: Some(contract),
                        });
                    },
                );
            }
            if config.enable_cross_call_home_selection {
                let addresses = ObjectAddressControl::for_home_placement(input);
                let plan_captures = trace.callee_first();
                #[cfg(test)]
                let plan_captures = plan_captures && !trace.transaction.as_ref().and_then(|tx| tx.homes.as_ref())
                    .is_some_and(|study| study.without_capture_plan);
                for r in &input.routines {
                    if plan_captures
                        && r.frame.abi_parameter_bytes().is_some_and(|n| n > crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES)
                        && let Some(plan) = super::super::runtime_contracts::planned_sargs_capture(input, r)
                    {
                        captures.insert(r.id, plan);
                    }
                    if trace.callee_first()
                        && let Some(plan) = crate::mir6502::materialize::arithmetic_homes::scheduled::Plan::collect(input, r, config)
                    {
                        arithmetic.insert(r.id, plan);
                    }
                    let allowed = admission::check_for_layout(
                        &addresses,
                        r,
                        true,
                        config.enable_zp_home_lifetimes,
                        Some(program),
                        config.acyclic_call_homes_enabled() && config.enable_zp_home_lifetimes,
                        captures.get(&r.id),
                        arithmetic.get(&r.id),
                    );
                    if allowed.is_ok() {
                        cross.insert(r.id);
                    }
                    trace.event("home-request",||serde_json::json!({
                        "routine":r.id.0, "lanes":r.frame.abi_parameter_bytes(),
                        "reserved":r.frame.named_zp_reservations.iter().map(|s|s.0).collect::<Vec<_>>(),
                        "cross":allowed.err().map(|e|e.reason.description()),
                        "frame":frames.get(&r.id).map(|f|format!("{:?}",f.bindings)),
                        "open":calls.open.contains(&r.id),
                    }));
                }
            }
        }
        trace.count("planning_frame_requests", frames.len());
        trace.count("planning_cross_requests", cross.len());
        Self {
            pool,
            calls,
            frames,
            captures,
            arithmetic,
            cross,
        }
    }
}

// Evaluate only the binding-dependent part of the expansion. Final cost,
// call preservation and relocation still belong to the completed image.
pub(super) fn benefit(input: &MirProgram, actual: &MirRoutine, candidate: &MirRoutine, scratch: Option<&[MirFixedZpSlot]>) -> i64 {
    let mut gain = 0;
    for op in actual.blocks.iter().flat_map(|b| &b.ops) {
        let memory = crate::mir6502::analysis::effects::classify_op(op).memory;
        for access in memory.direct_reads.iter().chain(&memory.direct_writes) {
            for offset in 0..access.bytes {
                gain += match candidate.frame.object_lane(&access.base, offset) {
                    Some(MirParamLane::Reg(_)) => 2,
                    Some(MirParamLane::ZeroPage(_)) => 1,
                    None => 0,
                };
            }
        }
    }
    let captures = crate::mir6502::abi::direct_param_capture(candidate).len();
    gain - captures as i64
        - crate::mir6502::materialize::displaced_scratch_bytes(
            input,
            &actual.frame,
            &candidate.frame,
            scratch,
        )
        .len() as i64
}

impl Requests {
    pub fn choose(
        &self,
        input: &MirProgram,
        retained: &MirRoutine,
        actual: &MirRoutine,
        candidate: &mut MirRoutine,
        changed: bool,
        trace: &Trace,
    ) -> bool {
        let Some(request) = self.frames.get(&retained.id) else {
            return changed;
        };
        let mut alternative = retained.clone();
        if let Some(handoff) = &request.handoff {
            alternative.frame.parameter_handoff = Some(handoff.clone());
            alternative.frame.parameter_homes = Some(request.bindings.clone());
            for slot in &request.reserved {
                alternative.frame.reserve_named_lane(*slot);
            }
        } else {
            install_bindings(&mut alternative, request.bindings.clone());
        }
        if *candidate == alternative {
            return true;
        }
        let scratch = self.pool.scratch.as_deref();
        let leaf = benefit(input, actual, &alternative, scratch);
        let cross = benefit(input, actual, candidate, scratch);
        let mut prefer_frame = !changed || leaf > cross;
        if changed && trace.policy == crate::mir6502::selection::planning::Policy::Estimated {
            let frame = price::estimate(input, actual, &alternative, scratch);
            let across = price::estimate(input, actual, candidate, scratch);
            let pressure = if frame == across && frame.unknown == 0 {
                let peak = |r: &MirRoutine| pressure::with_assignment(input, Some(r));
                peak(&alternative).zip(peak(candidate))
            } else {
                None
            };
            if let Some(prediction) = price::prefer(frame, across, pressure) {
                trace.count("procedure_estimated_orders", 1);
                if prefer_frame != prediction {
                    trace.count("procedure_estimated_changes", 1);
                }
                prefer_frame = prediction;
            }
        }
        trace.event("home-conflict", || {
            serde_json::json!({
                "routine":retained.id.0, "frame_estimate":leaf,"cross_estimate":cross,
                "choice":if prefer_frame {"frame"} else {"cross"},
                "has_cross_request":self.cross.contains(&retained.id),
                "users":self.calls.users.get(&retained.id).map_or(0, BTreeSet::len),
            })
        });
        trace.count("planning_home_choices", 1);
        if prefer_frame {
            *candidate = alternative;
        }
        true
    }
}

pub(super) fn joint(
    reference: &SelectedPlacement,
    config: &Mir6502Config,
    core: &Mir6502Config,
    shares: &fixed_sharing::Candidates,
    origin: u16,
    trace: &Trace,
) -> Option<(MirProgram, &'static str)> {
    if !config.enable_parameter_home_selection
        || !config.enable_cross_call_home_selection
        || !core.acyclic_call_homes_enabled()
        || !core.enable_zp_home_lifetimes
        || !shares.is_empty()
        || abi_only::propose(&reference.input, origin).is_some()
    {
        return consolidation::inventory(reference, config, core, shares, origin, trace);
    }
    let actual = &reference.executable;
    let proposal = joint_candidate(
        &reference.input,
        &actual.program,
        Some(&actual.memory),
        config,
        core,
        shares,
        origin,
        trace,
        None,
    );
    let (proposal, stage) = match proposal {
        Some(p) => (p, "cross-call-homes"),
        None => (
            unused::propose(&reference.input)?,
            "unused-parameter-capture",
        ),
    };
    physical::check_entering_homes(reference, &proposal).ok()?;
    Some((proposal, stage))
}

// A candidate carries no authority to install homes. The ordinary path
// checks entering addresses on the finished map before submitting it.
pub(super) fn joint_candidate(
    input: &MirProgram,
    program: &MirProgram,
    memory: Option<&MirPhysicalMemory>,
    config: &Mir6502Config,
    core: &Mir6502Config,
    shares: &fixed_sharing::Candidates,
    origin: u16,
    trace: &Trace,
    shared: Option<&Pool>,
) -> Option<MirProgram> {
    let requests = Requests::collect_from(input, program, memory, config, shares, origin, trace, shared);
    cross_call::assign(input, program, memory, core, origin, trace, Some(&requests)).or_else(|| {
        (!spills::discover_with_pool(program, config.enable_multiple_leaf_call_homes, origin, shared).is_empty())
            .then(|| input.clone())
    })
}

/// The final verifier checks every selected lifetime at the actual entry.
/// Also require the requested frame to survive lowering: changes to scratch
/// numbering are allowed, substituting a different capture is not.
pub(super) fn check_installation(
    input: &MirProgram,
    output: &MirProgram,
    trace: &Trace,
) -> Result<(), Vec<MirDiagnostic>> {
    let by_id: BTreeMap<_, _> = output.routines.iter().map(|r| (r.id, r)).collect();
    let mut changed = vec![];
    for planned in &input.routines {
        if planned.frame.parameter_homes.is_none() && planned.frame.local_homes.is_none() {
            continue;
        }
        if trace.policy.procedures()
            && !trace
                .transaction
                .as_ref()
                .unwrap()
                .reservations
                .borrow()
                .allows(planned)
        {
            return Err(vec![MirDiagnostic::routine(
                &planned.name,
                "home overlaps mandatory reservation",
            )]);
        }
        let expected = &planned.frame;
        if !by_id.get(&planned.id).is_some_and(|r| {
            let actual = &r.frame;
            actual.parameter_homes == expected.parameter_homes
                && actual.local_homes == expected.local_homes
                && actual.parameter_handoff == expected.parameter_handoff
                && expected
                    .named_zp_reservations
                    .iter()
                    .all(|slot| actual.named_zp_reservations.contains(slot))
        }) {
            return Err(vec![MirDiagnostic::routine(
                &planned.name,
                "planned frame did not survive expansion",
            )]);
        }
        changed.push(planned.id);
    }
    let affected = Calls::collect(output).dependents(changed);
    trace.count("placement_verified_routines", affected.len());
    Ok(())
}
