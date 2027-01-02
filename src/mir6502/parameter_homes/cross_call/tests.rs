use super::*;
use crate::mir6502::{
    self as mir,
    trace::{Mir6502Trace, Trace},
};

const SOURCE: &str = "BYTE FUNC First(BYTE x) RETURN(x+1)
    BYTE FUNC Second(BYTE x) RETURN(x+2)
    CARD FUNC Hold(CARD keep) BYTE n n=7 First(3) Second(5) RETURN(keep+n)";

fn nir(source: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model))
}

fn programs(source: &str) -> (MirProgram, MirProgram) {
    let input = mir::lower_program(&nir(source)).unwrap();
    let expanded = mir::materialize_program(input.clone(), &Default::default()).unwrap();
    (input, expanded)
}

#[atari_test::case]
fn standalone_program_pool_reserves_late_legacy_uses_before_sharing() {
    let source = "BYTE a0=$A0,a1=$A1,a2=$A2,a3=$A3
        CARD FUNC First(CARD x) x==+1 RETURN(x)
        CARD FUNC Second(CARD x) x==+2 RETURN(x)
        CARD FUNC Hold(CARD keep) First(1) Second(2) RETURN(keep+1)
        CARD FUNC Gone(CARD x) x==+1 Second(x) RETURN(7)
        PROC Legacy() CARD saved=$E3 [$A5 $E0 $85 $E2] RETURN
        PROC Main() Legacy() Hold(1) Gone(2) RETURN";
    let mut input = mir::lower_program(&nir(source)).unwrap();
    let config = mir::Mir6502Config::optimized();
    let selected = mir::materialize_program_with_origin_and_runtime(
        input.clone(), &Default::default(), 0x3000, crate::runtime::Runtime::Standalone,
    ).unwrap();
    for _ in 0..2 {
        let pool = Pool::shared(&input, &Trace::disabled());
        let propose = |shared| inventory::joint_candidate(
            &input, &selected, None, &config, &config, &Default::default(), 0x3000, &Trace::disabled(), shared,
        ).unwrap();
        let proposal = propose(Some(&pool));
        assert_eq!(proposal, propose(None));
        let bytes = |name| proposal.routines.iter().find(|r| r.name == name).unwrap()
            .frame.resident_bytes().into_iter().map(|(_, slot)| slot.0).collect::<Vec<_>>();
        // E1 is free, but cannot hold a word. Both siblings can use E5/E6.
        assert_eq!(bytes("First"), [0xe5, 0xe6]);
        assert_eq!(bytes("Second"), bytes("First"));
        assert_eq!(bytes("Hold"), [0xe7, 0xe8]);
        // The last use of x supplies the argument. Its lifetime ends at the call.
        assert_eq!(bytes("Gone"), bytes("Second"));
        input.routines.reverse();
    }
}

