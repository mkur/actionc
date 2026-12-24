use super::ranges::tests::{glob, object};
use super::*;

fn branch(cond: MirCond, t: u32, f: u32) -> MirTerminator {
    MirTerminator::Branch {
        cond,
        then_edge: MirEdge::plain(MirBlockId(t)),
        else_edge: MirEdge::plain(MirBlockId(f)),
    }
}

fn comparison(index: MirReg) -> (MirProgram, MirPhysicalMemory) {
    let (mut p, m) = object(0x8000, 257);
    let b = &mut p.routines[0].blocks;
    for i in 1..4 {
        let mut more = b[0].clone();
        more.id = MirBlockId(i);
        b.push(more);
    }
    b[0].ops.push(MirOp::CompareDirectIndexedBytes {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Lt,
        left: glob(1),
        right: glob(0),
        index,
        signed: false,
    });
    b[0].terminator = branch(
        MirCond::FusedCompare {
            producer: MirOpRef {
                block: MirBlockId(0),
                op_index: 0,
            },
            flag_test: MirFlagTest::CClear,
        },
        1,
        2,
    );
    b[1].ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
        src: if index == MirReg::X {
            MirAddr::AbsoluteIndexedX { base: glob(1) }
        } else {
            MirAddr::AbsoluteIndexedY { base: glob(1) }
        },
    });
    (p, m)
}

fn count(p: &MirProgram, m: &MirPhysicalMemory) -> usize {
    apply(&mut p.clone(), Some(m), &Trace::disabled())
        .unwrap()
        .len()
}

#[test]
fn continuity_needs_neither_a_constant_index_nor_dead_carry() {
    for index in [MirReg::X, MirReg::Y] {
        let (mut p, m) = comparison(index);
        assert_eq!(count(&p, &m), 1);
        for (flag, n) in [
            (MirFlagTest::NSet, 0),
            (MirFlagTest::ZClear, 0),
            (MirFlagTest::CSet, 1),
            (MirFlagTest::VSet, 1),
        ] {
            p.routines[0].blocks[1].terminator = branch(MirCond::FlagTest(flag), 2, 3);
            assert_eq!(count(&p, &m), n);
        }
        if let MirTerminator::Branch {
            then_edge,
            else_edge,
            ..
        } = &mut p.routines[0].blocks[0].terminator
        {
            std::mem::swap(then_edge, else_edge);
        }
        assert_eq!(count(&p, &m), 1);
        p.routines[0].blocks[2].terminator = MirTerminator::Jump(MirEdge::plain(MirBlockId(1)));
        assert_eq!(count(&p, &m), 0);
    }
}

#[test]
fn indexed_identity_requires_the_exact_left_operand_and_edge() {
    let (p, m) = comparison(MirReg::X);
    for change in 0..7 {
        let mut q = p.clone();
        let b = &mut q.routines[0].blocks;
        match change {
            0 => {
                if let MirOp::CompareDirectIndexedBytes { left, right, .. } = &mut b[0].ops[0] {
                    std::mem::swap(left, right)
                }
            }
            1 => {
                if let MirOp::CompareDirectIndexedBytes { signed, .. } = &mut b[0].ops[0] {
                    *signed = true
                }
            }
            2 => {
                if let MirOp::CompareDirectIndexedBytes { dst, .. } = &mut b[0].ops[0] {
                    *dst = MirCondDest::Temp(MirTempId(0))
                }
            }
            3 => {
                if let MirOp::Load { src, .. } = &mut b[1].ops[0] {
                    *src = MirAddr::AbsoluteIndexedY { base: glob(1) }
                }
            }
            4 => b[1].ops.insert(
                0,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::X),
                    value: 1,
                    width: MirWidth::Byte,
                },
            ),
            5 => b[1].terminator = MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            _ => {
                if let MirTerminator::Branch {
                    cond: MirCond::FusedCompare { producer, .. },
                    ..
                } = &mut b[0].terminator
                {
                    producer.op_index = 1
                }
            }
        }
        assert_eq!(count(&q, &m), 0, "change {change}");
    }
}
