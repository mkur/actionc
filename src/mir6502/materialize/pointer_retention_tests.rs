use super::*;
use crate::mir6502::MirEdge;

#[test]
fn bounded_call_pointer_retention_uses_owned_destinations_and_keeps_unknown_fallback() {
    let p = fixture(include_str!(
        "../../../fixtures/runtime/bounded_call_pointer_retention.act"
    ));
    let mut config = Mir6502Config::optimized();
    config.enable_pointer_promotion = false;
    config.enable_bounded_call_pointer_retention = false;
    let old = select_costed(p.clone(), &config, 0x3000, false).unwrap();
    config.enable_bounded_call_pointer_retention = true;
    let new = select_costed(p.clone(), &config, 0x3000, false).unwrap();
    let routine =
        |p: &MirProgram, name: &str| p.routines.iter().find(|r| r.name == name).unwrap().clone();
    assert_ne!(
        routine(&old, "ReadAcrossCopy"),
        routine(&new, "ReadAcrossCopy")
    );
    assert_eq!(routine(&old, "UnknownCopy"), routine(&new, "UnknownCopy"));
    assert_eq!(
        address_values::Cost::measure(&old, 0x3000).unwrap().bytes
            - address_values::Cost::measure(&new, 0x3000).unwrap().bytes,
        10
    );
    assert!(
        old.routines
            .iter()
            .zip(&new.routines)
            .all(|(a, b)| a.frame == b.frame)
    );
    assert_eq!(
        select_costed(new.clone(), &config, 0x3000, false).unwrap(),
        new
    );
    assert_eq!(select_costed(p, &config, 0x3000, true).unwrap(), new);
}

#[test]
fn bounded_call_pointer_retention_rejects_parameter_writes_and_unsafe_callees() {
    let source = include_str!("../../../fixtures/runtime/bounded_call_pointer_retention.act")
        .replace("\r\n", "\n");
    for text in [
        source.replace(
            "CopyBytes(@dstBuf, @srcBuf, count)",
            "CopyBytes(@p, @srcBuf, 1)",
        ),
        source.replace(
            "CopyBytes(@dstBuf, @srcBuf, count)",
            "CopyBytes(@dstBuf, CARD(p), count)",
        ),
        source.replace("  rts\n", "  sta $D301\n  rts\n"),
        source.replace("  rts\n", "  pha\n  pla\n  rts\n"),
    ] {
        let p = fixture(&text);
        let mut config = Mir6502Config::optimized();
        config.enable_pointer_promotion = false;
        config.enable_bounded_call_pointer_retention = false;
        let old = select_costed(p.clone(), &config, 0x3000, false).unwrap();
        config.enable_bounded_call_pointer_retention = true;
        assert_eq!(select_costed(p, &config, 0x3000, false).unwrap(), old);
    }
}

#[test]
fn bounded_call_pointer_retention_rebuilds_changed_callee_and_physical_facts() {
    let p = fixture(include_str!(
        "../../../fixtures/runtime/bounded_call_pointer_retention.act"
    ));
    let map = memory(&p, &p, 0x3000).unwrap();
    assert_ne!(
        apply_with_bounded_calls(&p, &p, &map, true, false, true)
            .unwrap()
            .0,
        p
    );
    let mut changed = p.clone();
    let items = &mut changed.machine_blocks[0].items;
    items.splice(
        items.len() - 1..items.len() - 1,
        [MirMachineItem::Byte(0x85), MirMachineItem::Byte(0xAC)],
    );
    assert_eq!(
        apply_with_bounded_calls(&p, &changed, &map, true, false, true)
            .unwrap()
            .0,
        p
    );
    assert_eq!(
        apply_with_bounded_calls(&p, &p, &MirPhysicalMemory::default(), true, false, true)
            .unwrap()
            .0,
        p
    );
}

fn fixture(text: &str) -> MirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    let mut config = Mir6502Config::optimized();
    config.enable_pointer_call_retention = false;
    config.enable_pointer_loop_retention = false;
    config.enable_pointer_promotion = false;
    crate::mir6502::materialize_program_with_origin(
        crate::mir6502::lower_program(&nir).unwrap(),
        &config,
        0x3000,
    )
    .unwrap()
}
fn probe(body: &str) -> MirProgram {
    let review = match body {
        "rts" => ";@actionc reviewed-6502 2840c18b58c6ee9d\n;@actionc abi-inputs-only\n;@actionc reads-only none\n;@actionc writes-only none\n",
        "lda.z $E0\nrts" => ";@actionc reviewed-6502 8991f62d76b57f7e\n;@actionc abi-inputs-only\n;@actionc reads-only $E0\n;@actionc writes-only none\n",
        "lda #3\nsta.z $A0\nrts" => ";@actionc reviewed-6502 f23da6b06b6471c8\n;@actionc abi-inputs-only\n;@actionc reads-only none\n;@actionc writes-only $A0\n",
        "lda #3\nsta.z $AC\nrts" => ";@actionc reviewed-6502 cf97fab057c4e3dc\n;@actionc abi-inputs-only\n;@actionc reads-only none\n;@actionc writes-only $AC\n",
        "lda #3\nsta.z $AD\nrts" => ";@actionc reviewed-6502 d84135b05cac75c7\n;@actionc abi-inputs-only\n;@actionc reads-only none\n;@actionc writes-only $AD\n",
        _ => "",
    };
    fixture(&format!(
        "BYTE observed\n{review}PROC Touch=*()\nASM\n{body}\nENDASM\nPROC Probe(BYTE POINTER p)\nobserved=p(1)\nTouch()\nobserved=p(2)\nRETURN\nPROC Main()\nProbe(BYTE POINTER($6000))\nRETURN\n"
    ))
}
fn changed(p: &MirProgram) -> bool {
    let map = memory(p, p, 0x3000).unwrap();
    apply(p, p, &map, false, false).unwrap().0 != *p
}
#[test]
fn pointer_retention_calls_preserve_exact_pairs_and_reject_each_clobbered_lane() {
    assert!(changed(&probe("lda #3\nsta.z $A0\nrts")));
    for address in [0xAC, 0xAD] {
        assert!(!changed(&probe(&format!(
            "lda #3\nsta.z ${address:02X}\nrts"
        ))));
    }
    assert!(!changed(&probe("lda ($A0),y\nsta ($A2),y\nrts")));
}

#[test]
fn pointer_retention_calls_keep_hardware_mapping_and_unowned_access_barriers() {
    for body in [
        "lda.a $BFFA\nrts",
        "lda.a $D20F\nrts",
        "sta.a $D301\nrts",
        "sta.a $6000\nrts",
        "lda ($A0),y\nrts",
    ] {
        assert!(!changed(&probe(body)), "{body}");
    }
    assert!(changed(&probe("lda.z $E0\nrts")));
    let p = fixture(
        "BYTE ARRAY table(4)\nBYTE observed\n;@actionc reviewed-6502 b9ee897d619450d2\n;@actionc abi-inputs-only\n;@actionc reads-only table[0..3]\n;@actionc writes-only $A0\nPROC Touch=*()\nASM\nldx #1\nlda.a table,x\nsta.z $A0\nrts\nENDASM\nPROC Probe(BYTE POINTER p)\nobserved=p(1)\nTouch()\nobserved=p(2)\nRETURN\nPROC Main()\nProbe(BYTE POINTER($6000))\nRETURN\n",
    );
    assert!(
        changed(&p),
        "an inspectable indexed RAM table read must stay usable"
    );
}
#[test]
fn pointer_retention_calls_keep_source_mutations_and_opaque_barriers() {
    let mut p = probe("rts");
    let caller = p.routines.iter().find(|r| r.name == "Probe").unwrap();
    let source = caller.frame.params[0].base.clone();
    let MirStorageBase::Param(id) = source else {
        panic!()
    };
    let address = memory(&p, &p, 0x3000)
        .unwrap()
        .address(caller.id, &MirMem::Param { id, offset: 0 })
        .unwrap();
    let touch = p.routines.iter_mut().find(|r| r.name == "Touch").unwrap();
    // A separate absolute spelling of the caller's parameter must invalidate it.
    touch.blocks[0].ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 9,
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(address)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];
    touch.blocks[0].terminator = MirTerminator::Return;
    assert!(!changed(&p));
    let mut p = probe("rts");
    let touch = p.routines.iter_mut().find(|r| r.name == "Touch").unwrap();
    if let MirOp::MachineBlock { effects, .. } = &mut touch.blocks[0].ops[0] {
        effects.opaque = true;
    }
    assert!(!changed(&p));
}
#[test]
fn pointer_retention_calls_include_transitive_and_argument_writes() {
    let p = fixture(
        "BYTE observed\nPROC Leaf=*()\nASM\nlda #5\nsta.z $AD\nrts\nENDASM\nPROC Touch()\nLeaf()\nRETURN\nPROC Probe(BYTE POINTER p)\nobserved=p(1)\nTouch()\nobserved=p(2)\nRETURN\nPROC Main()\nProbe(BYTE POINTER($6000))\nRETURN\n",
    );
    assert!(!changed(&p));
    let mut p = probe("rts");
    let map = memory(&p, &p, 0x3000).unwrap();
    let calls = CallWrites::analyze(&p, &map);
    let r = p.routines.iter_mut().find(|r| r.name == "Probe").unwrap();
    for op in &mut r.blocks[0].ops {
        if let MirOp::Call { args, .. } = op {
            args.push(MirCallArg {
                value: MirValue::ConstU8(7),
                width: MirWidth::Byte,
                home: MirArgHome::FixedZeroPage(MirFixedZpSlot(0xAC)),
            });
        }
        if matches!(op, MirOp::Call { .. }) {
            assert!(calls.for_call(op, r.id, &map).unwrap().contains(&0xAC));
        }
    }
}
#[test]
fn promotion_receives_the_verified_retention_winner_with_or_without_witnesses() {
    use crate::mir6502::late_cleanup::preservation::{Family, Preservation};
    let config = Mir6502Config::optimized();
    let trace = crate::mir6502::trace::Trace::disabled();
    let program = probe("lda #3\nsta.z $A0\nrts");
    for enabled in [false, true] {
        let mut log = Preservation::new(enabled);
        let input = LateProgram::new(program.clone(), 0x3000);
        let selected = log.select(Family::PointerRetention, input, |p| {
            select_costed_traced(p, &config, false, &CounterHomes::default(), &trace)
        }).unwrap();
        assert_ne!(selected.program(), &program);
        assert!(selected.verified());
        let promoted = log.select(Family::PointerPromotion, selected, |p| {
            assert!(p.verified());
            assert!(p.view().measured());
            select_promotion_costed_traced(p, &config, false, &trace)
        }).unwrap();
        assert!(promoted.verified());
        assert_eq!(log.covers(promoted.program()), enabled);
    }
}

