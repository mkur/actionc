//! Lower one routine with read-only program facts. The driver installs
//! requested helpers in program order and verifies interprocedural effects.
use super::*;

pub(super) fn compile(
    routine: &mut super::super::ir::MirRoutine,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
    boolean_inputs: Option<&super::super::analysis::boolean_returns::PrivateInputs>,
    source_zero_page: &[super::super::ir::MirFixedZpSlot],
    trial: &mut prefix::Trial,
    peephole_stats: &mut MirPeepholeStats,
    trace: &trace::Trace,
    plan: Option<&arithmetic_homes::scheduled::Plan>,
) -> Result<(HomeFateTracker, Vec<MirRuntimeHelper>), Vec<MirDiagnostic>> {
    let mut helpers = Vec::new();
    trace.work("routines_lowered");
    trial.lower(routine, layout, config, boolean_inputs, peephole_stats)?;
    let divmod_pairs = runtime::fuse_adjacent_divmod(routine, config, layout, &mut helpers, plan);
    peephole_stats.record_many(routine.id, "shared-divmod-selected", divmod_pairs);
    run_prehome_selection_group(routine, config, layout, &mut helpers, peephole_stats)?;
    expand_compute_address_values(routine)?;
    let routine_temp_widths = collect_routine_temp_widths(routine);
    for block in &mut routine.blocks {
        block.ops = materialize_ops_impl(
            routine.id,
            block.id,
            block.ops.clone(),
            &block.terminator,
            config,
            layout,
            &mut helpers,
            peephole_stats,
            false,
            Some(&routine_temp_widths),
            plan,
        );
        if (routine.frame.parameter_homes.is_some() || routine.frame.local_homes.is_some())
            && plan.is_some_and(|p| !p.staged(&block.ops))
        {
            return Err(vec![MirDiagnostic::routine(&routine.name, "unexpected helper staging")]);
        }
        block.ops = normalize_synthetic_byte_storage_high_ops(
            std::mem::take(&mut block.ops),
            routine.id,
            layout,
        );
    }
    reserve_used_fixed_zero_page_slots(routine);
    materialize_word_compare_temp_ops(routine, layout);
    run_pre_home_cleanup_fixed_point(routine, layout, peephole_stats);
    trace.routine_snapshot("before-home-assignment", routine);
    let home_liveness = analyze_temp_liveness(routine);
    let home_plan = record_home_demand_census(routine, &home_liveness, peephole_stats);
    let mut tracker = HomeFateTracker::from_plan(&home_plan);
    apply_register_home_plan(routine, &home_plan, peephole_stats);
    for block in &mut routine.blocks {
        let (ops, repeated_address_reuses) =
            materialize_temp_ops_with_routine_widths_and_address_reuse(
                std::mem::take(&mut block.ops),
                &mut routine.frame.spills,
                &routine_temp_widths,
            );
        block.ops = ops;
        temps::materialize_boolean_home(
            &mut block.terminator,
            &mut block.ops,
            &mut routine.frame.spills,
        );
        peephole_stats.record_many(
            routine.id,
            "ssa-lite-redundant-address",
            repeated_address_reuses,
        );
        block.ops = normalize_synthetic_byte_storage_high_ops(
            std::mem::take(&mut block.ops),
            routine.id,
            layout,
        );
        // LEA temps retain an implicit identity with the two spill lanes
        // selected from their temp ID. Make those writes explicit before
        // spill coloring so definitions and uses are remapped together.
        // Symbolic storage-address bytes remain layout-independent until
        // emission, while descriptors retain their pointer-cell meaning.
        block.ops = lower_lea_addrs_with_final_layout(routine.id, block.ops.clone(), layout);
    }
    let temps_snapshot = trace.routine_snapshot("after-temp-materialization", routine);
    {
        tracker.trace_assignments(routine, trace, temps_snapshot);
    }
    let induction_zp_remap = spills::lower_hot_induction_address_spills_to_zero_page_traced(
        routine,
        source_zero_page,
        trace,
    );
    peephole_stats.record_many(
        routine.id,
        "hot-induction-address-zp-pairs",
        induction_zp_remap.len() / 2,
    );
    {
        tracker.apply_zero_page_remap(&induction_zp_remap);
    }
    let induction_snapshot = trace.routine_snapshot("after-induction-zp", routine);
    trace.remap("induction-zp", routine.id, temps_snapshot, induction_snapshot, || serde_json::json!(induction_zp_remap.iter().map(|(a,b)| serde_json::json!({"from":trace::homes::memory(routine.id,&MirMem::Spill{id:*a,offset:0}),"to":trace::homes::memory(routine.id,&MirMem::ZeroPage(*b))})).collect::<Vec<_>>()));
    if config.enable_peepholes && limit_register::select_entry_scan(routine, layout) {
        peephole_stats.record(routine.id, "captured-scan-limit-in-x");
    }
    run_posthome_structural_group(routine, layout, config, None, peephole_stats)?;
    run_posthome_cleanup_group(
        routine,
        layout,
        None,
        None,
        Some(&mut tracker),
        peephole_stats,
    )?;
    Ok((tracker, helpers))
}

