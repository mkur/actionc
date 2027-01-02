use super::*;

fn load(reg: MirReg, value: u16) -> MirOp {
    MirOp::LoadImm { dst: MirDef::Reg(reg), value, width: MirWidth::Byte }
}
fn read(address: u16) -> MirOp {
    MirOp::Load { dst: MirDef::Reg(MirReg::A), src: MirAddr::Direct(MirMem::Absolute(address)), width: MirWidth::Byte }
}
fn store(address: u16) -> MirOp {
    MirOp::Store { dst: MirAddr::Direct(MirMem::Absolute(address)), src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte }
}
fn call(target: u32) -> MirOp {
    MirOp::Call { target: MirCallTarget::Routine(RoutineId(target)), args: vec![], result: None, additional_results: vec![],
        abi: MirCallAbi { library: None, params: vec![], result: None, additional_results: vec![], clobbers: Default::default(), preserves: Default::default() }, effects: Default::default() }
}
fn compatibility(before: &MirProgram, after: &MirProgram) -> Result<(), MirCalleeContractChange> {
    MirKnownCalleeSummaries::analyze_for_rewriting(before)
        .contracts_preserved_by(after, &MirKnownCalleeSummaries::analyze_for_rewriting(after))
}

#[test]
fn callee_contract_compatibility_accepts_narrower_effects_and_rejects_unknown_or_added_effects() {
    let before = program(vec![routine(0, vec![read(0x600), store(0x700)], MirTerminator::Return)], vec![]);
    let mut after = before.clone();
    after.routines[0].blocks[0].ops.clear();
    assert!(compatibility(&before, &after).is_ok());
    assert_eq!(compatibility(&after, &before).unwrap_err().fact, "expanded-reads");
    after.routines[0].blocks[0].ops = vec![read(0x600), store(0x701)];
    assert_eq!(compatibility(&before, &after).unwrap_err().fact, "expanded-writes");
    after.routines[0].blocks[0].ops = vec![MirOp::Barrier { effects: Default::default() }];
    assert_eq!(compatibility(&before, &after).unwrap_err().fact, "unknown-reads");
    assert!(compatibility(&after, &before).is_ok());
}

#[test]
fn callee_contract_compatibility_checks_descendant_exit_and_register_guarantees() {
    let before = program(vec![routine(0, vec![load(MirReg::A, 7)], MirTerminator::Return),
        routine(1, vec![call(0)], MirTerminator::Return), routine(2, vec![call(1)], MirTerminator::Return)], vec![]);
    let mut after = before.clone();
    after.routines[0].blocks[0].ops[0] = load(MirReg::A, 8);
    assert_eq!(compatibility(&before, &after).unwrap_err().fact, "accumulator");
    let old = MirKnownCalleeSummaries::analyze_for_rewriting(&before);
    let new = MirKnownCalleeSummaries::analyze_for_rewriting(&after);
    assert_ne!(old.get(RoutineId(2)).unwrap().accumulator(), new.get(RoutineId(2)).unwrap().accumulator());
    after = before.clone();
    after.routines[0].blocks[0].ops.push(load(MirReg::X, 1));
    assert_eq!(compatibility(&before, &after).unwrap_err().fact, "register-preservation");
}

#[test]
fn callee_contract_compatibility_keeps_publication_policy_and_machine_flag_provenance() {
    let before = program(vec![routine(0, vec![load(MirReg::A, 7)], MirTerminator::Return)], vec![]);
    let mutable = MirKnownCalleeSummaries::analyze(&before);
    let rewriting = MirKnownCalleeSummaries::analyze_for_rewriting(&before);
    assert_eq!(mutable.contracts_preserved_by(&before, &rewriting).unwrap_err().fact, "publication-policy");
    let mut after = before.clone();
    after.routines[0].blocks[0].ops[0] = load(MirReg::A, 8);
    assert_eq!(mutable.contracts_preserved_by(&after, &MirKnownCalleeSummaries::analyze(&after)).unwrap_err().fact, "exit-flags");
    // No caller observes incidental A here, and rewrite mode publishes no native Z/N.
    assert!(compatibility(&before, &after).is_ok());
}