#[test]
fn pointer_selectors_leave_an_ineligible_input_unchecked() {
    let config = Mir6502Config::optimized();
    let counts = std::rc::Rc::default();
    let trace = crate::mir6502::trace::Trace::with_counts(std::rc::Rc::clone(&counts));
    let input = LateProgram::new(fixture("PROC Main()\nRETURN\n"), 0x3000);
    let retained = select_costed_traced(input, &config, false, &CounterHomes::default(), &trace).unwrap();
    let promoted = select_promotion_costed_traced(retained, &config, false, &trace).unwrap();
    assert!(!promoted.verified());
    assert!(!counts.borrow().contains_key("emission_invocations"));
}

#[test]
fn pointer_retention_calls_replay_cost_and_keep_frames() {
    let p = probe("lda #3\nsta.z $A0\nrts");
    let selected = select_costed(p.clone(), &Mir6502Config::optimized(), 0x3000, false).unwrap();
    assert_ne!(selected, p);
    assert!(
        address_values::Cost::measure(&selected, 0x3000)
            .unwrap()
            .bytes
            < address_values::Cost::measure(&p, 0x3000).unwrap().bytes
    );
    for (a, b) in selected.routines.iter().zip(&p.routines) {
        assert_eq!(a.frame, b.frame);
    }
    crate::mir6502::verify_program(&selected, MirPhase::PreEmission).unwrap();
}

fn loop_fixture() -> MirProgram {
    fixture(
        "BYTE ARRAY data(512)\nBYTE observed\n;@actionc reviewed-6502 ba2968aab09c5a80\n;@actionc abi-inputs-only\n;@actionc reads-only none\n;@actionc writes-only none\nPROC Touch=*()\nASM\nldx #$55\nrts\nENDASM\nPROC Probe(BYTE POINTER p)\nBYTE i\nobserved=p(0)\ni=0\nWHILE i<3 DO\nTouch()\nobserved=p(i)\ni==+1\nOD\nRETURN\nPROC Main()\nProbe(data)\nRETURN\n",
    )
}
fn cfg_proofs(p: &MirProgram) -> usize {
    use crate::mir6502::analysis::sites::MirRoutineGeneration;
    let map = memory(p, p, 0x3000).unwrap();
    let calls = CallWrites::analyze(p, &map);
    let r = p.routines.iter().find(|r| r.name == "Probe").unwrap();
    let facts = retention::ResidentFacts::analyze(r, &map, &calls).unwrap();
    r.blocks
        .iter()
        .map(|b| {
            b.ops
                .windows(4)
                .enumerate()
                .filter(|(i, _)| {
                    facts
                        .prove(
                            r,
                            MirRoutineGeneration::initial(),
                            MirSite::Op {
                                block: b.id,
                                op_index: *i,
                            },
                            &map,
                            &calls,
                        )
                        .is_some()
                })
                .count()
        })
        .sum()
}
#[test]
fn pointer_retention_cfg_requires_a_real_initial_definition_and_agreeing_edges() {
    let p = loop_fixture();
    assert!(cfg_proofs(&p) > 0);
    let mut no_entry = p.clone();
    let r = no_entry
        .routines
        .iter_mut()
        .find(|r| r.name == "Probe")
        .unwrap();
    r.blocks[0].ops.retain(|op| {
        !matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC | 0xAD))),
                ..
            }
        )
    });
    assert_eq!(
        cfg_proofs(&no_entry),
        0,
        "a backedge must not prove first-entry residence"
    );
    let mut disagree = p.clone();
    let r = disagree
        .routines
        .iter_mut()
        .find(|r| r.name == "Probe")
        .unwrap();
    let MirTerminator::Jump(edge) = r.blocks[0].terminator.clone() else {
        panic!()
    };
    let id = MirBlockId(r.blocks.iter().map(|b| b.id.0).max().unwrap() + 1);
    r.blocks[0].terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: edge.clone(),
        else_edge: MirEdge::plain(id),
    };
    r.blocks.push(crate::mir6502::MirBlock {
        id,
        label: "clobber".into(),
        params: vec![],
        ops: vec![MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xAD))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }],
        terminator: MirTerminator::Jump(edge),
    });
    assert_eq!(cfg_proofs(&disagree), 0);
}
#[test]
fn pointer_retention_cfg_bounds_the_entire_indexed_write_region() {
    let p = loop_fixture();
    let map = memory(&p, &p, 0x3000).unwrap();
    let data = p.globals.iter().find(|g| g.name == "data").unwrap();
    let address = map
        .address(
            p.routines[0].id,
            &MirMem::Global {
                id: data.id,
                offset: 0,
            },
        )
        .or_else(|| {
            p.routines.iter().find_map(|r| {
                map.address(
                    r.id,
                    &MirMem::Global {
                        id: data.id,
                        offset: 0,
                    },
                )
            })
        })
        .unwrap_or(0x3000);
    for (base, expected) in [(address, true), (0x6000, false), (0xFFF0, false)] {
        let mut p = p.clone();
        let r = p.routines.iter_mut().find(|r| r.name == "Probe").unwrap();
        r.blocks[0].ops.splice(
            0..0,
            [
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::A),
                    src: if expected {
                        MirValue::StorageAddrByte {
                            mem: MirMem::Global {
                                id: data.id,
                                offset: 0,
                            },
                            byte: 0,
                        }
                    } else {
                        MirValue::ConstU8(base as u8)
                    },
                    width: MirWidth::Byte,
                },
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::X),
                    src: if expected {
                        MirValue::StorageAddrByte {
                            mem: MirMem::Global {
                                id: data.id,
                                offset: 0,
                            },
                            byte: 1,
                        }
                    } else {
                        MirValue::ConstU8((base >> 8) as u8)
                    },
                    width: MirWidth::Byte,
                },
            ],
        );
        let entry = r.blocks[0].id;
        let body = r
            .blocks
            .iter_mut()
            .find(|b| {
                b.id != entry
                    && b.ops
                        .windows(4)
                        .any(|w| record_bases::setup_pair(w).is_some())
            })
            .unwrap();
        body.ops.push(MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xAC),
            },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        assert_eq!(cfg_proofs(&p) > 0, expected, "base={base:04X}");
    }
}
#[test]
fn pointer_retention_cfg_rejects_excessive_graphs() {
    let mut p = loop_fixture();
    let r = p.routines.iter_mut().find(|r| r.name == "Probe").unwrap();
    let template = r.blocks.last().unwrap().clone();
    for n in 0..257 {
        let mut b = template.clone();
        b.id = MirBlockId(1000 + n);
        b.label = format!("oversize{n}");
        b.terminator = MirTerminator::Return;
        r.blocks.push(b);
    }
    let map = memory(&p, &p, 0x3000).unwrap();
    let calls = CallWrites::analyze(&p, &map);
    let r = p.routines.iter().find(|r| r.name == "Probe").unwrap();
    assert!(retention::ResidentFacts::analyze(r, &map, &calls).is_none());
}

#[test]
fn pointer_retention_selects_entered_loop_seeding_and_keeps_both_reads() {
    let p = fixture(
        &include_str!("../../../fixtures/runtime/pointer_invariant_loop.act").replace("\r\n", "\n"),
    );
    let map = memory(&p, &p, 0x3000).unwrap();
    let calls = CallWrites::analyze(&p, &map);
    let r = p.routines.iter().find(|r| r.name == "ReadFixed").unwrap();
    assert!(!retention::entered_loops(r, &map, &calls).is_empty());
    let seeded = seed_loop(
        r,
        &map,
        &calls,
        &MirKnownCalleeSummaries::analyze_for_rewriting(&p),
    )
    .expect("safe entered loop");
    assert!(seeded.blocks[0].ops.len() > r.blocks[0].ops.len());
    let selected = select_costed(p.clone(), &Mir6502Config::optimized(), 0x3000, false).unwrap();
    assert_ne!(selected, p);
    let indirect_reads = |p: &MirProgram| {
        p.routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| &b.ops)
            .filter(|op| {
                matches!(
                    op,
                    MirOp::Load {
                        src: MirAddr::FixedIndirectIndexedY { .. },
                        ..
                    } | MirOp::LoadIndirect { .. }
                )
            })
            .count()
    };
    assert_eq!(indirect_reads(&p), indirect_reads(&selected));
}

#[test]
fn pointer_retention_indexed_store_requires_dead_pair_y_and_flags() {
    let p = fixture(
        &include_str!("../../../fixtures/runtime/pointer_retention.act").replace("\r\n", "\n"),
    );
    let map = memory(&p, &p, 0x3000).unwrap();
    let (trial, _, _) = apply(&p, &p, &map, true, false).unwrap();
    let count = |p: &MirProgram| {
        p.routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. }))
            .count()
    };
    assert!(count(&trial) < count(&p));
    for flag in [
        MirFlagTest::CSet,
        MirFlagTest::VSet,
        MirFlagTest::NSet,
        MirFlagTest::ZSet,
    ] {
        let mut negative = p.clone();
        let r = negative
            .routines
            .iter_mut()
            .find(|r| r.name == "ConvertSpan")
            .unwrap();
        let exit = r.blocks.last().unwrap().id;
        let b = r
            .blocks
            .iter_mut()
            .find(|b| {
                b.ops
                    .iter()
                    .any(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. }))
            })
            .unwrap();
        let last = b
            .ops
            .iter()
            .position(|op| matches!(op, MirOp::StoreIndirect { .. }))
            .unwrap();
        b.ops.truncate(last + 1);
        b.terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(flag),
            then_edge: MirEdge::plain(exit),
            else_edge: MirEdge::plain(exit),
        };
        let map = memory(&negative, &negative, 0x3000).unwrap();
        let (selected, _, _) = apply(&negative, &negative, &map, true, false).unwrap();
        assert_eq!(count(&negative), count(&selected));
    }
}

#[test]
fn pointer_retention_indexed_store_keeps_live_y_pair_and_aliased_result_reads() {
    let original = fixture(
        &include_str!("../../../fixtures/runtime/pointer_retention.act").replace("\r\n", "\n"),
    );
    for kind in 0..3 {
        let mut p = original.clone();
        let observed = p.globals.iter().find(|g| g.name == "observed").unwrap().id;
        let r = p
            .routines
            .iter_mut()
            .find(|r| r.name == "ConvertSpan")
            .unwrap();
        let b = r
            .blocks
            .iter_mut()
            .find(|b| {
                b.ops
                    .iter()
                    .any(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. }))
            })
            .unwrap();
        let index = b
            .ops
            .iter()
            .position(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. }))
            .unwrap();
        match kind {
            0 => b.ops.insert(
                index + 3,
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Global {
                        id: observed,
                        offset: 0,
                    }),
                    src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                    width: MirWidth::Byte,
                },
            ),
            1 => b.ops.insert(
                index + 3,
                MirOp::LoadIndirect {
                    consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                        lo: MirFixedZpSlot(0xAC),
                    }),
                    dst: MirDef::Reg(MirReg::A),
                    offset: 0,
                },
            ),
            _ => {
                b.ops[index + 1] = MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
                    width: MirWidth::Byte,
                }
            }
        }
        let map = memory(&p, &p, 0x3000).unwrap();
        let (trial, _, _) = apply(&p, &p, &map, true, false).unwrap();
        assert!(
            trial
                .routines
                .iter()
                .find(|r| r.name == "ConvertSpan")
                .unwrap()
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. })),
            "kind={kind}"
        );
    }
}

