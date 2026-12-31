#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mir6502Config {
    /// Specialize private checked results before aggregate ABI expansion.
    pub enable_checked_results: bool,
    /// Allow a single shared scaled-Y address recipe in size builds.
    pub enable_address_outlining: bool,
    /// Preference for enabled selectors that offer a size/speed tradeoff.
    pub optimization_goal: crate::compiler::OptimizationGoal,
    /// The loader-supplied Error dispatch exits the application until replaced.
    pub initial_error_handler_exits: bool,
    /// The program always uses the stock exiting vector, including after opaque calls.
    pub default_error_vector: bool,
    /// Use the compiler-owned integer formatter for SYS.PrintC and SYS.PrintCE.
    pub integer_card_output: bool,
    /// Choose leaf parameter homes before capture, with final executable costing.
    pub enable_parameter_home_selection: bool,
    /// Try a single cross-call proposal when it covers the entire leaf batch.
    pub enable_placement_consolidation: bool,
    /// Publish native rewrite summaries after block-local spills have physical homes.
    pub enable_delayed_callee_analysis: bool,
    /// Cost a second placement using proved fixed-local lifetimes in $A0..$A3.
    pub enable_fixed_local_parameter_sharing: bool,
    /// Extend selected parameter placement through one terminal call setup.
    pub enable_parameter_argument_handoff: bool,
    /// Keep source homes in preserved ZP across a qualified ordinary call.
    pub enable_cross_call_home_selection: bool,
    /// Admit multiple supported leaf-call sites in the ordinary-call home batch.
    pub enable_multiple_leaf_call_homes: bool,
    /// Select direct ZP homes per object and per live call.
    pub enable_zp_home_lifetimes: bool,
    /// Extend source-home placement through supported acyclic native calls.
    pub enable_acyclic_call_homes: bool,
    /// Final-layout, same-block record base reuse with exact exit state repair.
    pub enable_record_base_reuse: bool,
    /// Admit indirect field writes only with complete disjoint destination proofs.
    pub enable_record_base_writes: bool,
    /// Trace parameter bytes after complete explicit same-block assignments.
    pub enable_record_base_parameter_origins: bool,
    pub select_runtime_helpers: bool,
    #[doc(hidden)]
    pub select_widening_byte_multiply: bool,
    /// Internal replay policy. Set only for a checked group of byte products.
    #[doc(hidden)]
    pub byte_product_shift: Option<u8>,
    /// Cost word products whose byte operands were explicitly zero-extended.
    pub enable_widened_byte_products: bool,
    /// Compare a single shared shift/add helper with the generic winner.
    pub enable_constant_byte_products: bool,
    /// Compare one grouped expansion with the selected linked multiplier.
    pub enable_inline_byte_products: bool,
    /// Compare one size-neutral loop order with the selected linked image.
    pub enable_loop_layout: bool,
    /// Also shorten carry-proven jumps under balanced and speed at equal cycle cost.
    pub enable_same_page_carry_branches: bool,
    pub enable_peepholes: bool,
    /// Feed captured BYTE comparisons from A, with final code/home/image costing.
    pub enable_captured_byte_comparisons: bool,
    /// Retain captured argument lanes through proven direct call preparation.
    pub enable_argument_staging_reduction: bool,
    /// Retain stored bytes in X through qualified direct argument setup.
    pub enable_argument_x_forwarding: bool,
    /// Admit byte-immediate AND/OR/XOR in retained-store argument setup gaps.
    pub enable_argument_x_bitwise_forwarding: bool,
    /// Permit N/Z-only callee entry proofs in late argument X forwarding.
    pub enable_precise_callee_entry_flags: bool,
    /// Fuse a proven fixed-pair pointer-plus-indirect-byte increment.
    pub enable_pointer_byte_plus_one_fusion: bool,
    /// Share original pointer loads with its following captured increment.
    pub enable_pointer_load_sharing: bool,
    /// Share an ordinary word across two proven-disjoint direct destinations.
    pub enable_word_load_sharing: bool,
    /// Merge two private constant stores after counter and pointer selection.
    pub enable_branchless_constant_selection: bool,
    /// Cost a single group of placed argument captures.
    pub enable_sargs_specialization: bool,
    /// Permit register stores to the final parameter slots.
    pub enable_direct_sargs: bool,
    /// Permit a staged descending copy without a loop.
    pub enable_unrolled_sargs: bool,
    /// Use a byte column in Y after a complete word displacement.
    pub enable_row_address: bool,
    /// Substitute bounded, private row products in the same transaction.
    pub enable_bounded_rows: bool,
    /// Allow a single shared table per bounded word stride.
    pub enable_row_tables: bool,
    /// Lower proven comparison trees to shared byte values and returns.
    pub enable_boolean_returns: bool,
    /// Terminal, frame-preserving private-store cleanup with selected-proof replay.
    pub enable_late_private_store_cleanup: bool,
    /// Keep foreign invocation homes distinct from private temporary definitions.
    pub enable_scoped_storage_observation: bool,
    /// Extend terminal cleanup to proved-dead byte loads and native register moves.
    pub enable_late_dead_register_cleanup: bool,
    /// Expose fixed-pair arithmetic and reuse register values in terminal cleanup.
    pub enable_late_register_reuse: bool,
    /// Reuse short-lived A/Y results of indexed operations after home selection.
    pub enable_register_value_reuse: bool,
    /// Keep incoming X/Y through branches that dispatch to direct tail calls.
    pub enable_branching_tail_call_forwarding: bool,
    /// Use available incoming bytes in full-pointer index calculations.
    pub enable_direct_parameter_byte_consumption: bool,
    /// Experimental declaration pruning with fixed source storage and guarded private movement.
    pub enable_late_spill_pruning: bool,
    /// Replace proven small constant fill loops with direct byte stores.
    pub enable_tiny_constant_fills: bool,
    /// Forward captured bytes into small copies, subject to final size costing.
    pub enable_copy_value_forwarding: bool,
    /// Forward direct byte copies from available registers after materialization.
    pub enable_register_copy_forwarding: bool,
    /// Retain complete resident bases through physically audited direct calls.
    pub enable_pointer_call_retention: bool,
    /// Derive context-specific write footprints for inspectable bounded machine calls.
    pub enable_bounded_call_pointer_retention: bool,
    /// Consume verified NIR word ranges in final copy/retention transactions.
    pub enable_checked_range_pointer_retention: bool,
    /// Extend retention to CFG edges and invariant loops.
    pub enable_pointer_loop_retention: bool,
    /// Allow ordinary byte copies through resident pairs with a shared Y.
    pub enable_native_indexed_copy: bool,
    /// Promote auditable changing local pointer homes into existing pairs.
    pub enable_pointer_promotion: bool,
    pub enable_constructor_store_elision: bool,
    pub enable_constructor_home_elision: bool,
    /// Delay private payload loads into proven disjoint constructor result stores.
    pub enable_constructor_payload_forwarding: bool,
    /// Forward ordered scalar argument captures, with independent store proofs.
    pub enable_argument_capture_forwarding: bool,
    /// Forward scalar pattern bindings and remove proven unobservable homes.
    pub enable_pattern_binding_forwarding: bool,
    /// Elide unread scalar captures across bounded, exact direct-callee effects.
    pub enable_scalar_capture_call_elision: bool,
    /// Remove unread capture stores using bounded pointer and non-escape proofs.
    pub enable_scalar_capture_pointer_elision: bool,
    pub enable_word_inc_update: bool,
    pub enable_direct_byte_word_update: bool,
    /// Commit final bytewise word results without a private round trip.
    pub enable_direct_word_results: bool,
    /// Allow bounded code growth for exact small counted loops. The selector
    /// retains its own trip-count and growth limits; this is intentionally
    /// enabled only by the optimized configuration.
    pub enable_small_loop_unrolling: bool,
    /// Inline eligible scalar routines only after materialization proves bounded
    /// growth and a conservative cycle saving in the expanded caller.
    pub enable_small_leaf_inlining: bool,
    /// Complete address values and proven same-block source-pointer forwarding.
    pub enable_address_values: bool,
    /// Select indexed address values only after final code/home and image costing.
    pub enable_indexed_address_values: bool,
    /// Defer proven argument snapshots across pure predicates, with final costing.
    pub enable_call_predicate_arguments: bool,
    /// Carry an exclusive normalized Boolean into its proven fixed ABI home.
    /// Requires argument snapshot selection and its final cost/placement gate.
    pub enable_call_predicate_abi: bool,
    /// Retain two proven loop bases, guarded by final code/home/placement cost.
    pub enable_comparison_loop_pointers: bool,
    /// Share one unsigned comparison across continuation and mismatch ordering.
    pub enable_comparison_loop_fusion: bool,
    /// Carry bounded private comparison induction in Y.
    pub enable_comparison_loop_y: bool,
    /// Select native right shifts and widened left shifts on private scratch.
    pub enable_private_memory_shifts: bool,
    /// Remove pure register bitwise work only when its result and N/Z are dead.
    pub enable_dead_register_arithmetic: bool,
    /// Move pure header arithmetic from stable captures to a proven preheader.
    pub enable_captured_bound_motion: bool,
    pub peephole_report: MirPeepholeReportMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MirPeepholeReportMode {
    Off,
    Aggregate,
    PerRoutine,
    Sites,
}

