use super::*;
use crate::mir6502::analysis::{posthome::PostHomeAnalysisSnapshot, sites::MirRoutineGeneration};
use crate::mir6502::ir::{MirParamHome, MirParamLane};

fn immediate(reg: MirReg, value: u16) -> MirOp {
    MirOp::LoadImm {
        dst: MirDef::Reg(reg),
        value,
        width: MirWidth::Byte,
    }
}
fn load(mem: MirMem) -> MirOp {
    MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    }
}
fn fixed(n: u8) -> MirMem {
    MirMem::FixedZeroPage(MirFixedZpSlot(n))
}
fn store(mem: MirMem) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }
}
fn indexed_store(n: u8) -> MirOp {
    MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY {
            zp: MirFixedZpSlot(n),
        },
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }
}
fn setup(r: &MirRoutine) -> Vec<MirOp> {
    let MirStorageBase::Param(id) = r.frame.params[0].base else {
        panic!()
    };
    vec![
        load(MirMem::Param { id, offset: 0 }),
        store(fixed(0xac)),
        load(MirMem::Param { id, offset: 1 }),
        store(fixed(0xad)),
    ]
}
fn sample() -> (MirProgram, MirPhysicalMemory) {
    let mut p = placed_pointers(MASK_ROWS, [Some(0xa0), None]);
    let map = memory(&p, &p, 0x3000).unwrap();
    let r = &mut p.routines[0];
    let ops = setup(r);
    let tail = r.blocks.last().unwrap().terminator.clone();
    r.blocks.truncate(1);
    r.blocks[0].ops = ops;
    r.blocks[0].terminator = tail;
    (p, map)
}
#[test]
fn simple_store_preserves_index_mask_and_pointer_identity() {
    let (p, map) = sample();
    let r = &p.routines[0];
    let run = |r: &MirRoutine, tail: &[MirOp], private, exposed: bool| {
        let mut r = r.clone();
        r.blocks[0].ops.extend_from_slice(tail);
        let snap = PostHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
        let c = PostHomeRewriteContext::new(&snap);
        direct::discover(&r, &c, &map, private, &|_| !exposed, |_| true)
    };
    let payload = immediate(MirReg::A, 0);
    let mask = MirOp::Binary {
        op: MirBinaryOp::And,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(0xff),
        width: MirWidth::Byte,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    };
    for mut ops in [
        vec![payload.clone()],
        vec![immediate(MirReg::Y, 255), payload.clone(), mask],
    ] {
        ops.push(indexed_store(0xac));
        let plans = run(r, &ops, true, false);
        *ops.last_mut().unwrap() = indexed_store(0xa0);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].replacement, ops);
    }
    let tail = [payload.clone(), indexed_store(0xac)];
    assert!(run(r, &tail, false, false).is_empty());
    assert!(run(r, &tail, true, true).is_empty());
    for first in [
        load(fixed(0xad)),
        load(MirMem::Absolute(0xd200)),
        MirOp::ReadVolatileByte {
            source: fixed(0x20),
        },
    ] {
        assert!(run(r, &[first, indexed_store(0xac)], true, false).is_empty());
    }
    for slot in [0xac, 0xad] {
        assert!(
            run(
                r,
                &[payload.clone(), indexed_store(0xac), load(fixed(slot))],
                true,
                false
            )
            .is_empty()
        );
    }
    for (lo, hi) in [(0xa0, 0xa2), (255, 0), (0xab, 0xac), (0xad, 0xae)] {
        let mut bad = r.clone();
        bad.frame.parameter_homes.as_mut().unwrap()[0].home = MirParamHome::Lanes(vec![
            MirParamLane::ZeroPage(MirFixedZpSlot(lo)),
            MirParamLane::ZeroPage(MirFixedZpSlot(hi)),
        ]);
        assert!(run(&bad, &tail, true, false).is_empty());
    }
}
fn site(block: MirBlockId, op_index: usize) -> MirSite {
    MirSite::Op { block, op_index }
}
fn indirect_read(offset: u16) -> MirOp {
    MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset,
    }
}
fn local_reads(p: &MirProgram, map: &MirPhysicalMemory) -> bool {
    use crate::mir6502::late_cleanup::{MaskedReads, scratch_read_aliases};
    let observations = scratch_read_aliases(p, map, &crate::mir6502::trace::Trace::disabled());
    MaskedReads::new(p, p, map, &observations)
        .pointer_readers_are_local(&CallWrites::analyze(p, map))
}

