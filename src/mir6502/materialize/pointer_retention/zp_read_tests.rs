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