#[test]
fn callee_contract_compatibility_rejects_backing_change_with_identical_instructions() {
    use crate::nir::SymbolId;
    let mut before = program(vec![routine(0, vec![MirOp::Store {
        dst: MirAddr::Direct(MirMem::Global { id: SymbolId(0), offset: 0 }),
        src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte }], MirTerminator::Return)], vec![]);
    before.globals.push(MirGlobal { id: SymbolId(0), name: "state".into(), kind: "byte".into(),
        width: Some(MirWidth::Byte), storage_size: 1, backing: MirGlobalBacking::Absolute(0x600), init: None });
    let mut after = before.clone();
    after.globals[0].backing = MirGlobalBacking::Absolute(0xe4);
    assert_eq!(before.routines, after.routines);
    assert_eq!(compatibility(&before, &after).unwrap_err().fact, "fixed-backing");
}

#[test]
fn callee_contract_compatibility_retains_published_entry_flags() {
    let mut before = program(vec![routine(0, vec![load(MirReg::A, 7)], MirTerminator::Return)], vec![]);
    before.routines[0].scalar_signature = Some(crate::mir6502::ir::MirScalarSignature { params: vec![], result: vec![] });
    let mut after = before.clone();
    after.routines[0].effects.reads.flags = true;
    assert_eq!(compatibility(&before, &after).unwrap_err().fact, "entry-flags");
    let old = MirKnownCalleeSummaries::analyze_for_rewriting(&before)
        .with_precise_entry_flags(&before, &BTreeSet::from([RoutineId(0)]));
    let new = MirKnownCalleeSummaries::analyze_for_rewriting(&after);
    assert!(old.contracts_preserved_by(&after, &new).is_err());
}

#[test]
fn terminal_native_writes_remain_visible_to_rewrites_and_returning_paths() {
    let source = "BYTE fault=[0] PROC Stop(BYTE code) fault=code DO OD RETURN PROC Main() Stop(1) RETURN";
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model = crate::semantic::analyze(&ast).unwrap();
    let sem = crate::semantic::ir::lower_program(&ast, &model);
    let mir = crate::mir6502::lower_program(&crate::nir::lower_program(&sem)).unwrap();
    let mut mir = crate::mir6502::materialize_program(mir, &Default::default()).unwrap();
    let id = mir.routines[0].id;
    let empty = |summaries: MirKnownCalleeSummaries| matches!(summaries.get(id).unwrap().writes(), MirKnownMemoryWrites::Exact(bytes) if bytes.is_empty());
    assert!(empty(MirKnownCalleeSummaries::analyze_for_residence(&mir)));
    assert!(!empty(MirKnownCalleeSummaries::analyze_for_rewriting(&mir)));
    // End the reachable entry block; source RETURN after DO OD is unreachable.
    mir.routines[0].blocks[0].terminator = MirTerminator::Return;
    assert!(!empty(MirKnownCalleeSummaries::analyze_for_residence(&mir)));
}

/// Synchronous reference for ordinary MIR bodies without native summaries
/// or capture substitutions. Use identical fixed storage and policy inputs.
fn assert_full_solve(p: &MirProgram, scheduled: &MirKnownCalleeSummaries, normal: bool) {
    let mut reference = scheduled.clone();
    for summary in reference.routines.values_mut() {
        *summary = MirKnownCalleeExitSummary::default();
    }
    for _ in 0..=p.routines.len() {
        let previous = reference.clone();
        for r in &p.routines {
            let mut value = summarize_mir_routine(r, &previous, normal.then_some(p), p);
            if !previous.mutable_return_flags {
                value.zn = None;
            }
            reference.routines.insert(r.id, value);
        }
        if previous == reference {
            break;
        }
    }
    assert_eq!(scheduled, &reference);
}

