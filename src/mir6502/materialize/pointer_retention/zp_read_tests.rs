use super::*;
use crate::mir6502::ir::MirBlock;

#[path = "../../../../tests/support/pointer_zp_read.rs"]
mod inputs;

fn transform(p: &MirProgram) -> &MirRoutine {
    p.routines.iter().find(|r| r.name == "Transform").unwrap()
}
fn body(p: &MirProgram) -> &MirBlock {
    transform(p)
        .blocks
        .iter()
        .find(|b| b.ops.iter().any(|op| matches!(op, MirOp::Call { .. })))
        .unwrap()
}
fn body_mut(p: &mut MirProgram) -> &mut MirBlock {
    let (owner, id) = (transform(p).id, body(p).id);
    p.routines
        .iter_mut()
        .find(|r| r.id == owner)
        .unwrap()
        .blocks
        .iter_mut()
        .find(|b| b.id == id)
        .unwrap()
}

fn call(b: &MirBlock) -> usize {
    b.ops
        .iter()
        .position(|o| matches!(o, MirOp::Call { .. }))
        .unwrap()
}

fn emitted(p: &MirProgram) -> Vec<u8> {
    crate::mir6502::verify_program(p, crate::mir6502::MirPhase::PreEmission).unwrap();
    let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
    crate::mir6502::emit::emit_program(p, 0x3000, &mut emitter).unwrap();
    emitter.finish().unwrap()
}

#[test]
fn setup_only_removes_the_second_pair_and_preserves_native_carry_chains() {
    let input = fixture(&inputs::source(true, false));
    let mut config = Mir6502Config::optimized();
    config.enable_pointer_promotion = false;
    for (kind, carry, setup, opcode) in [
        (MirBinaryOp::Add, MirCarryIn::Clear, 0x18, 0x65),
        (MirBinaryOp::Sub, MirCarryIn::Set, 0x38, 0xe5),
    ] {
        for previous in [None, Some(0), Some(255)] {
            let mut p = input.clone();
            let b = body_mut(&mut p);
            let i = b
                .ops
                .iter()
                .position(|o| matches!(o, MirOp::Binary { .. }))
                .unwrap();
            let MirOp::Binary { op, carry_in, .. } = &mut b.ops[i] else {
                unreachable!()
            };
            *op = kind;
            *carry_in = Some(if previous.is_some() {
                MirCarryIn::FromPrevious
            } else {
                carry
            });
            let mut bytes = vec![0xa9, 3, setup];
            if let Some(value) = previous {
                // Starting at 3, adding or subtracting 0 and 255 gives both carry states.
                b.ops.insert(
                    i,
                    MirOp::Binary {
                        op: kind,
                        dst: MirDef::Reg(MirReg::A),
                        left: MirValue::Def(MirDef::Reg(MirReg::A)),
                        right: MirValue::ConstU8(value),
                        width: MirWidth::Byte,
                        carry_in: Some(carry),
                        carry_out: MirCarryOut::Produce,
                    },
                );
                bytes.extend([opcode + 4, value]);
            }
            bytes.extend([opcode, 0xe0]);
            let mut expected = p.clone();
            let block = body_mut(&mut expected);
            let start = call(block) + 1;
            block.ops.drain(start..start + 4);
            let selected = select_costed(p.clone(), &config, 0x3000, false).unwrap();
            assert_eq!(body(&selected).ops, body(&expected).ops);
            assert_eq!(selected, expected);
            let output = emitted(&selected);
            assert_eq!(
                output.windows(bytes.len()).filter(|w| *w == bytes).count(),
                1,
                "{bytes:02x?}"
            );
            assert!(output.len() < emitted(&p).len());
        }
    }
}