#[test]
fn pointer_retention_indexed_store_rejects_stale_generation_and_window() {
    use crate::mir6502::analysis::{
        posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration,
    };
    let p = fixture(
        &include_str!("../../../fixtures/runtime/pointer_retention.act").replace("\r\n", "\n"),
    );
    let map = memory(&p, &p, 0x3000).unwrap();
    let calls = CallWrites::analyze(&p, &map);
    let known = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
    for changed_window in [false, true] {
        let r = p.routines.iter().find(|r| r.name == "ConvertSpan").unwrap();
        let generation = MirRoutineGeneration::initial();
        let s = PostHomeAnalysisSnapshot::new_with_known_callees(r, generation, &known).unwrap();
        let facts = retention::ResidentFacts::analyze(r, &map, &calls).unwrap();
        let plan =
            indexed_store_plan(r, &PostHomeRewriteContext::new(&s), &facts, &map, &calls).unwrap();
        let mut r = r.clone();
        if changed_window {
            r.blocks
                .iter_mut()
                .find(|b| b.id == plan.block)
                .unwrap()
                .ops[plan.index + 1] = MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 42,
                width: MirWidth::Byte,
            };
        }
        assert!(!plan.apply(
            &mut r,
            if changed_window {
                generation
            } else {
                generation.next()
            }
        ));
    }
}

#[test]
fn pointer_retention_result_forwarding_keeps_live_flags_and_raw_readbacks() {
    use crate::mir6502::analysis::{
        posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration,
    };
    let p = fixture(
        &include_str!("../../../fixtures/runtime/pointer_retention.act").replace("\r\n", "\n"),
    );
    let map = memory(&p, &p, 0x3000).unwrap();
    let calls = CallWrites::analyze(&p, &map);
    let known = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
    let original = p.routines.iter().find(|r| r.name == "ConvertSpan").unwrap();
    let generation = MirRoutineGeneration::initial();
    let snapshot =
        PostHomeAnalysisSnapshot::new_with_known_callees(original, generation, &known).unwrap();
    let facts = retention::ResidentFacts::analyze(original, &map, &calls).unwrap();
    let plan = indexed_store_plan(
        original,
        &PostHomeRewriteContext::new(&snapshot),
        &facts,
        &map,
        &calls,
    )
    .unwrap();
    let mut selected = original.clone();
    assert!(plan.apply(&mut selected, generation));
    for kind in 0..3 {
        let mut r = selected.clone();
        let exit = r.blocks.last().unwrap().id;
        let b = r
            .blocks
            .iter_mut()
            .find(|b| {
                b.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::Load {
                            src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                            ..
                        }
                    )
                })
            })
            .unwrap();
        let reload = b
            .ops
            .iter()
            .position(|op| {
                matches!(
                    op,
                    MirOp::Load {
                        src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                        ..
                    }
                )
            })
            .unwrap();
        if kind == 1 {
            b.ops.truncate(reload + 1);
            b.terminator = MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(exit),
                else_edge: MirEdge::plain(exit),
            };
        }
        if kind == 2 {
            if let MirOp::Load { src, .. } = &mut b.ops[reload] {
                *src = MirAddr::Direct(MirMem::Absolute(0xA0));
            }
        }
        let snapshot =
            PostHomeAnalysisSnapshot::new_with_known_callees(&r, generation, &known).unwrap();
        assert_eq!(
            result_reload_plan(&r, &PostHomeRewriteContext::new(&snapshot)).is_some(),
            kind == 0
        );
    }
}

#[test]
fn pointer_promotion_reconstructs_exits_without_growing_frames() {
    let p = fixture(
        &include_str!("../../../fixtures/runtime/pointer_retention.act").replace("\r\n", "\n"),
    );
    let selected =
        select_promotion_costed(p.clone(), &Mir6502Config::optimized(), 0x3000, false).unwrap();
    assert_ne!(selected, p);
    assert!(
        address_values::Cost::measure(&selected, 0x3000)
            .unwrap()
            .bytes
            < address_values::Cost::measure(&p, 0x3000).unwrap().bytes
    );
    for (a, b) in selected.routines.iter().zip(&p.routines) {
        assert_eq!(a.frame, b.frame);
    }
    let r = selected
        .routines
        .iter()
        .find(|r| r.name == "ScanFixed")
        .unwrap();
    assert!(r.blocks.iter().flat_map(|b| &b.ops).any(|op| matches!(
        op,
        MirOp::UpdateMem {
            op: MirUpdateOp::Inc,
            mem: MirMem::FixedZeroPage(_),
            width: MirWidth::Word
        }
    )));
    crate::mir6502::verify_program(&selected, MirPhase::PreEmission).unwrap();
}

#[test]
fn pointer_promotion_rejects_observation_escape_interference_and_live_exit_a() {
    let original = fixture(
        &include_str!("../../../fixtures/runtime/pointer_retention.act").replace("\r\n", "\n"),
    );
    for kind in 0..5 {
        let mut p = original.clone();
        let map = memory(&p, &p, 0x3000).unwrap();
        let observed = p.globals.iter().find(|g| g.name == "observed").unwrap().id;
        let r = p
            .routines
            .iter_mut()
            .find(|r| r.name == "ScanFixed")
            .unwrap();
        let (pointer, word_index, body_id) = r
            .blocks
            .iter()
            .find_map(|b| {
                b.ops.iter().enumerate().find_map(|(i, op)| match op {
                    MirOp::UpdateMem {
                        op: MirUpdateOp::Inc,
                        mem,
                        width: MirWidth::Word,
                    } => Some((mem.clone(), i, b.id)),
                    _ => None,
                })
            })
            .unwrap();
        let address = map.address(r.id, &pointer).unwrap();
        let b = r.blocks.iter_mut().find(|b| b.id == body_id).unwrap();
        match kind {
            0 => b.ops.insert(
                word_index + 1,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(pointer.clone()),
                    width: MirWidth::Byte,
                },
            ),
            1 => b.ops.insert(
                word_index + 1,
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirValue::StorageAddrByte {
                        mem: pointer.clone(),
                        byte: 0,
                    },
                    width: MirWidth::Byte,
                },
            ),
            2 => b.ops.insert(
                word_index + 1,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
                    width: MirWidth::Byte,
                },
            ),
            3 => b.ops.insert(
                word_index + 1,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(MirMem::Absolute(address)),
                    width: MirWidth::Byte,
                },
            ),
            _ => r.blocks.last_mut().unwrap().ops.insert(
                0,
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Global {
                        id: observed,
                        offset: 0,
                    }),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ),
        }
        let map = memory(&p, &p, 0x3000).unwrap();
        let calls = CallWrites::analyze(&p, &map);
        let known = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
        let r = p.routines.iter().find(|r| r.name == "ScanFixed").unwrap();
        assert!(
            promotion::try_promote(&p, r, &map, &calls, &known).is_none(),
            "kind={kind}"
        );
    }
}

#[test]
fn pointer_promotion_keeps_incoming_and_competing_pointer_scans() {
    for source in [
        "BYTE ARRAY buffer(512)\nBYTE observed\nPROC Scan(BYTE POINTER p)\nBYTE i\nFOR i=0 TO 31 DO\nobserved=p^\np==+1\nOD\nRETURN\nPROC Main()\nScan(buffer)\nRETURN\n",
        "BYTE ARRAY buffer(512)\nBYTE observed\nPROC Scan()\nBYTE POINTER p,q\nBYTE i\np=buffer q=buffer\nFOR i=0 TO 31 DO\nobserved=p^\nobserved=q^\np==+1 q==+1\nOD\nRETURN\nPROC Main()\nScan()\nRETURN\n",
        "BYTE ARRAY buffer(512)\nBYTE observed\nPROC Scan(BYTE count)\nBYTE POINTER p\nBYTE i\np=buffer i=0\nWHILE i<count DO\nobserved=p^\np==+1 i==+1\nOD\nRETURN\nPROC Main()\nScan(0)\nRETURN\n",
    ] {
        let p = fixture(source);
        let map = memory(&p, &p, 0x3000).unwrap();
        let calls = CallWrites::analyze(&p, &map);
        let known = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
        let r = p.routines.iter().find(|r| r.name == "Scan").unwrap();
        assert!(promotion::try_promote(&p, r, &map, &calls, &known).is_none());
    }
}

#[test]
fn replay_uses_proposal_writes_even_when_all_routine_ids_match() {
    let baseline = probe("lda #3\nsta.z $A0\nrts");
    let proposal = probe("lda #3\nsta.z $AC\nrts");
    let layout = memory(&proposal, &baseline, 0x3000).unwrap();
    let source = RewriteInput::new(&baseline);
    let changed = RewriteInput::new(&proposal);
    let trace = crate::mir6502::trace::Trace::disabled();
    let replay = |proofs: &RewriteInput<'_>| {
        apply_with_bounded_calls_traced(&baseline, proofs, &layout, false, false, false, false, &CounterHomes::default(), &trace)
            .unwrap().0
    };
    assert!(baseline.routines.iter().map(|r| r.id).eq(proposal.routines.iter().map(|r| r.id)));
    assert_ne!(replay(&source), baseline);
    assert_eq!(replay(&changed), baseline);
    assert_ne!(source.summaries(), changed.summaries());
    assert_eq!(changed.summaries(), &MirKnownCalleeSummaries::analyze_for_rewriting(&proposal));
}

const COPY_BYTES: &str = "PROC Copy(BYTE POINTER dest, src)
 BYTE i
 FOR i=0 TO 6 DO
  dest(i)=src(i)
 OD
RETURN
PROC Main()
 Copy($5100,$5500)
RETURN
";

#[test]
fn shared_index_requires_agreement_on_entry_and_backedge() {
    use crate::mir6502::analysis::{
        posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration,
    };
    let p = fixture(COPY_BYTES);
    assert!(p.routines.iter().any(shared_index::has_candidate));
    let map = memory(&p, &p, 0x3000).unwrap();
    let r = p.routines.iter().find(|r| r.name == "Copy").unwrap();
    let bi = r
        .blocks
        .iter()
        .position(|b| matches!(b.ops.first(), Some(MirOp::MaterializeIndexedAddress { .. })))
        .unwrap();
    let agrees = |r: &MirRoutine, map: &MirPhysicalMemory| {
        let snapshot = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
        let c = PostHomeRewriteContext::new(&snapshot);
        shared_index::capture(r, &r.blocks[bi], 0, &c, map)
            .is_some_and(|m| m.source != m.destination)
    };
    assert!(agrees(r, &map), "{r:#?}");
    assert!(!agrees(r, &MirPhysicalMemory::default()));
    let cfg = crate::mir6502::analysis::cfg::MirCfg::from_routine(r).unwrap();
    let incoming = cfg.predecessors(r.blocks[bi].id);
    assert_eq!(incoming.len(), 2);
    for pred in incoming {
        let mut changed = r.clone();
        let b = &mut changed.blocks[cfg.block_index(*pred).unwrap()];
        b.ops.insert(
            b.ops.len() - usize::from(matches!(b.ops.last(), Some(MirOp::Compare { .. }))),
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 7,
                width: MirWidth::Byte,
            },
        );
        assert!(!agrees(&changed, &map));
    }
    for n in [0, 2, 3, 4] {
        let mut changed = r.clone();
        match &mut changed.blocks[bi].ops[n] {
            MirOp::MaterializeIndexedAddress { scale, .. } => *scale = 2,
            MirOp::LoadIndirect { offset, .. } | MirOp::StoreIndirect { offset, .. } => *offset = 1,
            _ => panic!(),
        }
        assert!(!agrees(&changed, &map));
    }
}