#[test]
fn scheduled_callee_facts_match_full_rounds_across_chains_cycles_and_edits() {
    // IDs deliberately differ from body positions. Interleave a diamond,
    // a disconnected leaf, recursion and a call without a known target.
    let mut indirect = call(0);
    if let MirOp::Call { target, .. } = &mut indirect {
        *target = MirCallTarget::Indirect {
            target: MirValue::ConstU16(0x7000),
            width: MirWidth::Word,
        };
    }
    let body = |id, ops| routine(id, ops, MirTerminator::Return);
    let mut bodies = vec![
        body(40, vec![call(21), call(22), call(21)]),
        body(30, vec![call(31)]),
        body(32, vec![call(32)]),
        body(22, vec![call(11)]),
        body(31, vec![call(30), read(0x680)]),
        body(21, vec![call(11)]),
        body(42, vec![indirect]),
        body(43, vec![store(0x610)]),
    ];
    bodies.extend((1..=11).rev().map(|id| body(id, vec![call(id - 1)])));
    bodies.push(body(0, vec![store(0x612), load(MirReg::A, 7)]));
    let mut p = program(bodies, vec![]);
    let check = |p: &MirProgram| {
        let facts = MirKnownCalleeSummaries::analyze_for_rewriting(p);
        assert_full_solve(p, &facts, false);
        assert_full_solve(p, &MirKnownCalleeSummaries::analyze(p), false);
        assert_full_solve(p, &MirKnownCalleeSummaries::analyze_for_residence(p), true);
        assert_full_solve(p, &MirKnownCalleeSummaries::analyze_for_source_homes(p, 0x3000), true);
        facts
    };
    let before = check(&p);
    p.routines.last_mut().unwrap().blocks[0].ops = vec![store(0x613), load(MirReg::A, 9)];
    p.routines.reverse();
    let after = check(&p);
    assert_ne!(before.get(RoutineId(40)), after.get(RoutineId(40)));
    assert_eq!(before.get(RoutineId(43)), after.get(RoutineId(43)));
}

#[test]
fn indexed_writer_resolves_each_base_in_its_own_caller() {
    let source = "BYTE ARRAY data(512), ptr
        CARD idx=$0904
        PROC Write(CARD i) ptr(i)=22 RETURN
        PROC Relay(CARD i) Write(i) RETURN
        PROC Direct() ptr=data ptr(idx)=22 RETURN
        PROC Ordinary() ptr=data Relay(idx) RETURN
        PROC Numeric() ptr=$E0 Relay(idx) RETURN
        PROC Mixed(BYTE flag)
          IF flag THEN ptr=data ELSE ptr=$E0 FI
          Relay(idx)
        RETURN
        PROC Main() Ordinary() Numeric() Mixed(1) Direct() RETURN";
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model = crate::semantic::analyze(&ast).unwrap();
    let sem = crate::semantic::ir::lower_program(&ast, &model);
    let mir = crate::mir6502::lower_program(&crate::nir::lower_program(&sem)).unwrap();
    let mut p = crate::mir6502::materialize_program(mir, &Default::default()).unwrap();
    let check = |p: &MirProgram, clobber: bool| {
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(p, 0x3000);
        assert_full_solve(p, &known, true);
        let preserves = |name: &str| {
            let id = p.routines.iter().find(|r| r.name == name).unwrap().id;
            let writes = known.get(id).unwrap().writes();
            let slot = MirFixedZpSlot(0xe4);
            assert!(!writes.preserves_fixed_byte(slot, known.fixed_storage()), "{name}");
            writes.preserves_private_fixed_byte(slot, known.fixed_storage())
        };
        assert!(preserves("Direct"));
        assert_eq!(preserves("Ordinary"), !clobber);
        for name in ["Write", "Relay", "Numeric", "Mixed"] {
            assert!(!preserves(name), "{name}");
        }
    };
    check(&p, false);
    p.routines.reverse();
    check(&p, false);
    let writer = p.routines.iter_mut().find(|r| r.name == "Write").unwrap();
    writer.blocks[0].ops.push(store(0xe4));
    check(&p, true);
}

