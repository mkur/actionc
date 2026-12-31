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
         PROC Main() First() Second() Dynamic() RETURN"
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
        known.publish_scheduled(p, r, fuse, &Trace::disabled());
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

#[test]
fn standalone_callee_first_pointer_capture() {
    let p = pending_program("IF a THEN dst^=b FI");
    let r = &p.routines[0];
    let known = publish(&p, true, false);
    let origins = |facts: &MirKnownCalleeSummaries, purpose| {
        formal_origins(&p, r, facts, purpose).destinations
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
