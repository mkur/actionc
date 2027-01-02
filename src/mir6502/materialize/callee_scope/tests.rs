use super::*;
use crate::mir6502::ir::*;
use crate::mir6502::trace::{Mir6502Trace, TraceOptions};

fn load(reg: MirReg, value: u16) -> MirOp {
    MirOp::LoadImm {
        dst: MirDef::Reg(reg),
        value,
        width: MirWidth::Byte,
    }
}
fn routine(id: u32, ops: Vec<MirOp>) -> MirRoutine {
    MirRoutine {
        id: RoutineId(id),
        name: format!("R{id}"),
        inline: Default::default(),
        scalar_signature: None,
        direct_result_abi: None,
        abi: MirRoutineAbi::Action,
        frame: Default::default(),
        temps: vec![],
        effects: Default::default(),
        blocks: vec![MirBlock {
            id: MirBlockId(id),
            label: format!("b{id}"),
            params: vec![],
            ops,
            terminator: MirTerminator::Return,
        }],
    }
}
fn program() -> MirProgram {
    let call = MirOp::Call {
        target: MirCallTarget::Routine(RoutineId(0)),
        args: vec![],
        result: None,
        additional_results: vec![],
        effects: Default::default(),
        abi: MirCallAbi {
            library: None,
            params: vec![],
            result: None,
            additional_results: vec![],
            clobbers: crate::mir6502::abi::action_call_clobbers(),
            preserves: Default::default(),
        },
    };
    let param = MirMem::Param {
        id: crate::nir::ParamId(0),
        offset: 0,
    };
    let mut caller = routine(
        1,
        vec![
            load(MirReg::A, 7),
            MirOp::Store {
                dst: MirAddr::Direct(param.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            call,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x600)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
    );
    caller.frame.params.push(MirStorageSlot {
        purpose: Default::default(),
        id: MirStorageId(0),
        name: Some("keep".into()),
        storage: MirStorageClass::Scalar,
        storage_size: 1,
        scalar_width: Some(MirWidth::Byte),
        base: MirStorageBase::Param(crate::nir::ParamId(0)),
        offset: 0,
        mutable: true,
        init: None,
    });
    MirProgram {
        globals: vec![],
        statics: vec![],
        runtime_helpers: vec![],
        machine_blocks: vec![],
        routines: vec![routine(0, vec![load(MirReg::A, 0)]), caller],
    }
}

#[test]
fn core_callee_scope_reuses_unchanged_boundary_and_refreshes_compatible_body() {
    let mut p = program();
    let session = Mir6502Trace::new(TraceOptions::default());
    let mut scope = Scope::new(Mode::Incremental);
    assert!(scope.refresh(&p, &session.context(), "initial").is_some());
    assert!(scope.refresh(&p, &session.context(), "unchanged").is_some());
    assert_eq!(session.manifest()["work"]["core_callee_summary_builds"], 1);
    p.routines[0].blocks[0].ops.push(MirOp::Move {
        dst: MirDef::Reg(MirReg::A),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    assert!(
        scope
            .refresh(&p, &session.context(), "compatible")
            .is_some()
    );
    assert_eq!(session.manifest()["work"]["core_callee_summary_builds"], 2);
    assert_eq!(session.manifest()["work"]["core_callee_contract_checks"], 1);
}

#[test]
fn core_callee_scope_rechecks_metadata_calls_and_current_zp_allocation() {
    let baseline = program();
    for variant in 0..4 {
        let mut scope = Scope::new(Mode::Incremental);
        scope
            .refresh(&baseline, &Trace::disabled(), "initial")
            .unwrap();
        let mut p = baseline.clone();
        match variant {
            0 => p.routines[0].direct_result_abi = Some(MirDirectResultAbi::Pointer),
            1 => p.routines[0].frame.local_homes = Some(vec![]),
            2 => {
                let MirOp::Call { target, .. } = &mut p.routines[1].blocks[0].ops[2] else {
                    panic!()
                };
                *target = MirCallTarget::Routine(RoutineId(1));
            }
            _ => p.globals.push(MirGlobal {
                id: crate::nir::SymbolId(0),
                name: "state".into(),
                kind: "byte".into(),
                width: Some(MirWidth::Byte),
                storage_size: 1,
                backing: MirGlobalBacking::Absolute(0xe4),
                init: None,
            }),
        }
        assert!(
            scope.refresh(&p, &Trace::disabled(), "changed").is_none(),
            "{variant}"
        );
    }
    let mut p = baseline;
    let slot = MirZpSlot(0);
    p.routines[0].frame.virtual_zero_page.push(slot);
    p.routines[0]
        .frame
        .zero_page_allocations
        .push(MirZpAllocation {
            slot,
            start: MirFixedZpSlot(0xe4),
            size: 1,
        });
    p.routines[0].blocks[0].ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::ZeroPage(slot)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    let mut scope = Scope::new(Mode::Incremental);
    scope.refresh(&p, &Trace::disabled(), "initial").unwrap();
    p.routines[0].frame.zero_page_allocations[0].start = MirFixedZpSlot(0xe5);
    assert!(scope.refresh(&p, &Trace::disabled(), "moved").is_none());
}

#[test]
fn core_callee_scope_rolls_back_dependent_caller_rewrite_in_both_orders() {
    for reversed in [false, true] {
        for boundary in ["post-call-result-zp-reuse", "core-output"] {
            for reason in ["register-preservation", "expanded-writes", "source-domain"] {
                check_rollback(reversed, boundary, reason);
            }
        }
    }
}

fn check_rollback(reversed: bool, boundary: &'static str, reason: &str) {
    let mut p = program();
    if reversed {
        p.routines.reverse();
    }
    let baseline = p.clone();
    let mut stats = MirPeepholeStats::default();
    stats.record(RoutineId(0), "before-scope");
    let mut homes = BTreeMap::from([(RoutineId(1), HomeFateTracker::default())]);
    let original_homes = homes.clone();
    let session = Mir6502Trace::new(TraceOptions::default());
    let mut attempts = 0;
    run_with(
        &mut p,
        &mut stats,
        &mut homes,
        &session.context(),
        Mode::Incremental,
        |p, stats, homes, mut scope, trace| {
            attempts += 1;
            assert_eq!(*p, baseline);
            assert_eq!(*homes, original_homes);
            let known = match scope.as_deref_mut() {
                Some(s) => {
                    let first = s.refresh(p, trace, "post-zp-remapping").unwrap();
                    if boundary == "core-output" {
                        assert_eq!(
                            s.refresh(p, trace, "post-call-result-zp-reuse").unwrap(),
                            first
                        );
                    }
                    first
                }
                None => MirKnownCalleeSummaries::default(),
            };
            let layout = MaterializeLayout::new(p, 0x3000);
            for r in &mut p.routines {
                if r.id == RoutineId(0) && scope.is_some() {
                    match reason {
                        "register-preservation" => r.blocks[0]
                            .ops
                            .extend([load(MirReg::X, 99), load(MirReg::Y, 99)]),
                        "expanded-writes" => r.blocks[0].ops.push(MirOp::Store {
                            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xe4))),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        }),
                        "source-domain" => r.direct_result_abi = Some(MirDirectResultAbi::Pointer),
                        _ => unreachable!(),
                    }
                }
                if r.id == RoutineId(1) {
                    super::super::run_analyzed_known_callee_preserved_index_param_carriers(
                        r,
                        &layout,
                        Some(&known),
                        stats,
                    )?;
                    let loads = r.blocks[0]
                        .ops
                        .iter()
                        .filter(|o| {
                            matches!(
                                o,
                                MirOp::Load {
                                    src: MirAddr::Direct(MirMem::Param { .. }),
                                    ..
                                }
                            )
                        })
                        .count();
                    assert_eq!(loads, usize::from(scope.is_none()));
                }
            }
            if let Some(scope) = scope {
                stats.record(RoutineId(0), "rejected-change");
                homes.clear();
                return Ok(scope.refresh(p, trace, boundary).is_some());
            }
            assert_eq!(stats.count_for(RoutineId(0), "rejected-change"), 0);
            Ok(true)
        },
    )
    .unwrap();
    assert_eq!(attempts, 2);
    assert_eq!(p, baseline);
    assert_eq!(homes, original_homes);
    assert_eq!(stats.count_for(RoutineId(0), "before-scope"), 1);
    assert_eq!(stats.count_for(RoutineId(0), "rejected-change"), 0);
    assert_eq!(session.manifest()["work"]["core_callee_scope_fallbacks"], 1);
    assert!(session.manifest()["work"]["materializations"].is_null());
    assert!(session.manifest()["work"]["parameter_home_trials"].is_null());
    let events = session.events();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind == "core-callee-first-publication")
            .count(),
        1
    );
    let rejection = events
        .iter()
        .find(|e| e.kind == "core-callee-contract-declined")
        .unwrap();
    assert_eq!(rejection.data["boundary"], boundary);
    assert_eq!(rejection.data["fact"], reason);
    let starts: BTreeSet<_> = events
        .iter()
        .filter(|e| e.kind == "attempt-start")
        .map(|e| e.attempt)
        .collect();
    let ends: BTreeSet<_> = events
        .iter()
        .filter(|e| e.kind == "attempt-end")
        .map(|e| e.attempt)
        .collect();
    assert_eq!(starts, ends);
}