impl Default for Mir6502Config {
    fn default() -> Self {
        Self {
            optimization_goal: Default::default(),
            enable_checked_results: false,
            enable_address_outlining: false,
            initial_error_handler_exits: false,
            default_error_vector: false,
            integer_card_output: false,
            enable_parameter_home_selection: false,
            enable_placement_consolidation: false,
            enable_delayed_callee_analysis: false,
            enable_fixed_local_parameter_sharing: false,
            enable_parameter_argument_handoff: false,
            enable_cross_call_home_selection: false,
            enable_multiple_leaf_call_homes: false,
            enable_zp_home_lifetimes: false,
            enable_acyclic_call_homes: false,
            enable_record_base_reuse: false,
            enable_record_base_writes: false,
            enable_record_base_parameter_origins: false,
            select_runtime_helpers: true,
            select_widening_byte_multiply: false,
            byte_product_shift: None,
            enable_widened_byte_products: false,
            enable_constant_byte_products: false,
            enable_inline_byte_products: false,
            enable_loop_layout: false,
            enable_same_page_carry_branches: false,
            enable_peepholes: true,
            enable_captured_byte_comparisons: false,
            enable_argument_staging_reduction: false,
            enable_argument_x_forwarding: false,
            enable_argument_x_bitwise_forwarding: false,
            enable_precise_callee_entry_flags: false,
            enable_pointer_byte_plus_one_fusion: false,
            enable_pointer_load_sharing: false,
            enable_word_load_sharing: false,
            enable_branchless_constant_selection: false,
            enable_sargs_specialization: false,
            enable_direct_sargs: false,
            enable_unrolled_sargs: false,
            enable_row_address: false,
            enable_bounded_rows: false,
            enable_row_tables: false,
            enable_boolean_returns: false,
            enable_late_private_store_cleanup: false,
            enable_scoped_storage_observation: false,
            enable_late_dead_register_cleanup: false,
            enable_late_register_reuse: false,
            enable_register_value_reuse: false,
            enable_branching_tail_call_forwarding: false,
            enable_direct_parameter_byte_consumption: false,
            enable_late_spill_pruning: false,
            enable_tiny_constant_fills: true,
            enable_copy_value_forwarding: true,
            enable_register_copy_forwarding: false,
            enable_pointer_call_retention: false,
            enable_bounded_call_pointer_retention: false,
            enable_checked_range_pointer_retention: false,
            enable_pointer_loop_retention: false,
            enable_native_indexed_copy: false,
            enable_pointer_promotion: false,
            enable_constructor_store_elision: true,
            enable_constructor_home_elision: true,
            enable_constructor_payload_forwarding: true,
            enable_argument_capture_forwarding: true,
            enable_pattern_binding_forwarding: true,
            enable_scalar_capture_call_elision: true,
            enable_scalar_capture_pointer_elision: true,
            enable_word_inc_update: true,
            enable_direct_byte_word_update: false,
            enable_direct_word_results: false,
            enable_small_loop_unrolling: false,
            enable_small_leaf_inlining: false,
            enable_address_values: false,
            enable_indexed_address_values: false,
            enable_call_predicate_arguments: false,
            enable_call_predicate_abi: false,
            enable_comparison_loop_pointers: false,
            enable_comparison_loop_fusion: false,
            enable_comparison_loop_y: false,
            enable_private_memory_shifts: false,
            enable_dead_register_arithmetic: false,
            enable_captured_bound_motion: false,
            peephole_report: MirPeepholeReportMode::Off,
        }
    }
}

