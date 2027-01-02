use super::*;
#[path = "block_local_spill_tests.rs"]
mod block_local_spill_tests;
#[path = "limit_register_tests.rs"]
mod limit_register_tests;
#[path = "word_result_proof_tests.rs"]
mod word_result_proof_tests;
#[path = "direct_word_result_tests.rs"]
mod direct_word_result_tests;
#[path = "pointer_setup_proof_tests.rs"]
mod pointer_setup_proof_tests;
#[path = "arithmetic_tests.rs"]
mod arithmetic_tests;
#[path = "indexed_copy_tests.rs"]
mod indexed_copy_tests;
#[path = "compare_branch_copy_tests.rs"]
mod compare_branch_copy_tests;
#[path = "captured_compare_tests.rs"]
mod captured_compare_tests;
#[path = "captured_compare_measurements.rs"]
mod captured_compare_measurements;
#[path = "argument_staging_measurements.rs"]
mod argument_staging_measurements;
#[path="argument_x_forwarding_measurements.rs"]
mod argument_x_forwarding_measurements;
#[path = "pointer_byte_plus_one_measurements.rs"]
mod pointer_byte_plus_one_measurements;
#[path = "pointer_load_sharing_measurements.rs"]
mod pointer_load_sharing_measurements;
use crate::mir6502::analysis::posthome::PostHomeAnalysisSnapshot;
use crate::mir6502::analysis::sites::MirRoutineGeneration;
use crate::mir6502::ir::{
    MirAtariFppService, MirBlock, MirCallResult, MirDataImage, MirEdge, MirGlobal,
    MirGlobalBacking, MirMachineBlock, MirMachineBlockId, MirRegisterSet, MirStatic,
    MirStorageBacking, MirStorageInit, MirTemp, MirZpAllocation,
};
use crate::mir6502::passes::MirPeepholeReportMode;
use crate::mir6502::rewrite::context::{PostHomeRewriteContext, PreHomeRewriteContext};
use crate::mir6502::{
    MirFrame, MirRoutine, MirRoutineAbi, MirStorageBase, MirStorageClass, MirStorageId,
    MirStorageSlot,
};
use crate::nir::{LocalId, ParamId, SymbolId};

#[test]
fn comparison_value_expansion_uses_a_byte_merge_before_later_effects() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    for width in [MirWidth::Byte, MirWidth::Word] {
        for op in [
            MirCompareOp::Eq,
            MirCompareOp::Ne,
            MirCompareOp::Lt,
            MirCompareOp::Le,
            MirCompareOp::Gt,
            MirCompareOp::Ge,
        ] {
            let mut routine =
                txa_direct_store_routine(Vec::new(), MirTerminator::Return, Vec::new());
            routine.temps = (0..3).map(|id| MirTemp { id: MirTempId(id) }).collect();
            let tail = vec![
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
                    src: MirValue::ConstU8(0xA5),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Absolute(0x4001)),
                    src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                    width: MirWidth::Byte,
                },
            ];
            routine.blocks[0].ops = vec![
                MirOp::LoadImm {
                    dst: MirDef::VTemp(MirTempId(0)),
                    value: 1,
                    width,
                },
                MirOp::LoadImm {
                    dst: MirDef::VTemp(MirTempId(1)),
                    value: 2,
                    width,
                },
                MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(2)),
                    op,
                    left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                    right: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    width,
                    signed: width == MirWidth::Word,
                },
            ];
            routine.blocks[0].ops.extend(tail.clone());
            compare_branch::expand_compare_value_consumers(&mut routine, &layout);
            verify_cfg_after_transform(&routine, "comparison value test").unwrap();
            let join = routine
                .blocks
                .iter()
                .find(|block| !block.params.is_empty())
                .unwrap();
            assert_eq!(
                join.params,
                vec![super::super::ir::MirBlockParam {
                    dest: MirTempId(2),
                    width: MirWidth::Byte
                }]
            );
            assert_eq!(join.ops, tail);
            let mut incoming: Vec<_> = routine
                .blocks
                .iter()
                .filter_map(|block| {
                    let MirTerminator::Jump(edge) = &block.terminator else {
                        return None;
                    };
                    (edge.target == join.id).then(|| edge.args.clone())
                })
                .collect();
            incoming.sort_by_key(|args| format!("{args:?}"));
            assert_eq!(
                incoming,
                [0, 1].map(|value| vec![super::super::ir::MirEdgeArg {
                    value: MirValue::ConstU8(value),
                    width: MirWidth::Byte
                }])
            );
            assert!(
                !routine
                    .blocks
                    .iter()
                    .flat_map(|block| &block.ops)
                    .any(|op| matches!(
                        op,
                        MirOp::Compare {
                            dst: MirCondDest::Temp(_),
                            ..
                        }
                    ))
            );
            lower_block_arguments(&mut routine).unwrap();
            verify_cfg_after_transform(&routine, "comparison merge lowered").unwrap();
        }
    }
}

#[test]
fn comparison_branch_selection_preserves_a_result_used_by_a_successor() {
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let mut routine = txa_direct_store_routine(Vec::new(), MirTerminator::Return, Vec::new());
    routine.temps = vec![MirTemp { id: MirTempId(0) }];
    let compare = MirOp::Compare {
        dst: MirCondDest::Temp(MirTempId(0)),
        op: MirCompareOp::Lt,
        left: MirValue::ConstU16(255),
        right: MirValue::ConstU16(256),
        width: MirWidth::Word,
        signed: false,
    };
    routine.blocks[0].ops = vec![compare.clone()];
    routine.blocks[0].terminator = MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(1)),
    };
    routine.blocks.push(MirBlock {
        id: MirBlockId(1),
        label: "consumer".into(),
        params: Vec::new(),
        ops: vec![MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
            width: MirWidth::Byte,
        }],
        terminator: MirTerminator::Return,
    });
    expand_compare_branch_consumers(&mut routine.blocks, &layout, &Mir6502Config::default());
    assert_eq!(routine.blocks[0].ops, vec![compare]);
    compare_branch::expand_compare_value_consumers(&mut routine, &layout);
    assert!(routine.blocks.iter().any(|block| {
        block.params.iter().any(|param| param.dest == MirTempId(0))
    }));
    lower_block_arguments(&mut routine).unwrap();
    verify_cfg_after_transform(&routine, "shared comparison consumer").unwrap();
}

fn txa_direct_store_routine(
    trailing_ops: Vec<MirOp>,
    terminator: MirTerminator,
    successor_blocks: Vec<MirBlock>,
) -> MirRoutine {
    let mut ops = vec![
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];
    ops.extend(trailing_ops);
    let mut blocks = vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops,
        terminator,
    }];
    blocks.extend(successor_blocks);
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "txa_direct_store".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks,
        effects: MirEffects::default(),
    }
}

#[test]
fn txa_direct_store_fold_selects_stx_when_a_and_flags_are_dead() {
    let routine = txa_direct_store_routine(Vec::new(), MirTerminator::Return, Vec::new());
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = peepholes::discover_txa_direct_store_folds(&routine, &context);

    assert_eq!(plans.len(), 1);
    assert!(matches!(
        plans[0].replacement.as_slice(),
        [MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        }]
    ));
}

#[test]
fn txa_direct_store_fold_keeps_txa_when_accumulator_is_live() {
    let routine = txa_direct_store_routine(
        vec![MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4001)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }],
        MirTerminator::Return,
        Vec::new(),
    );
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(peepholes::discover_txa_direct_store_folds(&routine, &context).is_empty());
}

#[test]
fn register_copy_move_stores_generalize_to_y_with_live_state_guards() {
    for reg in [MirReg::X, MirReg::Y] {
        for live_a in [false, true] {
            let trailing = if live_a { vec![MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x4001)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte,
            }] } else { vec![] };
            let mut r = txa_direct_store_routine(trailing, MirTerminator::Return, vec![]);
            if let MirOp::Move { src, .. } = &mut r.blocks[0].ops[0] {
                *src = MirValue::Def(MirDef::Reg(reg));
            }
            let s = PostHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
            let c = PostHomeRewriteContext::new(&s);
            let plans = peepholes::discover_register_direct_store_folds(&r, &c, true);
            assert_eq!(plans.len(), usize::from(!live_a));
            if !live_a {
                assert!(matches!(&plans[0].replacement[0], MirOp::Store { src: MirValue::Def(MirDef::Reg(source)), .. } if *source == reg));
            }
            assert_eq!(peepholes::discover_register_direct_store_folds(&r, &c, false).len(), usize::from(!live_a && reg == MirReg::X));
        }
    }
}

#[test]
fn register_copy_move_store_keeps_live_nz_and_successor_accumulator() {
    for reg in [MirReg::X, MirReg::Y] {
        for flags in [false, true] {
            let mut r = txa_direct_store_routine(vec![], if flags {
                MirTerminator::Branch { cond: MirCond::FlagTest(MirFlagTest::ZSet),
                    then_edge: MirEdge::plain(MirBlockId(1)), else_edge: MirEdge::plain(MirBlockId(1)) }
            } else { MirTerminator::Jump(MirEdge::plain(MirBlockId(1))) }, vec![MirBlock {
                id: MirBlockId(1), label: "later".into(), params: vec![],
                ops: if flags { vec![] } else { vec![MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Absolute(0x4001)), src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte,
                }] }, terminator: MirTerminator::Return,
            }]);
            if let MirOp::Move { src, .. } = &mut r.blocks[0].ops[0] { *src = MirValue::Def(MirDef::Reg(reg)); }
            let s = PostHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
            assert!(peepholes::discover_register_direct_store_folds(&r, &PostHomeRewriteContext::new(&s), true).is_empty());
        }
    }
}

#[test]
fn known_call_result_pair_reuses_dead_private_zero_page() {
    let mut program = known_call_result_reuse_program(false, false);
    let summaries = MirKnownCalleeSummaries::analyze(&program);

    let remaps = lower_known_call_result_spills_to_reused_zero_page(&mut program, &summaries);

    assert_eq!(
        remaps.get(&RoutineId(0)),
        Some(&BTreeMap::from([
            (MirSpillId(0), MirZpSlot(0)),
            (MirSpillId(1), MirZpSlot(1)),
        ]))
    );
    assert!(program.routines[0].frame.spills.is_empty());
    let formatted = crate::mir6502::format_program(&program);
    assert!(!formatted.contains("spill sp"), "{formatted}");
    assert!(formatted.contains("store.b zp0, a"), "{formatted}");
    assert!(formatted.contains("store.b zp1, a"), "{formatted}");
}

#[test]
fn known_call_result_pair_keeps_ram_when_callee_clobbers_private_zero_page() {
    let mut program = known_call_result_reuse_program(true, false);
    let summaries = MirKnownCalleeSummaries::analyze(&program);

    let remaps = lower_known_call_result_spills_to_reused_zero_page(&mut program, &summaries);

    assert!(remaps.is_empty());
    assert_eq!(
        program.routines[0].frame.spills,
        vec![MirSpillId(0), MirSpillId(1)]
    );
}

#[test]
fn known_call_result_pair_keeps_ram_across_unknown_call() {
    let mut program = known_call_result_reuse_program(false, true);
    let summaries = MirKnownCalleeSummaries::analyze(&program);

    let remaps = lower_known_call_result_spills_to_reused_zero_page(&mut program, &summaries);

    assert!(remaps.is_empty());
}

#[test]
fn known_call_result_pair_reuses_zero_page_preserved_by_audited_fpp_call() {
    let mut program = known_call_result_reuse_program(false, true);
    program.routines[0].frame.zero_page_allocations = vec![
        MirZpAllocation {
            slot: MirZpSlot(0),
            start: MirFixedZpSlot(0xAC),
            size: 1,
        },
        MirZpAllocation {
            slot: MirZpSlot(1),
            start: MirFixedZpSlot(0xAD),
            size: 1,
        },
    ];
    let effects = MirAtariFppService::Multiply.effects();
    let call = program.routines[0].blocks[0]
        .ops
        .iter_mut()
        .find(|op| {
            matches!(
                op,
                MirOp::Call {
                    target: MirCallTarget::Builtin { name, .. },
                    ..
                } if name == "unknown"
            )
        })
        .expect("crossed external call");
    let MirOp::Call {
        target,
        abi,
        effects: call_effects,
        ..
    } = call
    else {
        unreachable!();
    };
    *target = MirCallTarget::AtariFpp(MirAtariFppService::Multiply);
    abi.clobbers = effects.clobbers;
    abi.preserves = effects.preserves;
    *call_effects = effects;

    let summaries = MirKnownCalleeSummaries::analyze(&program);
    let remaps = lower_known_call_result_spills_to_reused_zero_page(&mut program, &summaries);

    assert_eq!(
        remaps.get(&RoutineId(0)),
        Some(&BTreeMap::from([
            (MirSpillId(0), MirZpSlot(0)),
            (MirSpillId(1), MirZpSlot(1)),
        ]))
    );
    assert!(program.routines[0].frame.spills.is_empty());
}

fn known_call_result_reuse_program(
    callee_clobbers_private_zp: bool,
    unknown_crossed_call: bool,
) -> MirProgram {
    let call = |target| MirOp::Call {
        additional_results: Vec::new(),
        target,
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: Some(MirResultHome::ReturnSlot { offset: 0 }),
            clobbers: MirRegisterSet {
                a: true,
                x: true,
                y: true,
                ..MirRegisterSet::default()
            },
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let load = |mem| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    };
    let store = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let caller = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "caller".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            spills: vec![MirSpillId(0), MirSpillId(1)],
            virtual_zero_page: vec![MirZpSlot(0), MirZpSlot(1)],
            zero_page_allocations: vec![
                MirZpAllocation {
                    slot: MirZpSlot(0),
                    start: MirFixedZpSlot(0xE0),
                    size: 1,
                },
                MirZpAllocation {
                    slot: MirZpSlot(1),
                    start: MirFixedZpSlot(0xE1),
                    size: 1,
                },
            ],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                call(MirCallTarget::Routine(RoutineId(1))),
                load(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                store(MirMem::Spill {
                    id: MirSpillId(0),
                    offset: 0,
                }),
                load(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
                store(MirMem::Spill {
                    id: MirSpillId(1),
                    offset: 0,
                }),
                call(if unknown_crossed_call {
                    MirCallTarget::Builtin {
                        name: "unknown".to_string(),
                        address: None,
                    }
                } else {
                    MirCallTarget::Routine(RoutineId(1))
                }),
                load(MirMem::Spill {
                    id: MirSpillId(0),
                    offset: 0,
                }),
                store(MirMem::Absolute(0x4000)),
                load(MirMem::Spill {
                    id: MirSpillId(1),
                    offset: 0,
                }),
                store(MirMem::Absolute(0x4001)),
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };

    let mut callee_ops = vec![
        store(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
        store(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
    ];
    let mut callee_frame = MirFrame::default();
    if callee_clobbers_private_zp {
        callee_ops.push(store(MirMem::ZeroPage(MirZpSlot(0))));
        callee_frame.virtual_zero_page.push(MirZpSlot(0));
        callee_frame.zero_page_allocations.push(MirZpAllocation {
            slot: MirZpSlot(0),
            start: MirFixedZpSlot(0xE0),
            size: 1,
        });
    }
    let callee = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(1),
        name: "callee".to_string(),
        abi: MirRoutineAbi::Action,
        frame: callee_frame,
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(1),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: callee_ops,
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![caller, callee],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    }
}

#[test]
fn txa_direct_store_fold_keeps_txa_when_zn_flags_are_live() {
    let return_block = |id| MirBlock {
        id,
        label: format!("return_{}", id.0),
        params: Vec::new(),
        ops: Vec::new(),
        terminator: MirTerminator::Return,
    };
    let routine = txa_direct_store_routine(
        Vec::new(),
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZSet),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        },
        vec![return_block(MirBlockId(1)), return_block(MirBlockId(2))],
    );
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(peepholes::discover_txa_direct_store_folds(&routine, &context).is_empty());
}

fn direct_word_to_indirect_copy_test_program(x_live: bool) -> MirProgram {
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let pointer = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let staged_lo = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(1),
        offset: 0,
    };
    let load_a = |mem| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    };
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let destination = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xAC),
    });
    let mut ops = vec![
        load_a(source.clone()),
        store_a(staged_lo.clone()),
        load_a(offset_mem(&source, 1)),
        store_a(staged_hi.clone()),
        load_a(pointer.clone()),
        store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
        load_a(offset_mem(&pointer, 1)),
        store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xAD))),
        load_a(staged_lo),
        MirOp::StoreIndirect {
            consumer: destination,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 2,
        },
        load_a(staged_hi),
        MirOp::StoreIndirect {
            consumer: destination,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 3,
        },
    ];
    if x_live {
        ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        });
    }
    let frame = MirFrame {
        params: vec![MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(0),
            name: Some("destination".to_string()),
            storage: MirStorageClass::Scalar,
            storage_size: 2,
            scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::Param(ParamId(0)),
            offset: 0,
            mutable: true,
            init: None,
        }],
        locals: vec![MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(1),
            name: Some("source".to_string()),
            storage: MirStorageClass::Scalar,
            storage_size: 2,
            scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::Local(LocalId(0)),
            offset: 0,
            mutable: true,
            init: None,
        }],
        spills: vec![MirSpillId(0), MirSpillId(1)],
        ..MirFrame::default()
    };
    MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "Copy".to_string(),
            abi: MirRoutineAbi::Action,
            frame,
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "bb0".to_string(),
                params: Vec::new(),
                ops,
                terminator: MirTerminator::Return,
            }],
            effects: MirEffects::default(),
        }],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    }
}

#[test]
fn direct_word_to_indirect_copy_uses_shared_posthome_proofs() {
    let program = direct_word_to_indirect_copy_test_program(false);
    let routine = &program.routines[0];
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = peepholes::discover_indirect_stores_and_compounds(routine, &context, &layout);

    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].stat, "direct-word-to-indirect-copy");
    assert!(plans[0].estimated_byte_saving > 0);
    assert!(matches!(
        plans[0].replacement.last(),
        Some(MirOp::CopyDirectWordToIndirect {
            source: MirMem::Local {
                id: LocalId(0),
                offset: 0
            },
            destination_offset: 2,
            ..
        })
    ));
}

#[test]
fn direct_word_to_indirect_copy_rejects_live_x() {
    let program = direct_word_to_indirect_copy_test_program(true);
    let routine = &program.routines[0];
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(
        peepholes::discover_indirect_stores_and_compounds(routine, &context, &layout).is_empty()
    );
    assert!(
        context
            .take_blocked_sites()
            .iter()
            .any(|site| site.reason == "register-live")
    );
}

fn indirect_direct_transform_store_test_program(value_source: MirMem) -> MirProgram {
    let target = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let staged = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(value_source),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::And,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0x7f),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(staged.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(offset_mem(&target, 1)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(staged),
            width: MirWidth::Byte,
        },
        MirOp::StoreIndirect {
            consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
    ];
    MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "late_indirect_value".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame {
                spills: vec![MirSpillId(0)],
                ..MirFrame::default()
            },
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "bb0".to_string(),
                params: Vec::new(),
                ops,
                terminator: MirTerminator::Return,
            }],
            effects: MirEffects::default(),
        }],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    }
}

#[test]
fn indirect_direct_transform_store_loads_value_after_pointer_preparation() {
    let value_source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let program = indirect_direct_transform_store_test_program(value_source.clone());
    let routine = &program.routines[0];
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = peepholes::discover_indirect_stores_and_compounds(routine, &context, &layout);

    assert_eq!(plans.len(), 1, "{plans:#?}");
    assert_eq!(plans[0].stat, "indirect-byte-direct-transform-store");
    assert_eq!(plans[0].replacement.len(), 7);
    assert!(matches!(
        plans[0].replacement.as_slice(),
        [
            MirOp::Load { .. },
            MirOp::Store { .. },
            MirOp::Load { .. },
            MirOp::Store { .. },
            MirOp::Load {
                src: MirAddr::Direct(source),
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::And,
                ..
            },
            MirOp::StoreIndirect { .. },
        ] if *source == value_source
    ));
}

#[test]
fn indirect_direct_transform_store_rejects_hardware_value_source() {
    let program = indirect_direct_transform_store_test_program(MirMem::Absolute(0xd000));
    let routine = &program.routines[0];
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(
        peepholes::discover_indirect_stores_and_compounds(routine, &context, &layout).is_empty()
    );
}

#[test]
fn runtime_helper_effects_use_documented_zero_page_ranges() {
    let rsh = helper_effects(&MirRuntimeHelper::Rsh);
    assert!(!rsh.opaque);
    assert_eq!(rsh.stack_depth_delta, Some(0));
    assert_eq!(
        rsh.memory_reads,
        MirMemoryEffect::Regions(vec![MirMemoryRegion {
            kind: MirMemoryRegionKind::ZeroPage,
            offset: 0x84,
            size: 1,
        }])
    );
    assert_eq!(
        rsh.memory_writes,
        MirMemoryEffect::Regions(vec![MirMemoryRegion {
            kind: MirMemoryRegionKind::ZeroPage,
            offset: 0x85,
            size: 1,
        }])
    );
    let classified = crate::mir6502::analysis::effects::classify_op(&MirOp::RuntimeHelper {
        factor: None,
        additional_results: Vec::new(),
        helper: MirRuntimeHelper::Rsh,
        args: helper_args(&MirRuntimeHelper::Rsh),
        result: None,
        effects: rsh,
    });
    assert!(classified.homes.reads.contains(
        &crate::mir6502::analysis::effects::MirHomeByte::FixedZeroPage(MirFixedZpSlot(0x84))
    ));
    assert!(classified.homes.writes.contains(
        &crate::mir6502::analysis::effects::MirHomeByte::FixedZeroPage(MirFixedZpSlot(0x85))
    ));

    let mul = helper_effects(&MirRuntimeHelper::Mul);
    assert_eq!(
        mul.memory_writes,
        MirMemoryEffect::Regions(vec![
            MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage,
                offset: 0x82,
                size: 6,
            },
            MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage,
                offset: 0xc0,
                size: 3,
            },
            MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage,
                offset: 0xc6,
                size: 2,
            },
            MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage,
                offset: 0xd3,
                size: 1,
            },
        ])
    );

    let sargs = helper_effects(&MirRuntimeHelper::SArgs);
    assert_eq!(sargs.memory_reads, MirMemoryEffect::Unknown);
    assert_eq!(sargs.memory_writes, MirMemoryEffect::Unknown);
}

fn word_rsh8_high_projection_test_routine(terminator: MirTerminator) -> MirRoutine {
    let source = MirMem::Local {
        id: LocalId(4),
        offset: 0,
    };
    let result = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let has_successors = matches!(terminator, MirTerminator::Branch { .. });
    let mut blocks = vec![MirBlock {
        id: MirBlockId(0),
        label: "bb0".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(8),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(offset_mem(&source, 1)),
                width: MirWidth::Byte,
            },
            MirOp::RuntimeHelper {
                factor: None,
                additional_results: Vec::new(),
                helper: MirRuntimeHelper::Rsh,
                args: helper_args(&MirRuntimeHelper::Rsh),
                result: None,
                effects: helper_effects(&MirRuntimeHelper::Rsh),
            },
            MirOp::Store {
                dst: MirAddr::Direct(result),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
        terminator,
    }];
    if has_successors {
        for id in [MirBlockId(1), MirBlockId(2)] {
            blocks.push(MirBlock {
                id,
                label: format!("bb{}", id.0),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            });
        }
    }
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "word_high".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            spills: vec![MirSpillId(0)],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks,
        effects: MirEffects::default(),
    }
}

#[test]
fn word_rsh8_high_projection_uses_the_direct_high_lane() {
    let routine = word_rsh8_high_projection_test_routine(MirTerminator::Return);
    let program = MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![routine.clone()],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    };
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = peepholes::discover_word_rsh8_high_projections(&routine, &context, &layout);

    assert_eq!(plans.len(), 1, "{plans:#?}");
    assert_eq!(plans[0].stat, "word-rsh8-high-projection");
    assert!(matches!(
        plans[0].replacement.as_slice(),
        [
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 8,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84))),
                ..
            },
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x85))),
                ..
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Local {
                    id: LocalId(4),
                    offset: 1
                }),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Spill {
                    id: MirSpillId(0),
                    offset: 0
                }),
                ..
            }
        ]
    ));
}

#[test]
fn word_rsh8_high_projection_preserves_live_runtime_scratch() {
    let mut routine = word_rsh8_high_projection_test_routine(MirTerminator::Return);
    routine.blocks[0].ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::X),
        src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x85))),
        width: MirWidth::Byte,
    });
    let program = MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![routine.clone()],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    };
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = peepholes::discover_word_rsh8_high_projections(&routine, &context, &layout);

    assert_eq!(plans.len(), 1, "{plans:#?}");
    assert!(plans[0].removed_homes.is_empty());
}

#[test]
fn word_rsh8_high_projection_keeps_helper_when_flags_are_live() {
    let routine = word_rsh8_high_projection_test_routine(MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    });
    let program = MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![routine.clone()],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    };
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(peepholes::discover_word_rsh8_high_projections(&routine, &context, &layout).is_empty());
}

#[test]
fn constant_word_shift_projections_lower_before_helper_selection() {
    let source = MirDef::VTemp(MirTempId(0));
    let shift = |op, dst, count, left| MirOp::Binary {
        op,
        dst: MirDef::VTemp(MirTempId(dst)),
        left,
        right: MirValue::ConstU16(count),
        width: MirWidth::Word,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    };
    let ops = vec![
        shift(MirBinaryOp::Rsh, 1, 0, MirValue::Def(source.clone())),
        shift(MirBinaryOp::Rsh, 2, 8, MirValue::Def(source.clone())),
        shift(MirBinaryOp::Rsh, 3, 12, MirValue::Def(source.clone())),
        shift(MirBinaryOp::Lsh, 4, 8, MirValue::Def(source.clone())),
        shift(MirBinaryOp::Lsh, 5, 12, MirValue::Def(source.clone())),
        shift(MirBinaryOp::Rsh, 6, 16, MirValue::Def(source)),
        shift(
            MirBinaryOp::Rsh,
            7,
            8,
            MirValue::PointerCell(MirMem::Absolute(0x4000)),
        ),
    ];
    let mut routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "word_shift_projections".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..8).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "bb0".to_string(),
            params: Vec::new(),
            ops,
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let program = MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![routine.clone()],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    };
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut stats = MirPeepholeStats::default();

    lower_constant_word_shift_projections(&mut routine, &layout, &mut stats);

    let ops = &routine.blocks[0].ops;
    assert_eq!(
        stats
            .aggregate_counts()
            .get("constant-word-shift-projection")
            .copied(),
        Some(6)
    );
    assert!(matches!(
        &ops[0],
        MirOp::Move {
            dst: MirDef::VTemp(MirTempId(1)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
            width: MirWidth::Word,
        }
    ));
    assert!(matches!(
        &ops[1..3],
        [
            MirOp::Move {
                dst: MirDef::VTempByte {
                    id: MirTempId(2),
                    byte: 0,
                },
                src: MirValue::Def(MirDef::VTempByte {
                    id: MirTempId(0),
                    byte: 1,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: MirDef::VTempByte {
                    id: MirTempId(2),
                    byte: 1,
                },
                src: MirValue::ConstU8(0),
                width: MirWidth::Byte,
            },
        ]
    ));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Rsh,
            dst: MirDef::VTempByte {
                id: MirTempId(3),
                byte: 0,
            },
            left: MirValue::Def(MirDef::VTempByte {
                id: MirTempId(0),
                byte: 1,
            }),
            right: MirValue::ConstU8(4),
            width: MirWidth::Byte,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Move {
            dst: MirDef::VTempByte {
                id: MirTempId(4),
                byte: 1,
            },
            src: MirValue::Def(MirDef::VTempByte {
                id: MirTempId(0),
                byte: 0,
            }),
            width: MirWidth::Byte,
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Lsh,
            dst: MirDef::VTempByte {
                id: MirTempId(5),
                byte: 1,
            },
            left: MirValue::Def(MirDef::VTempByte {
                id: MirTempId(0),
                byte: 0,
            }),
            right: MirValue::ConstU8(4),
            width: MirWidth::Byte,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Move {
            dst: MirDef::VTemp(MirTempId(6)),
            src: MirValue::ConstU16(0),
            width: MirWidth::Word,
        }
    )));
    assert!(matches!(
        ops.last(),
        Some(MirOp::Binary {
            op: MirBinaryOp::Rsh,
            left: MirValue::PointerCell(MirMem::Absolute(0x4000)),
            right: MirValue::ConstU16(8),
            width: MirWidth::Word,
            ..
        })
    ));
}

#[test]
fn small_constant_word_shifts_lower_to_bounded_carry_chains() {
    let source = MirDef::VTemp(MirTempId(0));
    let shift = |op, dst, right, left| MirOp::Binary {
        op,
        dst: MirDef::VTemp(MirTempId(dst)),
        left,
        right,
        width: MirWidth::Word,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    };
    let ops = vec![
        shift(
            MirBinaryOp::Lsh,
            1,
            MirValue::ConstU8(1),
            MirValue::Def(source.clone()),
        ),
        shift(
            MirBinaryOp::Lsh,
            2,
            MirValue::ConstU16(2),
            MirValue::Def(source.clone()),
        ),
        shift(
            MirBinaryOp::Rsh,
            3,
            MirValue::ConstU8(1),
            MirValue::Def(source.clone()),
        ),
        shift(
            MirBinaryOp::Rsh,
            4,
            MirValue::ConstU16(2),
            MirValue::Def(source.clone()),
        ),
        shift(
            MirBinaryOp::Rsh,
            5,
            MirValue::ConstU8(5),
            MirValue::Def(source.clone()),
        ),
        shift(
            MirBinaryOp::Rsh,
            6,
            MirValue::Def(MirDef::VTemp(MirTempId(8))),
            MirValue::Def(source),
        ),
        shift(
            MirBinaryOp::Rsh,
            7,
            MirValue::ConstU8(1),
            MirValue::PointerCell(MirMem::Absolute(0x4000)),
        ),
    ];
    let mut routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "small_word_shifts".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..9).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "bb0".to_string(),
            params: Vec::new(),
            ops,
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let program = MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![routine.clone()],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    };
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut stats = MirPeepholeStats::default();

    lower_small_constant_word_shifts(&mut routine, &layout, &mut stats);

    let ops = &routine.blocks[0].ops;
    assert_eq!(
        stats
            .aggregate_counts()
            .get("small-constant-word-shift")
            .copied(),
        Some(4)
    );
    assert_eq!(
        routine.temps.len(),
        11,
        "each two-bit shift needs one stage"
    );
    assert!(ops.windows(2).any(|ops| matches!(
        ops,
        [
            MirOp::Binary {
                op: MirBinaryOp::Lsh,
                dst: MirDef::VTempByte {
                    id: MirTempId(1),
                    byte: 0,
                },
                right: MirValue::ConstU8(1),
                carry_in: None,
                carry_out: MirCarryOut::Produce,
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::VTempByte {
                    id: MirTempId(1),
                    byte: 1,
                },
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
                ..
            },
        ]
    )));
    assert!(ops.windows(2).any(|ops| matches!(
        ops,
        [
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: MirDef::VTempByte {
                    id: MirTempId(3),
                    byte: 1,
                },
                right: MirValue::ConstU8(1),
                carry_in: None,
                carry_out: MirCarryOut::Produce,
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: MirDef::VTempByte {
                    id: MirTempId(3),
                    byte: 0,
                },
                right: MirValue::ConstU8(1),
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
                ..
            },
        ]
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Rsh,
            dst: MirDef::VTemp(MirTempId(5)),
            right: MirValue::ConstU8(5),
            width: MirWidth::Word,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Rsh,
            dst: MirDef::VTemp(MirTempId(6)),
            right: MirValue::Def(MirDef::VTemp(MirTempId(8))),
            width: MirWidth::Word,
            ..
        }
    )));
    assert!(matches!(
        ops.last(),
        Some(MirOp::Binary {
            op: MirBinaryOp::Rsh,
            left: MirValue::PointerCell(MirMem::Absolute(0x4000)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Word,
            ..
        })
    ));
}

fn helper_indexed_store_test_program(helper: MirRuntimeHelper, consumer_lo: u8) -> MirProgram {
    let source = MirMem::Local {
        id: LocalId(5),
        offset: 0,
    };
    let staged_lo = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(1),
        offset: 0,
    };
    let result = MirMem::Spill {
        id: MirSpillId(2),
        offset: 0,
    };
    let consumer = fixed_pointer_consumer(consumer_lo);
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(staged_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(offset_mem(&source, 1)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(staged_hi.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::ConstU8(3),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(offset_mem(&source, 1)),
            width: MirWidth::Byte,
        },
        MirOp::RuntimeHelper {
            factor: None,
            additional_results: Vec::new(),
            args: helper_args(&helper),
            effects: helper_effects(&helper),
            helper,
            result: None,
        },
        MirOp::Store {
            dst: MirAddr::Direct(result.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::MaterializeIndexedAddress {
            consumer,
            base: MirValue::ConstU16(0x4000),
            index: MirValue::Word {
                lo: Box::new(MirValue::PointerCell(staged_lo)),
                hi: Box::new(MirValue::PointerCell(staged_hi)),
            },
            scale: 1,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(result),
            width: MirWidth::Byte,
        },
        MirOp::StoreIndirect {
            consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::ConstU8(0),
            width: MirWidth::Byte,
        },
    ];
    MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "helper_indexed_store".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame {
                spills: vec![MirSpillId(0), MirSpillId(1), MirSpillId(2)],
                ..MirFrame::default()
            },
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "bb0".to_string(),
                params: Vec::new(),
                ops,
                terminator: MirTerminator::Return,
            }],
            effects: MirEffects::default(),
        }],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    }
}

#[test]
fn helper_indexed_store_prepares_pointer_across_non_clobbering_shift() {
    let program = helper_indexed_store_test_program(MirRuntimeHelper::Rsh, POINTER_SCRATCH_LO);
    let routine = &program.routines[0];
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = indexes::discover_helper_indexed_store_placements(routine, &context, &layout);

    assert_eq!(plans.len(), 1, "{plans:#?}");
    assert_eq!(plans[0].stat, "helper-indexed-store-placement");
    assert!(matches!(
        plans[0].replacement.first(),
        Some(MirOp::MaterializeIndexedAddress {
            index: MirValue::Word { lo, hi },
            ..
        }) if matches!(
            (lo.as_ref(), hi.as_ref()),
            (
                MirValue::PointerCell(MirMem::Local {
                    id: LocalId(5),
                    offset: 0
                }),
                MirValue::PointerCell(MirMem::Local {
                    id: LocalId(5),
                    offset: 1
                })
            )
        )
    ));
    assert!(matches!(
        plans[0].replacement.last(),
        Some(MirOp::StoreIndirect {
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        })
    ));
    assert!(!plans[0].replacement.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { .. }),
            ..
        }
    )));
}

#[test]
fn helper_indexed_store_rejects_helper_that_clobbers_pointer_pair() {
    let program = helper_indexed_store_test_program(MirRuntimeHelper::Mul, 0xc0);
    let routine = &program.routines[0];
    let layout = MaterializeLayout::new(&program, 0x3000);
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(
        indexes::discover_helper_indexed_store_placements(routine, &context, &layout).is_empty()
    );
}

#[test]
fn indirect_word_load_fold_keeps_spills_used_by_second_call_arg_home() {
    let low = MirSpillId(18);
    let high = MirSpillId(19);
    let spill_mem = |id| MirMem::Spill { id, offset: 0 };
    let load_indirect = |offset| MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset,
    };
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let load_spill = |reg, id| MirOp::Load {
        dst: MirDef::Reg(reg),
        src: MirAddr::Direct(spill_mem(id)),
        width: MirWidth::Byte,
    };
    let ops = vec![
        load_indirect(0),
        store_a(spill_mem(low)),
        load_indirect(1),
        store_a(spill_mem(high)),
        load_spill(MirReg::A, low),
        store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
        load_spill(MirReg::A, high),
        store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
        load_spill(MirReg::A, low),
        load_spill(MirReg::X, high),
    ];

    let folded = fold_indirect_load_spill_consumers(ops, &MirTempLiveSet::default());

    assert!(folded.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            ..
        } if *id == low
    )));
    assert!(folded.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            ..
        } if *id == high
    )));
    assert_eq!(folded.len(), 8);
}

#[test]
fn indirect_word_load_fold_keeps_lane_live_in_successor() {
    let low = MirSpillId(18);
    let high = MirSpillId(19);
    let spill_mem = |id| MirMem::Spill { id, offset: 0 };
    let load_indirect = |offset| MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset,
    };
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let load_spill = |id| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(spill_mem(id)),
        width: MirWidth::Byte,
    };
    let ops = vec![
        load_indirect(0),
        store_a(spill_mem(low)),
        load_indirect(1),
        store_a(spill_mem(high)),
        load_spill(low),
        store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
        load_spill(high),
        store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
    ];
    let live_out = MirTempLiveSet::with_exact_lane(MirTempId(9), 0);

    let folded = fold_indirect_load_spill_consumers(ops, &live_out);

    assert!(folded.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            ..
        } if *id == low
    )));
    assert!(!folded.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            ..
        } if *id == high
    )));
}

#[test]
fn collapse_empty_jump_blocks_redirects_predecessors() {
    let mut routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "Main".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::ConstU8(1)),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "jump_one".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
            },
            MirBlock {
                id: MirBlockId(2),
                label: "jump_two".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            },
            MirBlock {
                id: MirBlockId(3),
                label: "done".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            },
        ],
        effects: MirEffects::default(),
    };

    collapse_empty_jump_blocks(&mut routine);

    assert_eq!(
        routine
            .blocks
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>(),
        vec![MirBlockId(0), MirBlockId(3)]
    );
    assert_eq!(
        routine.blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::BoolValue(MirValue::ConstU8(1)),
            then_edge: MirEdge::plain(MirBlockId(3)),
            else_edge: MirEdge::plain(MirBlockId(3)),
        }
    );
}

#[test]
fn collapse_empty_jump_blocks_keeps_self_loop_targets() {
    let mut routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "Main".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::ConstU8(1)),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "body".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            },
            MirBlock {
                id: MirBlockId(2),
                label: "to_forever".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
            },
            MirBlock {
                id: MirBlockId(3),
                label: "forever".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
            },
        ],
        effects: MirEffects::default(),
    };

    collapse_empty_jump_blocks(&mut routine);

    assert_eq!(
        routine
            .blocks
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>(),
        vec![MirBlockId(0), MirBlockId(1), MirBlockId(3)]
    );
    assert_eq!(
        routine.blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::BoolValue(MirValue::ConstU8(1)),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(3)),
        }
    );
    assert_eq!(
        routine.blocks[2].terminator,
        MirTerminator::Jump(MirEdge::plain(MirBlockId(3)))
    );
}

#[test]
fn byte_le_branch_expands_to_any_flag_test() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(0)),
                op: MirCompareOp::Le,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(MirMem::ZeroPage(MirZpSlot(0))),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Le,
            width: MirWidth::Byte,
            signed: false,
            ..
        }]
    ));
    assert_eq!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::AnyFlagTest([MirFlagTest::CClear, MirFlagTest::ZSet]),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        }
    );
}

#[test]
fn byte_gt_branch_expands_to_one_any_flag_test_without_helper_block() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(0)),
                op: MirCompareOp::Gt,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(MirMem::ZeroPage(MirZpSlot(0))),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Gt,
            width: MirWidth::Byte,
            signed: false,
            ..
        }]
    ));
    assert_eq!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::AnyFlagTest([MirFlagTest::CClear, MirFlagTest::ZSet]),
            then_edge: MirEdge::plain(MirBlockId(2)),
            else_edge: MirEdge::plain(MirBlockId(1)),
        }
    );
}

#[test]
fn byte_le_constant_branch_normalizes_to_single_carry_test() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = byte_constant_compare_blocks(MirCompareOp::Le, 0xFE);

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[0].ops,
        vec![MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0xFF),
            width: MirWidth::Byte,
            signed: false,
        }]
    );
    assert_eq!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CClear),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        }
    );
}

#[test]
fn byte_gt_constant_branch_normalizes_to_single_carry_test() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = byte_constant_compare_blocks(MirCompareOp::Gt, 0x7F);

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[0].ops,
        vec![MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Ge,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0x80),
            width: MirWidth::Byte,
            signed: false,
        }]
    );
    assert_eq!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CSet),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        }
    );
}

#[test]
fn byte_inclusive_constant_branch_keeps_two_tests_at_byte_max() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = byte_constant_compare_blocks(MirCompareOp::Le, 0xFF);

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Le,
            right: MirValue::ConstU8(0xFF),
            ..
        }]
    ));
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::AnyFlagTest([MirFlagTest::CClear, MirFlagTest::ZSet]),
            ..
        }
    ));
}

#[test]
fn inclusive_compare_reversal_uses_single_carry_branch_for_zero_page_ram() {
    let mut program = empty_test_program();
    for (id, name, address) in [(0, "left", 0x00E0), (1, "right", 0x00E1)] {
        program.globals.push(MirGlobal {
            id: SymbolId(id),
            name: name.to_string(),
            kind: "BYTE".to_string(),
            width: Some(MirWidth::Byte),
            storage_size: 1,
            backing: MirGlobalBacking::Absolute(address),
            init: None,
        });
    }
    let layout = MaterializeLayout::new(&program, 0x3000);
    let compare = MirOp::Compare {
        dst: MirCondDest::Temp(MirTempId(0)),
        op: MirCompareOp::Le,
        left: MirValue::PointerCell(MirMem::Global {
            id: SymbolId(0),
            offset: 0,
        }),
        right: MirValue::PointerCell(MirMem::Global {
            id: SymbolId(1),
            offset: 0,
        }),
        width: MirWidth::Byte,
        signed: false,
    };

    let candidate =
        inclusive_compare_reversal_candidate(&compare, &layout).expect("zero-page RAM is safe");
    let mut ops = vec![candidate.replacement];
    assert!(matches!(
        ops.as_slice(),
        [MirOp::Compare {
            op: MirCompareOp::Ge,
            left: MirValue::PointerCell(MirMem::Global {
                id: SymbolId(1),
                ..
            }),
            right: MirValue::PointerCell(MirMem::Global {
                id: SymbolId(0),
                ..
            }),
            ..
        }]
    ));

    let branch = MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    };
    let fused = materialize_terminator(MirBlockId(0), &branch, &ops, &Mir6502Config::default());
    assert!(matches!(
        fused,
        MirTerminator::Branch {
            cond: MirCond::FusedCompare {
                flag_test: MirFlagTest::CSet,
                ..
            },
            ..
        }
    ));
    materialize_fused_compare_dest(MirBlockId(0), &fused, &mut ops);
    assert!(matches!(
        ops.as_slice(),
        [MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Ge,
            ..
        }]
    ));
}

#[test]
fn inclusive_compare_reversal_rejects_hardware_backed_global() {
    let mut program = empty_test_program();
    program.globals.push(MirGlobal {
        id: SymbolId(0),
        name: "hardware".to_string(),
        kind: "BYTE".to_string(),
        width: Some(MirWidth::Byte),
        storage_size: 1,
        backing: MirGlobalBacking::Absolute(0xD20A),
        init: None,
    });
    let layout = MaterializeLayout::new(&program, 0x3000);
    let compare = MirOp::Compare {
        dst: MirCondDest::Temp(MirTempId(0)),
        op: MirCompareOp::Gt,
        left: MirValue::PointerCell(MirMem::Global {
            id: SymbolId(0),
            offset: 0,
        }),
        right: MirValue::PointerCell(MirMem::Absolute(0x00E0)),
        width: MirWidth::Byte,
        signed: false,
    };

    assert!(inclusive_compare_reversal_candidate(&compare, &layout).is_none());
}

fn byte_constant_compare_blocks(op: MirCompareOp, right: u8) -> Vec<MirBlock> {
    vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(0)),
                op,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(right),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]
}

#[test]
fn spilled_limit_reversal_preserves_live_counter_and_flags_on_both_edges() {
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let known = MirKnownCalleeSummaries::default();
    let mut r = ssa_lite_edge_test_routine(byte_constant_compare_blocks(MirCompareOp::Le, 0));
    let a = MirDef::Reg(MirReg::A);
    let saved = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    r.blocks[0].ops = vec![
        MirOp::Load {
            dst: a.clone(),
            src: MirAddr::Direct(MirMem::Absolute(0xe0)),
            width: MirWidth::Byte,
        },
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Le,
            left: MirValue::Def(a.clone()),
            right: MirValue::PointerCell(saved.clone()),
            width: MirWidth::Byte,
            signed: false,
        },
    ];
    let MirTerminator::Branch { cond, .. } = &mut r.blocks[0].terminator else {
        unreachable!()
    };
    *cond = MirCond::AnyFlagTest([MirFlagTest::CClear, MirFlagTest::ZSet]);
    let fold = |r: &mut MirRoutine| {
        fold_posthome_word_relations(r, &layout, Some(&known), true)
            .unwrap()
            .3
    };
    let unchanged = |mut r: MirRoutine| {
        let before = r.clone();
        assert_eq!(fold(&mut r), 0);
        assert_eq!(r, before);
    };
    for edge in [1, 2] {
        let mut live = r.clone();
        live.blocks[edge].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0xe1)),
            src: MirValue::Def(a.clone()),
            width: MirWidth::Byte,
        });
        unchanged(live);
        for flag in [MirFlagTest::CSet, MirFlagTest::NSet] {
            let mut live = r.clone();
            live.blocks[edge].terminator = MirTerminator::Branch {
                cond: MirCond::FlagTest(flag),
                then_edge: MirEdge::plain(MirBlockId(0)),
                else_edge: MirEdge::plain(MirBlockId(3 - edge as u32)),
            };
            unchanged(live);
        }
    }
    let mut hardware = r.clone();
    let MirOp::Load { src, .. } = &mut hardware.blocks[0].ops[0] else {
        unreachable!()
    };
    *src = MirAddr::Direct(MirMem::Absolute(0xd40b));
    unchanged(hardware);
    let mut signed = r.clone();
    let MirOp::Compare { signed: sign, .. } = &mut signed.blocks[0].ops[1] else {
        unreachable!()
    };
    *sign = true;
    unchanged(signed);

    // Before redundant reloads are removed, the body's need for A can be hidden.
    assert_eq!(
        fold_posthome_word_relations(&mut r, &layout, None, true)
            .unwrap()
            .3,
        0
    );
    assert_eq!(
        fold_posthome_word_relations(&mut r, &layout, Some(&known), false)
            .unwrap()
            .3,
        0
    );
    assert_eq!(fold(&mut r), 1);
    assert!(matches!(&r.blocks[0].ops[..], [
        MirOp::Load { src: MirAddr::Direct(mem), .. },
        MirOp::Compare { op: MirCompareOp::Ge, right: MirValue::PointerCell(MirMem::Absolute(0xe0)), .. },
    ] if mem == &saved));
    assert!(matches!(&r.blocks[0].terminator, MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::CSet), then_edge, else_edge
    } if then_edge.target == MirBlockId(1) && else_edge.target == MirBlockId(2)));
    unchanged(r);
}

#[test]
fn byte_add_word_compare_branch_uses_carry_then_low_byte() {
    let add_mem = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let compare_mem = MirMem::Global {
        id: SymbolId(0),
        offset: 0,
    };
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(0)),
                    src: MirAddr::Direct(add_mem),
                    width: MirWidth::Byte,
                },
                MirOp::Binary {
                    op: MirBinaryOp::Add,
                    dst: MirDef::VTemp(MirTempId(1)),
                    left: MirValue::ConstU16(0x10),
                    right: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                    width: MirWidth::Word,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                },
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(2)),
                    src: MirAddr::Direct(compare_mem.clone()),
                    width: MirWidth::Byte,
                },
                MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(3)),
                    op: MirCompareOp::Gt,
                    left: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    right: MirValue::Word {
                        lo: Box::new(MirValue::Def(MirDef::VTemp(MirTempId(2)))),
                        hi: Box::new(MirValue::ConstU8(0)),
                    },
                    width: MirWidth::Word,
                    signed: false,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(3)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];
    let proven = [(MirBlockId(0), 0)].into_iter().collect();

    assert_eq!(
        expand_proven_byte_add_word_compare_branches(&mut blocks, &proven),
        1
    );

    assert!(matches!(
        blocks[0].ops.as_slice(),
        [MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            right: MirValue::ConstU8(0x10),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Produce,
            ..
        }]
    ));
    let MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::CSet),
        then_edge,
        else_edge,
    } = &blocks[0].terminator
    else {
        panic!("expected carry branch: {:#?}", blocks[0]);
    };
    assert_eq!(then_edge.target, MirBlockId(1));
    let low = blocks
        .iter()
        .find(|block| block.id == else_edge.target)
        .expect("low-byte compare block");
    assert!(matches!(
        low.ops.as_slice(),
        [MirOp::Compare {
            op: MirCompareOp::Gt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
            ..
        }] if mem == &compare_mem
    ));
}

fn word_arithmetic_compare_blocks(
    arithmetic_op: MirBinaryOp,
    arithmetic_left: MirAddr,
    arithmetic_right: MirAddr,
    compare_op: MirCompareOp,
) -> Vec<MirBlock> {
    vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(0)),
                    src: arithmetic_left,
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(1)),
                    src: arithmetic_right,
                    width: MirWidth::Word,
                },
                MirOp::Binary {
                    op: arithmetic_op,
                    dst: MirDef::VTemp(MirTempId(2)),
                    left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                    right: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    width: MirWidth::Word,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                },
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(3)),
                    src: MirAddr::Direct(MirMem::Global {
                        id: SymbolId(0),
                        offset: 0,
                    }),
                    width: MirWidth::Word,
                },
                MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(4)),
                    op: compare_op,
                    left: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                    right: MirValue::Def(MirDef::VTemp(MirTempId(3))),
                    width: MirWidth::Word,
                    signed: false,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(4)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]
}

fn paired_word_arithmetic_compare_blocks(
    first_op: MirBinaryOp,
    second_op: MirBinaryOp,
    compare_op: MirCompareOp,
) -> Vec<MirBlock> {
    vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(0)),
                    src: MirAddr::Direct(MirMem::Param {
                        id: ParamId(0),
                        offset: 0,
                    }),
                    width: MirWidth::Word,
                },
                MirOp::Binary {
                    op: first_op,
                    dst: MirDef::VTemp(MirTempId(1)),
                    left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                    right: MirValue::ConstU16(1),
                    width: MirWidth::Word,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                },
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(2)),
                    src: MirAddr::Direct(MirMem::Param {
                        id: ParamId(1),
                        offset: 0,
                    }),
                    width: MirWidth::Word,
                },
                MirOp::Binary {
                    op: second_op,
                    dst: MirDef::VTemp(MirTempId(3)),
                    left: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                    right: MirValue::ConstU16(1),
                    width: MirWidth::Word,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                },
                MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(4)),
                    op: compare_op,
                    left: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    right: MirValue::Def(MirDef::VTemp(MirTempId(3))),
                    width: MirWidth::Word,
                    signed: false,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(4)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]
}

#[test]
fn paired_word_arithmetic_compare_keeps_both_wrapping_operations() {
    let mut blocks =
        paired_word_arithmetic_compare_blocks(MirBinaryOp::Add, MirBinaryOp::Add, MirCompareOp::Gt);
    let proven = [(MirBlockId(0), 0)].into_iter().collect();

    assert_eq!(
        expand_proven_word_arithmetic_compare_branches(&mut blocks, &proven),
        1
    );
    assert_eq!(
        blocks[0]
            .ops
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::Binary {
                    op: MirBinaryOp::Add,
                    ..
                }
            ))
            .count(),
        4,
        "both modulo-16-bit additions must survive as low/high carry chains"
    );
    assert!(blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                POINTER_INDEX_SCRATCH_LO
            ))),
            ..
        }
    )));
    assert!(blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                POINTER_INDEX_SCRATCH_HI
            ))),
            ..
        }
    )));
    assert!(!blocks[0].ops.iter().any(|op| {
        matches!(
            op,
            MirOp::Load {
                dst: MirDef::VTemp(_),
                ..
            } | MirOp::Binary {
                dst: MirDef::VTemp(_),
                ..
            }
        )
    }));
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CClear),
            ..
        }
    ));
}

#[test]
fn paired_word_arithmetic_compare_normalizes_all_relations() {
    for (op, expected) in [
        (MirCompareOp::Eq, MirCompareOp::Eq),
        (MirCompareOp::Ne, MirCompareOp::Ne),
        (MirCompareOp::Lt, MirCompareOp::Lt),
        (MirCompareOp::Le, MirCompareOp::Ge),
        (MirCompareOp::Gt, MirCompareOp::Lt),
        (MirCompareOp::Ge, MirCompareOp::Ge),
    ] {
        let blocks = paired_word_arithmetic_compare_blocks(MirBinaryOp::Add, MirBinaryOp::Sub, op);
        let candidate =
            word_arithmetic_compare_candidate(&blocks[0].ops, 0).expect("paired candidate");
        assert_eq!(candidate.compare_op, expected, "{op:?}");
        assert_eq!(candidate.consumed, 5, "{op:?}");
    }
}

#[test]
fn paired_word_arithmetic_compare_proof_rejects_live_fixed_scratch() {
    let mut blocks =
        paired_word_arithmetic_compare_blocks(MirBinaryOp::Add, MirBinaryOp::Add, MirCompareOp::Gt);
    blocks[1].ops.extend([
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(5)),
            src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                POINTER_INDEX_SCRATCH_LO,
            ))),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x0600)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(5))),
            width: MirWidth::Byte,
        },
    ]);
    let routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "paired_word_arithmetic_live_scratch".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..6).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks,
        effects: MirEffects::default(),
    };

    let proven = crate::mir6502::rewrite::pilots::proven_word_arithmetic_compare_branches(&routine)
        .expect("analysis succeeds");

    assert!(proven.is_empty());
}

#[test]
fn word_add_compare_branch_keeps_low_result_in_x() {
    let mut blocks = word_arithmetic_compare_blocks(
        MirBinaryOp::Add,
        MirAddr::Direct(MirMem::Local {
            id: LocalId(0),
            offset: 0,
        }),
        MirAddr::Direct(MirMem::Param {
            id: ParamId(0),
            offset: 0,
        }),
        MirCompareOp::Eq,
    );
    let proven = [(MirBlockId(0), 0)].into_iter().collect();

    assert_eq!(
        expand_proven_word_arithmetic_compare_branches(&mut blocks, &proven),
        1
    );
    assert!(blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::Move {
            dst: MirDef::Reg(MirReg::X),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    )));
    assert!(blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Add,
            carry_in: Some(MirCarryIn::FromPrevious),
            ..
        }
    )));
    assert!(!blocks[0].ops.iter().any(|op| {
        matches!(
            op,
            MirOp::Load {
                dst: MirDef::VTemp(_),
                ..
            } | MirOp::Binary {
                dst: MirDef::VTemp(_),
                ..
            }
        )
    }));
    let MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge,
        else_edge,
    } = &blocks[0].terminator
    else {
        panic!("expected high-byte equality branch: {:#?}", blocks[0]);
    };
    assert_eq!(else_edge.target, MirBlockId(2));
    let low = blocks
        .iter()
        .find(|block| block.id == then_edge.target)
        .expect("low-byte compare block");
    assert!(matches!(
        low.ops.as_slice(),
        [MirOp::Compare {
            left: MirValue::Def(MirDef::Reg(MirReg::X)),
            right: MirValue::PointerCell(MirMem::Global { offset: 0, .. }),
            width: MirWidth::Byte,
            ..
        }]
    ));
}

#[test]
fn word_add_compare_branch_reads_one_indirect_operand_without_a_home() {
    let mut blocks = word_arithmetic_compare_blocks(
        MirBinaryOp::Add,
        MirAddr::Direct(MirMem::Local {
            id: LocalId(0),
            offset: 0,
        }),
        MirAddr::PointerCell {
            ptr: MirMem::Local {
                id: LocalId(1),
                offset: 0,
            },
            offset: 2,
        },
        MirCompareOp::Ne,
    );
    let proven = [(MirBlockId(0), 0)].into_iter().collect();

    assert_eq!(
        expand_proven_word_arithmetic_compare_branches(&mut blocks, &proven),
        1
    );
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::LoadIndirect { offset: 2, .. },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                carry_in: Some(MirCarryIn::Clear),
                ..
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::X),
                ..
            },
            MirOp::LoadIndirect { offset: 3, .. },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                carry_in: Some(MirCarryIn::FromPrevious),
                ..
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                ..
            }
        ]
    ));
    let MirTerminator::Branch { else_edge, .. } = &blocks[0].terminator else {
        panic!("expected high-byte branch");
    };
    assert_eq!(else_edge.target, MirBlockId(1));
}

#[test]
fn word_sub_compare_rejects_an_indirect_rhs() {
    let blocks = word_arithmetic_compare_blocks(
        MirBinaryOp::Sub,
        MirAddr::Direct(MirMem::Local {
            id: LocalId(0),
            offset: 0,
        }),
        MirAddr::PointerCell {
            ptr: MirMem::Local {
                id: LocalId(1),
                offset: 0,
            },
            offset: 0,
        },
        MirCompareOp::Eq,
    );

    assert!(word_arithmetic_compare_candidate(&blocks[0].ops, 0).is_none());
}

fn direct_word_compare_blocks(
    left: MirAddr,
    right: MirAddr,
    op: MirCompareOp,
    signed: bool,
) -> Vec<MirBlock> {
    vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(0)),
                    src: left,
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(1)),
                    src: right,
                    width: MirWidth::Word,
                },
                MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(2)),
                    op,
                    left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                    right: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    width: MirWidth::Word,
                    signed,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(2)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]
}

fn direct_word_local(id: u32) -> MirAddr {
    MirAddr::Direct(MirMem::Local {
        id: LocalId(id),
        offset: 0,
    })
}

fn direct_word_indirect(id: u32, offset: u16) -> MirAddr {
    MirAddr::PointerCell {
        ptr: MirMem::Local {
            id: LocalId(id),
            offset: 0,
        },
        offset,
    }
}

#[test]
fn direct_word_eq_branch_compares_indirect_lanes_without_homes() {
    let mut blocks = direct_word_compare_blocks(
        direct_word_indirect(0, 0),
        direct_word_local(1),
        MirCompareOp::Eq,
        false,
    );
    let proven = [(MirBlockId(0), 0)].into_iter().collect();

    assert_eq!(
        expand_proven_direct_word_equality_compare_branches(&mut blocks, &proven),
        1
    );
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::LoadIndirect { offset: 0, .. },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 0
                }),
                ..
            }
        ]
    ));
    let MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge,
        else_edge,
    } = &blocks[0].terminator
    else {
        panic!("expected low-lane equality branch");
    };
    assert_eq!(else_edge.target, MirBlockId(2));
    let high = blocks
        .iter()
        .find(|block| block.id == then_edge.target)
        .expect("high-lane compare block");
    assert!(matches!(
        high.ops.as_slice(),
        [
            MirOp::LoadIndirect { offset: 1, .. },
            MirOp::Compare {
                op: MirCompareOp::Eq,
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 1
                }),
                ..
            }
        ]
    ));
}

#[test]
fn direct_word_ne_branch_reverses_safe_indirect_rhs_with_offset() {
    let mut blocks = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_indirect(1, 7),
        MirCompareOp::Ne,
        false,
    );
    let proven = [(MirBlockId(0), 0)].into_iter().collect();

    assert_eq!(
        expand_proven_direct_word_equality_compare_branches(&mut blocks, &proven),
        1
    );
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::LoadIndirect { offset: 7, .. },
            MirOp::Compare {
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0
                }),
                ..
            }
        ]
    ));
    let MirTerminator::Branch { else_edge, .. } = &blocks[0].terminator else {
        panic!("expected low-lane inequality branch");
    };
    assert_eq!(else_edge.target, MirBlockId(1));
}

#[test]
fn direct_word_equality_candidate_rejects_unsafe_sources_and_shapes() {
    let two_indirect = direct_word_compare_blocks(
        direct_word_indirect(0, 0),
        direct_word_indirect(1, 0),
        MirCompareOp::Eq,
        false,
    );
    assert!(direct_word_equality_compare_candidate(&two_indirect[0].ops, 0).is_none());

    let absolute = direct_word_compare_blocks(
        MirAddr::Direct(MirMem::Absolute(0xd200)),
        direct_word_local(1),
        MirCompareOp::Eq,
        false,
    );
    assert!(direct_word_equality_compare_candidate(&absolute[0].ops, 0).is_none());

    let signed = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_local(1),
        MirCompareOp::Eq,
        true,
    );
    assert!(direct_word_equality_compare_candidate(&signed[0].ops, 0).is_none());

    let relational = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_local(1),
        MirCompareOp::Lt,
        false,
    );
    assert!(direct_word_equality_compare_candidate(&relational[0].ops, 0).is_none());
}

#[test]
fn direct_word_equality_candidate_rejects_reused_operand_and_barrier() {
    let mut reused = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_local(1),
        MirCompareOp::Eq,
        false,
    );
    let MirOp::Compare { right, .. } = &mut reused[0].ops[2] else {
        unreachable!()
    };
    *right = MirValue::Def(MirDef::VTemp(MirTempId(0)));
    assert!(direct_word_equality_compare_candidate(&reused[0].ops, 0).is_none());

    let mut barrier = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_local(1),
        MirCompareOp::Eq,
        false,
    );
    barrier[0].ops.insert(
        2,
        MirOp::Barrier {
            effects: MirEffects::default(),
        },
    );
    assert!(direct_word_equality_compare_candidate(&barrier[0].ops, 0).is_none());
}

#[test]
fn direct_word_equality_proof_keeps_operand_live_in_successor() {
    let mut blocks = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_local(1),
        MirCompareOp::Eq,
        false,
    );
    blocks[1].ops.push(MirOp::Store {
        dst: direct_word_local(2),
        src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
        width: MirWidth::Word,
    });
    let routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "direct_word_equality_live_successor".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..3).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks,
        effects: MirEffects::default(),
    };

    let proven =
        crate::mir6502::rewrite::pilots::proven_direct_word_equality_compare_branches(&routine)
            .expect("analysis succeeds");

    assert!(proven.is_empty());
}

fn boundary_program(op: MirCompareOp, bound: u16, reversed: bool, signed: bool) -> MirProgram {
    let mut program = empty_test_program();
    program.globals.push(MirGlobal {
        id: SymbolId(0),
        name: "value".into(),
        kind: "word".into(),
        width: Some(MirWidth::Word),
        storage_size: 2,
        backing: MirGlobalBacking::Absolute(0xE2),
        init: None,
    });
    let r = &mut program.routines[0];
    r.temps = (0..3).map(|id| MirTemp { id: MirTempId(id) }).collect();
    r.blocks = direct_word_compare_blocks(direct_word_local(0), direct_word_local(1), op, signed);
    let value = MirValue::PointerCell(MirMem::Global {
        id: SymbolId(0),
        offset: 0,
    });
    let literal = MirValue::ConstU16(bound);
    let (left, right) = if reversed {
        (literal, value)
    } else {
        (value, literal)
    };
    r.blocks[0].ops = vec![MirOp::Compare {
        dst: MirCondDest::Temp(MirTempId(2)),
        op,
        left,
        right,
        width: MirWidth::Word,
        signed,
    }];
    program
}

#[test]
fn direct_word_boundaries_exhaust_unsigned_domain_in_both_orders() {
    use crate::mir6502::rewrite::pilots::proven_direct_word_relational_compare_branches as prove;
    use MirCompareOp::{Ge, Gt, Le, Lt};
    for high in [0, 0x1F, 0x80, 0xFF] {
        for (op, reverse, low) in [(Lt, Gt, 0), (Ge, Le, 0), (Le, Ge, 255), (Gt, Lt, 255)] {
            let bound = u16::from_le_bytes([low, high]);
            for reversed in [false, true] {
                let mut program =
                    boundary_program(if reversed { reverse } else { op }, bound, reversed, false);
                let layout = MaterializeLayout::new(&program, 0x3000);
                let r = &mut program.routines[0];
                let sites = prove(r, Some(&layout)).unwrap();
                assert_eq!(
                    expand_proven_direct_word_relational_compare_branches(&mut r.blocks, &sites),
                    (1, 1)
                );
                assert_eq!(
                    fold_posthome_word_relations(r, &layout, None, true)
                        .unwrap()
                        .2,
                    1
                );
                let [
                    MirOp::Move {
                        src,
                        dst: MirDef::Reg(MirReg::A),
                        width: MirWidth::Byte,
                    },
                    MirOp::Compare {
                        left: MirValue::Def(MirDef::Reg(MirReg::A)),
                        right,
                        dst: MirCondDest::Flags,
                        width: MirWidth::Byte,
                        signed: false,
                        ..
                    },
                ] = r.blocks[0].ops.as_slice()
                else {
                    panic!("{:?}", r.blocks[0])
                };
                let MirTerminator::Branch {
                    cond: MirCond::FlagTest(flag),
                    then_edge,
                    else_edge,
                } = &r.blocks[0].terminator
                else {
                    panic!()
                };
                assert_eq!(
                    (then_edge.target, else_edge.target),
                    (MirBlockId(1), MirBlockId(2))
                );
                let byte = |v: &MirValue, x: u16| match v {
                    MirValue::ConstU8(n) => *n,
                    MirValue::PointerCell(MirMem::Global {
                        id: SymbolId(0),
                        offset: 1,
                    }) => (x >> 8) as u8,
                    _ => panic!("{v:?}"),
                };
                for x in 0..=u16::MAX {
                    let carry = byte(src, x) >= byte(right, x);
                    let taken = match flag {
                        MirFlagTest::CSet => carry,
                        MirFlagTest::CClear => !carry,
                        _ => panic!("{flag:?}"),
                    };
                    let expected = match op {
                        Lt => x < bound,
                        Ge => x >= bound,
                        Le => x <= bound,
                        Gt => x > bound,
                        _ => unreachable!(),
                    };
                    assert_eq!(taken, expected, "{x} {op:?} {bound}, reversed={reversed}");
                }
            }
        }
    }
}

#[test]
fn direct_word_boundary_requires_safe_reads_and_dead_exit_state() {
    use crate::mir6502::rewrite::pilots::proven_direct_word_relational_compare_branches as prove;
    use MirCompareOp::{Eq, Ge, Gt, Le, Lt, Ne};
    let selected = |p: &MirProgram| {
        let layout = MaterializeLayout::new(p, 0x3000);
        let mut r = p.routines[0].clone();
        let sites = prove(&r, Some(&layout)).unwrap();
        let (_, narrowed) =
            expand_proven_direct_word_relational_compare_branches(&mut r.blocks, &sites);
        if narrowed == 0 {
            return false;
        }
        assert!(matches!(
            r.blocks[0].ops.last(),
            Some(MirOp::Binary {
                op: MirBinaryOp::Sub,
                carry_in: Some(MirCarryIn::Set),
                ..
            })
        ));
        assert_eq!(
            fold_posthome_word_relations(&mut r, &layout, None, false)
                .unwrap()
                .2,
            0
        );
        fold_posthome_word_relations(&mut r, &layout, None, true)
            .unwrap()
            .2
            == 1
    };
    for (op, bound) in [
        (Le, 0x1FFE),
        (Gt, 0x1FFE),
        (Ge, 0x2001),
        (Lt, 0x2001),
        (Eq, 0x1FFF),
        (Ne, 0x2000),
    ] {
        assert!(!selected(&boundary_program(op, bound, false, false)));
    }
    assert!(!selected(&boundary_program(Le, 0x1FFF, false, true)));
    let original = boundary_program(Le, 0x1FFF, false, false);
    assert!(prove(&original.routines[0], None).unwrap().is_empty());
    for address in [0x00FF, 0x4000, 0xD000] {
        let mut p = original.clone();
        p.globals[0].backing = MirGlobalBacking::Absolute(address);
        assert!(!selected(&p));
    }
    for exit in [1, 2] {
        for src in [MirDef::Reg(MirReg::A), MirDef::VTemp(MirTempId(2))] {
            let mut p = original.clone();
            p.routines[0].blocks[exit].ops.push(MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
                src: MirValue::Def(src),
                width: MirWidth::Byte,
            });
            assert!(!selected(&p));
        }
        let mut p = original.clone();
        p.routines[0].blocks[exit].terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::VSet),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        };
        assert!(!selected(&p));
    }
}

#[test]
fn direct_word_compare_proof_keeps_condition_live_in_successor() {
    let mut blocks = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_local(1),
        MirCompareOp::Lt,
        false,
    );
    blocks[1].ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::Local {
            id: LocalId(2),
            offset: 0,
        }),
        src: MirValue::Def(MirDef::VTemp(MirTempId(2))),
        width: MirWidth::Byte,
    });
    let routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "direct_word_condition_live_successor".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..3).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks,
        effects: MirEffects::default(),
    };

    let proven =
        crate::mir6502::rewrite::pilots::proven_direct_word_relational_compare_branches(&routine, None)
            .expect("analysis succeeds");

    assert!(proven.is_empty());
}

#[test]
fn direct_word_lt_branch_preserves_cmp_to_sbc_carry_chain() {
    let mut blocks = direct_word_compare_blocks(
        direct_word_indirect(0, 5),
        direct_word_local(1),
        MirCompareOp::Lt,
        false,
    );
    let proven = [(MirBlockId(0), (0, MirWidth::Word))].into_iter().collect();

    assert_eq!(
        expand_proven_direct_word_relational_compare_branches(&mut blocks, &proven).0,
        1
    );
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::LoadIndirect { offset: 5, .. },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Lt,
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 0
                }),
                ..
            },
            MirOp::LoadIndirect { offset: 6, .. },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 1
                }),
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
                ..
            }
        ]
    ));
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CClear),
            ..
        }
    ));
}

#[test]
fn direct_word_ge_branch_uses_final_carry_set() {
    let mut blocks = direct_word_compare_blocks(
        direct_word_indirect(0, 0),
        direct_word_local(1),
        MirCompareOp::Ge,
        false,
    );
    let proven = [(MirBlockId(0), (0, MirWidth::Word))].into_iter().collect();

    assert_eq!(
        expand_proven_direct_word_relational_compare_branches(&mut blocks, &proven).0,
        1
    );
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CSet),
            ..
        }
    ));
}

#[test]
fn direct_word_gt_and_le_reverse_a_safe_indirect_rhs() {
    for (op, expected_flag) in [
        (MirCompareOp::Gt, MirFlagTest::CClear),
        (MirCompareOp::Le, MirFlagTest::CSet),
    ] {
        let mut blocks =
            direct_word_compare_blocks(direct_word_local(0), direct_word_indirect(1, 9), op, false);
        let proven = [(MirBlockId(0), (0, MirWidth::Word))].into_iter().collect();

        assert_eq!(
            expand_proven_direct_word_relational_compare_branches(&mut blocks, &proven).0,
            1
        );
        assert!(matches!(
            blocks[0].ops.as_slice(),
            [
                MirOp::MaterializeAddress { .. },
                MirOp::LoadIndirect { offset: 9, .. },
                MirOp::Compare {
                    right: MirValue::PointerCell(MirMem::Local {
                        id: LocalId(0),
                        offset: 0
                    }),
                    ..
                },
                MirOp::LoadIndirect { offset: 10, .. },
                MirOp::Binary {
                    right: MirValue::PointerCell(MirMem::Local {
                        id: LocalId(0),
                        offset: 1
                    }),
                    ..
                }
            ]
        ));
        assert!(matches!(
            &blocks[0].terminator,
            MirTerminator::Branch {
                cond: MirCond::FlagTest(flag),
                ..
            } if *flag == expected_flag
        ));
    }
}

#[test]
fn direct_word_relational_candidate_rejects_unsafe_reversal_and_signedness() {
    for op in [MirCompareOp::Gt, MirCompareOp::Le] {
        let unsupported =
            direct_word_compare_blocks(direct_word_indirect(0, 0), direct_word_local(1), op, false);
        assert!(direct_word_relational_compare_candidate(&unsupported[0].ops, 0).is_none());
    }
    for op in [MirCompareOp::Lt, MirCompareOp::Ge] {
        let unsupported =
            direct_word_compare_blocks(direct_word_local(0), direct_word_indirect(1, 0), op, false);
        assert!(direct_word_relational_compare_candidate(&unsupported[0].ops, 0).is_none());
    }
    let two_indirect = direct_word_compare_blocks(
        direct_word_indirect(0, 0),
        direct_word_indirect(1, 0),
        MirCompareOp::Lt,
        false,
    );
    assert!(direct_word_relational_compare_candidate(&two_indirect[0].ops, 0).is_none());

    let signed = direct_word_compare_blocks(
        direct_word_local(0),
        direct_word_local(1),
        MirCompareOp::Lt,
        true,
    );
    assert!(direct_word_relational_compare_candidate(&signed[0].ops, 0).is_none());
}

#[test]
fn dual_indirect_eq_compare_fuses_into_flags() {
    let left = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xAE),
    });
    let right = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xAC),
    });
    let mut ops = vec![MirOp::CompareIndirectBytes {
        dst: MirCondDest::Temp(MirTempId(0)),
        op: MirCompareOp::Eq,
        left,
        right,
        offset: 0,
        signed: false,
    }];
    let branch = MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    };

    let fused = materialize_terminator(MirBlockId(0), &branch, &ops, &Mir6502Config::default());
    assert!(matches!(
        fused,
        MirTerminator::Branch {
            cond: MirCond::FusedCompare {
                flag_test: MirFlagTest::ZSet,
                ..
            },
            ..
        }
    ));

    materialize_fused_compare_dest(MirBlockId(0), &fused, &mut ops);
    assert!(matches!(
        ops.as_slice(),
        [MirOp::CompareIndirectBytes {
            dst: MirCondDest::Flags,
            ..
        }]
    ));
}

#[test]
fn dual_indirect_gt_compare_is_not_single_flag_fused() {
    let consumer = |lo| {
        MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(lo),
        })
    };
    let ops = vec![MirOp::CompareIndirectBytes {
        dst: MirCondDest::Temp(MirTempId(0)),
        op: MirCompareOp::Gt,
        left: consumer(0xAE),
        right: consumer(0xAC),
        offset: 0,
        signed: false,
    }];
    let branch = MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    };

    assert_eq!(
        materialize_terminator(MirBlockId(0), &branch, &ops, &Mir6502Config::default(),),
        branch
    );
}

#[test]
fn analyzed_dual_indirect_equality_selection_uses_shared_dataflow_proofs() {
    for op in [MirCompareOp::Eq, MirCompareOp::Ne] {
        let mut routine = dual_indirect_compare_routine(op, false);
        let result = MirPreHomeRewriteDriver::default()
            .run_fixed_point(&mut routine, discover_dual_indirect_compares)
            .expect("dual compare analysis succeeds");

        assert_eq!(result.applied, 1);
        assert_eq!(routine.blocks[0].ops.len(), 3);
        assert!(matches!(
            routine.blocks[0].ops.last(),
            Some(MirOp::CompareIndirectBytes { op: selected, .. }) if *selected == op
        ));
    }
}

#[test]
fn analyzed_dual_indirect_selection_keeps_pointer_live_in_successor() {
    let mut routine = dual_indirect_compare_routine(MirCompareOp::Eq, true);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("blocked dual compare analysis succeeds");

    assert_eq!(result.applied, 0);
    assert_eq!(routine.blocks[0].ops.len(), 5);
}

#[test]
fn analyzed_dual_indirect_ordering_selection_swaps_strict_greater_operands() {
    let mut routine = dual_indirect_compare_routine(MirCompareOp::Gt, false);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("ordered dual compare analysis succeeds");

    assert_eq!(result.applied, 1);
    assert!(matches!(
        routine.blocks[0].ops.last(),
        Some(MirOp::CompareIndirectBytes {
            op: MirCompareOp::Lt,
            left: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xAC),
            }),
            right: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xAE),
            }),
            ..
        })
    ));
}

#[test]
fn adjacent_static_indexed_byte_compare_candidate_canonicalizes_index_plus_one() {
    let array = SymbolId(10);
    let index = SymbolId(11);
    let block = MirBlock {
        id: MirBlockId(0),
        label: "compare".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::LeaAddr {
                dst: MirDef::VTemp(MirTempId(12)),
                target: MirMem::Global {
                    id: array,
                    offset: 0,
                },
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(13)),
                src: MirAddr::Direct(MirMem::Global {
                    id: index,
                    offset: 0,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::VTemp(MirTempId(14)),
                left: MirValue::Def(MirDef::VTemp(MirTempId(13))),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(15)),
                src: MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(MirTempId(12))),
                    index: MirValue::Def(MirDef::VTemp(MirTempId(14))),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::LeaAddr {
                dst: MirDef::VTemp(MirTempId(16)),
                target: MirMem::Global {
                    id: array,
                    offset: 0,
                },
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(17)),
                src: MirAddr::Direct(MirMem::Global {
                    id: index,
                    offset: 0,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(18)),
                src: MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(MirTempId(16))),
                    index: MirValue::Def(MirDef::VTemp(MirTempId(17))),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(19)),
                op: MirCompareOp::Lt,
                left: MirValue::Def(MirDef::VTemp(MirTempId(15))),
                right: MirValue::Def(MirDef::VTemp(MirTempId(18))),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        terminator: MirTerminator::Branch {
            cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(19)))),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        },
    };

    let candidate = direct_indexed_byte_compare_candidate(&block)
        .expect("adjacent static indexed comparison is canonical");
    assert_eq!(candidate.start, 0);
    assert_eq!(candidate.consumed, 8);
    assert_eq!(candidate.required_upper_bound.max, 254);
    assert!(matches!(
        candidate.replacement.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(MirMem::Global { id, offset: 0 }),
                width: MirWidth::Byte,
            },
            MirOp::CompareDirectIndexedBytes {
                left: MirMem::Global { offset: 1, .. },
                right: MirMem::Global { offset: 0, .. },
                ..
            }
        ] if *id == index
    ));
}

#[test]
fn analyzed_dual_indirect_selection_rejects_absolute_pointer_sources() {
    let mut routine = dual_indirect_compare_routine(MirCompareOp::Eq, false);
    let MirOp::Load { src, .. } = &mut routine.blocks[0].ops[0] else {
        unreachable!("test shape starts with a pointer load")
    };
    *src = MirAddr::Direct(MirMem::Absolute(0xD000));

    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("rejected source analysis succeeds");

    assert_eq!(result.applied, 0);
    assert_eq!(routine.blocks[0].ops.len(), 5);
}

#[test]
fn analyzed_dual_indexed_byte_selection_covers_all_unsigned_predicates_and_operand_orders() {
    for op in [
        MirCompareOp::Eq,
        MirCompareOp::Ne,
        MirCompareOp::Lt,
        MirCompareOp::Le,
        MirCompareOp::Gt,
        MirCompareOp::Ge,
    ] {
        for reversed_operands in [false, true] {
            let mut routine =
                dual_indexed_byte_compare_routine(op, reversed_operands, false, false);
            let result = MirPreHomeRewriteDriver::default()
                .run_fixed_point(&mut routine, discover_dual_indirect_compares)
                .expect("dual indexed compare analysis succeeds");

            assert_eq!(result.applied, 1, "{op:?}, reversed={reversed_operands}");
            assert_eq!(
                result.applied_by_stat["dual-indexed-byte-compare"], 1,
                "{op:?}, reversed={reversed_operands}"
            );
            assert!(matches!(
                routine.blocks[0].ops.as_slice(),
                [
                    MirOp::MaterializeIndexedAddress {
                        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                            lo: MirFixedZpSlot(0xAE)
                        }),
                        scale: 1,
                        ..
                    },
                    MirOp::MaterializeIndexedAddress {
                        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                            lo: MirFixedZpSlot(0xAC)
                        }),
                        scale: 1,
                        ..
                    },
                    MirOp::CompareIndirectBytes { signed: false, .. }
                ]
            ));
        }
    }
}

#[test]
fn analyzed_dual_indexed_byte_selection_allows_equal_indexes_and_different_arrays() {
    let mut routine = dual_indexed_byte_compare_routine(MirCompareOp::Lt, false, true, false);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("equal-index compare analysis succeeds");

    assert_eq!(result.applied_by_stat["dual-indexed-byte-compare"], 1);
    assert!(matches!(
        &routine.blocks[0].ops[0],
        MirOp::MaterializeIndexedAddress { base, index, .. }
            if *base == pointer_word_param(0) && *index == pointer_word_param(1)
    ));
    assert!(matches!(
        &routine.blocks[0].ops[1],
        MirOp::MaterializeIndexedAddress { base, index, .. }
            if *base == pointer_word_param(2) && *index == pointer_word_param(1)
    ));
}

#[test]
fn analyzed_dual_indexed_byte_selection_supports_pointer_backed_arrays() {
    let mut routine = dual_indexed_byte_compare_routine(MirCompareOp::Ge, false, false, true);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("pointer-backed compare analysis succeeds");

    assert_eq!(result.applied_by_stat["dual-indexed-byte-compare"], 1);
    assert_eq!(routine.blocks[0].ops.len(), 3);
    assert!(matches!(
        routine.blocks[0].ops.last(),
        Some(MirOp::CompareIndirectBytes {
            op: MirCompareOp::Ge,
            ..
        })
    ));
}

#[test]
fn analyzed_dual_indexed_byte_selection_rejects_absolute_address_sources() {
    let mut routine = dual_indexed_byte_compare_routine(MirCompareOp::Lt, false, false, false);
    let MirOp::Load { src, .. } = &mut routine.blocks[0].ops[0] else {
        unreachable!("test shape starts with the first base load")
    };
    *src = MirAddr::Direct(MirMem::Absolute(0xD000));

    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("rejected indexed source analysis succeeds");

    assert_eq!(result.applied, 0);
    assert_eq!(routine.blocks[0].ops.len(), 7);
}

#[test]
fn analyzed_dual_indexed_byte_selection_keeps_live_scratch_pointer_pairs() {
    let mut routine = dual_indexed_byte_compare_routine(MirCompareOp::Lt, false, false, false);
    routine.blocks[1].ops.push(MirOp::LoadIndirect {
        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAE),
        }),
        dst: MirDef::Reg(MirReg::A),
        offset: 0,
    });

    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("live scratch-pair analysis succeeds");

    assert_eq!(result.applied, 0);
    assert_eq!(routine.blocks[0].ops.len(), 7);
}

#[test]
fn analyzed_dual_indexed_word_selection_covers_relations_and_operand_orders() {
    for op in [
        MirCompareOp::Lt,
        MirCompareOp::Le,
        MirCompareOp::Gt,
        MirCompareOp::Ge,
    ] {
        for reversed_operands in [false, true] {
            let mut routine =
                dual_indexed_word_compare_routine(op, reversed_operands, false, false);
            let result = MirPreHomeRewriteDriver::default()
                .run_fixed_point(&mut routine, discover_dual_indirect_compares)
                .expect("dual indexed word compare analysis succeeds");

            assert_eq!(result.applied, 1, "{op:?}, reversed={reversed_operands}");
            assert_eq!(
                result.applied_by_stat["dual-indexed-word-compare"], 1,
                "{op:?}, reversed={reversed_operands}"
            );
            assert!(matches!(
                routine.blocks[0].ops.as_slice(),
                [
                    MirOp::MaterializeIndexedAddress { scale: 2, .. },
                    MirOp::MaterializeIndexedAddress { scale: 2, .. },
                    MirOp::CompareIndirectWords {
                        op: MirCompareOp::Lt | MirCompareOp::Ge,
                        signed: false,
                        ..
                    }
                ]
            ));
        }
    }
}

#[test]
fn analyzed_dual_indexed_word_selection_supports_pointer_backing_and_equal_indexes() {
    let mut routine = dual_indexed_word_compare_routine(MirCompareOp::Ge, false, true, true);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("pointer-backed word compare analysis succeeds");

    assert_eq!(result.applied_by_stat["dual-indexed-word-compare"], 1);
    assert!(matches!(
        routine.blocks[0].ops.last(),
        Some(MirOp::CompareIndirectWords {
            op: MirCompareOp::Ge,
            ..
        })
    ));
}

#[test]
fn analyzed_dual_indexed_word_selection_rejects_high_byte_offset_overflow() {
    let mut routine = dual_indexed_word_compare_routine(MirCompareOp::Lt, false, false, false);
    for op in &mut routine.blocks[0].ops {
        if let MirOp::Load {
            src: MirAddr::ComputedIndex { offset, .. },
            ..
        } = op
        {
            *offset = u16::from(u8::MAX);
        }
    }

    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_dual_indirect_compares)
        .expect("overflowing offset analysis succeeds");

    assert_eq!(result.applied, 0);
}

#[test]
fn analyzed_addressed_byte_compare_forwards_loaded_byte_to_accumulator() {
    let mut routine = addressed_byte_compare_routine(false);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_compare_producers)
        .expect("addressed compare analysis succeeds");

    assert_eq!(result.applied, 1);
    assert!(matches!(
        routine.blocks[0].ops.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::ComputedIndex { .. },
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                }),
                width: MirWidth::Byte,
                ..
            }
        ]
    ));
}

#[test]
fn captured_byte_compare_preserves_capture_and_pointer_producers() {
    use crate::mir6502::rewrite::pilots::{
        captured_byte_compare_rank, discover_captured_byte_compares,
    };
    for op in [MirCompareOp::Le, MirCompareOp::Gt] {
        let mut routine = captured_byte_compare_routine(op);
        let prefix = routine.blocks[0].ops[..2].to_vec();
        let source = match &routine.blocks[0].ops[2] {
            MirOp::Load { src, .. } => src.clone(),
            _ => unreachable!(),
        };
        let mut observations = BTreeSet::new();
        let result = MirPreHomeRewriteDriver::default()
            .run_fixed_point_by_key(
                &mut routine,
                |routine, context| {
                    discover_captured_byte_compares(routine, context, &mut observations)
                },
                captured_byte_compare_rank,
            )
            .unwrap();
        assert_eq!(result.applied, 1);
        assert_eq!(&routine.blocks[0].ops[..2], prefix.as_slice());
        assert!(matches!(&routine.blocks[0].ops[2], MirOp::Load {
            dst: MirDef::Reg(MirReg::A), src, width: MirWidth::Byte,
        } if src == &source));
        assert!(matches!(&routine.blocks[0].ops[3], MirOp::Compare {
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::Def(MirDef::VTemp(MirTempId(1))), op: selected, ..
        } if *selected == if op == MirCompareOp::Le { MirCompareOp::Ge } else { MirCompareOp::Lt }));
        assert_eq!(captured_byte_compare_rank(&routine), 0);
    }
}

fn captured_byte_compare_routine(op: MirCompareOp) -> MirRoutine {
    let mut routine = addressed_byte_compare_routine(false);
    routine.temps.push(MirTemp { id: MirTempId(3) });
    let mut addressed = routine.blocks[0].ops.remove(0);
    if let MirOp::Load { src, .. } = &mut addressed {
        *src = MirAddr::Deref {
            ptr: MirValue::Def(MirDef::VTemp(MirTempId(3))),
            offset: 0,
        };
    }
    routine.blocks[0].ops.insert(
        1,
        MirOp::LoadImm {
            dst: MirDef::VTemp(MirTempId(3)),
            value: 0x7000,
            width: MirWidth::Word,
        },
    );
    routine.blocks[0].ops.insert(2, addressed);
    if let MirOp::Compare {
        op: predicate,
        left,
        right,
        ..
    } = &mut routine.blocks[0].ops[3]
    {
        *predicate = op;
        std::mem::swap(left, right);
    }
    routine
}

#[test]
fn analyzed_addressed_byte_compare_keeps_value_live_in_successor() {
    let mut routine = addressed_byte_compare_routine(true);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, discover_compare_producers)
        .expect("blocked addressed compare analysis succeeds");

    assert_eq!(result.applied, 0);
    assert_eq!(routine.blocks[0].ops.len(), 3);
}

fn addressed_byte_compare_routine(value_live_after: bool) -> MirRoutine {
    let temp = |id| MirDef::VTemp(MirTempId(id));
    let value = |id| MirValue::Def(temp(id));
    let mut then_ops = Vec::new();
    if value_live_after {
        then_ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            src: value(0),
            width: MirWidth::Byte,
        });
    }
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "addressed_compare".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..3).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: vec![
                    MirOp::Load {
                        dst: temp(0),
                        src: MirAddr::ComputedIndex {
                            base: MirValue::ConstU16(0x4000),
                            index: MirValue::ConstU8(2),
                            elem_size: 1,
                            offset: 0,
                        },
                        width: MirWidth::Byte,
                    },
                    MirOp::Load {
                        dst: temp(1),
                        src: MirAddr::Direct(MirMem::Param {
                            id: ParamId(0),
                            offset: 0,
                        }),
                        width: MirWidth::Byte,
                    },
                    MirOp::Compare {
                        dst: MirCondDest::Temp(MirTempId(2)),
                        op: MirCompareOp::Eq,
                        left: value(0),
                        right: value(1),
                        width: MirWidth::Byte,
                        signed: false,
                    },
                ],
                terminator: MirTerminator::Branch {
                    cond: MirCond::BoolValue(value(2)),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "then".to_string(),
                params: Vec::new(),
                ops: then_ops,
                terminator: MirTerminator::Return,
            },
            MirBlock {
                id: MirBlockId(2),
                label: "else".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            },
        ],
        effects: MirEffects::default(),
    }
}

fn dual_indirect_compare_routine(op: MirCompareOp, pointer_live_after: bool) -> MirRoutine {
    let pointer = |id| MirDef::VTemp(MirTempId(id));
    let pointer_value = |id| MirValue::Def(pointer(id));
    let param = |id| MirMem::Param {
        id: ParamId(id),
        offset: 0,
    };
    let mut then_ops = Vec::new();
    if pointer_live_after {
        then_ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            src: pointer_value(0),
            width: MirWidth::Word,
        });
    }
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "dual_compare".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..5).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: vec![
                    MirOp::Load {
                        dst: pointer(0),
                        src: MirAddr::Direct(param(0)),
                        width: MirWidth::Word,
                    },
                    MirOp::Load {
                        dst: pointer(1),
                        src: MirAddr::Deref {
                            ptr: pointer_value(0),
                            offset: 0,
                        },
                        width: MirWidth::Byte,
                    },
                    MirOp::Load {
                        dst: pointer(2),
                        src: MirAddr::Direct(param(1)),
                        width: MirWidth::Word,
                    },
                    MirOp::Load {
                        dst: pointer(3),
                        src: MirAddr::Deref {
                            ptr: pointer_value(2),
                            offset: 0,
                        },
                        width: MirWidth::Byte,
                    },
                    MirOp::Compare {
                        dst: MirCondDest::Temp(MirTempId(4)),
                        op,
                        left: pointer_value(1),
                        right: pointer_value(3),
                        width: MirWidth::Byte,
                        signed: false,
                    },
                ],
                terminator: MirTerminator::Branch {
                    cond: MirCond::BoolValue(pointer_value(4)),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "then".to_string(),
                params: Vec::new(),
                ops: then_ops,
                terminator: MirTerminator::Return,
            },
            MirBlock {
                id: MirBlockId(2),
                label: "else".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            },
        ],
        effects: MirEffects::default(),
    }
}

fn pointer_word_param(id: u32) -> MirValue {
    let lo = MirMem::Param {
        id: ParamId(id),
        offset: 0,
    };
    let hi = MirMem::Param {
        id: ParamId(id),
        offset: 1,
    };
    MirValue::Word {
        lo: Box::new(MirValue::PointerCell(lo)),
        hi: Box::new(MirValue::PointerCell(hi)),
    }
}

fn dual_indexed_byte_compare_routine(
    op: MirCompareOp,
    reversed_operands: bool,
    equal_indexes: bool,
    pointer_backed: bool,
) -> MirRoutine {
    dual_indexed_compare_routine(
        op,
        reversed_operands,
        equal_indexes,
        pointer_backed,
        MirWidth::Byte,
        1,
    )
}

fn dual_indexed_word_compare_routine(
    op: MirCompareOp,
    reversed_operands: bool,
    equal_indexes: bool,
    pointer_backed: bool,
) -> MirRoutine {
    dual_indexed_compare_routine(
        op,
        reversed_operands,
        equal_indexes,
        pointer_backed,
        MirWidth::Word,
        2,
    )
}

fn dual_indexed_compare_routine(
    op: MirCompareOp,
    reversed_operands: bool,
    equal_indexes: bool,
    pointer_backed: bool,
    width: MirWidth,
    elem_size: u16,
) -> MirRoutine {
    let temp_def = |id| MirDef::VTemp(MirTempId(id));
    let temp_value = |id| MirValue::Def(temp_def(id));
    let param = |id| MirMem::Param {
        id: ParamId(id),
        offset: 0,
    };
    let second_index_param = if equal_indexes { 1 } else { 3 };
    let (ops, first_result, second_result, compare_temp) = if pointer_backed {
        (
            vec![
                MirOp::Load {
                    dst: temp_def(0),
                    src: MirAddr::Direct(param(1)),
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: temp_def(1),
                    src: MirAddr::PointerIndex {
                        ptr: param(0),
                        index: temp_value(0),
                        elem_size,
                        offset: 0,
                    },
                    width,
                },
                MirOp::Load {
                    dst: temp_def(2),
                    src: MirAddr::Direct(param(second_index_param)),
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: temp_def(3),
                    src: MirAddr::PointerIndex {
                        ptr: param(2),
                        index: temp_value(2),
                        elem_size,
                        offset: 0,
                    },
                    width,
                },
            ],
            1,
            3,
            4,
        )
    } else {
        (
            vec![
                MirOp::Load {
                    dst: temp_def(0),
                    src: MirAddr::Direct(param(0)),
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: temp_def(1),
                    src: MirAddr::Direct(param(1)),
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: temp_def(2),
                    src: MirAddr::ComputedIndex {
                        base: temp_value(0),
                        index: temp_value(1),
                        elem_size,
                        offset: 0,
                    },
                    width,
                },
                MirOp::Load {
                    dst: temp_def(3),
                    src: MirAddr::Direct(param(2)),
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: temp_def(4),
                    src: MirAddr::Direct(param(second_index_param)),
                    width: MirWidth::Word,
                },
                MirOp::Load {
                    dst: temp_def(5),
                    src: MirAddr::ComputedIndex {
                        base: temp_value(3),
                        index: temp_value(4),
                        elem_size,
                        offset: 0,
                    },
                    width,
                },
            ],
            2,
            5,
            6,
        )
    };
    let (left, right) = if reversed_operands {
        (second_result, first_result)
    } else {
        (first_result, second_result)
    };
    let mut ops = ops;
    ops.push(MirOp::Compare {
        dst: MirCondDest::Temp(MirTempId(compare_temp)),
        op,
        left: temp_value(left),
        right: temp_value(right),
        width,
        signed: false,
    });

    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: format!("dual_indexed_{width:?}_compare"),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..=compare_temp)
            .map(|id| MirTemp { id: MirTempId(id) })
            .collect(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops,
                terminator: MirTerminator::Branch {
                    cond: MirCond::BoolValue(temp_value(compare_temp)),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "then".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            },
            MirBlock {
                id: MirBlockId(2),
                label: "else".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            },
        ],
        effects: MirEffects::default(),
    }
}

#[test]
fn static_address_split_stays_symbolic_until_final_emit_layout() {
    let static_id = SymbolId(0);
    let mut program = empty_test_program();
    program.statics.push(MirStatic {
        id: static_id,
        name: "__test_static".to_string(),
        ty: "Byte*".to_string(),
        image: MirDataImage {
            bytes: vec![0x41, 0x42],
            relocations: Vec::new(),
        },
        display: "AB".to_string(),
        alignment: 1,
        mutable: false,
        section: "static".to_string(),
    });
    let layout = MaterializeLayout::new(&program, 0x3000);

    let (lo, hi) = split_value(MirValue::StaticAddr(static_id), &layout);

    let mem = MirMem::Static {
        id: static_id,
        offset: 0,
    };
    assert_eq!(
        lo,
        MirValue::StorageAddrByte {
            mem: mem.clone(),
            byte: 0,
        }
    );
    assert_eq!(hi, MirValue::StorageAddrByte { mem, byte: 1 });
}

#[test]
fn word_zero_equality_branch_expands_to_single_or_test() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let value = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(0)),
                op: MirCompareOp::Eq,
                left: MirValue::PointerCell(value.clone()),
                right: MirValue::ConstU16(0),
                width: MirWidth::Word,
                signed: false,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Or,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 1,
                }),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            }
        ]
    ));
    assert_eq!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZSet),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        }
    );
}

#[test]
fn reversed_word_zero_inequality_branch_uses_nonzero_or_test() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(0)),
                op: MirCompareOp::Ne,
                left: MirValue::ConstU16(0),
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                width: MirWidth::Word,
                signed: false,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZClear),
            ..
        }
    ));
}

fn direct_unsigned_word_compare_blocks(op: MirCompareOp) -> Vec<MirBlock> {
    vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(0)),
                op,
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                }),
                width: MirWidth::Word,
                signed: false,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]
}

#[test]
fn direct_unsigned_word_lt_branch_uses_cmp_sbc_carry_chain() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = direct_unsigned_word_compare_blocks(MirCompareOp::Lt);

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Lt,
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                }),
                width: MirWidth::Byte,
                signed: false,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 1,
                }),
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 1,
                }),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            }
        ]
    ));
    assert_eq!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CClear),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        }
    );
}

#[test]
fn direct_unsigned_word_ge_branch_uses_set_carry_result() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = direct_unsigned_word_compare_blocks(MirCompareOp::Ge);

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CSet),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        }
    );
}

#[test]
fn direct_unsigned_word_gt_branch_reverses_operands() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = direct_unsigned_word_compare_blocks(MirCompareOp::Gt);

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [
            MirOp::Compare {
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                }),
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(1),
                    offset: 1,
                }),
                right: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 1,
                }),
                carry_in: Some(MirCarryIn::FromPrevious),
                ..
            }
        ]
    ));
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CClear),
            ..
        }
    ));
}

#[test]
fn direct_unsigned_word_le_branch_reverses_operands_and_tests_set_carry() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = direct_unsigned_word_compare_blocks(MirCompareOp::Le);

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0].ops.first(),
        Some(MirOp::Compare {
            left: MirValue::PointerCell(MirMem::Local { id: LocalId(1), .. }),
            right: MirValue::PointerCell(MirMem::Local { id: LocalId(0), .. }),
            ..
        })
    ));
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::CSet),
            ..
        }
    ));
}

fn signed_return_word_zero_ops(op: MirCompareOp, zero_on_left: bool) -> Vec<MirOp> {
    let result = MirDef::VTemp(MirTempId(0));
    let result_value = MirValue::Def(result.clone());
    let zero = MirValue::ConstU16(0);
    let (left, right) = if zero_on_left {
        (zero, result_value)
    } else {
        (result_value, zero)
    };
    vec![
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: Some(MirCallResult {
                dst: result,
                width: MirWidth::Word,
                home: MirResultHome::ReturnSlot { offset: 0 },
            }),
            effects: MirEffects::default(),
        },
        MirOp::Compare {
            dst: MirCondDest::Temp(MirTempId(1)),
            op,
            left,
            right,
            width: MirWidth::Word,
            signed: true,
        },
    ]
}

#[test]
fn signed_word_zero_candidate_normalizes_relations_and_operand_order() {
    for (op, reversed) in [
        (MirCompareOp::Lt, MirCompareOp::Gt),
        (MirCompareOp::Le, MirCompareOp::Ge),
        (MirCompareOp::Gt, MirCompareOp::Lt),
        (MirCompareOp::Ge, MirCompareOp::Le),
    ] {
        let direct =
            analyzed_signed_word_zero_compare_candidate(&signed_return_word_zero_ops(op, false), 0)
                .expect("return-word relation against zero should select");
        assert_eq!(direct.compare_op, op);
        assert_eq!(
            direct.source_lo,
            MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0)))
        );
        assert_eq!(
            direct.source_hi,
            MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1)))
        );
        assert!(matches!(
            direct.prefix_ops.as_slice(),
            [MirOp::Call { result: None, .. }]
        ));

        let reversed_candidate =
            analyzed_signed_word_zero_compare_candidate(&signed_return_word_zero_ops(op, true), 0)
                .expect("zero against return-word relation should select");
        assert_eq!(reversed_candidate.compare_op, reversed);
    }
}

fn signed_word_zero_load_ops(op: MirCompareOp, zero_on_left: bool) -> Vec<MirOp> {
    let loaded = MirDef::VTemp(MirTempId(0));
    let loaded_value = MirValue::Def(loaded.clone());
    let zero = MirValue::ConstU16(0);
    let (left, right) = if zero_on_left {
        (zero, loaded_value)
    } else {
        (loaded_value, zero)
    };
    vec![
        MirOp::Load {
            dst: loaded,
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(0),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Compare {
            dst: MirCondDest::Temp(MirTempId(1)),
            op,
            left,
            right,
            width: MirWidth::Word,
            signed: true,
        },
    ]
}

#[test]
fn signed_word_zero_candidate_selects_direct_memory_for_every_relation() {
    for op in [
        MirCompareOp::Lt,
        MirCompareOp::Le,
        MirCompareOp::Gt,
        MirCompareOp::Ge,
    ] {
        for zero_on_left in [false, true] {
            let candidate = analyzed_signed_word_zero_compare_candidate(
                &signed_word_zero_load_ops(op, zero_on_left),
                0,
            )
            .expect("direct-memory signed relation against zero should select");
            assert_eq!(candidate.consumed, 2);
            assert_eq!(
                candidate.source_lo,
                MirValue::PointerCell(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                })
            );
            assert_eq!(
                candidate.source_hi,
                MirValue::PointerCell(MirMem::Param {
                    id: ParamId(0),
                    offset: 1,
                })
            );
        }
    }
}

#[test]
fn signed_word_zero_candidate_selects_structured_globals_but_not_absolute_memory() {
    let mut global_ops = signed_word_zero_load_ops(MirCompareOp::Lt, false);
    let MirOp::Load { src, .. } = &mut global_ops[0] else {
        unreachable!("test producer is a load")
    };
    *src = MirAddr::Direct(MirMem::Global {
        id: crate::nir::SymbolId(19),
        offset: 4,
    });

    let candidate = analyzed_signed_word_zero_compare_candidate(&global_ops, 0)
        .expect("structured global signed relation against zero should select");
    assert_eq!(
        candidate.source_lo,
        MirValue::PointerCell(MirMem::Global {
            id: crate::nir::SymbolId(19),
            offset: 4,
        })
    );
    assert_eq!(
        candidate.source_hi,
        MirValue::PointerCell(MirMem::Global {
            id: crate::nir::SymbolId(19),
            offset: 5,
        })
    );

    let mut absolute_ops = global_ops;
    let MirOp::Load { src, .. } = &mut absolute_ops[0] else {
        unreachable!("test producer is a load")
    };
    *src = MirAddr::Direct(MirMem::Absolute(0xD000));
    assert!(
        analyzed_signed_word_zero_compare_candidate(&absolute_ops, 0).is_none(),
        "absolute and hardware-visible memory must retain conservative reads"
    );
}

#[test]
fn signed_word_zero_sign_branch_uses_only_the_high_lane() {
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: signed_word_zero_load_ops(MirCompareOp::Lt, false),
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(1)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];
    let proven = [(MirBlockId(0), 0)].into_iter().collect();

    assert_eq!(
        expand_proven_signed_word_zero_compare_branches(&mut blocks, &proven),
        1
    );
    assert_eq!(
        blocks[0].ops,
        vec![MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::PointerCell(MirMem::Param {
                id: ParamId(0),
                offset: 1,
            }),
            width: MirWidth::Byte,
        }]
    );
    assert!(matches!(
        blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::NSet),
            ..
        }
    ));
}

#[test]
fn signed_word_zero_sign_branch_accepts_incoming_a_x_pair() {
    let ops = vec![MirOp::Compare {
        dst: MirCondDest::Temp(MirTempId(0)),
        op: MirCompareOp::Ge,
        left: MirValue::Word {
            lo: Box::new(MirValue::Def(MirDef::Reg(MirReg::A))),
            hi: Box::new(MirValue::Def(MirDef::Reg(MirReg::X))),
        },
        right: MirValue::ConstU16(0),
        width: MirWidth::Word,
        signed: true,
    }];

    let candidate = analyzed_signed_word_zero_compare_candidate(&ops, 0)
        .expect("incoming A/X signed sign test should select");
    assert_eq!(candidate.source_hi, MirValue::Def(MirDef::Reg(MirReg::X)));
    assert_eq!(candidate.consumed, 1);
}

#[test]
fn signed_word_lt_branch_uses_compact_overflow_path_for_direct_values() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(0)),
                op: MirCompareOp::Lt,
                left: MirValue::Word {
                    lo: Box::new(MirValue::ConstU8(0xFF)),
                    hi: Box::new(MirValue::ConstU8(0x7F)),
                },
                right: MirValue::Word {
                    lo: Box::new(MirValue::ConstU8(0x00)),
                    hi: Box::new(MirValue::ConstU8(0x80)),
                },
                width: MirWidth::Word,
                signed: true,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert!(
        blocks
            .iter()
            .any(|block| block.label.starts_with("cmp_i16_sub_")),
        "{blocks:#?}"
    );
    assert!(
        blocks
            .iter()
            .any(|block| block.label.starts_with("cmp_i16_v_set_")),
        "{blocks:#?}"
    );
    assert!(
        blocks
            .iter()
            .any(|block| block.label.starts_with("cmp_i16_v_clear_")),
        "{blocks:#?}"
    );
    assert!(
        !blocks
            .iter()
            .any(|block| block.label.starts_with("cmp_i16_left_sign_")),
        "{blocks:#?}"
    );
}

#[test]
fn compare_operand_prebranch_fold_enables_compact_signed_word_branch() {
    let mut program = empty_test_program();
    program.routines.push(MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "Main".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: Vec::new(),
        effects: MirEffects::default(),
    });
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut stats = MirPeepholeStats::default();
    let mut blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::VTemp(MirTempId(1)),
                    src: MirAddr::Direct(MirMem::Param {
                        id: ParamId(0),
                        offset: 0,
                    }),
                    width: MirWidth::Word,
                },
                MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(0)),
                    op: MirCompareOp::Lt,
                    left: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                    right: MirValue::ConstU16(0),
                    width: MirWidth::Word,
                    signed: true,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ];

    fold_compare_operand_producers_before_branches(&mut blocks, RoutineId(0), &mut stats);
    assert!(matches!(
        blocks[0].ops.as_slice(),
        [MirOp::Compare {
            left: MirValue::Word { .. },
            right: MirValue::ConstU16(0),
            width: MirWidth::Word,
            signed: true,
            ..
        }]
    ));

    expand_compare_branch_consumers(&mut blocks, &layout, &Mir6502Config::default());

    assert!(
        blocks
            .iter()
            .any(|block| block.label.starts_with("cmp_i16_sub_")),
        "{blocks:#?}"
    );
    assert!(
        !blocks
            .iter()
            .any(|block| block.label.starts_with("cmp_i16_left_sign_")),
        "{blocks:#?}"
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("compare-operand-consumer-prebranch"),
        Some(&1)
    );
}

#[test]
fn prebranch_narrows_byte_derived_word_bitmask_zero_compare() {
    let mut blocks = vec![byte_derived_word_bitmask_compare_block(MirWidth::Byte)];
    let mut stats = MirPeepholeStats::default();

    fold_compare_operand_producers_before_branches(&mut blocks, RoutineId(0), &mut stats);

    assert!(matches!(
        &blocks[0].ops[1],
        MirOp::Binary {
            op: MirBinaryOp::And,
            left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
            right: MirValue::ConstU8(4),
            width: MirWidth::Byte,
            ..
        }
    ));
    assert!(matches!(
        &blocks[0].ops[2],
        MirOp::Compare {
            op: MirCompareOp::Ne,
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            signed: false,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-derived-word-bitwise-zero-compare-narrowed"),
        Some(&1)
    );
}

#[test]
fn prebranch_keeps_word_bitmask_when_operand_is_not_byte_derived() {
    let mut blocks = vec![byte_derived_word_bitmask_compare_block(MirWidth::Word)];
    let mut stats = MirPeepholeStats::default();

    fold_compare_operand_producers_before_branches(&mut blocks, RoutineId(0), &mut stats);

    assert!(matches!(
        &blocks[0].ops[1],
        MirOp::Binary {
            width: MirWidth::Word,
            ..
        }
    ));
    assert!(matches!(
        &blocks[0].ops[2],
        MirOp::Compare {
            width: MirWidth::Word,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-derived-word-bitwise-zero-compare-narrowed"),
        None
    );
}

#[test]
fn prebranch_keeps_byte_word_bitmask_with_a_nonzero_high_mask() {
    let mut block = byte_derived_word_bitmask_compare_block(MirWidth::Byte);
    let MirOp::Binary { right, .. } = &mut block.ops[1] else {
        panic!("expected binary")
    };
    *right = MirValue::ConstU16(0x0100);
    let mut blocks = vec![block];
    let mut stats = MirPeepholeStats::default();

    fold_compare_operand_producers_before_branches(&mut blocks, RoutineId(0), &mut stats);

    assert!(matches!(
        &blocks[0].ops[1],
        MirOp::Binary {
            right: MirValue::ConstU16(0x0100),
            width: MirWidth::Word,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-derived-word-bitwise-zero-compare-narrowed"),
        None
    );
}

#[test]
fn prebranch_keeps_byte_word_bitmask_result_with_a_later_use() {
    let mut block = byte_derived_word_bitmask_compare_block(MirWidth::Byte);
    block.ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::Local {
            id: LocalId(0),
            offset: 0,
        }),
        src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
        width: MirWidth::Word,
    });
    let mut blocks = vec![block];
    let mut stats = MirPeepholeStats::default();

    fold_compare_operand_producers_before_branches(&mut blocks, RoutineId(0), &mut stats);

    assert!(matches!(
        &blocks[0].ops[1],
        MirOp::Binary {
            width: MirWidth::Word,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-derived-word-bitwise-zero-compare-narrowed"),
        None
    );
}

fn byte_derived_word_bitmask_compare_block(source_width: MirWidth) -> MirBlock {
    MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(0)),
                src: MirAddr::Direct(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                }),
                width: source_width,
            },
            MirOp::Binary {
                op: MirBinaryOp::And,
                dst: MirDef::VTemp(MirTempId(1)),
                left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                right: MirValue::ConstU16(4),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(2)),
                op: MirCompareOp::Ne,
                left: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                right: MirValue::ConstU16(0),
                width: MirWidth::Word,
                signed: false,
            },
        ],
        terminator: MirTerminator::Branch {
            cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(2)))),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        },
    }
}

#[test]
fn byte_binary_compare_consumer_forwards_logic_result_to_a() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(7));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: temp.clone(),
                left: MirValue::ConstU8(0xAA),
                right: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Binary {
                dst: MirDef::Reg(MirReg::A),
                ..
            },
            MirOp::Compare {
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                ..
            }
        ]
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-binary-compare-consumer")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-binary-compare-forwardable")
            .copied(),
        Some(1)
    );
}

#[test]
fn synthetic_high_byte_of_scalar_byte_storage_normalizes_to_zero() {
    let program = byte_scalar_storage_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);

    let ops = normalize_synthetic_byte_storage_high_ops(
        vec![
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(MirMem::Local {
                    id: LocalId(0),
                    offset: 1,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Param {
                    id: ParamId(0),
                    offset: 1,
                }),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 1,
                }),
                right: MirValue::PointerCell(MirMem::Param {
                    id: ParamId(0),
                    offset: 1,
                }),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        RoutineId(0),
        &layout,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value: 0,
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                left: MirValue::ConstU8(0),
                right: MirValue::ConstU8(0),
                ..
            }
        ]
    ));
}

#[test]
fn word_load_store_of_scalar_byte_storage_uses_zero_high_byte() {
    let program = byte_scalar_storage_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(1)),
                src: MirAddr::Direct(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                width: MirWidth::Word,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );
    let ops = normalize_synthetic_byte_storage_high_ops(ops, RoutineId(0), &layout);

    assert!(
        matches!(
            ops.as_slice(),
            [
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirValue::PointerCell(MirMem::Local {
                        id: LocalId(0),
                        offset: 0
                    }),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Param {
                        id: ParamId(0),
                        offset: 0
                    }),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirValue::ConstU8(0),
                    width: MirWidth::Byte,
                }
            ]
        ),
        "{ops:#?}"
    );
}

#[test]
fn byte_binary_compare_consumer_forwards_carry_safe_add_result_to_a() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(7));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: temp.clone(),
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
                ..
            },
            MirOp::Compare {
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                ..
            }
        ]
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-binary-compare-consumer")
            .copied(),
        Some(1)
    );
}

#[test]
fn byte_binary_compare_consumer_normalizes_unspecified_add_carry_before_forwarding() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(7));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: temp.clone(),
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
                ..
            },
            MirOp::Compare {
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                ..
            }
        ]
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-binary-compare-consumer")
            .copied(),
        Some(1)
    );
}

#[test]
fn byte_binary_compare_consumer_forwards_lane_result_to_a() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTempByte {
        id: MirTempId(7),
        byte: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::And,
                dst: temp.clone(),
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                right: MirValue::ConstU8(0x80),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Ne,
                left: MirValue::Def(temp),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Binary {
                dst: MirDef::Reg(MirReg::A),
                ..
            },
            MirOp::Compare {
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                ..
            }
        ]
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-binary-compare-consumer")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-binary-compare-forwardable")
            .copied(),
        Some(1)
    );
}

#[test]
fn byte_binary_compare_consumer_keeps_result_used_after_compare() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(7));
    let sink = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: temp.clone(),
                left: MirValue::ConstU8(0xAA),
                right: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp.clone()),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
            MirOp::Store {
                dst: MirAddr::Direct(sink),
                src: MirValue::Def(temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.first(),
        Some(MirOp::Binary {
            dst: MirDef::VTemp(MirTempId(7)),
            ..
        })
    ));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("byte-binary-compare-consumer")
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("byte-binary-compare-blocked-live-after")
            .copied(),
        Some(1)
    );
}

#[test]
fn compare_operand_consumer_folds_loadimm_move_and_direct_load() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let imm = MirDef::VTemp(MirTempId(71));
    let moved = MirDef::VTemp(MirTempId(72));
    let loaded = MirDef::VTemp(MirTempId(73));
    let source = MirMem::Local {
        id: LocalId(71),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::LoadImm {
                dst: imm.clone(),
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: moved.clone(),
                src: MirValue::Def(imm),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: loaded.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Lt,
                left: MirValue::Def(moved),
                right: MirValue::Def(loaded),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [MirOp::Compare {
            left: MirValue::ConstU8(7),
            right: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
            ..
        }] if mem == &source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("compare-operand-consumer")
            .copied(),
        Some(1)
    );
}

#[test]
fn compare_operand_consumer_folds_word_load_and_immediate() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let loaded = MirDef::VTemp(MirTempId(74));
    let imm = MirDef::VTemp(MirTempId(75));
    let source = MirMem::Local {
        id: LocalId(74),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: loaded.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Word,
            },
            MirOp::LoadImm {
                dst: imm.clone(),
                value: 0x1234,
                width: MirWidth::Word,
            },
            MirOp::Compare {
                dst: MirCondDest::Temp(MirTempId(76)),
                op: MirCompareOp::Eq,
                left: MirValue::Def(loaded),
                right: MirValue::Def(imm),
                width: MirWidth::Word,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [MirOp::Compare {
            left: MirValue::Word { lo, hi },
            right: MirValue::ConstU16(0x1234),
            width: MirWidth::Word,
            ..
        }] if matches!(lo.as_ref(), MirValue::PointerCell(mem) if mem == &source)
            && matches!(hi.as_ref(), MirValue::PointerCell(mem) if mem == &offset_mem(&source, 1))
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("compare-operand-consumer")
            .copied(),
        Some(1)
    );
}

#[test]
fn carry_observability_counts_unspecified_add_sub_carry() {
    let mut program = empty_test_program();
    program.routines[0].blocks = vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(1),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
        ],
        terminator: MirTerminator::Return,
    }];
    let mut stats = MirPeepholeStats::default();

    record_unspecified_add_sub_carry_observability(&program, &mut stats);

    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("mir6502-carry-none-addsub").copied(), Some(2));
    assert_eq!(
        counts.get("mir6502-carry-none-addsub-byte").copied(),
        Some(1)
    );
    assert_eq!(
        counts.get("mir6502-carry-none-addsub-word").copied(),
        Some(1)
    );
    assert_eq!(counts.get("mir6502-carry-none-add").copied(), Some(1));
    assert_eq!(counts.get("mir6502-carry-none-sub").copied(), Some(1));
}

#[test]
fn binary_temp_consumer_observability_counts_store_consumer() {
    let temp = MirDef::VTemp(MirTempId(11));
    let ops = vec![
        MirOp::Binary {
            op: MirBinaryOp::Xor,
            dst: temp.clone(),
            left: MirValue::ConstU8(0xF0),
            right: MirValue::ConstU8(0x0F),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            src: MirValue::Def(temp),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    record_binary_temp_consumer_observation(
        &ops,
        0,
        &MirTerminator::Return,
        RoutineId(0),
        &mut stats,
    );

    let counts = stats.aggregate_counts();
    assert_eq!(
        counts.get("binary-temp-consumer-candidates").copied(),
        Some(1)
    );
    assert_eq!(counts.get("binary-temp-consumer-store").copied(), Some(1));
    assert_eq!(counts.get("binary-temp-consumer-byte").copied(), Some(1));
    assert_eq!(counts.get("binary-temp-consumer-op-xor").copied(), Some(1));
    assert_eq!(
        counts.get("binary-temp-consumer-single-use").copied(),
        Some(1)
    );
}

#[test]
fn binary_temp_consumer_observability_counts_indirect_store_consumer() {
    let temp = MirDef::VTemp(MirTempId(12));
    let ops = vec![
        MirOp::Binary {
            op: MirBinaryOp::And,
            dst: temp.clone(),
            left: MirValue::ConstU8(0x7F),
            right: MirValue::ConstU8(0x55),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::StoreIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            src: MirValue::Def(temp),
            offset: 0,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    record_binary_temp_consumer_observation(
        &ops,
        0,
        &MirTerminator::Return,
        RoutineId(0),
        &mut stats,
    );

    let counts = stats.aggregate_counts();
    assert_eq!(
        counts.get("binary-temp-consumer-store-indirect").copied(),
        Some(1)
    );
    assert_eq!(counts.get("binary-temp-consumer-op-and").copied(), Some(1));
}

#[test]
fn binary_temp_consumer_observability_counts_call_arg_and_later_use() {
    let producer_operand = MirDef::VTemp(MirTempId(13));
    let temp = MirDef::VTemp(MirTempId(14));
    let ops = vec![
        MirOp::Binary {
            op: MirBinaryOp::Or,
            dst: temp.clone(),
            left: MirValue::Def(producer_operand),
            right: MirValue::ConstU8(0x80),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![MirCallArg {
                value: MirValue::Def(temp.clone()),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::A),
            }],
            result: None,
            effects: MirEffects::default(),
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(1),
                offset: 0,
            }),
            src: MirValue::Def(temp),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    record_binary_temp_consumer_observation(
        &ops,
        0,
        &MirTerminator::Return,
        RoutineId(0),
        &mut stats,
    );

    let counts = stats.aggregate_counts();
    assert_eq!(
        counts.get("binary-temp-consumer-call-arg").copied(),
        Some(1)
    );
    assert_eq!(
        counts.get("binary-temp-consumer-live-after").copied(),
        Some(1)
    );
    assert_eq!(
        counts.get("binary-temp-consumer-temp-operands").copied(),
        Some(1)
    );
}

#[test]
fn binary_temp_consumer_observability_counts_binary_chain() {
    let temp = MirDef::VTemp(MirTempId(15));
    let ops = vec![
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: temp.clone(),
            left: MirValue::ConstU8(1),
            right: MirValue::ConstU8(2),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Binary {
            op: MirBinaryOp::Sub,
            dst: MirDef::VTemp(MirTempId(16)),
            left: MirValue::Def(temp),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Set),
            carry_out: MirCarryOut::Ignore,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    record_binary_temp_consumer_observation(
        &ops,
        0,
        &MirTerminator::Return,
        RoutineId(0),
        &mut stats,
    );

    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("binary-temp-consumer-binary").copied(), Some(1));
    assert_eq!(counts.get("binary-temp-consumer-op-add").copied(), Some(1));
}

#[test]
fn byte_binary_direct_store_consumer_forwards_temp_operand() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src_temp = MirDef::VTemp(MirTempId(17));
    let result_temp = MirDef::VTemp(MirTempId(18));
    let store_dst = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: result_temp.clone(),
                left: MirValue::Def(src_temp.clone()),
                right: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(def),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }
        ] if def == &src_temp && dst == &store_dst
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
    assert!(report.contains("window=[#0=Binary"));
    assert!(report.contains("#1=Store"));
}

#[test]
fn byte_memory_update_commuted_add_one_uses_inc() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let load_temp = MirDef::VTemp(MirTempId(181));
    let result_temp = MirDef::VTemp(MirTempId(182));
    let update_mem = MirMem::Local {
        id: LocalId(18),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: load_temp.clone(),
                src: MirAddr::Direct(update_mem.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::ConstU8(1),
                right: MirValue::Def(load_temp),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(update_mem.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [MirOp::UpdateMem {
            op: MirUpdateOp::Inc,
            mem,
            width: MirWidth::Byte,
        }] if mem == &update_mem
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
}

#[test]
fn byte_memory_update_add_ff_uses_dec() {
    let update_mem = MirMem::Local {
        id: LocalId(19),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(update_mem.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0xff),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(update_mem.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];
    let mut folded = Vec::new();

    assert_eq!(
        store_consumers::try_fold_direct_inc_dec_update(
            &ops,
            0,
            &MirTerminator::Return,
            &mut folded,
        ),
        Some(3)
    );

    assert!(matches!(
        folded.as_slice(),
        [MirOp::UpdateMem {
            op: MirUpdateOp::Dec,
            mem,
            width: MirWidth::Byte,
        }] if mem == &update_mem
    ));
}

#[test]
fn byte_memory_update_sub_const_uses_add_sub_store_materialization() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let load_temp = MirDef::VTemp(MirTempId(185));
    let result_temp = MirDef::VTemp(MirTempId(186));
    let update_mem = MirMem::Local {
        id: LocalId(21),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: load_temp.clone(),
                src: MirAddr::Direct(update_mem.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: result_temp.clone(),
                left: MirValue::Def(load_temp),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Set),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(update_mem.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::PointerCell(mem),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Set),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if mem == &update_mem && dst == &update_mem
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
}

#[test]
fn word_memory_update_commuted_add_one_uses_inc() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result_temp = MirDef::VTemp(MirTempId(183));
    let update_mem = MirMem::Local {
        id: LocalId(19),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::ConstU16(1),
                right: pointer_value_from_mem(&update_mem),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(update_mem.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        matches!(
            ops.as_slice(),
            [MirOp::UpdateMem {
                op: MirUpdateOp::Inc,
                mem,
                width: MirWidth::Word,
            }] if mem == &update_mem
        ),
        "{ops:#?}"
    );
    assert_eq!(
        stats.aggregate_counts().get("word-store-consumer").copied(),
        Some(1)
    );
}

#[test]
fn loaded_word_memory_update_add_one_uses_inc_by_default() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let load_temp = MirDef::VTemp(MirTempId(284));
    let result_temp = MirDef::VTemp(MirTempId(285));
    let update_mem = MirMem::Local {
        id: LocalId(21),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: load_temp.clone(),
                src: MirAddr::Direct(update_mem.clone()),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::Def(load_temp),
                right: MirValue::ConstU8(1),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(update_mem.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        matches!(
            ops.as_slice(),
            [MirOp::UpdateMem {
                op: MirUpdateOp::Inc,
                mem,
                width: MirWidth::Word,
            }] if mem == &update_mem
        ),
        "{ops:#?}"
    );
    assert_eq!(
        stats.aggregate_counts().get("word-store-consumer").copied(),
        Some(1)
    );
}

#[test]
fn loaded_word_memory_update_sub_one_uses_dec_by_default() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let load_temp = MirDef::VTemp(MirTempId(286));
    let result_temp = MirDef::VTemp(MirTempId(287));
    let update_mem = MirMem::Local {
        id: LocalId(22),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: load_temp.clone(),
                src: MirAddr::Direct(update_mem.clone()),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: result_temp.clone(),
                left: MirValue::Def(load_temp),
                right: MirValue::ConstU8(1),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(update_mem.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        matches!(
            ops.as_slice(),
            [MirOp::UpdateMem {
                op: MirUpdateOp::Dec,
                mem,
                width: MirWidth::Word,
            }] if mem == &update_mem
        ),
        "{ops:#?}"
    );
    assert_eq!(
        stats.aggregate_counts().get("word-store-consumer").copied(),
        Some(1)
    );
}

fn word_arithmetic_indirect_store_ops(destination_pointer: LocalId) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(300)),
            src: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: LocalId(30),
                    offset: 0,
                },
                offset: 0,
            },
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(301)),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(0),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(302)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(300))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(301))),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: destination_pointer,
                    offset: 0,
                },
                offset: 0,
            },
            src: MirValue::Def(MirDef::VTemp(MirTempId(302))),
            width: MirWidth::Word,
        },
    ]
}

#[test]
fn word_arithmetic_indirect_store_reads_both_lanes_before_writing() {
    let ops = word_arithmetic_indirect_store_ops(LocalId(30));
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_indirect_store_consumer(&ops, 0, &mut replacement),
        ops.len()
    );
    assert!(matches!(
        replacement.as_slice(),
        [
            MirOp::MaterializeAddress {
                consumer: DEFAULT_POINTER_PAIR,
                ..
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset: 0,
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                carry_in: Some(MirCarryIn::Clear),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_INDEX_SCRATCH_LO
                ))),
                ..
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset: 1,
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                carry_in: Some(MirCarryIn::FromPrevious),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_INDEX_SCRATCH_HI
                ))),
                ..
            },
            MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                src: MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_INDEX_SCRATCH_LO
                ))),
                offset: 0,
            },
            MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                src: MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_INDEX_SCRATCH_HI
                ))),
                offset: 1,
            },
        ]
    ));
}

#[test]
fn word_arithmetic_indirect_store_requires_one_shared_pointer() {
    let ops = word_arithmetic_indirect_store_ops(LocalId(31));
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_indirect_store_consumer(&ops, 0, &mut replacement),
        0
    );
    assert!(replacement.is_empty());
}

fn dual_indirect_word_arithmetic_store_ops(
    op: MirBinaryOp,
    destination_pointer: LocalId,
    source_offset: u16,
) -> Vec<MirOp> {
    let target_pointer = MirMem::Local {
        id: LocalId(40),
        offset: 0,
    };
    let source_pointer = MirMem::Local {
        id: LocalId(41),
        offset: 0,
    };
    vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(320)),
            src: MirAddr::PointerCell {
                ptr: target_pointer.clone(),
                offset: 2,
            },
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(321)),
            src: MirAddr::PointerCell {
                ptr: source_pointer,
                offset: source_offset,
            },
            width: MirWidth::Word,
        },
        MirOp::Binary {
            op,
            dst: MirDef::VTemp(MirTempId(322)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(320))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(321))),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: destination_pointer,
                    offset: 0,
                },
                offset: 2,
            },
            src: MirValue::Def(MirDef::VTemp(MirTempId(322))),
            width: MirWidth::Word,
        },
    ]
}

#[test]
fn dual_indirect_word_arithmetic_store_selects_overlap_safe_compound() {
    let ops = dual_indirect_word_arithmetic_store_ops(MirBinaryOp::Add, LocalId(40), 2);
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_dual_indirect_store_consumer(&ops, 0, &mut replacement),
        ops.len()
    );
    assert!(matches!(
        replacement.as_slice(),
        [
            MirOp::MaterializeAddress {
                consumer: DEST_POINTER_PAIR,
                ..
            },
            MirOp::MaterializeAddress {
                consumer: DEFAULT_POINTER_PAIR,
                ..
            },
            MirOp::IndirectWordCompound {
                op: MirBinaryOp::Add,
                target: DEST_POINTER_PAIR,
                source: DEFAULT_POINTER_PAIR,
                offset: 2,
            },
        ]
    ));
}

#[test]
fn dual_indirect_word_arithmetic_store_accepts_commuted_add() {
    let mut ops = dual_indirect_word_arithmetic_store_ops(MirBinaryOp::Add, LocalId(40), 2);
    let MirOp::Binary { left, right, .. } = &mut ops[2] else {
        unreachable!()
    };
    std::mem::swap(left, right);
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_dual_indirect_store_consumer(&ops, 0, &mut replacement),
        ops.len()
    );
}

#[test]
fn dual_indirect_word_arithmetic_store_rejects_sub_offset_and_destination_mismatch() {
    for ops in [
        dual_indirect_word_arithmetic_store_ops(MirBinaryOp::Sub, LocalId(40), 2),
        dual_indirect_word_arithmetic_store_ops(MirBinaryOp::Add, LocalId(40), 3),
        dual_indirect_word_arithmetic_store_ops(MirBinaryOp::Add, LocalId(42), 2),
    ] {
        let mut replacement = Vec::new();
        assert_eq!(
            select_word_arithmetic_dual_indirect_store_consumer(&ops, 0, &mut replacement),
            0
        );
        assert!(replacement.is_empty());
    }
}

fn word_arithmetic_pointer_store_ops(pointer_use_home: LocalId) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(310)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(32),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(311)),
            src: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: LocalId(32),
                    offset: 0,
                },
                offset: 0,
            },
            width: MirWidth::Word,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(312)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(310))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(311))),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(33),
                offset: 0,
            }),
            src: MirValue::Def(MirDef::VTemp(MirTempId(312))),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(313)),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(0),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: pointer_use_home,
                    offset: 0,
                },
                offset: 0,
            },
            src: MirValue::Def(MirDef::VTemp(MirTempId(313))),
            width: MirWidth::Word,
        },
    ]
}

#[test]
fn word_arithmetic_pointer_store_keeps_home_and_prepares_consumer() {
    let ops = word_arithmetic_pointer_store_ops(LocalId(33));
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_pointer_store_consumer(&ops, 0, &mut replacement),
        ops.len()
    );
    assert!(replacement.windows(2).any(|window| matches!(
        window,
        [
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local {
                    id: LocalId(33),
                    offset: 0
                }),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                ..
            }
        ]
    )));
    let first_indirect_store = replacement
        .iter()
        .position(|op| matches!(op, MirOp::StoreIndirect { .. }))
        .expect("pointer payload store");
    assert_eq!(
        replacement[..first_indirect_store]
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                            POINTER_INDEX_SCRATCH_LO | POINTER_INDEX_SCRATCH_HI
                        ))),
                        ..
                    }
                )
            })
            .count(),
        4,
        "both arithmetic-result and payload words are staged before pointer writes"
    );
    assert!(matches!(
        &replacement[first_indirect_store..],
        [
            MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset: 0,
                ..
            },
            MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                offset: 1,
                ..
            }
        ]
    ));
}

#[test]
fn word_arithmetic_pointer_store_requires_the_written_home_as_pointer() {
    let ops = word_arithmetic_pointer_store_ops(LocalId(34));
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_pointer_store_consumer(&ops, 0, &mut replacement),
        0
    );
    assert!(replacement.is_empty());
}

#[test]
fn word_arithmetic_result_consumer_reuses_the_prepared_pointer() {
    let mut ops = word_arithmetic_pointer_store_ops(LocalId(33));
    ops.extend([
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(314)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(33),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::Direct(return_slot_mem(0)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(314))),
            width: MirWidth::Word,
        },
    ]);
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_result_consumer(&ops, 0, &mut replacement),
        ops.len()
    );
    assert!(matches!(
        &replacement[replacement.len() - 2..],
        [
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                src: MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_LO
                ))),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
                src: MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_HI
                ))),
                width: MirWidth::Byte,
            }
        ]
    ));
}

#[test]
fn word_arithmetic_result_consumer_requires_the_matching_home_reload() {
    let mut ops = word_arithmetic_pointer_store_ops(LocalId(33));
    ops.extend([
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(314)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(35),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::Direct(return_slot_mem(0)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(314))),
            width: MirWidth::Word,
        },
    ]);
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_arithmetic_result_consumer(&ops, 0, &mut replacement),
        0
    );
    assert!(replacement.is_empty());
}

#[test]
fn word_memory_update_commuted_add_const_uses_byte_to_word_update() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result_temp = MirDef::VTemp(MirTempId(184));
    let update_mem = MirMem::Local {
        id: LocalId(20),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::ConstU16(2),
                right: pointer_value_from_mem(&update_mem),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(update_mem.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        matches!(
            ops.as_slice(),
            [MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Memory,
                mem,
                value: MirValue::ConstU8(2),
            }] if mem == &update_mem
        ),
        "{ops:#?}"
    );
    assert_eq!(
        stats.aggregate_counts().get("word-store-consumer").copied(),
        Some(1)
    );
}

#[test]
fn word_carry_chain_store_uses_private_accumulator_without_temp_homes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let base = MirDef::VTemp(MirTempId(185));
    let addend = MirDef::VTemp(MirTempId(186));
    let sum = MirDef::VTemp(MirTempId(187));
    let result = MirDef::VTemp(MirTempId(188));
    let source = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let target = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let ops = vec![
        MirOp::Load {
            dst: base.clone(),
            src: MirAddr::Direct(source),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: addend.clone(),
            src: MirAddr::Deref {
                ptr: MirValue::Def(base.clone()),
                offset: 0,
            },
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: sum.clone(),
            left: MirValue::Def(base),
            right: MirValue::Def(addend),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: result.clone(),
            left: MirValue::Def(sum),
            right: MirValue::ConstU16(5),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(target.clone()),
            src: MirValue::Def(result),
            width: MirWidth::Word,
        },
    ];
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_carry_chain_store_consumer(
            &ops,
            0,
            &Mir6502Config::optimized(),
            &layout,
            &mut replacement,
        ),
        ops.len()
    );
    assert_eq!(
        replacement
            .iter()
            .filter(|op| matches!(op, MirOp::AddByteToWordMem { .. }))
            .count(),
        0
    );
    assert!(matches!(
        replacement.as_slice(),
        [
            MirOp::MaterializeAddress {
                consumer: INDEX_POINTER_PAIR,
                ..
            },
            MirOp::OffsetPointerByIndirectByte {
                op: MirBinaryOp::Add,
                dst: MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO)),
                source: INDEX_POINTER_PAIR,
                offset: 0,
            },
            ..
        ]
    ));
    assert!(matches!(
        &replacement[replacement.len() - 6..],
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                right: MirValue::ConstU8(5),
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(lo),
                ..
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                ..
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                right: MirValue::ConstU8(0),
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(hi),
                ..
            },
        ] if lo == &target && hi == &offset_mem(&target, 1)
    ));
}

fn widened_byte_shift_store_ops(
    source: MirMem,
    destination: MirMem,
    addend: Option<u16>,
) -> Vec<MirOp> {
    let loaded = MirTempId(240);
    let extended = MirTempId(241);
    let shifted = MirTempId(242);
    let result = MirTempId(243);
    let mut ops = vec![
        MirOp::Load {
            dst: MirDef::VTemp(loaded),
            src: MirAddr::Direct(source),
            width: MirWidth::Byte,
        },
        MirOp::Extend {
            dst: MirDef::VTemp(extended),
            src: MirValue::Def(MirDef::VTemp(loaded)),
            from_width: MirWidth::Byte,
            to_width: MirWidth::Word,
            signed: false,
        },
        MirOp::Binary {
            op: MirBinaryOp::Lsh,
            dst: MirDef::VTemp(shifted),
            left: MirValue::Def(MirDef::VTemp(extended)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
    ];
    let store_source = if let Some(addend) = addend {
        ops.push(MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(result),
            left: MirValue::Def(MirDef::VTemp(shifted)),
            right: MirValue::ConstU16(addend),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        });
        result
    } else {
        shifted
    };
    ops.push(MirOp::Store {
        dst: MirAddr::Direct(destination),
        src: MirValue::Def(MirDef::VTemp(store_source)),
        width: MirWidth::Word,
    });
    ops
}

#[test]
fn widened_byte_shift_store_writes_the_carry_chain_directly() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Absolute(0x00e0);
    let destination = MirMem::Absolute(0x00e2);
    let ops = widened_byte_shift_store_ops(source.clone(), destination.clone(), None);
    let mut replacement = Vec::new();

    assert_eq!(
        select_widened_byte_shift_store_consumer(&ops, 0, RoutineId(0), &layout, &mut replacement,),
        ops.len()
    );
    assert!(matches!(
        replacement.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::PointerCell(load_source),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Lsh,
                dst: MirDef::Reg(MirReg::A),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Produce,
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(lo),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(hi),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if load_source == &source
            && lo == &destination
            && hi == &offset_mem(&destination, 1)
    ));
    assert!(!replacement.iter().any(|op| matches!(
        op,
        MirOp::Load {
            width: MirWidth::Word,
            ..
        } | MirOp::Store {
            width: MirWidth::Word,
            ..
        }
    )));
}

#[test]
fn widened_byte_shift_add_store_propagates_both_constant_lanes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let destination = MirMem::Absolute(0x00e2);
    let ops =
        widened_byte_shift_store_ops(MirMem::Absolute(0x00e0), destination.clone(), Some(0x1234));
    let mut replacement = Vec::new();

    assert_eq!(
        select_widened_byte_shift_store_consumer(&ops, 0, RoutineId(0), &layout, &mut replacement,),
        ops.len()
    );
    assert_eq!(replacement.len(), 12);
    assert!(matches!(
        replacement.get(3),
        Some(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 0x12,
            width: MirWidth::Byte,
        })
    ));
    assert!(matches!(
        replacement.get(7),
        Some(MirOp::Binary {
            op: MirBinaryOp::Add,
            right: MirValue::ConstU8(0x34),
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Produce,
            ..
        })
    ));
    assert!(matches!(
        replacement.get(10),
        Some(MirOp::Binary {
            op: MirBinaryOp::Add,
            right: MirValue::ConstU8(0),
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
            ..
        })
    ));
}

#[test]
fn widened_byte_shift_store_rejects_overlap_and_hardware_destination() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    for ops in [
        widened_byte_shift_store_ops(MirMem::Absolute(0x00e2), MirMem::Absolute(0x00e2), None),
        widened_byte_shift_store_ops(MirMem::Absolute(0x00e3), MirMem::Absolute(0x00e2), None),
        widened_byte_shift_store_ops(MirMem::Absolute(0x00e0), MirMem::Absolute(0xd000), None),
    ] {
        let mut replacement = Vec::new();
        assert_eq!(
            select_widened_byte_shift_store_consumer(
                &ops,
                0,
                RoutineId(0),
                &layout,
                &mut replacement,
            ),
            0
        );
        assert!(replacement.is_empty());
    }
}

#[test]
fn analyzed_widened_byte_shift_store_keeps_a_result_live_in_a_successor() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let shifted = MirTempId(242);
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: widened_byte_shift_store_ops(
                MirMem::Absolute(0x00e0),
                MirMem::Absolute(0x00e2),
                None,
            ),
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "successor".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x00e4)),
                src: MirValue::Def(MirDef::VTemp(shifted)),
                width: MirWidth::Word,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    routine.temps = (240..=242)
        .map(|id| MirTemp { id: MirTempId(id) })
        .collect();
    let before = routine.blocks.clone();

    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point_by_key(
            &mut routine,
            |routine, context| {
                crate::mir6502::rewrite::pilots::discover_widened_byte_shift_store_consumers(
                    routine, context, &layout,
                )
            },
            crate::mir6502::rewrite::pilots::store_consumer_rank,
        )
        .expect("widened-byte shift analysis succeeds");

    assert_eq!(result.applied, 0);
    assert_eq!(routine.blocks, before);
}

#[test]
fn word_carry_chain_store_reuses_updated_pointer_for_followup_deref() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let base = MirDef::VTemp(MirTempId(189));
    let addend = MirDef::VTemp(MirTempId(190));
    let sum = MirDef::VTemp(MirTempId(191));
    let result = MirDef::VTemp(MirTempId(192));
    let loaded = MirDef::VTemp(MirTempId(193));
    let pointer = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let ops = vec![
        MirOp::Load {
            dst: base.clone(),
            src: MirAddr::Direct(pointer.clone()),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: addend.clone(),
            src: MirAddr::Deref {
                ptr: MirValue::Def(base.clone()),
                offset: 0,
            },
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: sum.clone(),
            left: MirValue::Def(base),
            right: MirValue::Def(addend),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: result.clone(),
            left: MirValue::Def(sum),
            right: MirValue::ConstU16(3),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(pointer),
            src: MirValue::Def(result.clone()),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: loaded.clone(),
            src: MirAddr::Deref {
                ptr: MirValue::Def(result),
                offset: 0,
            },
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(return_slot.clone()),
            src: MirValue::Def(loaded),
            width: MirWidth::Byte,
        },
    ];
    let mut replacement = Vec::new();

    assert_eq!(
        select_word_carry_chain_store_consumer(
            &ops,
            0,
            &Mir6502Config::optimized(),
            &layout,
            &mut replacement,
        ),
        ops.len()
    );
    assert!(matches!(
        &replacement[replacement.len() - 2..],
        [
            MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                offset: 0,
            },
            MirOp::Store {
                dst: MirAddr::Direct(target),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if target == &return_slot
    ));
    assert_eq!(
        replacement
            .iter()
            .filter(|op| matches!(op, MirOp::AddByteToWordMem { .. }))
            .count(),
        1
    );
    assert!(
        replacement
            .iter()
            .any(|op| matches!(op, MirOp::OffsetPointerByIndirectByte { .. }))
    );
}

#[test]
fn byte_store_expr_consumer_materializes_loaded_add_chain_without_temps() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let left_temp = MirDef::VTemp(MirTempId(187));
    let right_temp = MirDef::VTemp(MirTempId(188));
    let first_temp = MirDef::VTemp(MirTempId(189));
    let result_temp = MirDef::VTemp(MirTempId(190));
    let left_mem = MirMem::Local {
        id: LocalId(22),
        offset: 0,
    };
    let right_mem = MirMem::Local {
        id: LocalId(23),
        offset: 0,
    };
    let store_dst = MirMem::Local {
        id: LocalId(24),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: left_temp.clone(),
                src: MirAddr::Direct(left_mem.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: right_temp.clone(),
                src: MirAddr::Direct(right_mem.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: first_temp.clone(),
                left: MirValue::Def(left_temp),
                right: MirValue::Def(right_temp),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::Def(first_temp),
                right: MirValue::ConstU8(5),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::PointerCell(left),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(right),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(5),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if left == &left_mem && right == &right_mem && dst == &store_dst
    ));
    assert_eq!(
        stats.aggregate_counts().get("store-expr-consumer").copied(),
        Some(1)
    );
}

#[test]
fn word_store_expr_consumer_materializes_loadimm_loaded_add_without_temps() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let imm_temp = MirDef::VTemp(MirTempId(191));
    let load_temp = MirDef::VTemp(MirTempId(192));
    let result_temp = MirDef::VTemp(MirTempId(193));
    let source = MirMem::Local {
        id: LocalId(25),
        offset: 0,
    };
    let store_dst = MirMem::Local {
        id: LocalId(26),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::LoadImm {
                dst: imm_temp.clone(),
                value: 2,
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: load_temp.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::Def(load_temp),
                right: MirValue::Def(imm_temp),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::PointerCell(lo_source),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(2),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
            },
            MirOp::Store {
                dst: MirAddr::Direct(lo_dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::PointerCell(hi_source),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(hi_dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if lo_source == &source
            && hi_source == &offset_mem(&source, 1)
            && lo_dst == &store_dst
            && hi_dst == &offset_mem(&store_dst, 1)
    ));
    assert_eq!(
        stats.aggregate_counts().get("store-expr-consumer").copied(),
        Some(1)
    );
}

#[test]
fn byte_shift_direct_store_consumer_forwards_immediate_shift() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src_temp = MirDef::VTemp(MirTempId(18));
    let result_temp = MirDef::VTemp(MirTempId(19));
    let store_dst = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: result_temp.clone(),
                left: MirValue::Def(src_temp.clone()),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(def),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }
        ] if def == &src_temp && dst == &store_dst
    ));
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
}

#[test]
fn byte_binary_direct_store_consumer_keeps_live_result_temp() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result_temp = MirDef::VTemp(MirTempId(19));
    let store_dst = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Or,
                dst: result_temp.clone(),
                left: MirValue::ConstU8(0x10),
                right: MirValue::ConstU8(0x01),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst),
                src: MirValue::Def(result_temp.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.first(),
        Some(MirOp::Binary {
            dst: MirDef::VTemp(MirTempId(19)),
            ..
        })
    ));
    assert!(!stats.aggregate_counts().contains_key("byte-store-consumer"));
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(
        report.contains(
            "binary-store-forward: status=blocked reason=result-live-after block=b0 op=#0"
        )
    );
    assert!(report.contains("window=[#0=Binary"));
    assert!(report.contains("#1=Store"));
    assert!(report.contains("#2=Move"));
}

#[test]
fn word_binary_byte_store_consumer_forwards_low_lane() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src_temp = MirTempId(20);
    let result_temp = MirDef::VTemp(MirTempId(21));
    let store_dst = MirMem::Local {
        id: LocalId(2),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::Def(MirDef::VTemp(src_temp)),
                right: MirValue::ConstU16(0x1234),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(MirDef::VTempByte { id, byte: 0 }),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0x34),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }
        ] if *id == src_temp && dst == &store_dst
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
}

#[test]
fn word_binary_byte_store_consumer_keeps_full_word_when_flags_live() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result_temp = MirDef::VTemp(MirTempId(22));
    let store_dst = MirMem::Local {
        id: LocalId(3),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: result_temp.clone(),
                left: MirValue::ConstU16(0x1200),
                right: MirValue::ConstU16(1),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst),
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZSet),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        },
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.first(),
        Some(MirOp::Binary {
            width: MirWidth::Byte,
            dst: MirDef::VTempByte {
                id: MirTempId(22),
                byte: 0
            },
            ..
        })
    ));
    assert!(!stats.aggregate_counts().contains_key("byte-store-consumer"));
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains(
        "binary-store-forward: status=blocked reason=word-low-byte-flags-live block=b0 op=#0"
    ));
}

#[test]
fn word_rsh8_byte_store_consumer_forwards_high_lane_to_indexed_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src_temp = MirTempId(23);
    let result_temp = MirDef::VTemp(MirTempId(24));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: result_temp.clone(),
                left: MirValue::Def(MirDef::VTemp(src_temp)),
                right: MirValue::ConstU8(8),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::ConstU8(3),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(!ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Rsh,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(MirDef::VTempByte { id, byte: 1 }),
            width: MirWidth::Byte,
        } if *id == src_temp
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { .. },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    )));
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
}

#[test]
fn word_binary_direct_store_consumer_forwards_both_lanes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result_temp = MirDef::VTemp(MirTempId(24));
    let right_mem = MirMem::Local {
        id: LocalId(4),
        offset: 0,
    };
    let store_dst = MirMem::Local {
        id: LocalId(3),
        offset: 0,
    };
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::ConstU16(0x1201),
                right: MirValue::PointerCell(right_mem.clone()),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst.clone()),
                src: MirValue::Def(result_temp),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x01),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(lo_src),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
            },
            MirOp::Store {
                dst: MirAddr::Direct(lo_dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x12),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(hi_src),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(hi_dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }
        ] if lo_src == &right_mem
            && hi_src == &offset_mem(&right_mem, 1)
            && lo_dst == &store_dst
            && hi_dst == &offset_mem(&store_dst, 1)
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
}

#[test]
fn word_binary_direct_store_block_reports_temp_producers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let left_temp = MirDef::VTemp(MirTempId(25));
    let right_temp = MirDef::VTemp(MirTempId(26));
    let result_temp = MirDef::VTemp(MirTempId(27));
    let left_src = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let store_dst = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let _ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: left_temp.clone(),
                src: MirAddr::Direct(left_src),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: right_temp.clone(),
                left: MirValue::ConstU8(4),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::Def(left_temp),
                right: MirValue::Def(right_temp),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(store_dst),
                src: MirValue::Def(result_temp),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    let counts = stats.aggregate_counts();
    assert_eq!(
        counts
            .get("binary-store-forward-word-temp-producer-load-direct")
            .copied(),
        Some(1)
    );
    assert_eq!(
        counts
            .get("binary-store-forward-word-temp-producer-binary")
            .copied(),
        Some(1)
    );
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains(
        "binary-store-forward: status=blocked reason=word-operand-temp temp-producers=[left:v25=load-direct-word@#0, right:v26=binary-byte@#1] block=b0 op=#2"
    ));
}

fn staged_word_store_ops(source_lo: &MirMem, source_hi: &MirMem, target_lo: &MirMem) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(5),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Produce,
        },
        MirOp::Store {
            dst: MirAddr::Direct(source_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(source_hi.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(target_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(offset_mem(target_lo, 1)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ]
}

#[test]
fn staged_word_store_forward_stores_updated_word_directly_to_target() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source_lo = MirMem::ZeroPage(MirZpSlot(2));
    let source_hi = MirMem::ZeroPage(MirZpSlot(4));
    let target_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let target_hi = offset_mem(&target_lo, 1);
    let mut stats = MirPeepholeStats::default();

    let ops = peepholes::fold_structural_peepholes(
        staged_word_store_ops(&source_lo, &source_hi, &target_lo),
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        true,
        &mut stats,
    );

    assert_eq!(ops.len(), 6);
    assert!(matches!(
        &ops[2],
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            ..
        } if *mem == target_lo
    ));
    assert!(matches!(
        &ops[5],
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            ..
        } if *mem == target_hi
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("staged-word-store-forward")
            .copied(),
        Some(1)
    );
}

#[test]
fn staged_word_store_forward_keeps_staging_home_read_later() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source_lo = MirMem::ZeroPage(MirZpSlot(2));
    let source_hi = MirMem::ZeroPage(MirZpSlot(4));
    let target_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let readback = MirMem::FixedZeroPage(MirFixedZpSlot(0xA2));
    let mut stats = MirPeepholeStats::default();
    let mut input = staged_word_store_ops(&source_lo, &source_hi, &target_lo);
    input.extend([
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(readback),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ]);

    let ops = peepholes::fold_structural_peepholes(
        input,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        true,
        &mut stats,
    );

    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            ..
        } if mem == &source_lo
    )));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("staged-word-store-forward")
            .copied(),
        None
    );
}

#[test]
fn staged_word_store_forward_keeps_staging_homes_before_successor() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source_lo = MirMem::ZeroPage(MirZpSlot(2));
    let source_hi = MirMem::ZeroPage(MirZpSlot(4));
    let target_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let mut stats = MirPeepholeStats::default();

    let ops = peepholes::fold_structural_peepholes(
        staged_word_store_ops(&source_lo, &source_hi, &target_lo),
        RoutineId(0),
        &layout,
        &MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        true,
        &mut stats,
    );

    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            ..
        } if mem == &source_lo
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            ..
        } if mem == &source_hi
    )));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("staged-word-store-forward")
            .copied(),
        None
    );
}

fn committed_word_store_ops(
    target_lo: &MirMem,
    staged_lo: &MirMem,
    staged_hi: &MirMem,
    destination_lo: &MirMem,
) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Produce,
        },
        MirOp::Store {
            dst: MirAddr::Direct(staged_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(offset_mem(target_lo, 1)),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(staged_hi.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(staged_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(target_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(staged_hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(offset_mem(target_lo, 1)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(staged_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(destination_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(staged_hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(offset_mem(destination_lo, 1)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ]
}

#[test]
fn analyzed_committed_word_forward_reuses_the_committed_home() {
    let target_lo = MirMem::Local {
        id: LocalId(4),
        offset: 0,
    };
    let staged_lo = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let destination_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xAC));
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: committed_word_store_ops(&target_lo, &staged_lo, &staged_hi, &destination_lo),
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_staged_word_forwards(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("committed-word-store-forward"),
        Some(&1)
    );
    assert_eq!(routine.blocks[0].ops.len(), 5);
    assert!(matches!(
        &routine.blocks[0].ops[0],
        MirOp::UpdateMem {
            op: MirUpdateOp::Inc,
            mem,
            width: MirWidth::Word,
        } if mem == &target_lo
    ));
    assert!(!routine.blocks[0].ops.iter().any(|op| {
        op_reads_mem(op, &staged_lo)
            || op_reads_mem(op, &staged_hi)
            || op_may_write_mem(op, &staged_lo)
            || op_may_write_mem(op, &staged_hi)
    }));
    assert!(matches!(
        &routine.blocks[0].ops[1],
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if mem == &target_lo
    ));
    assert!(matches!(
        &routine.blocks[0].ops[3],
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if mem == &offset_mem(&target_lo, 1)
    ));
}

#[test]
fn analyzed_committed_word_forward_keeps_a_staging_home_read_later() {
    let target_lo = MirMem::Local {
        id: LocalId(4),
        offset: 0,
    };
    let staged_lo = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let destination_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xAC));
    let mut ops = committed_word_store_ops(&target_lo, &staged_lo, &staged_hi, &destination_lo);
    ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(staged_lo.clone()),
        width: MirWidth::Byte,
    });
    let original = ops.clone();
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops,
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_staged_word_forwards(routine, context, &layout, true)
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("committed-word-store-forward")
    );
    assert_eq!(routine.blocks[0].ops, original);
}

fn staged_word_inc_ops(target_lo: &MirMem, staged_lo: &MirMem, staged_hi: &MirMem) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(target_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(staged_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(offset_mem(target_lo, 1)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(staged_hi.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(staged_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Produce,
        },
        MirOp::Store {
            dst: MirAddr::Direct(target_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(staged_hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(offset_mem(target_lo, 1)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ]
}

#[test]
fn analyzed_staged_word_inc_updates_the_committed_home_directly() {
    let target_lo = MirMem::Local {
        id: LocalId(4),
        offset: 0,
    };
    let staged_lo = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let mut ops = staged_word_inc_ops(&target_lo, &staged_lo, &staged_hi);
    ops.push(MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::A),
        value: 0,
        width: MirWidth::Byte,
    });
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops,
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_staged_word_forwards(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("staged-word-inc-dec-update"),
        Some(&1)
    );
    assert!(matches!(
        routine.blocks[0].ops.as_slice(),
        [
            MirOp::UpdateMem {
                op: MirUpdateOp::Inc,
                mem,
                width: MirWidth::Word,
            },
            MirOp::LoadImm { value: 0, .. },
        ] if mem == &target_lo
    ));
}

#[test]
fn analyzed_staged_word_inc_keeps_a_live_staging_definition() {
    let target_lo = MirMem::Local {
        id: LocalId(4),
        offset: 0,
    };
    let staged_lo = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let mut ops = staged_word_inc_ops(&target_lo, &staged_lo, &staged_hi);
    ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(staged_lo.clone()),
        width: MirWidth::Byte,
    });
    let original = ops.clone();
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops,
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_staged_word_forwards(routine, context, &layout, true)
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("staged-word-inc-dec-update")
    );
    assert_eq!(routine.blocks[0].ops, original);
}

#[test]
fn direct_byte_word_update_does_not_fold_source_aliasing_target_word() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let target_lo = MirMem::Local {
        id: LocalId(31),
        offset: 0,
    };
    let target_hi = offset_mem(&target_lo, 1);
    let mut stats = MirPeepholeStats::default();

    let ops = peepholes::fold_structural_peepholes(
        vec![
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(target_lo.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(target_hi.clone()),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
            },
            MirOp::Store {
                dst: MirAddr::Direct(target_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(target_hi.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(target_hi.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        true,
        &mut stats,
    );

    assert!(
        !ops.iter()
            .any(|op| matches!(op, MirOp::AddByteToWordMem { mem, .. } if mem == &target_lo)),
        "{ops:#?}"
    );
    assert_eq!(ops.len(), 6, "{ops:#?}");
}

#[test]
fn key_style_updated_pointer_deref_keeps_pointer_in_scratch_pair() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let param_lo = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let param_hi = offset_mem(&param_lo, 1);
    let value_slot = MirMem::ZeroPage(MirZpSlot(2));
    let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let mut stats = MirPeepholeStats::default();

    let ops = peepholes::fold_structural_peepholes(
        vec![
            MirOp::Store {
                dst: MirAddr::Direct(param_hi.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(param_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param_hi.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::LoadIndirect {
                consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                dst: MirDef::Reg(MirReg::A),
                offset: 0,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(value_slot.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Memory,
                mem: param_lo.clone(),
                value: MirValue::PointerCell(value_slot.clone()),
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param_lo.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param_hi.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::LoadIndirect {
                consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                dst: MirDef::Reg(MirReg::A),
                offset: 0,
            },
            MirOp::Store {
                dst: MirAddr::Direct(return_slot),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        true,
        &mut stats,
    );

    assert_eq!(
        stats
            .aggregate_counts()
            .get("updated-pointer-deref-forward")
            .copied(),
        Some(1)
    );
    assert!(
        !ops.iter()
            .any(|op| matches!(op, MirOp::AddByteToWordMem { mem, .. } if mem == &param_lo))
    );
    assert!(matches!(
        ops.get(3),
        Some(MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        })
    ));
}

#[test]
fn next_style_binary_word_store_producer_initializes_return_word_directly() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let param_lo = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let param_hi = offset_mem(&param_lo, 1);
    let staged_lo = MirMem::ZeroPage(MirZpSlot(2));
    let staged_hi = MirMem::ZeroPage(MirZpSlot(4));
    let value_slot = MirMem::ZeroPage(MirZpSlot(3));
    let return_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let return_hi = offset_mem(&return_lo, 1);
    let mut stats = MirPeepholeStats::default();

    let ops = peepholes::fold_structural_peepholes(
        vec![
            MirOp::Store {
                dst: MirAddr::Direct(param_hi.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(param_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(staged_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param_hi.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(staged_hi.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param_lo.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param_hi),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::LoadIndirect {
                consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                dst: MirDef::Reg(MirReg::A),
                offset: 0,
            },
            MirOp::Store {
                dst: MirAddr::Direct(value_slot.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(staged_lo.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(value_slot.clone()),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
            },
            MirOp::Store {
                dst: MirAddr::Direct(staged_lo),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(staged_hi.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(staged_hi.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(2))),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(5),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
            },
            MirOp::Store {
                dst: MirAddr::Direct(return_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(staged_hi),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(return_hi.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        true,
        &mut stats,
    );

    assert_eq!(
        stats
            .aggregate_counts()
            .get("binary-word-store-producer-forward")
            .copied(),
        Some(1)
    );
    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Store { .. },
            MirOp::Store { .. },
            MirOp::Store {
                dst: MirAddr::Direct(lo),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                ..
            },
            MirOp::Store { .. },
            MirOp::Store {
                dst: MirAddr::Direct(hi),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                ..
            },
            MirOp::Store { .. },
            MirOp::LoadIndirect { .. },
            MirOp::Store { .. },
            MirOp::AddByteToWordMem { mem: add_mem, .. },
            MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Memory,
                mem: const_mem,
                value: MirValue::ConstU8(5),
            },
        ] if lo == &return_lo && hi == &return_hi && add_mem == &return_lo && const_mem == &return_lo
    ));
}

#[test]
fn byte_binary_deref_store_consumer_forwards_after_address_materialization() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result_temp = MirDef::VTemp(MirTempId(21));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: result_temp.clone(),
                left: MirValue::ConstU8(0x0f),
                right: MirValue::ConstU8(0xf0),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Deref {
                    ptr: MirValue::ConstU16(0x4200),
                    offset: 2,
                },
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x0f),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0xf0),
                width: MirWidth::Byte,
                ..
            },
            MirOp::StoreIndirect {
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                offset: 2,
                ..
            }
        ]
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
}

#[test]
fn byte_binary_computed_index_store_consumer_forwards_after_address_materialization() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result_temp = MirDef::VTemp(MirTempId(23));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: result_temp.clone(),
                left: MirValue::ConstU8(0x10),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::ConstU8(3),
                    elem_size: 1,
                    offset: 4,
                },
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::MaterializeIndexedAddress { .. },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x10),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(3),
                width: MirWidth::Byte,
                ..
            },
            MirOp::StoreIndirect {
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                offset: 4,
                ..
            }
        ]
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
}

#[test]
fn byte_binary_computed_byte_index_store_consumer_preserves_dynamic_y_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let base_temp = MirValue::Def(MirDef::VTemp(MirTempId(24)));
    let index_temp = MirValue::Def(MirDef::VTempByte {
        id: MirTempId(25),
        byte: 0,
    });
    let result_temp = MirDef::VTemp(MirTempId(26));
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: result_temp.clone(),
                left: MirValue::ConstU8(0x10),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Set),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: base_temp,
                    index: index_temp,
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result_temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::Y),
                ..
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x10),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                ..
            },
            MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY { .. },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }
        ]
    ));
    assert_eq!(
        stats.aggregate_counts().get("byte-store-consumer").copied(),
        Some(1)
    );
    let report = stats::format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);
    assert!(report.contains("binary-store-forward: status=applied block=b0 op=#0"));
}

#[test]
fn constant_word_index_read_folds_into_indirect_offsets() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();

    materialize_computed_index_read(
        MirDef::VTemp(MirTempId(0)),
        MirValue::ConstU16(0x4000),
        MirValue::ConstU8(3),
        2,
        1,
        MirWidth::Word,
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::LoadIndirect {
                dst: MirDef::VTempByte {
                    id: MirTempId(0),
                    byte: 0
                },
                offset: 7,
                ..
            },
            MirOp::LoadIndirect {
                dst: MirDef::VTempByte {
                    id: MirTempId(0),
                    byte: 1
                },
                offset: 8,
                ..
            }
        ]
    ));
    assert!(
        !out.iter()
            .any(|op| matches!(op, MirOp::AdvanceAddress { .. }))
    );
}

#[test]
fn constant_word_index_write_folds_into_indirect_offsets() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();

    materialize_computed_index_write(
        MirValue::ConstU16(0x4000),
        MirValue::ConstU8(4),
        2,
        0,
        MirValue::ConstU16(0x1234),
        MirWidth::Word,
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::StoreIndirect {
                src: MirValue::ConstU8(0x34),
                offset: 8,
                ..
            },
            MirOp::StoreIndirect {
                src: MirValue::ConstU8(0x12),
                offset: 9,
                ..
            }
        ]
    ));
    assert!(
        !out.iter()
            .any(|op| matches!(op, MirOp::AdvanceAddress { .. }))
    );
}

#[test]
fn byte_sized_word_index_read_selects_scaled_y_consumer() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();

    materialize_computed_index_read(
        MirDef::VTemp(MirTempId(0)),
        MirValue::PointerCell(MirMem::Global {
            id: SymbolId(0),
            offset: 0,
        }),
        MirValue::Def(MirDef::Reg(MirReg::A)),
        2,
        0,
        MirWidth::Word,
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeIndexedAddress {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                index: MirValue::Def(MirDef::Reg(MirReg::A)),
                scale: 2,
                ..
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                dst: MirDef::VTempByte {
                    id: MirTempId(0),
                    byte: 0,
                },
                offset: 0,
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                dst: MirDef::VTempByte {
                    id: MirTempId(0),
                    byte: 1,
                },
                offset: 1,
            }
        ]
    ));
}

#[test]
fn scaled_y_word_read_rewrite_rejects_interleaved_indirect_y_store() {
    let source = DEFAULT_POINTER_PAIR;
    let destination = DEST_POINTER_PAIR;
    let routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "scaled-y-interleaved-store".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            fixed_zero_page: vec![
                MirFixedZpSlot(POINTER_SCRATCH_LO),
                MirFixedZpSlot(POINTER_SCRATCH_HI),
                MirFixedZpSlot(DEST_POINTER_SCRATCH_LO),
                MirFixedZpSlot(DEST_POINTER_SCRATCH_LO + 1),
            ],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "bb0".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::MaterializeIndexedAddress {
                    consumer: source,
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::Def(MirDef::Reg(MirReg::A)),
                    scale: 2,
                },
                MirOp::LoadIndirect {
                    consumer: source,
                    dst: MirDef::Reg(MirReg::A),
                    offset: 0,
                },
                MirOp::StoreIndirect {
                    consumer: destination,
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    offset: 0,
                },
                MirOp::LoadIndirect {
                    consumer: source,
                    dst: MirDef::Reg(MirReg::A),
                    offset: 1,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);

    assert!(
        indexes::discover_scaled_y_word_reads(&routine, &context, &layout).is_empty(),
        "a normal indirect store resets Y between the scaled low/high loads"
    );
}

#[test]
fn scaled_y_word_store_rewrite_selects_staged_sources() {
    let routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "scaled-y-staged-store".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            fixed_zero_page: vec![
                MirFixedZpSlot(POINTER_SCRATCH_LO),
                MirFixedZpSlot(POINTER_SCRATCH_HI),
            ],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "bb0".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::MaterializeIndexedAddress {
                    consumer: DEFAULT_POINTER_PAIR,
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::Def(MirDef::Reg(MirReg::X)),
                    scale: 2,
                },
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(MirMem::Absolute(0x5000)),
                    width: MirWidth::Byte,
                },
                MirOp::StoreIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    offset: 0,
                },
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(MirMem::Absolute(0x5001)),
                    width: MirWidth::Byte,
                },
                MirOp::StoreIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    offset: 1,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);

    let plans = indexes::discover_scaled_y_word_stores(&routine, &context, &layout);
    assert_eq!(plans.len(), 1);
    assert!(matches!(
        plans[0].replacement.as_slice(),
        [
            MirOp::MaterializeIndexedAddress {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                ..
            },
            MirOp::Load { .. },
            MirOp::StoreIndirect {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                offset: 0,
                ..
            },
            MirOp::Load { .. },
            MirOp::StoreIndirect {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                offset: 1,
                ..
            }
        ]
    ));
}

#[test]
fn indexed_word_copy_fusion_requires_scratch_free_address_scales() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    for source_stride in [1, 2, 3, 4, 6, 7, 128, 255] {
        for destination_stride in [1, 2, 3, 4, 6, 7, 128, 255] {
            let value = MirDef::VTemp(MirTempId(0));
            let address = |base, elem_size| MirAddr::ComputedIndex {
                base: MirValue::ConstU16(base),
                index: MirValue::ConstU16(128),
                elem_size,
                offset: 0,
            };
            let ops = vec![
                MirOp::Load {
                    dst: value.clone(),
                    src: address(0x5001, source_stride),
                    width: MirWidth::Word,
                },
                MirOp::Store {
                    dst: address(0x6003, destination_stride),
                    src: MirValue::Def(value),
                    width: MirWidth::Word,
                },
            ];
            let mut out = Vec::new();
            let fused = try_fuse_indexed_word_copy(&ops, 0, &layout, &mut out);
            let eligible = source_stride <= 2 && destination_stride <= 2;
            assert_eq!(
                fused, if eligible { 2 } else { 0 },
                "source stride={source_stride}, destination stride={destination_stride}"
            );
            if !eligible {
                assert!(out.is_empty(),
                    "rejected selection must not emit a partial sequence");
            }
        }
    }
}

#[test]
fn same_index_word_copy_shares_scaled_y_across_pointer_pairs() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let index = MirValue::PointerCell(MirMem::Global {
        id: SymbolId(2),
        offset: 0,
    });
    let value = MirDef::VTemp(MirTempId(0));
    let ops = vec![
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::ComputedIndex {
                base: MirValue::GlobalAddr(SymbolId(0)),
                index: index.clone(),
                elem_size: 2,
                offset: 0,
            },
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::ComputedIndex {
                base: MirValue::GlobalAddr(SymbolId(1)),
                index,
                elem_size: 2,
                offset: 0,
            },
            src: MirValue::Def(value),
            width: MirWidth::Word,
        },
    ];
    let mut out = Vec::new();

    assert_eq!(try_fuse_indexed_word_copy(&ops, 0, &layout, &mut out), 2);
    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeIndexedAddress {
                consumer: INDEX_SCALED_Y_POINTER_PAIR,
                ..
            },
            MirOp::MaterializeIndexedAddress {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                ..
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                offset: 0,
                ..
            },
            MirOp::StoreIndirect {
                consumer: INDEX_SCALED_Y_POINTER_PAIR,
                offset: 0,
                ..
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                offset: 1,
                ..
            },
            MirOp::StoreIndirect {
                consumer: INDEX_SCALED_Y_POINTER_PAIR,
                offset: 1,
                ..
            },
        ]
    ));
}

#[test]
fn indexed_to_indirect_word_copy_uses_overlap_safe_dual_pointer_op() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let value = MirDef::VTemp(MirTempId(0));
    let destination = MirValue::Word {
        lo: Box::new(MirValue::PointerCell(MirMem::Global {
            id: SymbolId(3),
            offset: 0,
        })),
        hi: Box::new(MirValue::PointerCell(MirMem::Global {
            id: SymbolId(3),
            offset: 1,
        })),
    };
    let ops = vec![
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::ComputedIndex {
                base: MirValue::GlobalAddr(SymbolId(0)),
                index: MirValue::PointerCell(MirMem::Global {
                    id: SymbolId(2),
                    offset: 0,
                }),
                elem_size: 2,
                offset: 0,
            },
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::Deref {
                ptr: destination,
                offset: 0,
            },
            src: MirValue::Def(value),
            width: MirWidth::Word,
        },
    ];
    let mut out = Vec::new();

    assert_eq!(
        try_fuse_indexed_to_indirect_word_copy(&ops, 0, &layout, &mut out),
        2
    );
    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeAddress {
                consumer: DEST_POINTER_PAIR,
                ..
            },
            MirOp::MaterializeIndexedAddress {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                ..
            },
            MirOp::CopyIndirectWord {
                source: DEFAULT_SCALED_Y_POINTER_PAIR,
                destination: DEST_POINTER_PAIR,
                source_offset: 0,
                destination_offset: 0,
            }
        ]
    ));
}

#[test]
fn local_indirect_word_copy_uses_overlap_safe_dual_pointer_op() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let value = MirDef::VTemp(MirTempId(0));
    let source = pointer_value_from_mem(&MirMem::Local {
        id: LocalId(0),
        offset: 0,
    });
    let destination = pointer_value_from_mem(&MirMem::Local {
        id: LocalId(1),
        offset: 0,
    });
    let ops = vec![
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                },
                offset: 2,
            },
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                },
                offset: 4,
            },
            src: MirValue::Def(value),
            width: MirWidth::Word,
        },
    ];
    let mut out = Vec::new();

    assert_eq!(
        try_fuse_private_indirect_word_copy(&ops, 0, &layout, &mut out),
        2
    );
    assert_eq!(
        out,
        vec![
            MirOp::MaterializeAddress {
                consumer: DEST_POINTER_PAIR,
                value: destination,
            },
            MirOp::MaterializeAddress {
                consumer: DEFAULT_POINTER_PAIR,
                value: source,
            },
            MirOp::CopyIndirectWord {
                source: DEFAULT_POINTER_PAIR,
                destination: DEST_POINTER_PAIR,
                source_offset: 2,
                destination_offset: 4,
            },
        ]
    );
}

#[test]
fn parameter_indirect_word_copy_uses_overlap_safe_dual_pointer_op() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let value = MirDef::VTemp(MirTempId(0));
    let source = pointer_value_from_mem(&MirMem::Local {
        id: LocalId(0),
        offset: 0,
    });
    let destination = pointer_value_from_mem(&MirMem::Param {
        id: ParamId(0),
        offset: 0,
    });
    let ops = vec![
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::PointerCell {
                ptr: MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                },
                offset: 2,
            },
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::PointerCell {
                ptr: MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                },
                offset: 4,
            },
            src: MirValue::Def(value),
            width: MirWidth::Word,
        },
    ];
    let mut out = Vec::new();

    assert_eq!(
        try_fuse_private_indirect_word_copy(&ops, 0, &layout, &mut out),
        2
    );
    assert_eq!(
        out,
        vec![
            MirOp::MaterializeAddress {
                consumer: DEST_POINTER_PAIR,
                value: destination,
            },
            MirOp::MaterializeAddress {
                consumer: DEFAULT_POINTER_PAIR,
                value: source,
            },
            MirOp::CopyIndirectWord {
                source: DEFAULT_POINTER_PAIR,
                destination: DEST_POINTER_PAIR,
                source_offset: 2,
                destination_offset: 4,
            },
        ]
    );
}

#[test]
fn indirect_to_indexed_word_copy_rematerializes_both_pointer_sides() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let destination_base = MirDef::VTemp(MirTempId(0));
    let destination_index = MirDef::VTemp(MirTempId(1));
    let source_pointer = MirDef::VTemp(MirTempId(2));
    let value = MirDef::VTemp(MirTempId(3));
    let ops = vec![
        MirOp::Load {
            dst: destination_base.clone(),
            src: MirAddr::Direct(MirMem::Global {
                id: SymbolId(0),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: destination_index.clone(),
            src: MirAddr::Direct(MirMem::Global {
                id: SymbolId(1),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: source_pointer.clone(),
            src: MirAddr::Direct(MirMem::Global {
                id: SymbolId(2),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::Deref {
                ptr: MirValue::Def(source_pointer),
                offset: 0,
            },
            width: MirWidth::Word,
        },
        MirOp::Store {
            dst: MirAddr::ComputedIndex {
                base: MirValue::Def(destination_base),
                index: MirValue::Def(destination_index),
                elem_size: 2,
                offset: 0,
            },
            src: MirValue::Def(value),
            width: MirWidth::Word,
        },
    ];
    let candidates = analyzed_indirect_to_indexed_word_copy_candidates(
        &MirBlock {
            id: MirBlockId(0),
            label: "copy".to_string(),
            params: Vec::new(),
            ops,
            terminator: MirTerminator::Return,
        },
        &layout,
    );

    assert_eq!(candidates.len(), 1);
    let (_, candidate) = &candidates[0];
    assert_eq!(candidate.start, 0);
    assert_eq!(candidate.consumed, 5);
    assert!(matches!(
        candidate.replacement.as_slice(),
        [
            MirOp::MaterializeIndexedAddress {
                consumer: DEST_POINTER_PAIR,
                ..
            },
            MirOp::MaterializeAddress {
                consumer: DEFAULT_POINTER_PAIR,
                ..
            },
            MirOp::CopyIndirectWord {
                source: DEFAULT_POINTER_PAIR,
                destination: DEST_POINTER_PAIR,
                source_offset: 0,
                destination_offset: 0,
            }
        ]
    ));
}

#[test]
fn static_byte_read_with_word_index_uses_paged_y_address() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();

    materialize_computed_index_read(
        MirDef::Reg(MirReg::A),
        MirValue::ConstU16(0x4000),
        MirValue::Def(MirDef::VTemp(MirTempId(0))),
        1,
        0,
        MirWidth::Byte,
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeIndexedAddress {
                consumer: DEFAULT_PAGED_Y_POINTER_PAIR,
                index: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                scale: 1,
                ..
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_PAGED_Y_POINTER_PAIR,
                dst: MirDef::Reg(MirReg::A),
                offset: 0,
            }
        ]
    ));
    assert!(!out.iter().any(|op| matches!(
        op,
        MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY { .. },
            ..
        }
    )));
}

#[test]
fn static_byte_write_with_word_index_uses_paged_y_address() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();

    materialize_computed_index_write(
        MirValue::ConstU16(0x4000),
        MirValue::Def(MirDef::VTemp(MirTempId(0))),
        1,
        0,
        MirValue::ConstU8(0x55),
        MirWidth::Byte,
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeIndexedAddress {
                consumer: DEFAULT_PAGED_Y_POINTER_PAIR,
                index: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                scale: 1,
                ..
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
            },
            MirOp::StoreIndirect {
                consumer: DEFAULT_PAGED_Y_POINTER_PAIR,
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                offset: 0,
            }
        ]
    ));
    assert!(!out.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { .. },
            ..
        }
    )));
}

#[test]
fn typed_byte_temp_index_is_narrowed_to_its_low_lane() {
    let mut widths = BTreeMap::new();
    widths.insert(MirTempId(7), MirWidth::Byte);
    let parts = indexes::IndexedAddrParts {
        base: MirValue::GlobalAddr(SymbolId(0)),
        index: MirValue::Def(MirDef::VTemp(MirTempId(7))),
        elem_size: 1,
        offset: 0,
    };

    let (parts, narrowed) = indexes::narrow_known_byte_index(parts, &widths);

    assert!(narrowed);
    assert_eq!(
        parts.index,
        MirValue::Def(MirDef::VTempByte {
            id: MirTempId(7),
            byte: 0,
        })
    );
}

#[test]
fn typed_word_temp_index_is_not_narrowed() {
    let mut widths = BTreeMap::new();
    widths.insert(MirTempId(7), MirWidth::Word);
    let original = MirValue::Def(MirDef::VTemp(MirTempId(7)));
    let parts = indexes::IndexedAddrParts {
        base: MirValue::GlobalAddr(SymbolId(0)),
        index: original.clone(),
        elem_size: 1,
        offset: 0,
    };

    let (parts, narrowed) = indexes::narrow_known_byte_index(parts, &widths);

    assert!(!narrowed);
    assert_eq!(parts.index, original);
}

#[test]
fn unknown_temp_index_is_not_narrowed() {
    let original = MirValue::Def(MirDef::VTemp(MirTempId(7)));
    let parts = indexes::IndexedAddrParts {
        base: MirValue::GlobalAddr(SymbolId(0)),
        index: original.clone(),
        elem_size: 1,
        offset: 0,
    };

    let (parts, narrowed) = indexes::narrow_known_byte_index(parts, &BTreeMap::new());

    assert!(!narrowed);
    assert_eq!(parts.index, original);
}

#[test]
fn dynamic_byte_index_read_uses_absolute_y_for_known_base() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();
    let dst = MirAddr::Direct(MirMem::Local {
        id: LocalId(0),
        offset: 0,
    });

    materialize_dynamic_byte_index_read(
        MirValue::ConstU16(0x4000),
        MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0x5C))),
        3,
        &dst,
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x5C))),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::AbsoluteIndexedY {
                    base: MirMem::Absolute(0x4003),
                },
                width: MirWidth::Byte,
            },
            MirOp::Store { .. }
        ]
    ));
    assert!(!out.iter().any(|op| matches!(
        op,
        MirOp::MaterializeAddress { .. } | MirOp::AdvanceAddress { .. }
    )));
}

#[test]
fn dynamic_byte_index_write_uses_absolute_y_for_known_base() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();

    materialize_dynamic_byte_index_write(
        MirValue::ConstU16(0x4000),
        MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0x5C))),
        2,
        MirValue::ConstU8(0x7A),
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x5C))),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x7A),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::AbsoluteIndexedY {
                    base: MirMem::Absolute(0x4002),
                },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }
        ]
    ));
    assert!(!out.iter().any(|op| matches!(
        op,
        MirOp::MaterializeAddress { .. } | MirOp::AdvanceAddress { .. }
    )));
}

#[test]
fn delayed_byte_index_read_uses_absolute_y_for_storage_address_base() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();
    let base = MirMem::Global {
        id: crate::nir::SymbolId(0),
        offset: 0,
    };
    let index = MirMem::Global {
        id: crate::nir::SymbolId(1),
        offset: 0,
    };

    materialize_delayed_byte_indexed_read(
        MirDef::Reg(MirReg::A),
        storage_address_value(&base),
        &DelayedByteIndexExpr::Value(MirValue::PointerCell(index.clone())),
        0,
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(load_index),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::AbsoluteIndexedY { base: load_base },
                width: MirWidth::Byte,
            },
        ] if load_index == &index && load_base == &base
    ));
    assert!(!out.iter().any(|op| matches!(
        op,
        MirOp::MaterializeAddress { .. }
            | MirOp::AdvanceAddress { .. }
            | MirOp::Load {
                src: MirAddr::FixedIndirectIndexedY { .. },
                ..
            }
    )));
}

#[test]
fn delayed_byte_index_write_uses_absolute_y_for_storage_address_base() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut out = Vec::new();
    let base = MirMem::Global {
        id: crate::nir::SymbolId(0),
        offset: 0,
    };
    let index = MirMem::Global {
        id: crate::nir::SymbolId(1),
        offset: 0,
    };

    materialize_delayed_byte_indexed_write(
        storage_address_value(&base),
        &DelayedByteIndexExpr::Value(MirValue::PointerCell(index.clone())),
        0,
        MirValue::ConstU8(0x7A),
        &layout,
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(load_index),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(0x7A),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::AbsoluteIndexedY { base: store_base },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ] if load_index == &index && store_base == &base
    ));
    assert!(!out.iter().any(|op| matches!(
        op,
        MirOp::MaterializeAddress { .. }
            | MirOp::AdvanceAddress { .. }
            | MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY { .. },
                ..
            }
    )));
}

fn widened_static_byte_index_ops(signed: bool, shared_index: bool) -> Vec<MirOp> {
    let byte = MirTempId(900);
    let extended = MirTempId(901);
    let affine = MirTempId(902);
    let loaded = MirTempId(903);
    let mut ops = vec![
        MirOp::Load {
            dst: MirDef::VTemp(byte),
            src: MirAddr::Direct(MirMem::Global {
                id: SymbolId(1),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Extend {
            dst: MirDef::VTemp(extended),
            src: MirValue::Def(MirDef::VTemp(byte)),
            from_width: MirWidth::Byte,
            to_width: MirWidth::Word,
            signed,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(affine),
            left: MirValue::ConstU16(30),
            right: MirValue::Def(MirDef::VTemp(extended)),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
    ];
    if shared_index {
        ops.push(MirOp::Move {
            dst: MirDef::VTemp(MirTempId(904)),
            src: MirValue::Def(MirDef::VTemp(affine)),
            width: MirWidth::Word,
        });
    }
    ops.push(MirOp::Load {
        dst: MirDef::VTemp(loaded),
        src: MirAddr::ComputedIndex {
            base: MirValue::GlobalAddr(SymbolId(2)),
            index: MirValue::Def(MirDef::VTemp(affine)),
            elem_size: 1,
            offset: 0,
        },
        width: MirWidth::Byte,
    });
    ops
}

#[test]
fn widened_byte_index_constant_folds_into_static_base() {
    let ops = widened_static_byte_index_ops(false, false);
    let indexes = collect_delayed_byte_index_plan(&ops);
    let use_index = ops.len() - 1;
    let MirOp::Load { src, .. } = &ops[use_index] else {
        panic!("expected indexed load");
    };

    let affine = indexes::canonical_static_affine_byte_index(&ops, use_index, src, &indexes)
        .expect("widened affine byte index");

    assert_eq!(
        affine.indexed_base,
        MirMem::Global {
            id: SymbolId(2),
            offset: 30,
        }
    );
    assert_eq!(
        affine.root,
        MirValue::Def(MirDef::VTempByte {
            id: MirTempId(900),
            byte: 0,
        })
    );
    assert_eq!(affine.producer_ops, BTreeSet::from([1, 2]));
}

#[test]
fn widened_byte_index_rewrite_selects_absolute_indexed_y() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = widened_static_byte_index_ops(false, false);
    let indexes = collect_delayed_byte_index_plan(&ops);

    let candidate = analyzed_index_rewrite_candidate_at(
        RoutineId(0),
        &ops,
        ops.len() - 1,
        &layout,
        &indexes,
        true,
    )
    .expect("affine static index rewrite");

    assert_eq!(candidate.start, 1);
    assert_eq!(candidate.consumed, 3);
    assert_eq!(candidate.stat, "affine-static-byte-index");
    assert!(matches!(
        candidate.replacement.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::Y),
                src: MirValue::Def(MirDef::VTempByte {
                    id: MirTempId(900),
                    byte: 0,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                src: MirAddr::AbsoluteIndexedY {
                    base: MirMem::Global {
                        id: SymbolId(2),
                        offset: 30,
                    },
                },
                width: MirWidth::Byte,
                ..
            }
        ]
    ));
}

#[test]
fn signed_or_shared_widened_index_keeps_general_addressing() {
    for ops in [
        widened_static_byte_index_ops(true, false),
        widened_static_byte_index_ops(false, true),
    ] {
        let indexes = collect_delayed_byte_index_plan(&ops);
        let use_index = ops.len() - 1;
        let MirOp::Load { src, .. } = &ops[use_index] else {
            panic!("expected indexed load");
        };
        assert!(
            indexes::canonical_static_affine_byte_index(&ops, use_index, src, &indexes).is_none(),
            "unsafe affine expression should not be selected"
        );
    }
}

fn direct_indexed_binary_program(source: MirMem) -> MirProgram {
    let rhs = MirMem::Spill {
        id: MirSpillId(1),
        offset: 0,
    };
    let accumulator = MirMem::Spill {
        id: MirSpillId(2),
        offset: 0,
    };
    MirProgram {
        statics: Vec::new(),
        globals: vec![MirGlobal {
            id: SymbolId(0),
            name: "array".to_string(),
            kind: "byte array".to_string(),
            width: None,
            storage_size: 512,
            backing: MirGlobalBacking::Absolute(0x4000),
            init: None,
        }],
        routines: vec![MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "Accumulate".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame {
                spills: vec![MirSpillId(1), MirSpillId(2)],
                ..MirFrame::default()
            },
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: vec![
                    MirOp::Load {
                        dst: MirDef::Reg(MirReg::A),
                        src: MirAddr::AbsoluteIndexedY { base: source },
                        width: MirWidth::Byte,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(rhs.clone()),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    },
                    MirOp::Load {
                        dst: MirDef::Reg(MirReg::A),
                        src: MirAddr::Direct(accumulator.clone()),
                        width: MirWidth::Byte,
                    },
                    MirOp::Binary {
                        op: MirBinaryOp::Add,
                        dst: MirDef::Reg(MirReg::A),
                        left: MirValue::Def(MirDef::Reg(MirReg::A)),
                        right: MirValue::PointerCell(rhs),
                        width: MirWidth::Byte,
                        carry_in: Some(MirCarryIn::Clear),
                        carry_out: MirCarryOut::Ignore,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(accumulator),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    },
                ],
                terminator: MirTerminator::Return,
            }],
            effects: MirEffects::default(),
        }],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    }
}

#[test]
fn direct_indexed_byte_binary_rewrite_consumes_loaded_rhs_in_place() {
    let program = direct_indexed_binary_program(MirMem::Global {
        id: SymbolId(0),
        offset: 31,
    });
    let layout = MaterializeLayout::new(&program, 0x3000);
    let routine = &program.routines[0];
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home routine");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = indexes::discover_direct_indexed_byte_binaries(routine, &context, &layout);

    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].stat, "direct-indexed-byte-binary-selected");
    assert!(matches!(
        plans[0].replacement.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Spill {
                    id: MirSpillId(2),
                    offset: 0,
                }),
                width: MirWidth::Byte,
            },
            MirOp::BinaryDirectIndexedByte {
                op: MirBinaryOp::Add,
                source: MirByteIndexedSource::Absolute {
                    base: MirMem::Global {
                        id: SymbolId(0),
                        offset: 31,
                    },
                    index: MirReg::Y,
                },
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store { .. }
        ]
    ));
}

#[test]
fn direct_indexed_byte_binary_rewrite_preserves_a_distinct_result_home() {
    let mut program = direct_indexed_binary_program(MirMem::Global {
        id: SymbolId(0),
        offset: 31,
    });
    program.routines[0].blocks[0].ops[4] = MirOp::Store {
        dst: MirAddr::Direct(MirMem::Absolute(0x0600)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let layout = MaterializeLayout::new(&program, 0x3000);
    let routine = &program.routines[0];
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home routine");
    let context = PostHomeRewriteContext::new(&snapshot);

    let plans = indexes::discover_direct_indexed_byte_binaries(routine, &context, &layout);

    assert_eq!(plans.len(), 1);
    assert!(matches!(
        plans[0].replacement.last(),
        Some(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x0600)),
            ..
        })
    ));
}

#[test]
fn direct_indexed_byte_binary_rewrite_rejects_a_source_that_can_alias_its_home() {
    let program = direct_indexed_binary_program(MirMem::Absolute(0x2F80));
    let layout = MaterializeLayout::new(&program, 0x3000);
    let routine = &program.routines[0];
    let snapshot = PostHomeAnalysisSnapshot::new(routine, MirRoutineGeneration::initial())
        .expect("valid post-home routine");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(indexes::discover_direct_indexed_byte_binaries(routine, &context, &layout).is_empty());
}

#[test]
fn indirect_const_store_skips_private_pointer_slots() {
    let lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let hi = MirMem::Local {
        id: LocalId(0),
        offset: 1,
    };
    let lo_slot = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let hi_slot = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let fixed_target = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(lo_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(hi_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::ConstU8(0x7C),
            width: MirWidth::Byte,
        },
        MirOp::StoreIndirect {
            consumer: fixed_target,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_indirect_byte_const_stores(ops, RoutineId(0), &mut stats);

    assert_eq!(rewritten.len(), 6);
    assert!(matches!(
        rewritten.as_slice(),
        [
            MirOp::Load {
                src: MirAddr::Direct(rewritten_lo),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_LO
                ))),
                ..
            },
            MirOp::Load {
                src: MirAddr::Direct(rewritten_hi),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_HI
                ))),
                ..
            },
            MirOp::Move {
                src: MirValue::ConstU8(0x7C),
                ..
            },
            MirOp::StoreIndirect {
                consumer,
                offset: 0,
                ..
            }
        ] if *rewritten_lo == lo
            && *rewritten_hi == hi
            && *consumer == fixed_pointer_consumer(POINTER_SCRATCH_LO)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("indirect-byte-const-store")
            .copied(),
        Some(1)
    );
}

#[test]
fn indirect_direct_compound_accepts_forwarded_value_source() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let hi = MirMem::Local {
        id: LocalId(0),
        offset: 1,
    };
    let value_source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let lo_slot = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let hi_slot = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let staged_target = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(lo_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(hi_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::LoadIndirect {
            consumer: staged_target,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(value_source.clone()),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::StoreIndirect {
            consumer: staged_target,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_indirect_byte_direct_compounds(ops, RoutineId(0), &layout, &mut stats);

    assert_eq!(rewritten.len(), 7);
    assert!(matches!(
        rewritten.as_slice(),
        [
            MirOp::Load {
                src: MirAddr::Direct(rewritten_lo),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_LO
                ))),
                ..
            },
            MirOp::Load {
                src: MirAddr::Direct(rewritten_hi),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_HI
                ))),
                ..
            },
            MirOp::LoadIndirect { consumer, .. },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                right: MirValue::PointerCell(rewritten_value),
                carry_in: Some(MirCarryIn::Clear),
                ..
            },
            MirOp::StoreIndirect {
                consumer: store_consumer,
                ..
            }
        ] if *rewritten_lo == lo
            && *rewritten_hi == hi
            && *rewritten_value == value_source
            && *consumer == fixed_pointer_consumer(POINTER_SCRATCH_LO)
            && *store_consumer == fixed_pointer_consumer(POINTER_SCRATCH_LO)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("indirect-byte-direct-compound")
            .copied(),
        Some(1)
    );
}

#[test]
fn indirect_const_compound_accepts_delayed_loaded_value() {
    let lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let hi = MirMem::Local {
        id: LocalId(0),
        offset: 1,
    };
    let lo_slot = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let hi_slot = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let value_slot = MirMem::Spill {
        id: MirSpillId(32),
        offset: 0,
    };
    let staged_target = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(lo_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(hi_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo_slot.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi_slot.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::LoadIndirect {
            consumer: staged_target,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        },
        MirOp::Store {
            dst: MirAddr::Direct(value_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(value_slot),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Sub,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Set),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::StoreIndirect {
            consumer: staged_target,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_indirect_byte_const_compounds(ops, RoutineId(0), &mut stats);

    assert_eq!(rewritten.len(), 7);
    assert!(matches!(
        rewritten.as_slice(),
        [
            MirOp::Load {
                src: MirAddr::Direct(rewritten_lo),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_LO
                ))),
                ..
            },
            MirOp::Load {
                src: MirAddr::Direct(rewritten_hi),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_HI
                ))),
                ..
            },
            MirOp::LoadIndirect { consumer, .. },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                right: MirValue::ConstU8(1),
                carry_in: Some(MirCarryIn::Set),
                ..
            },
            MirOp::StoreIndirect {
                consumer: store_consumer,
                ..
            }
        ] if *rewritten_lo == lo
            && *rewritten_hi == hi
            && *consumer == fixed_pointer_consumer(POINTER_SCRATCH_LO)
            && *store_consumer == fixed_pointer_consumer(POINTER_SCRATCH_LO)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("indirect-byte-const-compound")
            .copied(),
        Some(1)
    );
}

#[test]
fn indirect_y_const_store_skips_private_pointer_and_index_slots() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let hi = MirMem::Local {
        id: LocalId(0),
        offset: 1,
    };
    let index_source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let lo_slot = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let hi_slot = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let index_slot = MirMem::Spill {
        id: MirSpillId(32),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(lo_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(hi_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(index_source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(index_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi_slot),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_HI))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(index_slot),
            width: MirWidth::Byte,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::ConstU8(0),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
            },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_indirect_y_const_stores(ops, RoutineId(0), &layout, &mut stats);

    assert_eq!(rewritten.len(), 7);
    assert!(matches!(
        rewritten.as_slice(),
        [
            MirOp::Load {
                src: MirAddr::Direct(rewritten_lo),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_LO
                ))),
                ..
            },
            MirOp::Load {
                src: MirAddr::Direct(rewritten_hi),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
                    POINTER_SCRATCH_HI
                ))),
                ..
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(rewritten_index),
                ..
            },
            MirOp::Move {
                src: MirValue::ConstU8(0),
                ..
            },
            MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY {
                    zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
                },
                ..
            }
        ] if *rewritten_lo == lo
            && *rewritten_hi == hi
            && *rewritten_index == index_source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("indirect-y-const-store")
            .copied(),
        Some(1)
    );
}

#[test]
fn word_array_store_value_staging_delays_value_loads() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let value_lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let value_hi = MirMem::Local {
        id: LocalId(0),
        offset: 1,
    };
    let lo_slot = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let hi_slot = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let index_source = MirMem::Global {
        id: crate::nir::SymbolId(2),
        offset: 0,
    };
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let materialize = MirOp::MaterializeIndexedAddress {
        consumer,
        base: MirValue::Word {
            lo: Box::new(MirValue::PointerCell(MirMem::Global {
                id: crate::nir::SymbolId(1),
                offset: 0,
            })),
            hi: Box::new(MirValue::PointerCell(MirMem::Global {
                id: crate::nir::SymbolId(1),
                offset: 1,
            })),
        },
        index: MirValue::Def(MirDef::Reg(MirReg::A)),
        scale: 2,
    };
    let index_load = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(index_source),
        width: MirWidth::Byte,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(value_lo.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(lo_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(value_hi.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(hi_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        index_load.clone(),
        materialize.clone(),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(lo_slot),
            width: MirWidth::Byte,
        },
        MirOp::StoreIndirect {
            consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(hi_slot),
            width: MirWidth::Byte,
        },
        MirOp::StoreIndirect {
            consumer,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 1,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: ops.clone(),
        terminator: MirTerminator::Return,
    }]);
    let analyzed = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_word_array_value_staging(routine, context, &layout)
        })
        .unwrap();
    assert_eq!(
        analyzed
            .applied_by_stat
            .get("word-array-store-value-staging"),
        Some(&1)
    );
    let rewritten = fold_word_array_store_value_staging(ops, RoutineId(0), &layout, &mut stats);
    assert_eq!(routine.blocks[0].ops, rewritten);

    assert_eq!(rewritten.len(), 6);
    assert_eq!(rewritten[0], index_load);
    assert_eq!(rewritten[1], materialize);
    assert!(matches!(
        rewritten.as_slice(),
        [
            MirOp::Load { .. },
            MirOp::MaterializeIndexedAddress { .. },
            MirOp::Load {
                src: MirAddr::Direct(rewritten_lo),
                ..
            },
            MirOp::StoreIndirect {
                offset: 0,
                ..
            },
            MirOp::Load {
                src: MirAddr::Direct(rewritten_hi),
                ..
            },
            MirOp::StoreIndirect {
                offset: 1,
                ..
            }
        ] if *rewritten_lo == value_lo && *rewritten_hi == value_hi
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("word-array-store-value-staging")
            .copied(),
        Some(1)
    );
}

#[test]
fn ssa_lite_scanner_learns_register_and_memory_facts() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
    let tmp = MirMem::ZeroPage(MirZpSlot(0));
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(src.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(tmp.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];

    let env = scan_ssa_lite_block_env(&ops, &layout);

    assert_eq!(
        env.reg_fact(MirReg::A),
        Some(&SsaLiteValueKey::DirectMem(src.clone()))
    );
    assert!(
        env.mem
            .iter()
            .any(|(mem, key)| *mem == tmp && *key == SsaLiteValueKey::DirectMem(src.clone()))
    );
    assert_eq!(env.stats.learned, 2);
    assert_eq!(env.stats.killed, 0);
}

#[test]
fn ssa_lite_scanner_kills_facts_on_calls_regardless_of_abi_clobbers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
    let tmp = MirMem::ZeroPage(MirZpSlot(0));
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(src.clone()),
            width: MirWidth::Byte,
        },
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 0x2D,
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(src.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(tmp),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        },
    ];

    let env = scan_ssa_lite_block_env(&ops, &layout);

    assert_eq!(env.reg_fact(MirReg::A), None);
    assert_eq!(env.reg_fact(MirReg::X), None);
    assert_eq!(env.reg_fact(MirReg::Y), None);
    assert!(env.mem.is_empty());
    assert_eq!(env.stats.learned, 4);
    assert_eq!(env.stats.killed, 4);
}

#[test]
fn calls_are_conservative_register_and_flag_barriers_for_peepholes() {
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };

    assert!(op_may_clobber_reg(&call, MirReg::A));
    assert!(op_may_clobber_reg(&call, MirReg::X));
    assert!(op_may_clobber_reg(&call, MirReg::Y));
    assert!(op_writes_flags(&call));
}

#[test]
fn call_producer_fold_rewrites_indirect_targets() {
    let target_cell = MirMem::Global {
        id: crate::nir::SymbolId(1),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)),
            src: MirAddr::Direct(target_cell.clone()),
            width: MirWidth::Word,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Indirect {
                target: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                width: MirWidth::Word,
            },
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        },
    ];

    let rewritten = fold_call_arg_producers(ops);

    assert_eq!(rewritten.len(), 1);
    assert!(matches!(
        rewritten.first(),
        Some(MirOp::Call {
            target:
                MirCallTarget::Indirect {
                    target:
                        MirValue::Word {
                            lo,
                            hi,
                        },
                    width: MirWidth::Word,
                },
            ..
        }) if **lo == MirValue::PointerCell(target_cell.clone())
            && **hi == MirValue::PointerCell(offset_mem(&target_cell, 1))
    ));
}

fn stored_word_call_result_alias_ops(intervening: Vec<MirOp>) -> Vec<MirOp> {
    let result = MirDef::VTemp(MirTempId(0));
    let destination = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut ops = vec![
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: Some(MirCallResult {
                dst: result.clone(),
                width: MirWidth::Word,
                home: MirResultHome::ReturnSlot { offset: 0 },
            }),
            effects: MirEffects::default(),
        },
        MirOp::Store {
            dst: MirAddr::Direct(destination),
            src: MirValue::Def(result.clone()),
            width: MirWidth::Word,
        },
    ];
    ops.extend(intervening);
    ops.push(MirOp::Binary {
        op: MirBinaryOp::Sub,
        dst: MirDef::VTemp(MirTempId(2)),
        left: MirValue::Def(result),
        right: MirValue::ConstU16(1),
        width: MirWidth::Word,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    });
    ops
}

#[test]
fn stored_call_result_alias_forwards_later_uses_to_the_canonical_store() {
    let ops = stored_word_call_result_alias_ops(vec![MirOp::Load {
        dst: MirDef::VTemp(MirTempId(1)),
        src: MirAddr::Direct(MirMem::Local {
            id: LocalId(1),
            offset: 0,
        }),
        width: MirWidth::Word,
    }]);

    let candidate =
        analyzed_stored_call_result_alias_candidate(&ops, 0).expect("alias forwarding candidate");

    assert_eq!(candidate.consumed, 4);
    assert!(matches!(
        candidate.replacement.last(),
        Some(MirOp::Binary {
            left: MirValue::PointerCell(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            ..
        })
    ));
    assert!(
        !candidate
            .replacement
            .iter()
            .skip(2)
            .any(|op| op_uses_temp(op, MirTempId(0)))
    );
}

#[test]
fn stored_call_result_alias_rejects_barriers_and_destination_writes() {
    let barrier = stored_word_call_result_alias_ops(vec![MirOp::Barrier {
        effects: MirEffects::default(),
    }]);
    assert!(analyzed_stored_call_result_alias_candidate(&barrier, 0).is_none());

    let overwrite = stored_word_call_result_alias_ops(vec![MirOp::Store {
        dst: MirAddr::Direct(MirMem::Local {
            id: LocalId(0),
            offset: 1,
        }),
        src: MirValue::ConstU8(0),
        width: MirWidth::Byte,
    }]);
    assert!(analyzed_stored_call_result_alias_candidate(&overwrite, 0).is_none());
}

#[test]
fn stored_call_result_alias_proof_rejects_a_successor_use() {
    let blocks = vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: stored_word_call_result_alias_ops(Vec::new()),
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "successor".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x0600)),
                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                width: MirWidth::Word,
            }],
            terminator: MirTerminator::Return,
        },
    ];
    let routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "stored_result_live_successor".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: (0..3).map(|id| MirTemp { id: MirTempId(id) }).collect(),
        blocks,
        effects: MirEffects::default(),
    };
    let snapshot = crate::mir6502::analysis::prehome::PreHomeAnalysisSnapshot::new(
        &routine,
        MirRoutineGeneration::initial(),
    )
    .expect("valid analysis");
    let context = PreHomeRewriteContext::new(&snapshot);

    assert!(
        crate::mir6502::rewrite::pilots::discover_stored_call_result_aliases(&routine, &context)
            .is_empty()
    );
}

#[test]
fn call_result_store_prepares_computed_target_address_before_call() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let result = MirDef::VTemp(MirTempId(11));
    let base = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let index = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Builtin {
                    name: "KnownByte".to_string(),
                    address: Some(0x4000),
                },
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: vec![MirArgHome::Reg(MirReg::A)],
                    result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: vec![MirCallArg {
                    value: MirValue::ConstU8(7),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }],
                result: Some(MirCallResult {
                    dst: result.clone(),
                    width: MirWidth::Byte,
                    home: MirResultHome::ReturnSlot { offset: 0 },
                }),
                effects: MirEffects::default(),
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&base),
                    index: MirValue::PointerCell(index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::MaterializeIndexedAddress {
                consumer: DEST_POINTER_PAIR,
                base: prepared_base,
                index: MirValue::PointerCell(prepared_index),
                scale: 1,
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::ConstU8(7),
                width: MirWidth::Byte,
            },
            MirOp::Call { result: None, .. },
            MirOp::StoreIndirect {
                consumer: DEST_POINTER_PAIR,
                src:
                    MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(
                        0xA0
                    ))),
                offset: 0,
            },
        ] if *prepared_base == pointer_value_from_mem(&base) && *prepared_index == index
    ));
    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("call-result-store-consumer").copied(), Some(1));
    assert_eq!(
        counts.get("call-result-ea-preserve-candidate").copied(),
        Some(1)
    );
    assert_eq!(counts.get("call-result-ea-preserve").copied(), Some(1));
}

#[test]
fn call_result_store_does_not_preserve_target_across_routine_call() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let result = MirDef::VTemp(MirTempId(12));

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: Some(MirCallResult {
                    dst: result.clone(),
                    width: MirWidth::Byte,
                    home: MirResultHome::ReturnSlot { offset: 0 },
                }),
                effects: MirEffects::default(),
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::ConstU8(3),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.first(),
        Some(MirOp::Call { result: None, .. })
    ));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeAddress {
            consumer: DEFAULT_POINTER_PAIR,
            ..
        } | MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::StoreIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            ..
        }
    )));
    assert!(!ops.iter().any(|op| matches!(
        op,
        MirOp::StoreIndirect {
            consumer: DEST_POINTER_PAIR,
            ..
        }
    )));
    let counts = stats.aggregate_counts();
    assert_eq!(
        counts.get("call-result-ea-preserve-candidate").copied(),
        Some(1)
    );
    assert_eq!(
        counts
            .get("call-result-ea-preserve-blocked-clobber")
            .copied(),
        Some(1)
    );
}

#[test]
fn call_result_store_prepares_target_before_loaded_call_arg() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let arg = MirDef::VTemp(MirTempId(10));
    let result = MirDef::VTemp(MirTempId(11));
    let src_base = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let dst_base = MirMem::Local {
        id: LocalId(2),
        offset: 0,
    };
    let src_index = MirMem::Local {
        id: LocalId(4),
        offset: 0,
    };
    let dst_index = MirMem::Local {
        id: LocalId(5),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: arg.clone(),
                src: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&src_base),
                    index: MirValue::PointerCell(src_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Builtin {
                    name: "KnownByte".to_string(),
                    address: Some(0x4000),
                },
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: vec![MirArgHome::Reg(MirReg::A)],
                    result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: vec![MirCallArg {
                    value: MirValue::Def(arg),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }],
                result: Some(MirCallResult {
                    dst: result.clone(),
                    width: MirWidth::Byte,
                    home: MirResultHome::ReturnSlot { offset: 0 },
                }),
                effects: MirEffects::default(),
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&dst_base),
                    index: MirValue::PointerCell(dst_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    let target_prepare = ops
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::MaterializeIndexedAddress {
                    consumer: DEST_POINTER_PAIR,
                    ..
                }
            )
        })
        .expect("prepared target address");
    let source_prepare = ops
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::MaterializeAddress {
                    consumer: DEFAULT_POINTER_PAIR,
                    ..
                } | MirOp::MaterializeIndexedAddress {
                    consumer: DEFAULT_POINTER_PAIR,
                    ..
                }
            )
        })
        .expect("prepared source address");
    let call = ops
        .iter()
        .position(|op| matches!(op, MirOp::Call { result: None, .. }))
        .expect("call");
    let store = ops
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::StoreIndirect {
                    consumer: DEST_POINTER_PAIR,
                    ..
                }
            )
        })
        .expect("store through prepared target");

    assert!(target_prepare < source_prepare);
    assert!(source_prepare < call);
    assert!(call < store);
    let counts = stats.aggregate_counts();
    assert_eq!(
        counts
            .get("call-result-ea-preserve-loaded-arg-candidate")
            .copied(),
        Some(1)
    );
    assert_eq!(
        counts.get("call-result-ea-preserve-loaded-arg").copied(),
        Some(1)
    );
    assert_eq!(
        counts.get("call-result-loaded-arg-store-consumer").copied(),
        Some(1)
    );
}

#[test]
fn call_result_store_rematerializes_delayed_byte_index_producers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let dst_index_load = MirDef::VTemp(MirTempId(20));
    let dst_index = MirDef::VTemp(MirTempId(21));
    let src_index_load = MirDef::VTemp(MirTempId(22));
    let src_index = MirDef::VTemp(MirTempId(23));
    let arg = MirDef::VTemp(MirTempId(24));
    let result = MirDef::VTemp(MirTempId(25));
    let base = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };
    let loop_index = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: dst_index_load.clone(),
                src: MirAddr::Direct(loop_index.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: dst_index.clone(),
                left: MirValue::ConstU8(13),
                right: MirValue::Def(dst_index_load.clone()),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: src_index_load.clone(),
                src: MirAddr::Direct(loop_index.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: src_index.clone(),
                left: MirValue::ConstU8(12),
                right: MirValue::Def(src_index_load.clone()),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: arg.clone(),
                src: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&base),
                    index: MirValue::Def(src_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Builtin {
                    name: "KnownByte".to_string(),
                    address: Some(0x4000),
                },
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: vec![MirArgHome::Reg(MirReg::A)],
                    result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: vec![MirCallArg {
                    value: MirValue::Def(arg),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }],
                result: Some(MirCallResult {
                    dst: result.clone(),
                    width: MirWidth::Byte,
                    home: MirResultHome::ReturnSlot { offset: 0 },
                }),
                effects: MirEffects::default(),
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&base),
                    index: MirValue::Def(dst_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    for temp in [MirTempId(20), MirTempId(21), MirTempId(22), MirTempId(23)] {
        assert!(
            !ops.iter()
                .any(|op| op_def(op).and_then(split_def_as_temp) == Some(temp))
        );
    }
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::AdvanceAddress {
            consumer: DEST_POINTER_PAIR,
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 1,
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(mem),
            ..
        } if *mem == loop_index
    )));
    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("delayed-byte-index-producer").copied(), Some(4));
    assert_eq!(
        counts.get("call-result-ea-preserve-loaded-arg").copied(),
        Some(1)
    );
}

#[test]
fn loaded_arg_call_result_store_rematerializes_simple_delayed_dest_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let dst_index = MirDef::VTemp(MirTempId(30));
    let src_index = MirDef::VTemp(MirTempId(31));
    let arg = MirDef::VTemp(MirTempId(32));
    let result = MirDef::VTemp(MirTempId(33));
    let base = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };
    let loop_index = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: dst_index.clone(),
                src: MirAddr::Direct(loop_index.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: src_index.clone(),
                src: MirAddr::Direct(loop_index.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: arg.clone(),
                src: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&base),
                    index: MirValue::Def(src_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Builtin {
                    name: "KnownByte".to_string(),
                    address: Some(0x4000),
                },
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: vec![MirArgHome::Reg(MirReg::A)],
                    result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: vec![MirCallArg {
                    value: MirValue::Def(arg),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }],
                result: Some(MirCallResult {
                    dst: result.clone(),
                    width: MirWidth::Byte,
                    home: MirResultHome::ReturnSlot { offset: 0 },
                }),
                effects: MirEffects::default(),
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&base),
                    index: MirValue::Def(dst_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    for temp in [MirTempId(30), MirTempId(31)] {
        assert!(
            !ops.iter()
                .any(|op| op_def(op).and_then(split_def_as_temp) == Some(temp))
        );
    }
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::AdvanceAddress {
            consumer: DEST_POINTER_PAIR,
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 1,
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::StoreIndirect {
            consumer: DEST_POINTER_PAIR,
            offset: 0,
            ..
        }
    )));
}

#[test]
fn indexed_byte_copy_rematerializes_delayed_byte_index_producers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let dst_index_load = MirDef::VTemp(MirTempId(30));
    let dst_index = MirDef::VTemp(MirTempId(31));
    let src_index = MirDef::VTemp(MirTempId(32));
    let value = MirDef::VTemp(MirTempId(33));
    let dst_base = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };
    let src_base = MirMem::Global {
        id: crate::nir::SymbolId(85),
        offset: 0,
    };
    let loop_index = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: dst_index_load.clone(),
                src: MirAddr::Direct(loop_index.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Sub,
                dst: dst_index.clone(),
                left: MirValue::Def(dst_index_load.clone()),
                right: MirValue::ConstU8(2),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: src_index.clone(),
                src: MirAddr::Direct(loop_index.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: value.clone(),
                src: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&src_base),
                    index: MirValue::Def(src_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&dst_base),
                    index: MirValue::Def(dst_index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(value),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(!ops.iter().any(|op| {
        matches!(
            op,
            MirOp::Load {
                src: MirAddr::Direct(MirMem::Spill { .. }),
                ..
            }
        )
    }));
    assert_eq!(
        ops.iter()
            .filter(|op| matches!(op, MirOp::AdvanceAddress { .. }))
            .count(),
        2
    );
    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("delayed-byte-index-producer").copied(), Some(3));
    assert_eq!(counts.get("indexed-byte-copy").copied(), Some(1));
}

#[test]
fn indexed_byte_copy_preserves_shared_accumulator_index_for_both_pointers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let delayed = indexes::DelayedByteIndexPlan::empty();
    let value = MirDef::VTemp(MirTempId(33));
    let index = MirValue::Def(MirDef::Reg(MirReg::A));
    let ops = vec![
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::ComputedIndex {
                base: MirValue::ConstU16(0x7000),
                index: index.clone(),
                elem_size: 1,
                offset: 0,
            },
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::ComputedIndex {
                base: MirValue::ConstU16(0x7100),
                index,
                elem_size: 1,
                offset: 0,
            },
            src: MirValue::Def(value),
            width: MirWidth::Byte,
        },
    ];
    let mut out = Vec::new();

    assert_eq!(
        try_fuse_indexed_byte_copy(&ops, 0, &layout, &delayed, &mut out),
        2
    );
    assert!(matches!(
        out.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::Y),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::MaterializeIndexedAddress {
                index: MirValue::Def(MirDef::Reg(MirReg::Y)),
                ..
            },
            MirOp::MaterializeIndexedAddress {
                index: MirValue::Def(MirDef::Reg(MirReg::Y)),
                ..
            },
            MirOp::LoadIndirect { .. },
            MirOp::StoreIndirect { .. },
        ]
    ));
}

#[test]
fn indexed_byte_copy_reuses_one_pointer_for_same_base_offsets() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let delayed = indexes::DelayedByteIndexPlan::empty();
    let value = MirDef::VTemp(MirTempId(34));
    let base = pointer_value_from_mem(&MirMem::Param {
        id: ParamId(0),
        offset: 0,
    });
    let ops = vec![
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::ComputedIndex {
                base: base.clone(),
                index: MirValue::ConstU8(5),
                elem_size: 1,
                offset: 0,
            },
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::ComputedIndex {
                base,
                index: MirValue::ConstU8(1),
                elem_size: 1,
                offset: 0,
            },
            src: MirValue::Def(value),
            width: MirWidth::Byte,
        },
    ];
    let mut out = Vec::new();

    assert_eq!(
        indexes::try_fuse_same_base_indexed_byte_copy(&ops, 0, &layout, &delayed, &mut out,),
        2
    );
    assert!(matches!(
        out.as_slice(),
        [
            MirOp::MaterializeAddress { .. },
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::Y),
                value: 5,
                ..
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::FixedIndirectIndexedY { .. },
                ..
            },
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::Y),
                value: 1,
                ..
            },
            MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY { .. },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                ..
            }
        ]
    ));
    assert_eq!(
        out.iter()
            .filter(|op| matches!(op, MirOp::MaterializeAddress { .. }))
            .count(),
        1
    );
    assert!(
        !out.iter()
            .any(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. }))
    );
}

#[test]
fn indexed_byte_copy_does_not_reuse_volatile_pointer_base() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let delayed = indexes::DelayedByteIndexPlan::empty();
    let value = MirDef::VTemp(MirTempId(35));
    let base = pointer_value_from_mem(&MirMem::Absolute(0xD000));
    let ops = vec![
        MirOp::Load {
            dst: value.clone(),
            src: MirAddr::ComputedIndex {
                base: base.clone(),
                index: MirValue::ConstU8(5),
                elem_size: 1,
                offset: 0,
            },
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::ComputedIndex {
                base,
                index: MirValue::ConstU8(1),
                elem_size: 1,
                offset: 0,
            },
            src: MirValue::Def(value),
            width: MirWidth::Byte,
        },
    ];
    let mut out = Vec::new();

    assert_eq!(
        indexes::try_fuse_same_base_indexed_byte_copy(&ops, 0, &layout, &delayed, &mut out,),
        0
    );
    assert!(out.is_empty());
}

#[test]
fn ssa_lite_forgets_accumulator_value_after_indexed_address_materialization() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(5),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            base: MirValue::ConstU16(0x7000),
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 1,
        },
    ];

    let env = ssa_lite::scan_ssa_lite_block_env(&ops, &layout);
    assert_eq!(env.reg_fact(MirReg::A), None);

    let stats = ssa_lite::scan_ssa_lite_v2_observability(&ops, RoutineId(0), &layout);
    assert_eq!(stats.facts_killed_by_unknown, 1);
}

#[test]
fn byte_rsh8_store_consumer_rematerializes_delayed_dest_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let index_load = MirDef::VTemp(MirTempId(30));
    let index = MirDef::VTemp(MirTempId(31));
    let word = MirDef::VTemp(MirTempId(32));
    let shifted = MirDef::VTemp(MirTempId(33));
    let dst_base = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };
    let loop_index = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };
    let word_source = MirMem::Global {
        id: crate::nir::SymbolId(109),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: index_load.clone(),
                src: MirAddr::Direct(loop_index.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: index.clone(),
                left: MirValue::Def(index_load.clone()),
                right: MirValue::ConstU8(24),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: word.clone(),
                src: MirAddr::Direct(word_source),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: shifted.clone(),
                left: MirValue::Def(word),
                right: MirValue::ConstU8(8),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&dst_base),
                    index: MirValue::Def(index.clone()),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(shifted),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    for temp in [MirTempId(30), MirTempId(31)] {
        assert!(
            !ops.iter()
                .any(|op| op_def(op).and_then(split_def_as_temp) == Some(temp))
        );
    }
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(24),
            width: MirWidth::Byte,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
            },
            ..
        }
    )));
    assert!(!ops.iter().any(|op| {
        matches!(
            op,
            MirOp::Load {
                src: MirAddr::Direct(MirMem::Spill { .. }),
                ..
            }
        )
    }));
    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("delayed-byte-index-producer").copied(), Some(2));
    assert_eq!(counts.get("byte-store-consumer").copied(), Some(1));
}

#[test]
fn byte_range_word_mask_shift_uses_scaled_y_word_read() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let port_value = MirDef::VTemp(MirTempId(40));
    let masked = MirDef::VTemp(MirTempId(41));
    let shifted = MirDef::VTemp(MirTempId(42));
    let result = MirDef::VTemp(MirTempId(43));
    let table_pointer = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: port_value.clone(),
                src: MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x0278),
                    index: MirValue::ConstU8(1),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::And,
                dst: masked.clone(),
                left: MirValue::Def(port_value.clone()),
                right: MirValue::ConstU16(0x000C),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: shifted.clone(),
                left: MirValue::Def(masked),
                right: MirValue::ConstU16(2),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: result.clone(),
                src: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&table_pointer),
                    index: MirValue::Def(shifted),
                    elem_size: 2,
                    offset: 0,
                },
                width: MirWidth::Word,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                src: MirValue::Def(result),
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        ops.iter()
            .any(|op| { op_def(op).and_then(split_def_as_temp) == Some(MirTempId(40)) })
    );
    for temp in [MirTempId(41), MirTempId(42)] {
        assert!(
            !ops.iter()
                .any(|op| op_def(op).and_then(split_def_as_temp) == Some(temp))
        );
    }
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::And,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0x0C),
            width: MirWidth::Byte,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Rsh,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(2),
            width: MirWidth::Byte,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 2,
            ..
        }
    )));
    assert!(!ops.iter().any(|op| matches!(
        op,
        MirOp::RuntimeHelper {
            helper: MirRuntimeHelper::Rsh,
            ..
        }
    )));
    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("delayed-byte-index-producer").copied(), Some(2));
    assert_eq!(counts.get("delayed-byte-index-consumer").copied(), Some(1));
}

#[test]
fn word_shift_from_unproven_word_keeps_full_width_path() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let source = MirDef::VTemp(MirTempId(40));
    let shifted = MirDef::VTemp(MirTempId(41));
    let result = MirDef::VTemp(MirTempId(42));
    let table_pointer = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: source.clone(),
                src: MirAddr::Direct(MirMem::Global {
                    id: crate::nir::SymbolId(109),
                    offset: 0,
                }),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: MirBinaryOp::Rsh,
                dst: shifted.clone(),
                left: MirValue::Def(source),
                right: MirValue::ConstU16(2),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: result,
                src: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&table_pointer),
                    index: MirValue::Def(shifted),
                    elem_size: 2,
                    offset: 0,
                },
                width: MirWidth::Word,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::RuntimeHelper {
            helper: MirRuntimeHelper::Rsh,
            ..
        }
    )));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("delayed-byte-index-consumer")
    );
}

#[test]
fn delayed_byte_indexed_store_with_offset_rebases_before_full_byte_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let index = MirDef::VTemp(MirTempId(30));
    let base = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };
    let loop_index = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: index.clone(),
                src: MirAddr::Direct(loop_index),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&base),
                    index: MirValue::Def(index),
                    elem_size: 1,
                    offset: 3,
                },
                src: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        !ops.iter()
            .any(|op| op_def(op).and_then(split_def_as_temp) == Some(MirTempId(30)))
    );
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            index: MirValue::ConstU16(3),
            scale: 1,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
            },
            ..
        }
    )));
    assert!(!ops.iter().any(|op| matches!(
        op,
        MirOp::AdvanceAddress {
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        }
    )));
}

#[test]
fn delayed_byte_indexed_read_with_offset_rebases_before_full_byte_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let index = MirDef::VTemp(MirTempId(30));
    let value = MirDef::VTemp(MirTempId(31));
    let base = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };
    let loop_index = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };
    let sink = MirMem::Global {
        id: crate::nir::SymbolId(109),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: index.clone(),
                src: MirAddr::Direct(loop_index),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: value.clone(),
                src: MirAddr::ComputedIndex {
                    base: pointer_value_from_mem(&base),
                    index: MirValue::Def(index),
                    elem_size: 1,
                    offset: 3,
                },
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(sink),
                src: MirValue::Def(value),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        !ops.iter()
            .any(|op| op_def(op).and_then(split_def_as_temp) == Some(MirTempId(30)))
    );
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            index: MirValue::ConstU16(3),
            scale: 1,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
            },
            ..
        }
    )));
    assert!(!ops.iter().any(|op| matches!(
        op,
        MirOp::AdvanceAddress {
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        }
    )));
}

#[test]
fn delayed_byte_indexed_read_helper_matches_computed_and_pointer_index() {
    let index_source = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };
    let base_pointer = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };

    let computed_ops = materialize_delayed_indexed_read_for_helper_boundary(
        index_source.clone(),
        MirAddr::ComputedIndex {
            base: pointer_value_from_mem(&base_pointer),
            index: MirValue::Def(MirDef::VTemp(MirTempId(30))),
            elem_size: 1,
            offset: 3,
        },
    );
    let pointer_ops = materialize_delayed_indexed_read_for_helper_boundary(
        index_source,
        MirAddr::PointerIndex {
            ptr: base_pointer,
            index: MirValue::Def(MirDef::VTemp(MirTempId(30))),
            elem_size: 1,
            offset: 3,
        },
    );

    assert_eq!(computed_ops, pointer_ops);
    assert!(computed_ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            index: MirValue::ConstU16(3),
            scale: 1,
            ..
        }
    )));
    assert!(computed_ops.iter().any(|op| matches!(
        op,
        MirOp::Load {
            src: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
            },
            ..
        }
    )));
}

#[test]
fn delayed_byte_indexed_store_helper_matches_computed_and_pointer_index() {
    let index_source = MirMem::Global {
        id: crate::nir::SymbolId(5),
        offset: 0,
    };
    let base_pointer = MirMem::Global {
        id: crate::nir::SymbolId(108),
        offset: 0,
    };

    let computed_ops = materialize_delayed_indexed_store_for_helper_boundary(
        index_source.clone(),
        MirAddr::ComputedIndex {
            base: pointer_value_from_mem(&base_pointer),
            index: MirValue::Def(MirDef::VTemp(MirTempId(30))),
            elem_size: 1,
            offset: 3,
        },
    );
    let pointer_ops = materialize_delayed_indexed_store_for_helper_boundary(
        index_source,
        MirAddr::PointerIndex {
            ptr: base_pointer,
            index: MirValue::Def(MirDef::VTemp(MirTempId(30))),
            elem_size: 1,
            offset: 3,
        },
    );

    assert_eq!(computed_ops, pointer_ops);
    assert!(computed_ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            index: MirValue::ConstU16(3),
            scale: 1,
            ..
        }
    )));
    assert!(computed_ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO)
            },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    )));
}

fn materialize_delayed_indexed_read_for_helper_boundary(
    index_source: MirMem,
    src: MirAddr,
) -> Vec<MirOp> {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let index = MirDef::VTemp(MirTempId(30));
    let value = MirDef::VTemp(MirTempId(31));
    let sink = MirMem::Global {
        id: crate::nir::SymbolId(109),
        offset: 0,
    };

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: index,
                src: MirAddr::Direct(index_source),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: value.clone(),
                src,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(sink),
                src: MirValue::Def(value),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("delayed-byte-index-producer").copied(), Some(1));
    assert_eq!(counts.get("delayed-byte-index-consumer").copied(), Some(1));
    ops
}

fn materialize_delayed_indexed_store_for_helper_boundary(
    index_source: MirMem,
    dst: MirAddr,
) -> Vec<MirOp> {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let index = MirDef::VTemp(MirTempId(30));

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Load {
                dst: index,
                src: MirAddr::Direct(index_source),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst,
                src: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    let counts = stats.aggregate_counts();
    assert_eq!(counts.get("delayed-byte-index-producer").copied(), Some(1));
    assert_eq!(counts.get("delayed-byte-index-consumer").copied(), Some(1));
    ops
}

#[test]
fn call_result_store_keeps_existing_path_when_call_may_clobber_prepared_address() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let result = MirDef::VTemp(MirTempId(12));

    let ops = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        vec![
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: Some(MirCallResult {
                    dst: result.clone(),
                    width: MirWidth::Byte,
                    home: MirResultHome::ReturnSlot { offset: 0 },
                }),
                effects: MirEffects {
                    memory_writes: MirMemoryEffect::Unknown,
                    ..MirEffects::default()
                },
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::ConstU8(3),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(result),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(matches!(
        ops.first(),
        Some(MirOp::Call { result: None, .. })
    ));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeAddress {
            consumer: DEFAULT_POINTER_PAIR,
            ..
        } | MirOp::MaterializeIndexedAddress {
            consumer: DEFAULT_POINTER_PAIR,
            ..
        }
    )));
    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::StoreIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            ..
        }
    )));
    assert!(!ops.iter().any(|op| matches!(
        op,
        MirOp::MaterializeAddress {
            consumer: DEST_POINTER_PAIR,
            ..
        } | MirOp::MaterializeIndexedAddress {
            consumer: DEST_POINTER_PAIR,
            ..
        } | MirOp::StoreIndirect {
            consumer: DEST_POINTER_PAIR,
            ..
        }
    )));
    let counts = stats.aggregate_counts();
    assert_eq!(
        counts.get("call-result-ea-preserve-candidate").copied(),
        Some(1)
    );
    assert_eq!(
        counts
            .get("call-result-ea-preserve-blocked-clobber")
            .copied(),
        Some(1)
    );
}

#[test]
fn param_forwarding_rewrites_indirect_call_targets() {
    let param_lo = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let param_hi = MirMem::Param {
        id: ParamId(0),
        offset: 1,
    };
    let ops = vec![
        MirOp::Store {
            dst: MirAddr::Direct(param_hi.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(param_lo.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Indirect {
                target: MirValue::Word {
                    lo: Box::new(MirValue::PointerCell(param_lo)),
                    hi: Box::new(MirValue::PointerCell(param_hi)),
                },
                width: MirWidth::Word,
            },
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        },
    ];

    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops,
        terminator: MirTerminator::Return,
    }]);
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point_by_key(
            &mut routine,
            calls::discover_param_home_consumers,
            calls::param_home_consumer_rank,
        )
        .unwrap();
    let rewritten = &routine.blocks[0].ops;

    assert_eq!(result.applied, 1);
    assert!(matches!(
        rewritten.get(2),
        Some(MirOp::Call {
            target:
                MirCallTarget::Indirect {
                    target:
                        MirValue::Word {
                            lo,
                            hi,
                        },
                    ..
                },
            ..
        }) if **lo == MirValue::Def(MirDef::Reg(MirReg::A))
            && **hi == MirValue::Def(MirDef::Reg(MirReg::X))
    ));
}

#[test]
fn analyzed_param_word_store_consumer_uses_available_entry_registers() {
    let param_lo = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let param_hi = offset_mem(&param_lo, 1);
    let target = MirMem::Global {
        id: SymbolId(0),
        offset: 0,
    };
    let temp = MirTempId(0);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Store {
                dst: MirAddr::Direct(param_hi),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(param_lo.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::VTemp(temp),
                src: MirAddr::Direct(param_lo),
                width: MirWidth::Word,
            },
            MirOp::Store {
                dst: MirAddr::Direct(target.clone()),
                src: MirValue::Def(MirDef::VTemp(temp)),
                width: MirWidth::Word,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps.push(MirTemp { id: temp });
    let result = MirPreHomeRewriteDriver::default()
        .run_fixed_point_by_key(
            &mut routine,
            calls::discover_param_home_consumers,
            calls::param_home_consumer_rank,
        )
        .unwrap();

    assert_eq!(result.applied, 1);
    assert_eq!(routine.blocks[0].ops.len(), 5);
    assert!(matches!(
        routine.blocks[0].ops.get(2),
        Some(MirOp::Store {
            dst: MirAddr::Direct(dst),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }) if dst == &target
    ));
    assert!(matches!(
        routine.blocks[0].ops.get(3),
        Some(MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        })
    ));
}

#[test]
fn analyzed_param_reload_keeps_same_register_load_when_flags_are_live() {
    let param = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Store {
                    dst: MirAddr::Direct(param.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(param),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);
    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, calls::discover_param_home_reloads)
        .unwrap();

    assert_eq!(result.applied, 0);
    assert!(matches!(
        routine.blocks[0].ops.get(1),
        Some(MirOp::Load { .. })
    ));
}

#[test]
fn analyzed_param_reload_removes_same_register_load_when_flags_are_dead() {
    let param = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Store {
                dst: MirAddr::Direct(param.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(param),
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, calls::discover_param_home_reloads)
        .unwrap();

    assert_eq!(result.applied, 1);
    assert_eq!(routine.blocks[0].ops.len(), 1);
    assert!(matches!(routine.blocks[0].ops[0], MirOp::Store { .. }));
}

#[test]
fn analyzed_param_reload_keeps_cross_index_register_load() {
    let param = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Store {
                dst: MirAddr::Direct(param.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(param),
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, calls::discover_param_home_reloads)
        .unwrap();

    assert_eq!(result.applied, 0);
    assert!(matches!(
        routine.blocks[0].ops.get(1),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            ..
        })
    ));
}

#[test]
fn ssa_lite_scanner_kills_memory_facts_on_non_direct_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src = MirMem::FixedZeroPage(MirFixedZpSlot(0x5C));
    let tmp = MirMem::ZeroPage(MirZpSlot(0));
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(src),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(tmp.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xAC),
            },
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];

    let env = scan_ssa_lite_block_env(&ops, &layout);

    assert_eq!(env.reg_fact(MirReg::A), None);
    assert!(env.mem_fact(&tmp).is_none());
    assert_eq!(env.stats.learned, 2);
    assert_eq!(env.stats.killed, 2);
}

#[test]
fn dead_private_scratch_store_keeps_values_live_into_successors() {
    let spill = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let store = MirOp::Store {
        dst: MirAddr::Direct(spill.clone()),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };

    assert_eq!(
        dead_private_scratch_store_at(
            std::slice::from_ref(&store),
            0,
            &MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        ),
        None
    );

    assert_eq!(
        dead_private_scratch_store_at(
            &[
                store.clone(),
                MirOp::Store {
                    dst: MirAddr::Direct(spill),
                    src: MirValue::ConstU8(0),
                    width: MirWidth::Byte,
                },
            ],
            0,
            &MirTerminator::Jump(MirEdge::plain(MirBlockId(1)))
        ),
        Some(1)
    );
}

#[test]
fn dead_spill_store_keeps_value_read_before_store_on_next_iteration() {
    let spill = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let mut routine = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "loop_carried_spill".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            spills: vec![MirSpillId(30)],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "body".to_string(),
                params: Vec::new(),
                ops: vec![
                    MirOp::Load {
                        dst: MirDef::Reg(MirReg::X),
                        src: MirAddr::Direct(spill.clone()),
                        width: MirWidth::Byte,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(spill.clone()),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    },
                ],
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            },
            MirBlock {
                id: MirBlockId(1),
                label: "latch".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(0))),
            },
        ],
        effects: MirEffects::default(),
    };

    let trace = crate::mir6502::trace::Mir6502Trace::default();
    remove_dead_spill_stores_traced(&mut routine, &trace.context());
    assert!(trace.events().iter().any(|e|e.kind == "compat-spill-stop" && e.data["reason"] == "explicit-read" && e.data["point"]["block"] == 0 && e.data["point"]["op"] == 0));

    assert!(matches!(
        routine.blocks[0].ops.as_slice(),
        [
            MirOp::Load {
                src: MirAddr::Direct(load),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(store),
                ..
            }
        ] if load == &spill && store == &spill
    ));
}

#[test]
fn staged_rhs_keeps_private_scratch_values_live_into_successors() {
    let rhs_source = MirMem::Global {
        id: crate::nir::SymbolId(1),
        offset: 0,
    };
    let rhs_slot = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let left_source = MirMem::Global {
        id: crate::nir::SymbolId(2),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(rhs_source),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(rhs_slot.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(left_source),
            width: MirWidth::Byte,
        },
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Eq,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(rhs_slot),
            width: MirWidth::Byte,
            signed: false,
        },
    ];

    assert!(staged_compare_rhs_at(&ops, 0, &MirTerminator::Return).is_some());
    assert_eq!(
        staged_compare_rhs_at(&ops, 0, &MirTerminator::Jump(MirEdge::plain(MirBlockId(1)))),
        None
    );
}

#[test]
fn spill_store_reload_pair_keeps_values_live_into_successors() {
    let spill = MirSpillId(30);
    let ops = vec![
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill {
                id: spill,
                offset: 0,
            }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Spill {
                id: spill,
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
    ];

    assert!(can_remove_spill_store_reload_pair_at(
        &ops,
        0,
        &MirTerminator::Return
    ));
    assert!(!can_remove_spill_store_reload_pair_at(
        &ops,
        0,
        &MirTerminator::Jump(MirEdge::plain(MirBlockId(1)))
    ));
}

#[test]
fn routine_spill_coloring_shares_nonoverlapping_cross_block_homes() {
    let first = MirSpillId(30);
    let second = MirSpillId(31);
    let mut routine = cross_block_spill_coloring_routine(first, second, false);

    let remap = color_routine_spills(&mut routine);

    assert_eq!(remap.get(&second), Some(&first));
    assert!(matches!(
        &routine.blocks[1].ops[1],
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            ..
        } if *id == first
    ));
    assert!(matches!(
        &routine.blocks[2].ops[0],
        MirOp::Load {
            src: MirAddr::Direct(MirMem::Spill { id, offset: 0 }),
            ..
        } if *id == first
    ));
}

#[test]
fn routine_spill_coloring_keeps_overlapping_cross_block_homes_distinct() {
    let first = MirSpillId(30);
    let second = MirSpillId(31);
    let mut routine = cross_block_spill_coloring_routine(first, second, true);

    let remap = color_routine_spills(&mut routine);

    assert!(remap.is_empty());
}

#[test]
fn routine_spill_coloring_keeps_block_local_zp_pool_separate() {
    let local = MirSpillId(30);
    let nonlocal = MirSpillId(31);
    let mut routine = cross_block_spill_coloring_routine(local, nonlocal, false);
    routine.blocks[0].ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::Spill {
            id: local,
            offset: 0,
        }),
        width: MirWidth::Byte,
    });
    routine.blocks[1].ops.remove(0);

    let remap = color_routine_spills(&mut routine);

    assert!(remap.is_empty());
}

fn cross_block_spill_coloring_routine(
    first: MirSpillId,
    second: MirSpillId,
    overlap: bool,
) -> MirRoutine {
    let write = |spill, value| MirOp::Store {
        dst: MirAddr::Direct(MirMem::Spill {
            id: spill,
            offset: 0,
        }),
        src: MirValue::ConstU8(value),
        width: MirWidth::Byte,
    };
    let read = |spill| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::Spill {
            id: spill,
            offset: 0,
        }),
        width: MirWidth::Byte,
    };
    let middle_ops = if overlap {
        vec![write(second, 2), read(first)]
    } else {
        vec![read(first), write(second, 2)]
    };
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "spill_colors".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            spills: vec![first, second],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: vec![write(first, 1)],
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            },
            MirBlock {
                id: MirBlockId(1),
                label: "middle".to_string(),
                params: Vec::new(),
                ops: middle_ops,
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(2))),
            },
            MirBlock {
                id: MirBlockId(2),
                label: "exit".to_string(),
                params: Vec::new(),
                ops: vec![read(second)],
                terminator: MirTerminator::Return,
            },
        ],
        effects: MirEffects::default(),
    }
}

#[test]
fn ssa_lite_forwards_memory_facts_over_single_forward_predecessor() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(source.clone()),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(scratch.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "next".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(scratch),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    let mut stats = MirPeepholeStats::default();

    fold_ssa_lite_single_predecessor_loads(&mut routine, &layout, &mut stats);

    assert!(matches!(
        routine.blocks[1].ops.first(),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }) if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-cross-block-forwards")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-cross-block-seeds")
            .copied(),
        Some(1)
    );
}

#[test]
fn ssa_lite_does_not_forward_memory_facts_into_joins() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "left".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(source),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(scratch.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(2))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "right".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(2))),
        },
        MirBlock {
            id: MirBlockId(2),
            label: "join".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(scratch.clone()),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    let mut stats = MirPeepholeStats::default();

    fold_ssa_lite_single_predecessor_loads(&mut routine, &layout, &mut stats);

    assert!(matches!(
        routine.blocks[2].ops.first(),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }) if *mem == scratch
    ));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-cross-block-forwards")
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-cross-block-join-skipped")
            .copied(),
        Some(1)
    );
}

#[test]
fn ssa_lite_carries_memory_facts_through_linear_chains() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(source.clone()),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(scratch.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "middle".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(2))),
        },
        MirBlock {
            id: MirBlockId(2),
            label: "exit".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(scratch),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    let mut stats = MirPeepholeStats::default();

    fold_ssa_lite_single_predecessor_loads(&mut routine, &layout, &mut stats);

    assert!(matches!(
        routine.blocks[2].ops.first(),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }) if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-cross-block-forwards")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-cross-block-seeds")
            .copied(),
        Some(2)
    );
}

#[test]
fn temp_liveness_tracks_lane_use_in_successor() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::VTempByte { id, byte: 0 },
                    src: MirAddr::Direct(MirMem::Local {
                        id: LocalId(1),
                        offset: 0,
                    }),
                    width: MirWidth::Byte,
                },
                MirOp::LoadImm {
                    dst: MirDef::VTempByte { id, byte: 1 },
                    value: 0,
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "compare".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTempByte { id, byte: 0 }),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Return,
        },
    ]);

    let liveness = analyze_temp_liveness(&routine);

    assert!(
        liveness
            .block(0)
            .expect("entry block")
            .live_out
            .exact_lane_live(id, 0)
    );
    assert!(
        !liveness
            .block(0)
            .expect("entry block")
            .live_out
            .exact_lane_live(id, 1)
    );
    assert!(
        liveness
            .block(1)
            .expect("successor block")
            .live_in
            .exact_lane_live(id, 0)
    );
}

#[test]
fn temp_liveness_tracks_full_temp_use_in_successor() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Load {
                dst: MirDef::VTempByte { id, byte: 0 },
                src: MirAddr::Direct(MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                }),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "branch".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "exit".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let liveness = analyze_temp_liveness(&routine);

    assert!(
        liveness
            .block(0)
            .expect("entry block")
            .live_out
            .full_temp_live(id)
    );
    assert!(
        liveness
            .block(1)
            .expect("successor block")
            .live_in
            .full_temp_live(id)
    );
    let entry_live_in = &liveness.block(0).expect("entry block").live_in;
    assert!(!entry_live_in.full_temp_live(id));
    assert!(!entry_live_in.exact_lane_live(id, 0));
    assert!(entry_live_in.exact_lane_live(id, 1));
}

#[test]
fn temp_liveness_kills_full_temp_use_after_both_lanes_are_defined() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::LoadImm {
                    dst: MirDef::VTempByte { id, byte: 0 },
                    value: 1,
                    width: MirWidth::Byte,
                },
                MirOp::LoadImm {
                    dst: MirDef::VTempByte { id, byte: 1 },
                    value: 2,
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "branch".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "exit".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let liveness = analyze_temp_liveness(&routine);

    assert!(
        liveness
            .block(0)
            .expect("entry block")
            .live_out
            .full_temp_live(id)
    );
    let entry_live_in = &liveness.block(0).expect("entry block").live_in;
    assert!(!entry_live_in.full_temp_live(id));
    assert!(!entry_live_in.exact_lane_live(id, 0));
    assert!(!entry_live_in.exact_lane_live(id, 1));
}

#[test]
fn temp_liveness_narrows_full_use_to_low_lane_after_high_lane_def() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define_high".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::LoadImm {
                dst: MirDef::VTempByte { id, byte: 1 },
                value: 2,
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "branch".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "exit".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let liveness = analyze_temp_liveness(&routine);

    assert!(
        liveness
            .block(0)
            .expect("entry block")
            .live_out
            .full_temp_live(id)
    );
    let entry_live_in = &liveness.block(0).expect("entry block").live_in;
    assert!(!entry_live_in.full_temp_live(id));
    assert!(entry_live_in.exact_lane_live(id, 0));
    assert!(!entry_live_in.exact_lane_live(id, 1));
}

#[test]
fn temp_liveness_join_preserves_full_requirement_from_one_successor() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::ConstU8(1)),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "use_low".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTempByte { id, byte: 0 }),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
        },
        MirBlock {
            id: MirBlockId(2),
            label: "use_full".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
                then_edge: MirEdge::plain(MirBlockId(3)),
                else_edge: MirEdge::plain(MirBlockId(3)),
            },
        },
        MirBlock {
            id: MirBlockId(3),
            label: "exit".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let liveness = analyze_temp_liveness(&routine);

    assert!(
        liveness
            .block(0)
            .expect("entry block")
            .live_out
            .full_temp_live(id)
    );
    let low_use_live_in = &liveness.block(1).expect("low-use block").live_in;
    assert!(!low_use_live_in.full_temp_live(id));
    assert!(low_use_live_in.exact_lane_live(id, 0));
    assert!(
        liveness
            .block(2)
            .expect("full-use block")
            .live_in
            .full_temp_live(id)
    );
}

#[test]
fn temp_liveness_loop_converges_with_lane_definition_in_preheader() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define_high".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::LoadImm {
                dst: MirDef::VTempByte { id, byte: 1 },
                value: 2,
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "loop".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "exit".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let liveness = analyze_temp_liveness(&routine);

    let entry_live_in = &liveness.block(0).expect("entry block").live_in;
    assert!(!entry_live_in.full_temp_live(id));
    assert!(entry_live_in.exact_lane_live(id, 0));
    assert!(!entry_live_in.exact_lane_live(id, 1));
    assert!(
        liveness
            .block(1)
            .expect("loop block")
            .live_in
            .full_temp_live(id)
    );
}

#[test]
fn temp_liveness_word_op_after_low_def_requires_only_high_lane() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "compare".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::LoadImm {
                dst: MirDef::VTempByte { id, byte: 0 },
                value: 1,
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTemp(id)),
                right: MirValue::ConstU16(0),
                width: MirWidth::Word,
                signed: false,
            },
        ],
        terminator: MirTerminator::Return,
    }]);

    let liveness = analyze_temp_liveness(&routine);

    let live_in = &liveness.block(0).expect("entry block").live_in;
    assert!(!live_in.full_temp_live(id));
    assert!(!live_in.exact_lane_live(id, 0));
    assert!(live_in.exact_lane_live(id, 1));
}

#[test]
fn temp_liveness_word_op_after_high_def_requires_only_low_lane() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "compare".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::LoadImm {
                dst: MirDef::VTempByte { id, byte: 1 },
                value: 2,
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTemp(id)),
                right: MirValue::ConstU16(0),
                width: MirWidth::Word,
                signed: false,
            },
        ],
        terminator: MirTerminator::Return,
    }]);

    let liveness = analyze_temp_liveness(&routine);

    let live_in = &liveness.block(0).expect("entry block").live_in;
    assert!(!live_in.full_temp_live(id));
    assert!(live_in.exact_lane_live(id, 0));
    assert!(!live_in.exact_lane_live(id, 1));
}

#[test]
fn temp_liveness_word_terminator_after_lane_def_requires_only_missing_lane() {
    let id = MirTempId(9);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "branch".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::LoadImm {
                dst: MirDef::VTempByte { id, byte: 0 },
                value: 1,
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(1)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "exit".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let liveness = analyze_temp_liveness(&routine);

    let live_in = &liveness.block(0).expect("entry block").live_in;
    assert!(!live_in.full_temp_live(id));
    assert!(!live_in.exact_lane_live(id, 0));
    assert!(live_in.exact_lane_live(id, 1));
}

#[test]
fn ssa_lite_forwards_accumulator_loads_through_scratch() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(scratch.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(scratch),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(rewritten.len(), 2);
    assert_eq!(
        rewritten
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == source
            ))
            .count(),
        1
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-redundant-reloads")
            .copied(),
        Some(1)
    );
}

#[test]
fn analyzed_ssa_lite_reload_removal_is_idempotent() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(scratch.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(scratch),
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    let first = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, false)
        })
        .unwrap();
    let stable = routine.clone();
    let second = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, false)
        })
        .unwrap();

    assert_eq!(first.applied, 1);
    assert_eq!(routine.blocks[0].ops.len(), 2);
    assert_eq!(routine, stable);
    assert_eq!((second.applied, second.rounds), (0, 1));
}

#[test]
fn analyzed_ssa_lite_reload_keeps_live_branch_flags() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(source),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(scratch.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(scratch),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);
    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, false)
        })
        .unwrap();

    assert_eq!(result.applied, 1);
    assert_eq!(routine.blocks[0].ops.len(), 3);
    assert!(matches!(
        routine.blocks[0].ops.last(),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            ..
        })
    ));
}

#[test]
fn analyzed_ssa_lite_removes_accumulator_reload_from_branch_edge() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let compare_a = |value| MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Eq,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(value),
        width: MirWidth::Byte,
        signed: false,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(source.clone()),
                    width: MirWidth::Byte,
                },
                compare_a(1),
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(1)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "fallthrough".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(source),
                    width: MirWidth::Byte,
                },
                compare_a(2),
            ],
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "taken".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(result.applied, 1);
    assert_eq!(
        result
            .applied_by_stat
            .get("ssa-lite-edge-accumulator-reloads"),
        Some(&1)
    );
    assert_eq!(result.estimated_bytes_saved, 3);
    assert_eq!(routine.blocks[1].ops, vec![compare_a(2)]);
}

#[test]
fn analyzed_ssa_lite_merges_identical_accumulator_values_at_join() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let load_source = || MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(source.clone()),
        width: MirWidth::Byte,
    };
    let compare = MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Eq,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(7),
        width: MirWidth::Byte,
        signed: false,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "left".to_string(),
            params: Vec::new(),
            ops: vec![load_source()],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
        },
        MirBlock {
            id: MirBlockId(2),
            label: "right".to_string(),
            params: Vec::new(),
            ops: vec![load_source()],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
        },
        MirBlock {
            id: MirBlockId(3),
            label: "join".to_string(),
            params: Vec::new(),
            ops: vec![load_source(), compare.clone()],
            terminator: MirTerminator::Return,
        },
    ]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(result.applied, 1);
    assert_eq!(
        result
            .applied_by_stat
            .get("ssa-lite-edge-accumulator-reloads"),
        Some(&1)
    );
    assert_eq!(routine.blocks[3].ops, vec![compare]);
}

#[test]
fn analyzed_ssa_lite_rejects_differing_accumulator_values_at_join() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let other = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let load = |mem| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "left".to_string(),
            params: Vec::new(),
            ops: vec![load(source.clone())],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
        },
        MirBlock {
            id: MirBlockId(2),
            label: "right".to_string(),
            params: Vec::new(),
            ops: vec![load(other)],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
        },
        MirBlock {
            id: MirBlockId(3),
            label: "join".to_string(),
            params: Vec::new(),
            ops: vec![
                load(source.clone()),
                MirOp::Compare {
                    dst: MirCondDest::Flags,
                    op: MirCompareOp::Eq,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(7),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ],
            terminator: MirTerminator::Return,
        },
    ]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(result.applied, 0);
    assert!(matches!(
        routine.blocks[3].ops.first(),
        Some(MirOp::Load {
            src: MirAddr::Direct(mem),
            ..
        }) if *mem == source
    ));
}

#[test]
fn analyzed_ssa_lite_removes_edge_reload_when_incoming_flags_have_exact_provenance() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let load_source = || MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(source.clone()),
        width: MirWidth::Byte,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![load_source()],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "test".to_string(),
            params: Vec::new(),
            ops: vec![load_source()],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(3)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(3),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(result.applied, 1);
    assert_eq!(
        result
            .applied_by_stat
            .get("ssa-lite-edge-accumulator-reloads"),
        Some(&1)
    );
    assert_eq!(
        result.applied_by_stat.get("ssa-lite-exact-zn-provenance"),
        Some(&1)
    );
    assert!(routine.blocks[1].ops.is_empty());
}

#[test]
fn exact_zn_provenance_folds_cross_edge_fused_zero_compare() {
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "test".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Branch {
                cond: MirCond::FusedCompare {
                    producer: MirOpRef {
                        block: MirBlockId(1),
                        op_index: 0,
                    },
                    flag_test: MirFlagTest::ZSet,
                },
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(3)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(3),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);
    let mut flag_selected = routine.clone();
    if let MirTerminator::Branch { cond, .. } = &mut flag_selected.blocks[1].terminator {
        *cond = MirCond::FlagTest(MirFlagTest::ZClear);
    }

    assert_eq!(
        ssa_lite::fold_exact_zn_zero_compares(&mut routine, &MirKnownCalleeSummaries::default()),
        1
    );
    assert!(routine.blocks[1].ops.is_empty());
    assert!(matches!(
        routine.blocks[1].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZSet),
            ..
        }
    ));
    assert_eq!(
        ssa_lite::fold_exact_zn_zero_compares(
            &mut flag_selected,
            &MirKnownCalleeSummaries::default()
        ),
        1
    );
    assert!(flag_selected.blocks[1].ops.is_empty());
}

#[test]
fn exact_known_callee_zn_provenance_folds_a_zero_compare() {
    let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let caller = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "call".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Call {
                    additional_results: Vec::new(),
                    target: MirCallTarget::Routine(RoutineId(1)),
                    abi: MirCallAbi {
                        library: None,
                        additional_results: Vec::new(),
                        params: Vec::new(),
                        result: None,
                        clobbers: MirRegisterSet {
                            a: true,
                            flags: true,
                            ..MirRegisterSet::default()
                        },
                        preserves: MirRegisterSet::default(),
                    },
                    args: Vec::new(),
                    result: None,
                    effects: MirEffects::default(),
                },
                MirOp::Compare {
                    dst: MirCondDest::Flags,
                    op: MirCompareOp::Eq,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(0),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::FusedCompare {
                    producer: MirOpRef {
                        block: MirBlockId(0),
                        op_index: 1,
                    },
                    flag_test: MirFlagTest::ZSet,
                },
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);
    let callee = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(1),
        name: "callee".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(10),
            label: "return".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 1,
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(return_slot),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let program = MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![caller.clone(), callee],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    };
    let summaries = MirKnownCalleeSummaries::analyze(&program);
    let rewrite_summaries = MirKnownCalleeSummaries::analyze_for_rewriting(&program);
    let mut mutable_caller = caller.clone();
    assert_eq!(
        ssa_lite::fold_exact_zn_zero_compares(&mut mutable_caller, &rewrite_summaries),
        0,
        "mutable callee return flags have no preserved interprocedural contract"
    );
    let mut caller = caller;

    assert_eq!(
        ssa_lite::fold_exact_zn_zero_compares(&mut caller, &summaries),
        1
    );
    assert!(matches!(
        caller.blocks[0].ops.as_slice(),
        [MirOp::Call { .. }]
    ));
    assert!(matches!(
        caller.blocks[0].terminator,
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZSet),
            ..
        }
    ));
}

#[test]
fn reverse_postorder_layout_places_detached_branch_chain_for_fallthrough() {
    let plain_block = |id, terminator| MirBlock {
        id: MirBlockId(id),
        label: format!("b{id}"),
        params: Vec::new(),
        ops: Vec::new(),
        terminator,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        plain_block(0, MirTerminator::Jump(MirEdge::plain(MirBlockId(3)))),
        plain_block(1, MirTerminator::Return),
        plain_block(2, MirTerminator::Return),
        plain_block(
            3,
            MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        ),
    ]);

    assert!(layout_blocks_in_reverse_postorder(&mut routine));
    assert_eq!(
        routine
            .blocks
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>(),
        vec![MirBlockId(0), MirBlockId(3), MirBlockId(2), MirBlockId(1)]
    );
}

#[test]
fn reverse_postorder_layout_keeps_original_order_without_control_byte_gain() {
    let plain_block = |id, terminator| MirBlock {
        id: MirBlockId(id),
        label: format!("b{id}"),
        params: Vec::new(),
        ops: Vec::new(),
        terminator,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        plain_block(
            0,
            MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        ),
        plain_block(1, MirTerminator::Jump(MirEdge::plain(MirBlockId(3)))),
        plain_block(2, MirTerminator::Jump(MirEdge::plain(MirBlockId(3)))),
        plain_block(3, MirTerminator::Return),
    ]);

    assert!(!layout_blocks_in_reverse_postorder(&mut routine));
    assert_eq!(
        routine
            .blocks
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>(),
        vec![MirBlockId(0), MirBlockId(1), MirBlockId(2), MirBlockId(3)]
    );
}

#[test]
fn analyzed_ssa_lite_keeps_edge_reload_after_incoming_flags_are_overwritten() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let load_source = || MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(source.clone()),
        width: MirWidth::Byte,
    };
    let compare = MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Ne,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(0),
        width: MirWidth::Byte,
        signed: false,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![load_source(), compare],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "test".to_string(),
            params: Vec::new(),
            ops: vec![load_source()],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(3)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(3),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(result.applied, 0);
    assert_eq!(
        result
            .blocked_by_stat
            .get("ssa-lite-edge-accumulator-reloads"),
        Some(&1)
    );
    assert_eq!(result.blocked_by_reason.get("flags-live"), Some(&1));
    assert_eq!(routine.blocks[1].ops, vec![load_source()]);
}

#[test]
fn analyzed_ssa_lite_retains_pointer_pair_across_safe_branch_edge() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let low_source = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let high_source = MirMem::Param {
        id: ParamId(0),
        offset: 1,
    };
    let low_slot = MirFixedZpSlot(POINTER_SCRATCH_LO);
    let high_slot = MirFixedZpSlot(POINTER_SCRATCH_HI);
    let load_a = |mem| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    };
    let store_a = |slot| MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let stage_pointer = || {
        vec![
            load_a(low_source.clone()),
            store_a(low_slot),
            load_a(high_source.clone()),
            store_a(high_slot),
        ]
    };
    let compare = MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Ne,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(0),
        width: MirWidth::Byte,
        signed: false,
    };
    let mut entry_ops = stage_pointer();
    entry_ops.push(MirOp::LoadIndirect {
        consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
        dst: MirDef::Reg(MirReg::A),
        offset: 0,
    });
    entry_ops.push(compare);
    let mut successor_ops = stage_pointer();
    successor_ops.push(MirOp::LoadIndirect {
        consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
        dst: MirDef::Reg(MirReg::A),
        offset: 0,
    });
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: entry_ops,
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZClear),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "update".to_string(),
            params: Vec::new(),
            ops: successor_ops,
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "done".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(
        result
            .applied_by_stat
            .get("ssa-lite-retained-pointer-store"),
        Some(&2)
    );
    assert_eq!(result.estimated_bytes_saved, 4);
    assert_eq!(
        routine.blocks[1]
            .ops
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                    ..
                } if *slot == low_slot || *slot == high_slot
            ))
            .count(),
        0
    );
}

#[test]
fn analyzed_ssa_lite_does_not_retain_pointer_after_indirect_write() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let low_source = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let low_slot = MirFixedZpSlot(POINTER_SCRATCH_LO);
    let load_source = || MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(low_source.clone()),
        width: MirWidth::Byte,
    };
    let store_pointer = || MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(low_slot)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                load_source(),
                store_pointer(),
                MirOp::StoreIndirect {
                    consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    offset: 0,
                },
            ],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "update".to_string(),
            params: Vec::new(),
            ops: vec![load_source(), store_pointer()],
            terminator: MirTerminator::Return,
        },
    ]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_ssa_lite_byte_rewrites(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(
        result
            .applied_by_stat
            .get("ssa-lite-retained-pointer-store"),
        None
    );
    assert!(matches!(
        routine.blocks[1].ops.last(),
        Some(MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
            ..
        }) if *slot == low_slot
    ));
}

#[test]
fn ssa_lite_keeps_x_reload_for_call_argument_staging() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 0x2D,
            width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        },
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 0x2D,
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(
        rewritten
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::X),
                    value: 0x2D,
                    width: MirWidth::Byte,
                }
            ))
            .count(),
        2
    );
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-redundant-reloads")
    );
}

#[test]
fn ssa_lite_removes_x_reload_inside_no_call_window() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 0x2D,
            width: MirWidth::Byte,
        },
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 0x2D,
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(
        rewritten
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::X),
                    value: 0x2D,
                    width: MirWidth::Byte,
                }
            ))
            .count(),
        1
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-redundant-reloads")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-redundant-reloads-call-free")
            .copied(),
        Some(1)
    );
}

#[test]
fn ssa_lite_keeps_accumulator_reload_after_calls() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 0x42,
            width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        },
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 0x42,
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(
        rewritten
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 0x42,
                    width: MirWidth::Byte,
                }
            ))
            .count(),
        2
    );
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-redundant-reloads")
    );
}

#[test]
fn ssa_lite_keeps_accumulator_reload_after_boolean_temp_compare() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Compare {
            dst: MirCondDest::Temp(MirTempId(0)),
            op: MirCompareOp::Ge,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0x80),
            width: MirWidth::Byte,
            signed: false,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(
        rewritten
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                } if *mem == source
            ))
            .count(),
        2
    );
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-redundant-reloads")
    );
}

#[test]
fn ssa_lite_reports_reload_retained_at_call_boundary() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 0x42,
            width: MirWidth::Byte,
        },
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 0x42,
            width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(
        rewritten
            .iter()
            .filter(|op| matches!(
                op,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 0x42,
                    width: MirWidth::Byte,
                }
            ))
            .count(),
        2
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-reload-retained-call-barrier")
            .copied(),
        Some(1)
    );
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-redundant-reloads")
    );
}

#[test]
fn ssa_lite_keeps_redundant_reload_when_flags_feed_branch() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(scratch.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(scratch),
            width: MirWidth::Byte,
        },
    ];
    let terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    };
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(ops, RoutineId(0), &layout, &terminator, &mut stats);

    assert!(matches!(
        rewritten.last(),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }) if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-reload-retained-flags")
            .copied(),
        Some(1)
    );
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-redundant-reloads")
    );
}

#[test]
fn dead_private_scratch_store_removes_non_accumulator_stores() {
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let ops = vec![MirOp::Store {
        dst: MirAddr::Direct(scratch),
        src: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
    }];
    let mut stats = MirPeepholeStats::default();

    let rewritten =
        fold_dead_private_scratch_stores(ops, RoutineId(0), &MirTerminator::Return, &mut stats);

    assert!(rewritten.is_empty());
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-dead-scratch-stores")
            .copied(),
        Some(1)
    );
}

#[test]
fn dead_private_scratch_store_reports_live_out_retention() {
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let ops = vec![MirOp::Store {
        dst: MirAddr::Direct(scratch),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_dead_private_scratch_stores(
        ops,
        RoutineId(0),
        &MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        &mut stats,
    );

    assert_eq!(rewritten.len(), 1);
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-store-retained-live-out")
            .copied(),
        Some(1)
    );
}

#[test]
fn dead_reg_write_before_overwrite_removes_unused_loads() {
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(1),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_dead_reg_writes_before_overwrite(
        ops,
        RoutineId(0),
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(rewritten.len(), 1);
    assert!(matches!(
        rewritten.as_slice(),
        [MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(1),
                offset: 0
            }),
            width: MirWidth::Byte,
        }]
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-dead-reg-writes")
            .copied(),
        Some(1)
    );
}

#[test]
fn dead_reg_write_before_overwrite_keeps_used_accumulator() {
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(1),
                offset: 0,
            }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(2),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_dead_reg_writes_before_overwrite(
        ops,
        RoutineId(0),
        &MirTerminator::Return,
        &mut stats,
    );

    assert_eq!(rewritten.len(), 3);
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-dead-reg-writes")
    );
}

#[test]
fn analyzed_dead_register_write_removes_load_dead_across_cfg_edge() {
    let source = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let replacement = MirMem::FixedZeroPage(MirFixedZpSlot(0xA1));
    let compare = MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Eq,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(0),
        width: MirWidth::Byte,
        signed: false,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "compare".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(replacement),
                    width: MirWidth::Byte,
                },
                compare,
            ],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(2)),
                else_edge: MirEdge::plain(MirBlockId(3)),
            },
        },
        MirBlock {
            id: MirBlockId(2),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(3),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_dead_register_writes(routine, context, &layout)
        })
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("dead-pure-register-write"),
        Some(&1)
    );
    assert!(routine.blocks[0].ops.is_empty());
}

#[test]
fn analyzed_dead_register_write_keeps_load_whose_flags_feed_branch() {
    let load = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
        width: MirWidth::Byte,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![load.clone()],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        },
        MirBlock {
            id: MirBlockId(1),
            label: "then".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
        MirBlock {
            id: MirBlockId(2),
            label: "else".to_string(),
            params: Vec::new(),
            ops: Vec::new(),
            terminator: MirTerminator::Return,
        },
    ]);

    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_dead_register_writes(routine, context, &layout)
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("dead-pure-register-write")
    );
    assert_eq!(routine.blocks[0].ops, vec![load]);
}

#[test]
fn analyzed_dead_register_write_keeps_absolute_backed_global_load() {
    let load = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::Global {
            id: SymbolId(0),
            offset: 0,
        }),
        width: MirWidth::Byte,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![load.clone()],
        terminator: MirTerminator::Return,
    }]);
    let mut program = empty_test_program();
    program.globals.push(MirGlobal {
        id: SymbolId(0),
        name: "hardware".to_string(),
        kind: "BYTE".to_string(),
        width: Some(MirWidth::Byte),
        storage_size: 1,
        backing: MirGlobalBacking::Absolute(0xD20A),
        init: None,
    });
    let layout = MaterializeLayout::new(&program, 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_dead_register_writes(routine, context, &layout)
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("dead-pure-register-write")
    );
    assert_eq!(routine.blocks[0].ops, vec![load]);
}

#[test]
fn analyzed_pointer_placement_bypasses_dead_private_word_home() {
    let source_lo = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let source_hi = MirMem::Param {
        id: ParamId(0),
        offset: 1,
    };
    let scratch_lo = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let scratch_hi = MirMem::Spill {
        id: MirSpillId(31),
        offset: 0,
    };
    let target_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xAC));
    let target_hi = MirMem::FixedZeroPage(MirFixedZpSlot(0xAD));
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source_lo.clone()),
                width: MirWidth::Byte,
            },
            store_a(scratch_lo.clone()),
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source_hi.clone()),
                width: MirWidth::Byte,
            },
            store_a(scratch_hi.clone()),
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(scratch_lo),
                width: MirWidth::Byte,
            },
            store_a(target_lo.clone()),
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(scratch_hi),
                width: MirWidth::Byte,
            },
            store_a(target_hi.clone()),
            MirOp::LoadIndirect {
                consumer: fixed_pointer_consumer(0xAC),
                dst: MirDef::Reg(MirReg::A),
                offset: 0,
            },
        ],
        terminator: MirTerminator::Return,
    }]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_rhs_and_adjacent_reloads(
                routine,
                context,
                &MaterializeLayout::new(&empty_test_program(), 0x3000),
                true,
            )
        })
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("direct-fixed-pointer-placement"),
        Some(&1)
    );
    assert_eq!(
        routine.blocks[0].ops[..4],
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source_lo),
                width: MirWidth::Byte,
            },
            store_a(target_lo),
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source_hi),
                width: MirWidth::Byte,
            },
            store_a(target_hi),
        ]
    );
}

#[test]
fn analyzed_pointer_placement_preserves_source_storage_in_either_lane() {
    let private = MirMem::Spill { id: MirSpillId(30), offset: 0 };
    for visible in [
        MirMem::Local { id: LocalId(0), offset: 0 },
        MirMem::Param { id: ParamId(0), offset: 0 },
        MirMem::Global { id: SymbolId(0), offset: 0 },
        MirMem::Absolute(0x0600),
        MirMem::FixedZeroPage(MirFixedZpSlot(0xA0)),
    ] {
        for (low, high) in [
            (visible.clone(), offset_mem(&visible, 1)),
            (visible.clone(), private.clone()),
            (private.clone(), visible.clone()),
        ] {
            let source = MirMem::FixedZeroPage(MirFixedZpSlot(0xE0));
            let original = vec![
                word_chain_load(source.clone()),
                word_chain_store(low.clone()),
                word_chain_load(offset_mem(&source, 1)),
                word_chain_store(high.clone()),
                word_chain_load(low.clone()),
                word_chain_store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
                word_chain_load(high.clone()),
                word_chain_store(MirMem::FixedZeroPage(MirFixedZpSlot(0xAD))),
            ];
            let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: original.clone(),
                terminator: MirTerminator::Return,
            }]);
            let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
            let result = MirPostHomeRewriteDriver::default()
                .run_fixed_point(&mut routine, |routine, context| {
                    peepholes::discover_rhs_and_adjacent_reloads(routine, context, &layout, true)
                })
                .unwrap();
            assert!(!result.applied_by_stat.contains_key("direct-fixed-pointer-placement"));
            assert_eq!(routine.blocks[0].ops, original, "{low:?}/{high:?}");
        }
    }
}

fn word_chain_load(mem: MirMem) -> MirOp {
    MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    }
}

fn word_chain_store(mem: MirMem) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }
}

fn word_chain_binary(
    op: MirBinaryOp,
    right: MirValue,
    carry_in: MirCarryIn,
    carry_out: MirCarryOut,
) -> MirOp {
    MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right,
        width: MirWidth::Byte,
        carry_in: Some(carry_in),
        carry_out,
    }
}

fn staged_word_xor_ops(
    source_lo: &MirMem,
    staged_lo: &MirMem,
    staged_hi: &MirMem,
    result_lo: &MirMem,
    result_hi: &MirMem,
) -> Vec<MirOp> {
    let xor = |rhs| MirOp::Binary {
        op: MirBinaryOp::Xor,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(rhs),
        width: MirWidth::Byte,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    };
    vec![
        word_chain_load(source_lo.clone()),
        word_chain_store(staged_lo.clone()),
        word_chain_load(offset_mem(source_lo, 1)),
        word_chain_store(staged_hi.clone()),
        word_chain_load(result_lo.clone()),
        xor(staged_lo.clone()),
        word_chain_store(result_lo.clone()),
        word_chain_load(result_hi.clone()),
        xor(staged_hi.clone()),
        word_chain_store(result_hi.clone()),
    ]
}

#[test]
fn analyzed_word_bitwise_rhs_placement_reads_the_ordinary_word_directly() {
    let source_lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let staged_lo = MirMem::Spill {
        id: MirSpillId(20),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(21),
        offset: 0,
    };
    let result_lo = MirMem::ZeroPage(MirZpSlot(0));
    let result_hi = MirMem::ZeroPage(MirZpSlot(1));
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: staged_word_xor_ops(&source_lo, &staged_lo, &staged_hi, &result_lo, &result_hi),
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_rhs_and_adjacent_reloads(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("word-bitwise-rhs-placement"),
        Some(&1)
    );
    assert_eq!(routine.blocks[0].ops.len(), 6);
    assert!(matches!(
        &routine.blocks[0].ops[1],
        MirOp::Binary {
            op: MirBinaryOp::Xor,
            right: MirValue::PointerCell(mem),
            ..
        } if mem == &source_lo
    ));
    assert!(matches!(
        &routine.blocks[0].ops[4],
        MirOp::Binary {
            op: MirBinaryOp::Xor,
            right: MirValue::PointerCell(mem),
            ..
        } if mem == &offset_mem(&source_lo, 1)
    ));
}

#[test]
fn analyzed_word_bitwise_rhs_placement_rejects_absolute_memory() {
    let source_lo = MirMem::Absolute(0xD200);
    let staged_lo = MirMem::Spill {
        id: MirSpillId(20),
        offset: 0,
    };
    let staged_hi = MirMem::Spill {
        id: MirSpillId(21),
        offset: 0,
    };
    let result_lo = MirMem::ZeroPage(MirZpSlot(0));
    let result_hi = MirMem::ZeroPage(MirZpSlot(1));
    let ops = staged_word_xor_ops(&source_lo, &staged_lo, &staged_hi, &result_lo, &result_hi);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: ops.clone(),
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_rhs_and_adjacent_reloads(routine, context, &layout, true)
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("word-bitwise-rhs-placement")
    );
    assert_eq!(routine.blocks[0].ops, ops);
}

#[test]
fn analyzed_word_chain_entry_uses_direct_first_operands() {
    let source_lo = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let source_hi = offset_mem(&source_lo, 1);
    let rhs_lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let rhs_hi = offset_mem(&rhs_lo, 1);
    let accumulator_lo = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let accumulator_hi = MirMem::Spill {
        id: MirSpillId(1),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            word_chain_load(source_lo.clone()),
            word_chain_store(accumulator_lo.clone()),
            word_chain_load(source_hi.clone()),
            word_chain_store(accumulator_hi.clone()),
            word_chain_load(accumulator_lo.clone()),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::PointerCell(rhs_lo.clone()),
                MirCarryIn::Clear,
                MirCarryOut::Produce,
            ),
            word_chain_store(accumulator_lo.clone()),
            word_chain_load(accumulator_hi.clone()),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::PointerCell(rhs_hi.clone()),
                MirCarryIn::FromPrevious,
                MirCarryOut::Ignore,
            ),
            word_chain_store(accumulator_hi.clone()),
        ],
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_rhs_and_adjacent_reloads(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("word-chain-entry-placement"),
        Some(&1)
    );
    assert_eq!(
        routine.blocks[0].ops,
        vec![
            word_chain_load(source_lo),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::PointerCell(rhs_lo),
                MirCarryIn::Clear,
                MirCarryOut::Produce,
            ),
            word_chain_store(accumulator_lo),
            word_chain_load(source_hi),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::PointerCell(rhs_hi),
                MirCarryIn::FromPrevious,
                MirCarryOut::Ignore,
            ),
            word_chain_store(accumulator_hi),
        ]
    );
}

#[test]
fn analyzed_word_chain_exit_places_result_and_reloads_durable_home() {
    let accumulator_lo = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let accumulator_hi = MirMem::Spill {
        id: MirSpillId(1),
        offset: 0,
    };
    let target_lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let target_hi = offset_mem(&target_lo, 1);
    let rhs_lo = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let rhs_hi = offset_mem(&rhs_lo, 1);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            word_chain_load(accumulator_lo.clone()),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::ConstU8(1),
                MirCarryIn::Clear,
                MirCarryOut::Produce,
            ),
            word_chain_store(accumulator_lo.clone()),
            word_chain_load(accumulator_hi.clone()),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::ConstU8(0),
                MirCarryIn::FromPrevious,
                MirCarryOut::Ignore,
            ),
            word_chain_store(accumulator_hi.clone()),
            word_chain_load(accumulator_lo.clone()),
            word_chain_store(target_lo.clone()),
            word_chain_load(accumulator_hi.clone()),
            word_chain_store(target_hi.clone()),
            word_chain_load(accumulator_lo.clone()),
            word_chain_binary(
                MirBinaryOp::Sub,
                MirValue::PointerCell(rhs_lo.clone()),
                MirCarryIn::Set,
                MirCarryOut::Produce,
            ),
            word_chain_store(accumulator_lo.clone()),
            word_chain_load(accumulator_hi.clone()),
            word_chain_binary(
                MirBinaryOp::Sub,
                MirValue::PointerCell(rhs_hi.clone()),
                MirCarryIn::FromPrevious,
                MirCarryOut::Ignore,
            ),
            word_chain_store(accumulator_hi.clone()),
        ],
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_rhs_and_adjacent_reloads(routine, context, &layout, true)
        })
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("word-chain-exit-placement"),
        Some(&1)
    );
    assert_eq!(routine.blocks[0].ops.len(), 12);
    assert_eq!(
        routine.blocks[0].ops[2],
        word_chain_store(target_lo.clone())
    );
    assert_eq!(
        routine.blocks[0].ops[5],
        word_chain_store(target_hi.clone())
    );
    assert_eq!(routine.blocks[0].ops[6], word_chain_load(target_lo));
    assert_eq!(routine.blocks[0].ops[9], word_chain_load(target_hi));
}

#[test]
fn analyzed_word_chain_placement_rejects_accumulator_aliases() {
    let accumulator_lo = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let accumulator_hi = MirMem::Spill {
        id: MirSpillId(1),
        offset: 0,
    };
    let source_lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            word_chain_load(source_lo.clone()),
            word_chain_store(accumulator_lo.clone()),
            word_chain_load(offset_mem(&source_lo, 1)),
            word_chain_store(accumulator_hi.clone()),
            word_chain_load(accumulator_lo.clone()),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::PointerCell(accumulator_lo.clone()),
                MirCarryIn::Clear,
                MirCarryOut::Produce,
            ),
            word_chain_store(accumulator_lo),
            word_chain_load(accumulator_hi.clone()),
            word_chain_binary(
                MirBinaryOp::Add,
                MirValue::PointerCell(accumulator_hi.clone()),
                MirCarryIn::FromPrevious,
                MirCarryOut::Ignore,
            ),
            word_chain_store(accumulator_hi),
        ],
        terminator: MirTerminator::Return,
    }]);
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_rhs_and_adjacent_reloads(routine, context, &layout, true)
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("word-chain-entry-placement")
    );
}

#[test]
fn analyzed_byte_destination_forward_places_value_in_fixed_abi_home() {
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let a3 = MirMem::FixedZeroPage(MirFixedZpSlot(0xA3));
    let a4 = MirMem::FixedZeroPage(MirFixedZpSlot(0xA4));
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let load_param = |offset| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::Param {
            id: ParamId(0),
            offset,
        }),
        width: MirWidth::Byte,
    };
    let final_load = load_param(2);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            store_a(scratch.clone()),
            load_param(1),
            store_a(a3.clone()),
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(scratch),
                width: MirWidth::Byte,
            },
            store_a(a4.clone()),
            final_load.clone(),
        ],
        terminator: MirTerminator::Return,
    }]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_staged_word_forwards(
                routine,
                context,
                &MaterializeLayout::new(&empty_test_program(), 0x3000),
                true,
            )
        })
        .unwrap();

    assert_eq!(
        result
            .applied_by_stat
            .get("staged-byte-destination-forward"),
        Some(&1)
    );
    assert_eq!(
        routine.blocks[0].ops,
        vec![store_a(a4), load_param(1), store_a(a3), final_load]
    );
}

#[test]
fn analyzed_byte_destination_forward_rejects_physical_target_alias_read() {
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let a3 = MirMem::FixedZeroPage(MirFixedZpSlot(0xA3));
    let a4 = MirMem::FixedZeroPage(MirFixedZpSlot(0xA4));
    let aliased_global = MirMem::Global {
        id: SymbolId(0),
        offset: 0,
    };
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let ops = vec![
        store_a(scratch.clone()),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(aliased_global),
            width: MirWidth::Byte,
        },
        store_a(a3),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(scratch),
            width: MirWidth::Byte,
        },
        store_a(a4),
    ];
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: ops.clone(),
        terminator: MirTerminator::Return,
    }]);
    let mut program = empty_test_program();
    program.globals.push(MirGlobal {
        id: SymbolId(0),
        name: "aliased".to_string(),
        kind: "BYTE".to_string(),
        width: Some(MirWidth::Byte),
        storage_size: 1,
        backing: MirGlobalBacking::Absolute(0xA4),
        init: None,
    });
    let layout = MaterializeLayout::new(&program, 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            peepholes::discover_staged_word_forwards(routine, context, &layout, true)
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("staged-byte-destination-forward")
    );
    assert_eq!(routine.blocks[0].ops, ops);
}

#[test]
fn analyzed_call_result_placement_moves_accumulator_to_y_before_ax_arguments() {
    let result_home = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let pointer_lo = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let pointer_hi = MirMem::Local {
        id: LocalId(1),
        offset: 1,
    };
    let first_call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let second_call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(2)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: vec![
                MirArgHome::Reg(MirReg::A),
                MirArgHome::Reg(MirReg::X),
                MirArgHome::Reg(MirReg::Y),
            ],
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: vec![
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::A),
            },
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::X),
            },
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::Y)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::Y),
            },
        ],
        result: None,
        effects: MirEffects::default(),
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            first_call,
            MirOp::Store {
                dst: MirAddr::Direct(result_home.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(pointer_lo),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(pointer_hi),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(result_home),
                width: MirWidth::Byte,
            },
            second_call,
        ],
        terminator: MirTerminator::Return,
    }]);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, peepholes::discover_call_result_y_placements)
        .unwrap();

    assert_eq!(
        result.applied_by_stat.get("call-result-to-y-placement"),
        Some(&1)
    );
    assert!(matches!(
        &routine.blocks[0].ops[1],
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    ));
    assert!(!routine.blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            ..
        }
    )));
}

#[test]
fn dead_private_scratch_store_keeps_memory_source_stores() {
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let source = MirMem::Absolute(0x02FC);
    let ops = vec![MirOp::Store {
        dst: MirAddr::Direct(scratch),
        src: MirValue::PointerCell(source),
        width: MirWidth::Byte,
    }];
    let mut stats = MirPeepholeStats::default();

    let rewritten =
        fold_dead_private_scratch_stores(ops, RoutineId(0), &MirTerminator::Return, &mut stats);

    assert_eq!(rewritten.len(), 1);
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("ssa-lite-dead-scratch-stores")
    );
}

#[test]
fn ssa_lite_forwards_scratch_sources_into_byte_consumers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let sink = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(scratch.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Eq,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(scratch.clone()),
            width: MirWidth::Byte,
            signed: false,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(scratch.clone()),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(sink),
            src: MirValue::PointerCell(scratch),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert!(matches!(
        rewritten.get(2),
        Some(MirOp::Compare {
            right: MirValue::PointerCell(mem),
            ..
        }) if *mem == source
    ));
    assert!(matches!(
        rewritten.get(3),
        Some(MirOp::Binary {
            right: MirValue::PointerCell(mem),
            ..
        }) if *mem == source
    ));
    assert!(matches!(
        rewritten.get(4),
        Some(MirOp::Store {
            src: MirValue::PointerCell(mem),
            ..
        }) if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-consumer-forwards")
            .copied(),
        Some(3)
    );
}

#[test]
fn ssa_lite_forwards_constant_scratch_sources_into_byte_consumers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 7,
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(scratch.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Eq,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(scratch),
            width: MirWidth::Byte,
            signed: false,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert!(matches!(
        rewritten.get(2),
        Some(MirOp::Compare {
            right: MirValue::ConstU8(7),
            ..
        })
    ));
}

#[test]
fn ssa_lite_forwards_scratch_sources_into_register_moves() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let ops = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(source.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(scratch.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::X),
            src: MirValue::PointerCell(scratch),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert!(matches!(
        rewritten.get(2),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }) if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-consumer-forwards")
            .copied(),
        Some(1)
    );
}

#[test]
fn ssa_lite_forwards_constant_scratch_sources_into_register_moves() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 19,
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(scratch.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::PointerCell(scratch),
            width: MirWidth::Byte,
        },
    ];
    let mut stats = MirPeepholeStats::default();

    let rewritten = fold_ssa_lite_byte_loads(
        ops,
        RoutineId(0),
        &layout,
        &MirTerminator::Return,
        &mut stats,
    );

    assert!(matches!(
        rewritten.get(2),
        Some(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::Y),
            value: 19,
            width: MirWidth::Byte,
        })
    ));
}

#[test]
fn ssa_lite_forwards_byte_consumers_over_linear_edges() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let scratch = MirMem::Spill {
        id: MirSpillId(30),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(source.clone()),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(scratch.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "compare".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(scratch),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    let mut stats = MirPeepholeStats::default();

    fold_ssa_lite_single_predecessor_loads(&mut routine, &layout, &mut stats);

    assert!(matches!(
        routine.blocks[1].ops.first(),
        Some(MirOp::Compare {
            right: MirValue::PointerCell(mem),
            ..
        }) if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("ssa-lite-cross-block-forwards")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_classifier_accepts_forwardable_byte_values() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let local = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp = MirDef::VTemp(MirTempId(3));

    assert_eq!(
        classify_mir_copy_prop_byte_value(&MirValue::ConstU8(7), &layout),
        Some(MirCopyPropByteValue::ConstU8(7))
    );
    assert_eq!(
        classify_mir_copy_prop_byte_value(&MirValue::ConstU16(255), &layout),
        Some(MirCopyPropByteValue::ConstU8(255))
    );
    assert_eq!(
        classify_mir_copy_prop_byte_value(&MirValue::Def(temp.clone()), &layout),
        Some(MirCopyPropByteValue::Temp(temp))
    );
    assert_eq!(
        classify_mir_copy_prop_byte_value(&MirValue::PointerCell(local.clone()), &layout),
        Some(MirCopyPropByteValue::DirectMem(local))
    );
}

#[test]
fn mir_copy_prop_classifier_rejects_unsafe_or_non_byte_values() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);

    assert_eq!(
        classify_mir_copy_prop_byte_value(&MirValue::ConstU16(256), &layout),
        None
    );
    assert_eq!(
        classify_mir_copy_prop_byte_value(&MirValue::Def(MirDef::Reg(MirReg::A)), &layout),
        None
    );
    assert_eq!(
        classify_mir_copy_prop_byte_value(
            &MirValue::PointerCell(MirMem::Absolute(0xD01F)),
            &layout
        ),
        None
    );
    assert_eq!(
        classify_mir_copy_prop_byte_value(
            &MirValue::Word {
                lo: Box::new(MirValue::ConstU8(1)),
                hi: Box::new(MirValue::ConstU8(0)),
            },
            &layout
        ),
        None
    );
}

#[test]
fn ssa_lite_v2_observes_temp_alias_copy_prop_potential() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp = MirDef::VTemp(MirTempId(7));
    let stats = scan_ssa_lite_v2_observability(
        &[
            MirOp::Load {
                dst: temp.clone(),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(0))),
                src: MirValue::Def(temp),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
    );

    assert_eq!(stats.temp_aliases_learned, 1);
    assert_eq!(stats.replaceable_temp_uses, 1);
    assert_eq!(stats.copy_prop_candidates, 1);
}

#[test]
fn ssa_lite_v2_invalidates_accumulator_fact_for_boolean_temp_compare_only() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let compare = |dst| MirOp::Compare {
        dst,
        op: MirCompareOp::Ge,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(0x80),
        width: MirWidth::Byte,
        signed: false,
    };
    let load = MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::A),
        value: 0x42,
        width: MirWidth::Byte,
    };

    let boolean_stats = scan_ssa_lite_v2_observability(
        &[load.clone(), compare(MirCondDest::Temp(MirTempId(0)))],
        RoutineId(0),
        &layout,
    );
    let flags_stats =
        scan_ssa_lite_v2_observability(&[load, compare(MirCondDest::Flags)], RoutineId(0), &layout);

    assert_eq!(boolean_stats.facts_killed_by_unknown, 1);
    assert_eq!(flags_stats.facts_killed_by_unknown, 0);
}

#[test]
fn ssa_lite_v2_observes_memory_forward_potential_and_store_kills() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let scratch = MirMem::ZeroPage(MirZpSlot(0));
    let stats = scan_ssa_lite_v2_observability(
        &[
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(scratch.clone()),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(scratch.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(source),
                src: MirValue::ConstU8(3),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
    );

    assert_eq!(stats.mem_facts_learned, 2);
    assert_eq!(stats.replaceable_loads, 1);
    assert_eq!(stats.memory_forward_candidates, 1);
    assert!(stats.facts_killed_by_store > 0);
}

#[test]
fn ssa_lite_v2_observes_repeated_address_setup() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let value = MirValue::PointerCell(MirMem::Local {
        id: LocalId(1),
        offset: 0,
    });
    let op = MirOp::MaterializeAddress { consumer, value };
    let stats = scan_ssa_lite_v2_observability(&[op.clone(), op], RoutineId(0), &layout);

    assert_eq!(stats.address_facts_learned, 1);
    assert_eq!(stats.address_reuse_candidates, 1);
}

#[test]
fn ssa_lite_v2_replaces_address_fact_when_same_pointer_pair_changes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let address = |local| MirOp::MaterializeAddress {
        consumer,
        value: MirValue::PointerCell(MirMem::Local {
            id: LocalId(local),
            offset: 0,
        }),
    };
    let stats = scan_ssa_lite_v2_observability(
        &[address(1), address(2), address(1)],
        RoutineId(0),
        &layout,
    );

    assert_eq!(stats.address_facts_learned, 3);
    assert_eq!(stats.address_reuse_candidates, 0);
}

#[test]
fn ssa_lite_v2_invalidates_address_fact_when_source_memory_changes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let address = MirOp::MaterializeAddress {
        consumer,
        value: MirValue::PointerCell(source.clone()),
    };
    let stats = scan_ssa_lite_v2_observability(
        &[
            address.clone(),
            MirOp::Store {
                dst: MirAddr::Direct(source),
                src: MirValue::ConstU8(9),
                width: MirWidth::Byte,
            },
            address,
        ],
        RoutineId(0),
        &layout,
    );

    assert_eq!(stats.address_facts_learned, 2);
    assert_eq!(stats.address_reuse_candidates, 0);
}

#[test]
fn ssa_lite_v2_invalidates_address_fact_when_pointer_pair_is_overwritten() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let address = MirOp::MaterializeAddress {
        consumer,
        value: MirValue::PointerCell(MirMem::Local {
            id: LocalId(1),
            offset: 0,
        }),
    };
    let stats = scan_ssa_lite_v2_observability(
        &[
            address.clone(),
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
                src: MirValue::ConstU8(9),
                width: MirWidth::Byte,
            },
            address,
        ],
        RoutineId(0),
        &layout,
    );

    assert_eq!(stats.address_facts_learned, 2);
    assert_eq!(stats.address_reuse_candidates, 0);
}

#[test]
fn ssa_lite_v2_invalidates_address_fact_through_absolute_pointer_alias() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let address = MirOp::MaterializeAddress {
        consumer,
        value: MirValue::PointerCell(MirMem::Local {
            id: LocalId(1),
            offset: 0,
        }),
    };
    let stats = scan_ssa_lite_v2_observability(
        &[
            address.clone(),
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(u16::from(POINTER_SCRATCH_LO))),
                src: MirValue::ConstU8(9),
                width: MirWidth::Byte,
            },
            address,
        ],
        RoutineId(0),
        &layout,
    );

    assert_eq!(stats.address_facts_learned, 2);
    assert_eq!(stats.address_reuse_candidates, 0);
}

fn repeated_indexed_address_op() -> MirOp {
    let base = MirMem::Local {
        id: LocalId(2),
        offset: 0,
    };
    MirOp::MaterializeIndexedAddress {
        consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
        base: MirValue::Word {
            lo: Box::new(MirValue::StorageAddrByte {
                mem: base.clone(),
                byte: 0,
            }),
            hi: Box::new(MirValue::StorageAddrByte { mem: base, byte: 1 }),
        },
        index: MirValue::Word {
            lo: Box::new(MirValue::PointerCell(MirMem::Local {
                id: LocalId(1),
                offset: 0,
            })),
            hi: Box::new(MirValue::PointerCell(MirMem::Local {
                id: LocalId(1),
                offset: 1,
            })),
        },
        scale: 1,
    }
}

fn indexed_address_reuse_test_routine(mut middle: Vec<MirOp>, trailing: Vec<MirOp>) -> MirRoutine {
    let materialize = repeated_indexed_address_op();
    let mut ops = vec![
        materialize.clone(),
        MirOp::LoadIndirect {
            consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        },
    ];
    ops.append(&mut middle);
    ops.push(materialize);
    ops.extend(trailing);
    ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops,
        terminator: MirTerminator::Return,
    }])
}

#[test]
fn analyzed_ssa_lite_removes_exact_repeated_indexed_address() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut routine = indexed_address_reuse_test_routine(
        vec![MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA3))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }],
        vec![MirOp::LoadIndirect {
            consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
            dst: MirDef::Reg(MirReg::A),
            offset: 1,
        }],
    );

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut routine, |routine, context| {
            ssa_lite::discover_redundant_indexed_address_materializations(routine, context, &layout)
        })
        .expect("valid address-reuse rewrite");

    assert_eq!(result.applied, 1);
    assert_eq!(
        result
            .applied_by_stat
            .get("ssa-lite-redundant-indexed-address"),
        Some(&1)
    );
    assert_eq!(
        routine.blocks[0]
            .ops
            .iter()
            .filter(|op| matches!(op, MirOp::MaterializeIndexedAddress { .. }))
            .count(),
        1
    );
}

#[test]
fn analyzed_ssa_lite_invalidates_indexed_address_when_index_changes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let routine = indexed_address_reuse_test_routine(
        vec![MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(1),
                offset: 0,
            }),
            src: MirValue::ConstU8(7),
            width: MirWidth::Byte,
        }],
        vec![MirOp::LoadIndirect {
            consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
            dst: MirDef::Reg(MirReg::A),
            offset: 1,
        }],
    );
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(
        ssa_lite::discover_redundant_indexed_address_materializations(&routine, &context, &layout)
            .is_empty()
    );
}

#[test]
fn analyzed_ssa_lite_keeps_repeated_indexed_address_when_a_is_live() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let routine = indexed_address_reuse_test_routine(
        Vec::new(),
        vec![MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }],
    );
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(
        ssa_lite::discover_redundant_indexed_address_materializations(&routine, &context, &layout)
            .is_empty()
    );
    assert_eq!(
        context
            .take_blocked_sites()
            .iter()
            .map(|site| site.reason)
            .collect::<Vec<_>>(),
        vec!["register-live"]
    );
}

#[test]
fn analyzed_ssa_lite_does_not_reuse_scaled_y_address_state() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut materialize = repeated_indexed_address_op();
    let MirOp::MaterializeIndexedAddress {
        consumer, scale, ..
    } = &mut materialize
    else {
        unreachable!("test materialization")
    };
    *consumer = MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(POINTER_SCRATCH_LO),
    });
    *scale = 2;
    let routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![materialize.clone(), materialize],
        terminator: MirTerminator::Return,
    }]);
    let snapshot = PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial())
        .expect("valid post-home snapshot");
    let context = PostHomeRewriteContext::new(&snapshot);

    assert!(
        ssa_lite::discover_redundant_indexed_address_materializations(&routine, &context, &layout)
            .is_empty()
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_byte_compare() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(7));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: temp.clone(),
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Compare {
            left: MirValue::ConstU8(7),
            right: MirValue::ConstU8(0),
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_temp_into_byte_compare() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp = MirDef::VTemp(MirTempId(8));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::Load {
                dst: temp.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Compare {
            left: MirValue::PointerCell(mem),
            right: MirValue::ConstU8(0),
            ..
        } if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_temp_into_direct_byte_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let destination = MirMem::Local {
        id: LocalId(2),
        offset: 0,
    };
    let temp = MirDef::VTemp(MirTempId(79));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: temp.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(destination.clone()),
                src: MirValue::Def(temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::Store {
            dst: MirAddr::Direct(dst),
            src: MirValue::PointerCell(src),
            width: MirWidth::Byte,
        } if *dst == destination && *src == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_block_local_temp_alias_and_removes_transient_def() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirDef::VTemp(MirTempId(80));
    let alias = MirDef::VTemp(MirTempId(81));
    let destination = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: source.clone(),
                src: MirAddr::Direct(MirMem::Absolute(0xD01F)),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: alias.clone(),
                src: MirValue::Def(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(destination.clone()),
                src: MirValue::Def(alias),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 2);
    assert!(matches!(
        &ops[1],
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(def),
            width: MirWidth::Byte,
        } if *mem == destination && *def == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-temp-alias-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_invalidates_alias_when_source_temp_is_redefined() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirDef::VTemp(MirTempId(82));
    let alias = MirDef::VTemp(MirTempId(83));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::Load {
                dst: source.clone(),
                src: MirAddr::Direct(MirMem::Absolute(0xD01F)),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: alias.clone(),
                src: MirValue::Def(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: source,
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                }),
                src: MirValue::Def(alias.clone()),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[3],
        MirOp::Store {
            src: MirValue::Def(def),
            ..
        } if *def == alias
    ));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-temp-alias-uses")
    );
}

#[test]
fn mir_copy_prop_removes_dead_forwarded_direct_mem_temp_def() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp = MirDef::VTemp(MirTempId(8));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: temp.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::Compare {
            left: MirValue::PointerCell(mem),
            right: MirValue::ConstU8(0),
            ..
        } if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_keeps_temp_def_used_by_terminator() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(7));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![MirOp::LoadImm {
            dst: temp.clone(),
            value: 1,
            width: MirWidth::Byte,
        }],
        &MirTerminator::Branch {
            cond: MirCond::BoolValue(MirValue::Def(temp)),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        },
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(ops[0], MirOp::LoadImm { .. }));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-dead-temp-defs")
    );
}

#[test]
fn mir_copy_prop_keeps_full_temp_def_live_into_successor() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let id = MirTempId(7);
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::LoadImm {
                dst: MirDef::VTemp(id),
                value: 1,
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "compare".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTemp(id)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    let liveness = analyze_temp_liveness(&routine);
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator_and_live_out(
        routine.blocks[0].ops.clone(),
        &routine.blocks[0].terminator,
        liveness.live_out(0).expect("entry live-out"),
        routine.blocks[0].id,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(ops[0], MirOp::LoadImm { .. }));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-dead-temp-defs")
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-def-blocked-successor-live")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_observes_dead_forwarded_temp_byte_def_candidate() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp_byte = MirDef::VTempByte {
        id: MirTempId(9),
        byte: 0,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::LoadImm {
                dst: temp_byte.clone(),
                value: 3,
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp_byte),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::Compare {
            left: MirValue::ConstU8(3),
            right: MirValue::ConstU8(0),
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-load-imm-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-lane-safe-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-lane-safe-byte0-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-lane-safe-load-imm-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-load-imm-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_blocks_temp_byte_def_used_by_full_temp_terminator() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let id = MirTempId(9);
    let temp_byte = MirDef::VTempByte { id, byte: 0 };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![MirOp::LoadImm {
            dst: temp_byte,
            value: 3,
            width: MirWidth::Byte,
        }],
        &MirTerminator::Branch {
            cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        },
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(ops[0], MirOp::LoadImm { .. }));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-dead-temp-byte-def-candidates")
    );
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-dead-temp-byte-def-load-imm-candidates")
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-blocked-full-temp-live")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-blocked-byte0")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_blocks_temp_byte_def_with_exact_lane_use() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp_byte = MirDef::VTempByte {
        id: MirTempId(9),
        byte: 1,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::LoadImm {
                dst: temp_byte.clone(),
                value: 3,
                width: MirWidth::Byte,
            },
            MirOp::Barrier {
                effects: MirEffects::default(),
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp_byte),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 3);
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-blocked-exact-lane-live")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-blocked-byte1")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_removes_high_lane_when_whole_temp_has_byte_consumer() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let id = MirTempId(9);
    let lo = MirDef::VTempByte { id, byte: 0 };
    let hi = MirDef::VTempByte { id, byte: 1 };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 3,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi,
                value: 4,
                width: MirWidth::Byte,
            },
            MirOp::Barrier {
                effects: MirEffects::default(),
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(0))),
                src: MirValue::Def(MirDef::VTemp(id)),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 3);
    assert!(matches!(ops[0], MirOp::LoadImm { ref dst, .. } if dst == &lo));
    assert!(matches!(ops[1], MirOp::Barrier { .. }));
    assert!(matches!(ops[2], MirOp::Store { .. }));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-load-imm-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_removes_lane_safe_temp_byte_direct_load_def() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp_byte = MirDef::VTempByte {
        id: MirTempId(9),
        byte: 0,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: temp_byte.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp_byte),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::Compare {
            left: MirValue::PointerCell(mem),
            right: MirValue::ConstU8(0),
            ..
        } if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-load-direct-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_keeps_temp_byte_direct_load_def_live_into_successor() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let id = MirTempId(9);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Load {
                dst: MirDef::VTempByte { id, byte: 0 },
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "compare".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTempByte { id, byte: 0 }),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    let liveness = analyze_temp_liveness(&routine);
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator_and_live_out(
        routine.blocks[0].ops.clone(),
        &routine.blocks[0].terminator,
        liveness.live_out(0).expect("entry live-out"),
        routine.blocks[0].id,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(&ops[0], MirOp::Load { .. }));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-dead-temp-byte-load-direct-defs")
    );
}

#[test]
fn mir_copy_prop_removes_lane_safe_temp_byte_move_def() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirDef::VTempByte {
        id: MirTempId(8),
        byte: 0,
    };
    let dst = MirDef::VTempByte {
        id: MirTempId(9),
        byte: 0,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Move {
                dst,
                src: MirValue::Def(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(source),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(&ops[0], MirOp::Compare { .. }));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-move-candidates")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_removes_lane_safe_temp_byte_binary_def_without_carry_effects() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp_byte = MirDef::VTempByte {
        id: MirTempId(9),
        byte: 0,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst: temp_byte,
                left: MirValue::ConstU8(0xAA),
                right: MirValue::ConstU8(0x55),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::ConstU8(0),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(&ops[0], MirOp::Compare { .. }));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-binary-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-binary-lane-safe")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_keeps_lane_safe_temp_byte_binary_def_that_produces_carry() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp_byte = MirDef::VTempByte {
        id: MirTempId(9),
        byte: 0,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: temp_byte,
                left: MirValue::ConstU8(1),
                right: MirValue::ConstU8(2),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Produce,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::ConstU8(0),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 2);
    assert!(matches!(&ops[0], MirOp::Binary { .. }));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-binary-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-lane-safe-binary-candidates")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-binary-blocked-carry-out")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_binary_candidate_reason_prefers_successor_live() {
    let id = MirTempId(9);
    let op = MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: MirDef::VTempByte { id, byte: 0 },
        left: MirValue::ConstU8(1),
        right: MirValue::ConstU8(2),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::Clear),
        carry_out: MirCarryOut::Produce,
    };

    assert_eq!(
        temp_byte_binary_candidate_reason_for_test(&op, id, 0, true, true, false),
        "blocked-successor-live"
    );
}

#[test]
fn mir_copy_prop_binary_candidate_reason_reports_carry_blockers() {
    let id = MirTempId(9);
    let carry_out_op = MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: MirDef::VTempByte { id, byte: 0 },
        left: MirValue::ConstU8(1),
        right: MirValue::ConstU8(2),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::Clear),
        carry_out: MirCarryOut::Produce,
    };
    let carry_from_previous_op = MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: MirDef::VTempByte { id, byte: 1 },
        left: MirValue::ConstU8(1),
        right: MirValue::ConstU8(0),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::FromPrevious),
        carry_out: MirCarryOut::Ignore,
    };

    assert_eq!(
        temp_byte_binary_candidate_reason_for_test(&carry_out_op, id, 0, false, false, false),
        "blocked-carry-out"
    );
    assert_eq!(
        temp_byte_binary_candidate_reason_for_test(
            &carry_from_previous_op,
            id,
            1,
            false,
            false,
            false,
        ),
        "blocked-carry-from-previous"
    );
}

#[test]
fn mir_copy_prop_keeps_temp_byte_move_def_live_into_successor() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let id = MirTempId(9);
    let source = MirDef::VTempByte {
        id: MirTempId(8),
        byte: 0,
    };
    let routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Move {
                dst: MirDef::VTempByte { id, byte: 0 },
                src: MirValue::Def(source),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "compare".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTempByte { id, byte: 0 }),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    let liveness = analyze_temp_liveness(&routine);
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator_and_live_out(
        routine.blocks[0].ops.clone(),
        &routine.blocks[0].terminator,
        liveness.live_out(0).expect("entry live-out"),
        routine.blocks[0].id,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(&ops[0], MirOp::Move { .. }));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-byte-def-blocked-successor-live")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_keeps_temp_byte_direct_load_def_with_exact_lane_use() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp_byte = MirDef::VTempByte {
        id: MirTempId(9),
        byte: 0,
    };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: temp_byte.clone(),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            },
            MirOp::Barrier {
                effects: MirEffects::default(),
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp_byte),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 3);
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-dead-temp-byte-load-direct-defs")
    );
}

#[test]
fn mir_copy_prop_keeps_temp_byte_direct_load_def_with_full_temp_terminator_use() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let id = MirTempId(9);
    let temp_byte = MirDef::VTempByte { id, byte: 0 };
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![MirOp::Load {
            dst: temp_byte,
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(1),
                offset: 0,
            }),
            width: MirWidth::Byte,
        }],
        &MirTerminator::Branch {
            cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(id))),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        },
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-dead-temp-byte-load-direct-defs")
    );
}

#[test]
fn mir_copy_prop_const_compare_stops_at_barrier() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(7));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: temp.clone(),
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::Barrier {
                effects: MirEffects::default(),
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(temp.clone()),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Compare {
            left: MirValue::Def(def),
            right: MirValue::ConstU8(0),
            ..
        } if *def == temp
    ));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-const-uses")
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_byte_store_src() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirDef::VTemp(MirTempId(8));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: temp.clone(),
                value: 9,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(0))),
                src: MirValue::Def(temp),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Store {
            src: MirValue::ConstU8(9),
            width: MirWidth::Byte,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_through_byte_move() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let first = MirDef::VTemp(MirTempId(9));
    let second = MirDef::VTemp(MirTempId(10));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: first.clone(),
                value: 5,
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: second.clone(),
                src: MirValue::Def(first),
                width: MirWidth::Byte,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(second),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Move {
            src: MirValue::ConstU8(5),
            width: MirWidth::Byte,
            ..
        }
    ));
    assert!(matches!(
        &ops[2],
        MirOp::Compare {
            left: MirValue::ConstU8(5),
            right: MirValue::ConstU8(0),
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(2)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_temp_into_register_move_and_removes_home() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp = MirDef::VTemp(MirTempId(86));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: temp.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(temp),
                width: MirWidth::Byte,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
        } if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_keeps_captured_register_move_across_call_barrier() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let temp = MirDef::VTemp(MirTempId(87));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::Load {
                dst: temp.clone(),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: None,
                effects: MirEffects::default(),
            },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(temp.clone()),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(def),
            width: MirWidth::Byte,
        } if *def == temp
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        None
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_extend_src() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src = MirDef::VTemp(MirTempId(11));
    let dst = MirDef::VTemp(MirTempId(12));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: src.clone(),
                value: 0x7F,
                width: MirWidth::Byte,
            },
            MirOp::Extend {
                dst,
                src: MirValue::Def(src),
                from_width: MirWidth::Byte,
                to_width: MirWidth::Word,
                signed: false,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Extend {
            src: MirValue::ConstU8(0x7F),
            from_width: MirWidth::Byte,
            to_width: MirWidth::Word,
            signed: false,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_bytes_into_truncate_src() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirDef::VTempByte {
        id: MirTempId(13),
        byte: 0,
    };
    let hi = MirDef::VTempByte {
        id: MirTempId(13),
        byte: 1,
    };
    let dst = MirDef::VTemp(MirTempId(14));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 0x34,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi.clone(),
                value: 0x12,
                width: MirWidth::Byte,
            },
            MirOp::Truncate {
                dst,
                src: MirValue::Word {
                    lo: Box::new(MirValue::Def(lo)),
                    hi: Box::new(MirValue::Def(hi)),
                },
                from_width: MirWidth::Word,
                to_width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Truncate {
            src: MirValue::Word { lo, hi },
            from_width: MirWidth::Word,
            to_width: MirWidth::Byte,
            ..
        } if **lo == MirValue::ConstU8(0x34) && **hi == MirValue::ConstU8(0x12)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(2)
    );
}

#[test]
fn temp_materialization_lowers_word_truncate_to_byte_spill() {
    let src = MirTempId(13);
    let dst = MirTempId(14);
    let mut spills = Vec::new();
    let ops = materialize_temp_ops_with_routine_widths(
        vec![MirOp::Truncate {
            dst: MirDef::VTemp(dst),
            src: MirValue::Def(MirDef::VTemp(src)),
            from_width: MirWidth::Word,
            to_width: MirWidth::Byte,
        }],
        &mut spills,
        &BTreeMap::from([(src, MirWidth::Word), (dst, MirWidth::Byte)]),
    );

    assert_eq!(spills, vec![MirSpillId(28), MirSpillId(26)]);
    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Spill {
                    id: MirSpillId(26),
                    offset: 0,
                }),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Spill {
                    id: MirSpillId(28),
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }
        ]
    ));
}

#[test]
fn mir_copy_prop_forwards_const_temps_into_byte_binary() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let left = MirDef::VTemp(MirTempId(11));
    let right = MirDef::VTemp(MirTempId(12));
    let dst = MirDef::VTemp(MirTempId(13));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: left.clone(),
                value: 2,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: right.clone(),
                value: 3,
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst,
                left: MirValue::Def(left),
                right: MirValue::Def(right),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Binary {
            left: MirValue::ConstU8(2),
            right: MirValue::ConstU8(3),
            width: MirWidth::Byte,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(2)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_left_temp_into_byte_binary() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let left_mem = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let left = MirDef::VTemp(MirTempId(11));
    let dst = MirDef::VTemp(MirTempId(13));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::Load {
                dst: left.clone(),
                src: MirAddr::Direct(left_mem.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Xor,
                dst,
                left: MirValue::Def(left),
                right: MirValue::ConstU8(0x0F),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Binary {
            left: MirValue::PointerCell(left),
            right: MirValue::ConstU8(0x0F),
            width: MirWidth::Byte,
            ..
        } if *left == left_mem
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_keeps_direct_mem_binary_temp_after_pointer_scratch_setup() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO));
    let temp = MirDef::VTemp(MirTempId(11));
    let dst = MirDef::VTemp(MirTempId(12));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::Load {
                dst: temp.clone(),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            },
            MirOp::MaterializeAddress {
                consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                value: MirValue::ConstU16(0x4000),
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst,
                left: MirValue::ConstU8(1),
                right: MirValue::Def(temp.clone()),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::Clear),
                carry_out: MirCarryOut::Ignore,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Binary {
            right: MirValue::Def(def),
            width: MirWidth::Byte,
            ..
        } if *def == temp
    ));
    assert!(
        !stats
            .aggregate_counts()
            .contains_key("mir-copy-prop-const-uses")
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_byte_unary() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src = MirDef::VTemp(MirTempId(14));
    let dst = MirDef::VTemp(MirTempId(15));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: src.clone(),
                value: 0x0F,
                width: MirWidth::Byte,
            },
            MirOp::Unary {
                op: MirUnaryOp::BitNot,
                dst,
                src: MirValue::Def(src),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Unary {
            src: MirValue::ConstU8(0x0F),
            width: MirWidth::Byte,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_temp_into_byte_unary() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let src = MirDef::VTemp(MirTempId(14));
    let dst = MirDef::VTemp(MirTempId(15));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::Load {
                dst: src.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Unary {
                op: MirUnaryOp::BitNot,
                dst,
                src: MirValue::Def(src),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Unary {
            src: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
            ..
        } if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_byte_to_word_mem_update() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let value = MirDef::VTemp(MirTempId(16));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: value.clone(),
                value: 4,
                width: MirWidth::Byte,
            },
            MirOp::AddByteToWordMem {
                low: crate::mir6502::MirWordLowInput::Memory,
                mem: MirMem::ZeroPage(MirZpSlot(1)),
                value: MirValue::Def(value),
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::AddByteToWordMem {
            value: MirValue::ConstU8(4),
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_indirect_store_src() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let src = MirDef::VTemp(MirTempId(17));
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(2)));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: src.clone(),
                value: 6,
                width: MirWidth::Byte,
            },
            MirOp::StoreIndirect {
                consumer,
                src: MirValue::Def(src),
                offset: 0,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::StoreIndirect {
            src: MirValue::ConstU8(6),
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_address_advance_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let index = MirDef::VTemp(MirTempId(18));
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(3)));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: index.clone(),
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::AdvanceAddress {
                consumer,
                index: MirValue::Def(index),
                scale: 1,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::AdvanceAddress {
            index: MirValue::ConstU8(7),
            scale: 1,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_temp_into_address_advance_and_removes_home() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let index = MirDef::VTemp(MirTempId(90));
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(3)));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: index.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::AdvanceAddress {
                consumer,
                index: MirValue::Def(index),
                scale: 3,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::AdvanceAddress {
            index: MirValue::PointerCell(mem),
            scale: 3,
            ..
        } if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_indexed_address_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let index = MirDef::VTemp(MirTempId(19));
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(4)));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: index.clone(),
                value: 8,
                width: MirWidth::Byte,
            },
            MirOp::MaterializeIndexedAddress {
                consumer,
                base: MirValue::ConstU16(0x4000),
                index: MirValue::Def(index),
                scale: 1,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::MaterializeIndexedAddress {
            index: MirValue::ConstU8(8),
            scale: 1,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_temp_into_indexed_address_and_removes_home() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let index = MirDef::VTemp(MirTempId(88));
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(4)));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: index.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::MaterializeIndexedAddress {
                consumer,
                base: MirValue::ConstU16(0x4000),
                index: MirValue::Def(index),
                scale: 2,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::MaterializeIndexedAddress {
            index: MirValue::PointerCell(mem),
            scale: 2,
            ..
        } if *mem == source
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_stages_index_before_overwriting_same_fixed_zp_pointer() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::FixedZeroPage(MirFixedZpSlot(0x80));
    let index = MirDef::VTemp(MirTempId(89));
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0x80),
    });
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: index.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::MaterializeIndexedAddress {
                consumer,
                base: MirValue::ConstU16(0x4000),
                index: MirValue::Def(index),
                scale: 1,
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );
    let mut spills = Vec::new();
    let ops = materialize_temp_ops(ops, &mut spills);

    assert!(spills.is_empty());
    assert!(matches!(
        ops.as_slice(),
        [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            },
            MirOp::MaterializeIndexedAddress {
                consumer: staged_consumer,
                index: MirValue::Def(MirDef::Reg(MirReg::A)),
                scale: 1,
                ..
            }
        ] if *mem == source && *staged_consumer == consumer
    ));
}

#[test]
fn temp_materialization_reuses_stable_exact_address_and_preserves_a() {
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let pointer = MirMem::Local {
        id: LocalId(90),
        offset: 0,
    };
    let address = MirOp::MaterializeAddress {
        consumer,
        value: pointer_value_from_mem(&pointer),
    };
    let mut spills = Vec::new();

    let (ops, reuses) = materialize_temp_ops_with_routine_widths_and_address_reuse(
        vec![
            address.clone(),
            MirOp::LoadIndirect {
                consumer,
                dst: MirDef::Reg(MirReg::A),
                offset: 3,
            },
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0x55,
                width: MirWidth::Byte,
            },
            address,
        ],
        &mut spills,
        &BTreeMap::new(),
    );

    assert_eq!(reuses, 1);
    assert_eq!(
        ops.iter()
            .filter(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(_)),
                        ..
                    }
                )
            })
            .count(),
        2
    );
    assert!(matches!(
        ops.last(),
        Some(MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Local { id, offset: 1 }),
            width: MirWidth::Byte,
        }) if *id == LocalId(90)
    ));
}

#[test]
fn temp_materialization_invalidates_exact_address_after_indirect_store() {
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let address = MirOp::MaterializeAddress {
        consumer,
        value: pointer_value_from_mem(&MirMem::Param {
            id: ParamId(0),
            offset: 0,
        }),
    };
    let mut spills = Vec::new();

    let (ops, reuses) = materialize_temp_ops_with_routine_widths_and_address_reuse(
        vec![
            address.clone(),
            MirOp::StoreIndirect {
                consumer,
                src: MirValue::ConstU8(7),
                offset: 0,
            },
            address,
        ],
        &mut spills,
        &BTreeMap::new(),
    );

    assert_eq!(reuses, 0);
    assert_eq!(
        ops.iter()
            .filter(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(_)),
                        ..
                    }
                )
            })
            .count(),
        4
    );
}

#[test]
fn temp_materialization_does_not_reuse_absolute_pointer_source() {
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let address = MirOp::MaterializeAddress {
        consumer,
        value: pointer_value_from_mem(&MirMem::Absolute(0xD000)),
    };
    let mut spills = Vec::new();

    let (_ops, reuses) = materialize_temp_ops_with_routine_widths_and_address_reuse(
        vec![address.clone(), address],
        &mut spills,
        &BTreeMap::new(),
    );

    assert_eq!(reuses, 0);
}

#[test]
fn temp_materialization_retains_routine_wide_word_index_width() {
    let index = MirTempId(35);
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(POINTER_SCRATCH_LO),
    });
    let mut spills = Vec::new();
    let ops = materialize_temp_ops_with_routine_widths(
        vec![MirOp::MaterializeIndexedAddress {
            consumer,
            base: MirValue::ConstU16(0x4000),
            index: MirValue::Def(MirDef::VTemp(index)),
            scale: 1,
        }],
        &mut spills,
        &BTreeMap::from([(index, MirWidth::Word)]),
    );

    assert_eq!(spills, vec![MirSpillId(70), MirSpillId(71)]);
    assert!(matches!(
        ops.as_slice(),
        [MirOp::MaterializeIndexedAddress {
            index: MirValue::Word { lo, hi },
            ..
        }] if matches!(
            (lo.as_ref(), hi.as_ref()),
            (
                MirValue::PointerCell(MirMem::Spill { id: MirSpillId(70), offset: 0 }),
                MirValue::PointerCell(MirMem::Spill { id: MirSpillId(71), offset: 0 })
            )
        )
    ));
}

fn hot_induction_address_routine(with_barrier: bool) -> MirRoutine {
    let pair = MirValue::Word {
        lo: Box::new(MirValue::PointerCell(MirMem::Spill {
            id: MirSpillId(0),
            offset: 0,
        })),
        hi: Box::new(MirValue::PointerCell(MirMem::Spill {
            id: MirSpillId(1),
            offset: 0,
        })),
    };
    let mut loop_ops = vec![MirOp::MaterializeIndexedAddress {
        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(POINTER_SCRATCH_LO),
        }),
        base: MirValue::ConstU16(0x4000),
        index: pair,
        scale: 1,
    }];
    if with_barrier {
        loop_ops.push(MirOp::Barrier {
            effects: MirEffects {
                opaque: true,
                ..MirEffects::default()
            },
        });
    }
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "hot_index".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            spills: vec![MirSpillId(0), MirSpillId(1)],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: vec![
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::Spill {
                            id: MirSpillId(0),
                            offset: 0,
                        }),
                        src: MirValue::ConstU8(0),
                        width: MirWidth::Byte,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::Spill {
                            id: MirSpillId(1),
                            offset: 0,
                        }),
                        src: MirValue::ConstU8(0),
                        width: MirWidth::Byte,
                    },
                ],
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            },
            MirBlock {
                id: MirBlockId(1),
                label: "loop".to_string(),
                params: Vec::new(),
                ops: loop_ops,
                terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            },
        ],
        effects: MirEffects::default(),
    }
}

#[test]
fn loop_carried_word_index_uses_a_private_zero_page_pair() {
    let mut routine = hot_induction_address_routine(false);

    let remap = lower_hot_induction_address_spills_to_zero_page(&mut routine, &[]);

    assert_eq!(
        remap,
        BTreeMap::from([(MirSpillId(0), MirZpSlot(0)), (MirSpillId(1), MirZpSlot(1)),])
    );
    assert!(routine.frame.spills.is_empty());
    assert!(matches!(
        &routine.blocks[1].ops[0],
        MirOp::MaterializeIndexedAddress {
            index: MirValue::Word { lo, hi },
            ..
        } if matches!(
            (lo.as_ref(), hi.as_ref()),
            (
                MirValue::PointerCell(MirMem::ZeroPage(MirZpSlot(0))),
                MirValue::PointerCell(MirMem::ZeroPage(MirZpSlot(1)))
            )
        )
    ));
}

#[test]
fn loop_carried_word_index_crossing_an_opaque_barrier_stays_in_ram() {
    let mut routine = hot_induction_address_routine(true);

    let remap = lower_hot_induction_address_spills_to_zero_page(&mut routine, &[]);

    assert!(remap.is_empty());
    assert_eq!(routine.frame.spills, vec![MirSpillId(0), MirSpillId(1)]);
}

#[test]
fn mir_copy_prop_forwards_const_temp_bytes_into_indexed_address_base() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirDef::VTempByte {
        id: MirTempId(20),
        byte: 0,
    };
    let hi = MirDef::VTempByte {
        id: MirTempId(20),
        byte: 1,
    };
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(5)));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 0x78,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi.clone(),
                value: 0x56,
                width: MirWidth::Byte,
            },
            MirOp::MaterializeIndexedAddress {
                consumer,
                base: MirValue::Word {
                    lo: Box::new(MirValue::Def(lo)),
                    hi: Box::new(MirValue::Def(hi)),
                },
                index: MirValue::ConstU8(2),
                scale: 1,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::MaterializeIndexedAddress {
            base: MirValue::Word { lo, hi },
            index: MirValue::ConstU8(2),
            ..
        } if **lo == MirValue::ConstU8(0x78) && **hi == MirValue::ConstU8(0x56)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(2)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_pointer_index_load() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let index = MirDef::VTemp(MirTempId(21));
    let dst = MirDef::VTemp(MirTempId(22));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: index.clone(),
                value: 3,
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst,
                src: MirAddr::PointerIndex {
                    ptr: MirMem::ZeroPage(MirZpSlot(6)),
                    index: MirValue::Def(index),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Load {
            src: MirAddr::PointerIndex {
                index: MirValue::ConstU8(3),
                elem_size: 1,
                offset: 0,
                ..
            },
            width: MirWidth::Byte,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_computed_index_load() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let index = MirDef::VTemp(MirTempId(23));
    let dst = MirDef::VTemp(MirTempId(24));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: index.clone(),
                value: 5,
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst,
                src: MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x4000),
                    index: MirValue::Def(index),
                    elem_size: 2,
                    offset: 1,
                },
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Load {
            src: MirAddr::ComputedIndex {
                base: MirValue::ConstU16(0x4000),
                index: MirValue::ConstU8(5),
                elem_size: 2,
                offset: 1,
            },
            width: MirWidth::Byte,
            ..
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_bytes_into_computed_index_load_base() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirDef::VTempByte {
        id: MirTempId(25),
        byte: 0,
    };
    let hi = MirDef::VTempByte {
        id: MirTempId(25),
        byte: 1,
    };
    let index = MirDef::VTemp(MirTempId(26));
    let dst = MirDef::VTemp(MirTempId(27));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 0x00,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi.clone(),
                value: 0x42,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: index.clone(),
                value: 5,
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst,
                src: MirAddr::ComputedIndex {
                    base: MirValue::Word {
                        lo: Box::new(MirValue::Def(lo)),
                        hi: Box::new(MirValue::Def(hi)),
                    },
                    index: MirValue::Def(index),
                    elem_size: 2,
                    offset: 1,
                },
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[3],
        MirOp::Load {
            src: MirAddr::ComputedIndex {
                base: MirValue::Word { lo, hi },
                index: MirValue::ConstU8(5),
                elem_size: 2,
                offset: 1,
            },
            width: MirWidth::Byte,
            ..
        } if **lo == MirValue::ConstU8(0x00) && **hi == MirValue::ConstU8(0x42)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(3)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_bytes_into_deref_load_pointer() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirDef::VTempByte {
        id: MirTempId(28),
        byte: 0,
    };
    let hi = MirDef::VTempByte {
        id: MirTempId(28),
        byte: 1,
    };
    let dst = MirDef::VTemp(MirTempId(29));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 0x34,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi.clone(),
                value: 0x12,
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst,
                src: MirAddr::Deref {
                    ptr: MirValue::Word {
                        lo: Box::new(MirValue::Def(lo)),
                        hi: Box::new(MirValue::Def(hi)),
                    },
                    offset: 2,
                },
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Load {
            src: MirAddr::Deref {
                ptr: MirValue::Word { lo, hi },
                offset: 2,
            },
            width: MirWidth::Byte,
            ..
        } if **lo == MirValue::ConstU8(0x34) && **hi == MirValue::ConstU8(0x12)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(2)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temps_into_deref_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirDef::VTempByte {
        id: MirTempId(30),
        byte: 0,
    };
    let hi = MirDef::VTempByte {
        id: MirTempId(30),
        byte: 1,
    };
    let src = MirDef::VTemp(MirTempId(31));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 0x78,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi.clone(),
                value: 0x56,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: src.clone(),
                value: 0x9A,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Deref {
                    ptr: MirValue::Word {
                        lo: Box::new(MirValue::Def(lo)),
                        hi: Box::new(MirValue::Def(hi)),
                    },
                    offset: 3,
                },
                src: MirValue::Def(src),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[3],
        MirOp::Store {
            dst: MirAddr::Deref {
                ptr: MirValue::Word { lo, hi },
                offset: 3,
            },
            src: MirValue::ConstU8(0x9A),
            width: MirWidth::Byte,
        } if **lo == MirValue::ConstU8(0x78) && **hi == MirValue::ConstU8(0x56)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(3)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temps_into_computed_index_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirDef::VTempByte {
        id: MirTempId(25),
        byte: 0,
    };
    let hi = MirDef::VTempByte {
        id: MirTempId(25),
        byte: 1,
    };
    let index = MirDef::VTemp(MirTempId(26));
    let src = MirDef::VTemp(MirTempId(27));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 0x00,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi.clone(),
                value: 0x41,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: index.clone(),
                value: 6,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: src.clone(),
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: MirValue::Word {
                        lo: Box::new(MirValue::Def(lo)),
                        hi: Box::new(MirValue::Def(hi)),
                    },
                    index: MirValue::Def(index),
                    elem_size: 2,
                    offset: 1,
                },
                src: MirValue::Def(src.clone()),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[4],
        MirOp::Store {
            dst: MirAddr::ComputedIndex {
                base: MirValue::Word { lo, hi },
                index: MirValue::ConstU8(6),
                elem_size: 2,
                offset: 1,
            },
            src: MirValue::ConstU8(7),
            width: MirWidth::Byte,
        } if **lo == MirValue::ConstU8(0x00) && **hi == MirValue::ConstU8(0x41)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(4)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_pointer_index_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let index = MirDef::VTemp(MirTempId(23));
    let src = MirDef::VTemp(MirTempId(24));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: index.clone(),
                value: 4,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: src.clone(),
                value: 5,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::PointerIndex {
                    ptr: MirMem::ZeroPage(MirZpSlot(7)),
                    index: MirValue::Def(index),
                    elem_size: 1,
                    offset: 0,
                },
                src: MirValue::Def(src.clone()),
                width: MirWidth::Byte,
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Store {
            dst: MirAddr::PointerIndex {
                index: MirValue::ConstU8(4),
                elem_size: 1,
                offset: 0,
                ..
            },
            src: MirValue::ConstU8(5),
            width: MirWidth::Byte,
        }
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(2)
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_into_byte_call_arg() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let arg_temp = MirDef::VTemp(MirTempId(20));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: arg_temp.clone(),
                value: 0x2A,
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: vec![MirArgHome::Reg(MirReg::A)],
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: vec![MirCallArg {
                    value: MirValue::Def(arg_temp),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }],
                result: None,
                effects: MirEffects::default(),
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[1],
        MirOp::Call {
            args,
            ..
        } if matches!(args.as_slice(), [MirCallArg {
            value: MirValue::ConstU8(0x2A),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::A),
        }])
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_forwards_direct_mem_temp_into_byte_call_arg_and_removes_home() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let arg_temp = MirDef::VTemp(MirTempId(84));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses_with_terminator(
        vec![
            MirOp::Load {
                dst: arg_temp.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: vec![MirArgHome::Reg(MirReg::A)],
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: vec![MirCallArg {
                    value: MirValue::Def(arg_temp),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }],
                result: None,
                effects: MirEffects::default(),
            },
        ],
        &MirTerminator::Return,
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        MirOp::Call {
            args,
            ..
        } if matches!(args.as_slice(), [MirCallArg {
            value: MirValue::PointerCell(mem),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::A),
        }] if *mem == source)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        Some(1)
    );
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-dead-temp-defs")
            .copied(),
        Some(1)
    );
}

#[test]
fn mir_copy_prop_keeps_captured_call_arg_after_source_memory_changes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(1),
        offset: 0,
    };
    let arg_temp = MirDef::VTemp(MirTempId(85));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::Load {
                dst: arg_temp.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(source),
                src: MirValue::ConstU8(7),
                width: MirWidth::Byte,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: vec![MirArgHome::Reg(MirReg::A)],
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: vec![MirCallArg {
                    value: MirValue::Def(arg_temp.clone()),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }],
                result: None,
                effects: MirEffects::default(),
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::Call {
            args,
            ..
        } if matches!(args.as_slice(), [MirCallArg {
            value: MirValue::Def(value),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::A),
        }] if *value == arg_temp)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-direct-mem-uses")
            .copied(),
        None
    );
}

#[test]
fn mir_copy_prop_forwards_const_temp_bytes_into_materialize_address_word() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let lo = MirDef::VTempByte {
        id: MirTempId(21),
        byte: 0,
    };
    let hi = MirDef::VTempByte {
        id: MirTempId(21),
        byte: 1,
    };
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Virtual(MirZpSlot(5)));
    let mut stats = MirPeepholeStats::default();

    let ops = fold_mir_copy_prop_const_uses(
        vec![
            MirOp::LoadImm {
                dst: lo.clone(),
                value: 0x34,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: hi.clone(),
                value: 0x12,
                width: MirWidth::Byte,
            },
            MirOp::MaterializeAddress {
                consumer,
                value: MirValue::Word {
                    lo: Box::new(MirValue::Def(lo)),
                    hi: Box::new(MirValue::Def(hi)),
                },
            },
        ],
        RoutineId(0),
        &layout,
        &mut stats,
    );

    assert!(matches!(
        &ops[2],
        MirOp::MaterializeAddress {
            value: MirValue::Word { lo, hi },
            ..
        } if **lo == MirValue::ConstU8(0x34) && **hi == MirValue::ConstU8(0x12)
    ));
    assert_eq!(
        stats
            .aggregate_counts()
            .get("mir-copy-prop-const-uses")
            .copied(),
        Some(2)
    );
}

#[test]
fn pre_home_fixed_point_removes_newly_dead_producer_on_second_change_round() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let source_temp = MirTempId(0);
    let dead_temp = MirTempId(1);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(source_temp),
                src: MirAddr::Direct(source),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::VTempByte {
                    id: dead_temp,
                    byte: 0,
                },
                left: MirValue::Def(MirDef::VTemp(source_temp)),
                right: MirValue::ConstU8(1),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: source_temp }, MirTemp { id: dead_temp }];
    let mut stats = MirPeepholeStats::default();

    let result = run_pre_home_cleanup_fixed_point(&mut routine, &layout, &mut stats);

    assert!(routine.blocks[0].ops.is_empty());
    assert_eq!(result.change_rounds, 2);
    assert_eq!(result.rounds, 3);
    assert_eq!(result.removed_ops, 2);
    assert!(result.converged);
    assert_eq!(
        routine.temps,
        vec![MirTemp { id: source_temp }, MirTemp { id: dead_temp }]
    );
}

#[test]
fn pre_materialization_forwards_whole_storage_address_into_indexed_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let address_temp = MirTempId(0);
    let target = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::LeaAddr {
                dst: MirDef::VTemp(address_temp),
                target: target.clone(),
                width: MirWidth::Word,
            },
            MirOp::Store {
                dst: MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(address_temp)),
                    index: MirValue::ConstU8(3),
                    elem_size: 2,
                    offset: 0,
                },
                src: MirValue::ConstU16(0x1234),
                width: MirWidth::Word,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: address_temp }];

    cleanup_pre_materialization_temp_artifacts(&mut routine, &layout);

    assert_eq!(routine.blocks[0].ops.len(), 1);
    assert!(matches!(
        &routine.blocks[0].ops[0],
        MirOp::Store {
            dst: MirAddr::ComputedIndex { base, .. },
            ..
        } if *base == storage_address_value(&target)
    ));
}

#[test]
fn pre_materialization_does_not_forward_storage_address_into_arithmetic() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let address_temp = MirTempId(0);
    let result_temp = MirTempId(1);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::LeaAddr {
                dst: MirDef::VTemp(address_temp),
                target: MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                },
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::VTemp(result_temp),
                left: MirValue::Def(MirDef::VTemp(address_temp)),
                right: MirValue::ConstU16(2),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::VTemp(result_temp)),
                width: MirWidth::Word,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: address_temp }, MirTemp { id: result_temp }];

    cleanup_pre_materialization_temp_artifacts(&mut routine, &layout);

    assert!(routine.blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::LeaAddr {
            dst: MirDef::VTemp(id),
            ..
        } if *id == address_temp
    )));
    assert!(routine.blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            left: MirValue::Def(MirDef::VTemp(id)),
            ..
        } if *id == address_temp
    )));
}

#[test]
fn pre_materialization_rematerializes_private_load_after_safe_known_call() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source_temp = MirTempId(0);
    let result_temp = MirTempId(1);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(source_temp),
                src: MirAddr::Direct(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                }),
                width: MirWidth::Word,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: None,
                effects: MirEffects::default(),
            },
            MirOp::Binary {
                op: MirBinaryOp::Mul,
                dst: MirDef::VTemp(result_temp),
                left: MirValue::Def(MirDef::VTemp(source_temp)),
                right: MirValue::ConstU16(3),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Global {
                    id: SymbolId(0),
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::VTemp(result_temp)),
                width: MirWidth::Word,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: source_temp }, MirTemp { id: result_temp }];

    cleanup_pre_materialization_temp_artifacts(&mut routine, &layout);

    let ops = &routine.blocks[0].ops;
    assert!(matches!(ops[0], MirOp::Call { .. }));
    assert!(matches!(
        ops[1],
        MirOp::Load {
            src: MirAddr::Direct(MirMem::Param { .. }),
            ..
        }
    ));
    let once = ops.clone();
    cleanup_pre_materialization_temp_artifacts(&mut routine, &layout);
    assert_eq!(routine.blocks[0].ops, once);
}

#[test]
fn pre_materialization_rematerializes_private_load_after_audited_fpp_call() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let source_temp = MirTempId(0);
    let effects = MirAtariFppService::Multiply.effects();
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::AtariFpp(MirAtariFppService::Multiply),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: effects.clobbers,
            preserves: effects.preserves,
        },
        args: Vec::new(),
        result: None,
        effects,
    };
    assert!(!op_may_write_mem(&call, &source));
    assert!(!op_may_write_mem(
        &call,
        &MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))
    ));
    assert!(op_may_write_mem(
        &call,
        &MirMem::FixedZeroPage(MirFixedZpSlot(0xD4))
    ));

    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(source_temp),
                src: MirAddr::Direct(source),
                width: MirWidth::Word,
            },
            call,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::VTemp(source_temp)),
                width: MirWidth::Word,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: source_temp }];

    cleanup_pre_materialization_temp_artifacts(&mut routine, &layout);

    assert!(matches!(
        routine.blocks[0].ops.as_slice(),
        [
            MirOp::Call {
                target: MirCallTarget::AtariFpp(MirAtariFppService::Multiply),
                ..
            },
            MirOp::Load {
                src: MirAddr::Direct(MirMem::Param { .. }),
                ..
            },
            MirOp::Store { .. }
        ]
    ));
}

#[test]
fn pre_materialization_keeps_private_load_before_unknown_call_write() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let source_temp = MirTempId(0);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(source_temp),
                src: MirAddr::Direct(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                width: MirWidth::Word,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: None,
                effects: MirEffects {
                    memory_writes: MirMemoryEffect::Unknown,
                    ..MirEffects::default()
                },
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Global {
                    id: SymbolId(0),
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::VTemp(source_temp)),
                width: MirWidth::Word,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: source_temp }];

    cleanup_pre_materialization_temp_artifacts(&mut routine, &layout);

    assert!(matches!(
        routine.blocks[0].ops[0],
        MirOp::Load {
            src: MirAddr::Direct(MirMem::Local { .. }),
            ..
        }
    ));
    assert!(matches!(routine.blocks[0].ops[1], MirOp::Call { .. }));
}

#[test]
fn return_slot_word_result_forwards_to_repeated_next_call_args() {
    let temp = MirTempId(0);
    let value = MirValue::Def(MirDef::VTemp(temp));
    let first = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: Some(MirResultHome::ReturnSlot { offset: 0 }),
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: Some(MirCallResult {
            dst: MirDef::VTemp(temp),
            width: MirWidth::Word,
            home: MirResultHome::ReturnSlot { offset: 0 },
        }),
        effects: MirEffects::default(),
    };
    let second = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(2)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: vec![
                MirArgHome::BytePair {
                    lo: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA0))),
                    hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA1))),
                },
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
            ],
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: vec![
            MirCallArg {
                value: value.clone(),
                width: MirWidth::Word,
                home: MirArgHome::BytePair {
                    lo: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA0))),
                    hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA1))),
                },
            },
            MirCallArg {
                value,
                width: MirWidth::Word,
                home: MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
            },
        ],
        result: None,
        effects: MirEffects::default(),
    };

    let (ops, stats) =
        forward_return_slot_call_result_args(vec![first, second], &MirTerminator::Return);

    assert_eq!(stats.candidates, 1);
    assert_eq!(stats.forwarded, 1);
    assert_eq!(stats.blocked_home_overlap, 0);
    assert!(matches!(&ops[0], MirOp::Call { result: None, .. }));
    let expected = pointer_value_from_mem(&return_slot_mem(0));
    assert!(matches!(
        &ops[1],
        MirOp::Call { args, .. } if args.len() == 2
            && args[0].value == expected
            && args[1].value == expected
    ));
}

#[test]
fn return_slot_result_forward_blocks_overlapping_different_arg_home() {
    let temp = MirTempId(0);
    let first = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: Some(MirResultHome::ReturnSlot { offset: 0 }),
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: Some(MirCallResult {
            dst: MirDef::VTemp(temp),
            width: MirWidth::Word,
            home: MirResultHome::ReturnSlot { offset: 0 },
        }),
        effects: MirEffects::default(),
    };
    let second = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(2)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: vec![
                MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA0)),
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
            ],
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: vec![
            MirCallArg {
                value: MirValue::ConstU16(0x1234),
                width: MirWidth::Word,
                home: MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA0)),
            },
            MirCallArg {
                value: MirValue::Def(MirDef::VTemp(temp)),
                width: MirWidth::Word,
                home: MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
            },
        ],
        result: None,
        effects: MirEffects::default(),
    };
    let original = vec![first, second];

    let (ops, stats) =
        forward_return_slot_call_result_args(original.clone(), &MirTerminator::Return);

    assert_eq!(stats.candidates, 1);
    assert_eq!(stats.forwarded, 0);
    assert_eq!(stats.blocked_home_overlap, 1);
    assert_eq!(ops, original);
}

#[test]
fn unique_word_load_forwards_as_whole_indexed_address() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let address_temp = MirTempId(0);
    let result_temp = MirTempId(1);
    let source = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(address_temp),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(result_temp),
                src: MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(address_temp)),
                    index: MirValue::ConstU8(2),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: address_temp }, MirTemp { id: result_temp }];

    let count = forward_unique_word_load_address_consumers(&mut routine, &layout, false);

    assert_eq!(count, 1);
    assert_eq!(routine.blocks[0].ops.len(), 1);
    assert!(matches!(
        &routine.blocks[0].ops[0],
        MirOp::Load {
            src: MirAddr::ComputedIndex { base, .. },
            ..
        } if *base == pointer_value_from_mem(&source)
    ));
}

#[test]
fn adjacent_absolute_word_load_forwards_into_static_byte_index() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let index_temp = MirTempId(0);
    let result_temp = MirTempId(1);
    let source = MirMem::Absolute(0x00E2);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(index_temp),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(result_temp),
                src: MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x6081),
                    index: MirValue::Def(MirDef::VTemp(index_temp)),
                    elem_size: 1,
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: index_temp }, MirTemp { id: result_temp }];

    let count = forward_unique_word_load_address_consumers(&mut routine, &layout, false);

    assert_eq!(count, 1);
    assert!(matches!(
        &routine.blocks[0].ops[0],
        MirOp::Load {
            src:
                MirAddr::ComputedIndex {
                    base: MirValue::ConstU16(0x6081),
                    index,
                    elem_size: 1,
                    offset: 0,
                },
            width: MirWidth::Byte,
            ..
        } if *index == pointer_value_from_mem(&source)
    ));
}

#[test]
fn unique_word_load_address_forward_stops_at_intervening_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let address_temp = MirTempId(0);
    let result_temp = MirTempId(1);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(address_temp),
                src: MirAddr::Direct(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                }),
                width: MirWidth::Word,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local {
                    id: LocalId(0),
                    offset: 0,
                }),
                src: MirValue::ConstU8(1),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::VTemp(result_temp),
                src: MirAddr::Deref {
                    ptr: MirValue::Def(MirDef::VTemp(address_temp)),
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: address_temp }, MirTemp { id: result_temp }];
    let original = routine.blocks[0].ops.clone();

    let count = forward_unique_word_load_address_consumers(&mut routine, &layout, false);

    assert_eq!(count, 0);
    assert_eq!(routine.blocks[0].ops, original);
}

#[test]
fn unique_word_load_address_forward_stops_at_call_barrier() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let address_temp = MirTempId(0);
    let result_temp = MirTempId(1);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(address_temp),
                src: MirAddr::Direct(MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                }),
                width: MirWidth::Word,
            },
            MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: None,
                    clobbers: MirRegisterSet::default(),
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: None,
                effects: MirEffects::default(),
            },
            MirOp::Load {
                dst: MirDef::VTemp(result_temp),
                src: MirAddr::Deref {
                    ptr: MirValue::Def(MirDef::VTemp(address_temp)),
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: address_temp }, MirTemp { id: result_temp }];

    let count = forward_unique_word_load_address_consumers(&mut routine, &layout, false);

    assert_eq!(count, 0);
    assert_eq!(routine.blocks[0].ops.len(), 3);
}

#[test]
fn unique_word_load_address_forward_rejects_absolute_source() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let address_temp = MirTempId(0);
    let result_temp = MirTempId(1);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(address_temp),
                src: MirAddr::Direct(MirMem::Absolute(0xD000)),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(result_temp),
                src: MirAddr::Deref {
                    ptr: MirValue::Def(MirDef::VTemp(address_temp)),
                    offset: 0,
                },
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: address_temp }, MirTemp { id: result_temp }];

    let count = forward_unique_word_load_address_consumers(&mut routine, &layout, false);

    assert_eq!(count, 0);
    assert_eq!(routine.blocks[0].ops.len(), 2);
}

#[test]
fn pre_home_fixed_point_removes_dead_word_lane_and_keeps_live_sibling() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let word_temp = MirTempId(0);
    let destination = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let high_def = MirDef::VTempByte {
        id: word_temp,
        byte: 1,
    };
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::LoadImm {
                dst: MirDef::VTempByte {
                    id: word_temp,
                    byte: 0,
                },
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst: high_def.clone(),
                offset: 1,
            },
            MirOp::Store {
                dst: MirAddr::Direct(destination),
                src: MirValue::Def(high_def.clone()),
                width: MirWidth::Byte,
            },
        ],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: word_temp }];
    let mut stats = MirPeepholeStats::default();

    let result = run_pre_home_cleanup_fixed_point(&mut routine, &layout, &mut stats);

    assert!(result.converged);
    assert!(!routine.blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::LoadImm {
            dst: MirDef::VTempByte { id, byte: 0 },
            ..
        } if *id == word_temp
    )));
    assert!(routine.blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::LoadIndirect { dst, .. } if *dst == high_def
    )));
    assert!(routine.blocks[0].ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            src: MirValue::Def(src),
            ..
        } if *src == high_def
    )));
}

#[test]
fn pre_home_fixed_point_preserves_successor_live_temp() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirTempId(0);
    let mut routine = ssa_lite_edge_test_routine(vec![
        MirBlock {
            id: MirBlockId(0),
            label: "define".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::LoadImm {
                dst: MirDef::VTemp(temp),
                value: 1,
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        },
        MirBlock {
            id: MirBlockId(1),
            label: "use".to_string(),
            params: Vec::new(),
            ops: vec![MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Eq,
                left: MirValue::Def(MirDef::VTemp(temp)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            }],
            terminator: MirTerminator::Return,
        },
    ]);
    routine.temps = vec![MirTemp { id: temp }];
    let before = routine.blocks.clone();
    let mut stats = MirPeepholeStats::default();

    let result = run_pre_home_cleanup_fixed_point(&mut routine, &layout, &mut stats);

    assert!(result.converged);
    assert_eq!(result.rounds, 1);
    assert_eq!(routine.blocks, before);
}

#[test]
fn pre_home_fixed_point_is_idempotent_after_convergence() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let temp = MirTempId(0);
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![MirOp::LoadImm {
            dst: MirDef::VTemp(temp),
            value: 1,
            width: MirWidth::Byte,
        }],
        terminator: MirTerminator::Return,
    }]);
    routine.temps = vec![MirTemp { id: temp }];
    let mut stats = MirPeepholeStats::default();

    let first = run_pre_home_cleanup_fixed_point(&mut routine, &layout, &mut stats);
    let converged_blocks = routine.blocks.clone();
    let second = run_pre_home_cleanup_fixed_point(&mut routine, &layout, &mut stats);

    assert!(first.converged);
    assert!(second.converged);
    assert_eq!(second.rounds, 1);
    assert_eq!(second.change_rounds, 0);
    assert_eq!(routine.blocks, converged_blocks);
}

fn ssa_lite_edge_test_routine(blocks: Vec<MirBlock>) -> MirRoutine {
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "Main".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks,
        effects: MirEffects::default(),
    }
}

fn empty_test_program() -> MirProgram {
    MirProgram {
        statics: Vec::new(),
        globals: Vec::new(),
        routines: vec![MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "Main".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks: Vec::new(),
            effects: MirEffects::default(),
        }],
        machine_blocks: Vec::new(),
        runtime_helpers: Vec::new(),
    }
}

#[test]
fn exact_terminal_indirect_jump_gets_structured_machine_effects() {
    let mut program = empty_test_program();
    program.routines[0].frame.locals = vec![
        MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(0),
            name: Some("table".to_string()),
            storage: MirStorageClass::Array,
            storage_size: 2,
            scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::Local(LocalId(7)),
            offset: 0,
            mutable: true,
            init: Some(MirStorageInit::RoutineAddress {
                routine: RoutineId(2),
                descriptor_size: 2,
                size_word: None,
                mutable: true,
                section: "local".to_string(),
            }),
        },
        MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(1),
            name: Some("go".to_string()),
            storage: MirStorageClass::Scalar,
            storage_size: 2,
            scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::Local(LocalId(8)),
            offset: 0,
            mutable: true,
            init: None,
        },
    ];
    program.routines[0].temps = vec![MirTemp { id: MirTempId(0) }];
    program.routines[0].blocks = vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(0)),
                src: MirAddr::PointerIndex {
                    ptr: MirMem::Local {
                        id: LocalId(7),
                        offset: 0,
                    },
                    index: MirValue::ConstU8(0),
                    elem_size: 2,
                    offset: 0,
                },
                width: MirWidth::Word,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Local {
                    id: LocalId(8),
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                width: MirWidth::Word,
            },
            MirOp::MachineBlock {
                id: MirMachineBlockId(3),
                effects: MirEffects {
                    opaque: true,
                    ..MirEffects::default()
                },
            },
        ],
        terminator: MirTerminator::Unreachable,
    }];
    program.routines.extend([
        MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(1),
            name: "Target".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(1),
                label: "target".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            }],
            effects: MirEffects::default(),
        },
        MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(2),
            name: "Table".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(2),
                label: "table".to_string(),
                params: Vec::new(),
                ops: vec![MirOp::MachineBlock {
                    id: MirMachineBlockId(4),
                    effects: MirEffects {
                        opaque: true,
                        ..MirEffects::default()
                    },
                }],
                terminator: MirTerminator::Unreachable,
            }],
            effects: MirEffects::default(),
        },
    ]);
    program.machine_blocks = vec![
        MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(3),
            items: vec![
                MirMachineItem::Byte(0x6C),
                MirMachineItem::Name("go".to_string()),
            ],
        },
        MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(4),
            items: vec![
                MirMachineItem::AddressByte {
                    high: false,
                    name: "Target".to_string(),
                },
                MirMachineItem::AddressByte {
                    high: true,
                    name: "Target".to_string(),
                },
            ],
        },
    ];

    refine_terminal_indirect_jump_effects(&mut program);

    let MirOp::MachineBlock { effects, .. } = &program.routines[0].blocks[0].ops[2] else {
        panic!("expected machine block");
    };
    assert_eq!(
        effects.memory_reads,
        MirMemoryEffect::Regions(vec![MirMemoryRegion {
            kind: MirMemoryRegionKind::Local(LocalId(8)),
            offset: 0,
            size: 2,
        }])
    );
    assert_eq!(effects.memory_writes, MirMemoryEffect::All);
    assert!(!effects.opaque);
    assert!(effects.clobbers.a);
    assert!(effects.clobbers.x);
    assert!(effects.clobbers.y);
    assert!(effects.clobbers.flags);

    let MirOp::MachineBlock { effects, .. } = &mut program.routines[0].blocks[0].ops[2] else {
        unreachable!()
    };
    *effects = MirEffects {
        opaque: true,
        ..MirEffects::default()
    };
    program.machine_blocks[1].items = vec![
        MirMachineItem::AddressByte {
            high: false,
            name: "Unknown".to_string(),
        },
        MirMachineItem::AddressByte {
            high: true,
            name: "Unknown".to_string(),
        },
    ];
    refine_terminal_indirect_jump_effects(&mut program);
    let MirOp::MachineBlock { effects, .. } = &program.routines[0].blocks[0].ops[2] else {
        unreachable!()
    };
    assert!(
        effects.opaque,
        "an unproved raw-address table must remain an opaque barrier"
    );
}

#[test]
fn known_callee_exit_accumulator_elides_return_slot_reload() {
    let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: true,
                sp: false,
            },
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let caller = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "Caller".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "caller".to_string(),
            params: Vec::new(),
            ops: vec![
                call,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(return_slot.clone()),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let callee = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(1),
        name: "Callee".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(1),
            label: "callee".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(return_slot.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let mut program = empty_test_program();
    program.routines = vec![caller, callee];

    let materialized = materialize_program(program, &Mir6502Config::default(), 0x3000)
        .expect("known callee materializes");
    let caller_ops = &materialized.routines[0].blocks[0].ops;

    assert!(matches!(caller_ops.first(), Some(MirOp::Call { .. })));
    assert!(!caller_ops.iter().any(|op| matches!(
        op,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if mem == &return_slot
    )));
    assert!(caller_ops.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    )));
}

#[test]
fn known_callee_word_result_placement_stores_proven_high_lane_first() {
    let result_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let result_hi = MirMem::FixedZeroPage(MirFixedZpSlot(0xA1));
    let destination_lo = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let destination_hi = MirMem::Local {
        id: LocalId(0),
        offset: 1,
    };
    let forwarded_high = MirMem::FixedZeroPage(MirFixedZpSlot(0xA3));
    let load_a = |mem| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    };
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: true,
                sp: false,
            },
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let caller = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "Caller".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            locals: vec![MirStorageSlot {
                purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                id: MirStorageId(0),
                name: Some("destination".into()),
                storage: MirStorageClass::Scalar,
                storage_size: 2,
                scalar_width: Some(MirWidth::Word),
                base: MirStorageBase::Local(LocalId(0)),
                offset: 0,
                mutable: true,
                init: None,
            }],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "caller".to_string(),
            params: Vec::new(),
            ops: vec![
                call.clone(),
                load_a(result_lo.clone()),
                store_a(destination_lo.clone()),
                load_a(result_hi.clone()),
                store_a(destination_hi.clone()),
                store_a(forwarded_high.clone()),
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 0,
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let callee = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(1),
        name: "Callee".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(1),
            label: "callee".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 1,
                    width: MirWidth::Byte,
                },
                store_a(result_lo.clone()),
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 2,
                    width: MirWidth::Byte,
                },
                store_a(result_hi),
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let mut observe_call = call.clone();
    if let MirOp::Call { target, .. } = &mut observe_call {
        *target = MirCallTarget::Routine(RoutineId(0));
    }
    let observer = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(2),
        name: "Observer".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(2),
            label: "observer".to_string(),
            params: Vec::new(),
            ops: vec![observe_call],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let mut program = empty_test_program();
    program.routines = vec![caller.clone(), callee, observer];
    let known_callees = MirKnownCalleeSummaries::analyze(&program);
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut reaches_return = caller.clone();
    reaches_return.blocks[0].ops.pop();
    let reaches_return_ops = reaches_return.blocks[0].ops.clone();
    let mut rewritten = caller;
    let mut stats = MirPeepholeStats::default();

    run_analyzed_known_callee_word_result_placements(
        &mut rewritten,
        &layout,
        Some(&known_callees),
        &mut stats,
    )
    .unwrap();

    assert_eq!(
        stats
            .aggregate_counts()
            .get("known-callee-word-result-placement"),
        Some(&1)
    );
    assert_eq!(
        rewritten.blocks[0].ops,
        vec![
            call,
            store_a(destination_hi),
            store_a(forwarded_high),
            load_a(result_lo),
            store_a(destination_lo),
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            },
        ]
    );

    let mut exit_stats = MirPeepholeStats::default();
    run_analyzed_known_callee_word_result_placements(
        &mut reaches_return,
        &layout,
        Some(&known_callees),
        &mut exit_stats,
    )
    .unwrap();
    assert!(
        !exit_stats
            .aggregate_counts()
            .contains_key("known-callee-word-result-placement")
    );
    assert_eq!(reaches_return.blocks[0].ops, reaches_return_ops);
}

fn known_callee_index_param_carrier_program(callee_ops: Vec<MirOp>) -> MirProgram {
    let param = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: true,
                ..MirRegisterSet::default()
            },
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let caller = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "CarrierCaller".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            params: vec![MirStorageSlot {
                purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                id: MirStorageId(0),
                name: Some("value".to_string()),
                storage: MirStorageClass::Scalar,
                storage_size: 1,
                scalar_width: Some(MirWidth::Byte),
                base: MirStorageBase::Param(ParamId(0)),
                offset: 0,
                mutable: true,
                init: None,
            }],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "caller".to_string(),
            params: Vec::new(),
            ops: vec![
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
                    dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let callee = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(1),
        name: "CarrierCallee".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(1),
            label: "callee".to_string(),
            params: Vec::new(),
            ops: callee_ops,
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let mut program = empty_test_program();
    program.routines = vec![caller, callee];
    program
}

fn leaf_word_param_result_routine() -> MirRoutine {
    let param = |offset| MirMem::Param {
        id: ParamId(0),
        offset,
    };
    let result = |offset| MirMem::FixedZeroPage(MirFixedZpSlot(0xA0 + offset as u8));
    MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "LeafWord".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame {
            params: vec![MirStorageSlot {
                purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
                id: MirStorageId(0),
                name: Some("value".to_string()),
                storage: MirStorageClass::Scalar,
                storage_size: 2,
                scalar_width: Some(MirWidth::Word),
                base: MirStorageBase::Param(ParamId(0)),
                offset: 0,
                mutable: false,
                init: None,
            }],
            ..MirFrame::default()
        },
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "entry".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::Store {
                    dst: MirAddr::Direct(param(1)),
                    src: MirValue::Def(MirDef::Reg(MirReg::X)),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(param(0)),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(param(0)),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(result(0)),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(param(1)),
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(result(1)),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    }
}

#[test]
fn leaf_word_param_coalesces_with_public_result_home() {
    let mut routine = leaf_word_param_result_routine();
    let mut stats = MirPeepholeStats::default();

    coalesce_leaf_word_param_with_result_home(&mut routine, &mut stats);

    assert!(matches!(
        routine.frame.params[0].base,
        MirStorageBase::ParamAbiOnly(ParamId(0))
    ));
    assert!(matches!(
        routine.blocks[0].ops.as_slice(),
        [
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                ..
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                ..
            },
            MirOp::Load {
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                ..
            },
            MirOp::Store { .. },
            MirOp::Load {
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
                ..
            },
            MirOp::Store { .. },
        ]
    ));
    assert_eq!(
        stats.count_for(RoutineId(0), "leaf-param-result-home-coalesced"),
        2
    );
}

#[test]
fn leaf_word_param_coalescing_rejects_calls_and_address_taken_params() {
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let address_taken = MirOp::LeaAddr {
        dst: MirDef::Reg(MirReg::A),
        target: MirMem::Param {
            id: ParamId(0),
            offset: 0,
        },
        width: MirWidth::Word,
    };
    for blocker in [call, address_taken] {
        let mut routine = leaf_word_param_result_routine();
        routine.blocks[0].ops.insert(2, blocker);
        let original = routine.clone();

        coalesce_leaf_word_param_with_result_home(&mut routine, &mut MirPeepholeStats::default());

        assert_eq!(routine, original);
    }
}

#[test]
fn leaf_word_param_coalescing_rejects_result_overwrite_before_last_input_use() {
    let mut routine = leaf_word_param_result_routine();
    routine.blocks[0].ops.splice(
        2..2,
        [
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ],
    );
    let original = routine.clone();

    coalesce_leaf_word_param_with_result_home(&mut routine, &mut MirPeepholeStats::default());

    assert_eq!(routine, original);
}

fn run_known_callee_index_param_carriers(program: &MirProgram) -> (MirRoutine, MirPeepholeStats) {
    let known_callees = MirKnownCalleeSummaries::analyze(program);
    let layout = MaterializeLayout::new(program, 0x3000);
    let mut caller = program.routines[0].clone();
    let mut stats = MirPeepholeStats::default();
    run_analyzed_known_callee_preserved_index_param_carriers(
        &mut caller,
        &layout,
        Some(&known_callees),
        &mut stats,
    )
    .unwrap();
    elide_write_only_param_homes(&mut caller, &mut stats);
    (caller, stats)
}

#[test]
fn known_callee_fixed_scratch_effects_enable_preserved_y_param_carrier() {
    let program = known_callee_index_param_carrier_program(vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X),
            value: 0,
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Absolute(0x0058)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xE6))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xE7))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ]);

    let (caller, stats) = run_known_callee_index_param_carriers(&program);

    assert!(matches!(
        caller.frame.params[0].base,
        MirStorageBase::ParamAbiOnly(ParamId(0))
    ));
    assert!(matches!(
        caller.blocks[0].ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::Y),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Call { .. },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                width: MirWidth::Byte,
            },
            MirOp::Store { .. },
        ]
    ));
    assert_eq!(
        stats.count_for(RoutineId(0), "known-callee-preserved-index-param-carrier"),
        1
    );
}

#[test]
fn known_callee_param_carrier_falls_back_to_preserved_x() {
    let program = known_callee_index_param_carrier_program(vec![MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::Y),
        value: 0,
        width: MirWidth::Byte,
    }]);

    let (caller, _) = run_known_callee_index_param_carriers(&program);

    assert!(matches!(
        caller.blocks[0].ops.as_slice(),
        [
            MirOp::Move {
                dst: MirDef::Reg(MirReg::X),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Call { .. },
            MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            },
            MirOp::Store { .. },
        ]
    ));
}

#[test]
fn known_callee_raw_read_of_resolved_param_byte_blocks_index_carrier() {
    let program = known_callee_index_param_carrier_program(vec![MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::Absolute(0x3000)),
        width: MirWidth::Byte,
    }]);
    let original = program.routines[0].clone();

    let (caller, stats) = run_known_callee_index_param_carriers(&program);

    assert_eq!(caller, original);
    assert_eq!(
        stats.count_for(RoutineId(0), "known-callee-preserved-index-param-carrier"),
        0
    );
}

#[test]
fn known_callee_word_result_placement_keeps_absolute_store_order() {
    let result_lo = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
    let result_hi = MirMem::FixedZeroPage(MirFixedZpSlot(0xA1));
    let load_a = |mem| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    };
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: true,
                sp: false,
            },
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let ops = vec![
        call,
        load_a(result_lo),
        store_a(MirMem::Absolute(0xD200)),
        load_a(result_hi),
        store_a(MirMem::Absolute(0xD201)),
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 0,
            width: MirWidth::Byte,
        },
    ];
    let mut routine = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: ops.clone(),
        terminator: MirTerminator::Return,
    }]);
    let callee = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(1),
        name: "Callee".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(1),
            label: "callee".to_string(),
            params: Vec::new(),
            ops: vec![
                load_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
                store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let mut program = empty_test_program();
    program.routines = vec![routine.clone(), callee];
    let known_callees = MirKnownCalleeSummaries::analyze(&program);
    let layout = MaterializeLayout::new(&program, 0x3000);

    let result = MirPostHomeRewriteDriver::default()
        .run_fixed_point_with_known_callees(&mut routine, &known_callees, |routine, context| {
            peepholes::discover_known_callee_word_result_placements(
                routine, context, &layout, false,
            )
        })
        .unwrap();

    assert!(
        !result
            .applied_by_stat
            .contains_key("known-callee-word-result-placement")
    );
    assert_eq!(routine.blocks[0].ops, ops);
}

#[test]
fn known_callee_preserves_staged_pointer_bytes_it_cannot_write() {
    let low_source = MirMem::FixedZeroPage(MirFixedZpSlot(0xB0));
    let high_source = MirMem::FixedZeroPage(MirFixedZpSlot(0xB1));
    let low_slot = MirFixedZpSlot(POINTER_SCRATCH_LO);
    let high_slot = MirFixedZpSlot(POINTER_SCRATCH_HI);
    let load_a = |mem| MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    };
    let store_a = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let call = MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: Vec::new(),
            result: None,
            clobbers: MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: true,
                sp: false,
            },
            preserves: MirRegisterSet::default(),
        },
        args: Vec::new(),
        result: None,
        effects: MirEffects::default(),
    };
    let caller = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(0),
        name: "Caller".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(0),
            label: "caller".to_string(),
            params: Vec::new(),
            ops: vec![
                load_a(low_source.clone()),
                store_a(MirMem::FixedZeroPage(low_slot)),
                load_a(high_source.clone()),
                store_a(MirMem::FixedZeroPage(high_slot)),
                call,
                load_a(low_source),
                store_a(MirMem::FixedZeroPage(low_slot)),
                load_a(high_source),
                store_a(MirMem::FixedZeroPage(high_slot)),
                MirOp::LoadIndirect {
                    consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                    dst: MirDef::Reg(MirReg::A),
                    offset: 0,
                },
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let callee = MirRoutine {
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        id: RoutineId(1),
        name: "Callee".to_string(),
        abi: MirRoutineAbi::Action,
        frame: MirFrame::default(),
        temps: Vec::new(),
        blocks: vec![MirBlock {
            id: MirBlockId(1),
            label: "callee".to_string(),
            params: Vec::new(),
            ops: vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                },
                store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
            ],
            terminator: MirTerminator::Return,
        }],
        effects: MirEffects::default(),
    };
    let mut program = empty_test_program();
    program.routines = vec![caller, callee];

    let materialized = materialize_program(program, &Mir6502Config::default(), 0x3000)
        .expect("known callee materializes");
    let caller_ops = &materialized.routines[0].blocks[0].ops;

    let pointer_store_count = caller_ops
        .iter()
        .filter(|op| {
            matches!(
                op,
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                    ..
                } if *slot == low_slot || *slot == high_slot
            )
        })
        .count();
    assert_eq!(pointer_store_count, 2, "{caller_ops:#?}");
    assert!(
        caller_ops
            .iter()
            .any(|op| matches!(op, MirOp::LoadIndirect { .. }))
    );
}

#[test]
fn descriptor_lea_materializes_pointer_bytes_for_index_base() {
    let descriptor = MirMem::Local {
        id: LocalId(0),
        offset: 0,
    };
    let mut program = empty_test_program();
    program.routines[0].frame.locals.push(MirStorageSlot {
        purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
        id: MirStorageId(0),
        name: Some("items".to_string()),
        storage: MirStorageClass::Array,
        storage_size: 6,
        scalar_width: Some(MirWidth::Word),
        base: MirStorageBase::Local(LocalId(0)),
        offset: 0,
        mutable: true,
        init: Some(MirStorageInit::Descriptor {
            backing: MirStorageBacking {
                image: MirDataImage {
                    bytes: vec![0x34, 0x12, 0x78, 0x56],
                    relocations: Vec::new(),
                },
                zero_fill: 0,
                section: "local.backing".to_string(),
            },
            descriptor_size: 2,
            size_word: None,
            mutable: true,
            section: "local".to_string(),
        }),
    });
    program.routines[0].temps = vec![MirTemp { id: MirTempId(0) }, MirTemp { id: MirTempId(1) }];
    program.routines[0].blocks = vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".to_string(),
        params: Vec::new(),
        ops: vec![
            MirOp::LeaAddr {
                dst: MirDef::VTemp(MirTempId(0)),
                target: descriptor.clone(),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(MirTempId(1)),
                src: MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                    index: MirValue::ConstU8(1),
                    elem_size: 2,
                    offset: 0,
                },
                width: MirWidth::Word,
            },
        ],
        terminator: MirTerminator::Return,
    }];

    let materialized = materialize_program(program, &Mir6502Config::default(), 0x3000)
        .expect("descriptor lea materializes");
    let ops = &materialized.routines[0].blocks[0].ops;

    assert!(ops.iter().any(|op| matches!(
        op,
        MirOp::Load {
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
            ..
        } if mem == &descriptor
    )));
    assert!(ops.iter().all(|op| !matches!(
        op,
        MirOp::Move {
            src: MirValue::StorageAddrByte { mem, .. },
            ..
        } if mem == &descriptor
    )));
}

fn byte_scalar_storage_test_program() -> MirProgram {
    let mut program = empty_test_program();
    program.routines[0].frame.params.push(MirStorageSlot {
        purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
        id: MirStorageId(0),
        name: Some("p".to_string()),
        storage: MirStorageClass::Scalar,
        storage_size: 1,
        scalar_width: Some(MirWidth::Byte),
        base: MirStorageBase::Param(ParamId(0)),
        offset: 0,
        mutable: true,
        init: None,
    });
    program.routines[0].frame.locals.push(MirStorageSlot {
        purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
        id: MirStorageId(1),
        name: Some("l".to_string()),
        storage: MirStorageClass::Scalar,
        storage_size: 1,
        scalar_width: Some(MirWidth::Byte),
        base: MirStorageBase::Local(LocalId(0)),
        offset: 0,
        mutable: true,
        init: None,
    });
    program
}

fn two_word_action_binary_call_ops(
    arithmetic_first: bool,
    arithmetic_op: MirBinaryOp,
    arithmetic_source: MirMem,
    plain_source: MirMem,
) -> Vec<MirOp> {
    let plain_temp = MirTempId(0);
    let arithmetic_source_temp = MirTempId(1);
    let arithmetic_temp = MirTempId(2);
    let mut ops = if arithmetic_first {
        vec![
            MirOp::Load {
                dst: MirDef::VTemp(arithmetic_source_temp),
                src: MirAddr::Direct(arithmetic_source),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: arithmetic_op,
                dst: MirDef::VTemp(arithmetic_temp),
                left: MirValue::Def(MirDef::VTemp(arithmetic_source_temp)),
                right: MirValue::ConstU16(1),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Load {
                dst: MirDef::VTemp(plain_temp),
                src: MirAddr::Direct(plain_source),
                width: MirWidth::Word,
            },
        ]
    } else {
        vec![
            MirOp::Load {
                dst: MirDef::VTemp(plain_temp),
                src: MirAddr::Direct(plain_source),
                width: MirWidth::Word,
            },
            MirOp::Load {
                dst: MirDef::VTemp(arithmetic_source_temp),
                src: MirAddr::Direct(arithmetic_source),
                width: MirWidth::Word,
            },
            MirOp::Binary {
                op: arithmetic_op,
                dst: MirDef::VTemp(arithmetic_temp),
                left: MirValue::Def(MirDef::VTemp(arithmetic_source_temp)),
                right: MirValue::ConstU16(1),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
        ]
    };
    let (first, second) = if arithmetic_first {
        (arithmetic_temp, plain_temp)
    } else {
        (plain_temp, arithmetic_temp)
    };
    ops.push(MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: vec![
                MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
                MirArgHome::BytePair {
                    lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                    hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3))),
                },
            ],
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args: vec![
            MirCallArg {
                value: MirValue::Def(MirDef::VTemp(first)),
                width: MirWidth::Word,
                home: MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
            },
            MirCallArg {
                value: MirValue::Def(MirDef::VTemp(second)),
                width: MirWidth::Word,
                home: MirArgHome::BytePair {
                    lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                    hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3))),
                },
            },
        ],
        result: None,
        effects: MirEffects::default(),
    });
    ops
}

#[test]
fn call_arg_expr_materializes_word_arithmetic_in_either_four_byte_action_lane() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    for (arithmetic_first, arithmetic_op) in [
        (false, MirBinaryOp::Add),
        (false, MirBinaryOp::Sub),
        (true, MirBinaryOp::Add),
        (true, MirBinaryOp::Sub),
    ] {
        let ops = two_word_action_binary_call_ops(
            arithmetic_first,
            arithmetic_op,
            MirMem::Local {
                id: LocalId(0),
                offset: 0,
            },
            MirMem::Local {
                id: LocalId(1),
                offset: 0,
            },
        );
        let mut helpers = Vec::new();
        let mut out = Vec::new();
        let result = try_materialize_call_arg_expr_producers(
            &ops,
            0,
            &Mir6502Config::optimized(),
            &layout,
            &mut helpers,
            &mut out,
        );

        assert_eq!(result.consumed, ops.len());
        assert_eq!(result.direct_word_arithmetic, 1);
        assert!(helpers.is_empty());
        assert!((0..=2).all(|temp| out.iter().all(|op| !op_uses_temp(op, MirTempId(temp)))));
        assert!(out.iter().any(|op| matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA3))),
                ..
            }
        )));
        assert!(matches!(
            out.last(),
            Some(MirOp::Call { args, .. })
                if args.iter().map(|arg| arg.home.clone()).collect::<Vec<_>>() == vec![
                    MirArgHome::Reg(MirReg::A),
                    MirArgHome::Reg(MirReg::X),
                    MirArgHome::Reg(MirReg::Y),
                    MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)),
                ]
        ));
    }
}

#[test]
fn call_arg_expr_rejects_second_word_arithmetic_that_would_overwrite_first_source() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = two_word_action_binary_call_ops(
        false,
        MirBinaryOp::Add,
        MirMem::Local {
            id: LocalId(0),
            offset: 0,
        },
        MirMem::FixedZeroPage(MirFixedZpSlot(0xA2)),
    );
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(
        result,
        super::calls::CallArgExprMaterializeResult::default()
    );
    assert!(out.is_empty());
}

fn indexed_byte_fixed_action_call_ops(indexed_args: usize) -> Vec<MirOp> {
    let array = MirMem::Local {
        id: LocalId(30),
        offset: 0,
    };
    let index = MirMem::Local {
        id: LocalId(31),
        offset: 0,
    };
    let mut ops = Vec::new();
    let mut roots = Vec::new();
    let mut next_temp = 0u32;
    for offset in 0..indexed_args {
        let lea = MirTempId(next_temp);
        next_temp += 1;
        ops.push(MirOp::LeaAddr {
            dst: MirDef::VTemp(lea),
            target: array.clone(),
            width: MirWidth::Word,
        });
        let loaded_index = MirTempId(next_temp);
        next_temp += 1;
        ops.push(MirOp::Load {
            dst: MirDef::VTemp(loaded_index),
            src: MirAddr::Direct(index.clone()),
            width: MirWidth::Word,
        });
        let effective_index = if offset == 0 {
            loaded_index
        } else {
            let sum = MirTempId(next_temp);
            next_temp += 1;
            ops.push(MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::VTemp(sum),
                left: MirValue::Def(MirDef::VTemp(loaded_index)),
                right: MirValue::ConstU16(offset as u16),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            });
            sum
        };
        let element = MirTempId(next_temp);
        next_temp += 1;
        ops.push(MirOp::Load {
            dst: MirDef::VTemp(element),
            src: MirAddr::ComputedIndex {
                base: MirValue::Word {
                    lo: Box::new(MirValue::StorageAddrByte {
                        mem: array.clone(),
                        byte: 0,
                    }),
                    hi: Box::new(MirValue::StorageAddrByte {
                        mem: array.clone(),
                        byte: 1,
                    }),
                },
                index: MirValue::Def(MirDef::VTemp(effective_index)),
                elem_size: 1,
                offset: 0,
            },
            width: MirWidth::Byte,
        });
        roots.push(element);
    }

    let mut args = vec![MirCallArg {
        value: MirValue::ConstU16(0x1234),
        width: MirWidth::Word,
        home: super::super::abi::action_arg_home(0, MirWidth::Word),
    }];
    args.extend(roots.into_iter().enumerate().map(|(index, temp)| {
        let offset = 2 + index as u16 * 2;
        MirCallArg {
            value: MirValue::Word {
                lo: Box::new(MirValue::Def(MirDef::VTemp(temp))),
                hi: Box::new(MirValue::ConstU8(0)),
            },
            width: MirWidth::Word,
            home: super::super::abi::action_arg_home(offset, MirWidth::Word),
        }
    }));
    ops.push(MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params: args.iter().map(|arg| arg.home.clone()).collect(),
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args,
        result: None,
        effects: MirEffects::default(),
    });
    ops
}

#[test]
fn call_arg_expr_places_indexed_bytes_directly_in_fixed_action_homes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    for indexed_args in 1..=5 {
        let ops = indexed_byte_fixed_action_call_ops(indexed_args);
        let mut helpers = Vec::new();
        let mut out = Vec::new();
        let result = try_materialize_call_arg_expr_producers(
            &ops,
            0,
            &Mir6502Config::optimized(),
            &layout,
            &mut helpers,
            &mut out,
        );

        assert_eq!(result.consumed, ops.len());
        assert_eq!(result.direct_indexed_byte_fixed_args, indexed_args);
        assert!(helpers.is_empty());
        assert!(
            out.iter()
                .all(|op| { (0..32).all(|temp| !op_uses_temp(op, MirTempId(temp))) })
        );
        let offsets = out
            .iter()
            .filter_map(|op| match op {
                MirOp::LoadIndirect {
                    consumer,
                    dst: MirDef::Reg(MirReg::A),
                    offset,
                } if *consumer == DEFAULT_POINTER_PAIR => Some(*offset),
                MirOp::LoadIndirect {
                    consumer,
                    dst: MirDef::Reg(MirReg::A),
                    offset: 0,
                } if *consumer == DEFAULT_PAGED_Y_POINTER_PAIR => Some(0),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(offsets, (0..indexed_args as u16).collect::<Vec<_>>());
        assert!(matches!(
            out.last(),
            Some(MirOp::Call { args, .. })
                if args.len() == 2 + indexed_args * 2
                    && args[2].home == MirArgHome::Reg(MirReg::Y)
                    && args[3].home
                        == MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3))
        ));
    }
}

#[test]
fn call_arg_expr_rejects_unsafe_indexed_byte_fixed_home_schedules() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let rejected = |ops: &[MirOp]| {
        let mut helpers = Vec::new();
        let mut out = Vec::new();
        let result = try_materialize_call_arg_expr_producers(
            ops,
            0,
            &Mir6502Config::optimized(),
            &layout,
            &mut helpers,
            &mut out,
        );
        assert_eq!(
            result,
            super::calls::CallArgExprMaterializeResult::default()
        );
        assert!(helpers.is_empty());
        assert!(out.is_empty());
    };

    rejected(&indexed_byte_fixed_action_call_ops(6));

    let mut reordered = indexed_byte_fixed_action_call_ops(2);
    let MirOp::Call { args, .. } = reordered.last_mut().unwrap() else {
        unreachable!()
    };
    args.swap(1, 2);
    rejected(&reordered);

    let mut repeated_home = indexed_byte_fixed_action_call_ops(2);
    let MirOp::Call { args, abi, .. } = repeated_home.last_mut().unwrap() else {
        unreachable!()
    };
    args[2].home = args[1].home.clone();
    abi.params[2] = abi.params[1].clone();
    rejected(&repeated_home);

    let mut absolute = indexed_byte_fixed_action_call_ops(2);
    for op in &mut absolute {
        if let MirOp::Load {
            src: MirAddr::ComputedIndex { base, .. },
            width: MirWidth::Byte,
            ..
        } = op
        {
            *base = MirValue::ConstU16(0xD200);
        }
    }
    rejected(&absolute);

    let mut subtraction = indexed_byte_fixed_action_call_ops(2);
    let Some(MirOp::Binary { op, .. }) = subtraction
        .iter_mut()
        .find(|op| matches!(op, MirOp::Binary { .. }))
    else {
        unreachable!()
    };
    *op = MirBinaryOp::Sub;
    rejected(&subtraction);

    let mut wide_offset = indexed_byte_fixed_action_call_ops(2);
    let Some(MirOp::Binary { right, .. }) = wide_offset
        .iter_mut()
        .find(|op| matches!(op, MirOp::Binary { .. }))
    else {
        unreachable!()
    };
    *right = MirValue::ConstU16(0x0100);
    rejected(&wide_offset);

    let mut barrier = indexed_byte_fixed_action_call_ops(2);
    let call = barrier.pop().unwrap();
    barrier.push(MirOp::Barrier {
        effects: MirEffects {
            opaque: true,
            ..MirEffects::default()
        },
    });
    barrier.push(call);
    rejected(&barrier);
}

#[test]
fn call_arg_expr_materializes_low_byte_word_add_args() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(13)),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(0),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(14)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(4),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(15)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(13))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(14))),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Move {
            dst: MirDef::VTemp(MirTempId(45)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(15))),
            width: MirWidth::Word,
        },
        MirOp::Truncate {
            dst: MirDef::VTemp(MirTempId(115)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(45))),
            from_width: MirWidth::Word,
            to_width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(16)),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(1),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(17)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(5),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(18)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(16))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(17))),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Truncate {
            dst: MirDef::VTemp(MirTempId(118)),
            src: MirValue::Def(MirDef::VTemp(MirTempId(18))),
            from_width: MirWidth::Word,
            to_width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(7)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![MirArgHome::Reg(MirReg::A), MirArgHome::Reg(MirReg::X)],
                result: Some(MirResultHome::ReturnSlot { offset: 0 }),
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(115))),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                },
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(118))),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::X),
                },
            ],
            result: None,
            effects: MirEffects::default(),
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(20)),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(0),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(21)),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(1),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(22)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(2),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(6)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![
                    MirArgHome::Reg(MirReg::A),
                    MirArgHome::Reg(MirReg::X),
                    MirArgHome::Reg(MirReg::Y),
                ],
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![
                MirCallArg {
                    value: MirValue::Def(MirDef::VTempByte {
                        id: MirTempId(20),
                        byte: 0,
                    }),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                },
                MirCallArg {
                    value: MirValue::Def(MirDef::VTempByte {
                        id: MirTempId(21),
                        byte: 0,
                    }),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::X),
                },
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(22))),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::Y),
                },
            ],
            result: None,
            effects: MirEffects::default(),
        },
    ];
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let out = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        ops,
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert!(
        out.iter().all(|op| !matches!(
            op,
            MirOp::Binary {
                width: MirWidth::Word,
                ..
            }
        )),
        "{out:#?}"
    );
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(15))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(18))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(45))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(115))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(118))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(20))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(21))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(22))));
}

#[test]
fn call_arg_expr_schedules_pure_linear_x_before_a_without_homes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let load = |temp, local| MirOp::Load {
        dst: MirDef::VTemp(MirTempId(temp)),
        src: MirAddr::Direct(MirMem::Local {
            id: LocalId(local),
            offset: 0,
        }),
        width: MirWidth::Byte,
    };
    let binary = |temp, op, left, right| MirOp::Binary {
        op,
        dst: MirDef::VTemp(MirTempId(temp)),
        left,
        right,
        width: MirWidth::Byte,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    };
    let ops = vec![
        load(0, 0),
        binary(
            1,
            MirBinaryOp::Add,
            MirValue::ConstU8(127),
            MirValue::Def(MirDef::VTemp(MirTempId(0))),
        ),
        load(2, 1),
        binary(
            3,
            MirBinaryOp::Sub,
            MirValue::Def(MirDef::VTemp(MirTempId(1))),
            MirValue::Def(MirDef::VTemp(MirTempId(2))),
        ),
        load(4, 2),
        binary(
            5,
            MirBinaryOp::Add,
            MirValue::ConstU8(127),
            MirValue::Def(MirDef::VTemp(MirTempId(4))),
        ),
        load(6, 3),
        binary(
            7,
            MirBinaryOp::Sub,
            MirValue::Def(MirDef::VTemp(MirTempId(5))),
            MirValue::Def(MirDef::VTemp(MirTempId(6))),
        ),
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![MirArgHome::Reg(MirReg::A), MirArgHome::Reg(MirReg::X)],
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(3))),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                },
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(7))),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::X),
                },
            ],
            result: None,
            effects: MirEffects::default(),
        },
    ];
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(result.consumed, ops.len());
    assert_eq!(result.pure_ax_byte_schedule, 1);
    assert!(helpers.is_empty());
    assert!(out.iter().all(|op| !matches!(op, MirOp::Store { .. })));
    let x_move = out
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::X),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                }
            )
        })
        .expect("X expression must finish in X");
    assert_eq!(x_move, 3, "{out:#?}");
    assert!(matches!(out.last(), Some(MirOp::Call { .. })));
}

fn byte_binary_call_arg_ops(right: MirMem) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(1)),
            src: MirAddr::Direct(right),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(2)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(1))),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![MirArgHome::Reg(MirReg::A)],
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![MirCallArg {
                value: MirValue::Def(MirDef::VTemp(MirTempId(2))),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::A),
            }],
            result: None,
            effects: MirEffects::default(),
        },
    ]
}

fn materialize_byte_binary_call_arg(
    program: &MirProgram,
    right: MirMem,
) -> (super::calls::CallArgExprMaterializeResult, Vec<MirOp>) {
    let layout = MaterializeLayout::new(program, 0x3000);
    let ops = byte_binary_call_arg_ops(right);
    let mut helpers = Vec::new();
    let mut out = Vec::new();
    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );
    assert!(helpers.is_empty());
    (result, out)
}

#[test]
fn call_arg_expr_uses_stable_direct_memory_for_binary_rhs_lanes() {
    let mut program = empty_test_program();
    program.globals.push(MirGlobal {
        id: SymbolId(0),
        name: "ordinary".to_string(),
        kind: "BYTE".to_string(),
        width: Some(MirWidth::Byte),
        storage_size: 1,
        backing: MirGlobalBacking::Ordinary { offset: 0 },
        init: None,
    });
    program.statics.push(MirStatic {
        id: SymbolId(1),
        name: "constant".to_string(),
        ty: "BYTE".to_string(),
        image: MirDataImage {
            bytes: vec![1],
            relocations: Vec::new(),
        },
        display: "1".to_string(),
        alignment: 1,
        mutable: false,
        section: "static".to_string(),
    });

    for right in [
        MirMem::Local {
            id: LocalId(1),
            offset: 0,
        },
        MirMem::Param {
            id: ParamId(0),
            offset: 0,
        },
        MirMem::Global {
            id: SymbolId(0),
            offset: 0,
        },
        MirMem::Static {
            id: SymbolId(1),
            offset: 0,
        },
    ] {
        let (result, out) = materialize_byte_binary_call_arg(&program, right.clone());
        assert_eq!(result.direct_binary_rhs_candidates, 1, "{out:#?}");
        assert_eq!(result.direct_binary_rhs_selected, 1, "{out:#?}");
        assert_eq!(result.direct_binary_rhs_blocked_overlap, 0, "{out:#?}");
        assert_eq!(result.direct_binary_rhs_blocked_nonordinary, 0, "{out:#?}");
        assert!(out.iter().any(|op| matches!(
            op,
            MirOp::Binary {
                right: MirValue::PointerCell(mem),
                ..
            } if *mem == right
        )));
        assert!(!out.iter().any(|op| matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(_)),
                ..
            }
        )));
    }
}

#[test]
fn call_arg_expr_stages_nonordinary_binary_rhs_lanes() {
    let mut program = empty_test_program();
    program.globals.push(MirGlobal {
        id: SymbolId(0),
        name: "hardware".to_string(),
        kind: "BYTE".to_string(),
        width: Some(MirWidth::Byte),
        storage_size: 1,
        backing: MirGlobalBacking::Absolute(0xD20A),
        init: None,
    });

    for right in [
        MirMem::Absolute(0xD200),
        MirMem::Global {
            id: SymbolId(0),
            offset: 0,
        },
        MirMem::ZeroPage(MirZpSlot(0)),
        MirMem::FixedZeroPage(MirFixedZpSlot(0xA1)),
    ] {
        let (result, out) = materialize_byte_binary_call_arg(&program, right);
        assert_eq!(result.direct_binary_rhs_candidates, 1, "{out:#?}");
        assert_eq!(result.direct_binary_rhs_selected, 0, "{out:#?}");
        assert_eq!(result.direct_binary_rhs_blocked_nonordinary, 1, "{out:#?}");
        assert!(out.iter().any(|op| matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(_)),
                ..
            }
        )));
    }
}

fn pointer_byte_offset_mixed_call_ops(interleave_second_arg: bool) -> Vec<MirOp> {
    let p0 = MirMem::Param {
        id: ParamId(0),
        offset: 0,
    };
    let p1 = MirMem::Param {
        id: ParamId(1),
        offset: 0,
    };
    let mut ops = vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)),
            src: MirAddr::Direct(p0),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(1)),
            src: MirAddr::Deref {
                ptr: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                offset: 0,
            },
            width: MirWidth::Byte,
        },
    ];
    if interleave_second_arg {
        ops.push(MirOp::Load {
            dst: MirDef::VTemp(MirTempId(4)),
            src: MirAddr::Direct(p1.clone()),
            width: MirWidth::Word,
        });
    }
    ops.extend([
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(2)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(1))),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(3)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(2))),
            right: MirValue::ConstU16(1),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
    ]);
    if !interleave_second_arg {
        ops.push(MirOp::Load {
            dst: MirDef::VTemp(MirTempId(4)),
            src: MirAddr::Direct(p1.clone()),
            width: MirWidth::Word,
        });
    }
    ops.extend([
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(5)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(4))),
            right: MirValue::ConstU16(1),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(6)),
            src: MirAddr::Direct(p1),
            width: MirWidth::Word,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(7)),
            src: MirAddr::Deref {
                ptr: MirValue::Def(MirDef::VTemp(MirTempId(6))),
                offset: 0,
            },
            width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(7)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![
                    MirArgHome::RegisterPair {
                        lo: MirReg::A,
                        hi: MirReg::X,
                    },
                    MirArgHome::BytePair {
                        lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                        hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3))),
                    },
                    MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA4)),
                ],
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(3))),
                    width: MirWidth::Word,
                    home: MirArgHome::RegisterPair {
                        lo: MirReg::A,
                        hi: MirReg::X,
                    },
                },
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(5))),
                    width: MirWidth::Word,
                    home: MirArgHome::BytePair {
                        lo: Box::new(MirArgHome::Reg(MirReg::Y)),
                        hi: Box::new(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3))),
                    },
                },
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(MirTempId(7))),
                    width: MirWidth::Byte,
                    home: MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA4)),
                },
            ],
            result: None,
            effects: MirEffects::default(),
        },
    ]);
    ops
}

#[test]
fn call_arg_expr_stages_pointer_byte_offset_chain_in_canonical_action_homes() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = pointer_byte_offset_mixed_call_ops(false);
    let (call, before) = ops.split_last().unwrap();
    assert!(!direct_action_call_setup(before, call));
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(result.consumed, ops.len());
    assert!(helpers.is_empty());
    assert!((0..=7).all(|temp| out.iter().all(|op| !op_uses_temp(op, MirTempId(temp)))));
    for offset in 0..=4 {
        assert!(out.iter().any(|op| matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                ..
            } if *mem == return_slot_mem(offset)
        )));
    }
    assert_eq!(
        out.iter()
            .filter(|op| matches!(op, MirOp::LoadIndirect { .. }))
            .count(),
        1
    );
    assert_eq!(
        out.iter()
            .filter(|op| matches!(op, MirOp::AddByteToWordMem { .. }))
            .count(),
        1
    );
    assert_eq!(
        out.iter()
            .filter(|op| matches!(op, MirOp::OffsetPointerByIndirectByte { .. }))
            .count(),
        1
    );
    assert!(matches!(
        out.last(),
        Some(MirOp::Call { args, abi, .. })
            if args.iter().enumerate().all(|(offset, arg)| {
                arg.value == MirValue::PointerCell(return_slot_mem(offset as u16))
            }) && abi.params == vec![
                MirArgHome::Reg(MirReg::A),
                MirArgHome::Reg(MirReg::X),
                MirArgHome::Reg(MirReg::Y),
                MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)),
                MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA4)),
            ]
    ));
}

#[test]
fn call_arg_expr_keeps_interleaved_pointer_byte_offset_argument_producers() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = pointer_byte_offset_mixed_call_ops(true);
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(
        result,
        super::calls::CallArgExprMaterializeResult::default()
    );
    assert!(out.is_empty());
}

#[test]
fn call_arg_expr_preserves_byte_mul_high_byte_for_word_arg() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)),
            src: MirAddr::Direct(MirMem::Global {
                id: crate::nir::SymbolId(1),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(1)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(2)),
            src: MirAddr::Direct(MirMem::Global {
                id: crate::nir::SymbolId(2),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(3)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(2))),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Binary {
            op: MirBinaryOp::Mul,
            dst: MirDef::VTemp(MirTempId(4)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(1))),
            right: MirValue::Def(MirDef::VTemp(MirTempId(3))),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(0)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                }],
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![MirCallArg {
                value: MirValue::Word {
                    lo: Box::new(MirValue::Def(MirDef::VTemp(MirTempId(4)))),
                    hi: Box::new(MirValue::ConstU8(0)),
                },
                width: MirWidth::Word,
                home: MirArgHome::RegisterPair {
                    lo: MirReg::A,
                    hi: MirReg::X,
                },
            }],
            result: None,
            effects: MirEffects::default(),
        },
    ];
    let mut helpers = Vec::new();
    let mut stats = MirPeepholeStats::default();
    let out = materialize_ops(
        RoutineId(0),
        MirBlockId(0),
        ops,
        &MirTerminator::Return,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut stats,
    );

    assert_eq!(helpers, vec![MirRuntimeHelper::Mul]);
    let helper_index = out
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::RuntimeHelper {
                    helper: MirRuntimeHelper::Mul,
                    ..
                }
            )
        })
        .expect("expected mul helper");
    let call_index = out
        .iter()
        .position(|op| matches!(op, MirOp::Call { .. }))
        .expect("expected call");
    assert!(helper_index < call_index, "{out:#?}");
    assert!(
        !out[helper_index + 1..call_index].iter().any(|op| matches!(
            op,
            MirOp::Move {
                dst: MirDef::Reg(MirReg::X),
                src: MirValue::ConstU8(0),
                ..
            }
        )),
        "mul high byte in X must flow into the call argument:\n{out:#?}"
    );
    assert!(matches!(
        &out[call_index],
        MirOp::Call {
            args,
            abi,
            ..
        } if args == &vec![
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::A),
            },
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::X),
            },
        ] && abi.params == vec![MirArgHome::Reg(MirReg::A), MirArgHome::Reg(MirReg::X)]
    ));
}

#[test]
fn call_arg_expr_materializes_indexed_word_load_directly_to_ax() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = indexed_word_ax_call_ops(false);
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(result.consumed, 3);
    assert_eq!(result.indexed_word_loads, 1);
    assert!(helpers.is_empty());
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(0))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(1))));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::LoadIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        }
    )));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::LoadIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            dst: MirDef::Reg(MirReg::A),
            offset: 1,
        }
    )));
    assert!(
        !out.iter().any(|op| matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                ..
            } | MirOp::Load {
                src: MirAddr::Direct(mem),
                ..
            } if *mem == return_slot_mem(0)
        )),
        "the indexed low lane must remain in A without $A0 staging:\n{out:#?}"
    );
    let high = out
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::LoadIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    offset: 1,
                    ..
                }
            )
        })
        .expect("expected indexed high-byte load");
    let low = out
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::LoadIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    offset: 0,
                    ..
                }
            )
        })
        .expect("expected indexed low-byte load");
    assert!(high < low, "{out:#?}");
    assert!(matches!(
        out.last(),
        Some(MirOp::Call { args, .. }) if args == &vec![
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::A),
            },
            MirCallArg {
                value: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
                home: MirArgHome::Reg(MirReg::X),
            },
        ]
    ));
}

#[test]
fn call_arg_expr_materializes_indexed_word_constant_add_directly_to_ax() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = indexed_word_const_binary_ax_call_ops(MirBinaryOp::Add, true);
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(result.consumed, 4);
    assert_eq!(result.indexed_word_loads, 0);
    assert_eq!(result.indexed_word_arithmetic, 1);
    assert!(helpers.is_empty());
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(0))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(1))));
    assert!(out.iter().all(|op| !op_uses_temp(op, MirTempId(3))));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Produce,
            ..
        }
    )));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
            ..
        }
    )));
}

#[test]
fn call_arg_expr_preserves_borrow_for_indexed_word_constant_sub_to_ax() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = indexed_word_const_binary_ax_call_ops(MirBinaryOp::Sub, true);
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(result.indexed_word_arithmetic, 1);
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Sub,
            carry_in: Some(MirCarryIn::Set),
            carry_out: MirCarryOut::Produce,
            ..
        }
    )));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Sub,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
            ..
        }
    )));
}

#[test]
fn call_arg_expr_keeps_constant_minus_indexed_word_load() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = indexed_word_const_binary_ax_call_ops(MirBinaryOp::Sub, false);
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(
        result,
        super::calls::CallArgExprMaterializeResult::default()
    );
    assert!(helpers.is_empty());
    assert!(out.is_empty());
}

#[test]
fn call_arg_expr_materializes_indexed_word_before_ax_preserving_y_arg() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = indexed_word_ax_call_ops(true);
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(result.consumed, ops.len());
    assert_eq!(result.indexed_word_loads, 1);
    assert!(helpers.is_empty());
    assert!((0..=2).all(|temp| out.iter().all(|op| !op_uses_temp(op, MirTempId(temp)))));
    let load_y = out
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::Load {
                    dst: MirDef::Reg(MirReg::Y),
                    ..
                } | MirOp::Move {
                    dst: MirDef::Reg(MirReg::Y),
                    ..
                }
            )
        })
        .expect("expected final Y argument load");
    let load_high = out
        .iter()
        .position(|op| {
            matches!(
                op,
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::X),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    ..
                }
            )
        })
        .expect("expected indexed high byte in X");
    assert!(load_high < load_y, "{out:#?}");
    assert_eq!(
        out.iter()
            .filter(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA3))),
                        ..
                    }
                )
            })
            .count(),
        1,
        "{out:#?}"
    );
    assert!(matches!(
        out.last(),
        Some(MirOp::Call { args, .. })
            if args.last() == Some(&MirCallArg {
                value: MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0xA3))),
                width: MirWidth::Byte,
                home: MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)),
            })
    ));
}

#[test]
fn call_arg_expr_keeps_indexed_word_load_on_indirect_target_scratch_alias() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut ops = indexed_word_ax_call_ops(false);
    ops[0] = MirOp::Load {
        dst: MirDef::VTemp(MirTempId(0)),
        src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(
            INDIRECT_CALL_TARGET_LO,
        ))),
        width: MirWidth::Byte,
    };
    let MirOp::Call { target, .. } = ops.last_mut().expect("call exists") else {
        panic!("expected call")
    };
    *target = MirCallTarget::Indirect {
        target: MirValue::ConstU16(0x4000),
        width: MirWidth::Word,
    };
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(
        result,
        super::calls::CallArgExprMaterializeResult::default()
    );
    assert!(helpers.is_empty());
    assert!(out.is_empty());
}

#[test]
fn call_arg_expr_keeps_indexed_word_load_with_a_later_use() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut ops = indexed_word_ax_call_ops(false);
    ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::Local {
            id: LocalId(8),
            offset: 0,
        }),
        src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
        width: MirWidth::Word,
    });
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::default(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(
        result,
        super::calls::CallArgExprMaterializeResult::default()
    );
    assert!(helpers.is_empty());
    assert!(out.is_empty());
}

fn indexed_word_ax_call_ops(include_y_arg: bool) -> Vec<MirOp> {
    let mut ops = vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)),
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(1)),
            src: MirAddr::ComputedIndex {
                base: MirValue::GlobalAddr(crate::nir::SymbolId(1)),
                index: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                elem_size: 2,
                offset: 0,
            },
            width: MirWidth::Word,
        },
    ];
    let ax = MirArgHome::RegisterPair {
        lo: MirReg::A,
        hi: MirReg::X,
    };
    let mut params = vec![ax.clone()];
    let mut args = vec![MirCallArg {
        value: MirValue::Def(MirDef::VTemp(MirTempId(1))),
        width: MirWidth::Word,
        home: ax,
    }];
    if include_y_arg {
        params.push(MirArgHome::Reg(MirReg::Y));
        args.push(MirCallArg {
            value: MirValue::ConstU8(7),
            width: MirWidth::Byte,
            home: MirArgHome::Reg(MirReg::Y),
        });
        params.push(MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)));
        args.push(MirCallArg {
            value: MirValue::ConstU8(9),
            width: MirWidth::Byte,
            home: MirArgHome::FixedZeroPage(MirFixedZpSlot(0xA3)),
        });
    }
    ops.push(MirOp::Call {
        additional_results: Vec::new(),
        target: MirCallTarget::Routine(RoutineId(7)),
        abi: MirCallAbi {
            library: None,
            additional_results: Vec::new(),
            params,
            result: None,
            clobbers: MirRegisterSet::default(),
            preserves: MirRegisterSet::default(),
        },
        args,
        result: None,
        effects: MirEffects::default(),
    });
    ops
}

fn indexed_word_const_binary_ax_call_ops(
    op: MirBinaryOp,
    indexed_value_is_left: bool,
) -> Vec<MirOp> {
    let mut ops = indexed_word_ax_call_ops(false);
    let mut call = ops.pop().expect("call exists");
    let indexed = MirValue::Def(MirDef::VTemp(MirTempId(1)));
    let constant = MirValue::ConstU16(1);
    let (left, right) = if indexed_value_is_left {
        (indexed, constant)
    } else {
        (constant, indexed)
    };
    ops.push(MirOp::Binary {
        op,
        dst: MirDef::VTemp(MirTempId(3)),
        left,
        right,
        width: MirWidth::Word,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    });
    let MirOp::Call { args, .. } = &mut call else {
        panic!("expected call")
    };
    args[0].value = MirValue::Def(MirDef::VTemp(MirTempId(3)));
    ops.push(call);
    ops
}

#[test]
fn word_runtime_helpers_store_ax_directly_to_structured_word_destinations() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let target = MirMem::Global {
        id: crate::nir::SymbolId(7),
        offset: 2,
    };

    for (op, expected_helper) in [
        (MirBinaryOp::Mul, MirRuntimeHelper::Mul),
        (MirBinaryOp::Div, MirRuntimeHelper::Div),
        (MirBinaryOp::Mod, MirRuntimeHelper::Mod),
        (MirBinaryOp::Lsh, MirRuntimeHelper::Lsh),
        (MirBinaryOp::Rsh, MirRuntimeHelper::Rsh),
    ] {
        let result = MirDef::VTemp(MirTempId(900));
        let ops = vec![
            MirOp::Binary {
                op,
                dst: result.clone(),
                left: MirValue::PointerCell(MirMem::Local {
                    id: LocalId(90),
                    offset: 0,
                }),
                right: MirValue::ConstU16(3),
                width: MirWidth::Word,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Store {
                dst: MirAddr::Direct(target.clone()),
                src: MirValue::Def(result),
                width: MirWidth::Word,
            },
        ];
        let mut helpers = Vec::new();
        let mut out = Vec::new();

        assert_eq!(
            select_word_helper_store_consumer(
                &ops,
                0,
                &Mir6502Config::default(),
                &layout,
                &BTreeMap::new(),
                true,
                &mut helpers,
                &mut out,
            ),
            2,
            "{op:?}"
        );
        assert_eq!(helpers, vec![expected_helper.clone()], "{op:?}");
        assert!(
            out.iter().any(|selected| matches!(
                selected,
                MirOp::RuntimeHelper { helper, .. } if helper == &expected_helper
            )),
            "{op:?}: {out:#?}"
        );
        assert!(
            matches!(
                out.as_slice(),
                [
                    ..,
                    MirOp::Store {
                        dst: MirAddr::Direct(lo),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(hi),
                        src: MirValue::Def(MirDef::Reg(MirReg::X)),
                        width: MirWidth::Byte,
                    },
                ] if lo == &target && hi == &offset_mem(&target, 1)
            ),
            "{op:?}: {out:#?}"
        );
    }
}

fn paired_word_shift_call_ops(second_source: MirMem) -> Vec<MirOp> {
    let first_source = MirTempId(910);
    let first_result = MirTempId(911);
    let second_source_temp = MirTempId(912);
    let second_result = MirTempId(913);
    let second_truncated = MirTempId(914);
    vec![
        MirOp::Load {
            dst: MirDef::VTemp(first_source),
            src: MirAddr::Direct(MirMem::Global {
                id: SymbolId(20),
                offset: 0,
            }),
            width: MirWidth::Word,
        },
        MirOp::Binary {
            op: MirBinaryOp::Rsh,
            dst: MirDef::VTemp(first_result),
            left: MirValue::Def(MirDef::VTemp(first_source)),
            right: MirValue::ConstU8(7),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Load {
            dst: MirDef::VTemp(second_source_temp),
            src: MirAddr::Direct(second_source),
            width: MirWidth::Word,
        },
        MirOp::Binary {
            op: MirBinaryOp::Rsh,
            dst: MirDef::VTemp(second_result),
            left: MirValue::Def(MirDef::VTemp(second_source_temp)),
            right: MirValue::ConstU8(7),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Truncate {
            dst: MirDef::VTemp(second_truncated),
            src: MirValue::Def(MirDef::VTemp(second_result)),
            from_width: MirWidth::Word,
            to_width: MirWidth::Byte,
        },
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Builtin {
                name: "Point".to_string(),
                address: Some(0xA000),
            },
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: vec![
                    MirArgHome::RegisterPair {
                        lo: MirReg::A,
                        hi: MirReg::X,
                    },
                    MirArgHome::Reg(MirReg::Y),
                ],
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: vec![
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(first_result)),
                    width: MirWidth::Word,
                    home: MirArgHome::RegisterPair {
                        lo: MirReg::A,
                        hi: MirReg::X,
                    },
                },
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(second_truncated)),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::Y),
                },
            ],
            result: None,
            effects: MirEffects::default(),
        },
    ]
}

#[test]
fn paired_word_shifts_stage_ax_and_place_the_second_low_byte_in_y() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = paired_word_shift_call_ops(MirMem::Global {
        id: SymbolId(21),
        offset: 0,
    });
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(result.consumed, ops.len());
    assert_eq!(result.paired_word_shift_args, 1);
    assert_eq!(helpers, vec![MirRuntimeHelper::Rsh, MirRuntimeHelper::Rsh]);
    assert_eq!(
        out.iter()
            .filter(|op| matches!(op, MirOp::RuntimeHelper { .. }))
            .count(),
        2
    );
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        }
    )));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xA1))),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            ..
        }
    )));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        }
    )));
    assert!(out.iter().all(|op| !matches!(
        op,
        MirOp::Load {
            src: MirAddr::Direct(MirMem::Spill { .. }),
            ..
        } | MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill { .. }),
            ..
        }
    )));
    assert!(matches!(
        out.last(),
        Some(MirOp::Call { args, .. })
            if args.iter().map(|arg| arg.home.clone()).collect::<Vec<_>>() == vec![
                MirArgHome::Reg(MirReg::A),
                MirArgHome::Reg(MirReg::X),
                MirArgHome::Reg(MirReg::Y),
            ]
    ));
}

#[test]
fn paired_word_shifts_reject_second_source_overlapping_ax_staging() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = paired_word_shift_call_ops(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0)));
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(
        result,
        super::calls::CallArgExprMaterializeResult::default()
    );
    assert!(helpers.is_empty());
    assert!(out.is_empty());
}

#[test]
fn paired_word_shifts_keep_noncanonical_producer_order() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut original = paired_word_shift_call_ops(MirMem::Global {
        id: SymbolId(21),
        offset: 0,
    });
    let call = original.pop().expect("call exists");
    let mut ops = original[2..].to_vec();
    ops.extend_from_slice(&original[..2]);
    ops.push(call);
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    let result = try_materialize_call_arg_expr_producers(
        &ops,
        0,
        &Mir6502Config::optimized(),
        &layout,
        &mut helpers,
        &mut out,
    );

    assert_eq!(
        result,
        super::calls::CallArgExprMaterializeResult::default()
    );
    assert!(helpers.is_empty());
    assert!(out.is_empty());
}

#[test]
fn word_runtime_helper_store_keeps_a_result_used_after_the_store() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result = MirDef::VTemp(MirTempId(901));
    let ops = vec![
        MirOp::Binary {
            op: MirBinaryOp::Mul,
            dst: result.clone(),
            left: MirValue::ConstU16(11),
            right: MirValue::ConstU16(13),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local {
                id: LocalId(91),
                offset: 0,
            }),
            src: MirValue::Def(result.clone()),
            width: MirWidth::Word,
        },
        MirOp::Move {
            dst: MirDef::VTemp(MirTempId(902)),
            src: MirValue::Def(result),
            width: MirWidth::Word,
        },
    ];
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    assert_eq!(
        select_word_helper_store_consumer(
            &ops,
            0,
            &Mir6502Config::default(),
            &layout,
            &BTreeMap::new(),
            true,
            &mut helpers,
            &mut out,
        ),
        0
    );
    assert!(helpers.is_empty());
    assert!(out.is_empty());
}

#[test]
fn word_runtime_helper_store_rejects_absolute_destinations() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let result = MirDef::VTemp(MirTempId(903));
    let ops = vec![
        MirOp::Binary {
            op: MirBinaryOp::Mod,
            dst: result.clone(),
            left: MirValue::ConstU16(1000),
            right: MirValue::ConstU16(37),
            width: MirWidth::Word,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0xD000)),
            src: MirValue::Def(result),
            width: MirWidth::Word,
        },
    ];
    let mut helpers = Vec::new();
    let mut out = Vec::new();

    assert_eq!(
        select_word_helper_store_consumer(
            &ops,
            0,
            &Mir6502Config::default(),
            &layout,
            &BTreeMap::new(),
            true,
            &mut helpers,
            &mut out,
        ),
        0
    );
    assert!(helpers.is_empty());
    assert!(out.is_empty());
}
#[test]
fn analyzed_plain_base_reuse_preserves_alias_and_machine_barriers() {
    fn candidate(middle: Vec<MirOp>, trailing: Vec<MirOp>) -> MirRoutine {
        let mut r = indexed_address_reuse_test_routine(middle, trailing);
        for op in &mut r.blocks[0].ops {
            if matches!(op, MirOp::MaterializeIndexedAddress { .. }) {
                *op = MirOp::MaterializeAddress {
                    consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
                    value: pointer_value_from_mem(&MirMem::FixedZeroPage(MirFixedZpSlot(0xF0))),
                };
            }
        }
        r
    }
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let read = MirOp::LoadIndirect {
        consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
        dst: MirDef::Reg(MirReg::A),
        offset: 1,
    };
    let run = |r: &mut MirRoutine| {
        MirPostHomeRewriteDriver::default()
            .run_fixed_point(r, |r, c| {
                ssa_lite::discover_redundant_indexed_address_materializations(r, c, &layout)
            })
            .unwrap()
            .applied
    };
    assert_eq!(run(&mut candidate(vec![], vec![read.clone()])), 1);
    for barrier in [
        MirOp::StoreIndirect {
            consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
            src: MirValue::ConstU8(9),
            offset: 0,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xF1))),
            src: MirValue::ConstU8(9),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(u16::from(POINTER_SCRATCH_LO))),
            src: MirValue::ConstU8(9),
            width: MirWidth::Byte,
        },
        MirOp::Barrier {
            effects: MirEffects::default(),
        },
        MirOp::MachineBlock {
            id: crate::mir6502::ir::MirMachineBlockId(0),
            effects: MirEffects::default(),
        },
    ] {
        assert_eq!(run(&mut candidate(vec![barrier], vec![read.clone()])), 0);
    }
    assert_eq!(
        run(&mut candidate(
            vec![],
            vec![MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x4000)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte
            }]
        )),
        0
    );
    assert_eq!(
        run(&mut candidate(
            vec![],
            vec![MirOp::Binary {
                op: MirBinaryOp::Add,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::ConstU8(1),
                right: MirValue::ConstU8(2),
                width: MirWidth::Byte,
                carry_in: Some(MirCarryIn::FromPrevious),
                carry_out: MirCarryOut::Ignore
            }]
        )),
        0
    );
}

#[test]
fn plain_base_reuse_resolves_carriers_but_rejects_overwritten_source_cells() {
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let consumer = fixed_pointer_consumer(POINTER_SCRATCH_LO);
    let word = |lo, hi| MirValue::Word {
        lo: Box::new(lo),
        hi: Box::new(hi),
    };
    let first = MirOp::MaterializeAddress {
        consumer,
        value: word(
            MirValue::Def(MirDef::Reg(MirReg::A)),
            MirValue::Def(MirDef::Reg(MirReg::X)),
        ),
    };
    let second = MirOp::MaterializeAddress {
        consumer,
        value: word(MirValue::ConstU8(0), MirValue::ConstU8(0x50)),
    };
    let load = MirOp::LoadIndirect {
        consumer,
        dst: MirDef::Reg(MirReg::A),
        offset: 0,
    };
    let mut r = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".into(),
        params: vec![],
        terminator: MirTerminator::Return,
        ops: vec![
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 0,
                width: MirWidth::Byte,
            },
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value: 0x50,
                width: MirWidth::Byte,
            },
            first,
            load.clone(),
            second,
            load.clone(),
        ],
    }]);
    let run = |r: &mut MirRoutine| {
        MirPostHomeRewriteDriver::default()
            .run_fixed_point(r, |r, c| {
                ssa_lite::discover_redundant_indexed_address_materializations(r, c, &layout)
            })
            .unwrap()
            .applied
    };
    assert_eq!(run(&mut r), 1);
    let alias = MirOp::MaterializeAddress {
        consumer,
        value: word(
            MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0xF0))),
            MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(POINTER_SCRATCH_LO))),
        ),
    };
    r.blocks[0].ops = vec![alias.clone(), load.clone(), alias, load];
    assert_eq!(run(&mut r), 0);
}

#[test]
fn param_address_consumer_preserves_public_homes_and_barriers() {
    let param = |offset| MirMem::Param {
        id: ParamId(0),
        offset,
    };
    let word = MirValue::Word {
        lo: Box::new(MirValue::PointerCell(param(0))),
        hi: Box::new(MirValue::PointerCell(param(1))),
    };
    let prepare = MirOp::MaterializeIndexedAddress {
        consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
        base: word,
        index: MirValue::ConstU16(256),
        scale: 1,
    };
    let home = |offset, reg| MirOp::Store {
        dst: MirAddr::Direct(param(offset)),
        src: MirValue::Def(MirDef::Reg(reg)),
        width: MirWidth::Byte,
    };
    let mut r = ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".into(),
        params: vec![],
        terminator: MirTerminator::Return,
        ops: vec![home(0, MirReg::A), home(1, MirReg::X), prepare.clone()],
    }]);
    r.frame.params.push(MirStorageSlot {
        purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
        id: MirStorageId(0),
        name: Some("pointer".into()),
        storage: MirStorageClass::Scalar,
        storage_size: 2,
        scalar_width: Some(MirWidth::Word),
        base: MirStorageBase::Param(ParamId(0)),
        offset: 0,
        mutable: true,
        init: None,
    });
    let mut p = empty_test_program();
    p.routines[0] = r.clone();
    let layout = MaterializeLayout::new(&p, 0x3000);
    let run = |r: &mut MirRoutine| {
        MirPostHomeRewriteDriver::default()
            .run_fixed_point(r, |r, c| {
                calls::discover_param_address_consumers(r, c, &layout)
            })
            .unwrap()
            .applied
    };
    assert_eq!(run(&mut r), 1);
    assert!(matches!(r.blocks[0].ops[0], MirOp::Store { .. }));
    assert!(matches!(r.blocks[0].ops[1], MirOp::Store { .. }));
    assert!(
        matches!(&r.blocks[0].ops[2],MirOp::MaterializeIndexedAddress { base: MirValue::Word { lo, hi }, .. }
        if matches!(lo.as_ref(),MirValue::Def(MirDef::Reg(MirReg::A))) && matches!(hi.as_ref(),MirValue::Def(MirDef::Reg(MirReg::X))))
    );
    for barrier in [
        MirOp::Barrier {
            effects: MirEffects::default(),
        },
        MirOp::MachineBlock {
            id: crate::mir6502::ir::MirMachineBlockId(0),
            effects: MirEffects::default(),
        },
        MirOp::StoreIndirect {
            consumer: fixed_pointer_consumer(POINTER_SCRATCH_LO),
            src: MirValue::ConstU8(7),
            offset: 0,
        },
    ] {
        r.blocks[0].ops = vec![
            home(0, MirReg::A),
            home(1, MirReg::X),
            barrier,
            prepare.clone(),
        ];
        assert_eq!(run(&mut r), 0);
    }
    r.blocks[0].ops = vec![
        home(0, MirReg::A),
        home(1, MirReg::X),
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x3000)),
            src: MirValue::ConstU16(0x1234),
            width: MirWidth::Word,
        },
        prepare.clone(),
    ];
    assert_eq!(run(&mut r), 0);
    // A cannot supply the high byte after low-byte arithmetic overwrites it.
    r.blocks[0].ops = vec![home(0, MirReg::X), home(1, MirReg::A), prepare.clone()];
    assert_eq!(run(&mut r), 0);
    // Final placement must also exclude aliases with the scratch pointer.
    let overlapping = MaterializeLayout::new(&p, u16::from(POINTER_SCRATCH_LO));
    r.blocks[0].ops = vec![home(0, MirReg::A), home(1, MirReg::X), prepare];
    assert_eq!(
        MirPostHomeRewriteDriver::default()
            .run_fixed_point(&mut r, |r, c| calls::discover_param_address_consumers(
                r,
                c,
                &overlapping
            ))
            .unwrap()
            .applied,
        0
    );
}

#[path = "callee_entry_flags_measurements.rs"]
mod callee_entry_flags_measurements;

#[path = "argument_x_bitwise_measurements.rs"]
mod argument_x_bitwise_measurements;

#[atari_test::case]
fn standalone_callee_first_branch_storage() {
    let eligible = |r: &MirRoutine, enabled| branch_storage::plan(r, enabled).flags;
    use crate::mir6502::{lower_program, selection::transaction_tests::source};

    let mut r = lower_program(&source("PROC Main() RETURN")).unwrap().routines.remove(0);
    r.frame.spills = vec![MirSpillId(0)];
    for (op, k, test) in [
        (MirCompareOp::Eq, 1, MirFlagTest::ZSet),
        (MirCompareOp::Ne, 0, MirFlagTest::ZClear),
        (MirCompareOp::Lt, 2, MirFlagTest::CClear),
        (MirCompareOp::Ge, 255, MirFlagTest::CSet),
        (MirCompareOp::Le, 254, MirFlagTest::CClear),
        (MirCompareOp::Gt, 254, MirFlagTest::CSet),
    ] {
        r.blocks = byte_constant_compare_blocks(op, k);
        assert!(eligible(&r, false).is_empty());
        assert_eq!(eligible(&r, true).len(), 1);
        let b = &r.blocks[0];
        let (flag, rewrite) = temps::compare_temp_branch_plan(&b.ops[0], MirTempId(0)).unwrap();
        assert_eq!(flag, test);
        if matches!(op, MirCompareOp::Le | MirCompareOp::Gt) {
            assert!(matches!(rewrite, Some((_, MirValue::ConstU8(255)))));
            r.blocks = byte_constant_compare_blocks(op, 255);
            assert!(eligible(&r, true).is_empty());
        }
    }

    r.blocks = byte_constant_compare_blocks(MirCompareOp::Eq, 0);
    if let MirOp::Compare { right, .. } = &mut r.blocks[0].ops[0] {
        *right = MirValue::PointerCell(MirMem::Absolute(0x680));
    }
    assert_eq!(eligible(&r, true).len(), 1);
    let load = |src| MirOp::Load {
        src: MirAddr::Direct(src), dst: MirDef::Reg(MirReg::X), width: MirWidth::Byte,
    };
    for case in 0..8 {
        let mut bad = r.clone();
        let other = bad.blocks[0].ops[0].clone();
        match case {
            0 => bad.blocks[1].ops.push(other),
            1 => bad.blocks[2].ops.push(MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x690)),
                src: MirValue::Def(MirDef::VTempByte { id: MirTempId(0), byte: 1 }),
                width: MirWidth::Byte,
            }),
            2 => bad.blocks[1].ops.push(load(MirMem::Spill { id: MirSpillId(0), offset: 0 })),
            3 => bad.blocks[0].ops.push(load(MirMem::Absolute(0x690))),
            4 => if let MirOp::Compare { signed, .. } = &mut bad.blocks[0].ops[0] {
                *signed = true;
            },
            5 => if let MirOp::Compare { width, .. } = &mut bad.blocks[0].ops[0] {
                *width = MirWidth::Word;
            },
            6 => {
                let ptr = |addr| MirAddressConsumer::IndirectIndexedY(
                    MirPointerPair::Fixed { lo: MirFixedZpSlot(addr) });
                bad.blocks[0].ops[0] = MirOp::CompareIndirectBytes {
                    dst: MirCondDest::Temp(MirTempId(0)), op: MirCompareOp::Eq,
                    left: ptr(0xe0), right: ptr(0xe2), offset: 0, signed: false,
                };
            }
            _ => bad.frame.spills.clear(),
        }
        assert!(eligible(&bad, true).is_empty(), "case {case}");
    }
}

#[atari_test::case]
fn standalone_callee_first_branch_spill_budget() {
    use crate::mir6502::{lower_program, selection::transaction_tests::source};
    let mut r = lower_program(&source("PROC Main() RETURN"))
        .unwrap()
        .routines
        .remove(0);
    r.blocks = byte_constant_compare_blocks(MirCompareOp::Eq, 1);
    r.frame.spills = vec![MirSpillId(0)];
    let spill = MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    };
    let check = |r: &MirRoutine, enabled, flags, count| {
        let plan = branch_storage::plan(r, enabled);
        assert_eq!(plan.flags.len(), flags);
        assert_eq!(plan.spills.frame, count);
        let mut selected = r.clone();
        branch_storage::select_reference(&mut selected, enabled);
        spills::prune_unused_spills(&mut selected);
        assert_eq!(selected.frame.spills.len(), count);
        let reserved = |source: &[MirFixedZpSlot]| {
            zp::spill_reservations(&r.frame, source, plan.spills.local).collect::<Vec<_>>()
        };
        let pool: Vec<_> = (0xe0..=0xef).map(MirFixedZpSlot).collect();
        assert!(reserved(&pool).is_empty());
        assert_eq!(reserved(&pool[..15]), vec![0xef; count]);
    };
    check(&r, false, 0, 1);
    check(&r, true, 1, 0);

    // The logical comparison can stay in flags even if a different store
    // still needs the spill. Taking its address also retains the slot.
    r.blocks[1].ops.push(MirOp::Store {
        dst: MirAddr::Direct(spill.clone()),
        src: MirValue::ConstU8(7),
        width: MirWidth::Byte,
    });
    check(&r, true, 1, 1);
    r.blocks[1].ops[0] = MirOp::Move {
        dst: MirDef::Reg(MirReg::X),
        src: MirValue::StorageAddrByte {
            mem: spill,
            byte: 0,
        },
        width: MirWidth::Byte,
    };
    check(&r, true, 0, 1);
    r.blocks[1].ops.clear();
    r.frame.spills.push(MirSpillId(0));
    assert_eq!(branch_storage::plan(&r, true).spills.frame, 2);
}

#[atari_test::case]
fn standalone_callee_first_branch_exit_writes() {
    use crate::mir6502::{
        analysis::known_callees::MirKnownMemoryWrites,
        lower_program,
        selection::{interface::compiled::Published, transaction_tests::source},
    };
    let n = source(
        "BYTE output=$680 PROC Leaf() output=1 RETURN
         PROC Left() Leaf() RETURN PROC Right() Leaf() RETURN
         PROC Main() Left() Right() RETURN",
    );
    let mut p = lower_program(&n).unwrap();
    let leaf = &mut p.routines[0];
    leaf.blocks = byte_constant_compare_blocks(MirCompareOp::Gt, 254);
    leaf.frame.spills = vec![MirSpillId(0)];
    let byte = MirMem::FixedZeroPage(MirFixedZpSlot(0xe4));
    leaf.blocks[1].ops.push(MirOp::Store {
        dst: MirAddr::Direct(byte.clone()),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    // If the caller is visited before its child, it cannot publish the
    // smaller budget even for an otherwise eligible comparison.
    let mut open = p.clone();
    let call = open.routines[1].blocks.iter().flat_map(|b| &b.ops)
        .find(|op| matches!(op, MirOp::Call { .. })).unwrap().clone();
    open.routines[1].blocks = byte_constant_compare_blocks(MirCompareOp::Eq, 1);
    open.routines[1].blocks[1].ops.push(call);
    open.routines[1].frame.spills = vec![MirSpillId(0)];
    assert_eq!(branch_storage::plan(&open.routines[1], true).spills.frame, 0);
    let mut early = Published::new(&open, 0x3000, true);
    assert_eq!(early.publish(&open, 1, &trace::Trace::disabled()), 1);
    assert!(early.exits.get(open.routines[1].id).is_none());

    let check = |p: &MirProgram, enabled, expected| {
        let mut compiled = Published::new(p, 0x3000, enabled);
        for (i, r) in p.routines.iter().enumerate() {
            let count = compiled.publish(p, i, &trace::Trace::disabled());
            assert_eq!(count, usize::from(i == 0 && !enabled));
            assert_eq!(compiled.exits.get(r.id).unwrap().writes(), &expected, "{}", r.name);
        }
        compiled.check(p);
    };
    check(&p, false, MirKnownMemoryWrites::Unknown);
    check(&p, true, MirKnownMemoryWrites::Exact(vec![byte]));
    let effects = p.routines[0].effects.clone();
    p.routines[0].blocks[2].ops.push(MirOp::Barrier { effects });
    check(&p, true, MirKnownMemoryWrites::Unknown);
}

#[atari_test::case]
fn standalone_callee_first_spill_scope() {
    use crate::mir6502::{
        lower_program,
        selection::{interface::compiled::Published, transaction_tests::source},
    };
    let mut p = lower_program(&source("PROC Main() RETURN")).unwrap();
    let r = &mut p.routines[0];
    let id = MirSpillId(6);
    let cell = MirAddr::Direct(MirMem::Spill { id, offset: 0 });
    let store = MirOp::Store {
        dst: cell.clone(),
        src: MirValue::ConstU8(7),
        width: MirWidth::Byte,
    };
    let load = MirOp::Load {
        src: cell,
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
    };
    r.frame.spills = vec![id];
    r.blocks = byte_constant_compare_blocks(MirCompareOp::Eq, 1);
    r.blocks.truncate(2);
    r.blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(MirBlockId(1)));
    r.blocks[0].ops = vec![store.clone()];
    r.blocks[1].ops = vec![load.clone(), load.clone()];

    let budget = |p: &MirProgram, enabled| {
        let mut compiled = Published::new(p, 0x3000, enabled);
        let counts = compiled.queue(p, 0, &trace::Trace::disabled());
        (counts.frame, counts.local)
    };
    assert_eq!(budget(&p, true), (1, 0));
    assert_eq!(budget(&p, false), (1, 1));
    let mut selected = p.clone();
    assert!(spills::lower_block_local_byte_spills_to_zero_page(&mut selected).is_empty());
    assert_eq!(selected.routines[0].frame.spills, [id]);

    // Repeated reads only count once. Uncertain claims stay reserved.
    let mut duplicate = p.clone();
    duplicate.routines[0].frame.spills.push(id);
    assert_eq!(budget(&duplicate, true), (2, 2));
    let mut opaque = p.clone();
    opaque.routines[0].blocks[1].ops.push(MirOp::MachineBlock {
        id: MirMachineBlockId(0),
        effects: MirEffects { opaque: true, ..Default::default() },
    });
    assert_eq!(budget(&opaque, true), (1, 1));
    p.routines[0].blocks[0].ops.clear();
    assert_eq!(budget(&p, true), (1, 1));
    p.routines[0].blocks[1].ops = vec![store, load];
    assert_eq!(budget(&p, true), (1, 1));
    assert!(!spills::lower_block_local_byte_spills_to_zero_page(&mut p).is_empty());
}