// The materialization fixture precedes output selection. Exercise the
// post-placement pass with explicit, consecutive parameter bindings.
fn placed_pointers(text: &str, placements: [Option<u8>; 2]) -> MirProgram {
    place_pointers(fixture(text), placements)
}

fn place_pointers(mut p: MirProgram, placements: [Option<u8>; 2]) -> MirProgram {
    use crate::mir6502::ir::{MirParamBinding, MirParamHome};
    let frame = &mut p.routines[0].frame;
    assert_eq!(frame.params.len(), 2);
    let mut bindings = Vec::new();
    for (n, start) in placements.into_iter().enumerate() {
        let MirStorageBase::Param(param) = frame.params[n].base else {
            panic!()
        };
        let home = if let Some(low) = start {
            frame.reserve_named_lane(MirFixedZpSlot(low));
            frame.reserve_named_lane(MirFixedZpSlot(low + 1));
            MirParamHome::ZeroPage(MirFixedZpSlot(low))
        } else {
            MirParamHome::Inline
        };
        bindings.push(MirParamBinding { param, home });
    }
    frame.parameter_homes = Some(bindings);
    p
}

const MIX_BYTES: &str = "PROC Mix(BYTE POINTER src, dest)
 BYTE i
 FOR i=0 TO 4 DO
  dest(i)==!src(i)
 OD
RETURN
PROC Main()
 Mix($5500,$5100)
RETURN
";

#[test]
fn shared_index_transfer_preserves_live_spill_and_pointer_operands() {
    use crate::mir6502::analysis::{
        posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration,
    };
    let p = placed_pointers(MIX_BYTES, [Some(0xa0), Some(0xa2)]);
    let map = memory(&p, &p, 0x3000).unwrap();
    let (trial, _, _) = apply(&p, &p, &map, true, false).unwrap();
    let mut r = trial
        .routines
        .into_iter()
        .find(|r| r.name == "Mix")
        .unwrap();
    let b = r
        .blocks
        .iter_mut()
        .find(|b| {
            matches!(
                b.ops.get(1),
                Some(MirOp::Move {
                    dst: MirDef::Reg(MirReg::Y),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    ..
                })
            )
        })
        .unwrap();
    let id = b.id;
    let MirOp::Store {
        dst: tmp @ MirAddr::Direct(MirMem::ZeroPage(slot)),
        ..
    } = &b.ops[0]
    else {
        panic!("transfer must preserve the store")
    };
    let address = r
        .frame
        .zero_page_allocations
        .iter()
        .find(|a| a.slot == *slot)
        .unwrap()
        .start;
    let reload = MirOp::Load {
        dst: MirDef::Reg(MirReg::Y),
        src: tmp.clone(),
        width: MirWidth::Byte,
    };
    b.ops[1] = reload.clone();
    r.blocks
        .iter_mut()
        .find(|b| matches!(b.terminator, MirTerminator::Return))
        .unwrap()
        .ops
        .push(reload);
    let transfer = |r: &MirRoutine| {
        let snapshot = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
        let c = PostHomeRewriteContext::new(&snapshot);
        direct::transfer_index(
            r,
            r.blocks.iter().find(|b| b.id == id).unwrap(),
            0,
            &c,
            &map,
        )
    };
    assert_eq!(transfer(&r).unwrap().range, 1..2);
    let b = r.blocks.iter_mut().find(|b| b.id == id).unwrap();
    let MirOp::Load {
        src: MirAddr::FixedIndirectIndexedY { zp },
        ..
    } = &mut b.ops[2]
    else {
        panic!()
    };
    *zp = address;
    assert!(transfer(&r).is_none());
}

const RAM_COPY: &str = "PROC Copy(BYTE POINTER dest, src)
 BYTE i
 dest=$50FF
 src=$54FE
 FOR i=0 TO 7 DO
  dest(i)=src(i)
 OD
RETURN
PROC Main()
 Copy(0,0)
RETURN
";

fn shared_copy_plan(r: &MirRoutine, map: &MirPhysicalMemory) -> Option<IndexedStorePlan> {
    use crate::mir6502::analysis::{
        posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration,
    };
    let snapshot = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
    shared_index::plan(r, &PostHomeRewriteContext::new(&snapshot), map, None)
}

#[test]
fn shared_index_selects_only_proved_ram_and_rechecks_layout() {
    let residents = [Some(0xa0), Some(0xa2)];
    let p = placed_pointers(RAM_COPY, residents);
    assert!(!p.routines.iter().any(has_setup));
    let map = memory(&p, &p, 0x3000).unwrap();
    let r = &p.routines[0];
    let plan = shared_copy_plan(r, &map).unwrap();
    assert_eq!(plan.replacement.len(), 3);
    assert!(matches!(
        plan.replacement[1],
        MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xa2)
            },
            ..
        }
    ));
    assert!(matches!(
        plan.replacement[2],
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xa0)
            },
            ..
        }
    ));
    let mut stale = r.clone();
    assert!(
        !shared_copy_plan(r, &map)
            .unwrap()
            .apply(&mut stale, plan.generation.next())
    );
    stale
        .blocks
        .iter_mut()
        .find(|b| b.id == plan.block)
        .unwrap()
        .ops
        .remove(1);
    assert!(
        !shared_copy_plan(r, &map)
            .unwrap()
            .apply(&mut stale, plan.generation)
    );
    let mut moved = map.clone();
    moved.protect_execution_ranges(vec![(0x5000, 0x5001)]);
    assert!(shared_copy_plan(r, &moved).is_none());
    let mut config = Mir6502Config::optimized();
    config.enable_pointer_loop_retention = false;
    assert_eq!(select_costed(p.clone(), &config, 0x3000, false).unwrap(), p);
    config.enable_pointer_loop_retention = true;
    let selected = select_costed(p.clone(), &config, 0x3000, false).unwrap();
    assert_ne!(selected, p);
    assert_eq!(selected.routines[0].frame, r.frame);
}

#[test]
fn shared_index_parameters_with_and_without_an_exposed_destination() {
    let exposed = format!(
        "CARD address=$800\n{}",
        COPY_BYTES.replace(" BYTE i", " BYTE i\n address=@dest")
    );
    for (text, dest) in [(COPY_BYTES, Some(0xa0)), (exposed.as_str(), None)] {
        let p = placed_pointers(text, [dest, Some(0xa2)]);
        let map = memory(&p, &p, 0x3000).unwrap();
        let r = &p.routines[0];
        let pair = |i: usize| {
            let MirStorageBase::Param(id) = r.frame.params[i].base else {
                panic!()
            };
            r.frame
                .object_pointer_pair(&MirMem::Param { id, offset: 0 })
                .map(|zp| zp.0)
        };
        assert_eq!((pair(0), pair(1)), (dest, Some(0xa2)));
        assert!(shared_index::has_candidate(r));
        assert!(shared_copy_plan(r, &map).is_none());
    }
}

#[test]
fn shared_index_rejects_explicit_device_and_unresolved_ranges() {
    let residents = [Some(0xa0), Some(0xa2)];
    for text in [
        RAM_COPY.replace("$50FF", "$D0FF"),
        RAM_COPY.replace("$54FE", "$D0FF"),
        RAM_COPY.replace("$50FF", "$FFFF"),
        RAM_COPY.replace("$54FE", "$7FFF"),
    ] {
        let q = placed_pointers(&text, residents);
        let map = memory(&q, &q, 0x3000).unwrap();
        assert!(shared_copy_plan(&q.routines[0], &map).is_none(), "{text}");
    }
}

#[test]
fn shared_index_protects_scratch_lanes_y_and_flags() {
    let p = placed_pointers(RAM_COPY, [Some(0xa0), Some(0xa2)]);
    let map = memory(&p, &p, 0x3000).unwrap();
    let r = &p.routines[0];
    let plan = shared_copy_plan(r, &map).unwrap();
    let block = r.blocks.iter().position(|b| b.id == plan.block).unwrap();
    let end = plan.index + plan.original.len();
    let mut changed = r.clone();
    changed.blocks.last_mut().unwrap().ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x87))),
        src: MirValue::Def(MirDef::Reg(MirReg::Y)),
        width: MirWidth::Byte,
    });
    assert!(matches!(
        shared_copy_plan(&changed, &map).unwrap().replacement.last(),
        Some(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::Y),
            value: 0,
            ..
        })
    ));
    for slot in 0xaa..=0xad {
        let mut changed = r.clone();
        changed.blocks[block].ops.insert(
            end,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
                width: MirWidth::Byte,
            },
        );
        assert!(shared_copy_plan(&changed, &map).is_none());
    }
    for flag in [
        MirFlagTest::CSet,
        MirFlagTest::VSet,
        MirFlagTest::ZSet,
        MirFlagTest::NSet,
    ] {
        let mut changed = r.clone();
        let exit = changed.blocks.last().unwrap().id;
        let MirTerminator::Jump(back) = changed.blocks[block].terminator.clone() else {
            panic!()
        };
        changed.blocks[block].ops.truncate(end);
        changed.blocks[block].terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(flag.clone()),
            then_edge: back,
            else_edge: MirEdge::plain(exit),
        };
        let plan = shared_copy_plan(&changed, &map);
        if matches!(flag, MirFlagTest::NSet | MirFlagTest::ZSet) {
            assert!(matches!(
                plan.unwrap().replacement.last(),
                Some(MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::Y),
                    value: 0,
                    ..
                })
            ));
        } else {
            assert!(plan.is_none());
        }
    }
}

#[test]
fn shared_index_reloads_ordinary_destination_and_rejects_unreserved_pairs() {
    let p = placed_pointers(RAM_COPY, [None, Some(0xfe)]);
    let map = memory(&p, &p, 0x3000).unwrap();
    let r = &p.routines[0];
    let plan = shared_copy_plan(r, &map).unwrap();
    assert_eq!(plan.replacement.len(), 7);
    for lane in 0..2 {
        assert!(
            matches!(plan.replacement[1+2*lane],MirOp::Load {src:MirAddr::Direct(MirMem::Param{offset,..}),..} if usize::from(offset)==lane)
        );
    }
    assert!(matches!(
        plan.replacement[5],
        MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xfe)
            },
            ..
        }
    ));
    let mut broken = r.clone();
    broken.frame.fixed_zero_page.retain(|s| s.0 != 0xff);
    assert!(shared_copy_plan(&broken, &map).is_none());
    broken.frame.parameter_homes.as_mut().unwrap()[1].home =
        crate::mir6502::ir::MirParamHome::ZeroPage(MirFixedZpSlot(0xff));
    assert!(shared_copy_plan(&broken, &map).is_none());
}

