use super::*;
use crate::mir6502::{
    selection::planning::Policy,
    selection::transaction_tests::source,
    trace::{Mir6502Trace, TraceOptions},
};

pub(super) fn baseline() -> MirProgram {
    crate::mir6502::lower_program(&source("PROC Main() RETURN")).unwrap()
}

pub(super) fn request(mut trace: Trace) -> Trace {
    trace.policy = Policy::Strict;
    trace.planned = true;
    trace.transaction = Some(Default::default());
    trace
}

#[atari_test::case]
fn standalone_validation_counts_failed_attempts_without_a_journal() {
    for budget in [None, Some(0), Some(65536)] {
        let session = Mir6502Trace::new(TraceOptions {
            max_bytes: budget.unwrap_or_default(),
            ..Default::default()
        });
        let counts = std::rc::Rc::default();
        let trace = request(if budget.is_some() {
            session.context()
        } else {
            Trace::with_counts(std::rc::Rc::clone(&counts))
        });
        {
            let _report = validation::Report(&trace);
            let mut proof = Preservation::new(true);
            proof.start_history(&trace);
            proof
                .select(Family::CheckedRanges, baseline(), |mut p| {
                    p.routines.pop();
                    Ok(p)
                })
                .unwrap();
            for t in [&trace, &Trace::disabled()] {
                assert_eq!(
                    proof.validate(
                        &MirPhysicalMemory::default(),
                        None,
                        &Mir6502Config::optimized(),
                        0x3000,
                        t
                    ),
                    Err(Family::CheckedRanges)
                );
            }
        }
        for key in ["rewrite_validation_checks", "rewrite_validation_fresh"] {
            if budget.is_some() {
                assert_eq!(session.manifest()["work"][key], 2);
            } else {
                assert_eq!(counts.borrow()[key], 2);
            }
        }
    }
}

fn history(trace: &Trace) -> Preservation {
    let mut h = Preservation::new(true);
    h.start_history(trace);
    h
}

#[atari_test::case]
fn standalone_validation_scopes_admitted_decisions_to_the_exact_branch() {
    let t = request(Trace::disabled());
    let mut h = history(&t);
    let p = crate::mir6502::lower_program(&source(
        "PROC A() RETURN PROC B() RETURN PROC Main() A() B() RETURN",
    ))
    .unwrap();
    let mut selected = p.clone();
    let retired = selected.routines.remove(1).id;
    let admit = |h: &mut Preservation| {
        h.select(Family::SArgs, p.clone(), |_| Ok(selected.clone()))
            .unwrap();
        let d = h.decisions.last().unwrap();
        assert_eq!(d.routines, BTreeSet::from([retired]));
        d.identity.unwrap()
    };
    h.select(Family::SArgs, p.clone(), Ok).unwrap();
    assert!(h.decisions.is_empty());
    let sibling = admit(&mut h.clone());
    let winner = admit(&mut h);
    assert_ne!(sibling, winner);
    assert_ne!(winner, admit(&mut history(&t)));
    assert_eq!(h.clone().decisions[0].identity, Some(winner));
    h.select(Family::SArgs, p, |_| Ok(selected.clone()))
        .unwrap();
    assert!(!h.covers(&selected));
    assert!(h.decisions.last().unwrap().identity.is_none());
}

#[atari_test::case]
fn standalone_validation_records_are_private_until_the_branch_wins() {
    let t = request(Trace::disabled());
    let owner = &t.transaction.as_ref().unwrap().validation;
    let weak = std::sync::Arc::downgrade(owner);
    let mut h = history(&t);
    let p = baseline();
    let empty = h
        .select(Family::CheckedRanges, p.clone(), |mut p| {
            p.routines.clear();
            Ok(p)
        })
        .unwrap();
    let proposed = || records::Updates {
        proofs: vec![(
            0,
            records::Record {
                owner: owner.clone(),
                evidence: records::Evidence::Pointer,
                identity: h.decisions[0].identity.unwrap(),
            },
        )],
        ..Default::default()
    };
    let mut branch = h.clone();
    proposed().publish(&mut branch);
    assert!(branch.decisions[0].record.is_some());
    drop(branch);
    let mut sibling = h.clone();
    assert!(sibling.decisions[0].record.is_none());
    sibling.select(Family::SArgs, empty, |_| Ok(p)).unwrap();
    assert_eq!(
        sibling.validate(
            &Default::default(),
            None,
            &Mir6502Config::optimized(),
            0x3000,
            &t
        ),
        Err(Family::CheckedRanges)
    );
    let mut wrong = history(&request(Trace::disabled()));
    wrong
        .select(Family::CheckedRanges, baseline(), |mut p| {
            p.routines.clear();
            Ok(p)
        })
        .unwrap();
    proposed().publish(&mut wrong);
    assert!(wrong.decisions[0].record.is_none());
    let updates = proposed();
    updates.publish(&mut h);
    assert!(h.decisions[0].record.is_some());
    drop((sibling, h, t));
    assert!(weak.upgrade().is_none());
}

