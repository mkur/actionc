use super::*;

fn load(reg: MirReg, mem: MirMem) -> MirOp {
    MirOp::Load {
        src: MirAddr::Direct(mem),
        dst: MirDef::Reg(reg),
        width: MirWidth::Byte,
    }
}

fn spill() -> MirMem {
    MirMem::Spill {
        id: MirSpillId(6),
        offset: 0,
    }
}

// Two successive loops share a spill after frame coloring.
fn loops() -> MirProgram {
    let mut p = empty_test_program();
    let r = &mut p.routines[0];
    r.frame.spills.push(MirSpillId(6));
    let block = |id, ops, terminator| MirBlock {
        id: MirBlockId(id),
        label: format!("b{id}"),
        params: vec![],
        ops,
        terminator,
    };
    let jump = |id| MirTerminator::Jump(MirEdge::plain(MirBlockId(id)));
    for pre in [0, 3] {
        r.blocks.push(block(
            pre,
            vec![
                load(MirReg::A, MirMem::Absolute(0x50 + pre as u16)),
                MirOp::Store {
                    dst: MirAddr::Direct(spill()),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            jump(pre + 1),
        ));
        r.blocks.push(block(
            pre + 1,
            vec![
                load(MirReg::A, spill()),
                MirOp::Compare {
                    dst: MirCondDest::Flags,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    op: MirCompareOp::Ge,
                    right: MirValue::PointerCell(MirMem::Absolute(0x60)),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ],
            MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::CSet),
                then_edge: MirEdge::plain(MirBlockId(pre + 2)),
                else_edge: MirEdge::plain(MirBlockId(pre + 3)),
            },
        ));
        r.blocks.push(block(
            pre + 2,
            vec![MirOp::UpdateMem {
                op: MirUpdateOp::Inc,
                mem: MirMem::Absolute(0x60),
                width: MirWidth::Byte,
            }],
            jump(pre + 1),
        ));
    }
    r.blocks.push(block(
        6,
        vec![
            load(MirReg::X, MirMem::Absolute(0x70)),
            load(MirReg::A, MirMem::Absolute(0x71)),
        ],
        MirTerminator::Return,
    ));
    p
}

fn select(p: &mut MirProgram) {
    let layout = MaterializeLayout::new(p, 0x3000);
    limit_register::select(p, &layout, &mut MirPeepholeStats::default());
}

#[test]
fn captured_limit_in_x_retires_the_complete_shared_cell() {
    let mut p = loops();
    select(&mut p);
    let r = &p.routines[0];
    assert!(r.frame.spills.is_empty());
    for i in [0, 3] {
        assert_eq!(
            r.blocks[i].ops,
            [load(MirReg::X, MirMem::Absolute(0x50 + i as u16))]
        );
        assert!(matches!(
            r.blocks[i + 1].ops.as_slice(),
            [MirOp::Compare {
                left: MirValue::Def(MirDef::Reg(MirReg::X)),
                right: MirValue::PointerCell(MirMem::Absolute(0x60)),
                ..
            }]
        ));
    }
}

#[test]
fn captured_limit_in_x_keeps_shared_cell_on_one_unsafe_path() {
    let unchanged = |mut p: MirProgram| {
        let before = p.clone();
        select(&mut p);
        assert_eq!(p.routines[0].blocks, before.routines[0].blocks);
        assert_eq!(p.routines[0].frame.spills, [MirSpillId(6)]);
    };
    for op in [
        load(MirReg::X, MirMem::Absolute(0x68)),
        load(MirReg::Y, spill()),
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x69)),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        },
        MirOp::RuntimeHelper {
            helper: MirRuntimeHelper::Mul,
            args: vec![],
            result: None,
            additional_results: vec![],
            effects: MirEffects::default(),
            factor: None,
        },
        MirOp::Barrier {
            effects: MirEffects::default(),
        },
    ] {
        let mut p = loops();
        p.routines[0].blocks[5].ops.push(op);
        unchanged(p);
    }
    let mut p = loops();
    let MirTerminator::Branch { cond, .. } = &mut p.routines[0].blocks[4].terminator else {
        unreachable!()
    };
    *cond = MirCond::BoolValue(MirValue::Def(MirDef::Reg(MirReg::A)));
    unchanged(p);
    let mut p = loops();
    p.routines[0].blocks[6].ops.clear(); // X is observable at return.
    unchanged(p);
    let mut p = loops();
    p.routines[0].blocks[0].ops.clear(); // One path has no definition.
    unchanged(p);
    let mut p = loops();
    p.routines[0].blocks[6].ops.push(MirOp::Move {
        dst: MirDef::Reg(MirReg::Y),
        src: MirValue::StorageAddrByte {
            mem: spill(),
            byte: 0,
        },
        width: MirWidth::Byte,
    });
    unchanged(p);
}

#[test]
fn captured_limit_in_x_restores_a_when_either_edge_reads_it() {
    for successor in [2, 3] {
        let mut p = loops();
        p.routines[0].blocks[successor].ops.insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x69)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        );
        select(&mut p);
        let r = &p.routines[0];
        assert!(r.frame.spills.is_empty());
        assert!(matches!(
            r.blocks[1].ops.as_slice(),
            [
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirValue::Def(MirDef::Reg(MirReg::X)),
                    ..
                },
                MirOp::Compare {
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    ..
                }
            ]
        ));
        assert_eq!(r.blocks[4].ops.len(), 1);
    }
}