#[test]
fn shared_index_reuses_zero_without_changing_addresses_or_live_nz() {
    use crate::mir6502::analysis::{
        posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration,
    };
    let p = placed_pointers(COPY_BYTES, [None, Some(0xae)]);
    let map = memory(&p, &p, 0x3000).unwrap();
    let r = &p.routines[0];
    let find = |r: &MirRoutine| {
        let snapshot = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
        shared_index::reuse_zero(r, &PostHomeRewriteContext::new(&snapshot), &map)
    };
    let plan = find(r).unwrap();
    assert_eq!(plan.original[..4], plan.replacement[..4]);
    assert!(matches!(
        plan.replacement[4],
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xaa)
            },
            ..
        }
    ));
    for flag in [MirFlagTest::ZSet, MirFlagTest::NSet] {
        let mut changed = r.clone();
        let exit = changed.blocks.last().unwrap().id;
        let b = changed
            .blocks
            .iter_mut()
            .find(|b| b.id == plan.block)
            .unwrap();
        b.ops.truncate(plan.index + plan.original.len());
        b.terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(flag),
            then_edge: MirEdge::plain(exit),
            else_edge: MirEdge::plain(exit),
        };
        assert!(find(&changed).is_none());
    }
}

#[test]
fn rotated_counter_requires_original_ownership_and_mapped_lanes() {
    use crate::mir6502::analysis::counted_loops::rotated::{CounterHomes, disjoint};
    let p = fixture(MIX_BYTES);
    let r = &p.routines[0];
    let MirStorageBase::Local(id) = r.frame.locals[0].base else {
        panic!()
    };
    let cell = MirMem::Local { id, offset: 0 };
    let homes = CounterHomes::collect(&p);
    let map = memory(&p, &p, 0x3000).unwrap();
    let addr = homes.address(r, &cell, &map).unwrap();
    assert!(homes.address(r, &MirMem::Absolute(addr), &map).is_none());
    assert!(
        homes
            .address(r, &cell, &MirPhysicalMemory::default())
            .is_none()
    );
    let mut exposed = p.clone();
    exposed.routines[0].blocks[0].ops.push(MirOp::LeaAddr {
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Word,
        target: cell.clone(),
    });
    assert!(
        CounterHomes::collect(&exposed)
            .address(r, &cell, &map)
            .is_none()
    );
    let read = |address| MirOp::Load {
        src: MirAddr::Direct(MirMem::Absolute(address)),
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Word,
    };
    assert!(!disjoint(&read(addr - 1), r.id, addr, &map));
    assert!(disjoint(&read(addr + 1), r.id, addr, &map));
    let mut changed = map.clone();
    changed.protect_execution_ranges(vec![(addr, addr + 1)]);
    assert!(homes.address(r, &cell, &changed).is_none());
}

#[test]
fn rotated_counter_y_preserves_scratch_and_rejects_live_state() {
    use crate::mir6502::analysis::effects::classify_op;
    let source = placed_pointers(MIX_BYTES, [Some(0xa0), Some(0xa2)]);
    let map = memory(&source, &source, 0x3000).unwrap();
    let (trial, _, _) = apply(&source, &source, &map, true, false).unwrap();
    let r = &trial.routines[0];
    let homes = CounterHomes::collect(&source);
    let select =
        |r: &mut MirRoutine| cfg::rotated::select(r, &homes, &map, &mut Default::default());
    let mut selected = r.clone();
    assert_eq!(select(&mut selected), 1, "{r:#?}");
    assert_eq!(select(&mut selected), 0);
    let body = selected
        .blocks
        .iter()
        .find(|b| matches!(b.ops.last(), Some(MirOp::UpdateReg { reg: MirReg::Y, .. })))
        .unwrap();
    assert!(matches!(
        &body.ops[0],
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::ZeroPage(_)),
            src: MirValue::Def(MirDef::Reg(MirReg::Y)),
            ..
        }
    ));
    let exit = selected
        .blocks
        .iter()
        .find(|b| matches!(b.terminator, MirTerminator::Return))
        .unwrap();
    let MirOp::Store {
        dst: MirAddr::Direct(mem @ MirMem::Local { .. }),
        ..
    } = &exit.ops[0]
    else {
        panic!()
    };
    assert!(body.ops.iter().all(|op| !classify_op(op).memory.reads(mem)));
    for reg in [MirReg::A, MirReg::Y] {
        let mut changed = r.clone();
        let b = changed.blocks.iter_mut().find(|b| b.id == exit.id).unwrap();
        b.ops.insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x7000)),
                src: MirValue::Def(MirDef::Reg(reg)),
                width: MirWidth::Byte,
            },
        );
        let saved = changed.clone();
        assert_eq!(select(&mut changed), 0);
        assert_eq!(changed, saved);
    }
    let mut changed = r.clone();
    let b = changed.blocks.iter_mut().find(|b| b.id == body.id).unwrap();
    b.ops.insert(
        0,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 3,
            width: MirWidth::Byte,
        },
    );
    assert_eq!(select(&mut changed), 0);
}

#[test]
fn rotated_counter_x_keeps_full_addresses_and_protects_callers() {
    let source = placed_pointers(COPY_BYTES, [None, Some(0xae)]);
    let map = memory(&source, &source, 0x3000).unwrap();
    let (trial, _, _) = apply(&source, &source, &map, true, false).unwrap();
    let homes = CounterHomes::collect(&source);
    let select =
        |r: &mut MirRoutine| cfg::rotated::select(r, &homes, &map, &mut Default::default());
    let mut selected = trial.clone();
    assert_eq!(select(&mut selected.routines[0]), 1);
    let body = selected.routines[0]
        .blocks
        .iter()
        .find(|b| matches!(b.ops.last(), Some(MirOp::UpdateReg { reg: MirReg::X, .. })))
        .unwrap();
    let old = &trial.routines[0]
        .blocks
        .iter()
        .find(|b| b.id == body.id)
        .unwrap()
        .ops;
    assert_eq!(old[0], body.ops[1]);
    assert_eq!(old[2..5], body.ops[3..6]);
    let before = MirKnownCalleeSummaries::analyze_for_rewriting(&trial);
    let after = MirKnownCalleeSummaries::analyze_for_rewriting(&selected);
    assert!(cfg::rotated::exits_preserved(&trial, &before, &after));
    let use_x = MirOp::Store {
        dst: MirAddr::Direct(MirMem::Absolute(0x7000)),
        src: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
    };
    let mut changed = trial.clone();
    let block = changed.routines[1]
        .blocks
        .iter_mut()
        .find(|b| b.ops.iter().any(|op| matches!(op, MirOp::Call { .. })))
        .unwrap();
    let index = block
        .ops
        .iter()
        .position(|op| matches!(op, MirOp::Call { .. }))
        .unwrap();
    block.ops.insert(index + 1, use_x.clone());
    assert!(!cfg::rotated::exits_preserved(&changed, &before, &after));
    let mut r = trial.routines[0].clone();
    r.blocks
        .iter_mut()
        .find(|b| matches!(b.terminator, MirTerminator::Return))
        .unwrap()
        .ops
        .insert(0, use_x);
    assert_eq!(select(&mut r), 0);
}

#[test]
fn rotated_counter_diamond_requires_both_paths_and_remaps_compare() {
    let source = fixture(
        "BYTE ARRAY wave(160)=$5301
CARD base=$0800
PROC WriteRows()
 BYTE POINTER dest
 BYTE row,pixels
 dest=base
 FOR row=0 TO 159 DO
  pixels=wave(row) RSH 2
  IF pixels AND 1 THEN dest(2)=97 ELSE dest(2)=96 FI
  dest(1)=pixels RSH 1
  dest==+3
 OD
RETURN
PROC Main()
 WriteRows()
RETURN
",
    );
    let homes = CounterHomes::collect(&source);
    let map = memory(&source, &source, 0x3000).unwrap();
    let select =
        |r: &mut MirRoutine| cfg::rotated::select(r, &homes, &map, &mut Default::default());
    let original = &source.routines[0];
    let mut r = original.clone();
    assert_eq!(select(&mut r), 1, "{original:?}");
    let branch = r
        .blocks
        .iter()
        .find(|b| {
            matches!(
                b.ops.first(),
                Some(MirOp::Load {
                    src: MirAddr::AbsoluteIndexedX { .. },
                    ..
                })
            )
        })
        .unwrap();
    let MirTerminator::Branch {
        cond: crate::mir6502::ir::MirCond::FusedCompare { producer, .. },
        then_edge,
        else_edge,
    } = &branch.terminator
    else {
        panic!()
    };
    assert!(matches!(
        branch.ops[producer.op_index],
        MirOp::Compare { .. }
    ));
    let latch = original
        .blocks
        .iter()
        .find(|b| matches!(b.ops.last(), Some(MirOp::UpdateMem { .. })))
        .unwrap();
    for id in [then_edge.target, else_edge.target] {
        for op in [
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value: 0,
                width: MirWidth::Byte,
            },
            latch.ops.last().unwrap().clone(),
        ] {
            let mut changed = original.clone();
            changed
                .blocks
                .iter_mut()
                .find(|b| b.id == id)
                .unwrap()
                .ops
                .push(op);
            assert_eq!(select(&mut changed), 0);
        }
    }
    let mut stale = original.clone();
    let test = stale.blocks.iter_mut().find(|b| b.id == branch.id).unwrap();
    let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        ..
    } = &mut test.terminator
    else {
        panic!()
    };
    producer.op_index -= 1;
    assert_eq!(select(&mut stale), 0);
    let mut observed = original.clone();
    observed
        .blocks
        .iter_mut()
        .find(|b| b.id == then_edge.target)
        .unwrap()
        .ops
        .insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x7000)),
                src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                width: MirWidth::Byte,
            },
        );
    assert_eq!(select(&mut observed), 0);
}

const MASK_ROWS: &str = "BYTE ARRAY masks(256)=$500B, pixels(256)=$510B
BYTE start=$0800
PROC Merge(BYTE POINTER dest, unused)
 BYTE row,col,index,mask,pixel
 index=start
 FOR row=1 TO 16 DO
  FOR col=0 TO 2 DO
   mask=masks(index)
   pixel=pixels(index)
   dest(col)=(dest(col) AND mask) OR pixel
   index==+1
  OD
  dest==+40
 OD
RETURN
PROC Main()
 Merge($54FE,$5500)
RETURN
";