#[test]
fn arithmetic_exception_does_not_flow_into_a_successor() {
    let mut p = fixture(&inputs::source(true, false));
    let map = memory(&p, &p, 0x3000).unwrap();
    assert_ne!(apply(&p, &p, &map, true, false).unwrap().0, p);
    let next = MirBlockId(transform(&p).blocks.iter().map(|b| b.id.0).max().unwrap() + 1);
    let b = body_mut(&mut p);
    let start = call(b) + 1;
    let tail = MirBlock {
        id: next,
        label: "reload".into(),
        params: vec![],
        ops: b.ops.split_off(start),
        terminator: std::mem::replace(&mut b.terminator, MirTerminator::Jump(MirEdge::plain(next))),
    };
    p.routines
        .iter_mut()
        .find(|r| r.name == "Transform")
        .unwrap()
        .blocks
        .push(tail);
    let map = memory(&p, &p, 0x3000).unwrap();
    assert_eq!(apply(&p, &p, &map, true, false).unwrap().0, p);
}

fn store_a(mem: MirMem) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }
}

fn replay(before: &MirProgram, selected: &MirProgram, map: &MirPhysicalMemory) -> bool {
    replay_selected(
        before,
        selected,
        map,
        &Mir6502Config::optimized(),
        false,
        &CounterHomes::default(),
        &crate::mir6502::trace::Trace::disabled(),
    )
}

#[test]
fn replay_rechecks_placement_and_each_physical_call_write() {
    let p = fixture(&inputs::source(true, false));
    let selected = select_costed(p.clone(), &Mir6502Config::optimized(), 0x3000, false).unwrap();
    let map = memory(&selected, &p, 0x3000).unwrap();
    assert!(replay(&p, &selected, &map));
    let old = address_values::Cost::measure(&p, 0x3000).unwrap();
    let new = address_values::Cost::measure(&selected, 0x3000).unwrap();
    assert!(new.bytes < old.bytes && new.does_not_grow(&old, transform(&p).id));

    let b = body(&p);
    let index = p.globals.iter().find(|g| g.name == "index").unwrap().id;
    let mut moved = map.clone();
    moved.global(index, 0x100, 1, false);
    assert!(!replay(&p, &selected, &moved));
    // The callee writes through a distinct name that aliases just one lane.
    let alias = crate::nir::SymbolId(999);
    let add_write = |program: &mut MirProgram| {
        let r = program
            .routines
            .iter_mut()
            .find(|r| r.name == "Convert")
            .unwrap();
        r.blocks
            .iter_mut()
            .find(|block| matches!(block.terminator, MirTerminator::Return))
            .unwrap()
            .ops
            .push(store_a(MirMem::Global {
                id: alias,
                offset: 0,
            }));
    };
    let mut before = p.clone();
    let mut after = selected.clone();
    add_write(&mut before);
    add_write(&mut after);
    let i = call(b);
    let address = |n: usize| {
        let MirOp::Load {
            src: MirAddr::Direct(mem),
            ..
        } = &b.ops[n]
        else {
            panic!()
        };
        map.address(transform(&p).id, mem).unwrap()
    };
    for byte in [
        address(0),
        address(2),
        address(i + 1),
        address(i + 3),
        0xac,
        0xad,
        0xe2,
    ] {
        let mut changed = map.clone();
        changed.global(alias, byte, 1, true);
        let writes = CallWrites::analyze(&after, &changed)
            .for_call(&b.ops[i], transform(&p).id, &changed)
            .unwrap();
        assert!(writes.contains(&byte));
        assert_eq!(
            replay(&before, &after, &changed),
            byte == 0xe2,
            "alias at ${byte:04x}"
        );
        if byte != 0xe2 {
            assert_eq!(
                apply(&before, &after, &changed, true, false).unwrap().0,
                before
            );
        }
    }
}