fn validation_request(mode: validation::Mode) -> Trace {
    let mut t = request(Trace::disabled());
    let tx = std::rc::Rc::get_mut(t.transaction.as_mut().unwrap()).unwrap();
    std::sync::Arc::get_mut(&mut tx.validation).unwrap().mode = mode;
    t
}

fn pointer_history(t: &Trace) -> Preservation {
    use crate::{mir6502 as mir, runtime::Runtime};
    let n = source(
        "CARD dst=$0680,other=$0682 BYTE tag=$0684 CARD input=$0690,second=$0692
        PROC Observe(CARD a,b BYTE len) dst=a other=b tag=len RETURN
        PROC Forward(CHAR POINTER p,q) Observe(p+p^+1,q+1,q^) RETURN
        PROC Main() Forward(input,second) RETURN",
    );
    let config = Mir6502Config {
        enable_argument_x_forwarding: false,
        enable_pointer_load_sharing: false,
        enable_pointer_byte_plus_one_fusion: false,
        ..Mir6502Config::optimized()
    };
    let p = mir::materialize_program_with_origin_and_runtime(
        mir::lower_program(&n).unwrap(),
        &config,
        0x3000,
        Runtime::Standalone,
    )
    .unwrap();
    let mut h = history(t);
    h.select(Family::PointerBytePlusOne, p, |p| {
        materialize::pointer_byte_plus_one::select_costed(
            p,
            &Mir6502Config::optimized(),
            0x3000,
            Runtime::Standalone,
        )
    })
    .unwrap();
    assert_eq!(h.decisions.len(), 1);
    h
}

#[atari_test::case]
fn standalone_validation_pointer_shadow_survives_movement_and_rejects_foreign_evidence() {
    use records::Probe;
    let t = validation_request(validation::Mode::Shadow);
    let mut h = pointer_history(&t);
    assert_eq!(h.probe(&h.decisions[0], &t), Probe::Cold);
    let cfg = Mir6502Config::optimized();
    let mut map = MirPhysicalMemory::default();
    let staged = h.check(&map, None, &cfg, 0x3000, &t).unwrap();
    assert_eq!(h.probe(&h.decisions[0], &t), Probe::Cold);
    staged.publish(&mut h);
    map.own_data(0x7000, 2);
    assert_eq!(h.probe(&h.decisions[0], &t), Probe::Shadow);
    h.validate(&map, None, &cfg, 0x3000, &t).unwrap();
    let mut another = pointer_history(&t);
    another.decisions[0].record = h.decisions[0].record.clone();
    assert_eq!(another.probe(&another.decisions[0], &t), Probe::Incomplete);
    let mut switched = t.clone();
    switched.policy = Policy::Estimated;
    assert_eq!(h.probe(&h.decisions[0], &switched), Probe::Incomplete);
}

#[atari_test::case]
#[should_panic(expected = "stale PointerBytePlusOne proof")]
fn standalone_validation_shadow_detects_corrupt_retained_subset() {
    let t = validation_request(validation::Mode::Shadow);
    let mut h = pointer_history(&t);
    let cfg = Mir6502Config::optimized();
    h.check(&Default::default(), None, &cfg, 0x3000, &t)
        .unwrap()
        .publish(&mut h);
    h.decisions[0].routines.clear();
    h.validate(&Default::default(), None, &cfg, 0x3000, &t)
        .unwrap();
}