#[test]
fn failed_conservative_lowering_returns_its_diagnostic_without_a_third_attempt() {
    let mut calls = 0;
    let err = run_with(
        &mut program(),
        &mut Default::default(),
        &mut Default::default(),
        &Trace::disabled(),
        Mode::Incremental,
        |_, _, _, scope, _| {
            calls += 1;
            if scope.is_some() {
                return Ok(false);
            }
            Err(vec![MirDiagnostic::routine(
                "R0",
                "mandatory lowering failed",
            )])
        },
    )
    .unwrap_err();
    assert_eq!(calls, 2);
    assert_eq!(
        err,
        vec![MirDiagnostic::routine("R0", "mandatory lowering failed")]
    );
}

#[test]
fn first_publication_sees_the_remapped_spill_before_caller_rewrites() {
    for reversed in [false, true] {
        let mut baseline = program();
        let callee = &mut baseline.routines[0];
        let spill = MirSpillId(0);
        callee.frame.spills.push(spill);
        let cell = MirAddr::Direct(MirMem::Spill {
            id: spill,
            offset: 0,
        });
        callee.blocks[0].ops = vec![
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Absolute(0x610)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: cell.clone(),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            load(MirReg::A, 42),
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x610)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: cell,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x611)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ];
        if reversed {
            baseline.routines.reverse();
        }
        for delayed in [false, true] {
            let config = Mir6502Config {
                enable_delayed_callee_analysis: delayed,
                ..Mir6502Config::optimized()
            };
            let mut p = baseline.clone();
            let mut scope = Scope::new(Mode::Incremental);
            let session = Mir6502Trace::default();
            let ok = super::super::finish_core_callee_tail(
                &mut p,
                &config,
                0x3000,
                &mut Default::default(),
                &mut Default::default(),
                Some(&mut scope),
                &[],
                &Default::default(),
                &session.context(),
            )
            .unwrap();
            let events = session.events();
            let starts: Vec<_> = events
                .iter()
                .filter(|e| e.kind == "core-callee-first-publication")
                .collect();
            assert_eq!(starts.len(), 1);
            assert_eq!(
                starts[0].data["boundary"],
                if delayed {
                    "post-zp-remapping"
                } else {
                    "post-home"
                }
            );
            assert_eq!(ok, delayed, "{:?}", session.manifest()["work"]);
            if !delayed {
                // This spill is both read and written. Reads are checked first.
                assert!(
                    events
                        .iter()
                        .any(|e| e.kind == "core-callee-contract-declined"
                            && e.data["boundary"] == "post-zp-remapping"
                            && e.data["fact"] == "expanded-reads")
                );
                continue;
            }
            let (_, facts) = scope.published.unwrap();
            let summary = facts.get(RoutineId(0)).unwrap();
            assert!(
                !summary
                    .writes()
                    .preserves_fixed_byte(MirFixedZpSlot(0xe0), facts.fixed_storage())
            );
            assert!(
                summary
                    .writes()
                    .preserves_fixed_byte(MirFixedZpSlot(0xe1), facts.fixed_storage())
            );
            let reload = |op: &MirOp| {
                matches!(
                    op,
                    MirOp::Load {
                        src: MirAddr::Direct(MirMem::Param { .. }),
                        ..
                    }
                )
            };
            let caller = p.routines.iter().find(|r| r.id == RoutineId(1)).unwrap();
            assert!(caller.blocks[0].ops.iter().any(reload));
            // Exercise a real consumer with the published facts. The callee
            // still preserves an index register despite its new scratch write.
            let mut candidate = caller.clone();
            super::super::run_analyzed_known_callee_preserved_index_param_carriers(
                &mut candidate,
                &MaterializeLayout::new(&p, 0x3000),
                Some(&facts),
                &mut MirPeepholeStats::default(),
            )
            .unwrap();
            assert!(!candidate.blocks[0].ops.iter().any(reload));
        }
    }
}