#[atari_test::case]
fn standalone_callee_reads_replace_equivalent_edges_and_record_absence() {
    let a = RoutineId(7);
    let b = RoutineId(5);
    let c = RoutineId(3);
    let mut p = program(vec![
        routine(7, vec![], MirTerminator::Return),
        routine(5, vec![], MirTerminator::Return),
        routine(3, vec![MirOp::Barrier { effects: Default::default() }, call(7), call(7)], MirTerminator::Return),
    ], vec![]);
    let old = incremental::Reads::collect(&p).unwrap();
    let before = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
    p.routines[2].blocks[0].ops.splice(1..,[call(5)]);
    let new = incremental::Reads::collect(&p).unwrap();
    assert_eq!(before.get(c), MirKnownCalleeSummaries::analyze_for_rewriting(&p).get(c));
    assert_eq!(old.users(a).collect::<Vec<_>>(), [c]);
    assert_eq!(new.users(a).count(), 0);
    assert_eq!(new.users(b).collect::<Vec<_>>(), [c]);
    assert_eq!(new.positions[&c], 2);
    p.routines.remove(1);
    assert!(incremental::Reads::collect(&p).is_none());
}

fn check_change(before: &MirProgram, after: &MirProgram) -> census::Work {
    let old = MirKnownCalleeSummaries::analyze_for_rewriting(before);
    let mut work = census::Work::default();
    let delta = old.changed_exits(before, after, BTreeSet::new(), &mut work).unwrap();
    assert_eq!(delta, MirKnownCalleeSummaries::analyze_for_rewriting(after));
    assert_eq!(work.body + work.dependency, work.visits);
    work
}

#[atari_test::case]
fn standalone_callee_diamond_propagates_changed_answers_once() {
    let mut p = program(vec![
        routine(7, vec![], MirTerminator::Return),
        routine(3, vec![call(7)], MirTerminator::Return),
        routine(2, vec![call(7)], MirTerminator::Return),
        routine(0, vec![call(2),call(3)], MirTerminator::Return),
        routine(4, vec![], MirTerminator::Return),
    ], vec![]);
    let mut next = p.clone();
    next.routines[0].blocks[0].ops.push(load(MirReg::X,5));
    let work = check_change(&p, &next);
    assert_eq!((work.body,work.dependency,work.retained), (1,3,1));
    p.routines[0].blocks[0].ops.push(load(MirReg::X,6));
    let same = check_change(&p, &next);
    let old = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
    let mut copied = census::Work::default();
    let got = old.changed_exits(&p, &next, BTreeSet::from([RoutineId(4)]), &mut copied).unwrap();
    assert_eq!(got, MirKnownCalleeSummaries::analyze_for_rewriting(&next));
    assert_eq!((copied.visits,copied.equal), (2,2));
    assert_eq!((same.visits,same.equal), (1,1));
    p.routines[0].blocks[0].ops.push(MirOp::Barrier { effects: Default::default() });
    assert_eq!(check_change(&p,&next).dependency,3);
}

#[atari_test::case]
fn standalone_callee_redirect_replaces_the_read_even_for_equal_exits() {
    let p = program(vec![routine(0,vec![],MirTerminator::Return),
        routine(1,vec![],MirTerminator::Return),routine(2,vec![call(0)],MirTerminator::Return)],vec![]);
    let mut redirected = p.clone();
    redirected.routines[2].blocks[0].ops[0]=call(1);
    assert_eq!(check_change(&p,&redirected).equal,1);
    for id in 0..2 {
        let mut edit = redirected.clone();
        edit.routines[id].blocks[0].ops.push(store(0x700));
        assert_eq!(check_change(&redirected,&edit).dependency,id);
    }
}

