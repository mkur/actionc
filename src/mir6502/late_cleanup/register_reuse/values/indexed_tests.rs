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

fn marking() -> (MirProgram, MirPhysicalMemory) {
    use crate::mir6502::late_cleanup::tests::{imm, load};
    let (mut p, m) = object(0xe2, 2);
    let b = &mut p.routines[0].blocks;
    let mut body = b[0].clone();
    body.id = MirBlockId(1);
    let mut end = b[0].clone();
    end.id = MirBlockId(2);
    b[0].ops = vec![
        imm(31),
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::PointerCell(glob(1)),
            signed: false,
            width: MirWidth::Byte,
        },
    ];
    b[0].terminator = branch(MirCond::FlagTest(MirFlagTest::CSet), 1, 2);
    let consumer = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xac),
    });
    body.ops = vec![
        MirOp::MaterializeIndexedAddress {
            consumer,
            base: MirValue::ConstU16(0x8000),
            index: MirValue::Word {
                lo: Box::new(MirValue::PointerCell(glob(0))),
                hi: Box::new(MirValue::PointerCell(glob(1))),
            },
            scale: 1,
        },
        MirOp::StoreIndirect {
            consumer,
            offset: 0,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
        },
        load(glob(0)),
    ];
    b.extend([body, end]);
    (p, m)
}

#[test]
fn y_proof_requires_an_unchanged_word_and_fixed_page_alignment() {
    use crate::mir6502::late_cleanup::tests::{imm, load};
    let (p, m) = marking();
    assert_eq!(count(&p, &m), 1);
    let mut q = p.clone();
    q.routines[0].blocks[1].ops.insert(1, imm(0));
    assert_eq!(count(&q, &m), 2);
    for change in 0..7 {
        let mut q = p.clone();
        let ops = &mut q.routines[0].blocks[1].ops;
        match change {
            0 | 1 | 2 => {
                if let MirOp::MaterializeIndexedAddress { base, .. } = &mut ops[0] {
                    *base = [
                        MirValue::ConstU16(0x8001),
                        MirValue::GlobalAddr(crate::nir::SymbolId(0)),
                        MirValue::ConstU16(0xe000),
                    ][change]
                        .clone();
                }
            }
            3 => ops.insert(
                2,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::Y),
                    value: 7,
                    width: MirWidth::Byte,
                },
            ),
            4 => ops[2] = load(glob(1)),
            5 => {
                let pair = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
                    lo: MirFixedZpSlot(0xe1),
                });
                for op in ops {
                    if let MirOp::MaterializeIndexedAddress { consumer, .. }
                    | MirOp::StoreIndirect { consumer, .. } = op
                    {
                        *consumer = pair;
                    }
                }
            }
            _ => ops.insert(
                2,
                MirOp::Barrier {
                    effects: Default::default(),
                },
            ),
        }
        assert_eq!(count(&q, &m), 0, "change {change}");
    }
}

#[test]
fn compound_low_input_is_explicit_and_needs_the_same_proof() {
    let (mut p, m) = marking();
    for value in [
        MirValue::ConstU8(0),
        MirValue::ConstU8(1),
        MirValue::ConstU8(255),
        MirValue::PointerCell(glob(0)),
    ] {
        p.routines[0].blocks[1].ops[2] = MirOp::AddByteToWordMem {
            mem: glob(0),
            value: value.clone(),
            low: MirWordLowInput::Memory,
        };
        let mut q = p.clone();
        let edits = apply(&mut q, Some(&m), &Trace::disabled()).unwrap();
        assert_eq!(edits.len(), 1);
        let op = &q.routines[0].blocks[1].ops[2];
        assert_eq!(
            op,
            &MirOp::AddByteToWordMem {
                mem: glob(0),
                value: value.clone(),
                low: MirWordLowInput::Y
            }
        );
        let effects = classify_op(op);
        assert!(effects.reads_reg(MirReg::Y));
        assert_eq!(
            effects.memory.reads(&glob(0)),
            matches!(value, MirValue::PointerCell(_))
        );
        assert!(effects.memory.reads(&glob(1)) && effects.memory.may_write(&glob(1)));
        assert!(effects.memory.definitely_writes(&glob(0)));
        assert!(!effects.memory.definitely_writes(&glob(1)));
        assert_eq!(count(&q, &m), 0);
        let mut bad = q.clone();
        bad.routines[0].blocks[1].ops.remove(0);
        assert!(
            crate::mir6502::verify_program(&bad, MirPhase::PreEmission)
                .unwrap_err()
                .iter()
                .any(|e| e.message.contains("Y word input"))
        );
        if let MirOp::AddByteToWordMem { mem, .. } = &mut q.routines[0].blocks[1].ops[2] {
            *mem = glob(1);
        }
        assert!(
            crate::mir6502::verify_program(&q, MirPhase::PreEmission)
                .unwrap_err()
                .iter()
                .any(|e| e.message.contains("Y word input"))
        );
    }
}