#[atari_test::case]
fn standalone_validation_hit_skips_only_the_pointer_application() {
    let t = validation_request(validation::Mode::Reuse);
    let mut h = pointer_history(&t);
    let cfg = Mir6502Config::optimized();
    h.check(&Default::default(), None, &cfg, 0x3000, &t)
        .unwrap()
        .publish(&mut h);
    assert_eq!(h.probe(&h.decisions[0], &t), records::Probe::Hit);
    let winner = h.selected().unwrap().clone();
    assert_eq!(h.references(&winner).len(), 3);
    h.select(Family::CheckedRanges, winner, |mut p| {
        p.routines.pop();
        Ok(p)
    })
    .unwrap();
    assert_eq!(
        h.validate(&Default::default(), None, &cfg, 0x3000, &t),
        Err(Family::CheckedRanges)
    );
}

#[atari_test::case]
fn standalone_validation_shares_only_a_continuous_history() {
    let run = |shared| {
        let session = Mir6502Trace::default();
        let mut t = request(session.context());
        let tx = std::rc::Rc::get_mut(t.transaction.as_mut().unwrap()).unwrap();
        std::sync::Arc::get_mut(&mut tx.validation).unwrap().shared = shared;
        let _report = validation::Report(&t);
        let mut h = pointer_history(&t);
        let winner = h.selected().unwrap().clone();
        let mut branch = h.clone();
        let selected = branch
            .select(Family::CheckedRanges, winner.clone(), |mut p| {
                p.routines.pop();
                Ok(p)
            })
            .unwrap();
        assert_eq!(branch.range_input(), Some(&winner));
        assert!(h.covers(&winner));
        assert!(branch.covers(&selected));
        let refs = branch.references(&selected);
        assert_eq!(refs.len(), 5);
        assert_eq!(std::ptr::eq(refs[2], refs[3]), shared);
        assert_eq!(std::ptr::eq(h.selected().unwrap(), refs[2]), shared);
        h.select(Family::SArgs, baseline(), Ok).unwrap();
        assert!(h.selected().is_none());
        drop(_report);
        let work = &session.manifest()["work"];
        (
            selected,
            work["rewrite_validation_copies"].as_u64().unwrap(),
        )
    };
    let (a, owned) = run(false);
    let (b, shared) = run(true);
    assert_eq!(a, b);
    assert!(owned > shared);
}

#[atari_test::case]
fn standalone_validation_register_map_change_refreshes_only_on_success() {
    use records::{Context, Probe};
    for mode in [validation::Mode::Shadow, validation::Mode::Reuse] {
        let mut t = validation_request(mode);
        let tx = std::rc::Rc::get_mut(t.transaction.as_mut().unwrap()).unwrap();
        std::sync::Arc::get_mut(&mut tx.validation).unwrap().exact = true;
        let mut h = history(&t);
        let (p, selected, map, alias) = materialize::register_copies::tests::validation_alias();
        h.select(Family::RegisterCopies, p, |_| Ok(selected))
            .unwrap();
        let cfg = Mir6502Config::optimized();
        let probe = |h: &Preservation, map: &MirPhysicalMemory, origin| {
            h.lookup(&h.decisions[0], &t, &mut Context::new(map, origin))
        };
        let hit = if mode == validation::Mode::Shadow {
            Probe::Shadow
        } else {
            Probe::Hit
        };
        assert_eq!(probe(&h, &map, 0x3000), Probe::Cold);
        h.check(&map, None, &cfg, 0x3000, &t)
            .unwrap()
            .publish(&mut h);
        assert_eq!(probe(&h, &map.clone(), 0x3000), hit);
        h.validate(&map, None, &cfg, 0x3000, &t).unwrap();
        assert_eq!(probe(&h, &map, 0x3100), Probe::Changed);
        assert_eq!(probe(&h, &alias, 0x3000), Probe::Changed);
        assert_eq!(
            h.validate(&alias, None, &cfg, 0x3000, &t),
            Err(Family::RegisterCopies)
        );
        assert_eq!(probe(&h, &map, 0x3000), hit);
        let mut moved = map.clone();
        moved.protect_execution_ranges(vec![(0x5000, 0x5100)]);
        assert_eq!(probe(&h, &moved, 0x3000), Probe::Changed);
        moved.global(crate::nir::SymbolId(42), 0x7000, 2, true);
        let updated = h.check(&moved, None, &cfg, 0x3000, &t).unwrap();
        assert_eq!(probe(&h, &map, 0x3000), hit);
        updated.publish(&mut h);
        assert_eq!(probe(&h, &moved, 0x3000), hit);
        assert_eq!(probe(&h, &map, 0x3000), Probe::Changed);
    }
}