#[test]
fn fixed_reads_require_the_complete_definition_on_every_path() {
    let (mut p, map) = sample();
    let r = &mut p.routines[0];
    let first = r.blocks[0].id;
    let second = MirBlockId(71);
    let mut next = r.blocks[0].clone();
    next.id = second;
    next.ops = vec![indirect_read(0)];
    r.blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(second));
    r.blocks.push(next);
    let supplies = |p: &MirProgram| {
        let r = &p.routines[0];
        let snap = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
        let c = PostHomeRewriteContext::new(&snap);
        [0xac, 0xad].into_iter().enumerate().all(|(lane, slot)| {
            c.fixed_store_supplies(
                MirFixedZpSlot(slot),
                site(first, 1 + lane * 2),
                &[site(second, 0)],
            )
        })
    };
    assert!(supplies(&p));
    assert!(local_reads(&p, &map));
    for n in [0xac, 0xad] {
        let mut extra = p.clone();
        extra.routines[0].blocks[1].ops.push(load(fixed(n)));
        assert!(!supplies(&extra));
        let mut overwritten = p.clone();
        overwritten.routines[0].blocks[0].ops.push(store(fixed(n)));
        assert!(!supplies(&overwritten));
        let mut incoming = p.clone();
        incoming.routines[0].blocks[0]
            .ops
            .remove(if n == 0xac { 1 } else { 3 });
        assert!(!local_reads(&incoming, &map));
    }
    let mut broken = p.clone();
    broken.routines[0].blocks[0].ops.push(MirOp::Barrier {
        effects: MirEffects::default(),
    });
    assert!(!local_reads(&broken, &map));
    let mut entry = p.routines[0].blocks[0].clone();
    entry.id = MirBlockId(90);
    entry.ops.clear();
    entry.terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: MirEdge::plain(first),
        else_edge: MirEdge::plain(second),
    };
    p.routines[0].blocks.insert(0, entry);
    assert!(!supplies(&p));
    assert!(!local_reads(&p, &map));
    // Both arms now assign a pair. It is local, but no longer unique.
    p.routines[0].blocks[0].ops = setup(&p.routines[0]);
    assert!(local_reads(&p, &map));
    assert!(!supplies(&p));
}

#[test]
fn explicit_and_incoming_readers_keep_the_scratch_obligation() {
    let (mut p, map) = sample();
    p.routines[0].blocks[0].ops.push(indirect_read(0));
    assert!(local_reads(&p, &map));
    for n in [0xac, 0xad] {
        let mut incoming = p.clone();
        let other = &mut incoming.routines[1];
        other.blocks[0].ops.insert(0, load(fixed(n)));
        assert!(!local_reads(&incoming, &map));
        let mut numeric = p.clone();
        numeric.routines[0].blocks[0]
            .ops
            .push(load(MirMem::Absolute(u16::from(n))));
        assert!(!local_reads(&numeric, &map));
    }
    // A six-pointer signature stops at $AB. A seventh pointer consumes
    // both scratch lanes even if its body contains no explicit reads.
    let mut args = p.clone();
    for (count, allowed) in [(6, true), (7, false), (49, false)] {
        args.routines[1].frame.direct_parameter_abi =
            Some(vec![crate::mir6502::ir::MirDirectParamAbi::Pointer; count]);
        assert_eq!(local_reads(&args, &map), allowed);
    }
    let mut indexed = p.clone();
    indexed.routines[0].blocks[0].ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
        src: MirAddr::AbsoluteIndexedY {
            base: MirMem::Absolute(0xfffe),
        },
    });
    assert!(!local_reads(&indexed, &map));
    let mut cyclic = p.clone();
    let b = &mut cyclic.routines[0].blocks[0];
    b.ops.rotate_right(1);
    b.terminator = MirTerminator::Jump(MirEdge::plain(b.id));
    assert!(!local_reads(&cyclic, &map));
}

