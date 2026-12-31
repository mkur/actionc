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

fn frame(bytes: usize) -> MirProgram {
    let names = (0..bytes)
        .map(|i| format!("p{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let args = (0..bytes)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let input = mir::selection::transaction_tests::source(&format!(
        "BYTE output=$680 PROC Wide(BYTE {names}) output=p0 RETURN PROC Main() Wide({args}) RETURN"
    ));
    mir::lower_program(&input).unwrap()
}

#[test]
fn standalone_callee_first_capture_plan() {
    use mir::materialize::{EntryCapture, entry_capture};
    use mir::runtime_contracts::planned_sargs_capture as plan;

    let direct = frame(4);
    assert!(matches!(
        entry_capture(&direct.routines[0]),
        EntryCapture::Direct
    ));
    assert!(plan(&direct, &direct.routines[0]).is_none());
    for bytes in [5, 16, 17] {
        let p = frame(bytes);
        let r = &p.routines[0];
        let capture = plan(&p, r).unwrap();
        assert_eq!(capture.inputs.len(), bytes);
        assert_eq!(capture.definitions.len(), bytes);
        assert_eq!(
            capture.inputs[..5],
            [
                MirArgHome::Reg(MirReg::A),
                MirArgHome::Reg(MirReg::X),
                MirArgHome::Reg(MirReg::Y),
                MirArgHome::FixedZeroPage(MirFixedZpSlot(0xa3)),
                MirArgHome::FixedZeroPage(MirFixedZpSlot(0xa4))
            ]
        );
        assert_eq!(
            capture.scratch,
            [0x82, 0x83, 0x84, 0x85, 0xa0, 0xa1, 0xa2]
                .map(|b| MirMem::FixedZeroPage(MirFixedZpSlot(b)))
        );
        for (i, slot) in r.frame.params.iter().enumerate() {
            let MirStorageBase::Param(id) = slot.base else {
                panic!()
            };
            assert_eq!(capture.definitions[i], MirMem::Param { id, offset: 0 });
        }
    }

    let mut p = frame(5);
    let r = p.routines[0].clone();
    let expected = plan(&p, &r).unwrap();
    let decl = mir::materialize::deferred_helper_decl(MirRuntimeHelper::SArgs);
    p.runtime_helpers.push(decl.clone());
    assert_eq!(plan(&p, &r), Some(expected));
    for target in [
        MirRuntimeHelperTarget::Routine(r.id),
        MirRuntimeHelperTarget::KnownAbsolute(0x8000),
    ] {
        p.runtime_helpers[0].target = target;
        assert!(plan(&p, &r).is_none());
    }
    p.runtime_helpers[0] = decl;
    p.runtime_helpers[0].effects.opaque = true;
    assert!(plan(&p, &r).is_none());
    p.runtime_helpers.clear();
    p.routines[0].frame.params[1].storage_size = 2;
    assert!(plan(&p, &p.routines[0]).is_none());
    p.routines[0].frame = r.frame;
    p.routines[0].frame.direct_parameter_abi = None;
    assert!(plan(&p, &p.routines[0]).is_none());
}
