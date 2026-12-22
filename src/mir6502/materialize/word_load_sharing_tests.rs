use super::*;
use crate::mir6502::analysis::word_load_sharing::tests::{baseline, start, window};
use crate::mir6502::rewrite::{driver::MirRewriteError, plan::MirPostHomeWitness};
use crate::mir6502::{MirPeepholeReportMode, MirRoutine};

fn config() -> Mir6502Config {
    Mir6502Config {
        enable_word_load_sharing: true,
        ..Mir6502Config::optimized()
    }
}
fn selected(p: MirProgram) -> MirProgram {
    select_costed(p, &config(), 0x3000, crate::compiler::Runtime::ActionCart).unwrap()
}
fn ids(r: &MirRoutine) -> BTreeMap<MirBlockId, Vec<usize>> {
    r.blocks
        .iter()
        .map(|b| (b.id, (0..b.ops.len()).collect()))
        .collect()
}
fn size(p: &MirProgram) -> usize {
    image_size(p, 0x3000, crate::compiler::Runtime::ActionCart).unwrap()
}

#[test]
fn word_load_sharing_selects_both_copies_and_bounds_emission_work() {
    let old = baseline();
    let mut work = Work::default();
    let m = work.physical(&PreEmission::new(&old, 0x3000), &old).unwrap();
    let (proposal, stats, affected) = apply(&old, &m, None).unwrap();
    assert_eq!(affected.len(), 2);
    assert!(
        affected
            .iter()
            .all(|&id| stats.count_for(id, "word-load-sharing-selected") == 1)
    );
    WORK.with(|c| c.borrow_mut().clear());
    let new = selected(old.clone());
    assert_eq!(new, proposal);
    assert_eq!(size(&old) - size(&new), 12);
    assert_eq!(WORK.with(|c| c.borrow().clone()), [2]);
    assert_eq!(selected(new.clone()), new);
    for (a, b) in old.routines.iter().zip(&new.routines) {
        assert_eq!(a.frame, b.frame);
        if a.name == "Main" {
            assert_eq!(a, b);
        }
    }
    let report = select_costed(
        old,
        &Mir6502Config {
            peephole_report: MirPeepholeReportMode::Sites,
            ..config()
        },
        0x3000,
        crate::compiler::Runtime::ActionCart,
    )
    .unwrap();
    assert_eq!(report, new);
}

#[test]
fn word_load_sharing_charges_only_missing_placements_and_rebuilds_every_map() {
    let old = baseline();
    let expected = selected(old.clone());
    let mut blocked = old.clone();
    // Keep the candidate shape but give both copies the same destination.
    for r in &mut blocked.routines {
        for b in &mut r.blocks {
            for i in 0..b.ops.len().saturating_sub(facts::WINDOW - 1) {
                let ops = &mut b.ops[i..i + facts::WINDOW];
                if facts::shape(ops).is_ok() {
                    ops[5] = ops[1].clone();
                    ops[7] = ops[3].clone();
                }
            }
        }
    }
    PreEmission::new(&blocked, 0x3000).verify().unwrap();
    assert!(has_candidate(&blocked));
    assert!(!has_candidate(&expected));
    for (program, winner, maps, emissions) in [
        (&expected, &expected, 0, 0usize),
        (&blocked, &blocked, 1, 1),
        (&old, &expected, 2, 2),
    ] {
        for inherited in [false, true] {
            let input = LateProgram::new(program.clone(), 0x3000);
            if inherited {
                input.view().measure(&crate::mir6502::trace::Trace::disabled()).unwrap();
            }
            let counts = std::rc::Rc::default();
            let trace = crate::mir6502::trace::Trace::with_counts(std::rc::Rc::clone(&counts));
            WORK.with(|c| c.borrow_mut().clear());
            let result = select_costed_traced(
                input, &config(), crate::runtime::Runtime::ActionCart, &trace,
            ).unwrap();
            assert_eq!(result.program(), winner);
            let charged = emissions.saturating_sub(usize::from(inherited));
            let count = |key| counts.borrow().get(key).copied().unwrap_or(0);
            assert_eq!(count("emission_invocations"), charged);
            assert_eq!(count("source_storage_inventory_builds"), maps);
            assert_eq!(result.view().measured(), inherited || maps > 0);
            let batches = WORK.with(|c| c.borrow().clone());
            if maps == 0 {
                assert!(batches.is_empty());
            } else {
                assert_eq!(batches, [charged]);
            }
        }
    }
}