#[test]
fn live_caller_byte_avoids_the_outgoing_fourth_argument_lane() {
    let source = "BYTE a0=$A0,a1=$A1,a2=$A2
;@actionc reviewed-6502 1111111111111111
;@actionc abi-inputs-only
;@actionc writes-only none
PROC Four=*(CARD ptr BYTE c,d)
ASM
  lda $A3
  rts
ENDASM
BYTE FUNC Hold(BYTE keep) BYTE n n=keep+1 Four(0,0,7) RETURN(n)
PROC Main() Hold(1) RETURN";
    let mir = mir::lower_program(&nir(source)).unwrap();
    let hash = mir::analysis::known_callees::body_fingerprint(
        &mir, &mir.routines[0], crate::callee6502::CONTRACT_VERSION,
    ).unwrap();
    let n = nir(&source.replace("1111111111111111", &format!("{hash:016x}")));
    let session = Mir6502Trace::default();
    let (selected, resume) = mir::prepare_program_for_emission(&n, 0x3000,
        &mir::Mir6502Config::optimized(), crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap();
    let resume = resume.unwrap();
    let proposed = propose_with_scope(&resume.core.checkpoint.input.program, &selected, true, true, true, &session.context())
        .unwrap_or_else(|| panic!("{:?}", session.events()));
    let bytes = hold(&proposed).frame.resident_bytes();
    let live = bytes.iter().find(|(mem, _)| matches!(mem, MirMem::Local { .. })).unwrap();
    assert_ne!(live.1, MirFixedZpSlot(0xa3));
}

#[test]
fn certified_assembly_leaf_planning_and_expanded_conflict_keep_artifacts_paired() {
    let source = include_str!("../../../../fixtures/runtime/certified_assembly_leaf_homes.act")
        .replace("\r\n", "\n");
    let mut bindings = None;
    for text in [source.clone(), source.replace('\n', "\r\n")] {
        let (input, selected) = programs(&text);
        let proposed = propose_with_scope(&input, &selected, true, true, true, &Trace::disabled()).unwrap();
        assert!(!hold(&proposed).frame.resident_bytes().is_empty());
        let leaf = proposed.routines.iter().find(|r| r.name == "Touch").unwrap();
        assert!(leaf.frame.resident_bytes().is_empty());
        let MirStorageBase::Param(keep) = hold(&input).frame.params.iter()
            .find(|s| s.name.as_deref() == Some("keep")).unwrap().base else { panic!() };
        assert!(matches!(hold(&proposed).frame.parameter_home(keep), Some(MirParamHome::ZeroPage(_))));
        if let Some(off) = propose_with_scope(&input, &selected, true, true, false, &Trace::disabled()) {
            assert!(hold(&off).frame.parameter_home(keep).is_none_or(|h| *h == MirParamHome::Inline));
        }
        let homes = hold(&proposed).frame.resident_bytes();
        if let Some(expected) = &bindings { assert_eq!(&homes, expected); }
        bindings = Some(homes);
    }

    let n = nir(&source);
    let config = mir::Mir6502Config { enable_small_leaf_inlining: false,
        ..mir::Mir6502Config::optimized() };
    let runtime = crate::runtime::Runtime::ActionCart;
    let session = Mir6502Trace::default();
    let trace = session.context();
    let (_, resume) = mir::prepare_program_for_emission(&n, 0x3000, &config, runtime, &trace).unwrap();
    let resume = resume.unwrap();
    let initial = resume.core.checkpoint.input.program.clone();
    let executable = mir::preparation::resume_output(&n, &resume, initial.clone(), &config, 0x3000, runtime, &trace, None).unwrap();
    let selected = SelectedPlacement { input: Arc::new(initial), executable };
    let mut proposal = propose_with_scope(&selected.input, &selected.executable.program, true, true, true, &trace).unwrap();
    let byte = hold(&proposal).frame.resident_bytes()[0].1.0;
    // The selected payload was disjoint. A changed payload must be checked in
    // the expanded candidate, not against the previously certified leaf.
    proposal.machine_blocks[0].items.splice(0..0, [MirMachineItem::Byte(0x85), MirMachineItem::Byte(byte)]);
    let expected_input = Arc::clone(&selected.input);
    let expected = selected.executable.clone();
    let result = try_proposal(&n, selected, &resume, proposal, "cross-call-homes", &config, 0x3000, runtime, &trace);
    assert!(Arc::ptr_eq(&result.input, &expected_input));
    assert_eq!(result.executable.program, expected.program);
    assert_eq!(result.executable.output, expected.output);
    assert_eq!(result.executable.memory, expected.memory);
    assert_eq!(result.executable.costs, expected.costs);
    assert_eq!(result.executable.trace_snapshot, expected.trace_snapshot);
    assert_eq!(session.manifest()["work"]["cross_call_home_trials"], 1);
    assert!(session.events().iter().any(|e| e.kind == "cross-call-home-result"
        && e.data["reason"] == "invalid-trial"));
}

#[test]
fn acyclic_planning_coordinates_subtrees_independently_of_source_order() {
    let source = include_str!("../../../../fixtures/runtime/acyclic_call_homes.act").replace("\r\n", "\n");
    let (input, selected) = programs(&source);
    let proposed = propose_with_scope(&input, &selected, true, true, true, &Trace::disabled()).unwrap();
    let bytes = |name: &str| proposed.routines.iter().find(|r| r.name == name).unwrap()
        .frame.resident_bytes().iter().map(|(_, s)| s.0).collect::<BTreeSet<_>>();
    assert!(!bytes("Hold").is_empty());
    assert_eq!(bytes("Middle"), bytes("Sibling"));
    assert!(bytes("Hold").is_disjoint(&bytes("Middle")));
    let mut reordered = input.clone();
    reordered.routines.reverse();
    let again = propose_with_scope(&reordered, &selected, true, true, true, &Trace::disabled()).unwrap();
    for r in &proposed.routines {
        assert_eq!(r.frame.resident_bytes(), again.routines.iter().find(|a| a.id == r.id).unwrap().frame.resident_bytes());
    }
    let expanded = mir::materialize_program(proposed, &Default::default()).unwrap();
    mir::verify_program(&expanded, MirPhase::PostMaterialization).unwrap();

    // A source-address-exposed parameter stays inline; its independent local
    // and the outer caller still participate in the same chain proposal.
    let exposed = source.replace("BYTE c\n", "BYTE c CARD address=$684\n  address=@x\n");
    let (input, selected) = programs(&exposed);
    let proposed = propose_with_scope(&input, &selected, true, true, true, &Trace::disabled()).unwrap();
    let middle = proposed.routines.iter().find(|r| r.name == "Middle").unwrap();
    assert!(middle.frame.parameter_homes.as_ref().is_none_or(|h| h.iter().all(|b| b.home == MirParamHome::Inline)));
    assert!(middle.frame.resident_bytes().iter().any(|(m, _)| matches!(m, MirMem::Local { .. })));
    assert!(!hold(&proposed).frame.resident_bytes().is_empty());
}

#[test]
fn acyclic_planning_shares_dead_ancestor_bytes_and_keeps_per_site_lifetimes() {
    let (input, selected) = programs("BYTE reserved=$A1 BYTE FUNC Leaf(BYTE a,b,c) RETURN(a+b+c) CARD FUNC Middle(CARD x) Leaf(1,2,3) RETURN(x) CARD FUNC Gone(CARD x) Leaf(1,2,3) Middle(x) RETURN(7) CARD FUNC Hold(CARD x) CARD n Middle(1) n=x Middle(2) RETURN(n)");
    let session = Mir6502Trace::default();
    let proposed = propose_with_scope(&input, &selected, true, true, true, &session.context()).unwrap();
    let home = |name: &str| proposed.routines.iter().find(|r| r.name == name).unwrap().frame.resident_bytes();
    for name in ["Middle", "Gone"] {
        assert!(!home(name).is_empty(), "{name}: {:?}\n{}", session.events(), mir::format_program(&selected));
    }
    assert_eq!(home("Middle")[0].1, home("Gone")[0].1);
    assert!(home("Hold").iter().all(|(_, s)| *s != home("Middle")[0].1));
    let h = hold(&input);
    let n = h.frame.locals.iter().find(|s| s.name.as_deref() == Some("n")).unwrap();
    let MirStorageBase::Local(id) = n.base else { panic!() };
    let sites: Vec<_> = h.blocks.iter().flat_map(|b| b.ops.iter().enumerate().filter_map(|(op_index, op)|
        matches!(op, MirOp::Call { .. }).then_some(MirSite::Op { block: b.id, op_index }))).collect();
    let logical = logical::LogicalHomes::new(h).unwrap();
    assert_eq!(logical.live_after(&MirMem::Local { id, offset: 0 }, sites[0]), Some(false));
    assert_eq!(logical.live_after(&MirMem::Local { id, offset: 0 }, sites[1]), Some(true));
    mir::materialize_program(proposed, &Default::default()).unwrap();

    // A retained cycle cannot borrow the selected acyclic graph's certificate.
    let mut cyclic = input.clone();
    let middle = cyclic.routines.iter().find(|r| r.name == "Middle").unwrap().id;
    let mut op = cyclic.routines.iter().find(|r| r.name == "Gone").unwrap().blocks.iter()
        .flat_map(|b| &b.ops).find(|o| matches!(o, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == middle)).unwrap().clone();
    if let MirOp::Call { args, result, .. } = &mut op {
        for arg in args { arg.value = MirValue::ConstU8(1); }
        *result = None;
    }
    cyclic.routines[0].blocks[0].ops.push(op);
    let graph = chains::CallChains::new(&cyclic, &selected);
    assert!(!graph.supports(middle));
    let p = propose_with_scope(&cyclic, &selected, true, true, true, &Trace::disabled()).unwrap();
    assert!(hold(&p).frame.resident_bytes().is_empty());
    // Gone dies at Middle, but its earlier live call to Leaf now reaches the
    // cycle too. Dead at one site must not hide the other site's obligation.
    assert!(p.routines.iter().find(|r| r.name == "Gone").unwrap().frame.resident_bytes().is_empty());
}

#[test]
fn acyclic_expanded_capture_conflict_rechecks_unchanged_callers_and_rolls_back() {
    let source = include_str!("../../../../fixtures/runtime/acyclic_call_homes.act").replace("\r\n", "\n");
    let n = nir(&source);
    let config = mir::Mir6502Config { enable_small_leaf_inlining: false,
        enable_acyclic_call_homes: true, ..mir::Mir6502Config::optimized() };
    let runtime = crate::runtime::Runtime::ActionCart;
    let session = Mir6502Trace::default();
    let trace = session.context();
    let (_, resume) = mir::prepare_program_for_emission(&n, 0x3000, &config, runtime, &trace).unwrap();
    let resume = resume.unwrap();
    let mut initial = resume.core.checkpoint.input.program.clone();
    let h = initial.routines.iter_mut().find(|r| r.name == "Hold").unwrap();
    let bindings = h.frame.params.iter().enumerate().map(|(i, slot)| {
        let MirStorageBase::Param(param) = slot.base else { panic!() };
        MirParamBinding { param, home: if i == 0 { MirParamHome::ZeroPage(MirFixedZpSlot(0xe8)) } else { MirParamHome::Inline } }
    }).collect();
    install_bindings(h, bindings);
    let executable = mir::preparation::resume_output(&n, &resume, initial.clone(), &config, 0x3000, runtime, &trace, None).unwrap();
    let selected = SelectedPlacement { input: Arc::new(initial), executable };
    let mut proposal = propose_with_scope(&selected.input, &selected.executable.program, true, true, true, &trace).unwrap();
    // Exercise revalidation of a caller that keeps its previous bindings even
    // when the new policy also finds an eligible local in that caller.
    *proposal.routines.iter_mut().find(|r| r.name == "Hold").unwrap() = hold(&selected.input).clone();
    let middle = proposal.routines.iter_mut().find(|r| r.name == "Middle").unwrap();
    let MirStorageBase::Param(param) = middle.frame.params[0].base else { panic!() };
    // The conflicting store is introduced by capture expansion, not present as
    // a physical store in this retained input. Hold's own bindings never change.
    install_bindings(middle, vec![MirParamBinding { param, home: MirParamHome::ZeroPage(MirFixedZpSlot(0xe8)) }]);
    let expected_input = Arc::clone(&selected.input);
    let expected = selected.executable.clone();
    let result = try_proposal(&n, selected, &resume, proposal, "cross-call-homes", &config, 0x3000, runtime, &trace);
    assert!(Arc::ptr_eq(&result.input, &expected_input));
    assert_eq!(result.executable.program, expected.program);
    assert_eq!(result.executable.output, expected.output);
    assert_eq!(result.executable.memory, expected.memory);
    assert_eq!(result.executable.costs, expected.costs);
    assert_eq!(result.executable.trace_snapshot, expected.trace_snapshot);
    assert_eq!(session.manifest()["work"]["cross_call_home_trials"], 1);
    assert!(session.events().iter().any(|e| e.kind == "cross-call-home-result"
        && e.data["reason"] == "invalid-trial"));
}

#[test]
fn mixed_objects_keep_exposed_and_persistent_homes_inline() {
    let source = include_str!("../../../../fixtures/runtime/mixed_zp_homes.act").replace("\r\n", "\n");
    let (input, selected) = programs(&source);
    assert!(propose(&input, &selected, true, false, &Trace::disabled()).is_none());
    let proposed = propose(&input, &selected, true, true, &Trace::disabled()).unwrap();
    let r = proposed.routines.iter().find(|r| r.name == "Mixed").unwrap();
    let homes = r.frame.parameter_homes.as_ref().unwrap();
    assert_eq!(homes[0].home, MirParamHome::Inline);
    assert!(matches!(homes[1].home, MirParamHome::ZeroPage(_)));
    assert!(matches!(homes[2].home, MirParamHome::ZeroPage(_)));
    assert!(r.frame.local_homes.as_ref().is_none_or(|b| b.iter().all(|b| b.home == MirLocalHome::Inline)));
    let expanded = mir::materialize_program(proposed, &Default::default()).unwrap();
    let r = expanded.routines.iter().find(|r| r.name == "Mixed").unwrap();
    assert!(verify_storage(&expanded, r, MirCalleeEntryStage::ActualEntry).is_empty());
    assert!(verify_lifetimes(r, Some(&mut ResidenceCalls::new(&expanded, MirCalleeEntryStage::ActualEntry))).is_empty());

    // An address-only parameter cannot become Absent or enter register binding.
    let (input, selected) = programs("CARD exposed CARD FUNC Leaf(BYTE c CARD keep BYTE tail) exposed=@c keep==+1 keep==+2 RETURN(keep)");
    let proposed = super::super::propose(&input, &selected, true, 0x3000).unwrap();
    assert_eq!(proposed.routines[0].frame.parameter_homes.as_ref().unwrap()[0].home, MirParamHome::Inline);
}

#[test]
fn call_lifetime_proofs_recheck_lanes_sites_and_unknown_boundaries() {
    let source = include_str!("../../../../fixtures/runtime/live_call_homes.act").replace("\r\n", "\n");
    let (input, selected) = programs(&source);
    let proposed = propose(&input, &selected, true, true, &Trace::disabled()).unwrap();
    let expanded = mir::materialize_program(proposed, &Default::default()).unwrap();
    let short = expanded.routines.iter().find(|r| r.name == "Short").unwrap();
    assert!(verify_lifetimes(short, Some(&mut ResidenceCalls::new(&expanded, MirCalleeEntryStage::ActualEntry))).is_empty());
    let live: Vec<_> = short.frame.resident_bytes().into_iter()
        .filter_map(|(m, b)| matches!(m, MirMem::Local { .. }).then_some(b)).collect();
    assert_eq!(live.len(), 2);
    for byte in live {
        let mut damaged = expanded.clone();
        damaged.routines.iter_mut().find(|r| r.name == "First").unwrap().blocks[0].ops.insert(0,
            MirOp::Store { dst: MirAddr::Direct(MirMem::FixedZeroPage(byte)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte });
        let r = damaged.routines.iter().find(|r| r.name == "Short").unwrap();
        assert!(!verify_lifetimes(r, Some(&mut ResidenceCalls::new(&damaged, MirCalleeEntryStage::ActualEntry))).is_empty());
    }
    let gone = expanded.routines.iter().find(|r| r.name == "Gone").unwrap();
    assert!(!gone.frame.resident_bytes().is_empty());
    assert!(verify_lifetimes(gone, Some(&mut ResidenceCalls::new(&expanded, MirCalleeEntryStage::ActualEntry))).is_empty());
    let mut bad_args = expanded.clone();
    let gone = bad_args.routines.iter_mut().find(|r| r.name == "Gone").unwrap();
    let MirOp::Call { args, .. } = gone.blocks.iter_mut().flat_map(|b| &mut b.ops)
        .find(|op| matches!(op, MirOp::Call { .. })).unwrap() else { panic!() };
    args.clear();
    let gone = bad_args.routines.iter().find(|r| r.name == "Gone").unwrap();
    assert!(!verify_lifetimes(gone, Some(&mut ResidenceCalls::new(&bad_args, MirCalleeEntryStage::ActualEntry))).is_empty());

    // The same unknown target is harmless before n's definition, but the later
    // site cannot preserve n. Cached target facts cannot erase that distinction.
    let (input, selected) = programs("CARD FUNC First(CARD x) RETURN(x+1) CARD FUNC Nested(CARD x) RETURN(First(x)) CARD FUNC Hold(CARD keep) CARD n Nested(1) n=keep Nested(2) RETURN(n)");
    if let Some(proposed) = propose(&input, &selected, true, true, &Trace::disabled()) {
        assert!(hold(&proposed).frame.resident_bytes().is_empty());
    }
}

#[test]
fn call_lifetimes_exclude_known_numeric_observations_before_the_shared_trial() {
    let (input, selected) = programs("PROC Observer=*()\nASM\n lda ($A2),y\n rts\nENDASM\nCARD FUNC First(CARD x) RETURN(x+1) CARD FUNC Writer(CARD ARRAY a) CARD h First(1) h=a(0) a(0)=h h==+1 RETURN(h)");
    let proposed = propose(&input, &selected, true, true, &Trace::disabled()).unwrap();
    let writer = proposed.routines.iter().find(|r| r.name == "Writer").unwrap();
    assert!(!writer.frame.resident_bytes().is_empty());
    assert!(writer.frame.resident_bytes().iter().all(|(_, b)| ![0xa2, 0xa3].contains(&b.0)));
    let expanded = mir::materialize_program(proposed, &Default::default()).unwrap();
    let writer = expanded.routines.iter().find(|r| r.name == "Writer").unwrap();
    assert!(verify_residence(writer,
        Some(&mut ResidenceCalls::new(&expanded, MirCalleeEntryStage::ActualEntry)),
        Some(&ObjectAddressControl::new(&expanded))).is_empty());
}

fn hold(p: &MirProgram) -> &MirRoutine {
    p.routines.iter().find(|r| r.name == "Hold").unwrap()
}

fn second_call(p: &mut MirProgram) -> &mut MirOp {
    p.routines
        .iter_mut()
        .find(|r| r.name == "Hold")
        .unwrap()
        .blocks
        .iter_mut()
        .flat_map(|b| &mut b.ops)
        .filter(|op| matches!(op, MirOp::Call { .. }))
        .nth(1)
        .unwrap()
}

fn clobber_second(p: &mut MirProgram, byte: MirFixedZpSlot) {
    p.routines
        .iter_mut()
        .find(|r| r.name == "Second")
        .unwrap()
        .blocks[0]
        .ops
        .insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(byte)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        );
}

#[test]
fn multiple_leaf_calls_admit_distinct_and_repeated_targets_only_when_enabled() {
    for source in [SOURCE.to_string(), SOURCE.replace("Second(5)", "First(5)")] {
        let (input, selected) = programs(&source);
        assert!(propose(&input, &selected, false, false, &Trace::disabled()).is_none());
        let session = Mir6502Trace::default();
        let proposed = propose(&input, &selected, true, false, &session.context()).unwrap();
        assert!(hold(&proposed).frame.parameter_homes.is_some());
        assert!(hold(&proposed).frame.local_homes.is_some());
        let expanded = mir::materialize_program(proposed, &Default::default()).unwrap();
        assert!(
            verify_lifetimes(
                hold(&expanded),
                Some(&mut ResidenceCalls::new(
                    &expanded,
                    MirCalleeEntryStage::ActualEntry,
                ))
            )
            .is_empty()
        );
        assert!(
            session
                .events()
                .iter()
                .any(|e| e.kind == "cross-call-candidate"
                    && e.data["routine"] == "Hold"
                    && e.data["call_count"] == 2)
        );
    }
}

#[test]
fn multiple_leaf_calls_union_includes_second_callee_word_lane_and_local() {
    let (input, selected) = programs(SOURCE);
    let proposed = propose(&input, &selected, true, false, &Trace::disabled()).unwrap();
    let bytes = hold(&proposed).frame.resident_bytes();
    assert_eq!(
        bytes.len(),
        3,
        "a complete word parameter and initialized byte local"
    );
    for (_, byte) in bytes {
        let mut changed = selected.clone();
        clobber_second(&mut changed, byte);
        let safe = propose(&input, &changed, true, false, &Trace::disabled()).unwrap();
        assert!(
            hold(&safe)
                .frame
                .resident_bytes()
                .iter()
                .all(|(_, b)| *b != byte)
        );
        assert!(hold(&safe).frame.local_homes.is_some());

        // The old placement becomes unsafe only at the later call. Expanded
        // liveness must reject it even if discovery facts were stale.
        let mut unsafe_expanded =
            mir::materialize_program(proposed.clone(), &Default::default()).unwrap();
        clobber_second(&mut unsafe_expanded, byte);
        assert!(
            !verify_lifetimes(
                hold(&unsafe_expanded),
                Some(&mut ResidenceCalls::new(
                    &unsafe_expanded,
                    MirCalleeEntryStage::ActualEntry,
                ))
            )
            .is_empty()
        );
    }
}

#[test]
fn multiple_leaf_calls_validate_later_sites_even_with_cached_entry_facts() {
    for repeated in [false, true] {
        let source = if repeated {
            SOURCE.replace("Second(5)", "First(5)")
        } else {
            SOURCE.into()
        };
        let (mut input, mut selected) = programs(&source);
        if repeated {
            let MirOp::Call { args, .. } = second_call(&mut input) else {
                unreachable!()
            };
            args.clear();
        } else {
            selected
                .routines
                .iter_mut()
                .find(|r| r.name == "Second")
                .unwrap()
                .blocks[0]
                .ops
                .push(MirOp::Barrier {
                    effects: Default::default(),
                });
        }
        let session = Mir6502Trace::default();
        assert!(propose(&input, &selected, true, false, &session.context()).is_none());
        let events = session.events();
        let rejected = events
            .iter()
            .find(|e| e.kind == "cross-call-candidate")
            .unwrap();
        assert_eq!(rejected.data["call_index"], 1);
        assert_eq!(
            rejected.data["reason"],
            if repeated {
                "mismatched residence arguments"
            } else {
                "unsupported residence callee"
            }
        );
    }
}

#[test]
fn multiple_leaf_calls_invalid_second_site_restores_exact_selected_artifact() {
    let n = nir(SOURCE);
    let config = mir::Mir6502Config {
        enable_parameter_home_selection: true,
        enable_multiple_leaf_call_homes: true,
        ..Default::default()
    };
    let runtime = crate::runtime::Runtime::ActionCart;
    let session = Mir6502Trace::default();
    let trace = session.context();
    let (p, resume) =
        mir::prepare_program_for_emission(&n, 0x3000, &config, runtime, &trace).unwrap();
    let baseline = mir::finalize_output(&n, p, 0x3000, runtime, &trace).unwrap();
    let resume = resume.unwrap();
    let selected = SelectedPlacement {
        input: Arc::new(resume.core.checkpoint.input.program.clone()),
        executable: baseline,
    };
    let mut proposal =
        propose(&selected.input, &selected.executable.program, true, false, &trace).unwrap();
    let MirOp::Call { args, .. } = second_call(&mut proposal) else {
        unreachable!()
    };
    args.clear();
    let expected_input = Arc::clone(&selected.input);
    let expected = selected.executable.clone();
    let before = session.manifest()["work"]["materializations"]
        .as_u64()
        .unwrap();
    let result = try_proposal(
        &n,
        selected,
        &resume,
        proposal,
        "cross-call-homes",
        &config,
        0x3000,
        runtime,
        &trace,
    );
    assert!(Arc::ptr_eq(&result.input, &expected_input));
    assert_eq!(result.executable.program, expected.program);
    assert_eq!(result.executable.output, expected.output);
    assert_eq!(result.executable.costs, expected.costs);
    assert_eq!(result.executable.trace_snapshot, expected.trace_snapshot);
    assert_eq!(session.manifest()["work"]["cross_call_home_trials"], 1);
    assert!(
        session.manifest()["work"]["materializations"]
            .as_u64()
            .unwrap()
            <= before + 1
    );
    assert!(
        session
            .events()
            .iter()
            .any(|e| e.kind == "cross-call-home-result"
                && e.data["accepted"] == false
                && e.data["reason"] == "invalid-trial")
    );
}

#[test]
fn default_leaf_places_private_local_with_an_address_taken_sibling() {
    let (input, selected) = programs("BYTE input=$700,out=$701 CARD address=$704
        PROC Work() BYTE cold,hot address=@cold hot=input out=hot+hot RETURN
        PROC Main() Work() RETURN");
    let proposed = propose_with_scope(&input, &selected, true, true, true, &Trace::disabled()).unwrap();
    let routine = proposed.routines.iter().find(|r| r.name == "Work").unwrap();
    for (name, placed) in [("cold", false), ("hot", true)] {
        let slot = routine.frame.locals.iter().find(|s| s.name.as_deref() == Some(name)).unwrap();
        let MirStorageBase::Local(id) = slot.base else { panic!() };
        assert_eq!(matches!(routine.frame.local_home(id), Some(MirLocalHome::ZeroPage(_))), placed);
    }
}

#[test]
fn expanded_write_through_call_checks_each_live_word_lane() {
    let source = "PROC Paint(BYTE a,b,count BYTE POINTER dst)
          WHILE count DO dst^==+1 count==-1 OD RETURN
        CARD FUNC Hold(CARD keep) Paint(1,2,2,$E4) RETURN(keep)
        PROC Main() Hold(5) RETURN";
    let (mut input, _) = programs(source);
    let paint = &mut input.routines[0];
    let mut slot = 0xea;
    let bindings = paint.frame.params.iter().map(|p| {
        let MirStorageBase::Param(param) = p.base else { unreachable!() };
        let home = MirParamHome::ZeroPage(MirFixedZpSlot(slot));
        slot += p.storage_size as u8;
        MirParamBinding { param, home }
    }).collect();
    install_bindings(paint, bindings);
    for (slot, allowed) in [(0xe2, true), (0xe3, false), (0xe4, false)] {
        let mut candidate = input.clone();
        let holder = &mut candidate.routines[1];
        let MirStorageBase::Param(param) = holder.frame.params[0].base else { unreachable!() };
        install_bindings(holder, vec![MirParamBinding {
            param, home: MirParamHome::ZeroPage(MirFixedZpSlot(slot)),
        }]);
        let result = mir::materialize_program(candidate, &Default::default());
        if allowed {
            result.unwrap();
        } else {
            let errors = result.unwrap_err();
            assert!(errors.iter().any(|e| e.routine.as_deref() == Some("Hold")
                && e.message.contains("physical write clobbers live source-object home FixedZeroPage(MirFixedZpSlot(228))")),
                "home at ${slot:02x}: {errors:?}");
        }
    }
}

#[test]
fn trace_links_the_live_home_to_the_call_and_nested_write_in_each_view() {
    let source = "BYTE ARRAY data
        PROC WriteAt(CARD i) data(i)=7 RETURN
        PROC Forward(CARD i) WriteAt(i) RETURN
        PROC Clobber() BYTE cell=$EC cell=1 RETURN
        CARD FUNC Hold(CARD keep) Forward(5) Forward(6) Clobber() RETURN(keep)
        PROC Main() Hold(1) RETURN";
    let (mut input, selected) = programs(source);
    for expanded_only in [false, true] {
        if expanded_only {
            // Isolate the independently checked expanded call. Its operation
            // index has no meaning in the retained body.
            let caller = input.routines.iter_mut().find(|r| r.name == "Hold").unwrap();
            for block in &mut caller.blocks {
                block.ops.retain(|op| !matches!(op, MirOp::Call { .. }));
            }
        }
        let session = Mir6502Trace::default();
        let traced = propose_with_scope(&input, &selected, true, true, true, &session.context());
        assert_eq!(traced, propose_with_scope(&input, &selected, true, true, true, &Trace::disabled()));
        let events = session.events();
        let event = events.iter().find(|e| e.kind == "cross-call-home-ineligible"
            && e.data["routine"] == "Hold").unwrap_or_else(|| panic!("{events:?}"));
        let data = &event.data;
        assert_eq!(data["object"], "keep");
        assert_eq!(data["bytes"], 2);
        assert_eq!(data["callee"], "Forward");
        assert_eq!(data["expanded_site"].is_string(), expanded_only);
        assert_eq!(data["site"].is_string(), !expanded_only);
        assert_eq!(data["summary_blocker"]["routine"], "WriteAt", "{data}");
        assert_eq!(data["summary_blocker"]["reason"], "unbounded indirect write");
        assert!(data["summary_blocker"]["site"].is_string());
        if expanded_only {
            assert!(data.get("excluded_pool_bytes").is_none());
            assert!(data.get("other_blockers").is_none());
        } else {
            // A known clobber after both failed projections still rules out $EC.
            let excluded = data["excluded_pool_bytes"].as_array().unwrap();
            assert!(excluded.contains(&serde_json::json!(0xec)), "{data}");
            assert!(!excluded.contains(&serde_json::json!(0xed)), "{data}");
            let others = data["other_blockers"].as_array().unwrap();
            assert_eq!(others.len(), 1);
            assert_eq!(others[0]["callee"], "Forward");
            assert_ne!(others[0]["site"], data["site"]);
            assert_eq!(others[0]["summary_blocker"], data["summary_blocker"]);
        }
    }
}

#[test]
fn repeated_indexed_store_checks_the_same_reload_in_planning_and_verification() {
    for (base, args, blocker) in [
        ("table", "1,idx", None),
        ("table", "idx,1", Some("unresolved indexed pointer base")),
        ("$7000", "idx,1", Some("unproven indexed write range")),
    ] {
        let source = format!("BYTE ARRAY table(512), ptr
            CARD idx=$0904
            PROC Write(CARD i,j) ptr(i)=21 ptr(j)=42 RETURN
            CARD FUNC Hold(CARD keep) ptr={base} Write({args}) RETURN(keep)
            PROC Main() Hold(1) RETURN");
        let (mut input, selected) = programs(&source);
        let session = Mir6502Trace::default();
        let traced = propose_with_scope(&input, &selected, true, true, true, &session.context());
        assert_eq!(traced, propose_with_scope(&input, &selected, true, true, true, &Trace::disabled()));
        let events = session.events();
        let refused = events.iter().find(|e| e.kind == "cross-call-home-ineligible"
            && e.data["routine"] == "Hold" && e.data["object"] == "keep");
        assert_eq!(refused.and_then(|e| e.data["reason"].as_str()), blocker, "{base} {args} {events:?}");

        let holder = input.routines.iter_mut().find(|r| r.name == "Hold").unwrap();
        let MirStorageBase::Param(param) = holder.frame.params[0].base else { unreachable!() };
        install_bindings(holder, vec![MirParamBinding {
            param, home: MirParamHome::ZeroPage(MirFixedZpSlot(0xe4)),
        }]);
        let result = mir::materialize_program(input, &Default::default());
        assert_eq!(result.is_ok(), blocker.is_none(), "{base} {args} {:?}", result.err());
    }
}

#[atari_test::case]
fn standalone_program_pool_diamond_protects_the_second_lane_across_a_second_call() {
    let source = "BYTE a0=$A0,a1=$A1,a2=$A2,a3=$A3
        PROC Bottom() RETURN
        PROC Left() Bottom() RETURN
        PROC Right() Bottom() RETURN
        CARD FUNC Hold(CARD keep) Left() Right() RETURN(keep+1)
        PROC Legacy() BYTE ARRAY pinned(5)=$E0 RETURN
        PROC Main() Legacy() Hold(1) RETURN";
    let input = mir::lower_program(&nir(source)).unwrap();
    let mut selected = mir::materialize_program_with_origin_and_runtime(
        input.clone(), &Default::default(), 0x3000, crate::runtime::Runtime::Standalone,
    ).unwrap();
    let trace = Trace::disabled();
    let pool = Pool::shared(&input, &trace);
    let config = mir::Mir6502Config::optimized();
    for (name, byte, expected) in [("Bottom", 0xe6, 0xe7), ("Right", 0xe8, 0xe9), ("Hold", 0xea, 0xeb)] {
        let frame = &mut selected.routines.iter_mut().find(|r| r.name == name).unwrap().frame;
        let slot = MirZpSlot(0);
        frame.virtual_zero_page.push(slot);
        frame.zero_page_allocations.push(MirZpAllocation { slot, start: MirFixedZpSlot(byte), size: 1 });
        let chosen = inventory::joint_candidate(
            &input, &selected, None, &config, &config, &Default::default(), 0x3000, &trace, Some(&pool),
        ).unwrap();
        let hold = chosen.routines.iter().find(|r| r.name == "Hold").unwrap();
        let slots: Vec<_> = hold.frame.resident_bytes().iter().map(|(_, s)| s.0).collect();
        assert_eq!(slots, [expected, expected + 1]);
    }
}