// A complete input key includes all data read by compile outside the
// routine. A fresh driver recomputes prologues and allocation before lookup.
// No location, branch decision or interprocedural proof survives this point.
type Private = super::super::analysis::boolean_returns::PrivateInputs;
type Routine = super::super::ir::MirRoutine;
struct Version {
    reads: Option<layout::reads::Reads>,
    input: Routine,
    output: Routine,
    fates: HomeFateTracker,
    helpers: Vec<MirRuntimeHelper>,
}
pub(in crate::mir6502) struct Store {
    config: Mir6502Config,
    layout: MaterializeLayout,
    private: Option<Private>,
    zp: Vec<MirFixedZpSlot>,
    versions: BTreeMap<RoutineId, Vec<Version>>,
}

pub(super) fn lower(
    program: &mut MirProgram,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
    private: Option<&Private>,
    zp: &[MirFixedZpSlot],
    trial: &mut prefix::Trial,
    stats: &mut MirPeepholeStats,
    trace: &trace::Trace,
    regional: Option<&trace::Trace>,
    helpers: &mut Vec<MirRuntimeHelper>,
    fates: &mut BTreeMap<RoutineId, HomeFateTracker>,
) -> Result<(), Vec<MirDiagnostic>> {
    let owner = regional.unwrap_or(trace);
    let declined = |reason| {
        owner.count(reason, 1);
        vec![MirDiagnostic::routine("<procedure>", reason)]
    };
    let mut store = owner
        .transaction
        .as_ref()
        .filter(|_| owner.policy.procedures() && !owner.ordered())
        .map(|tx| tx.procedures.borrow_mut());
    let mut dirty = BTreeSet::new();
    if let Some(slot) = &mut store {
        if regional.is_some() {
            let Some(s) = slot.as_ref() else {
                return Err(declined("procedure_missing_store"));
            };
            if &s.config != config || s.private.as_ref() != private || s.zp != zp {
                return Err(declined("procedure_changed_lowering_context"));
            }
            // Reserve before lowering. Count repeated visits even though only
            // the first miss for a routine adds to distinct coverage.
            if &s.layout != layout {
                dirty.extend(
                    program
                        .routines
                        .iter()
                        .filter(|r| !s.layout.matches_for(layout, r.id))
                        .map(|r| r.id),
                );
                owner.count("procedure_binding_invalidations", dirty.len());
            }
            for r in &program.routines {
                if (dirty.contains(&r.id)
                    || !s
                        .versions
                        .get(&r.id)
                        .is_some_and(|versions| versions.iter().any(|v| v.input == *r)))
                    && !owner
                        .transaction
                        .as_ref()
                        .unwrap()
                        .work
                        .borrow_mut()
                        .expand(r.id, program, owner)
                {
                    return Err(declined("procedure_split_expansion"));
                }
            }
        } else {
            let reservations =
                super::super::parameter_homes::pressure::Reservations::collect(program, zp);
            owner.count("procedure_scratch_bytes", reservations.scratch_bytes());
            owner
                .transaction
                .as_ref()
                .unwrap()
                .reservations
                .replace(reservations);
            **slot = Some(Store {
                config: config.clone(),
                layout: layout.detached(),
                private: private.cloned(),
                zp: zp.to_vec(),
                versions: BTreeMap::new(),
            });
        }
    }
    use crate::mir6502::selection::persistent::Strategy;
    let mode = owner.persistence().lower;
    // A cached prefix could conceal an address query. Observe only
    // complete local lowerings on the original layout.
    let mut recording =
        (mode != Strategy::Off && regional.is_none() && !trial.has_seed()).then(|| layout.clone());
    for r in &mut program.routines {
        let id = r.id;
        let charge_expansion = || {
            owner.count("regional_expansions", 1);
            owner.event("procedure-expand", || serde_json::json!({"routine":id.0}));
        };
        let prior = store
            .as_ref()
            .and_then(|s| s.as_ref())
            .filter(|_| dirty.contains(&r.id) && mode != Strategy::Off)
            .and_then(|s| {
                let v = s.versions.get(&r.id)?.iter().find(|v| v.input == *r)?;
                owner.count("binding_same_input", 1);
                let covered = v
                    .reads
                    .as_ref()
                    .is_some_and(|log| log.valid(&s.layout, layout, r.id));
                if covered {
                    owner.count("binding_covered", 1);
                }
                Some((v, covered))
            });
        if let Some((v, true)) = prior
            && mode == Strategy::Reuse
        {
            charge_expansion();
            owner.count("binding_lowering_hits", 1);
            r.clone_from(&v.output);
            helpers.extend_from_slice(&v.helpers);
            fates.insert(r.id, v.fates.clone());
            continue;
        }
        let shadow = prior
            .filter(|_| mode == Strategy::Shadow)
            .map(|(v, covered)| {
                (
                    v.output.clone(),
                    v.fates.clone(),
                    v.helpers.clone(),
                    covered,
                )
            });
        let versions = store
            .as_mut()
            .and_then(|s| s.as_mut())
            .filter(|_| !dirty.contains(&r.id))
            .map(|s| s.versions.entry(r.id).or_default());
        if let Some(v) = versions
            .as_ref()
            .and_then(|versions| versions.iter().find(|v| v.input == *r))
        {
            owner.count("procedure_lowering_hits", 1);
            r.clone_from(&v.output);
            helpers.extend_from_slice(&v.helpers);
            fates.insert(r.id, v.fates.clone());
            continue;
        }
        let input = versions.as_ref().map(|_| r.clone());
        if regional.is_some() {
            charge_expansion();
            owner.count("procedure_local_compilations", 1);
        }
        if let Some(active) = &mut recording {
            active.record_frame(r.id);
        }
        let active = recording.as_ref().unwrap_or(layout);
        let started = (dirty.contains(&r.id) && owner.enabled()).then(std::time::Instant::now);
        let (tracker, requested) = compile(r, config, active, private, zp, trial, stats, trace, None)?;
        if let Some(started) = started {
            owner.event("binding-duration", || {
                serde_json::json!({"stage":"lowering", "routine":id.0,
                    "micros":started.elapsed().as_micros()})
            });
        }
        if let Some((body, old_fates, old_helpers, covered)) = shadow {
            let same = body == *r && old_fates == tracker && old_helpers == requested;
            if same {
                owner.count("binding_identical_lowering", 1);
            }
            assert!(!covered || same, "stale lowering for {:?}", r.id);
        }
        if let (Some(input), Some(versions)) = (input, versions) {
            versions.push(Version {
                reads: active.finish_frame(),
                input,
                output: r.clone(),
                fates: tracker.clone(),
                helpers: requested.clone(),
            });
        }
        helpers.extend(requested);
        fates.insert(r.id, tracker);
    }
    Ok(())
}