#[test]
fn word_load_sharing_driver_rejects_missing_forged_and_stale_witnesses() {
    let p = baseline();
    let m = Work::default().physical(&PreEmission::new(&p, 0x3000), &p).unwrap();
    let r = p.routines.iter().find(|r| r.name == "Unlink").unwrap();
    let summaries = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
    let mut saved = None;
    MirPostHomeRewriteDriver::default()
        .run_fixed_point_with_physical_memory(&mut r.clone(), &summaries, &m, |r, c| {
            if saved.is_some() {
                return vec![];
            }
            let plans = discover(r, c, &m, &ids(r), &mut BTreeSet::new());
            saved = plans.first().cloned();
            plans
        })
        .unwrap();
    let plan = saved.unwrap();
    for change in 0..4 {
        let mut wrong = plan.clone();
        match change {
            0 => wrong.witness = None,
            1 => wrong.replacement.swap(1, 2),
            2 => {
                if let Some(MirPostHomeWitness::WordLoadSharing(p)) = &mut wrong.witness {
                    p.addresses[0] += 1;
                }
            }
            _ => {
                if let Some(MirPostHomeWitness::WordLoadSharing(p)) = &mut wrong.witness {
                    p.routine = RoutineId(99);
                }
            }
        }
        let result = MirPostHomeRewriteDriver::default().run_fixed_point_with_physical_memory(
            &mut r.clone(),
            &summaries,
            &m,
            |_, _| vec![wrong.clone()],
        );
        assert!(
            matches!(result, Err(MirRewriteError::InvalidDeclaration { .. })),
            "{result:?}"
        );
    }
    let no_map = MirPostHomeRewriteDriver::default()
        .run_fixed_point(&mut r.clone(), |_, _| vec![plan.clone()]);
    assert!(matches!(
        no_map,
        Err(MirRewriteError::InvalidDeclaration { .. })
    ));
    let stale = MirPostHomeRewriteDriver::default().run_fixed_point_with_physical_memory(
        &mut r.clone(),
        &summaries,
        &m,
        |_, _| vec![plan.clone()],
    );
    assert!(matches!(stale, Err(MirRewriteError::StalePlan { .. })));
}

#[test]
fn word_load_sharing_keeps_blocked_routines_and_rebuilds_neighbors() {
    let mut p = baseline();
    let r = p.routines.iter_mut().find(|r| r.name == "Reset").unwrap();
    let MirSite::Op { block, op_index } = start(r) else {
        unreachable!()
    };
    let ops = &mut r.blocks.iter_mut().find(|b| b.id == block).unwrap().ops;
    for (i, address) in [(5, 0x680), (7, 0x681)] {
        if let MirOp::Store { dst, .. } = &mut ops[op_index + i] {
            *dst = MirAddr::Direct(MirMem::Absolute(address));
        }
    }
    let original = p
        .routines
        .iter()
        .find(|r| r.name == "Reset")
        .unwrap()
        .clone();
    let new = selected(p.clone());
    assert_eq!(size(&p) - size(&new), 6);
    assert_eq!(
        &original,
        new.routines.iter().find(|r| r.name == "Reset").unwrap()
    );

    let mut p = baseline();
    let r = p.routines.iter_mut().find(|r| r.name == "Unlink").unwrap();
    let original = window(r).to_vec();
    let MirSite::Op { block, op_index } = start(r) else {
        unreachable!()
    };
    r.blocks
        .iter_mut()
        .find(|b| b.id == block)
        .unwrap()
        .ops
        .splice(op_index..op_index, original);
    let mut work = Work::default();
    let m = work.physical(&PreEmission::new(&p, 0x3000), &p).unwrap();
    let (new, stats, affected) = apply(&p, &m, None).unwrap();
    assert_eq!(affected.len(), 2);
    let id = new.routines.iter().find(|r| r.name == "Unlink").unwrap().id;
    assert_eq!(stats.count_for(id, "word-load-sharing-selected"), 2);
    assert_eq!(size(&p) - size(&new), 18);
}