fn scoped(input: &MirProgram, map: &MirPhysicalMemory) -> MirProgram {
    let mut p = input.clone();
    let trace = crate::mir6502::trace::Trace::disabled();
    let mut stats = MirPeepholeStats::with_trace(&trace);
    direct::scoped::extend(
        &mut p,
        input,
        map,
        &CallWrites::analyze(input, map),
        || local_reads(input, map),
        &mut stats,
        &mut BTreeSet::new(),
        &trace,
    )
    .unwrap();
    p
}

#[test]
fn scoped_retention_checks_readers_before_and_after_a_batch() {
    let (mut p, map) = sample();
    let mut reader = p.routines[0].clone();
    reader.id = RoutineId(99);
    reader.blocks[0].ops[0] = immediate(MirReg::A, 42);
    reader.blocks[0].ops[2] = immediate(MirReg::A, 52);
    let mut block = reader.blocks[0].clone();
    block.id = MirBlockId(85);
    block.ops = vec![indirect_read(0)];
    reader.blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(block.id));
    reader.blocks.push(block);
    p.routines.push(reader);
    let r = &mut p.routines[0];
    let setup = setup(r);
    let b = &mut r.blocks[0];
    b.ops.push(indirect_read(0));
    b.ops.extend(setup);
    b.ops.push(indirect_read(2));
    let selected = scoped(&p, &map);
    let ops = &selected.routines[0].blocks[0].ops;
    assert_eq!(ops.len(), 2);
    for (op, offset) in ops.iter().zip([0, 2]) {
        assert!(
            matches!(op,MirOp::LoadIndirect{consumer:MirAddressConsumer::IndirectIndexedY(
            MirPointerPair::Fixed{lo:MirFixedZpSlot(0xa0)}),offset:n,..} if *n==offset)
        );
    }
    assert_eq!(scoped(&selected, &map), selected);
    assert_eq!(scoped(&p, &MirPhysicalMemory::default()), p);
    p.routines.last_mut().unwrap().blocks[0].ops.pop();
    assert_eq!(scoped(&p, &map), p);
}

#[test]
fn reader_may_keep_its_own_pair_only_across_a_proven_preserving_call() {
    let (mut p, map) = sample();
    let mut call = p.routines[1]
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|op| matches!(op, MirOp::Call { .. }))
        .unwrap()
        .clone();
    let MirOp::Call {
        target,
        args,
        effects,
        ..
    } = &mut call
    else {
        unreachable!()
    };
    *target = MirCallTarget::Routine(p.routines[1].id);
    args.clear();
    *effects = MirEffects::default();
    let callee = &mut p.routines[1];
    callee.blocks.truncate(1);
    callee.blocks[0].ops = vec![immediate(MirReg::A, 88)];
    callee.blocks[0].terminator = MirTerminator::Return;
    p.routines[0].blocks[0].ops.extend([call, indirect_read(0)]);
    assert!(local_reads(&p, &map));
    for n in [0xac, 0xad] {
        let mut clobber = p.clone();
        clobber.routines[1].blocks[0].ops.push(store(fixed(n)));
        assert!(!local_reads(&clobber, &map));
    }
    let MirOp::Call { effects, .. } = &mut p.routines[0].blocks[0].ops[4] else {
        unreachable!()
    };
    effects.opaque = true;
    assert!(!local_reads(&p, &map));
}

