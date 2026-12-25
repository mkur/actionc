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
