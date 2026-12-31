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

#[test]
fn one_measured_proposal_replays_silently_and_rollback_keeps_the_input() {
    use crate::mir6502::{
        late_cleanup::preservation::{Family, Preservation},
        trace::Mir6502Trace,
    };
    let mut config = Mir6502Config::optimized();
    config.enable_branchless_constant_selection = true;
    let input = LateProgram::new(baseline(), 0x3000);
    let unchanged = input.proposal(input.program().clone());
    let saved = input.program().clone();
    let session = Mir6502Trace::new(Default::default());
    let trace = session.context();
    input.view().measure(&trace).unwrap();
    let emissions = || {
        session.manifest()["work"]["emission_invocations"]
            .as_u64()
            .unwrap()
    };
    let count = emissions();
    let mut history = Preservation::new(true);
    let out = history
        .select(Family::ConstantSelection, input, |input| {
            select(input, &config, &trace)
        })
        .unwrap();
    let events = session
        .events()
        .into_iter()
        .filter(|e| e.kind == "constant-selection-site")
        .collect::<Vec<_>>();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.data["rule"] == "constant-selection-applied")
            .count(),
        5,
        "{events:?}"
    );
    assert!(out.view().measured() && out.verified());
    assert_eq!(emissions(), count + 1);
    let m = memory(out.program());
    history.validate(&m, None, &config, 0x3000, &trace).unwrap();
    assert_eq!(
        history.validate(&MirPhysicalMemory::default(), None, &config, 0x3000, &trace),
        Err(Family::ConstantSelection)
    );
    assert!(!replay(&saved, &saved, &m));
    assert_eq!(emissions(), count + 1);
    assert_eq!(
        check(
            &out,
            &unchanged,
            &BTreeSet::from([saved.routines[0].id]),
            &trace
        ),
        Err("linked-cost")
    );
    assert_eq!(unchanged.program(), &saved);
}

#[test]
fn feature_gate_and_resumed_placement_are_independent_of_pointer_controls() {
    use crate::mir6502::{
        analysis::constant_selection::tests::input, generate_request, trace::Mir6502Trace,
    };
    use crate::runtime::Runtime;
    let nir = input();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for (loops, calls) in [(true, true), (false, true), (false, false)] {
            let compile = |enable| {
                let session = Mir6502Trace::new(Default::default());
                let config = Mir6502Config {
                    enable_branchless_constant_selection: enable,
                    enable_pointer_loop_retention: loops,
                    enable_pointer_call_retention: calls,
                    ..Mir6502Config::optimized()
                };
                // Hold resumed placement fixed. Enabling the last switch
                // otherwise selects initial ZP placement on standalone O2.
                let trace = session.context().output_request(runtime, false);
                let out = generate_request(&nir, 0x3000, &config, runtime, &trace).unwrap();
                (
                    crate::codegen::format_load_file(&out),
                    session.manifest()["work"].clone(),
                )
            };
            let (before, old) = compile(false);
            let (after, new) = compile(true);
            for name in [
                "parameter_home_trials",
                "materializations",
                "cross_call_home_trials",
            ] {
                assert_eq!(old[name], new[name], "{old} {new}");
            }

            assert!(
                after.len() < before.len(),
                "{runtime:?} loops {loops} calls {calls} {old} {new}"
            );
            assert!(after.windows(5).any(|s| s == [0x29, 4, 0x49, 20, 0x8d]));
            assert_eq!(
                after
                    .windows(7)
                    .any(|s| s == [0x29, 1, 0x09, 96, 0xa0, 2, 0x91]),
                loops
            );
        }
    }
}

#[test]
fn master_gate_skips_a_ready_diamond_without_measuring() {
    use crate::mir6502::{
        finish_materialization, late_cleanup::preservation::Preservation, trace::Mir6502Trace,
    };
    // Start at the boundary under test. Disabling all earlier peepholes
    // also disables formation of fused compare branches.
    let p = baseline();
    let config = Mir6502Config {
        enable_peepholes: false,
        enable_branchless_constant_selection: true,
        ..Mir6502Config::optimized()
    };
    let session = Mir6502Trace::new(Default::default());
    let out = finish_materialization(
        p.clone(),
        &config,
        0x3000,
        crate::runtime::Runtime::ActionCart,
        &session.context(),
        &mut Preservation::new(true),
        &BTreeSet::new(),
    )
    .unwrap();
    assert_eq!(out.program(), &p);
    assert!(!out.view().measured());
    assert!(session.manifest()["work"]["emission_invocations"].is_null());
}
