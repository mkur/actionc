//! Follow a capture from the typed request through helper resolution and late selection.
use super::*;

fn observe(
    nir: &crate::nir::NirProgram,
    cfg: &Mir6502Config,
    origin: u16,
    name: &str,
) -> (bool, Vec<u8>) {
    let run = |trace, capture| {
        let mut t = ordered(trace, capture);
        t.callee_first = true;
        let output =
            mir::run_request(nir, origin, cfg, crate::runtime::Runtime::Standalone, &t).unwrap();
        (output, t)
    };
    let (control, _) = run(Trace::disabled(), None);
    let session = Mir6502Trace::new(mir::trace::TraceOptions {
        routines: vec!["r0".into()],
        max_bytes: 512 << 20,
        ..Default::default()
    });
    let (out, t) = run(session.context(), Some(Capture::default()));
    assert!(control == out, "observation changed output");
    let tx = t.transaction.as_ref().unwrap();
    let saved = tx.homes.as_ref().unwrap();
    let input = &saved.input.get().unwrap().0;
    let r = input.routines.iter().find(|r| r.name == name).unwrap();
    let id = r.id;
    let request = session
        .events()
        .into_iter()
        .find(|e| e.kind == "home-request" && e.data["routine"] == id.0)
        .unwrap();
    let assigned = tx
        .assignment
        .get()
        .unwrap()
        .input
        .as_deref()
        .unwrap_or(input);
    let frame = &assigned.routines.iter().find(|r| r.id == id).unwrap().frame;
    let resolved = saved.lowered.get().unwrap();
    let entry = resolved.routines.iter().find(|r| r.id == id).unwrap();
    let op = &entry.blocks[0].ops[0];
    assert!(matches!(
        op,
        MirOp::SArgsCapture {
            generated: None,
            ..
        }
    ));
    let summary = mir::runtime_contracts::sargs_capture(resolved, entry, op).unwrap();
    let image = saved.final_program.get().unwrap();
    let installed = image.routines.iter().find(|r| r.id == id).unwrap();
    assert_eq!(frame.parameter_homes, installed.frame.parameter_homes);
    let final_op = &installed.blocks[0].ops[0];
    let actual = mir::runtime_contracts::sargs_capture(image, installed, final_op).unwrap();
    assert_eq!(summary.inputs, actual.inputs);
    assert_eq!(summary.definitions, actual.definitions);
    let offsets: Vec<_> = r
        .frame
        .params
        .iter()
        .flat_map(|slot| (0..slot.storage_size).map(|offset| (&slot.base, offset)))
        .collect();
    let MirOp::SArgsCapture { generated, .. } = final_op else {
        unreachable!()
    };
    let form = generated.as_ref().map_or("generic", |g| g.form.name());
    eprintln!(
        "{name} {:?} inputs={:?} offsets={offsets:?} destination={:?} final={form}",
        request.data["cross"], summary.inputs, summary.definitions
    );
    let slots = actual
        .definitions
        .iter()
        .filter_map(|m| match m {
            MirMem::FixedZeroPage(slot) => Some(slot.0),
            _ => None,
        })
        .collect();
    let rejection = &request.data["cross"];
    assert!(rejection.is_null() || rejection == "unsupported incoming capture extent");
    (rejection.is_null(), slots)
}

#[test]
fn standalone_callee_first_mixed_capture() {
    let input = mir::selection::transaction_tests::source(
        "BYTE POINTER destination=$680,source=$682
         PROC Transfer(BYTE POINTER dst,src BYTE n)
           WHILE n DO n==-1 dst(n)=src(n) OD RETURN
         PROC Main() Transfer(destination,source,3) RETURN",
    );
    let (admitted, slots) = observe(&input, &Mir6502Config::optimized(), 0x3000, "Transfer");
    assert!(!admitted && slots.is_empty());
}

#[test]
#[ignore = "uses TN and loads the original standalone game assets"]
fn standalone_callee_first_range_capture() {
    mir::selection::fixed::workload::applications(|name, input, cfg, origin| {
        if name == "tn-standalone" {
            let (admitted, slots) = observe(input, cfg, origin, "Range");
            assert!(!admitted && slots.is_empty());
        }
    });
}
