use super::super::tests::{clean, imm, load, program};
use super::*;
use crate::compiler::{OptimizationGoal, Runtime};

fn compare(test: MirFlagTest, fused: bool) -> MirProgram {
    let mut p = program(vec![
        load(MirMem::Absolute(0x600)),
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: if test == MirFlagTest::CSet {
                MirCompareOp::Ge
            } else {
                MirCompareOp::Lt
            },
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
                apply(None, &mut p, &Mir6502Config::optimized(), &Trace::disabled())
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
                apply(None, &mut p, &Mir6502Config::optimized(), &Trace::disabled())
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
fn comparison_alone_pays_for_late_cleanup_under_every_goal() {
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
            ..Mir6502Config::optimized()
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
        let b = &result.routines[0].blocks[0];
        assert_eq!(b.ops, p.routines[0].blocks[0].ops[..1], "{goal:?}");
        assert!(matches!(
            b.terminator,
            MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                ..
            }
        ));
        let mut unchanged = p.clone();
        let disabled = Mir6502Config {
            enable_peepholes: false,
            ..cfg
        };
        assert_eq!(
            apply(None, &mut unchanged, &disabled, &Trace::disabled()).unwrap(),
            Edits::default()
        );
        assert_eq!(unchanged, p);
    }
}

fn index(direct: bool, add: bool, k: u8) -> Vec<MirOp> {
    let a = MirDef::Reg(MirReg::A);
    let mut ops = vec![
        MirOp::Binary {
            op: if add {
                MirBinaryOp::Add
            } else {
                MirBinaryOp::Sub
            },
            dst: a.clone(),
            left: MirValue::Def(a.clone()),
            right: MirValue::ConstU8(k),
            width: MirWidth::Byte,
            carry_in: Some(if add {
                MirCarryIn::Clear
            } else {
                MirCarryIn::Set
            }),
            carry_out: MirCarryOut::Ignore,
        },
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(a.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: a,
            src: MirAddr::AbsoluteIndexedY {
                base: MirMem::Absolute(0x70ff),
            },
            width: MirWidth::Byte,
        },
    ];
    if direct {
        ops.insert(0, load(MirMem::Absolute(0xe0)));
    }
    ops
}

#[test]
fn steps_only_for_profitable_byte_adjustments_and_rebase_fused_compare() {
    for direct in [true, false] {
        for add in [true, false] {
            for k in 0..=4 {
                let mut p = compare(MirFlagTest::CClear, true);
                let b = &mut p.routines[0].blocks[0];
                let ops = index(direct, add, k);
                // Keep a surviving compare with another literal.
                b.ops.splice(0..0, ops);
                let MirOp::Compare { right, .. } = b.ops.last_mut().unwrap() else {
                    unreachable!()
                };
                *right = MirValue::ConstU8(2);
                let MirTerminator::Branch {
                    cond: MirCond::FusedCompare { producer, .. },
                    ..
                } = &mut b.terminator
                else {
                    unreachable!()
                };
                producer.op_index = b.ops.len() - 1;
                let edits = apply(None, &mut p, &Mir6502Config::optimized(), &Trace::disabled()).unwrap();
                let b = &p.routines[0].blocks[0];
                let win = k > 0 && k <= if direct { 3 } else { 2 };
                assert_eq!(!edits.indices.is_empty(), win);
                let MirTerminator::Branch {
                    cond: MirCond::FusedCompare { producer, .. },
                    ..
                } = &b.terminator
                else {
                    unreachable!()
                };
                assert_eq!(producer.op_index, b.ops.len() - 1);
                if win {
                    let update = MirOp::UpdateReg {
                        op: if add {
                            MirUpdateOp::Inc
                        } else {
                            MirUpdateOp::Dec
                        },
                        reg: MirReg::Y,
                    };
                    assert_eq!(b.ops[1..=k as usize], vec![update; k as usize]);
                    assert_eq!(
                        matches!(
                            b.ops[0],
                            MirOp::Load {
                                dst: MirDef::Reg(MirReg::Y),
                                ..
                            }
                        ),
                        direct
                    );
                }
            }
        }
    }
}

#[test]
fn share_zero_tests_independently_of_the_cost_of_adjacent_index_steps() {
    for optimization_goal in [
        OptimizationGoal::Size,
        OptimizationGoal::Balanced,
        OptimizationGoal::Speed,
    ] {
        let cfg = Mir6502Config {
            optimization_goal,
            ..Mir6502Config::optimized()
        };
        for direct in [true, false] {
            for add in [true, false] {
                for k in 1..=4 {
                    let mut p = compare(MirFlagTest::CClear, false);
                    let b = &mut p.routines[0].blocks[0];
                    b.ops.splice(0..0, index(direct, add, k));
                    let edits = apply(None, &mut p, &cfg, &Trace::disabled()).unwrap();
                    // Exclude the equal-cost direct loads on both sides.
                    let cycles = 2 * k + if direct { 0 } else { 2 };
                    assert_eq!(!edits.indices.is_empty(), cycles <= 6);
                    assert_eq!(edits.comparisons.len(), 1);
                }
            }
        }
    }
}

#[test]
fn reject_carry_chains_and_live_flags() {
    for flag in [MirFlagTest::CSet, MirFlagTest::VClear] {
        let mut p = compare(flag.clone(), false);
        p.routines[0].blocks[0].ops = index(true, true, 1);
        assert!(
            apply(None, &mut p, &Mir6502Config::optimized(), &Trace::disabled())
                .unwrap()
                .indices
                .is_empty()
        );
    }
    let mut ops = index(true, false, 1);
    let MirOp::Binary { carry_out, .. } = &mut ops[1] else {
        unreachable!()
    };
    *carry_out = MirCarryOut::Produce;
    assert!(step(&ops, 1).is_none());
}

#[test]
fn keep_the_last_flag_definition_before_a_nested_call_without_losing_other_routines() {
    let mut p = program(index(true, true, 1));
    let mut caller = p.routines[0].clone();
    caller.id = RoutineId(1);
    caller.name = "Caller".into();
    caller.scalar_signature = Some(MirScalarSignature {
        params: vec![],
        result: vec![],
    });
    caller.blocks[0].ops.push(MirOp::Call {
        target: MirCallTarget::Routine(RoutineId(0)),
        abi: MirCallAbi {
            library: None,
            params: vec![],
            result: None,
            additional_results: vec![],
            clobbers: Default::default(),
            preserves: Default::default(),
        },
        args: vec![],
        result: None,
        additional_results: vec![],
        effects: Default::default(),
    });
    let flags = MirFlagSet {
        v: true,
        ..Default::default()
    };
    assert!(MirKnownCalleeEntryFlags::analyze(&caller).unobserved(flags));
    let mut changed = caller.clone();
    adjust_y(
        &mut changed.blocks[0],
        1,
        Step {
            direct: true,
            op: MirUpdateOp::Inc,
            count: 1,
        },
    );
    assert!(!MirKnownCalleeEntryFlags::analyze(&changed).unobserved(flags));
    p.routines.push(caller.clone());
    let counts = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeMap::new()));
    let edits = apply(
        None,
        &mut p,
        &Mir6502Config::optimized(),
        &Trace::with_counts(counts.clone()),
    )
    .unwrap();
    assert_eq!(counts.borrow()["byte_index_entry_flags"], 1);
    assert_eq!(p.routines[1], caller);
    assert_eq!(edits.indices.len(), 1);
    assert_eq!(edits.indices[0].0, RoutineId(0));
}