#[atari_test::case]
fn physical_only_candidate_measures_once_and_respects_lost_disjointness() {
    use crate::mir6502::late_cleanup::{select, tests::clean};
    use crate::mir6502::trace::Mir6502Trace;
    let (mut p, mut m) = comparison(MirReg::X);
    let config = Mir6502Config {
        enable_register_value_reuse: true,
        ..Mir6502Config::optimized()
    };
    let run = |p: &MirProgram| {
        let session = Mir6502Trace::default();
        let out = select(
            p.clone(),
            &clean(p),
            None,
            &config,
            0x3000,
            crate::runtime::Runtime::Standalone,
            &session.context(),
        )
        .unwrap();
        (out, session)
    };
    // This opportunity has no dead stores or fixed-pair expansion.
    let (selected, session) = run(&p);
    assert_ne!(
        selected,
        p,
        "{:?}",
        session
            .events()
            .iter()
            .filter(|e| e.kind == "late-cleanup-result" || e.kind == "late-cleanup-verification")
            .collect::<Vec<_>>()
    );
    assert_eq!(session.manifest()["work"]["emission_invocations"], 2);
    m.protect_execution_ranges(vec![(0x8000, 0x8001)]);
    assert_eq!(count(&p, &m), 0);
    // One byte short. Discover the shape, then decline at the control map.
    p.globals[0].storage_size = 256;
    let (restored, session) = run(&p);
    assert_eq!(restored, p);
    assert_eq!(session.manifest()["work"]["emission_invocations"], 1);
    assert!(
        session
            .events()
            .iter()
            .any(|e| e.kind == "register-reuse-site" && e.data["reason"] == "Extent")
    );
    assert!(
        !session
            .events()
            .iter()
            .any(|e| e.kind == "register-reuse-accepted")
    );
}

#[atari_test::case]
fn indexed_reuse_and_store_deletion_preserve_an_independent_fused_compare() {
    use crate::mir6502::late_cleanup::{
        select,
        tests::{clean, imm, store},
    };
    use crate::mir6502::trace::Mir6502Trace;
    let (mut p, m) = comparison(MirReg::X);
    let barrier = MirOp::Barrier {
        effects: MirEffects {
            memory_reads: MirMemoryEffect::All,
            memory_writes: MirMemoryEffect::All,
            opaque: true,
            ..Default::default()
        },
    };
    let ordered = |address| {
        vec![
            barrier.clone(),
            imm(1),
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(address)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            barrier.clone(),
        ]
    };
    p.routines[0].blocks[2].ops = ordered(0x8001);
    assert_eq!(count(&p, &m), 0);
    p.routines[0].blocks[2].ops.pop();
    assert_eq!(count(&p, &m), 0);
    p.routines[0].blocks[2].ops = ordered(0xd400);
    assert_eq!(count(&p, &m), 1);
    let block = &mut p.routines[0].blocks[2];
    let store_index = block.ops.len() + 1;
    block.ops.extend([
        imm(0),
        store(),
        MirOp::Compare {
            dst: MirCondDest::Flags,
            op: MirCompareOp::Lt,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(1),
            width: MirWidth::Byte,
            signed: false,
        },
    ]);
    block.terminator = branch(
        MirCond::FusedCompare {
            producer: MirOpRef {
                block: block.id,
                op_index: block.ops.len() - 1,
            },
            flag_test: MirFlagTest::CClear,
        },
        3,
        3,
    );
    let mut expected = block.clone();
    expected.ops.remove(store_index);
    let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        ..
    } = &mut expected.terminator else { unreachable!() };
    producer.op_index -= 1;
    let session = Mir6502Trace::default();
    let config = Mir6502Config {
        enable_register_value_reuse: true,
        ..Mir6502Config::optimized()
    };
    let selected = select(
        p.clone(),
        &clean(&p),
        None,
        &config,
        0x3000,
        crate::runtime::Runtime::Standalone,
        &session.context(),
    )
    .unwrap();
    assert_eq!(selected.routines[0].blocks[2], expected);
    assert!(selected.routines[0].blocks[1].ops.is_empty());
}
