//! Collect binding requests against one retained input and its actual expansion.
//! A request carries no authority to change the callee or to allocate a lane.
use super::*;
use crate::mir6502::{Mir6502Config, selection::graph::Calls, trace::Trace};
use std::collections::BTreeMap;

pub(super) struct Frame {
    pub bindings: Vec<MirParamBinding>,
    pub handoff: Option<MirParamHandoff>,
    pub reserved: Vec<MirFixedZpSlot>,
}

pub(super) struct Requests {
    pub calls: Calls,
    pub frames: BTreeMap<RoutineId, Frame>,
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
        let input = &selected.input;
        let actual = &selected.executable;
        let calls = Calls::collect(input);
        let mut frames = BTreeMap::new();
        let mut cross = BTreeSet::new();
        if config.enable_parameter_home_selection {
            leaf_requests(
                input,
                &actual.program,
                Some(&actual.memory),
                config.enable_zp_home_lifetimes,
                origin,
                shares,
                trace,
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
                    Some(&actual.program),
                    shares,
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
                for r in &input.routines {
                    let allowed = admission::check_for_layout(
                        &addresses,
                        r,
                        true,
                        config.enable_zp_home_lifetimes,
                        Some(&actual.program),
                        config.acyclic_call_homes_enabled() && config.enable_zp_home_lifetimes,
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
            calls,
            frames,
            cross,
        }
    }
}