#[atari_test::case]
fn standalone_validation_reads_allow_irrelevant_changes_but_reject_other_routine_aliases() {
    use records::{Context, Probe};
    for mode in [validation::Mode::Shadow, validation::Mode::Reuse] {
        let mut t = validation_request(mode);
        let tx = std::rc::Rc::get_mut(t.transaction.as_mut().unwrap()).unwrap();
        std::sync::Arc::get_mut(&mut tx.validation).unwrap().reads = true;
        let mut h = history(&t);
        let (p, selected, map, alias) = materialize::register_copies::tests::validation_alias();
        h.select(Family::RegisterCopies, p, |_| Ok(selected))
            .unwrap();
        let cfg = Mir6502Config::optimized();
        h.check(&map, None, &cfg, 0x3000, &t)
            .unwrap()
            .publish(&mut h);
        let mut moved = map;
        moved.global(crate::nir::SymbolId(42), 0x6500, 1, true);
        let probe =
            |m: &MirPhysicalMemory| h.lookup(&h.decisions[0], &t, &mut Context::new(m, 0x3000));
        assert_eq!(
            probe(&moved),
            if mode == validation::Mode::Shadow {
                Probe::Shadow
            } else {
                Probe::Hit
            }
        );
        h.validate(&moved, None, &cfg, 0x3000, &t).unwrap();
        assert_eq!(probe(&alias), Probe::Changed);
        assert_eq!(
            h.validate(&alias, None, &cfg, 0x3000, &t),
            Err(Family::RegisterCopies)
        );
        moved.global(crate::nir::SymbolId(5), 0x6800, 1, true);
        assert_eq!(probe(&moved), Probe::Changed);
        let replacement = h.check(&moved, None, &cfg, 0x3000, &t).unwrap();
        assert_eq!(replacement.proofs.len(), 1);
        replacement.publish(&mut h);
        assert!(
            h.check(&moved, None, &cfg, 0x3000, &t)
                .unwrap()
                .proofs
                .is_empty()
        );
    }
}

#[atari_test::case]
fn standalone_validation_x_forwarding_rechecks_entry_flags() {
    use crate::{mir6502 as mir, runtime::Runtime};
    let n = source(
        "BYTE first=$0680,second=$0681,observed=$0682,input=$0690
        PROC Flags() [$08 $68 $8D $82 $06] RETURN
        PROC Observe(BYTE a,b) first=a second=b & $7F Flags() RETURN
        PROC Forward(BYTE tag) Observe(0,tag) RETURN
        PROC Main() Forward(input) RETURN",
    );
    let mut cfg = Mir6502Config {
        enable_precise_callee_entry_flags: false,
        ..Mir6502Config::optimized()
    };
    let p = mir::materialize_program_with_origin_and_runtime(
        mir::lower_program(&n).unwrap(),
        &cfg,
        0x3000,
        Runtime::Standalone,
    )
    .unwrap();
    cfg.enable_precise_callee_entry_flags = true;
    let map = mir::analysis::argument_x_forwarding::tests::memory(&p);
    let t = validation_request(validation::Mode::Reuse);
    let mut h = history(&t);
    h.select(Family::ArgumentXForwarding, p, |p| {
        materialize::argument_staging::x_forwarding::select_costed(
            p,
            &cfg,
            0x3000,
            Runtime::Standalone,
        )
    })
    .unwrap();
    assert_eq!(h.decisions.len(), 1);
    let check = |cfg: &Mir6502Config| h.validate(&map, None, cfg, 0x3000, &t);
    check(&cfg).unwrap();
    assert_eq!(
        check(&Mir6502Config {
            enable_precise_callee_entry_flags: false,
            ..cfg.clone()
        }),
        Err(Family::ArgumentXForwarding)
    );
    check(&cfg).unwrap();
}

