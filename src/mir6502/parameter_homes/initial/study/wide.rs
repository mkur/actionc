//! Follow a capture from the typed request through helper resolution and late selection.
use super::*;

fn observe(
    nir: &crate::nir::NirProgram,
    cfg: &Mir6502Config,
    origin: u16,
    name: &str,
) -> (bool, Vec<u8>, Vec<u8>) {
    inspect(nir, cfg, origin, name, |_, _, _| {})
}

fn inspect(
    nir: &crate::nir::NirProgram,
    cfg: &Mir6502Config,
    origin: u16,
    name: &str,
    check: impl FnOnce(&MirRoutine, &Trace, &Mir6502Trace),
) -> (bool, Vec<u8>, Vec<u8>) {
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
    check(installed, &t, &session);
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
    let locals = frame
        .local_homes
        .iter()
        .flatten()
        .filter_map(|binding| match binding.home {
            MirLocalHome::ZeroPage(slot) => Some(slot.0),
            _ => None,
        })
        .collect();
    (rejection.is_null(), slots, locals)
}

fn check_run(slots: &[u8], width: usize) {
    assert_eq!(slots.len(), width);
    assert!(slots.iter().all(|slot| (0xe0..=0xef).contains(slot)));
    assert!(slots.windows(2).all(|pair| pair[0] + 1 == pair[1]));
}

#[atari_test::case]
fn standalone_callee_first_mixed_capture() {
    let input = mir::selection::transaction_tests::source(
        "BYTE POINTER destination=$680,source=$682
         PROC Transfer(BYTE POINTER dst,src BYTE n)
           WHILE n DO n==-1 dst(n)=src(n) OD RETURN
         PROC Main() Transfer(destination,source,3) RETURN",
    );
    let (admitted, slots, _) = observe(&input, &Mir6502Config::optimized(), 0x3000, "Transfer");
    assert!(admitted);
    check_run(&slots, 5);
}

#[test]
#[ignore = "uses TN and loads the original standalone game assets"]
fn standalone_callee_first_range_capture() {
    mir::selection::fixed::workload::applications(|name, input, cfg, origin| {
        if name == "tn-standalone" {
            let (admitted, slots, _) = inspect(input, cfg, origin, "Range", |r, trace, session| {
                assert!(matches!(
                    r.blocks[0].ops[0],
                    MirOp::SArgsCapture {
                        generated: None,
                        ..
                    }
                ));
                let event = session
                    .events()
                    .into_iter()
                    .find(|e| {
                        e.kind == "cross-call-planned-subtree" && e.data["routine_id"] == r.id.0
                    })
                    .unwrap();
                assert_eq!(event.data["provisional_spills"], 10);
                assert_eq!(event.data["frame_spills"], 5);
                assert_eq!(event.data["remaining_spills"], 4);
                assert!(
                    !event.data["resident_bytes"]
                        .as_array()
                        .unwrap()
                        .contains(&serde_json::json!(0xef))
                );
                super::branches::check_popup(input, origin, trace);
            });
            assert!(admitted);
            assert_eq!(slots, [0xea, 0xeb, 0xec, 0xed, 0xee]);
        }
    });
}

fn wide_source(bytes: usize, prefix: &str, body: &str) -> crate::nir::NirProgram {
    let names = (0..bytes)
        .map(|i| format!("p{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let args = (0..bytes)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    mir::selection::transaction_tests::source(&format!(
        "BYTE output=$680 {prefix} PROC Wide(BYTE {names}) {body} RETURN PROC Main() Wide({args}) RETURN"
    ))
}

fn frame(bytes: usize) -> MirProgram {
    mir::lower_program(&wide_source(bytes, "", "output=p0")).unwrap()
}

#[atari_test::case]
fn standalone_callee_first_wide_boundaries() {
    for (count, prefix, body, fits) in [
        (5, "", "output=p0", true),
        (16, "", "output=p0", true),
        (17, "", "output=p0", false),
        (5, "BYTE a=$E4,b=$E9,c=$EE", "output=p0", false),
        (5, "CARD address=$690", "address=@p4 output=p0", false),
    ] {
        let input = wide_source(count, prefix, body);
        let (admitted, slots, _) = observe(&input, &Mir6502Config::optimized(), 0x3000, "Wide");
        if fits {
            assert!(admitted);
            check_run(&slots, count);
        } else {
            assert!(slots.is_empty(), "{count}: {prefix} {body}");
        }
    }
}

#[atari_test::case]
fn standalone_callee_first_wide_conflicts() {
    let cfg = Mir6502Config::optimized();
    let input = wide_source(
        16,
        "PROC Clobber(BYTE a,b,c,d,e) output=a+b+c+d+e RETURN",
        "Clobber(1,2,3,4,5) output=p0",
    );
    let (_, writes, _) = observe(&input, &cfg, 0x3000, "Clobber");
    assert!(writes.contains(&0xe0));
    // p0 is live through the call and would have to occupy $E0 for an exact fit.
    let (admitted, slots, _) = observe(&input, &cfg, 0x3000, "Wide");
    assert!(admitted && slots.is_empty());

    // The oversized frame leaves space for a local. Keep it clear of the
    // pending copy's scratch and incoming bytes even after specialization.
    let input = wide_source(17, "", "BYTE tmp tmp=p0 WHILE tmp DO output=tmp tmp==-1 OD");
    let (admitted, slots, locals) = observe(&input, &cfg, 0x3000, "Wide");
    assert!(admitted && slots.is_empty());
    check_run(&locals, 1);
}

#[atari_test::case]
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

#[atari_test::case]
fn standalone_callee_first_published_capture() {
    let n = mir::selection::transaction_tests::source(
        "BYTE input=$712,out=$713,answer=$714
         PROC Wide(BYTE a,b,c,d,e) out=a+b+c+e RETURN
         BYTE FUNC Caller(BYTE keep) Wide(1,2,3,4,5) RETURN(keep+1)
         PROC Main() answer=Caller(input) RETURN",
    );
    let mut t = ordered(Trace::disabled(), Some(Capture::default()));
    t.callee_first = true;
    mir::run_request(&n, 0x3000, &Mir6502Config::optimized(), crate::runtime::Runtime::Standalone, &t).unwrap();
    let tx = t.transaction.as_ref().unwrap();
    let saved = tx.homes.as_ref().unwrap();
    let input = &saved.input.get().unwrap().0;
    let expected = mir::runtime_contracts::planned_sargs_capture(input, &input.routines[0]).unwrap();
    let image = saved.final_program.get().unwrap();
    let slots = image.routines[1].frame.resident_bytes().into_iter().map(|(_, s)| s.0).collect::<Vec<_>>();
    assert_eq!(slots.len(), 1);
    assert!(!(0xa0..=0xa4).contains(&slots[0]));
    assert!(image.routines[0].frame.resident_bytes().into_iter().all(|(_, s)| s.0 != slots[0]));
    let mut r = saved.lowered.get().unwrap().routines[0].clone();
    assert!(super::super::matches_pending(input, &r, &expected));
    let mut changed = expected.clone();
    changed.inputs.swap(0, 1);
    assert!(!super::super::matches_pending(input, &r, &changed));
    r.blocks[0].ops.remove(0);
    assert!(!super::super::matches_pending(input, &r, &expected));
}
