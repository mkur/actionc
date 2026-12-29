use super::*;
use crate::mir6502::analysis::cfg::MirCfg;
use boolean_returns::{
    private_inputs,
    tests::{chain, program},
};

fn selected(mut p: MirProgram, sites: usize, leaves: usize) -> MirRoutine {
    let inputs = private_inputs(&p);
    let mut r = p.routines.remove(0);
    let mut stats = MirPeepholeStats::default();
    expand(&mut r, &inputs, &mut stats);
    assert_eq!(stats.count_for(r.id, "boolean-return-selected"), sites);
    assert_eq!(stats.count_for(r.id, "boolean-return-leaves"), leaves);
    MirCfg::from_routine(&r).unwrap();
    r
}

// Evaluate the emitted flag decisions independently of the Action! parser.
fn evaluate(r: &MirRoutine, x: u8) -> u8 {
    let mut b = &r.blocks[0];
    for _ in 0..r.blocks.len() {
        match (&b.ops[..], &b.terminator) {
            (
                [
                    MirOp::Store {
                        src: MirValue::ConstU8(v),
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            ) => return *v,
            (
                [
                    MirOp::Load {
                        dst: MirDef::VTemp(input),
                        ..
                    },
                    MirOp::Compare {
                        left: MirValue::Def(MirDef::VTemp(value)),
                        right: MirValue::ConstU8(k),
                        dst: MirCondDest::Flags,
                        width: MirWidth::Byte,
                        signed: false,
                        ..
                    },
                ],
                MirTerminator::Branch {
                    cond,
                    then_edge,
                    else_edge,
                },
            ) => {
                assert_eq!(input, value);
                let test = |flag: &MirFlagTest| match flag {
                    MirFlagTest::ZSet => x == *k,
                    MirFlagTest::ZClear => x != *k,
                    MirFlagTest::CSet => x >= *k,
                    MirFlagTest::CClear => x < *k,
                    _ => panic!("unexpected flag"),
                };
                let take = match cond {
                    MirCond::FlagTest(flag) => test(flag),
                    MirCond::AnyFlagTest(flags) => flags.iter().any(test),
                    _ => panic!("expected a flag decision"),
                };
                let edge = if take { then_edge } else { else_edge };
                assert!(edge.args.is_empty());
                b = r.blocks.iter().find(|next| next.id == edge.target).unwrap();
            }
            _ => panic!("unexpected block {b:?}"),
        }
    }
    panic!("cycle in return graph")
}

#[test]
fn shared_exits_preserve_mixed_grouping_and_unsigned_boundaries() {
    let cases: &[(&str, usize, fn(u8) -> bool)] = &[
        ("x=0 OR (x>=127 AND x<=128) OR x>250", 4, |x| {
            matches!(x, 0 | 127 | 128 | 251..=255)
        }),
        ("(x<3 OR x>252) AND (x#1 OR x=0)", 4, |x| {
            matches!(x, 0 | 2 | 253..=255)
        }),
        ("x<=255 AND x#128", 2, |x| x != 128),
        ("x>255 OR x=127", 2, |x| x == 127),
    ];
    for &(expr, count, expected) in cases {
        let r = selected(program(expr), 1, count);
        assert_eq!(r.blocks.len(), count + 2);
        assert!(r.blocks.iter().all(|b| b.params.is_empty()));
        for x in 0..=255 {
            assert_eq!(evaluate(&r, x), u8::from(expected(x)), "{expr} at {x}");
        }
    }
    let long = selected(chain(65), 1, 65);
    for x in 0..=255 {
        assert_eq!(evaluate(&long, x), u8::from(x < 65));
    }
}

#[test]
fn retains_prefix_and_refuses_exhausted_ids_atomically() {
    let mut p = program("x=5 OR x=7");
    let prefix = MirOp::ReadVolatileByte {
        source: MirMem::Absolute(0xd20a),
    };
    p.routines[0].blocks[0].ops.insert(0, prefix.clone());
    let mut blocked = p.clone();
    blocked.routines[0].blocks[0].id = MirBlockId(u32::MAX - 1);
    assert_eq!(selected(blocked.clone(), 0, 0), blocked.routines[0]);
    let b = &p.routines[0].blocks[0];
    let r = selected(p.clone(), 1, 2);
    assert_eq!(r.blocks[0].id, b.id);
    assert_eq!(r.blocks[0].label, b.label);
    assert_eq!(
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| **op == prefix)
            .count(),
        1
    );
    assert_eq!(r.blocks[0].ops[0], prefix);
}

#[test]
fn several_returns_use_one_snapshot_and_distinct_exits() {
    let mut p = program("x=5 OR x=7");
    let r = &mut p.routines[0];
    let mut second = r.blocks[0].clone();
    second.id = MirBlockId(42);
    for op in &mut second.ops {
        let shift = |v: &mut MirValue| {
            if let MirValue::Def(MirDef::VTemp(id)) = v {
                id.0 += 5
            }
        };
        match op {
            MirOp::Load {
                dst: MirDef::VTemp(id),
                ..
            } => id.0 += 5,
            MirOp::Compare {
                dst: MirCondDest::Temp(id),
                left,
                ..
            } => {
                id.0 += 5;
                shift(left);
            }
            MirOp::Binary {
                dst: MirDef::VTemp(id),
                left,
                right,
                ..
            } => {
                id.0 += 5;
                shift(left);
                shift(right);
            }
            MirOp::Store { src, .. } => shift(src),
            _ => panic!(),
        }
    }
    r.temps
        .extend((5..10).map(|id| MirTemp { id: MirTempId(id) }));
    r.blocks.push(second);
    r.blocks.insert(
        0,
        MirBlock {
            id: MirBlockId(21),
            label: "choice".into(),
            params: vec![],
            ops: vec![],
            terminator: MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: MirEdge::plain(r.blocks[0].id),
                else_edge: MirEdge::plain(MirBlockId(42)),
            },
        },
    );
    let r = selected(p, 2, 4);
    assert_eq!(r.blocks.len(), 9);
    assert_eq!(
        r.blocks
            .iter()
            .filter(|b| matches!(b.terminator, MirTerminator::Return))
            .count(),
        4
    );
}

