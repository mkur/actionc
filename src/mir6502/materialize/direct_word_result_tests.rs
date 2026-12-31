use super::*;

fn target(offset: u16) -> MirMem {
    MirMem::Global {
        id: SymbolId(0),
        offset,
    }
}

fn program(op: MirBinaryOp) -> MirProgram {
    let mut p = word_result_proof_tests::program();
    let r = &mut p.routines[0];
    r.frame.spills.push(MirSpillId(0));
    r.frame.zero_page_allocations.push(MirZpAllocation {
        slot: MirZpSlot(0),
        start: MirFixedZpSlot(0xe0),
        size: 1,
    });
    let mut ops = staged_word_store_ops(
        &MirMem::ZeroPage(MirZpSlot(0)),
        &MirMem::Spill {
            id: MirSpillId(0),
            offset: 0,
        },
        &target(0),
    );
    for i in [1, 4] {
        let MirOp::Binary {
            op: operation,
            right,
            carry_in,
            ..
        } = &mut ops[i]
        else {
            unreachable!()
        };
        *operation = op;
        *right = MirValue::PointerCell(target(u16::from(i == 4)));
        if i == 1 && op == MirBinaryOp::Sub {
            *carry_in = Some(MirCarryIn::Set);
        }
    }
    r.blocks[0].ops = ops;
    p
}

fn check(mut p: MirProgram, enabled: bool, peepholes: bool, expected: bool) {
    let layout = MaterializeLayout::new(&p, 0x3000);
    let r = &mut p.routines[0];
    let mut config = Mir6502Config::optimized();
    let mut reference = r.clone();
    if expected {
        let ops = &mut reference.blocks[0].ops;
        *ops = [0, 1, 7, 3, 4, 9].map(|i| ops[i].clone()).into();
    } else {
        // Independent folds such as an adjacent STA/LDA can still apply.
        config.enable_direct_word_results = false;
        run_analyzed_rhs_and_adjacent_reloads(
            &mut reference,
            &layout,
            &config,
            &mut MirPeepholeStats::default(),
        )
        .unwrap();
    }
    config.enable_direct_word_results = enabled;
    config.enable_peepholes = peepholes;
    let mut stats = MirPeepholeStats::default();
    run_analyzed_rhs_and_adjacent_reloads(r, &layout, &config, &mut stats).unwrap();
    assert_eq!(r.blocks, reference.blocks);
    assert_eq!(
        stats.aggregate_counts().get("direct-word-result").copied(),
        expected.then_some(1)
    );
}

#[test]
fn arithmetic_keeps_the_high_inputs_and_carry_chain_in_mixed_homes() {
    for op in [MirBinaryOp::Add, MirBinaryOp::Sub] {
        let mut p = program(op);
        check(p.clone(), true, true, true);
        check(p.clone(), false, true, false);
        check(p.clone(), true, false, false);
        let ops = &mut p.routines[0].blocks[0].ops;
        ops[3] = MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            value: 0,
        };
        let MirOp::Binary { right, .. } = &mut ops[4] else {
            unreachable!()
        };
        *right = MirValue::ConstU8(0xff);
        check(p, true, true, true);
    }
}

#[test]
fn either_high_read_can_interfere_with_either_low_write() {
    for right in [false, true] {
        for mem in [
            target(0),
            MirMem::ZeroPage(MirZpSlot(0)),
            MirMem::ZeroPage(MirZpSlot(1)),
            MirMem::Global {
                id: SymbolId(1),
                offset: 0,
            },
            MirMem::Absolute(0xd000),
            MirMem::FixedZeroPage(MirFixedZpSlot(0xaa)),
        ] {
            let mut p = program(MirBinaryOp::Add);
            let mut alias = p.globals[0].clone();
            alias.id = SymbolId(1);
            alias.backing = MirGlobalBacking::Alias {
                target: SymbolId(0),
                offset: 0,
            };
            p.globals.push(alias);
            let r = &mut p.routines[0];
            r.frame.zero_page_allocations.push(MirZpAllocation {
                slot: MirZpSlot(1),
                start: MirFixedZpSlot(0xe0),
                size: 1,
            });
            let ops = &mut r.blocks[0].ops;
            if right {
                let MirOp::Binary { right, .. } = &mut ops[4] else {
                    unreachable!()
                };
                *right = MirValue::PointerCell(mem);
            } else {
                ops[3] = MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(mem),
                    width: MirWidth::Byte,
                };
            }
            check(p, true, true, false);
        }
    }
}