#[test]
fn word_load_sharing_rejects_changed_maps_and_never_exceeds_the_budget() {
    let p = baseline();
    let mut work = Work::default();
    let m = work.physical(&PreEmission::new(&p, 0x3000), &p).unwrap();
    let r = p.routines.iter().find(|r| r.name == "Unlink").unwrap();
    let proof = facts::prove(
        r,
        crate::mir6502::analysis::sites::MirRoutineGeneration::initial(),
        crate::mir6502::analysis::sites::MirProgramPoint {
            generation: crate::mir6502::analysis::sites::MirRoutineGeneration::initial(),
            site: start(r),
        },
        &m,
    )
    .unwrap();
    let mut changed = m.clone();
    if let MirMem::Global { id, .. } = proof.shape.source[0] {
        changed.global(id, proof.addresses[1], 2, true);
    }
    assert!(!facts::validate(
        &proof,
        r,
        proof.point.generation,
        &changed,
        window(r),
        &facts::replacement(window(r)).unwrap()
    ));
    let mut budget = Work::default();
    for _ in 0..7 {
        assert!(budget.charge().is_some());
    }
    assert!(budget.charge().is_none());
    assert_eq!(budget.emissions, 7);
    let mut no_candidate = p.clone();
    for r in &mut no_candidate.routines {
        for b in &mut r.blocks {
            b.ops.clear();
        }
    }
    WORK.with(|c| c.borrow_mut().clear());
    assert_eq!(selected(no_candidate.clone()), no_candidate);
    assert!(WORK.with(|c| c.borrow().is_empty()));
}

#[test]
fn selector_measurement_shares_cost_and_map_in_either_order() {
    let old = baseline();
    let new = selected(old.clone());
    let mut out = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
    let summary = crate::mir6502::emit::emit_program_with_physical_references(
        &new, 0x3000, &mut out, true, &old,
    ).unwrap();
    let bytes = out.finish().unwrap();
    let mut expected = summary.physical_memory;
    expected.protect_execution_ranges(
        summary.source_ranges.iter().map(|r| (r.start, r.end)).collect(),
    );
    for map_first in [true, false] {
        let input = PreEmission::new(&new, 0x3000);
        let mut work = Work::default();
        let (cost, map) = if map_first {
            let map = work.physical(&input, &old).unwrap();
            (work.cost(&input).unwrap(), map)
        } else {
            let cost = work.cost(&input).unwrap();
            (cost, work.physical(&input, &old).unwrap())
        };
        assert_eq!(work.emissions, 1);
        assert_eq!(cost.bytes, bytes.len());
        assert_eq!(map, expected);
        for r in &new.routines {
            let code: usize = summary.block_ranges.iter()
                .filter(|(id, _, _)| *id == r.id).map(|(_, _, range)| range.len()).sum();
            let homes: usize = r.frame.params.iter().chain(&r.frame.locals)
                .filter(|s| matches!(s.base, MirStorageBase::Local(_) | MirStorageBase::Param(_)))
                .map(|s| usize::from(s.storage_size)).sum();
            assert_eq!(cost.routine(r.id), Some(code + homes + r.frame.spills.len()));
        }
    }
}

#[test]
fn partial_restore_uses_fresh_exits_and_keeps_entry_targets_local() {
    let p = baseline();
    for inherited in [false, true] {
        let baseline = LateProgram::new(p.clone(), 0x3000);
        if inherited {
            baseline.view().measure(&crate::mir6502::trace::Trace::disabled()).unwrap();
        }
        check_partial_restore(baseline, if inherited { 2 } else { 3 });
    }
}

fn check_partial_restore(baseline: LateProgram, expected_emissions: usize) {
    let old = baseline.program();
    let mut work = Work::default();
    let memory = work.physical(&baseline.view(), old).unwrap();
    let (proposal, _, affected) = apply(old, &memory, None).unwrap();
    assert_eq!(affected.len(), 2);

    let source = RewriteInput::new(old);
    let plain = source.summaries();
    for &id in &affected {
        let keep = BTreeSet::from([id]);
        let refined = plain.clone().with_precise_entry_flags(old, &keep);
        for &other in &affected {
            assert_eq!(refined.entry_flag_fact(other).is_some(), other == id);
            assert!(source.summaries().entry_flag_fact(other).is_none());
        }
    }
    assert!(std::ptr::eq(plain, source.summaries()));

    let keep = BTreeSet::from([*affected.first().unwrap()]);
    let trial = baseline.proposal(proposal);
    work.cost(&trial.view()).unwrap();
    let mixed = restore_proposal(&baseline, trial, &affected, &keep);
    assert!(!mixed.verified());
    let filtered = mixed.view();
    let map = work.physical(&filtered, old).unwrap();
    work.cost(&filtered).unwrap();
    assert_eq!(work.emissions, expected_emissions);
    assert!(mixed.verified());
    let proposal = mixed.program();
    let (replay, _, selected) = apply(old, &map, Some(&keep)).unwrap();
    assert_eq!(selected, keep);
    assert_eq!(proposal, &replay);
    assert_eq!(
        RewriteInput::new(proposal).summaries(),
        &MirKnownCalleeSummaries::analyze_for_rewriting(&replay),
    );
}