fn rewritten(mut p: MirProgram, values: usize) -> MirRoutine {
    let inputs = private_inputs(&p);
    let mut r = p.routines.remove(0);
    let mut stats = MirPeepholeStats::default();
    expand(&mut r, &inputs, &mut stats);
    assert_eq!(
        stats.count_for(r.id, "boolean-value-selected"),
        values,
        "{:?}",
        stats.aggregate_counts()
    );
    r
}

#[test]
fn adjacent_bindings_preserve_stores_multiple_uses_and_the_fused_suffix() {
    let mut p = boolean_returns::tests::bindings();
    let b = &mut p.routines[0].blocks[0];
    let last = b
        .ops
        .iter()
        .rposition(|op| boolean_returns::root(op).is_some())
        .unwrap();
    let extra = b.ops[last + 1].clone();
    b.ops.push(extra);
    let compare = b.ops.len();
    b.ops.push(MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Eq,
        left: MirValue::ConstU8(0),
        right: MirValue::ConstU8(4),
        width: MirWidth::Byte,
        signed: false,
    });
    b.terminator = MirTerminator::Branch {
        cond: MirCond::FusedCompare {
            producer: MirOpRef {
                block: b.id,
                op_index: compare,
            },
            flag_test: MirFlagTest::ZSet,
        },
        then_edge: MirEdge::plain(b.id),
        else_edge: MirEdge::plain(MirBlockId(77)),
    };
    let suffix = b.ops[last + 1..].to_vec();
    let stores = b
        .ops
        .iter()
        .filter(|op| matches!(op, MirOp::Store { .. }))
        .count();
    p.routines[0].blocks.push(empty(MirBlockId(77), "done"));
    let mut r = rewritten(p, 2);
    assert_eq!(r.blocks.iter().filter(|b| !b.params.is_empty()).count(), 2);
    assert_eq!(
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::Store { .. }))
            .count(),
        stores
    );
    let tail = r.blocks.last().unwrap();
    assert_eq!(tail.ops, suffix);
    let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        ..
    } = tail.terminator
    else {
        panic!()
    };
    assert_eq!(
        (producer.block, producer.op_index),
        (tail.id, suffix.len() - 1)
    );
    super::super::lower_block_arguments(&mut r).unwrap();
    assert!(r.blocks.iter().all(|b| b.params.is_empty()));
}

#[test]
fn split_checks_the_actual_live_suffix_and_rolls_back_the_whole_batch() {
    let mut p = boolean_returns::tests::bindings();
    p.routines[0].blocks[0].id = MirBlockId(u32::MAX - 5);
    assert_eq!(rewritten(p.clone(), 0), p.routines[0]);
    for reg in [MirReg::A, MirReg::X, MirReg::Y] {
        let mut p = program("x=1 OR x=2");
        let b = &mut p.routines[0].blocks[0];
        let store = b.ops.len() - 1;
        b.ops.insert(
            store,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x600)),
                src: MirValue::Def(MirDef::Reg(reg)),
                width: MirWidth::Byte,
            },
        );
        assert_eq!(rewritten(p.clone(), 0), p.routines[0]);
    }
    let mut p = program("x=1 OR x=2");
    let b = &mut p.routines[0].blocks[0];
    b.terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::CSet),
        then_edge: MirEdge::plain(b.id),
        else_edge: MirEdge::plain(b.id),
    };
    assert_eq!(rewritten(p.clone(), 0), p.routines[0]);
}