#[test]
fn argument_writes_unknown_calls_and_other_barriers_keep_the_refresh() {
    let input = fixture(&inputs::source(true, false));
    let unchanged = |p: &MirProgram| {
        let map = memory(&input, &input, 0x3000).unwrap();
        assert_eq!(apply(p, p, &map, true, false).unwrap().0, *p);
    };
    let i = call(body(&input));
    for home in [Some(0xac), Some(0xad), None] {
        let mut p = input.clone();
        let MirOp::Call { target, args, .. } = &mut body_mut(&mut p).ops[i] else {
            panic!()
        };
        if let Some(slot) = home {
            args[0].home = MirArgHome::FixedZeroPage(MirFixedZpSlot(slot));
        } else {
            *target = MirCallTarget::Indirect {
                target: MirValue::ConstU16(0x6000),
                width: MirWidth::Word,
            };
        }
        unchanged(&p);
    }
    for op in [
        MirOp::ReadVolatileByte {
            source: MirMem::Absolute(0xe0),
        },
        MirOp::MaterializeAddress {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xac),
            }),
            value: MirValue::ConstU16(0x7100),
        },
    ] {
        let mut p = input.clone();
        body_mut(&mut p).ops.insert(i + 1, op);
        unchanged(&p);
    }
    let p = fixture(&inputs::source(true, true));
    let selected = select_costed(p.clone(), &Mir6502Config::optimized(), 0x3000, false).unwrap();
    assert_eq!(p, selected);
}

#[test]
fn live_a_or_nz_keeps_the_loads_when_pair_stores_disappear() {
    for flag in [None, Some(MirFlagTest::ZSet), Some(MirFlagTest::NSet)] {
        let mut p = fixture(&inputs::source(true, false));
        let exit = transform(&p)
            .blocks
            .iter()
            .find(|b| matches!(b.terminator, MirTerminator::Return))
            .unwrap()
            .id;
        let b = body_mut(&mut p);
        let start = call(b) + 1;
        if let Some(flag) = flag {
            b.ops.truncate(start + 4);
            let MirTerminator::Jump(then_edge) = b.terminator.clone() else {
                panic!()
            };
            b.terminator = MirTerminator::Branch {
                cond: MirCond::FlagTest(flag),
                then_edge,
                else_edge: MirEdge::plain(exit),
            };
        } else {
            b.ops.insert(
                start + 4,
                store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))),
            );
        }
        let mut expected = b.ops.clone();
        expected.remove(start + 3);
        expected.remove(start + 1);
        let map = memory(&p, &p, 0x3000).unwrap();
        let selected = apply(&p, &p, &map, true, false).unwrap().0;
        assert_eq!(body(&selected).ops, expected);
    }
}

#[test]
fn late_cleanup_keeps_an_observed_capture_and_the_original_frame() {
    use crate::mir6502::late_cleanup::{
        self,
        preservation::{Family, Preservation},
    };
    let config = Mir6502Config::optimized();
    for observed in [false, true] {
        let mut p = fixture(&inputs::source(true, false));
        let b = body_mut(&mut p);
        let low = b.ops[1].clone();
        let high = b.ops[3].clone();
        if observed {
            // Publish the low spill after the indexed store, independently of the reload.
            let load = b.ops[call(b) + 1].clone();
            b.ops
                .extend([load, store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0)))]);
        }
        let mut proof = Preservation::new(true);
        proof.begin(&p);
        let retained = proof
            .select(Family::PointerRetention, p.clone(), |input| {
                select_costed(input, &config, 0x3000, false)
            })
            .unwrap();
        assert_eq!(body(&retained).ops.len() + 4, body(&p).ops.len());
        assert!(body(&retained).ops.contains(&low) && body(&retained).ops.contains(&high));
        let cleaned = late_cleanup::select(
            retained,
            &proof,
            None,
            &config,
            0x3000,
            crate::runtime::Runtime::ActionCart,
            &crate::mir6502::trace::Trace::disabled(),
        )
        .unwrap();
        assert_eq!(body(&cleaned).ops.contains(&low), observed);
        assert!(!body(&cleaned).ops.contains(&high));
        assert_eq!(transform(&cleaned).frame, transform(&p).frame);
        emitted(&cleaned);
    }
}
