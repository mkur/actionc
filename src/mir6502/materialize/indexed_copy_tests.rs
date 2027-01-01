use super::*;

fn copy_ops(index_width: MirWidth, element_size: u16) -> Vec<MirOp> {
    vec![
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(0)),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(0),
                offset: 0,
            }),
            width: index_width,
        },
        MirOp::Load {
            dst: MirDef::VTemp(MirTempId(1)),
            src: MirAddr::ComputedIndex {
                base: MirValue::ConstU16(0x70F0),
                index: MirValue::Def(MirDef::VTemp(MirTempId(0))),
                elem_size: element_size,
                offset: 3,
            },
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::ComputedIndex {
                base: pointer_value_from_mem(&MirMem::Param {
                    id: ParamId(1),
                    offset: 0,
                }),
                index: MirValue::ConstU8(255),
                elem_size: 1,
                offset: 0,
            },
            src: MirValue::Def(MirDef::VTemp(MirTempId(1))),
            width: MirWidth::Byte,
        },
    ]
}

#[test]
fn indexed_byte_copy_selects_static_source_without_a_second_pointer() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let ops = copy_ops(MirWidth::Byte, 1);
    let mut out = Vec::new();
    assert_eq!(
        try_fuse_indexed_byte_copy(
            &ops,
            1,
            &layout,
            &indexes::DelayedByteIndexPlan::empty(),
            &mut out
        ),
        2
    );
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Load {
            src: MirAddr::AbsoluteIndexedY {
                base: MirMem::Absolute(0x70F3)
            },
            ..
        }
    )));
    assert!(
        !out.iter()
            .any(|op| matches!(op, MirOp::LoadIndirect { .. }))
    );
    assert!(matches!(
        out.last(),
        Some(MirOp::StoreIndirect {
            consumer: DEST_POINTER_PAIR,
            ..
        })
    ));
}

#[test]
fn indexed_byte_copy_keeps_word_indexes_and_scaled_elements_on_the_general_path() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    for (width, size) in [(MirWidth::Word, 1), (MirWidth::Byte, 2)] {
        let ops = copy_ops(width, size);
        let mut out = Vec::new();
        assert_eq!(
            try_fuse_indexed_byte_copy(
                &ops,
                1,
                &layout,
                &indexes::DelayedByteIndexPlan::empty(),
                &mut out
            ),
            2
        );
        assert!(!out.iter().any(|op| matches!(
            op,
            MirOp::Load {
                src: MirAddr::AbsoluteIndexedY { .. },
                ..
            }
        )));
        assert!(
            out.iter()
                .any(|op| matches!(op, MirOp::LoadIndirect { .. }))
        );
    }
}

#[test]
fn indexed_byte_copy_evaluates_delayed_byte_wrapping_before_the_table_address() {
    let program = empty_test_program();
    let layout = MaterializeLayout::new(&program, 0x3000);
    let mut ops = copy_ops(MirWidth::Byte, 1);
    ops.insert(
        1,
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::VTemp(MirTempId(2)),
            left: MirValue::Def(MirDef::VTemp(MirTempId(0))),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        },
    );
    let MirOp::Load {
        src: MirAddr::ComputedIndex { index, .. },
        ..
    } = &mut ops[2]
    else {
        panic!()
    };
    let delayed_index = MirValue::Def(MirDef::VTemp(MirTempId(2)));
    *index = delayed_index.clone();
    let delayed = indexes::collect_delayed_byte_index_plan(&ops);
    assert!(delayed.expr_for_value(&delayed_index).is_some());
    let mut out = Vec::new();
    assert_eq!(
        try_fuse_indexed_byte_copy(&ops, 2, &layout, &delayed, &mut out),
        2
    );
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Binary {
            op: MirBinaryOp::Add,
            width: MirWidth::Byte,
            right: MirValue::ConstU8(1),
            ..
        }
    )));
    assert!(out.iter().any(|op| matches!(
        op,
        MirOp::Load {
            src: MirAddr::AbsoluteIndexedY {
                base: MirMem::Absolute(0x70F3)
            },
            ..
        }
    )));
}

#[test]
fn direct_static_copy_requires_byte_indices_and_an_ordinary_bus_range() {
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let select =
        |ops: &[MirOp]| indexes::static_byte_copy(ops, 1, &layout, &collect_temp_widths(ops));
    let make = |width, scale, address| {
        let mut ops = copy_ops(width, scale);
        assert!(select(&ops).is_none()); // pointer destination
        let MirOp::Store {
            dst: MirAddr::ComputedIndex { base, index, .. },
            ..
        } = &mut ops[2]
        else {
            unreachable!()
        };
        *base = MirValue::ConstU16(address);
        *index = MirValue::Def(MirDef::VTemp(MirTempId(0)));
        ops
    };
    let shared = make(MirWidth::Byte, 1, 0x70ff);
    assert_eq!(select(&shared).unwrap().stat, "static-shared-index-copy");
    assert!(select(&make(MirWidth::Word, 1, 0x5000)).is_none());
    assert!(select(&make(MirWidth::Byte, 2, 0x5000)).is_none());
    for address in [0x00aa, 0x7f02, 0xd000, 0xfffc] {
        assert!(select(&make(MirWidth::Byte, 1, address)).is_none());
    }
    let mut distinct = shared;
    let MirOp::Store {
        dst: MirAddr::ComputedIndex { index, .. },
        ..
    } = &mut distinct[2]
    else {
        unreachable!()
    };
    *index = MirValue::Def(MirDef::VTemp(MirTempId(1)));
    assert!(select(&distinct).is_none());
    let MirOp::Store {
        dst: MirAddr::ComputedIndex { index, .. },
        ..
    } = &mut distinct[2]
    else {
        unreachable!()
    };
    *index = MirValue::ConstU8(255);
    assert_eq!(
        select(&distinct).unwrap().stat,
        "static-distinct-index-copy"
    );
}