impl Mir6502Config {
    pub fn optimized() -> Self {
        Self {
            enable_checked_results: true,
            enable_row_address: true,
            enable_sargs_specialization: true,
            enable_direct_sargs: true,
            enable_unrolled_sargs: true,
            enable_bounded_rows: true,
            enable_row_tables: true,
            enable_parameter_home_selection: true,
            enable_widened_byte_products: true,
            enable_constant_byte_products: true,
            enable_inline_byte_products: true,
            enable_loop_layout: true,
            enable_same_page_carry_branches: true,
            enable_address_outlining: true,
            enable_placement_consolidation: true,
            enable_delayed_callee_analysis: true,
            enable_fixed_local_parameter_sharing: false,
            enable_parameter_argument_handoff: true,
            enable_cross_call_home_selection: true,
            enable_multiple_leaf_call_homes: true,
            enable_zp_home_lifetimes: true,
            enable_acyclic_call_homes: true,
            enable_captured_byte_comparisons: true,
            enable_argument_staging_reduction: true,
            enable_argument_x_forwarding: true,
            enable_argument_x_bitwise_forwarding: true,
            enable_precise_callee_entry_flags: true,
            enable_pointer_byte_plus_one_fusion: true,
            enable_pointer_load_sharing: true,
            enable_word_load_sharing: true,
            enable_branchless_constant_selection: true,
            enable_boolean_returns: true,
            enable_late_private_store_cleanup: true,
            enable_scoped_storage_observation: true,
            enable_late_dead_register_cleanup: true,
            enable_late_register_reuse: true,
            enable_register_value_reuse: true,
            enable_branching_tail_call_forwarding: true,
            enable_direct_parameter_byte_consumption: true,
            enable_late_spill_pruning: false,
            enable_record_base_reuse: true,
            enable_register_copy_forwarding: true,
            enable_pointer_call_retention: true,
            enable_bounded_call_pointer_retention: true,
            enable_pointer_loop_retention: true,
            enable_native_indexed_copy: true,
            enable_pointer_promotion: true,
            enable_record_base_writes: true,
            enable_record_base_parameter_origins: true,
            enable_word_inc_update: true,
            enable_direct_byte_word_update: true,
            enable_direct_word_results: true,
            enable_small_loop_unrolling: true,
            enable_small_leaf_inlining: true,
            enable_address_values: true,
            enable_indexed_address_values: true,
            enable_call_predicate_arguments: true,
            enable_call_predicate_abi: true,
            enable_comparison_loop_pointers: true,
            enable_comparison_loop_fusion: true,
            enable_comparison_loop_y: true,
            enable_private_memory_shifts: true,
            enable_dead_register_arithmetic: true,
            enable_captured_bound_motion: true,
            enable_checked_range_pointer_retention: true,
            ..Self::default()
        }
    }
}