#[test]
fn rejects_unplaced_out_of_bounds_fixed_volatile_and_broken_chains() {
    let p = program(MirBinaryOp::Sub);
    let mut bad = p.clone();
    bad.routines[0].frame.zero_page_allocations.clear();
    check(bad, true, true, false);
    let mut bad = p.clone();
    bad.globals[0].storage_size = 1;
    check(bad, true, true, false);
    let mut bad = p.clone();
    bad.globals[0].backing = MirGlobalBacking::Absolute(0xd000);
    check(bad, true, true, false);
    let mut bad = p.clone();
    bad.routines[0].blocks[0].ops[3] = MirOp::ReadVolatileByte {
        source: MirMem::Absolute(0xd000),
    };
    check(bad, true, true, false);
    let mut bad = p.clone();
    let MirOp::Binary { carry_in, .. } = &mut bad.routines[0].blocks[0].ops[4] else {
        unreachable!()
    };
    *carry_in = Some(MirCarryIn::Set);
    check(bad, true, true, false);
    let mut bad = p.clone();
    bad.routines[0].blocks[0].ops.swap(7, 9);
    check(bad, true, true, false);
}

#[test]
fn either_byte_can_be_read_later_in_the_block_a_successor_or_on_a_backedge() {
    for i in [6, 8] {
        let p = program(MirBinaryOp::Add);
        let read = p.routines[0].blocks[0].ops[i].clone();
        let mut tail = p.clone();
        tail.routines[0].blocks[0].ops.push(read.clone());
        check(tail, true, true, false);
        let mut edge = p.clone();
        let blocks = &mut edge.routines[0].blocks;
        blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(MirBlockId(1)));
        blocks.push(MirBlock {
            id: MirBlockId(1),
            label: "next".into(),
            params: vec![],
            ops: vec![read.clone()],
            terminator: MirTerminator::Return,
        });
        check(edge, true, true, false);
        let mut cycle = p;
        let block = &mut cycle.routines[0].blocks[0];
        block.ops.insert(0, read);
        block.terminator = MirTerminator::Jump(MirEdge::plain(MirBlockId(0)));
        check(cycle, true, true, false);
    }
}

fn bitwise(op: MirBinaryOp) -> MirProgram {
    let mut p = program(op);
    let ops = &mut p.routines[0].blocks[0].ops;
    for i in [1, 4] {
        let MirOp::Binary {
            carry_in,
            carry_out,
            ..
        } = &mut ops[i]
        else {
            unreachable!()
        };
        *carry_in = None;
        *carry_out = MirCarryOut::Ignore;
    }
    p
}

#[test]
fn bitwise_results_require_matching_lanes_and_dead_temporaries() {
    for op in [MirBinaryOp::And, MirBinaryOp::Or, MirBinaryOp::Xor] {
        let p = bitwise(op);
        check(p.clone(), true, true, true);
        for i in [6, 8] {
            let mut live = p.clone();
            let ops = &mut live.routines[0].blocks[0].ops;
            ops.push(ops[i].clone());
            check(live, true, true, false);
        }
        let mut interrupted = p.clone();
        interrupted.routines[0].blocks[0].ops.insert(
            5,
            MirOp::WriteVolatileByte {
                source: MirReg::A,
                destination: MirMem::FixedZeroPage(MirFixedZpSlot(0x82)),
            },
        );
        check(interrupted, true, true, false);
        let mut mismatch = p;
        let MirOp::Binary { op: low, .. } = &mut mismatch.routines[0].blocks[0].ops[1] else {
            unreachable!()
        };
        *low = if op == MirBinaryOp::And {
            MirBinaryOp::Or
        } else {
            MirBinaryOp::And
        };
        check(mismatch, true, true, false);
    }
}

#[test]
fn doubling_requires_one_shift_and_the_same_high_input_twice() {
    let mut p = program(MirBinaryOp::Add);
    let ops = &mut p.routines[0].blocks[0].ops;
    let MirOp::Binary {
        op,
        carry_in,
        right,
        ..
    } = &mut ops[1]
    else {
        unreachable!()
    };
    *op = MirBinaryOp::Lsh;
    *carry_in = None;
    *right = MirValue::ConstU8(1);
    check(p.clone(), true, true, false);
    let MirOp::Binary { right, .. } = &mut p.routines[0].blocks[0].ops[4] else {
        unreachable!()
    };
    *right = MirValue::PointerCell(MirMem::Spill {
        id: MirSpillId(0),
        offset: 0,
    });
    check(p.clone(), true, true, true);
    let mut chain = p.clone();
    let ops = &mut chain.routines[0].blocks[0].ops;
    let mut step = ops[..6].to_vec();
    step[3] = MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::A),
        value: 0,
        width: MirWidth::Byte,
    };
    let MirOp::Binary { right, .. } = &mut step[4] else {
        unreachable!()
    };
    *right = MirValue::ConstU8(0);
    ops.splice(..0, step);
    check(chain, true, true, false);
    let MirOp::Binary { right, .. } = &mut p.routines[0].blocks[0].ops[1] else {
        unreachable!()
    };
    *right = MirValue::ConstU8(2);
    check(p, true, true, false);
}

