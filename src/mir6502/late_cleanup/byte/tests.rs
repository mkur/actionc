use super::super::tests::{clean, imm, load, program};
use super::*;
use crate::compiler::{OptimizationGoal, Runtime};

fn config() -> Mir6502Config {
    Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    }
}

fn compare(test: MirFlagTest, fused: bool) -> MirProgram {
    let mut p = program(vec![
        load(MirMem::Absolute(0x600)),
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            signed: false,
        },
    ]);
    let blocks = &mut p.routines[0].blocks;
    for id in 1..=2 {
        let mut b = blocks[0].clone();
        b.id = MirBlockId(id);
        b.label = format!("arm{id}");
        b.ops = vec![imm(id as u16)];
        blocks.push(b);
    }
    let cond = if fused {
        MirCond::FusedCompare {
            producer: MirOpRef {
                block: MirBlockId(0),
                op_index: 1,
            },
            flag_test: test,
        }
    } else {
        MirCond::FlagTest(test)
    };
    blocks[0].terminator = MirTerminator::Branch {
        cond,
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    };
    p
}

#[test]
fn logical_edges_and_zero_tests_cover_the_unsigned_byte_domain() {
    use MirFlagTest::*;
    for (old, new) in [(CClear, ZSet), (CSet, ZClear)] {
        for fused in [true, false] {
            let mut p = compare(old.clone(), fused);
            let mut expected = p.clone();
            let b = &mut expected.routines[0].blocks[0];
            b.ops.pop();
            let MirTerminator::Branch { cond, .. } = &mut b.terminator else {
                unreachable!()
            };
            *cond = MirCond::FlagTest(new.clone());
            assert_eq!(
                apply(&mut p, &config(), &Trace::disabled())
                    .unwrap()
                    .comparisons
                    .len(),
                1
            );
            assert_eq!(p, expected);
            for v in 0..=u8::MAX {
                assert_eq!((v >= 1) == (old == CSet), (v == 0) == (new == ZSet));
            }
        }
    }
}

#[test]
fn either_arm_can_observe_compare_flags() {
    for edge in [1, 2] {
        for test in [MirFlagTest::CSet, MirFlagTest::NSet, MirFlagTest::ZClear] {
            let mut p = compare(MirFlagTest::CClear, true);
            let b = &mut p.routines[0].blocks[edge];
            b.ops.clear();
            b.terminator = MirTerminator::Branch {
                cond: MirCond::FlagTest(test),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            };
            assert!(
                apply(&mut p, &config(), &Trace::disabled())
                    .unwrap()
                    .comparisons
                    .is_empty()
            );
        }
    }
}

#[test]
fn only_an_exact_immediate_unsigned_byte_guard_is_eligible() {
    for change in 0..6 {
        let mut p = compare(MirFlagTest::CClear, true);
        let b = &mut p.routines[0].blocks[0];
        let MirOp::Compare {
            signed,
            width,
            right,
            ..
        } = &mut b.ops[1]
        else {
            unreachable!()
        };
        let MirTerminator::Branch {
            cond: MirCond::FusedCompare { producer, .. },
            ..
        } = &mut b.terminator
        else {
            unreachable!()
        };
        match change {
            0 => *signed = true,
            1 => *width = MirWidth::Word,
            2 => *right = MirValue::ConstU8(2),
            3 => producer.op_index = 0,
            4 => producer.block = MirBlockId(1),
            _ => b.ops.push(imm(0)),
        }
        assert!(zero_test(b).is_none());
    }
}

#[test]
fn comparison_alone_can_pay_for_the_size_transaction() {
    let mut p = compare(MirFlagTest::CClear, true);
    p.routines[0].frame.spills.clear();
    let history = clean(&p);
    for goal in [
        OptimizationGoal::Size,
        OptimizationGoal::Balanced,
        OptimizationGoal::Speed,
    ] {
        let cfg = Mir6502Config {
            optimization_goal: goal,
            enable_late_dead_register_cleanup: false,
            ..config()
        };
        let result = super::super::select(
            p.clone(),
            &history,
            None,
            &cfg,
            0x3000,
            Runtime::ActionCart,
            &Trace::disabled(),
        )
        .unwrap();
        assert_eq!(result != p, goal == OptimizationGoal::Size);
    }
}
