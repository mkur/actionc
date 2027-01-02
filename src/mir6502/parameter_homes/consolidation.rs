//! Decide whether the cross-call planner already covered the leaf choices.
//! Both proposals must come from the same unmodified selection.
use super::*;
use crate::mir6502::{Mir6502Config, trace::Trace};
use std::collections::BTreeMap;

pub(super) fn propose(
    selected: &SelectedPlacement,
    leaf: &MirProgram,
    config: &Mir6502Config,
    origin: u16,
    trace: &Trace,
) -> Result<MirProgram, &'static str> {
    if !config.acyclic_call_homes_enabled() {
        return Err("acyclic-disabled");
    }
    // Either state could reach the intervening stages in the staged selector.
    for input in [&*selected.input, leaf] {
        if config.enable_parameter_argument_handoff && handoff::possible(input) {
            return Err("possible-handoff");
        }
        if abi_only::propose(input, origin).is_some() {
            return Err("abi-only-capture");
        }
    }

    let discovery = trace.child("placement-discovery", "coverage");
    let combined = cross_call::propose_configured(
        &selected.input,
        &selected.executable.program,
        Some(&selected.executable.memory),
        config,
        origin,
        &discovery,
    );
    let result = combined
        .ok_or("no-cross-call-bindings")
        .and_then(|proposal| {
            covers(&selected.input, leaf, &proposal)?;
            physical::check_entering_homes(selected, &proposal)
                .map_err(|_| "entering-layout-conflict")?;
            Ok(proposal)
        });
    discovery.finish_attempt(
        "placement-discovery",
        None,
        if result.is_ok() {
            "covered"
        } else {
            "discarded"
        },
    );
    result
}