#[test]
fn preserves_the_call_between_a_binding_and_a_direct_return() {
    let mut p = boolean_returns::tests::source_program(
        "BYTE out PROC Save(BYTE y) out=y RETURN
        BYTE FUNC Test(BYTE x) LET keep=x=1 OR x=7 Save(keep) RETURN(x=2 OR x=3)",
    );
    p.routines.swap(0, 1);
    let r = rewritten(p, 1);
    assert_eq!(
        r.blocks
            .iter()
            .filter(|b| matches!(b.terminator, MirTerminator::Return))
            .count(),
        2
    );
    assert_eq!(
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::Call { .. }))
            .count(),
        1
    );
}

fn branch_program(op: MirCompareOp) -> MirProgram {
    branch_from(program("(x>=127 AND x<=128) OR x=255"), op)
}

fn branch_from(mut p: MirProgram, op: MirCompareOp) -> MirProgram {
    let r = &mut p.routines[0];
    let test = MirTempId(r.temps.iter().map(|t| t.id.0).max().unwrap() + 1);
    r.temps.push(MirTemp { id: test });
    let b = &mut r.blocks[0];
    let MirOp::Store { src, dst, .. } = b.ops.pop().unwrap() else {
        panic!()
    };
    b.ops.push(MirOp::Compare {
        dst: MirCondDest::Temp(test),
        left: src,
        right: MirValue::ConstU8(0),
        op,
        width: MirWidth::Byte,
        signed: false,
    });
    b.terminator = MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(test))),
        then_edge: MirEdge::plain(MirBlockId(11)),
        else_edge: MirEdge::plain(MirBlockId(12)),
    };
    for (id, value) in [(11, 1), (12, 0)] {
        let mut b = empty(MirBlockId(id), "exit");
        b.ops.push(MirOp::Store {
            dst: dst.clone(),
            src: MirValue::ConstU8(value),
            width: MirWidth::Byte,
        });
        r.blocks.push(b);
    }
    p
}

#[test]
fn branch_only_trees_preserve_zero_test_polarity_without_a_join() {
    for op in [MirCompareOp::Eq, MirCompareOp::Ne] {
        let p = branch_program(op);
        let r = rewritten(p, 0);
        assert_eq!(r.blocks.len(), 5);
        for x in 0..=255 {
            let yes = matches!(x, 127 | 128 | 255);
            assert_eq!(evaluate(&r, x), u8::from(yes == (op == MirCompareOp::Ne)));
        }
        let mut again = branch_program(op);
        again.routines[0] = r.clone();
        assert_eq!(rewritten(again, 0), r);
    }
}

#[test]
fn branch_only_trees_reach_distant_exits_and_retain_a_back_edge() {
    // All additional tests follow the two original successor blocks.
    let r = rewritten(branch_from(chain(48), MirCompareOp::Ne), 0);
    assert_eq!(r.blocks.len(), 50);
    for x in 0..=255 {
        assert_eq!(evaluate(&r, x), u8::from(x < 48));
    }

    let mut p = branch_program(MirCompareOp::Ne);
    let r = &mut p.routines[0];
    let entry = r.blocks[0].id;
    r.blocks[1].terminator = MirTerminator::Jump(MirEdge::plain(entry));
    let r = rewritten(p, 0);
    assert_eq!(r.blocks.len(), 5);
    assert_eq!(
        r.blocks[1].terminator,
        MirTerminator::Jump(MirEdge::plain(entry))
    );
    assert!(r.blocks.iter().all(|block| block.params.is_empty()));
    assert_eq!(evaluate(&r, 0), 0);
}

#[test]
fn branch_delivery_preserves_extra_uses_and_rejects_live_state() {
    let mut p = branch_program(MirCompareOp::Ne);
    let r = &mut p.routines[0];
    let MirOp::Compare { left, .. } = r.blocks[0].ops.last().unwrap() else {
        panic!()
    };
    let value = left.clone();
    r.blocks[1].ops.insert(
        0,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x700)),
            src: value.clone(),
            width: MirWidth::Byte,
        },
    );
    assert_eq!(
        rewritten(p, 1)
            .blocks
            .iter()
            .filter(|b| !b.params.is_empty())
            .count(),
        1
    );

    let mut p = branch_program(MirCompareOp::Ne);
    let r = &mut p.routines[0];
    r.blocks[1].params.push(MirBlockParam {
        dest: MirTempId(111),
        width: MirWidth::Byte,
    });
    let MirTerminator::Branch { then_edge, .. } = &mut r.blocks[0].terminator else {
        panic!()
    };
    then_edge.args.push(MirEdgeArg {
        value: MirValue::ConstU8(5),
        width: MirWidth::Byte,
    });
    let r = rewritten(p, 1);
    assert!(
        matches!(&r.blocks.last().unwrap().terminator,MirTerminator::Branch{then_edge,..} if then_edge.args.len()==1)
    );

    let mut p = branch_program(MirCompareOp::Ne);
    let r = &mut p.routines[0];
    r.blocks[1].terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::CSet),
        then_edge: MirEdge::plain(r.blocks[0].id),
        else_edge: MirEdge::plain(r.blocks[2].id),
    };
    assert_eq!(rewritten(p.clone(), 0), p.routines[0]);
}