fn loop_program(occupied: MirReg) -> MirProgram {
    let mut p = program();
    let mut leaf = cfg::tests::ascending_head_tested_loop(0, 8);
    leaf.blocks[2].ops.insert(0, load(occupied, 2));
    p.routines[0] = leaf;
    p
}

#[test]
fn first_publication_includes_loop_clobbers_through_direct_calls() {
    for (occupied, carrier) in [(MirReg::X, MirReg::Y), (MirReg::Y, MirReg::X)] {
        for reverse in [false, true] {
            let mut p = loop_program(occupied);
            let mut call = p.routines[1].blocks[0].ops[2].clone();
            p.routines.push(routine(2, vec![call.clone()]));
            let MirOp::Call { target, .. } = &mut call else {
                unreachable!()
            };
            *target = MirCallTarget::Routine(RoutineId(2));
            p.routines[1].blocks[0].ops[2] = call;
            if reverse {
                p.routines.reverse();
            }
            let trace = Trace::disabled();
            let original = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
            let early = select_leaf_loops(&mut p, 0x3000, &mut Default::default())
                .unwrap()
                .unwrap();
            assert_eq!(early.selected, [RoutineId(0)]);
            let mut scope = Scope::new(Mode::Incremental);
            let first = scope.refresh(&p, &trace, "post-zp-remapping").unwrap();
            for id in [RoutineId(0), RoutineId(2), RoutineId(1)] {
                assert!(original.get(id).unwrap().preserves_register(carrier));
                assert!(!first.get(id).unwrap().preserves_register(carrier));
            }
            let layout = MaterializeLayout::new(&p, 0x3000);
            assert!(early.valid_after_reuse(Some(&scope), &p, &layout, &trace));
            for boundary in ["post-call-result-zp-reuse", "core-output"] {
                assert_eq!(scope.refresh(&p, &trace, boundary).unwrap(), first);
            }
        }
    }
}