fn covers(
    input: &MirProgram,
    leaf: &MirProgram,
    combined: &MirProgram,
) -> Result<(), &'static str> {
    fn index(program: &MirProgram) -> BTreeMap<RoutineId, &MirRoutine> {
        program.routines.iter().map(|r| (r.id, r)).collect()
    }
    let leaves = index(leaf);
    let all = index(combined);
    let count = input.routines.len();
    if leaves.len() != count
        || all.len() != count
        || leaf.routines.len() != count
        || combined.routines.len() != count
    {
        return Err("routine-inventory");
    }
    let mut additional = false;
    let mut covered = false;
    for original in &input.routines {
        let early = leaves.get(&original.id).ok_or("routine-inventory")?;
        let later = all.get(&original.id).ok_or("routine-inventory")?;
        if *early != original {
            // Include entry capture, removed stores and reservations. Matching
            // occupied bytes alone says nothing about the identity of a lane.
            if early != later {
                return Err("leaf-mismatch");
            }
            covered = true;
        } else if original.frame.parameter_homes != later.frame.parameter_homes
            || original.frame.local_homes != later.frame.local_homes
        {
            additional = true;
        }
    }
    if !covered {
        return Err("no-leaf-bindings");
    }
    if !additional {
        return Err("no-additional-bindings");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{self as mir, trace::Mir6502Trace};
    use crate::runtime::Runtime;

    const PAIR: &str = "BYTE FUNC Scan(BYTE POINTER p,q BYTE k) p==+1 q==+1 RETURN(p^+q^+k)
        CARD FUNC Hold(CARD keep) Scan(1536,1600,1) RETURN(keep+1)
        PROC Main() Hold(1) RETURN";
    const ORIGIN: u16 = 0x41c7;

    fn setup(
        source: &str,
        config: &Mir6502Config,
    ) -> (crate::nir::NirProgram, SelectedPlacement, Resume) {
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let trace = Trace::disabled();
        let (program, resume) =
            mir::prepare_program_for_emission(&nir, ORIGIN, config, Runtime::ActionCart, &trace)
                .unwrap();
        let resume = resume.unwrap();
        let executable =
            mir::finalize_output(&nir, program, ORIGIN, Runtime::ActionCart, &trace).unwrap();
        let input = Arc::new(resume.core.checkpoint.input.program.clone());
        (nir, SelectedPlacement { input, executable }, resume)
    }

    fn config() -> Mir6502Config {
        Mir6502Config {
            enable_small_leaf_inlining: false,
            enable_placement_consolidation: true,
            enable_multiple_leaf_call_homes: false,
            ..Mir6502Config::optimized()
        }
    }

    fn leaf(selected: &SelectedPlacement) -> MirProgram {
        propose_with_layout(
            &selected.input,
            &selected.executable.program,
            Some(&selected.executable.memory),
            true,
            ORIGIN,
            &Default::default(),
            &crate::mir6502::trace::Trace::disabled(),
        )
        .unwrap()
    }

    #[test]
    fn coverage_requires_the_exact_leaf_and_an_additional_binding() {
        let config = config();
        let (_, selected, _) = setup(PAIR, &config);
        let leaf = leaf(&selected);
        let session = Mir6502Trace::default();
        let mut both = propose(&selected, &leaf, &config, ORIGIN, &session.context()).unwrap();
        for counter in [
            "materializations",
            "parameter_home_trials",
            "cross_call_home_trials",
            "emission_invocations",
        ] {
            assert!(session.manifest()["work"][counter].is_null());
        }
        let input = &selected.input;
        assert_eq!(covers(input, &leaf, &leaf), Err("no-additional-bindings"));
        assert_eq!(covers(input, input, &both), Err("no-leaf-bindings"));
        both.routines.reverse();
        assert_eq!(covers(input, &leaf, &both), Ok(()));
        let id = leaf.routines[0].id;
        assert_ne!(input.routines[0], leaf.routines[0]);
        for change in 0..7 {
            let mut other = both.clone();
            let r = other.routines.iter_mut().find(|r| r.id == id).unwrap();
            let binding = &mut r.frame.parameter_homes.as_mut().unwrap()[0];
            match change {
                0 => binding.home = MirParamHome::Absent,
                1 => binding.home = MirParamHome::Registers(vec![MirReg::X, MirReg::Y]),
                2 => {
                    let bindings = r.frame.parameter_homes.as_mut().unwrap();
                    let first = bindings[0].param;
                    bindings[0].param = bindings[1].param;
                    bindings[1].param = first;
                }
                3 => r.frame.params[0].storage_size = 1,
                4 => r.frame.named_zp_reservations.clear(),
                5 => r.blocks[0].ops.push(MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Param {
                        id: binding.param,
                        offset: 0,
                    }),
                    src: MirValue::ConstU8(0),
                    width: MirWidth::Byte,
                }),
                _ => binding.home = MirParamHome::ZeroPage(MirFixedZpSlot(0x55)),
            }
            assert_eq!(
                covers(input, &leaf, &other),
                Err("leaf-mismatch"),
                "change {change}"
            );
        }
        both.routines.pop();
        assert_eq!(covers(input, &leaf, &both), Err("routine-inventory"));
    }

    #[test]
    fn different_pointer_pair_requires_staging() {
        let config = config();
        let (_, selected, _) = setup(
            "CARD FUNC Scan(BYTE POINTER p) WHILE p^ DO p==+1 OD RETURN(p)
             CARD FUNC Hold(CARD keep) Scan(1536) RETURN(keep+1)
             PROC Main() Hold(1) RETURN",
            &config,
        );
        assert_eq!(
            propose(
                &selected,
                &leaf(&selected),
                &config,
                ORIGIN,
                &Trace::disabled()
            )
            .err(),
            Some("leaf-mismatch")
        );
    }

    #[test]
    fn intervening_proposals_and_disabled_gates_require_staging() {
        let mut config = config();
        for (extra, reason) in [
            (
                "PROC Capture=*(BYTE a,b) [$85 $A0 $86 $A1] RETURN",
                "abi-only-capture",
            ),
            (
                "PROC Save(CARD v) CARD m=$600 m=v RETURN PROC Pass(CARD v) Save(v) RETURN",
                "possible-handoff",
            ),
        ] {
            let (_, selected, _) = setup(&format!("{PAIR}\n{extra}\nPROC Entry() RETURN"), &config);
            assert_eq!(
                propose(
                    &selected,
                    &leaf(&selected),
                    &config,
                    ORIGIN,
                    &Trace::disabled()
                )
                .err(),
                Some(reason)
            );
        }
        let (_, selected, _) = setup(PAIR, &config);
        config.enable_zp_home_lifetimes = false;
        assert_eq!(
            propose(
                &selected,
                &leaf(&selected),
                &config,
                ORIGIN,
                &Trace::disabled()
            )
            .err(),
            Some("acyclic-disabled")
        );
    }

    #[test]
    fn covered_pair_spends_only_one_continuation() {
        let config = config();
        let (nir, selected, resume) = setup(PAIR, &config);
        let session = Mir6502Trace::default();
        let before = selected.executable.output.bytes.len();
        let output = select_placements(
            &nir,
            selected,
            &resume,
            &config,
            ORIGIN,
            Runtime::ActionCart,
            &session.context(),
            None,
        );
        let work = &session.manifest()["work"];
        for key in [
            "materializations",
            "parameter_home_trials",
            "cross_call_home_trials",
        ] {
            assert_eq!(work[key], 1, "{work}");
        }
        let events = session.events();
        assert!(
            events
                .iter()
                .any(|e| e.kind == "placement-consolidation" && e.data["eligible"] == true)
        );
        assert!(!events.iter().any(|e| e.kind == "parameter-home-result"));
        let result = events
            .iter()
            .find(|e| e.kind == "cross-call-home-result")
            .unwrap();
        assert!(
            output.executable.output.bytes.len() < before,
            "{:?}",
            result.data
        );
        assert_ne!(*output.input, resume.core.checkpoint.input.program);
    }

    #[atari_test::case]
    fn provider_replay_rejects_a_lost_block_binding_in_either_image() {
        let config = config();
        let runtime = Runtime::Standalone;
        let trace = Trace::disabled();
        let source = "PROC Copy(BYTE POINTER dst,src)
            BYTE i FOR i=0 TO 6 DO dst(i)=src(i) OD RETURN
            PROC Other() MoveBlock($990,$980,3) RETURN
            PROC Main() Copy($9FE,$DFE) Other() RETURN";
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model = crate::semantic::analyze(&ast).unwrap();
        let nir = crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model),
        ))
        .unwrap();
        let (program, resume) =
            mir::prepare_program_for_emission(&nir, ORIGIN, &config, runtime, &trace).unwrap();
        let resume = resume.unwrap();
        let selected = SelectedPlacement {
            input: Arc::new(resume.core.checkpoint.input.program.clone()),
            executable: mir::finalize_output(&nir, program, ORIGIN, runtime, &trace).unwrap(),
        };
        let input = leaf(&selected);
        let candidate = mir::preparation::resume_output(
            &nir,
            &resume,
            input.clone(),
            &config,
            ORIGIN,
            runtime,
            &trace,
            None,
        )
        .unwrap();
        assert!(candidate.improves(&selected.executable));
        physical::verify_relocation(&selected.executable, &candidate, &selected.input, &input)
            .unwrap();
        for index in 0..4 {
            let mut old = selected.executable.clone();
            let mut new = candidate.clone();
            let mut before = (*selected.input).clone();
            let mut after = input.clone();
            let p = match index {
                0 => &mut old.program,
                1 => &mut new.program,
                2 => &mut before,
                _ => &mut after,
            };
            let binding = p
                .routines
                .iter_mut()
                .flat_map(|r| &mut r.blocks)
                .flat_map(|b| &mut b.ops)
                .find_map(|op| match op {
                    MirOp::Call { abi, .. } if abi.library.is_some() => abi.library.take(),
                    _ => None,
                });
            assert!(binding.is_some());
            assert!(
                physical::verify_relocation(&old, &new, &before, &after).is_err(),
                "{index}"
            );
            let kept = select_trial_result(
                SelectedPlacement {
                    input: Arc::new(before),
                    executable: old,
                },
                Arc::new(after),
                Ok(new),
                "parameter-homes",
                &trace,
            );
            assert_eq!(kept.executable.output, selected.executable.output);
        }
    }

    #[test]
    fn failed_covered_candidate_keeps_the_entire_entering_selection() {
        let config = config();
        let (nir, selected, resume) = setup(PAIR, &config);
        let session = Mir6502Trace::default();
        let trace = session.context();
        let mut proposal = propose(&selected, &leaf(&selected), &config, ORIGIN, &trace).unwrap();
        proposal.routines[0].frame.parameter_homes = Some(vec![]);
        let input = Arc::clone(&selected.input);
        let baseline = selected.executable.clone();
        let kept = try_proposal(
            &nir,
            selected,
            &resume,
            proposal,
            "cross-call-homes",
            &config,
            ORIGIN,
            Runtime::ActionCart,
            &trace,
        );
        assert!(Arc::ptr_eq(&input, &kept.input));
        assert_eq!(kept.executable.program, baseline.program);
        assert_eq!(kept.executable.output, baseline.output);
        assert_eq!(kept.executable.memory, baseline.memory);
        assert_eq!(kept.executable.costs, baseline.costs);
        assert_eq!(kept.executable.trace_snapshot, baseline.trace_snapshot);
        assert_eq!(session.manifest()["work"]["parameter_home_trials"], 1);
        assert!(
            session
                .events()
                .iter()
                .any(|e| e.kind == "cross-call-home-result" && e.data["reason"] == "invalid-trial")
        );
    }

    #[test]
    fn covered_trial_recovers_a_late_accumulator_change_without_restarting_placement() {
        let config = Mir6502Config {
            enable_delayed_callee_analysis: true,
            ..config()
        };
        let source = format!(
            "BYTE counter=$CB
            PROC Count() counter=9 WHILE counter#$FF DO counter==-1 OD RETURN
            {PAIR} PROC Start() Count() Main() RETURN"
        );
        let (nir, selected, resume) = setup(&source, &config);
        for reject in [false, true] {
            let session = Mir6502Trace::default();
            let input = Arc::clone(&selected.input);
            let mut entering = selected.executable.clone();
            // The incompatible inventory forces rejection after the full
            // continuation, including its conservative tail, has returned.
            if reject {
                entering.costs.pop_first();
            }
            let result = select_placements(
                &nir,
                SelectedPlacement {
                    input,
                    executable: entering.clone(),
                },
                &resume,
                &config,
                ORIGIN,
                Runtime::ActionCart,
                &session.context(),
                None,
            );
            let work = &session.manifest()["work"];
            let events = session.events();
            let reasons = events
                .iter()
                .filter(|e| {
                    e.kind.starts_with("core-callee-contract-declined")
                        || e.kind.ends_with("-result")
                        || e.kind == "placement-consolidation"
                })
                .collect::<Vec<_>>();
            assert_eq!(
                work["core_callee_scope_fallbacks"], 1,
                "{work}, {reasons:?}"
            );
            assert_eq!(work["parameter_home_trials"], 1);
            assert_eq!(work["materializations"], 1);
            assert_eq!(work["cross_call_home_trials"], 1);
            assert!(
                events
                    .iter()
                    .any(|e| e.kind == "core-callee-contract-declined"
                        && e.data["boundary"] == "core-output"
                        && e.data["fact"] == "accumulator"),
                "{reasons:?}"
            );
            assert_eq!(Arc::ptr_eq(&result.input, &selected.input), reject);
            let result = result.executable;
            if reject {
                assert_eq!(result.program, entering.program);
                assert_eq!(result.output, entering.output);
                assert_eq!(result.costs, entering.costs);
                assert_eq!(result.memory, entering.memory);
                assert_eq!(result.trace_snapshot, entering.trace_snapshot);
            } else {
                assert!(result.improves(&entering), "{reasons:?}");
            }
        }
    }

    #[test]
    fn unused_capture_after_a_covered_trial_publishes_its_own_scope() {
        let config = Mir6502Config {
            enable_delayed_callee_analysis: true,
            ..config()
        };
        let source = format!(
            "{PAIR}
            PROC Extra(CARD value BYTE unused) Hold(value) Hold(value) RETURN
            PROC Last() Extra(1,2) RETURN"
        );
        let (nir, selected, resume) = setup(&source, &config);
        let session = Mir6502Trace::default();
        select_placements(
            &nir,
            selected,
            &resume,
            &config,
            ORIGIN,
            Runtime::ActionCart,
            &session.context(),
            None,
        );
        let events = session.events();
        let order: Vec<_> = events
            .iter()
            .filter_map(|e| match e.kind {
                "core-callee-first-publication" => Some(e.data["boundary"].as_str().unwrap()),
                "cross-call-home-result" | "unused-parameter-capture-result" => Some(e.kind),
                _ => None,
            })
            .collect();
        assert_eq!(
            order,
            [
                "post-zp-remapping",
                "cross-call-home-result",
                "post-zp-remapping",
                "unused-parameter-capture-result"
            ]
        );
        let work = &session.manifest()["work"];
        assert_eq!(work["parameter_home_trials"], 2);
        assert_eq!(work["materializations"], 2);
        assert_eq!(work["cross_call_home_trials"], 1);
    }

    #[test]
    fn cost_uses_only_the_already_selected_image() {
        let (_, selected, _) = setup(PAIR, &config());
        let image = |size| {
            let mut artifact = selected.executable.clone();
            let header = crate::codegen::format_load_file(&artifact.output).len()
                - artifact.output.bytes.len();
            artifact.output.bytes.resize(size - header, 0);
            artifact
        };
        let combined = image(9960);
        assert!(combined.improves(&image(10023)));
        assert!(!combined.improves(&image(9935)));
        assert!(!combined.improves(&image(9960)));
        let mut missing = combined.clone();
        missing.costs.pop_first();
        assert!(!missing.improves(&image(10023)));
    }
}