impl Mir6502Config {
    pub(super) fn delay_callee_analysis(&self) -> bool {
        self.enable_peepholes && self.enable_delayed_callee_analysis
    }

    pub(super) fn acyclic_call_homes_enabled(&self) -> bool {
        self.enable_acyclic_call_homes && self.enable_peepholes
            && self.enable_parameter_home_selection && self.enable_cross_call_home_selection
            && self.enable_zp_home_lifetimes
    }
}

#[cfg(test)]
#[test]
fn goal_does_not_change_pass_switches() {
    use crate::codegen::CodegenProfile;
    use crate::compiler::{OptimizationGoal, mir6502_config};
    for (profile, mut expected) in [
        (CodegenProfile::Compat, Mir6502Config::default()),
        (CodegenProfile::Modern, Mir6502Config::optimized()),
    ] {
        assert_eq!(expected.optimization_goal, OptimizationGoal::Balanced);
        expected.default_error_vector = true;
        expected.initial_error_handler_exits = true;
        expected.integer_card_output = true;
        for goal in [OptimizationGoal::Size, OptimizationGoal::Speed, OptimizationGoal::Balanced] {
            expected.optimization_goal = goal;
            assert_eq!(mir6502_config(profile, (true, true), true, goal), expected);
        }
    }
}