#[test]
fn changed_leaf_layout_or_zp_binding_retries_once_on_the_original_loop() {
    for move_zp in [false, true] {
        let mut p = loop_program(MirReg::Y);
        p.routines[0]
            .frame
            .zero_page_allocations
            .push(MirZpAllocation {
                slot: MirZpSlot(0),
                start: MirFixedZpSlot(0xe4),
                size: 1,
            });
        p.routines[0].frame.virtual_zero_page.push(MirZpSlot(0));
        let id = crate::nir::LocalId(0);
        let mut slot = p.routines[1].frame.params[0].clone();
        slot.base = MirStorageBase::Local(id);
        p.routines[0].frame.locals.push(slot);
        let local = MirMem::Local { id, offset: 0 };
        for op in p.routines[0].blocks.iter_mut().flat_map(|b| &mut b.ops) {
            match op {
                MirOp::Store {
                    dst: MirAddr::Direct(m),
                    ..
                }
                | MirOp::Load {
                    src: MirAddr::Direct(m),
                    ..
                }
                | MirOp::UpdateMem { mem: m, .. } => *m = local.clone(),
                _ => {}
            }
        }
        p.routines[1].frame.spills.push(MirSpillId(0));
        p.routines.reverse();
        let original = p.clone();
        let mut stats = MirPeepholeStats::default();
        let session = Mir6502Trace::default();
        let mut attempts = 0;
        run_with(
            &mut p,
            &mut stats,
            &mut Default::default(),
            &session.context(),
            Mode::Incremental,
            |p, stats, _, scope, trace| {
                attempts += 1;
                assert_eq!(*p, original);
                assert_eq!(
                    stats.count_for(RoutineId(0), "register-carried-induction-selected"),
                    0
                );
                if let Some(scope) = scope {
                    let early = select_leaf_loops(p, 0x3000, stats)?.unwrap();
                    scope.refresh(p, trace, "post-zp-remapping").unwrap();
                    if move_zp {
                        p.routines[1].frame.zero_page_allocations[0].start = MirFixedZpSlot(0xe5);
                    } else {
                        p.routines[0].frame.spills.clear();
                    }
                    let layout = MaterializeLayout::new(p, 0x3000);
                    assert_eq!(early.layout == layout, move_zp);
                    let before = early.layout.mem_address(RoutineId(0), &local).unwrap();
                    let after = layout.mem_address(RoutineId(0), &local).unwrap();
                    assert_eq!(before - after, u16::from(!move_zp));
                    return Ok(early.valid_after_reuse(Some(scope), p, &layout, trace));
                }
                let layout = MaterializeLayout::new(p, 0x3000);
                assert_eq!(
                    select_loop_registers(
                        &mut p.routines[1],
                        &layout,
                        stats,
                        LoopRegisterPass::Late
                    ),
                    1
                );
                Ok(true)
            },
        )
        .unwrap();
        assert_eq!(attempts, 2);
        assert_eq!(
            stats.count_for(RoutineId(0), "register-carried-induction-selected"),
            1
        );
        let work = &session.manifest()["work"];
        assert_eq!(work["core_callee_scope_fallbacks"], 1);
        assert_eq!(work["core_loop_registers_early"], 1);
        assert_eq!(work["core_loop_registers_late"], 1);
        let events = session.events();
        let mut choices = events.iter().filter(|e| e.kind == "core-loop-registers");
        let early = choices.next().unwrap();
        let late = choices.next().unwrap();
        assert!(choices.next().is_none());
        assert_ne!(early.attempt, late.attempt);
        assert_eq!(early.data["stage"], "early");
        assert_eq!(late.data["stage"], "late");
        assert!(events.iter().any(|e| e.attempt == late.attempt
            && e.kind == "core-callee-scope-selected"
            && e.data["mode"] == "conservative"));
        let reason = if move_zp {
            "core_callee_leaf_binding_declines"
        } else {
            "core_callee_leaf_layout_declines"
        };
        assert_eq!(work[reason], 1);
        assert!(work["parameter_home_trials"].is_null());
    }
}

