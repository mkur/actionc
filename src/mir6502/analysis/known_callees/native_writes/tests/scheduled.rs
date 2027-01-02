//! Exercise the interval between matching the entry copy and resolving its helper.
use super::*;
use crate::mir6502::trace::Trace;

fn pending_program(body: &str) -> MirProgram {
    let input = lower(&format!(
        "BYTE POINTER unknown=$690
         PROC Change(BYTE a,b,count BYTE POINTER dst) {body} RETURN
         PROC First() Change(1,2,3,$7100) RETURN
         PROC Second() Change(1,2,3,$7201) RETURN
         PROC Dynamic() Change(1,2,3,unknown+1) RETURN
         PROC Alias() Change(1,2,3,$EE) RETURN
         PROC Main() First() Second() Dynamic() Alias() RETURN"
    ));
    let mut p = crate::mir6502::materialize_program_with_origin_and_runtime(
        crate::mir6502::lower_program(&input).unwrap(),
        &Default::default(),
        0x3000,
        crate::runtime::Runtime::Standalone,
    )
    .unwrap();
    bind_capture(&mut p.routines[0], 0xea);
    p.runtime_helpers.clear();
    p
}

fn publish(p: &MirProgram, matched: bool, fuse: bool) -> MirKnownCalleeSummaries {
    let mut known = MirKnownCalleeSummaries::scheduled(p, 0x3000);
    known.pending.entry(p.routines[0].id).or_default().capture = matched;
    for r in &p.routines {
        let plan = crate::mir6502::materialize::branch_storage::plan(r, fuse);
        known.publish_scheduled(p, r, fuse, &Trace::disabled(), &plan);
    }
    known
}

fn check_calls(p: &MirProgram, known: &MirKnownCalleeSummaries) {
    for (i, address) in [(1, 0x7100), (2, 0x7201)] {
        let writes = known.get(p.routines[i].id).unwrap().writes();
        assert!(
            matches!(writes, MirKnownMemoryWrites::Pointee { numeric, formals, .. }
            if numeric == &[(address, 1)] && formals.is_empty()),
            "{writes:?}"
        );
    }
    assert_eq!(
        known.get(p.routines[3].id).unwrap().writes(),
        &MirKnownMemoryWrites::Unknown
    );
}

#[atari_test::case]
fn standalone_callee_first_pointer_capture() {
    let p = pending_program("IF a THEN dst^=b FI");
    let r = &p.routines[0];
    let known = publish(&p, true, false);
    let origins = |facts: &MirKnownCalleeSummaries, purpose| {
        formal_origins(&p, r, facts, purpose, &BTreeSet::new()).destinations
    };
    assert!(origins(&known, TracePurpose::NumericObservation).is_empty());
    assert!(origins(&publish(&p, false, false), TracePurpose::Preservation).is_empty());
    let stores = origins(&known, TracePurpose::Preservation);
    assert_eq!(stores.len(), 1);
    let (site, arg) = stores.first_key_value().unwrap();
    assert!(matches!(site, MirSite::Op {block, ..} if *block != r.blocks[0].id));
    assert_eq!(arg.index, 3);
    check_calls(&p, &known);

    for byte in [0xed, 0xee] {
        let mut bad = p.clone();
        bad.routines[0].blocks[0].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
            src: MirValue::ConstU8(0),
            width: MirWidth::Byte,
        });
        assert_eq!(
            publish(&bad, true, false).get(r.id).unwrap().writes(),
            &MirKnownMemoryWrites::Unknown
        );
    }
    let mut bad = p.clone();
    let MirOp::SArgsCapture { byte_count, .. } = &mut bad.routines[0].blocks[0].ops[0] else {
        panic!()
    };
    *byte_count -= 1;
    assert_eq!(
        publish(&bad, true, false).get(r.id).unwrap().writes(),
        &MirKnownMemoryWrites::Unknown
    );
}

#[atari_test::case]
fn standalone_callee_first_pointer_loop() {
    use crate::mir6502::{
        ir::{MirCompareOp, MirCond, MirSpillId, MirTempId},
        materialize::branch_storage,
    };
    let mut p = pending_program("WHILE count DO IF a THEN dst^==+1 ELSE dst^==-1 FI count==-1 OD");
    // Recreate the scheduled form before the final branch selection.
    let r = &mut p.routines[0];
    let temp = MirTempId(100);
    let branch = r
        .blocks
        .iter_mut()
        .find(|b| matches!(b.terminator, MirTerminator::Branch { .. }))
        .unwrap();
    let MirTerminator::Branch { cond, .. } = &mut branch.terminator else {
        unreachable!()
    };
    *cond = MirCond::BoolValue(MirValue::Def(MirDef::VTemp(temp)));
    branch.ops.push(MirOp::Compare {
        dst: MirCondDest::Temp(temp),
        op: MirCompareOp::Ne,
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(0),
        width: MirWidth::Byte,
        signed: false,
    });
    r.frame.spills.push(MirSpillId(200));
    let sites = branch_storage::plan(r, true).flags;
    assert_eq!(sites.len(), 1);
    let r = &p.routines[0];
    let known = publish(&p, true, true);
    let stores = formal_origins(&p, r, &known, TracePurpose::Preservation, &sites).destinations;
    assert_eq!(stores.len(), 2);
    assert!(stores.values().all(|arg| arg.index == 3));
    check_calls(&p, &known);
    assert_eq!(
        known.get(p.routines[4].id).unwrap().writes(),
        &MirKnownMemoryWrites::Unknown
    );
    assert_eq!(
        publish(&p, true, false).get(r.id).unwrap().writes(),
        &MirKnownMemoryWrites::Unknown
    );

    // One arm can redirect the pointer on the next iteration.
    let call = p.routines[1]
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|op| matches!(op, MirOp::Call { .. }))
        .unwrap()
        .clone();
    for op in [
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xee))),
            src: MirValue::ConstU8(0),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x680)),
            src: MirValue::Def(MirDef::VTemp(temp)),
            width: MirWidth::Byte,
        },
        call, // recursive call has no published summary
    ] {
        let mut bad = p.clone();
        let arm = bad.routines[0]
            .blocks
            .iter_mut()
            .find(|b| {
                b.ops
                    .iter()
                    .any(|op| matches!(op, MirOp::StoreIndirect { .. }))
            })
            .unwrap();
        arm.ops.push(op);
        assert_eq!(
            publish(&bad, true, true).get(r.id).unwrap().writes(),
            &MirKnownMemoryWrites::Unknown
        );
    }
}
