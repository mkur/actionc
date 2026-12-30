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

fn physical() -> (MirProgram, MirPhysicalMemory) {
    let mut p = bound();
    let r = &mut p.routines[0];
    r.direct_result_abi = Some(MirDirectResultAbi::Void);
    r.frame.fixed_zero_page = vec![MirFixedZpSlot(0xaa), MirFixedZpSlot(0xab)];
    let mut m = MirPhysicalMemory::default();
    m.protect_source_storage(Some(vec![]));
    m.protect_execution_ranges(vec![]);
    for (i, mem) in [cell(0), lane(&cell(0), 1).unwrap(), cell(1), cell(2)]
        .into_iter()
        .enumerate()
    {
        m.insert(r.id, mem, 0x600 + i as u16, true);
    }
    (p, m)
}

fn count(p: &MirProgram, m: &MirPhysicalMemory) -> usize {
    discover(None, p, m, &Trace::disabled()).unwrap().len()
}

#[test]
fn reservations_live_lanes_and_incomplete_physical_maps() {
    let (p, m) = physical();
    assert_eq!(count(&p, &m), 1);
    assert_eq!(count(&p, &MirPhysicalMemory::default()), 0);
    for lo in [0xaa, 0xab] {
        let mut q = p.clone();
        q.routines[0].frame.fixed_zero_page.retain(|a| a.0 != lo);
        assert_eq!(count(&q, &m), 0);
        let mut q = p.clone();
        q.routines[0].blocks[0]
            .ops
            .push(load(MirMem::FixedZeroPage(MirFixedZpSlot(lo))));
        assert_eq!(count(&q, &m), 0);
        let mut q = p.clone();
        q.routines[0].blocks[0]
            .ops
            .push(load(MirMem::Absolute(u16::from(lo))));
        assert_eq!(count(&q, &m), 0);
    }
    let mut q = p.clone();
    q.routines[0].frame.indirect_byte_stores[0]
        .pages
        .push(0x7f00);
    assert_eq!(count(&q, &m), 0);
    q.routines[0].frame.indirect_byte_stores[0].pages = vec![0x6000];
    assert_eq!(count(&q, &m), 1);
    let mut changed = m;
    changed.protect_execution_ranges(vec![(0x61fe, 0x6200)]);
    assert_eq!(count(&q, &changed), 0);
}

#[test]
fn live_outputs_and_whole_indexed_read_range() {
    for reg in [MirReg::X, Y] {
        for indexed in [true, false] {
            let (mut p, m) = physical();
            let b = &mut p.routines[0].blocks[0];
            if indexed {
                b.ops = sample(Some(-3));
            }
            b.ops.push(MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(0x777)),
                src: MirValue::Def(MirDef::Reg(reg)),
                width: Byte,
            });
            assert_eq!(count(&p, &m), usize::from(!indexed && reg == MirReg::X));
        }
    }
    for (address, n) in [(0xffab, 0), (0x80, 0), (0x7f01, 0), (0x7f00, 1)] {
        let (mut p, m) = physical();
        let b = &mut p.routines[0].blocks[0];
        b.ops = sample(Some(0));
        if let MirOp::Load {
            src: MirAddr::AbsoluteIndexedY { base },
            ..
        } = &mut b.ops[7]
        {
            *base = MirMem::Absolute(address)
        }
        b.ops.insert(
            0,
            MirOp::LoadImm {
                dst: MirDef::Reg(X),
                value: 3,
                width: Byte,
            },
        );
        assert_eq!(count(&p, &m), n);
    }
}

fn size() -> Mir6502Config {
    Mir6502Config {
        optimization_goal: crate::compiler::OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    }
}