#[test]
fn late_loop_after_caller_forwarding_restores_the_required_reload() {
    // A second call after the loop keeps this routine on the late path.
    let mut p = loop_program(MirReg::Y);
    let mut call = p.routines[1].blocks[0].ops[2].clone();
    let MirOp::Call { target, .. } = &mut call else {
        unreachable!()
    };
    *target = MirCallTarget::Routine(RoutineId(2));
    p.routines[0].blocks[3].ops.push(call);
    p.routines.push(routine(2, vec![load(MirReg::A, 42)]));
    let caller = p.routines[1].clone();
    let session = Mir6502Trace::default();
    let mut stats = MirPeepholeStats::default();
    run_with(
        &mut p,
        &mut stats,
        &mut Default::default(),
        &session.context(),
        Mode::Incremental,
        |p, stats, _, mut scope, trace| {
            assert_eq!(p.routines[1], caller);
            assert!(select_leaf_loops(p, 0x3000, stats)?.is_none());
            let layout = MaterializeLayout::new(p, 0x3000);
            if let Some(facts) = scope.as_deref_mut() {
                let first = facts.refresh(p, trace, "post-zp-remapping").unwrap();
                assert!(
                    first
                        .get(RoutineId(0))
                        .unwrap()
                        .preserves_register(MirReg::X)
                );
                super::super::run_analyzed_known_callee_preserved_index_param_carriers(
                    &mut p.routines[1],
                    &layout,
                    Some(&first),
                    stats,
                )?;
                assert!(p.routines[1].blocks[0].ops.iter().any(|op| matches!(
                    op,
                    MirOp::Move {
                        src: MirValue::Def(MirDef::Reg(MirReg::X)),
                        ..
                    }
                )));
            }
            assert_eq!(
                select_loop_registers(&mut p.routines[0], &layout, stats, LoopRegisterPass::Late),
                1
            );
            Ok(scope.is_none_or(|s| s.refresh(p, trace, "core-output").is_some()))
        },
    )
    .unwrap();
    assert_eq!(session.manifest()["work"]["core_callee_scope_fallbacks"], 1);
    assert!(
        session
            .events()
            .iter()
            .any(|e| e.kind == "core-callee-contract-declined"
                && e.data["fact"] == "register-preservation")
    );
    assert_eq!(p.routines[1], caller);
    assert_eq!(
        stats.count_for(RoutineId(0), "register-carried-induction-selected"),
        1
    );
}
