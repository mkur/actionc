//! Exercise caller allocation using the same scheduled bodies with and
//! without the branch-only write refinement. No release policy switch.
use super::*;
use crate::runtime::Runtime;

fn trace_for(control: bool, t: Trace) -> Trace {
    let mut trace = ordered(
        t,
        Some(Capture {
            without_branch_writes: control,
            ..Default::default()
        }),
    );
    trace.callee_first = true;
    trace
}

fn example(body: &str, call: &str) -> crate::nir::NirProgram {
    mir::selection::transaction_tests::source(&format!(
        "BYTE gate=$680, out=$681, result=$682
         {body}
         PROC Keep(BYTE saved) {call} result=saved RETURN
         PROC Main() Keep(gate) RETURN"
    ))
}

fn control_input() -> crate::nir::NirProgram {
    example(
        "PROC Check() IF gate=0 THEN out=1 ELSE out=2 FI RETURN",
        "Check()",
    )
}

fn slots(p: &MirProgram, name: &str) -> Vec<u8> {
    p.routines
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .frame
        .resident_bytes()
        .into_iter()
        .map(|(_, slot)| slot.0)
        .collect()
}

/// Exercise the final checker without the scheduler's provisional write facts.
pub(super) fn check_popup(input: &crate::nir::NirProgram, origin: u16, trace: &Trace) {
    let tx = trace.transaction.as_ref().unwrap();
    let p = tx.homes.as_ref().unwrap().final_program.get().unwrap();
    let popup = p.routines.iter().find(|r| r.name == "PopUp").unwrap();
    let saved = popup
        .frame
        .locals
        .iter()
        .find(|l| l.name.as_deref() == Some("d"))
        .unwrap();
    let MirStorageBase::Local(id) = saved.base else {
        unreachable!()
    };
    let binding = popup
        .frame
        .local_homes
        .iter()
        .flatten()
        .find(|b| b.local == id)
        .unwrap();
    assert_eq!(binding.home, MirLocalHome::ZeroPage(MirFixedZpSlot(0xef)));

    let image = mir::finalize_output(
        input,
        p.clone(),
        origin,
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap();
    let valid = |trial: &MirProgram| preserves_bindings(p, trial, &image.memory, origin, trace);
    assert!(valid(p));
    // Range already writes $A3. The same instruction targeting the
    // caller's saved selection at $EF must fail the physical check.
    for (byte, accepted) in [(0xa3, true), (0xef, false)] {
        let mut trial = p.clone();
        let range = trial
            .routines
            .iter_mut()
            .find(|r| r.name == "Range")
            .unwrap();
        let exit = range
            .blocks
            .iter_mut()
            .find(|b| matches!(b.terminator, MirTerminator::Return))
            .unwrap();
        exit.ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        assert_eq!(valid(&trial), accepted);
    }
}

fn run(n: &crate::nir::NirProgram, control: bool) -> (MirProgram, Trace) {
    let trace = trace_for(control, Trace::disabled());
    mir::run_request(
        n,
        0x3000,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &trace,
    )
    .unwrap();
    let tx = trace.transaction.as_ref().unwrap();
    let image = tx.homes.as_ref().unwrap().final_program.get().unwrap();
    (image.clone(), trace)
}

#[atari_test::case]
fn standalone_callee_first_branch_caller() {
    let n = control_input();
    let (control, _) = run(&n, true);
    let (image, trace) = run(&n, false);
    assert!(slots(&control, "Keep").is_empty());
    assert_eq!(slots(&image, "Keep"), [0xa0]);

    // A concrete result store in the callee's taken arm must still be
    // checked against the live caller byte. An unrelated store is safe.
    let before = trace
        .transaction
        .as_ref()
        .unwrap()
        .homes
        .as_ref()
        .unwrap()
        .lowered
        .get()
        .unwrap();
    let valid = |p: &MirProgram| preserves_bindings(before, p, &MirPhysicalMemory::default(), 0x3000, &trace);
    assert!(valid(before));
    for (byte, accepted) in [(0x68, true), (0xa0, false)] {
        let mut trial = before.clone();
        let check = trial
            .routines
            .iter_mut()
            .find(|r| r.name == "Check")
            .unwrap();
        let block = check
            .blocks
            .iter_mut()
            .find(|b| b.ops.iter().any(|op| matches!(op, MirOp::Store { .. })))
            .unwrap();
        block.ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        assert_eq!(valid(&trial), accepted);
    }
    assert!(valid(before));
}

#[atari_test::case]
fn standalone_callee_first_branch_conflicts() {
    for (body, call, writer) in [
        (
            "PROC Check(BYTE x) IF gate=0 THEN out=x ELSE out=2 FI RETURN",
            "Check(2)",
            "Check",
        ),
        (
            "PROC Child(BYTE x) WHILE x DO out=x x==-1 OD RETURN
          PROC Check() IF gate=0 THEN Child(2) ELSE out=2 FI RETURN",
            "Check()",
            "Child",
        ),
    ] {
        let (p, _) = run(&example(body, call), false);
        assert_eq!(slots(&p, writer), [0xa0]);
        assert_eq!(slots(&p, "Keep"), [0xa1]);
    }

    // Both calls write the tail at $A3. Direct loads leave the prefix
    // available except for bytes actually captured by the callee.
    for (other, expected) in [("2", 0xa0), ("b+c", 0xa2)] {
        let body = format!(
            "PROC Check(BYTE a,b,c,d) IF gate=0 THEN out=d ELSE out={other} FI RETURN"
        );
        let (p, _) = run(&example(&body, "Check(1,2,3,gate)"), false);
        assert_eq!(slots(&p, "Keep"), [expected]);
    }
}

#[atari_test::case]
fn standalone_callee_first_branch_recovery() {
    let input = control_input();
    let cfg = Mir6502Config::optimized();
    let session = Mir6502Trace::default();
    let trace = trace_for(false, session.context());
    let tx = trace.transaction.as_ref().unwrap();
    tx.fault.set(Some("late-conflict"));
    let recovered =
        mir::generate_request(&input, 0x3000, &cfg, Runtime::Standalone, &trace).unwrap();
    assert!(tx.fault.get().is_none());
    assert_eq!(session.manifest()["work"]["zp_fallbacks"], 1);
    let planned = tx.homes.as_ref().unwrap().lowered.get().unwrap();
    assert_eq!(slots(planned, "Keep"), [0xa0]);
    let mut clean = ordered(Trace::disabled(), None);
    clean.initial_zp = false;
    let expected = mir::run_request(&input, 0x3000, &cfg, Runtime::Standalone, &clean).unwrap();
    assert!(recovered == expected);
}