#[test]
fn captured_volatile_input_stays_in_the_prefix_and_must_be_unique() {
    let mut p = program("x=3 OR x=9");
    let b = &mut p.routines[0].blocks[0];
    b.ops[0] = MirOp::Move {
        dst: MirDef::VTemp(MirTempId(0)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let MirOp::Compare { left, .. } = &mut b.ops[3] else {
        panic!()
    };
    *left = MirValue::Def(MirDef::VTemp(MirTempId(0)));
    b.ops.remove(2);
    b.ops.insert(
        0,
        MirOp::ReadVolatileByte {
            source: MirMem::Absolute(0xd20a),
        },
    );
    let inputs = private_inputs(&p);
    let mut r = p.routines.remove(0);
    let prefix = r.blocks[0].ops[..2].to_vec();
    let mut ambiguous = r.clone();
    ambiguous.blocks[0].ops.insert(2, prefix[1].clone());
    let control = ambiguous.clone();
    let mut stats = MirPeepholeStats::default();
    expand(&mut ambiguous, &inputs, &mut stats);
    assert_eq!(ambiguous, control);
    expand(&mut r, &inputs, &mut stats);
    assert_eq!(stats.count_for(r.id, "boolean-value-selected"), 1);
    assert_eq!(&r.blocks[0].ops[..2], &prefix);
    assert_eq!(
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::ReadVolatileByte { .. }))
            .count(),
        1
    );
}

#[test]
fn later_volatile_fences_pass_state_through_and_branch_compares_define_their_condition() {
    let mut p = program("x=3 OR x=9");
    let b = &mut p.routines[0].blocks[0];
    let fence = MirOp::Barrier {
        effects: MirEffects {
            memory_reads: MirMemoryEffect::All,
            memory_writes: MirMemoryEffect::All,
            opaque: true,
            ..Default::default()
        },
    };
    b.ops.push(fence.clone());
    b.terminator = materialize_byte_compare_branch(
        &mut b.ops,
        MirCompareOp::Lt,
        MirValue::Def(MirDef::VTemp(MirTempId(4))),
        MirValue::ConstU8(7),
        b.id,
        b.id,
    );
    let r = rewritten(p.clone(), 1);
    assert_eq!(
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter(|op| **op == fence)
            .count(),
        1
    );
    let mut explicit = p.clone();
    let MirOp::Barrier { effects } = &mut explicit.routines[0].blocks[0].ops[6] else {
        panic!()
    };
    effects.reads.x = true;
    assert_eq!(rewritten(explicit.clone(), 0), explicit.routines[0]);
    let b = &mut p.routines[0].blocks[0];
    b.ops.pop();
    assert_eq!(rewritten(p.clone(), 0), p.routines[0]);
}

#[test]
fn widened_shift_consumes_its_own_carry_and_a_missing_producer_blocks_the_split() {
    let mut p = program("x=3 OR x=9");
    let b = &mut p.routines[0].blocks[0];
    b.ops.push(MirOp::Binary {
        op: MirBinaryOp::Lsh,
        width: MirWidth::Byte,
        dst: MirDef::VTempByte {
            id: MirTempId(5),
            byte: 0,
        },
        left: MirValue::Def(MirDef::VTemp(MirTempId(4))),
        right: MirValue::ConstU8(1),
        carry_in: None,
        carry_out: MirCarryOut::Produce,
    });
    b.ops.push(MirOp::Binary {
        op: MirBinaryOp::Add,
        width: MirWidth::Byte,
        dst: MirDef::VTempByte {
            id: MirTempId(5),
            byte: 1,
        },
        left: MirValue::ConstU8(0),
        right: MirValue::ConstU8(0),
        carry_in: Some(MirCarryIn::FromPrevious),
        carry_out: MirCarryOut::Ignore,
    });
    rewritten(p.clone(), 1);
    p.routines[0].blocks[0].ops.remove(6);
    assert_eq!(rewritten(p.clone(), 0), p.routines[0]);
}
