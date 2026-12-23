use super::*;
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