#[test]
fn preserves_the_high_result_and_flags_for_branch_consumers() {
    for p in [
        program(MirBinaryOp::Add),
        program(MirBinaryOp::Sub),
        bitwise(MirBinaryOp::Xor),
    ] {
        for flag in [
            MirFlagTest::ZSet,
            MirFlagTest::NSet,
            MirFlagTest::CSet,
            MirFlagTest::VSet,
        ] {
            let mut branch = p.clone();
            let blocks = &mut branch.routines[0].blocks;
            blocks[0].terminator = MirTerminator::Branch {
                cond: MirCond::FlagTest(flag),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            };
            for id in [1, 2] {
                blocks.push(MirBlock {
                    id: MirBlockId(id),
                    label: format!("exit{id}"),
                    params: vec![],
                    ops: vec![MirOp::Store {
                        dst: MirAddr::Direct(MirMem::Absolute(0x600 + id as u16)),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    }],
                    terminator: MirTerminator::Return,
                });
            }
            check(branch, true, true, true);
        }
    }
}

#[test]
fn ordinary_record_field_must_fit_the_declared_extent() {
    let mut p = bitwise(MirBinaryOp::And);
    p.globals[0].width = None;
    for op in &mut p.routines[0].blocks[0].ops {
        if let MirOp::Store {
            dst: MirAddr::Direct(MirMem::Global { offset, .. }),
            ..
        } = op
        {
            *offset += 3;
        }
    }
    p.globals[0].storage_size = 5;
    check(p.clone(), true, true, true);
    p.globals[0].storage_size = 4;
    check(p, true, true, false);
}

#[test]
fn bitwise_operand_placement_precedes_result_forwarding() {
    let mut p = bitwise(MirBinaryOp::Xor);
    let r = &mut p.routines[0];
    r.frame
        .spills
        .extend([MirSpillId(1), MirSpillId(2), MirSpillId(3)]);
    let spill = |id| MirMem::Spill {
        id: MirSpillId(id),
        offset: 0,
    };
    let mut ops = staged_word_store_ops(&spill(1), &spill(0), &target(0));
    let mut prefix = vec![];
    for (offset, i) in [(0, 1), (1, 4)] {
        let operand = spill(2 + u32::from(offset));
        prefix.push(MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            src: MirAddr::Direct(MirMem::Local {
                id: LocalId(0),
                offset,
            }),
        });
        prefix.push(MirOp::Store {
            dst: MirAddr::Direct(operand.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        ops[i] = r.blocks[0].ops[i].clone();
        let MirOp::Binary { right, .. } = &mut ops[i] else {
            unreachable!()
        };
        *right = MirValue::PointerCell(operand);
    }
    prefix.extend(ops);
    r.blocks[0].ops = prefix;
    let layout = MaterializeLayout::new(&p, 0x3000);
    let mut stats = MirPeepholeStats::default();
    let r = &mut p.routines[0];
    run_analyzed_rhs_and_adjacent_reloads(r, &layout, &Mir6502Config::optimized(), &mut stats)
        .unwrap();
    for stat in ["word-bitwise-rhs-placement", "direct-word-result"] {
        assert_eq!(stats.aggregate_counts().get(stat), Some(&1));
    }
    assert_eq!(r.blocks[0].ops.len(), 6);
}

#[test]
fn leaves_a_result_feeding_indirect_pointer_setup_to_address_selection() {
    let mut p = program(MirBinaryOp::Add);
    let ops = &mut p.routines[0].blocks[0].ops;
    for (offset, slot) in [(0, POINTER_SCRATCH_LO), (1, POINTER_SCRATCH_HI)] {
        ops.extend([
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte,
                src: MirAddr::Direct(target(offset)),
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        ]);
    }
    check(p, true, true, false);
}