fn compare(right: MirValue) -> MirOp {
    MirOp::Compare {
        dst: MirCondDest::Flags,
        op: MirCompareOp::Lt,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right,
        width: MirWidth::Byte,
        signed: false,
    }
}
fn add_one() -> MirOp {
    MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(1),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::Clear),
        carry_out: MirCarryOut::Ignore,
    }
}
fn to_y() -> MirOp {
    MirOp::Move {
        dst: MirDef::Reg(MirReg::Y),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }
}
#[test]
fn computed_store_and_updates_require_the_entire_access() {
    let (p, map) = sample();
    let run = |ops: &[MirOp], accept| {
        let mut input = p.clone();
        input.routines[0].blocks[0].ops.extend_from_slice(ops);
        let selected = scoped(&input, &map);
        if accept {
            let actual = &selected.routines[0].blocks[0].ops;
            assert_eq!(actual.len(), ops.len());
            for (i, (a, b)) in ops.iter().zip(actual).enumerate() {
                if a != b {
                    assert!(
                        matches!(
                            b,
                            MirOp::LoadIndirect {
                                consumer: MirAddressConsumer::IndirectIndexedY(
                                    MirPointerPair::Fixed {
                                        lo: MirFixedZpSlot(0xa0)
                                    }
                                ),
                                ..
                            } | MirOp::StoreIndirect {
                                consumer: MirAddressConsumer::IndirectIndexedY(
                                    MirPointerPair::Fixed {
                                        lo: MirFixedZpSlot(0xa0)
                                    }
                                ),
                                ..
                            }
                        ) || *b == indexed_store(0xa0),
                        "{i}: {b:?}"
                    );
                }
            }
        } else {
            assert_eq!(selected, input);
        }
    };
    let mut store_ops = [
        immediate(MirReg::A, 255),
        add_one(),
        to_y(),
        load(fixed(0xe4)),
        indexed_store(0xac),
    ];
    run(&store_ops, true);
    store_ops[3] = load(fixed(0xad));
    run(&store_ops, false);
    let mut update = vec![
        indirect_read(0),
        add_one(),
        MirOp::StoreIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: 0,
        },
    ];
    run(&update, true);
    if let MirOp::Binary { op, carry_in, .. } = &mut update[1] {
        *op = MirBinaryOp::Sub;
        *carry_in = Some(MirCarryIn::Set);
    }
    run(&update, true);
    for slot in [0xa0, 0xa1] {
        let mut mutated = update.clone();
        mutated.insert(1, store(fixed(slot)));
        run(&mutated, false);
    }
    update[0] = indirect_read(1);
    run(&update, false);
    let mut word = vec![
        indirect_read(0),
        compare(MirValue::PointerCell(fixed(0xa0))),
        indirect_read(1),
    ];
    run(&word, true);
    word[1] = compare(MirValue::PointerCell(fixed(0xad)));
    run(&word, false);
    word[1] = MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(fixed(0xa0)),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::Clear),
        carry_out: MirCarryOut::Produce,
    };
    word.insert(2, store(fixed(0xae)));
    run(&word, true);
    word[2] = store(fixed(0xa1));
    run(&word, false);
}

fn guarded() -> (MirProgram, MirPhysicalMemory) {
    let (mut p, map) = sample();
    let r = &mut p.routines[0];
    let b = &mut r.blocks[0];
    let mut second = b.clone();
    let mut empty = b.clone();
    second.id = MirBlockId(30);
    second.ops = vec![
        immediate(MirReg::A, 255),
        add_one(),
        to_y(),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(0xac),
            },
            width: MirWidth::Byte,
        },
    ];
    empty.id = MirBlockId(31);
    empty.ops.clear();
    b.ops.push(indirect_read(0));
    b.ops.push(compare(MirValue::ConstU8(3)));
    b.terminator = MirTerminator::Branch {
        cond: MirCond::FusedCompare {
            producer: MirOpRef {
                block: b.id,
                op_index: 5,
            },
            flag_test: MirFlagTest::CSet,
        },
        then_edge: MirEdge::plain(second.id),
        else_edge: MirEdge::plain(empty.id),
    };
    r.blocks.extend([second, empty]);
    (p, map)
}