#[test]
fn pointer_retention_masked_merge_requires_complete_capture_and_last_use() {
    let source = placed_pointers(MASK_ROWS, [Some(0xa0), None]);
    let map = memory(&source, &source, 0x3000).unwrap();
    let direct = |p: &MirProgram, map: &MirPhysicalMemory| {
        let (p, stats, _) = apply(p, p, map, true, false).unwrap();
        let r = &p.routines[0];
        let count = stats.count_for(r.id, "pointer-direct-home");
        (count, r.clone())
    };
    let (count, r) = direct(&source, &map);
    assert_eq!(count, 1, "{r:?}");
    let indirect = |ops: &[MirOp], lo| {
        ops.windows(4).any(|w| {
            matches!(w, [
                MirOp::Load { src: MirAddr::FixedIndirectIndexedY { zp: a }, .. },
                MirOp::Binary { op: MirBinaryOp::And, .. },
                MirOp::Binary { op: MirBinaryOp::Or, .. },
                MirOp::Store { dst: MirAddr::FixedIndirectIndexedY { zp: b }, .. }
            ] if a.0 == lo && a == b)
        })
    };
    let body = r.blocks.iter().find(|b| indirect(&b.ops, 0xa0)).unwrap();
    assert!(
        body.ops.windows(2).any(|w| matches!(
            w,
            [
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::Y),
                    src: MirAddr::Direct(MirMem::Local { .. }),
                    ..
                },
                MirOp::Load {
                    src: MirAddr::FixedIndirectIndexedY { .. },
                    ..
                },
            ]
        )),
        "{:?}",
        body.ops
    );
    let b = source.routines[0]
        .blocks
        .iter()
        .find(|b| indirect(&b.ops, 0xac))
        .unwrap();
    let i = b.ops.windows(4).position(|w| indirect(w, 0xac)).unwrap();
    // A later reload must retain the virtual staging store, even though
    // both accesses can still use the resident pair.
    let mut live = source.clone();
    let bb = live.routines[0]
        .blocks
        .iter_mut()
        .find(|bb| bb.id == b.id)
        .unwrap();
    let MirOp::Load {
        src: MirAddr::Direct(tmp @ MirMem::ZeroPage(_)),
        ..
    } = &b.ops[i - 1]
    else {
        panic!()
    };
    bb.ops.insert(
        i + 4,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(tmp.clone()),
            width: MirWidth::Byte,
        },
    );
    let (count, retained) = direct(&live, &map);
    assert_eq!(count, 1);
    let retained = retained.blocks.iter().find(|bb| bb.id == b.id).unwrap();
    assert!(
        retained
            .ops
            .iter()
            .any(|op| matches!(op,MirOp::Store{dst:MirAddr::Direct(mem),..} if mem==tmp))
    );
    let changed = |at, op| {
        let mut p = source.clone();
        let block = p.routines[0]
            .blocks
            .iter_mut()
            .find(|bb| bb.id == b.id)
            .unwrap();
        block.ops.insert(at, op);
        assert_eq!(direct(&p, &map).0, 0);
    };
    changed(
        i + 2,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::Y),
            value: 42,
            width: MirWidth::Byte,
        },
    );
    for (lane, scratch) in [(0xa0, 0xac), (0xa1, 0xad)] {
        changed(
            i + 2,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(lane))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        );
        changed(
            i + 4,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Absolute(scratch)),
                width: MirWidth::Byte,
            },
        );
    }
    let missing = placed_pointers(MASK_ROWS, [None, None]);
    assert_eq!(direct(&missing, &map).0, 0);
    let moved = placed_pointers(MASK_ROWS, [Some(0xae), None]);
    assert_eq!(direct(&moved, &map).0, 0);
}

#[test]
fn rotated_counter_column_retargets_only_a_closed_table_index_use() {
    let source = placed_pointers(MASK_ROWS, [Some(0xa0), None]);
    let map = memory(&source, &source, 0x3000).unwrap();
    let homes = CounterHomes::collect(&source);
    let (trial, _, _) = apply(&source, &source, &map, true, false).unwrap();
    let original = &trial.routines[0];
    let select =
        |r: &mut MirRoutine| cfg::rotated::select(r, &homes, &map, &mut Default::default());
    let mut r = original.clone();
    assert_eq!(select(&mut r), 1);
    let b = r
        .blocks
        .iter()
        .find(|b| matches!(b.ops.last(), Some(MirOp::UpdateReg { reg: MirReg::Y, .. })))
        .unwrap();
    assert!(matches!(
        b.ops[0],
        MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            ..
        }
    ));
    assert_eq!(
        b.ops
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::Load {
                    src: MirAddr::AbsoluteIndexedX { .. },
                    ..
                }
            ))
            .count(),
        2
    );
    assert_eq!(
        b.ops
            .iter()
            .filter(|op| matches!(op, MirOp::UpdateMem { .. }))
            .count(),
        1
    );
    for reg in [MirReg::Y, MirReg::X] {
        let mut changed = original.clone();
        let body = changed.blocks.iter_mut().find(|bb| bb.id == b.id).unwrap();
        let i = if reg == MirReg::Y {
            3
        } else {
            body.ops.len() - 1
        };
        body.ops.insert(
            i,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x7000)),
                src: MirValue::Def(MirDef::Reg(reg)),
                width: MirWidth::Byte,
            },
        );
        let saved = changed.clone();
        assert_eq!(select(&mut changed), 0);
        assert_eq!(changed, saved);
        assert!(body_has_resident_merge(&changed));
    }
    fn body_has_resident_merge(r: &MirRoutine) -> bool {
        r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::FixedIndirectIndexedY {
                        zp: MirFixedZpSlot(0xa0)
                    },
                    ..
                }
            )
        })
    }
}

#[test]
fn rotated_counter_replay_requires_the_original_ownership_and_current_map() {
    use crate::mir6502::trace::Trace;
    let input = placed_pointers(MIX_BYTES, [Some(0xa0), Some(0xa2)]);
    let map = memory(&input, &input, 0x3000).unwrap();
    let homes = CounterHomes::collect(&input);
    let trace = Trace::disabled();
    let mut config = Mir6502Config::optimized();
    config.enable_pointer_call_retention = false;
    let apply_candidate = |cfg| {
        apply_with_bounded_calls_traced(
            &input,
            &RewriteInput::new(&input),
            &map,
            cfg,
            false,
            false,
            false,
            &homes,
            &trace,
        )
        .unwrap()
    };
    let (selected, stats, _) = apply_candidate(true);
    let r = &selected.routines[0];
    assert_eq!(stats.count_for(r.id, "rotated-counter-y"), 1);
    let (_, call_only, _) = apply_candidate(false);
    assert_eq!(call_only.count_for(r.id, "rotated-counter-y"), 0);
    let replay = |map: &MirPhysicalMemory, homes: &CounterHomes| {
        replay_selected(&input, &selected, map, &config, false, homes, &trace)
    };
    assert!(replay(&map, &homes));
    assert!(!replay(&map, &CounterHomes::default()));
    let final_store = r
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find_map(|op| match op {
            MirOp::Store {
                dst: MirAddr::Direct(m @ MirMem::Local { .. }),
                src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                ..
            } => Some(m),
            _ => None,
        })
        .unwrap();
    let address = map.address(r.id, final_store).unwrap();
    let mut stale = map.clone();
    stale.protect_execution_ranges(vec![(address, address + 1)]);
    assert!(!replay(&stale, &homes));
}

const MASKED_GUARD: &str =
    include_str!("../../../tools/vm-runtime-tests/tests/fixtures/masked_rows.act");

fn placed_rows() -> MirProgram {
    place_rows(fixture(MASKED_GUARD))
}

fn place_rows(mut p: MirProgram) -> MirProgram {
    use crate::mir6502::ir::{MirLocalBinding, MirLocalHome};
    let frame = &mut p.routines[0].frame;
    let mut bindings = vec![];
    for (n, start) in [0xa0, 0xa2, 0xa3, 0xc0, 0xc1, 0xc2].into_iter().enumerate() {
        let MirStorageBase::Local(local) = frame.locals[n].base else {
            panic!()
        };
        for i in 0..frame.locals[n].storage_size {
            frame.reserve_named_lane(MirFixedZpSlot(start + i as u8));
        }
        bindings.push(MirLocalBinding {
            local,
            home: MirLocalHome::ZeroPage(MirFixedZpSlot(start)),
        });
    }
    frame.local_homes = Some(bindings);
    p
}

#[test]
fn masked_rows_require_complete_guard_and_current_pair() {
    use crate::mir6502::analysis::{cfg::MirCfg, counted_loops::rotated};
    let source = placed_rows();
    let map = memory(&source, &source, 0x3000).unwrap();
    let homes = CounterHomes::collect(&source);
    let (trial, _, _) = apply(&source, &source, &map, true, false).unwrap();
    let original = &trial.routines[0];
    let analyze = |r: &MirRoutine, map: &MirPhysicalMemory| {
        let cfg = MirCfg::from_routine(r).unwrap();
        r.blocks.iter().find_map(|test| {
            let inner = rotated::recognize(r, &cfg, test)?;
            rotated::masked::analyze(r, &cfg, &inner, &homes, map)
        })
    };
    let rows = analyze(original, &map)
        .unwrap_or_else(|| panic!("{}", crate::mir6502::printer::format_routine(original)));
    assert!(rows.reorder);
    assert_eq!(rows.rows, 16);
    let mut stale = map.clone();
    stale.protect_execution_ranges(vec![(0x5658, 0x5659)]);
    assert!(analyze(original, &stale).is_none());
    let mut invalid = original.clone();
    let setup = invalid
        .blocks
        .iter_mut()
        .find(|b| b.id == rows.setup)
        .unwrap();
    setup.ops.insert(0, setup.ops[3].clone());
    assert!(analyze(&invalid, &map).is_none());
    let mut invalid = original.clone();
    let setup = invalid
        .blocks
        .iter_mut()
        .find(|b| b.id == rows.setup)
        .unwrap();
    setup.ops.swap(0, 2);
    assert!(analyze(&invalid, &map).is_none());
    let mut invalid = original.clone();
    invalid.blocks[0].terminator =
        crate::mir6502::ir::MirTerminator::Jump(MirEdge::plain(rows.setup));
    assert!(analyze(&invalid, &map).is_none());
}

fn masked_trial(input: &MirProgram, map: &MirPhysicalMemory) -> (MirProgram, MirPeepholeStats) {
    let (trial, stats, _) = apply_with_bounded_calls_traced(
        input,
        &RewriteInput::new(input),
        map,
        true,
        false,
        false,
        false,
        &CounterHomes::collect(input),
        &crate::mir6502::trace::Trace::disabled(),
    )
    .unwrap();
    (trial, stats)
}