fn single_block(ops: Vec<MirOp>) -> MirRoutine {
    ssa_lite_edge_test_routine(vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".into(),
        params: Vec::new(),
        ops,
        terminator: MirTerminator::Return,
    }])
}

fn branch_on_zero(r: &mut MirRoutine) {
    for id in [1, 2] {
        r.blocks.push(MirBlock {
            id: MirBlockId(id),
            ops: Vec::new(),
            ..r.blocks[0].clone()
        });
    }
    r.blocks[0].terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    };
}

#[test]
fn separate_indices_require_dead_x_flags_and_loaded_byte() {
    use crate::mir6502::analysis::prehome::PreHomeAnalysisSnapshot;
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let selected = |r: &MirRoutine| {
        let snapshot = PreHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
        let ctx = PreHomeRewriteContext::new(&snapshot);
        discover_index_rewrites(r, &ctx, &layout, true)
            .iter()
            .any(|plan| plan.stat == "static-distinct-index-copy")
    };
    let mut ops = copy_ops(MirWidth::Byte, 1);
    let MirOp::Store {
        dst: MirAddr::ComputedIndex { base, .. },
        ..
    } = &mut ops[2]
    else {
        unreachable!()
    };
    *base = MirValue::ConstU16(0x5000);
    let mut r = single_block(ops);
    assert!(selected(&r));
    for def in [MirDef::Reg(MirReg::X), MirDef::VTemp(MirTempId(1))] {
        let mut live = r.clone();
        live.blocks[0].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x600)),
            src: MirValue::Def(def),
            width: MirWidth::Byte,
        });
        assert!(!selected(&live));
    }
    branch_on_zero(&mut r);
    assert!(!selected(&r));
}

#[test]
fn masked_merge_requires_disjoint_live_inputs_and_unobserved_staging() {
    let zp = |i| MirMem::ZeroPage(MirZpSlot(i));
    let a = MirValue::Def(MirDef::Reg(MirReg::A));
    let load = |reg, i| MirOp::Load {
        src: MirAddr::Direct(zp(i)),
        dst: MirDef::Reg(reg),
        width: MirWidth::Byte,
    };
    let read = |address| MirOp::Load {
        src: MirAddr::AbsoluteIndexedY {
            base: MirMem::Absolute(address),
        },
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
    };
    let save = |i| MirOp::Store {
        src: a.clone(),
        dst: MirAddr::Direct(zp(i)),
        width: MirWidth::Byte,
    };
    let logic = |op, i| MirOp::Binary {
        op,
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
        left: a.clone(),
        right: MirValue::PointerCell(zp(i)),
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    };
    let mut r = single_block(vec![
        load(MirReg::Y, 0),
        read(0x5000),
        save(2),
        load(MirReg::Y, 1),
        read(0x5100),
        save(3),
        load(MirReg::A, 2),
        logic(MirBinaryOp::And, 3),
        save(2),
        load(MirReg::Y, 1),
        read(0x5200),
        save(3),
        load(MirReg::A, 2),
        logic(MirBinaryOp::Or, 3),
        load(MirReg::Y, 0),
        MirOp::Store {
            dst: MirAddr::AbsoluteIndexedY {
                base: MirMem::Absolute(0x5000),
            },
            src: a.clone(),
            width: MirWidth::Byte,
        },
    ]);
    r.frame.zero_page_allocations = (0..4)
        .map(|i| MirZpAllocation {
            slot: MirZpSlot(i),
            start: MirFixedZpSlot(0xE0 + i as u8),
            size: 1,
        })
        .collect();
    let layout = MaterializeLayout::new(&empty_test_program(), 0x3000);
    let selected = |mut r: MirRoutine| {
        indexes::masked::select(&mut r, &layout, &mut MirPeepholeStats::default()).unwrap();
        r.blocks[0]
            .ops
            .iter()
            .any(|op| matches!(op, MirOp::BinaryDirectIndexedByte { .. }))
    };
    assert!(selected(r.clone()));
    let mut aliased = r.clone();
    aliased.frame.zero_page_allocations[2].start = MirFixedZpSlot(0xe1);
    assert!(!selected(aliased));
    let mut observed = r.clone();
    observed.blocks[0].ops.push(load(MirReg::A, 2));
    assert!(!selected(observed));
    let mut changed = r.clone();
    changed.blocks[0].ops.insert(9, save(1));
    assert!(!selected(changed));
    branch_on_zero(&mut r);
    assert!(!selected(r));
}