#[test]
fn guarded_second_fetch_keeps_the_test_index_and_fused_producer() {
    let (mut p, map) = guarded();
    for _ in 0..2 {
        let q = scoped(&p, &map);
        let b = &q.routines[0].blocks;
        assert_eq!(b[0].ops.len(), 2);
        assert!(matches!(
            b[0].ops[0],
            MirOp::LoadIndirect {
                consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                    lo: MirFixedZpSlot(0xa0)
                }),
                ..
            }
        ));
        assert_eq!(b[0].ops[1], p.routines[0].blocks[0].ops[5]);
        assert!(matches!(
            b[0].terminator,
            MirTerminator::Branch {
                cond: MirCond::FusedCompare {
                    producer: MirOpRef { op_index: 1, .. },
                    ..
                },
                ..
            }
        ));
        assert_eq!(&b[1].ops[..3], &p.routines[0].blocks[1].ops[..3]);
        assert!(matches!(
            b[1].ops[3],
            MirOp::Load {
                src: MirAddr::FixedIndirectIndexedY {
                    zp: MirFixedZpSlot(0xa0)
                },
                ..
            }
        ));
        assert!(b[2].ops.is_empty());
        let MirTerminator::Branch {
            then_edge,
            else_edge,
            ..
        } = &mut p.routines[0].blocks[0].terminator
        else {
            unreachable!()
        };
        std::mem::swap(then_edge, else_edge);
    }
    let mut repeated = p.clone();
    repeated.routines[0].blocks[1].ops = vec![indirect_read(0)];
    let q = scoped(&repeated, &map);
    assert_eq!(
        q.routines[0].blocks[0].ops[0],
        q.routines[0].blocks[1].ops[0]
    );
}

#[test]
fn guarded_read_rejects_live_siblings_stale_compares_and_mutation() {
    let (p, map) = guarded();
    for n in 0..10 {
        let mut bad = p.clone();
        let b = &mut bad.routines[0].blocks;
        match n {
            0 => b[2].ops.push(load(fixed(0xad))),
            1 => b[2].terminator = MirTerminator::Jump(MirEdge::plain(b[1].id)),
            2 => b[1].terminator = MirTerminator::Jump(MirEdge::plain(b[1].id)),
            3 => b[1].ops.push(load(fixed(0xac))),
            4 => b[1].ops.insert(
                0,
                MirOp::Barrier {
                    effects: MirEffects::default(),
                },
            ),
            5 => b[1].ops.insert(0, store(fixed(0xa1))),
            6 => b[1].ops.insert(0, store(fixed(0xad))),
            7 => b[0].ops[5] = compare(MirValue::PointerCell(fixed(0xac))),
            8 => b[1].ops[0] = load(MirMem::Absolute(0xd200)),
            _ => {
                if let MirTerminator::Branch {
                    cond: MirCond::FusedCompare { producer, .. },
                    ..
                } = &mut b[0].terminator
                {
                    producer.op_index -= 1;
                }
            }
        }
        assert_eq!(scoped(&bad, &map), bad, "variant {n}");
    }
}