/// Build one reservation inventory before re-entering allocation. A joint
/// proposal must cover every leaf binding. Never splice independently colored
/// frames or retry the staged sequence after a rejected comparison.
pub(super) fn inventory(
    reference: &SelectedPlacement,
    config: &Mir6502Config,
    core: &Mir6502Config,
    shares: &fixed_sharing::Candidates,
    origin: u16,
    trace: &Trace,
) -> Option<(MirProgram, &'static str)> {
    let source = &reference.input;
    let actual = &reference.executable;
    let mut reason = "no-live-bindings";
    let mut choice = None;
    if config.enable_parameter_home_selection {
        let leaf = propose_with_layout(
            source,
            &actual.program,
            Some(&actual.memory),
            config.enable_zp_home_lifetimes,
            origin,
            shares,
            trace,
        );
        // Handoffs and ABI-only captures own the whole affected argument
        // frame. Fixed sharing relies on the entering physical inventory.
        let handoff = config
            .enable_parameter_argument_handoff
            .then(|| handoff::propose_sharing(source, &actual.program, shares))
            .flatten();
        let abi = abi_only::propose(source, origin);
        let joint = if !shares.is_empty() {
            Err("fixed-sharing")
        } else if handoff.is_some() {
            Err("handoff")
        } else if abi.is_some() {
            Err("abi-only")
        } else if !config.enable_cross_call_home_selection {
            Err("cross-call-disabled")
        } else if let Some(leaf) = &leaf {
            if config.enable_placement_consolidation {
                propose(reference, leaf, core, origin, trace)
            } else {
                Err("consolidation-disabled")
            }
        } else {
            cross_call::propose_configured(
                source,
                &actual.program,
                Some(&actual.memory),
                core,
                origin,
                trace,
            )
            .ok_or("no-cross-call-bindings")
        };
        reason = joint.as_ref().err().copied().unwrap_or("covered");
        choice = joint
            .ok()
            .map(|p| (p, "cross-call-homes"))
            .or_else(|| leaf.map(|p| (p, "parameter-homes")))
            .or_else(|| handoff.map(|p| (p, "parameter-argument-handoff")))
            .or_else(|| abi.map(|p| (p, "abi-only-parameter-homes")));
        if choice.is_none()
            && config.enable_cross_call_home_selection
            && !spills::discover_at(
                &actual.program,
                config.enable_multiple_leaf_call_homes,
                origin,
            )
            .is_empty()
        {
            choice = Some(((**source).clone(), "cross-call-homes"));
        }
    }
    let choice =
        choice.or_else(|| unused::propose(source).map(|p| (p, "unused-parameter-capture")));
    trace.event("placement-consolidation", || {
        serde_json::json!({
            "reason":reason, "candidate":choice.as_ref().map(|(_,stage)|stage),
        })
    });
    let (candidate, stage) = choice?;
    if physical::check_entering_homes(reference, &candidate).is_err() {
        trace.skipped(stage, "entering-layout-conflict");
        return None;
    }
    Some((candidate, stage))
}
