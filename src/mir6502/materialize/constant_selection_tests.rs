use super::*;
use crate::mir6502::{
    PreEmission,
    analysis::{constant_selection::tests::baseline, word_load_sharing::tests::memory},
    emit,
};

fn bytes(p: &MirProgram, origin: u16) -> Vec<u8> {
    let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(origin);
    emit::emit_program(p, origin, &mut emitter).unwrap();
    emitter.finish().unwrap()
}

#[test]
fn rewrites_adjacent_tests_a_terminal_return_and_an_enclosing_loop() {
    let old = baseline();
    let map = memory(&old);
    let mut next = old.clone();
    let mut wins = vec![];
    for (r, original) in next.routines.iter_mut().zip(&old.routines) {
        let changed = rewrite(r, &map, |id, w| {
            let (proof, win) = w.unwrap();
            assert!(win.bytes > 0 && win.cycles.iter().all(|&x| x > 0));
            wins.push((id, proof.selection));
        })
        .unwrap();
        assert_eq!(changed, facts::possible(original));
        assert_eq!(r.frame, original.frame);
        assert!(
            r.blocks
                .iter()
                .all(|b| original.blocks.iter().any(|a| a.id == b.id))
        );
    }
    assert_eq!(
        wins.iter().map(|w| w.1).collect::<Vec<_>>(),
        [
            Selection::Or(96),
            Selection::Xor(20),
            Selection::Identity,
            Selection::Or(3),
            Selection::Or(96)
        ]
    );
    PreEmission::new(&next, 0x3000).verify().unwrap();
    for origin in [0x3000, 0x41c7] {
        let code = bytes(&next, origin);
        assert!(code.len() < bytes(&old, origin).len());
        for pattern in [
            &[0x29, 1, 0x09, 96, 0xa0, 2, 0x91][..],
            &[0x29, 4, 0x49, 20, 0x8d],
            &[0x29, 2, 0x8d],
            &[0x29, 128, 0x09, 3, 0x8d],
        ] {
            assert!(
                code.windows(pattern.len()).any(|s| s == pattern),
                "{code:02x?}"
            );
        }
    }
}

#[test]
fn rejects_stale_proposals_and_noncontiguous_layouts_without_mutation() {
    let p = baseline();
    let m = memory(&p);
    let original = p.routines.iter().find(|r| r.name == "WriteRows").unwrap();
    let mut r = original.clone();
    let id = r.blocks.iter().find(|b| facts::candidate(b)).unwrap().id;
    let g = MirRoutineGeneration::initial();
    let s = PostHomeAnalysisSnapshot::new(&r, g).unwrap();
    let mut proof = facts::prove(&s, id, &m).unwrap();
    proof.selection = Selection::Identity;
    assert!(matches!(transaction(&s, &m, &proof), Err(Decline::Test)));
    assert_eq!(&r, original);
    let a = s.cfg().block_index(proof.zero).unwrap();
    let join = s.cfg().block_index(proof.join).unwrap();
    r.blocks.swap(a, join);
    let before = r.clone();
    assert_eq!(
        rewrite(&mut r, &m, |_, w| assert!(matches!(
            w,
            Err(Decline::Layout)
        ))),
        Some(false)
    );
    assert_eq!(r, before);
}

#[test]
fn shrinking_the_loop_brings_its_backward_branch_to_minus_128() {
    let mut p = baseline();
    let r = p
        .routines
        .iter_mut()
        .find(|r| r.name == "WriteRows")
        .unwrap();
    // The control spans 49 bytes. Add 90 bytes before the original
    // accumulator load. Removing 11 then puts BCC exactly at the limit.
    let b = r.blocks.iter_mut().find(|b| facts::candidate(b)).unwrap();
    b.ops.splice(
        0..0,
        (0..45).map(|value| MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            value,
        }),
    );
    let MirTerminator::Branch {
        cond: MirCond::FusedCompare { producer, .. },
        ..
    } = &mut b.terminator
    else {
        unreachable!()
    };
    producer.op_index += 45;
    let m = memory(&p);
    let check = |p: &MirProgram| {
        bytes(p, 0x30b0)
            .windows(4)
            .any(|s| s == [0xe0, 0xa0, 0x90, 0x80])
    };
    assert!(!check(&p));
    let r = p
        .routines
        .iter_mut()
        .find(|r| r.name == "WriteRows")
        .unwrap();
    assert_eq!(rewrite(r, &m, |_, _| {}), Some(true));
    assert!(check(&p));
}
