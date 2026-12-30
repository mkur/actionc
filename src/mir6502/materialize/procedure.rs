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
) -> Result<(HomeFateTracker, Vec<MirRuntimeHelper>), Vec<MirDiagnostic>> {
    let mut helpers = Vec::new();
    trace.work("routines_lowered");
    trial.lower(routine, layout, config, boolean_inputs, peephole_stats)?;
    let divmod_pairs = runtime::fuse_adjacent_divmod(routine, config, layout, &mut helpers);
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
        );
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
