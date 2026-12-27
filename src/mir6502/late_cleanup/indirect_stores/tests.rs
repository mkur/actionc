use super::super::tests::{imm, load, program};
use super::*;
use crate::nir::LocalId;

fn cell(id: u32) -> MirMem {
    MirMem::Local {
        id: LocalId(id),
        offset: 0,
    }
}

fn sample(steps: Option<i8>) -> Vec<MirOp> {
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xaa),
    });
    let mut ops = vec![
        load(cell(0)),
        capture_store(0xaa),
        load(lane(&cell(0), 1).unwrap()),
        capture_store(0xab),
        load(cell(1)),
        MirOp::AdvanceAddress {
            consumer: consumer.clone(),
            index: MirValue::Def(MirDef::Reg(A)),
            scale: 1,
        },
    ];
    if let Some(n) = steps {
        ops.push(MirOp::Load {
            dst: MirDef::Reg(Y),
            src: MirAddr::Direct(cell(1)),
            width: Byte,
        });
        for _ in 0..n.abs() {
            ops.push(MirOp::UpdateReg {
                op: if n < 0 {
                    MirUpdateOp::Dec
                } else {
                    MirUpdateOp::Inc
                },
                reg: Y,
            });
        }
        ops.push(MirOp::Load {
            dst: MirDef::Reg(A),
            src: MirAddr::AbsoluteIndexedY {
                base: MirMem::Absolute(0x60ff),
            },
            width: Byte,
        });
    } else {
        ops.push(load(cell(2)));
        ops.push(MirOp::Binary {
            op: MirBinaryOp::And,
            dst: MirDef::Reg(A),
            left: MirValue::Def(MirDef::Reg(A)),
            right: MirValue::ConstU8(127),
            width: Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        });
    }
    ops.push(MirOp::StoreIndirect {
        consumer,
        src: MirValue::Def(MirDef::Reg(A)),
        offset: 0,
    });
    ops
}

fn find(ops: Vec<MirOp>) -> Option<Window> {
    let p = program(ops);
    let r = &p.routines[0];
    let b = &r.blocks[0];
    (0..b.ops.len()).find_map(|i| window(r.id, b, i, MirRoutineGeneration::initial()))
}

#[test]
fn captures_both_reads_and_bounded_byte_updates() {
    for steps in -4..=4 {
        let w = find(sample(Some(steps)));
        if steps.abs() == 4 {
            assert!(w.is_none());
            continue;
        }
        let w = w.unwrap();
        assert_eq!(w.index, cell(1));
        assert_eq!(
            w.source,
            Source::Indexed {
                index: cell(1),
                steps,
                table: MirMem::Absolute(0x60ff)
            }
        );
    }
    let mut ops = sample(None);
    assert_eq!(
        find(ops.clone()).unwrap().source,
        Source::Scalar {
            cell: cell(2),
            mask: Some(127)
        }
    );
    ops.remove(7);
    assert!(matches!(
        find(ops).unwrap().source,
        Source::Scalar { mask: None, .. }
    ));
}

#[test]
fn declines_incomplete_or_different_consumers() {
    for n in 0..sample(None).len() {
        let mut ops = sample(None);
        ops.insert(n + 1, imm(3));
        assert_eq!(find(ops).is_some(), n == 8);
    }
    let reject = |change: fn(&mut Vec<MirOp>)| {
        let mut ops = sample(None);
        change(&mut ops);
        assert!(find(ops).is_none());
    };
    reject(|ops| {
        ops.remove(0);
    });
    reject(|ops| ops[3] = capture_store(0xad));
    reject(|ops| {
        if let MirOp::Load { width, .. } = &mut ops[4] {
            *width = MirWidth::Word
        }
    });
    reject(|ops| {
        if let MirOp::AdvanceAddress { scale, .. } = &mut ops[5] {
            *scale = 2
        }
    });
    reject(|ops| {
        if let MirOp::AdvanceAddress { consumer, .. } = &mut ops[5] {
            *consumer = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xaa),
            })
        }
    });
    reject(|ops| {
        if let MirOp::StoreIndirect { offset, .. } = &mut ops[8] {
            *offset = 1
        }
    });
    reject(|ops| {
        if let MirOp::StoreIndirect { consumer, .. } = &mut ops[8] {
            *consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xac),
            })
        }
    });
    reject(|ops| {
        ops[6] = MirOp::LoadIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xac),
            }),
            dst: MirDef::Reg(A),
            offset: 0,
        }
    });
    let mut ops = sample(Some(2));
    ops[7] = MirOp::UpdateReg {
        op: MirUpdateOp::Dec,
        reg: Y,
    };
    assert!(find(ops).is_none());
}

fn bound() -> MirProgram {
    let mut p = program(sample(None));
    let r = &mut p.routines[0];
    r.frame.indirect_byte_stores.push(MirIndirectByteStore {
        owner: r.id,
        block: r.blocks[0].id,
        original_op: 7,
        base_def: crate::nir::TempId(2),
        index_def: crate::nir::TempId(3),
        base: cell(0),
        index: cell(1),
        pages: vec![],
    });
    p
}

#[test]
fn reconnect_by_both_producers_after_an_earlier_deletion() {
    let mut p = bound();
    let r = &mut p.routines[0];
    let matches = |r: &MirRoutine| {
        let b = &r.blocks[0];
        binding(r, b, &find(b.ops.clone()).unwrap()).is_some()
    };
    r.blocks[0].ops.insert(0, imm(3));
    assert!(matches(r));
    r.blocks[0].ops.remove(0);
    assert!(matches(r));
    r.blocks[0].ops[4] = load(cell(2));
    assert!(!matches(r));
    r.blocks[0].ops[4] = load(cell(1));
    r.blocks[0].ops.extend(sample(None));
    assert!(!matches(r));
}