#[test]
fn captured_high_byte_supplies_only_a_proven_single_read() {
    let (mut p, map) = sample();
    let r = &mut p.routines[0];
    let MirStorageBase::Param(id) = r.frame.params[0].base else {
        unreachable!()
    };
    let stx = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
    };
    let low = MirMem::Param { id, offset: 0 };
    let high = MirMem::Param { id, offset: 1 };
    r.blocks[0].ops = vec![
        stx(high.clone()),
        store(low.clone()),
        immediate(MirReg::A, 1),
        store(fixed(0xe0)),
        load(low),
        store(fixed(0xac)),
        stx(fixed(0xad)),
        indirect_read(0),
    ];
    let selected = scoped(&p, &map);
    let ops = &selected.routines[0].blocks[0].ops;
    assert_eq!(&ops[..4], &p.routines[0].blocks[0].ops[..4]);
    assert!(matches!(
        &ops[4..],
        [MirOp::LoadIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xa0)
            }),
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        }]
    ));
    for change in [
        immediate(MirReg::X, 7),
        store(high),
        store(MirMem::Absolute(0xa1)),
        indexed_store(0xb0),
    ] {
        let mut bad = p.clone();
        bad.routines[0].blocks[0].ops.insert(4, change);
        assert_eq!(scoped(&bad, &map), bad);
    }
    for observer in [
        indirect_read(1),
        load(fixed(0xad)),
        load(MirMem::Absolute(0xac)),
    ] {
        let mut bad = p.clone();
        bad.routines[0].blocks[0].ops.push(observer);
        assert_eq!(scoped(&bad, &map), bad);
    }
}

#[test]
fn indexed_scan_requires_x_and_the_physical_high_byte_on_every_backedge() {
    let (mut p, map) = sample();
    let r = &mut p.routines[0];
    let MirStorageBase::Param(id) = r.frame.params[0].base else {
        unreachable!()
    };
    let stx = |mem| MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
    };
    let low = MirMem::Param { id, offset: 0 };
    let high = MirMem::Param { id, offset: 1 };
    let mut body = r.blocks[0].clone();
    let mut exit = body.clone();
    body.id = MirBlockId(30);
    exit.id = MirBlockId(31);
    exit.ops.clear();
    r.blocks[0].ops = vec![store(low.clone()), stx(high.clone())];
    r.blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(body.id));
    let indexed = |zp| MirOp::Load {
        src: MirAddr::FixedIndirectIndexedY {
            zp: MirFixedZpSlot(zp),
        },
        dst: MirDef::Reg(MirReg::A),
        width: MirWidth::Byte,
    };
    body.ops = vec![
        load(low),
        store(fixed(0xac)),
        stx(fixed(0xad)),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::Y),
            src: MirAddr::Direct(fixed(0xe0)),
            width: MirWidth::Byte,
        },
        indexed(0xac),
        compare(MirValue::ConstU8(0)),
    ];
    body.terminator = MirTerminator::Branch {
        cond: MirCond::FusedCompare {
            producer: MirOpRef {
                block: body.id,
                op_index: 5,
            },
            flag_test: MirFlagTest::ZClear,
        },
        then_edge: MirEdge::plain(body.id),
        else_edge: MirEdge::plain(exit.id),
    };
    r.blocks.extend([body, exit]);
    let selected = scoped(&p, &map);
    let b = &selected.routines[0].blocks[1];
    let original = &p.routines[0].blocks[1].ops;
    assert_eq!(
        b.ops,
        [original[3].clone(), indexed(0xa0), original[5].clone()]
    );
    assert!(matches!(
        b.terminator,
        MirTerminator::Branch {
            cond: MirCond::FusedCompare {
                producer: MirOpRef { op_index: 2, .. },
                ..
            },
            ..
        }
    ));
    for changed in [
        immediate(MirReg::X, 2),
        store(high),
        store(MirMem::Absolute(0xa1)),
        indexed_store(0xb0),
        load(fixed(0xad)),
        MirOp::Barrier {
            effects: MirEffects::default(),
        },
    ] {
        let mut bad = p.clone();
        let body = &mut bad.routines[0].blocks[1];
        body.ops.insert(5, changed);
        let MirTerminator::Branch {
            cond: MirCond::FusedCompare { producer, .. },
            ..
        } = &mut body.terminator
        else {
            unreachable!()
        };
        producer.op_index += 1;
        assert_eq!(scoped(&bad, &map), bad);
    }
}