#[atari_test::case]
fn standalone_callee_rebuilds_on_cycles_missing_inputs_and_policy_changes() {
    let p = program(vec![routine(0, vec![call(1)], MirTerminator::Return),
        routine(1,vec![],MirTerminator::Return)], vec![]);
    let fallback = |before: &MirProgram, after: &MirProgram, cause| {
        let old = MirKnownCalleeSummaries::analyze_for_rewriting(before);
        let mut work = census::Work::default();
        assert_eq!(old.changed_exits(before,after,BTreeSet::new(), &mut work).unwrap_err(), cause);
        assert_eq!(work.visits, 0);
        assert_eq!(old.shadow_rewrite(before,after), MirKnownCalleeSummaries::analyze_for_rewriting(after));
    };
    for edge in [0,1] {
        let mut cycle = p.clone();
        cycle.routines[1].blocks[0].ops.push(call(edge));
        fallback(&p, &cycle,"recursive");
        fallback(&cycle, &p,"recursive");
    }
    let mut changed = p.clone();
    changed.routines.pop();
    fallback(&p,&changed,"coverage");
    let mut changed = p.clone();
    let MirOp::Call {abi,..}=call(0) else {unreachable!()};
    changed.runtime_helpers.push(crate::mir6502::ir::MirRuntimeHelperDecl {
        helper: crate::mir6502::ir::MirRuntimeHelper::SArgs,
        target: crate::mir6502::ir::MirRuntimeHelperTarget::Deferred, abi,
        additional_results: vec![], effects: Default::default(), binding: None
    });
    fallback(&p,&changed,"shared-inputs");
    changed = p.clone();
    changed.globals.push(MirGlobal { id: crate::nir::SymbolId(0), name: "cell".into(), kind: "byte".into(),
        width: Some(MirWidth::Byte), storage_size: 1, backing: MirGlobalBacking::Absolute(0xe4), init: None });
    fallback(&p,&changed,"shared-inputs");
    for old in [MirKnownCalleeSummaries::analyze(&p),
        MirKnownCalleeSummaries::analyze_for_residence(&p),
        MirKnownCalleeSummaries::analyze_for_source_homes(&p,0x3000)] {
        assert_eq!(old.changed_exits(&p,&p,BTreeSet::new(), &mut Default::default()).unwrap_err(),"publication");
    }
}

#[atari_test::case]
fn standalone_callee_open_edges_never_supply_a_positive_proof() {
    let mut indirect = call(0);
    if let MirOp::Call { target, .. } = &mut indirect {
        *target = MirCallTarget::Indirect {target: MirValue::ConstU16(0x7000), width: MirWidth::Word};
    }
    let p = program(vec![routine(0, vec![], MirTerminator::Return),
        routine(1, vec![indirect], MirTerminator::Return),
        routine(2, vec![MirOp::MachineBlock {id: crate::mir6502::ir::MirMachineBlockId(0),
            effects: Default::default()}], MirTerminator::Return)], vec![]);
    let mut changed = p.clone();
    changed.routines[0].blocks[0].ops.push(load(MirReg::X, 9));
    assert_eq!(check_change(&p,&changed).visits,1);
    let facts = MirKnownCalleeSummaries::analyze_for_rewriting(&changed);
    assert!(!facts.get(RoutineId(1)).unwrap().preserves.x);
}

#[atari_test::case]
fn standalone_callee_one_changed_return_keeps_memory_but_breaks_the_old_register_proof() {
    use crate::mir6502::ir::{MirCond, MirEdge, MirFlagTest};
    let mut leaf = routine(0, vec![], MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: MirEdge::plain(MirBlockId(1)),
        else_edge: MirEdge::plain(MirBlockId(2)),
    });
    for id in [1, 2] {
        leaf.blocks.extend(routine(id, vec![load(MirReg::A, 7)], MirTerminator::Return).blocks);
    }
    let before = program(vec![leaf, routine(3, vec![call(0)], MirTerminator::Return)], vec![]);
    let old = MirKnownCalleeSummaries::analyze_for_rewriting(&before);
    for (ops, reason) in [
        (vec![load(MirReg::A, 7), load(MirReg::X, 9)], "register-preservation"),
        (vec![], "accumulator"),
    ] {
        let mut after = before.clone();
        after.routines[0].blocks[2].ops = ops;
        let new = old.rewrite_after(&before, &after);
        assert_eq!(new, MirKnownCalleeSummaries::analyze_for_rewriting(&after));
        let a = old.get(RoutineId(0)).unwrap();
        let b = new.get(RoutineId(0)).unwrap();
        assert_eq!((a.reads(), a.writes()), (b.reads(), b.writes()));
        if reason == "register-preservation" {
            assert!(a.preserves_register(MirReg::X));
            assert!(!b.preserves_register(MirReg::X));
        } else {
            assert!(b.accumulator().is_none());
        }
        assert_eq!(old.contracts_preserved_by(&after, &new).unwrap_err().fact, reason);
    }
}