#[atari_test::case]
fn standalone_validation_qualified_defaults_are_scoped_to_procedure_policies() {
    let mut t = request(Trace::disabled());
    t.policy = Policy::Established;
    let original = pointer_history(&t);
    assert!(original.history.is_none());
    assert!(original.decisions[0].identity.is_none());
    assert!(matches!(original.decisions[0].before, Snapshot::Owned(_)));

    if option_env!("ACTIONC_MIR6502_VALIDATION").is_some()
        || option_env!("ACTIONC_MIR6502_HISTORY").is_some()
        || option_env!("ACTIONC_MIR6502_MAPS").is_some()
    {
        return;
    }
    for policy in [Policy::Strict, Policy::Estimated] {
        let mut t = request(Trace::disabled());
        t.policy = policy;
        let mut h = pointer_history(&t);
        let settings = &t.transaction.as_ref().unwrap().validation;
        assert!(settings.shared && !settings.reads && !settings.exact);
        assert!(matches!(h.decisions[0].before, Snapshot::Shared(_)));
        h.check(
            &Default::default(),
            None,
            &Mir6502Config::optimized(),
            0x3000,
            &t,
        )
        .unwrap()
        .publish(&mut h);
        assert_eq!(h.probe(&h.decisions[0], &t), records::Probe::Hit);
        assert_eq!(
            h.probe(&h.decisions[0], &request(Trace::disabled())),
            records::Probe::Incomplete
        );
        assert_eq!(
            original.probe(&original.decisions[0], &t),
            records::Probe::Fresh
        );
    }
}

#[atari_test::case]
fn standalone_validation_losing_late_branch_cannot_warm_a_sibling() {
    use crate::mir6502::pre_emission::LateProgram;
    let counts = std::rc::Rc::default();
    let mut t = request(Trace::with_counts(std::rc::Rc::clone(&counts)));
    let tx = std::rc::Rc::get_mut(t.transaction.as_mut().unwrap()).unwrap();
    std::sync::Arc::get_mut(&mut tx.validation).unwrap().mode = validation::Mode::Reuse;
    tx.core().unwrap();
    let parent = pointer_history(&t);
    let mut trial = parent.clone();
    let cfg = Mir6502Config::optimized();
    let input = LateProgram::new(parent.selected().unwrap().clone(), 0x3000);
    crate::mir6502::emit::plan::freeze(input.program(), input.origin(), &t).unwrap();
    // Stand in for a selector returning an unrelated change. The new
    // decision cannot later reproduce this edit as word load sharing.
    let change = |input: LateProgram| {
        let mut p = input.program().clone();
        let entry = p
            .routines
            .iter_mut()
            .find(|r| r.abi == MirRoutineAbi::ProgramEntry)
            .unwrap();
        entry.blocks[0].ops.insert(
            0,
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 7,
                width: MirWidth::Byte,
            },
        );
        Ok(input.proposal(p))
    };
    let proposed = trial
        .select_late(&cfg, &t, Family::WordLoadSharing, input, change)
        .unwrap();
    assert_eq!(trial.decisions.len(), 2);
    assert_eq!(trial.probe(&trial.decisions[0], &t), records::Probe::Hit);
    let previous = proposed.program().clone();
    let restored = trial
        .select_late(&cfg, &t, Family::ConstantSelection, proposed, change)
        .unwrap();
    assert_eq!(restored.program(), &previous);
    drop(validation::Report(&t));
    assert_eq!(counts.borrow()["rewrite_validation_hits"], 1);
    assert_eq!(counts.borrow()["rewrite_validation_checks"], 3);
    assert_eq!(trial.decisions.len(), 2);
    assert_eq!(
        trial.validate(&Default::default(), None, &cfg, 0x3000, &t),
        Err(Family::WordLoadSharing)
    );
    drop(trial);
    let sibling = parent.clone();
    assert_eq!(
        sibling.probe(&sibling.decisions[0], &t),
        records::Probe::Cold
    );
}