#[test]
fn masked_direct_protects_later_local_reads_and_physical_observers() {
    use crate::mir6502::ir::*;
    let input = placed_rows();
    let map = memory(&input, &input, 0x3000).unwrap();
    let id = input.routines[0].id;
    let selected =
        |p: &MirProgram, m: &MirPhysicalMemory| masked_trial(p, m).1.count_for(id, "masked-direct");
    assert_eq!(selected(&input, &map), 1);
    let mut stale = map.clone();
    stale.protect_execution_ranges(vec![(0x5000, 0x5100)]);
    assert_eq!(selected(&input, &stale), 0);
    for mem in [
        MirMem::Local {
            id: crate::nir::LocalId(4),
            offset: 0,
        },
        MirMem::Absolute(0xc2),
        MirMem::FixedZeroPage(MirFixedZpSlot(0xc1)),
    ] {
        let mut p = input.clone();
        let other = usize::from(!matches!(mem, MirMem::Local { .. }));
        p.routines[other]
            .blocks
            .last_mut()
            .unwrap()
            .ops
            .push(MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            });
        assert_eq!(selected(&p, &map), 0);
    }
    let mut p = input.clone();
    p.routines[1].blocks[0].ops.insert(
        0,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::AbsoluteIndexedX {
                base: MirMem::Absolute(0x80),
            },
            width: MirWidth::Byte,
        },
    );
    assert_eq!(selected(&p, &map), 0);
}

#[test]
fn masked_index_lifetime_is_independent_of_direct_operands() {
    use crate::mir6502::ir::*;
    let input = placed_rows();
    let map = memory(&input, &input, 0x3000).unwrap();
    let id = input.routines[0].id;
    let check = |p: &MirProgram, expected: [usize; 3]| {
        let (_, stats) = masked_trial(p, &map);
        assert_eq!(
            ["masked-direct", "masked-index-row", "masked-index-nest"]
                .map(|rule| stats.count_for(id, rule)),
            expected
        );
    };
    check(&input, [1, 0, 1]);
    let mut row = input.clone();
    let transition = row.routines[0]
        .blocks
        .iter_mut()
        .find(|b| matches!(b.ops.first(), Some(MirOp::AddByteToWordMem { .. })))
        .unwrap();
    transition.ops.insert(
        1,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 7,
            width: MirWidth::Byte,
        },
    );
    check(&row, [1, 1, 0]);
    let mut persistent = input.clone();
    let read = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::Absolute(0xc2)),
        width: MirWidth::Byte,
    };
    persistent.routines[1].blocks[0].ops.insert(0, read.clone());
    check(&persistent, [0, 0, 1]);
    row.routines[1].blocks[0].ops.insert(0, read);
    check(&row, [0, 0, 0]); // loading and storing X per row alone would grow the loop

    let mut changed = input.clone();
    let consume = MirOp::Store {
        dst: MirAddr::Direct(MirMem::Absolute(0x7000)),
        src: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
    };
    changed.routines[0]
        .blocks
        .last_mut()
        .unwrap()
        .ops
        .push(consume.clone());
    // X is live through the original Y-indexed loads, so even the
    // earlier column-in-Y substitution must leave this loop alone.
    check(&changed, [0, 0, 0]);
    let mut changed = input.clone();
    let caller = &mut changed.routines[1];
    let b = caller
        .blocks
        .iter_mut()
        .find(|b| b.ops.iter().any(|op| matches!(op, MirOp::Call { .. })))
        .unwrap();
    b.ops.push(consume);
    check(&changed, [1, 0, 0]);
}

#[test]
fn masked_index_protects_x_forwarded_by_tail_call() {
    use crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries;
    use crate::mir6502::ir::*;
    let mut p = fixture(
        "BYTE i PROC First() i==+1 RETURN PROC Next() First() RETURN PROC Main() Next() RETURN",
    );
    let id = p.routines[0].id;
    let observed = |p: &MirProgram| {
        cfg::rotated::observed_x(p, &MirKnownCalleeSummaries::analyze_for_rewriting(p), None)
            .contains(&id)
    };
    assert!(!observed(&p));
    p.routines[2]
        .blocks
        .last_mut()
        .unwrap()
        .ops
        .push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x7000)),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        });
    assert!(observed(&p));
    p.routines[1]
        .blocks
        .last_mut()
        .unwrap()
        .ops
        .push(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 3,
            width: MirWidth::Byte,
        });
    assert!(!observed(&p));
    p.routines[1].blocks.last_mut().unwrap().ops.pop();
    p.routines[2].blocks.last_mut().unwrap().ops.pop();
    p.routines[1].abi = MirRoutineAbi::ActionObservable;
    assert!(observed(&p));
}

#[test]
fn masked_scratch_keeps_one_guarded_write_and_declines_observers() {
    use crate::mir6502::ir::*;
    use crate::mir6502::late_cleanup::{MaskedReads, scratch_read_aliases};
    let source = placed_rows();
    let map = memory(&source, &source, 0x3000).unwrap();
    let (mut input, _, _) = apply(&source, &source, &map, true, false).unwrap();
    // The simple fixture normally loses private scratch during pointer
    // retention. Exercise the other legal input to the counter selector.
    let r = &mut input.routines[0];
    let allocation = &r.frame.zero_page_allocations[0];
    let tmp = MirMem::ZeroPage(allocation.slot);
    let addr = u16::from(allocation.start.0);
    let a = MirDef::Reg(MirReg::A);
    let y = MirDef::Reg(MirReg::Y);
    let save = |src| MirOp::Store {
        dst: MirAddr::Direct(tmp.clone()),
        src: MirValue::Def(src),
        width: MirWidth::Byte,
    };
    let body = r
        .blocks
        .iter_mut()
        .find(|b| {
            matches!(
                b.ops.get(6),
                Some(MirOp::Load {
                    src: MirAddr::FixedIndirectIndexedY { .. },
                    ..
                })
            )
        })
        .unwrap();
    let MirOp::Load { dst, .. } = &mut body.ops[5] else {
        panic!()
    };
    assert_eq!(*dst, y);
    *dst = a.clone();
    body.ops.splice(
        6..6,
        [
            save(a.clone()),
            MirOp::Move {
                dst: y.clone(),
                src: MirValue::Def(a.clone()),
                width: MirWidth::Byte,
            },
        ],
    );
    let run = |p: &MirProgram, expected| {
        let trace = crate::mir6502::trace::Trace::disabled();
        let aliases = scratch_read_aliases(p, &map, &trace);
        let reads = MaskedReads::new(p, p, &map, &aliases);
        let mut stats = MirPeepholeStats::with_trace(&trace);
        let mut trial = p.routines[0].clone();
        cfg::rotated::select_with_reads(
            &mut trial,
            &CounterHomes::collect(p),
            &map,
            &mut stats,
            false,
            &|| Some(&reads),
            &|_| true,
        );
        assert_eq!(
            stats.count_for(trial.id, "masked-scratch-entry"),
            expected,
            "{}",
            crate::mir6502::printer::format_routine(&trial)
        );
        trial
    };
    for width in [1, 3] {
        let mut p = input.clone();
        let test = p.routines[0]
            .blocks
            .iter_mut()
            .find(|b| {
                matches!(
                    b.ops.get(1),
                    Some(MirOp::Compare {
                        right: MirValue::ConstU8(3),
                        ..
                    })
                )
            })
            .unwrap();
        let MirOp::Compare { right, .. } = &mut test.ops[1] else {
            unreachable!()
        };
        *right = MirValue::ConstU8(width);
        let trial = run(&p, 1);
        let stores: Vec<_> = trial
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| {
                matches!(op, MirOp::Store { dst: MirAddr::Direct(mem), .. } if mem == &tmp)
            })
            .collect();
        assert_eq!(stores, [&save(a.clone())]);
        assert!(trial.blocks.iter().any(|b| b.ops.windows(3).any(
            |ops| matches!(ops[0],MirOp::LoadImm{value,..} if value==u16::from(width-1))
                && ops[1] == save(a.clone())
                && matches!(ops[2], MirOp::LoadImm { value: 1, .. })
        )));
    }
    let mut p = input.clone();
    p.routines[1].blocks[0].ops.insert(
        0,
        MirOp::Load {
            dst: a.clone(),
            src: MirAddr::Direct(MirMem::Absolute(addr)),
            width: MirWidth::Byte,
        },
    );
    let trial = run(&p, 0);
    assert!(
        trial
            .blocks
            .iter()
            .any(|b| b.ops.contains(&save(y.clone())))
    );
    p.routines[1].blocks[0].ops[0] = MirOp::Store {
        dst: MirAddr::Direct(MirMem::Absolute(addr)),
        src: MirValue::Def(a.clone()),
        width: MirWidth::Byte,
    };
    run(&p, 0);
    for op in [
        save(a.clone()),
        MirOp::Load {
            dst: a,
            src: MirAddr::Direct(tmp.clone()),
            width: MirWidth::Byte,
        },
    ] {
        let mut p = input.clone();
        let transition = p.routines[0]
            .blocks
            .iter_mut()
            .find(|b| matches!(b.ops.first(), Some(MirOp::AddByteToWordMem { .. })))
            .unwrap();
        transition.ops.insert(1, op);
        run(&p, 0);
    }
}