#[test]
fn scalar_store_preserves_load_and_marks_both_pointer_reads() {
    use crate::mir6502::analysis::effects::MirHomeByte;
    for masked in [true, false] {
        let (mut p, m) = physical();
        if !masked {
            p.routines[0].blocks[0].ops.remove(7);
        }
        assert!(possible(&p, &size()));
        let off = Mir6502Config {
            enable_peepholes: false,
            ..size()
        };
        assert!(!possible(&p, &off));
        assert_eq!(
            apply(None, &mut p, &m, &off, &Trace::disabled()).unwrap().len(),
            0
        );
        let before = p.clone();
        let edits = apply(None, &mut p, &m, &size(), &Trace::disabled()).unwrap();
        assert_eq!(edits.len(), 1);
        let b = &p.routines[0].blocks[0];
        assert_eq!(b.ops[..5], before.routines[0].blocks[0].ops[..5]);
        assert_eq!(b.ops[6], load(cell(2)));
        let summary = classify_op(b.ops.last().unwrap());
        assert!(summary.machine.register_reads.y && summary.memory.indirect_writes);
        for lane in [0xaa, 0xab] {
            assert!(
                summary
                    .addresses
                    .pair_reads
                    .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(lane)))
            );
        }
    }
}

#[test]
fn retain_flags_before_calls_and_reject_interior_call() {
    let (mut p, m) = physical();
    let mut callee = program(vec![imm(1)]).routines.remove(0);
    callee.id = RoutineId(1);
    callee.direct_result_abi = Some(MirDirectResultAbi::Void);
    callee.scalar_signature = Some(MirScalarSignature {
        params: vec![],
        result: vec![],
    });
    p.routines[0].scalar_signature = callee.scalar_signature.clone();
    p.routines.push(callee);
    let call = MirOp::Call {
        target: MirCallTarget::Routine(RoutineId(1)),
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
    };
    let mut ops = sample(None);
    ops.insert(7, call.clone());
    assert!(find(ops).is_none());
    p.routines[0].blocks[0].ops.push(call);
    let before = p.clone();
    assert_eq!(
        apply(None, &mut p, &m, &size(), &Trace::disabled())
            .unwrap()
            .len(),
        0
    );
    assert_eq!(p, before);
}

#[test]
fn source_steps_keep_the_table_and_rebase_fused_producers() {
    for steps in -3..=3 {
        let mut p = program(sample(Some(steps)));
        let b = &mut p.routines[0].blocks[0];
        let w = find(b.ops.clone()).unwrap();
        let producer = MirOpRef {
            block: b.id,
            op_index: b.ops.len(),
        };
        b.ops.push(MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Eq,
            left: MirValue::Def(MirDef::Reg(A)),
            right: MirValue::ConstU8(42),
            width: Byte,
            signed: false,
        });
        b.terminator = MirTerminator::Branch {
            cond: MirCond::FusedCompare {
                producer,
                flag_test: MirFlagTest::ZSet,
            },
            then_edge: MirEdge::plain(b.id),
            else_edge: MirEdge::plain(b.id),
        };
        splice(b, &w);
        assert_eq!(direct(&b.ops[4], Y), Some(&cell(1)));
        assert_eq!(direct(&b.ops[5], X), Some(&cell(1)));
        let read = b.ops.len() - 3;
        assert!(b.ops[6..read].iter().all(
            |op| matches!(op,MirOp::UpdateReg{reg:X,op} if (*op==MirUpdateOp::Inc)==(steps>0))
        ));
        assert!(matches!(
            b.ops[read],
            MirOp::Load {
                src: MirAddr::AbsoluteIndexedX {
                    base: MirMem::Absolute(0x60ff)
                },
                ..
            }
        ));
        assert!(
            matches!(b.terminator,MirTerminator::Branch{cond:MirCond::FusedCompare{producer,..},..} if producer.op_index==b.ops.len()-1)
        );
    }
}

#[test]
fn unknown_source_reads_do_not_hide_typed_scratch_uses() {
    let (mut p, m) = physical();
    p.routines[0].blocks[0].ops.push(MirOp::Barrier {
        effects: MirEffects {
            memory_reads: MirMemoryEffect::Unknown,
            ..Default::default()
        },
    });
    assert_eq!(count(&p, &m), 1);
    let mut next = p.routines[0].blocks[0].clone();
    next.id = MirBlockId(1);
    next.ops = vec![load(MirMem::FixedZeroPage(MirFixedZpSlot(0xab)))];
    p.routines[0].blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(next.id));
    p.routines[0].blocks.push(next);
    assert_eq!(count(&p, &m), 0);
}