fn mask_table(selected: &MirProgram) -> crate::nir::SymbolId {
    use crate::mir6502::ir::*;
    selected.routines[0]
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find_map(|op| match op {
            MirOp::BinaryDirectIndexedByte {
                source:
                    MirByteIndexedSource::Absolute {
                        base: MirMem::Global { id, .. },
                        ..
                    },
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap()
}

#[atari_test::case]
fn standalone_validation_pointer_rechecks_a_moved_mask_table() {
    use crate::mir6502::{self as mir, late_cleanup::preservation::{Family, Preservation}};
    use crate::runtime::Runtime;
    let rt = Runtime::Standalone;
    let input = mir::selection::transaction_tests::source(MASKED_GUARD);
    let mut config = Mir6502Config {
        enable_pointer_call_retention: false, enable_pointer_loop_retention: false,
        enable_pointer_promotion: false, ..Mir6502Config::optimized()
    };
    let program = mir::materialize_program_with_origin_and_runtime(
        mir::lower_program(&input).unwrap(), &config, 0x3000, rt,
    ).unwrap();
    let before = place_rows(program);
    let map = memory(&before, &before, 0x3000).unwrap();
    config.enable_pointer_loop_retention = true;
    config.enable_native_indexed_copy = false;
    let t = mir::trace::Trace::disabled().output_request(rt, true);
    let mut h = Preservation::new(true);
    h.counters = CounterHomes::collect(&before).for_runtime(rt);
    h.start_history(&t);
    let (selected, _, _) = apply_with_bounded_calls_traced(
        &before, &RewriteInput::new(&before), &map, true, false, false, false, &h.counters, &t,
    ).unwrap();
    let selected = h.select(Family::PointerRetention, before, |_| Ok(selected)).unwrap();
    let mut alias = map.clone();
    alias.global(mask_table(&selected), 0x500b, 256, true);
    h.compare_pointer_layouts(&selected, &alias, &map, &config, &t);
}

#[test]
fn masked_replay_reconsiders_the_winner_when_a_table_moves() {
    let input = placed_rows();
    let map = memory(&input, &input, 0x3000).unwrap();
    let homes = CounterHomes::collect(&input);
    let id = input.routines[0].id;
    let (selected, stats) = masked_trial(&input, &map);
    assert_eq!(stats.count_for(id, "masked-direct"), 1);
    let config = Mir6502Config::optimized();
    let replay = |p: &MirProgram, m: &MirPhysicalMemory| {
        replay_selected(
            &input,
            p,
            m,
            &config,
            false,
            &homes,
            &crate::mir6502::trace::Trace::disabled(),
        )
    };
    assert!(replay(&selected, &map));
    let table = mask_table(&selected);
    let mut moved = map.clone();
    moved.global(table, 0x500b, 256, true);
    assert!(!replay(&selected, &moved));
    // Aliasing the screen rules out moving the bitmap read. The separate
    // counter can still be carried and the weaker choice must replay.
    let (fallback, stats) = masked_trial(&input, &moved);
    assert_eq!(stats.count_for(id, "masked-direct"), 0);
    assert_eq!(stats.count_for(id, "masked-index-nest"), 1);
    assert!(replay(&fallback, &moved));
    assert!(!replay(&fallback, &map));
}

#[test]
fn shared_index_preserves_address_restrictions_across_arguments_and_joins() {
    fn allowed(text: &str) -> [bool; 2] {
        let p = fixture(text);
        let r = &p.routines[0];
        let map = memory(&p, &p, 0x3000).unwrap();
        [0, 1].map(|i| {
            let MirStorageBase::Param(id) = r.frame.params[i].base else {
                panic!()
            };
            shared_index::native_base(r, &MirMem::Param { id, offset: 0 }, &map) == Some(true)
        })
    }
    assert_eq!(allowed(COPY_BYTES), [true; 2]);
    let offset = format!(
        "VOLATILE CARD screen=$58\n{}",
        COPY_BYTES
            .replace("PROC Main()", "PROC Main()\n INT delta\n delta=-1")
            .replace("$5100", "screen+delta")
    );
    assert_eq!(allowed(&offset), [true; 2]);
    for (old, bad) in [("$5100", [false, true]), ("$5500", [true, false])] {
        for address in ["$D0FF", "$D500", "$FFFF", "$7FFF"] {
            assert_eq!(allowed(&COPY_BYTES.replace(old, address)), bad);
        }
        let passed = COPY_BYTES.replace(old, "regs");
        assert_eq!(
            allowed(&format!("VOLATILE BYTE ARRAY regs(16)=$6000\n{passed}")),
            bad
        );
        assert_eq!(
            allowed(&format!("BYTE ARRAY regs(16)=$6000\n{passed}")),
            [true; 2]
        );
    }
    for (value, ok) in [
        ("$D0FF", false),
        ("@reg", false),
        ("@alias", false),
        ("screen", true),
    ] {
        let text = format!(
            "VOLATILE CARD screen=$58\nVOLATILE BYTE reg=$6000\nBYTE alias=reg\nBYTE flag\n{}",
            COPY_BYTES
                .replace(
                    "PROC Main()",
                    "PROC Via(BYTE POINTER q)\n Copy(q,$5500)\nRETURN\nPROC Main()\n BYTE POINTER p"
                )
                .replace(
                    " Copy($5100,$5500)",
                    &format!(" Copy($5100,$5500)\n p=$5100 IF flag THEN p={value} FI Via(p)")
                )
        );
        assert_eq!(allowed(&text), [ok, true], "{value}");
    }
}

#[test]
fn shared_index_context_is_bound_to_the_source_window_and_layout() {
    use crate::mir6502::late_cleanup::{MaskedReads, scratch_read_aliases};
    let mut p = placed_pointers(RAM_COPY, [Some(0xa0), Some(0xa2)]);
    let map = memory(&p, &p, 0x3000).unwrap();
    let plan = shared_copy_plan(&p.routines[0], &map).unwrap();
    let check = |p: &MirProgram, map: &MirPhysicalMemory| {
        let reads = scratch_read_aliases(p, map, &crate::mir6502::trace::Trace::disabled());
        let facts = MaskedReads::new(p, p, map, &reads);
        facts.can_remove_copy_setup(plan.owner, plan.block, plan.index, &plan.original)
    };
    assert!(check(&p, &map));
    let mut incomplete = map.clone();
    incomplete.protect_source_storage(None);
    assert!(!check(&p, &incomplete));
    // A foreign declaration alone cannot certify even a single byte.
    let mut missing = map.clone();
    let mut objects = map.source_storage().unwrap().to_vec();
    let local = &p.routines[0].frame.locals[0];
    objects.push(record_bases::SourceStorage {
        object: record_bases::SourceObject::Routine {
            owner: p.routines[1].id,
            slot: local.id,
            base: local.base.clone(),
        },
        binding: None,
        offset: 0,
        address: 0xab,
        bytes: 1,
    });
    missing.protect_source_storage(Some(objects));
    assert!(!check(&p, &missing));
    for lane in 0xaa..=0xad {
        let mut moved = map.clone();
        moved.protect_execution_ranges(vec![(lane, lane + 1)]);
        assert!(!check(&p, &moved));
        let mut unreserved = p.clone();
        unreserved.routines[0]
            .frame
            .fixed_zero_page
            .retain(|s| u16::from(s.0) != lane);
        assert!(!check(&unreserved, &map));
    }
    let b = p.routines[0]
        .blocks
        .iter_mut()
        .find(|b| b.id == plan.block)
        .unwrap();
    b.ops.remove(plan.index);
    assert!(!check(&p, &map));
}

#[test]
fn shared_index_native_selection_requires_both_bindings_and_both_gates() {
    let p = placed_pointers(COPY_BYTES, [Some(0xa0), Some(0xa2)]);
    let direct = |p: &MirProgram, enabled, peepholes| {
        let config = Mir6502Config {
            enable_native_indexed_copy: enabled,
            enable_peepholes: peepholes,
            ..Mir6502Config::optimized()
        };
        let selected = select_costed(p.clone(), &config, 0x3000, false).unwrap();
        selected.routines[0].blocks.iter().any(|b| {
            b.ops.windows(2).any(|ops| {
                matches!(
                    ops,
                    [
                        MirOp::Load {
                            src: MirAddr::FixedIndirectIndexedY {
                                zp: MirFixedZpSlot(0xa2)
                            },
                            ..
                        },
                        MirOp::Store {
                            dst: MirAddr::FixedIndirectIndexedY {
                                zp: MirFixedZpSlot(0xa0)
                            },
                            ..
                        }
                    ]
                )
            })
        })
    };
    assert!(direct(&p, true, true));
    assert!(!direct(&p, true, false));
    assert!(!direct(&p, false, true));
    for n in 0..2 {
        let mut stale = p.clone();
        stale.routines[0].frame.indexed_bases[n].owner = RoutineId(999);
        assert!(!direct(&stale, true, true));
        let mut missing = p.clone();
        missing.routines[0].frame.indexed_bases.remove(n);
        assert!(!direct(&missing, true, true));
    }
}

#[test]
fn shared_index_y_counter_requires_dead_y_and_the_original_induction_value() {
    let source = placed_pointers(COPY_BYTES, [Some(0xa0), Some(0xa2)]);
    let map = memory(&source, &source, 0x3000).unwrap();
    let homes = CounterHomes::collect(&source);
    let (trial, _, _) = apply_with_bounded_calls_traced(
        &source,
        &RewriteInput::new(&source),
        &map,
        true,
        false,
        false,
        true,
        &CounterHomes::default(),
        &crate::mir6502::trace::Trace::disabled(),
    )
    .unwrap();
    let select = |r: &mut MirRoutine| {
        cfg::rotated::select_with_reads(
            r,
            &homes,
            &map,
            &mut Default::default(),
            true,
            &|| None,
            &|_| false,
        )
    };
    let mut r = trial.routines[0].clone();
    assert_eq!(select(&mut r), 1);
    let b = r
        .blocks
        .iter()
        .find(|b| matches!(b.ops.last(), Some(MirOp::UpdateReg { reg: MirReg::Y, .. })))
        .unwrap();
    assert!(matches!(
        b.ops.as_slice(),
        [
            MirOp::Load {
                src: MirAddr::FixedIndirectIndexedY {
                    zp: MirFixedZpSlot(0xa2)
                },
                ..
            },
            MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY {
                    zp: MirFixedZpSlot(0xa0)
                },
                ..
            },
            MirOp::UpdateReg { .. }
        ]
    ));
    let mut changed = trial.routines[0].clone();
    let body = changed
        .blocks
        .iter_mut()
        .find(|other| other.id == b.id)
        .unwrap();
    body.ops.insert(
        0,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            value: 1,
        },
    );
    assert_eq!(select(&mut changed), 0);
    let mut changed = trial.routines[0].clone();
    let exit = changed
        .blocks
        .iter_mut()
        .find(|b| matches!(b.terminator, MirTerminator::Return))
        .unwrap();
    exit.ops.insert(
        0,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x7000)),
            src: MirValue::Def(MirDef::Reg(MirReg::Y)),
            width: MirWidth::Byte,
        },
    );
    assert_eq!(select(&mut changed), 0);
}

#[path = "pointer_retention/direct_tests.rs"]
mod direct_tests;

#[path = "pointer_retention/zp_read_tests.rs"]
mod zp_read_tests;

#[atari_test::case]
fn standalone_validation_rotated_counter_loses_ownership() {
    use crate::mir6502::{
        self as mir,
        late_cleanup::preservation::{Family, Preservation},
    };
    use crate::runtime::Runtime;
    let n = mir::selection::transaction_tests::source(MIX_BYTES);
    let mut cfg = Mir6502Config {
        enable_pointer_call_retention: false,
        enable_pointer_loop_retention: false,
        enable_pointer_promotion: false,
        ..Mir6502Config::optimized()
    };
    let p = mir::materialize_program_with_origin_and_runtime(
        mir::lower_program(&n).unwrap(),
        &cfg,
        0x3000,
        Runtime::Standalone,
    )
    .unwrap();
    let input = place_pointers(p, [Some(0xa0), Some(0xa2)]);
    let map = memory(&input, &input, 0x3000).unwrap();
    let homes = CounterHomes::collect(&input).for_runtime(Runtime::Standalone);
    let trace = mir::trace::Trace::disabled();
    cfg.enable_pointer_loop_retention = true;
    cfg.enable_native_indexed_copy = false;
    let selected = apply_with_bounded_calls_traced(
        &input,
        &RewriteInput::new(&input),
        &map,
        true,
        false,
        false,
        false,
        &homes,
        &trace,
    )
    .unwrap()
    .0;
    assert_ne!(input, selected);
    let mut h = Preservation::new(true);
    h.counters = homes;
    h.select(Family::PointerRetention, input, |_| Ok(selected))
        .unwrap();
    h.validate(&map, None, &cfg, 0x3000, &trace).unwrap();
    let mut wrong = h.clone();
    wrong.counters = CounterHomes::default().for_runtime(Runtime::Standalone);
    assert_eq!(
        wrong.validate(&map, None, &cfg, 0x3000, &trace),
        Err(Family::PointerRetention)
    );
    h.validate(&map, None, &cfg, 0x3000, &trace).unwrap();
}
