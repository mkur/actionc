# Documentation Index

This directory is for current documentation. Historical implementation plans and
old investigation notes live under `archive/` so they can be searched without
crowding the active reference set.

## Start Here

- [../USAGE.md](../USAGE.md) - command-line reference for `actionc` and the run
  helper.
- [ACTIONC_RUN.md](ACTIONC_RUN.md) - cross-platform `actionc-run` usage,
  emulator discovery, and artifact lifetime.
- [Modules tutorial](tutorials/MODULES.md) - step-by-step introduction to
  project modules, imports, embedded Atari interfaces, and runtime selection.
- [ATARI_SIO_LIBRARY_DESIGN.md](ATARI_SIO_LIBRARY_DESIGN.md) - FujiNet-focused
  SIO library design with device constants, variant results, convenient network
  calls and optional buffering.
- [Native REAL tutorial](tutorials/REAL.md) - practical introduction to REAL
  arithmetic, conversions, storage, math, and I/O.
- [CODEGEN_PROFILES.md](CODEGEN_PROFILES.md) - user-facing profile/backend
  naming and policy.
- [ACTION_STORAGE_LAYOUT.md](ACTION_STORAGE_LAYOUT.md) - Action! storage layout
  and compatibility notes.
- [SEMANTIC_INVARIANTS.md](SEMANTIC_INVARIANTS.md) - semantic rules the compiler
  should preserve.
- [NIR_TARGET_SHAPE.md](NIR_TARGET_SHAPE.md) - target NIR contract.
- [FIXED_MULTIDIMENSIONAL_ARRAYS_IMPLEMENTATION_PLAN.md](FIXED_MULTIDIMENSIONAL_ARRAYS_IMPLEMENTATION_PLAN.md)
  - proposed fixed shapes, row-major indexing, shared lowering and matrix1/DCT
    acceptance on both 6502 backends and MIR68K.
- [NIR_TARGET_INDEPENDENCE_IMPLEMENTATION_PLAN.md](NIR_TARGET_INDEPENDENCE_IMPLEMENTATION_PLAN.md)
  - completed sliced migration making NIR consumable by independent 6502,
  65816, and 68k backends while separating compatibility and native layouts.
- [NATIVE_ROUTINE_ABI_AND_AUTOMATIC_STORAGE_IMPLEMENTATION_PLAN.md](NATIVE_ROUTINE_ABI_AND_AUTOMATIC_STORAGE_IMPLEMENTATION_PLAN.md)
  - completed follow-on for reentrant native calls and invocation-scoped local
  storage while preserving the classic Atari routine ABI.
- [MIR65816_EXEC_READINESS_REQUIREMENTS.md](MIR65816_EXEC_READINESS_REQUIREMENTS.md)
  - compiler contracts and executable acceptance gates required before starting
    standalone Exec implementation in native Action! on the 65816.
- [MIR65816_EXEC_ACCEPTANCE.md](MIR65816_EXEC_ACCEPTANCE.md)
  - G1–G6 emulator evidence for the initial Exec subset, reproduction commands,
    supported operations, stack limits and remaining board validation.
- [MIR65816_EXEC_READINESS_REVIEW.md](MIR65816_EXEC_READINESS_REVIEW.md)
  - baseline audit, lowering corrections, physical ABI decisions and proposed
    implementation sequence for reaching the Exec readiness gates.
- [MIR65816_LOWERING_CONTRACT.md](MIR65816_LOWERING_CONTRACT.md)
  - preserved signedness, data identities, initialization, alignment and relocation
    byte selection in both native 65816 models, with regression coverage.
- [MIR65816_PHYSICAL_ABI_V2.md](MIR65816_PHYSICAL_ABI_V2.md)
  - Specifies the native far-call ABI, aligned stack arguments, A/X results,
    direct-page ownership, interrupt frames and first-task construction, with
    machine-readable constants and verified layout plans. Initial Exec subset
    emission and context qualification are complete.
- [MIR65816_EMISSION_CONTRACT.md](MIR65816_EMISSION_CONTRACT.md)
  - Native scalar emission, freestanding image/assembly interfaces, checked
    allocation, execution evidence and the initial driver's supported subset.
- [MIR65816_EXEC_COMPILER_ROADMAP.md](MIR65816_EXEC_COMPILER_ROADMAP.md)
  - Exec816 priorities for record and memory code quality, routine-wide value
    placement, calls, application footprint, performance and qualification.
- [MIR65816_RECORD_VALUE_PLACEMENT_PLAN.md](MIR65816_RECORD_VALUE_PLACEMENT_PLAN.md)
  - Joint plan for record operations and value placement across complete routines,
    with analysis/resource foundations and staged Exec816 qualification.
- [Record/value placement stage-0 scorecard](benchmarks/65816-record-placement-stage0/README.md)
  - Frozen Exec816/compiler inputs, size/traffic/cycle/build-cost baselines,
    numerical gates and explicit hosted qualification gaps.
- [MIR65816_LOGICAL_ANALYSIS.md](MIR65816_LOGICAL_ANALYSIS.md)
  - Immutable logical value/storage facts and generation-checked query ownership.
- [MIR65816_PLACEMENT_CONTRACT.md](MIR65816_PLACEMENT_CONTRACT.md)
  - Common ownership of operation resources and current value placement, checked
    against logical uses, allocation, selected effects and replay.
- [Record/value placement stage-1 scorecard](benchmarks/65816-record-placement-stage1/README.md)
  - Qualified logical analysis, unchanged Exec816 artifacts/native costs and
    paired compiler time/memory gates.
- [Record/value placement stage-2 scorecard](benchmarks/65816-record-placement-stage2/README.md)
  - Common resource/placement verification, unchanged artifacts/native costs and
    paired compiler time/memory gates.
- [Record/value placement stage-3 scorecard](benchmarks/65816-record-placement-stage3/README.md)
  - Mixed block-local record consumers, measured code/traffic savings, exact
    external accesses, native qualification and paired compiler-cost evidence.
- [Record/value placement stage-4 scorecard](benchmarks/65816-record-placement-stage4/README.md)
  - Verified acyclic entry contracts and simultaneous mixed transfers, incremental
    Exec816 benefits, exact external accesses and compiler-cost evidence.
- [Record/value placement stage-5 scorecard](benchmarks/65816-record-placement-stage5/README.md)
  - Fixed-point loop residence and invocation-backed call segments, native
    cycle/traffic savings and compiler-cost evidence.
- [Record/value placement stage-6 scorecard](benchmarks/65816-record-placement-stage6/README.md)
  - Integrated indexed and aggregate resource windows, incremental Exec benefits,
    exact native transfer protocols and compiler-cost evidence.
- [Record/value placement stage-7 scorecard](benchmarks/65816-record-placement-stage7/README.md)
  - Integrated backend and hosted artifact qualification, frozen final gates,
    fixture dispositions and remaining development priorities.
- [MIR65816_STATE_TRACKER_DESIGN.md](MIR65816_STATE_TRACKER_DESIGN.md)
  - Instruction-aware native state tracking based on the 6502 emitter:
    register/flag/width facts, memory ownership, barriers and staged integration.
- [MIR65816_STATE_TRACKER_IMPLEMENTATION_PLAN.md](MIR65816_STATE_TRACKER_IMPLEMENTATION_PLAN.md)
  - Completed first state-tracker slice: typed emission, checked mode/stack contracts,
    unchanged forwarding policy and byte-identical qualification.
- [MIR65816_STATE_TRACKER.md](MIR65816_STATE_TRACKER.md)
  - Qualified tracker integration: identical code and measurements, independent
    register/flag/home traces, preserved interrupts, relocation and stack guards.
- [MIR65816_CODE_QUALITY_PLAN.md](MIR65816_CODE_QUALITY_PLAN.md)
  - Measured native code-quality roadmap, completed optimizations and remaining
    copy and register-allocation work.
- [MIR65816_CONTROL_FLOW_IMPLEMENTATION_PLAN.md](MIR65816_CONTROL_FLOW_IMPLEMENTATION_PLAN.md)
  - Completed slices 3a–3c: checked MIR-entry width omission, adjacent-block
    fallthrough and bounded short branches, with independent qualification gates.
- [MIR65816_CONTROL_FLOW.md](MIR65816_CONTROL_FLOW.md)
  - Qualified width/control-flow results, exact instruction deltas, relocation
    proofs and the current native code-quality baseline.
- [MIR65816_COPY_INVENTORY.md](MIR65816_COPY_INVENTORY.md)
  - Remaining edge-copy sites, physical dependencies, measured execution counts,
    unused staging reservations and bounded selective-staging forecasts.
- [MIR65816_ACYCLIC_EDGES.md](MIR65816_ACYCLIC_EDGES.md)
  - Qualified direct acyclic word-copy scheduling, final A/N/Z preservation,
    cyclic fallback and exact instruction/traffic deltas.
- [MIR65816_IMPLEMENTATION_PLAN.md](MIR65816_IMPLEMENTATION_PLAN.md)
  - Tracks separately committed ABI, frame, emission and context-qualification
    slices with explicit completion checks.
- [MIR65816_POINTER_ALLOCATION_PLAN.md](MIR65816_POINTER_ALLOCATION_PLAN.md)
  - Plans native pointer promotion and bounded direct-page allocation, including
    scratch ownership, physical-location maps and execution/code-size checks.
- [MIR65816_CPU_EXECUTION_CHECKPOINT.md](MIR65816_CPU_EXECUTION_CHECKPOINT.md)
  - X65 C qualification, safe Rust port, VM integration, Altirra cross-check,
    status-timing corrections, and remaining CPU/hardware scope.
- [65816 CPU test drive](../tools/vm65816-runtime-tests/README.md)
  - pinned jgenesis core, executable CPU qualification and confirmed NMI/reset
    limitations of that earlier CPU experiment.
- [MIR68K_EXECUTION_CONTRACT.md](MIR68K_EXECUTION_CONTRACT.md)
  - stable storage and control-flow facts, native ABI metadata, and verifier guarantees.
- [MIR68K_AMIGA_EXECUTABLE_IMPLEMENTATION_PLAN.md](MIR68K_AMIGA_EXECUTABLE_IMPLEMENTATION_PLAN.md)
  - implemented runtime adapters, relocatable HUNK output, Shell startup and
    console I/O; the AmigaOS 3.1 smoke run passed in vAmiga.
- [AMIGA.md](AMIGA.md)
  - experimental Amiga CLI, supported calls, examples and reproducible vAmiga smoke procedure.
- [MIR68K_INTEGER_COMPLETION_PLAN.md](MIR68K_INTEGER_COMPLETION_PLAN.md)
  - multiplication, division/remainder, native faults and portable benchmark acceptance.
- [MIR68K_CODE_QUALITY_PLAN.md](MIR68K_CODE_QUALITY_PLAN.md)
  - native DCT/ADPCM acceptance, measured baselines, temporary forwarding,
    compact instruction selection and checked branch relaxation.
- [MIR68K_C_COMPARISON.md](MIR68K_C_COMPARISON.md)
  - equivalent MC68000 GCC benchmarks, shared r68k validation and measured
    priorities for alignment, register allocation and control flow.
- [MIR68K_OPTIMIZATION_IMPLEMENTATION_PLAN.md](MIR68K_OPTIMIZATION_IMPLEMENTATION_PLAN.md)
  - proposed slices for proven pointer alignment, direct comparison branches,
    native scalar promotion and bounded register allocation across blocks.
- [MIR68K_MINIMAL_EXECUTION_PLAN.md](MIR68K_MINIMAL_EXECUTION_PLAN.md)
  - completed minimal path from verified NIR to MC68000 code, an r68k
  execution harness, symbol-based test access and insertion-sort acceptance.
- [NATIVE_TYPE_SURFACE_IMPLEMENTATION_PLAN.md](NATIVE_TYPE_SURFACE_IMPLEMENTATION_PLAN.md)
  - completed sliced implementation of 32-bit integers, general function
  results, typed callable pointers, and target-sized address and size values.
- [NIR_ATARI_BASELINES.md](NIR_ATARI_BASELINES.md) - byte-exact Atari object
  guardrails for the target-independence migration.
- [NIR_QUALITY_IMPLEMENTATION_PLAN.md](NIR_QUALITY_IMPLEMENTATION_PLAN.md) -
  active plan for storage-to-value promotion and routine-wide NIR quality.
- [NIR_KNOWN_CONSTRUCTOR_TAG_PROPAGATION_PLAN.md](NIR_KNOWN_CONSTRUCTOR_TAG_PROPAGATION_PLAN.md)
  - proposed bounded U8 subregion propagation to fold known-constructor CASE
    dispatch through verified NIR, with CFG, snapshot and effect safety gates.
- [PRIVATE_AGGREGATE_FORWARDING_IMPLEMENTATION_PLAN.md](PRIVATE_AGGREGATE_FORWARDING_IMPLEMENTATION_PLAN.md)
  - shared plan for eliminating private record, union and variant staging while
  preserving value snapshots, effects and aggregate ABI boundaries.
- [PRIVATE_AGGREGATE_FORWARDING_BASELINE.md](PRIVATE_AGGREGATE_FORWARDING_BASELINE.md)
  - shared NIR/VM corpus, logical versus ABI-expanded copy counts and initial
  read-only aggregate storage proofs.
- [PRIVATE_AGGREGATE_FRESH_INITIALIZATION.md](PRIVATE_AGGREGATE_FRESH_INITIALIZATION.md)
  - slice 2 direct fresh initialization, conservative fallbacks, regression
  coverage and before/after code-size and VM-cycle measurements.
- [PRIVATE_AGGREGATE_BOUNDED_FORWARDING.md](PRIVATE_AGGREGATE_BOUNDED_FORWARDING.md)
  - slice 3 same-block snapshot proofs, complete reference accounting, retained
  mutation/ABI boundaries and four-target NIR/Atari VM measurements.
- [COMPILER_API_IMPLEMENTATION_NOTE.md](COMPILER_API_IMPLEMENTATION_NOTE.md) -
  plan for a reusable, side-effect-free file compilation API shared by
  `actionc` and `actionc-run`.
- [EMULATOR_ADAPTERS_IMPLEMENTATION_NOTE.md](EMULATOR_ADAPTERS_IMPLEMENTATION_NOTE.md)
  - sliced plan for the Atari800 and Altirra adapters used by `actionc-run`.
- [INLINE_ASSEMBLER_IMPLEMENTATION_PLAN.md](INLINE_ASSEMBLER_IMPLEMENTATION_PLAN.md)
  - sliced plan for an integrated, MADS-style 6502 inline assembler with stable
    Action! object references and shared compiler effects.
- [MADS_COMPATIBLE_LISTING_IMPLEMENTATION_PLAN.md](MADS_COMPATIBLE_LISTING_IMPLEMENTATION_PLAN.md)
  - completed first-stage implementation note for byte-preserving MADS
    assembly listings.
- [REORIGINABLE_MADS_LISTING_IMPLEMENTATION_PLAN.md](REORIGINABLE_MADS_LISTING_IMPLEMENTATION_PLAN.md)
  - completed follow-up for re-origining generated listings by changing one
    origin definition.
- [MIR6502_PSEUDO_MACHINE_CONTRACT.md](MIR6502_PSEUDO_MACHINE_CONTRACT.md) -
  MIR6502 contract and verifier shape.
- [MIR6502 release quality assessment](benchmarks/6502-release-quality/README.md)
  - freeze recommendation, 62 cases across three optimization goals,
    linked code, native comparisons and remaining risks.
- [MIR6502 code generation priorities](MIR6502_CODEGEN_PRIORITIES.md)
  - ranked post-release work, the backlog and the disposition of earlier
    recommendations.
- [MIR6502 release audit and consolidation plan](MIR6502_RELEASE_AUDIT_AND_CONSOLIDATION_PLAN.md)
  - frozen inputs, measurements and the remaining documentation cleanup.
- [MIR6502 optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md)
  - size, balanced and speed policies for inlining and sharing
    repeated address calculations on both Atari runtimes.
- [MIR6502 optimization goals implementation plan](MIR6502_OPTIMIZATION_GOALS_IMPLEMENTATION_PLAN.md)
  - eight slices covering inlining, the compiler and runner options,
    shared address calculations and qualification on both Atari runtimes.
- [MIR6502 optimization goal results](benchmarks/6502-optimization-goals/README.md)
  - 32 linked images, TN directory and copy workloads, cycle tests at
    two origins and the extra compiler work for speed builds.
- [MIR6502 stack checks for address outlining](MIR6502_OUTLINE_STACK_IMPLEMENTATION_PLAN.md)
  - four implementation slices based on the [TN stack audit](benchmarks/6502-outline-stack/README.md),
    covering observable commands, later calls and stack limits on both runtimes.
- [MIR6502 generalized code outlining and tail merging](MIR6502_GENERALIZED_OUTLINING_DESIGN.md)
  - proposed `-Os` sharing of common endings and repeated instruction sequences,
    with separate stack proofs for leaves and final direct calls.
- [MIR6502 generalized outlining implementation plan](MIR6502_GENERALIZED_OUTLINING_IMPLEMENTATION_PLAN.md)
  - eight slices covering typed matches, shared exits, two helper forms
    and one linked decision on both Atari runtimes.
- [MIR6502 local branch destination sharing](MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md)
  - `-Os` reuse of nearby jumps in single-condition terminators,
    including branches with a jump on each arm. The [release results](benchmarks/6502-branch-destinations/release/README.md)
    cover 58 jump deletions and the effect on loop layout.
- [MIR6502 branch destination sharing implementation plan](MIR6502_BRANCH_DESTINATION_SHARING_IMPLEMENTATION_PLAN.md)
  - six slices covering jump selection, emission, linked verification,
    loop rotation and qualification across 62 Atari images.
- [MIR6502 byte loop endings and displaced indices](MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md)
  - proposed size optimizations for comparisons against one, short branches
    and byte offsets in Y, with a [joint audit across 62 Atari images](benchmarks/6502-loop-ends-and-offsets/README.md).
- [MIR6502 byte loop endings and displaced indices implementation plan](MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_IMPLEMENTATION_PLAN.md)
  - seven slices covering late cleanup, carry proofs, grouped branch selection,
    loop rotation and release checks on both runtimes.
- [MIR6502 indirect byte stores with the destination index in Y](MIR6502_INDIRECT_BYTE_STORES_DESIGN.md)
  - `STA (zp),Y` for indexed copies and scalar stores, with
    [release measurements for TN, QR_1D and REAL](benchmarks/6502-displaced-stores/release/README.md).
- [MIR6502 indirect byte stores implementation plan](MIR6502_INDIRECT_BYTE_STORES_IMPLEMENTATION_PLAN.md)
  - eight slices covering pointer origins, scratch lifetime, scalar and
    indexed sources, layout replay and qualification on both runtimes.
- [Toolkit SORT code generation audit](benchmarks/6502-sort/README.md)
  - measured effects of register forwarding, zero-page placement and
    selecting the element type in both demos on both Atari runtimes.
- [MIR6502 bounded row address implementation plan](MIR6502_ROW_ADDRESS_IMPLEMENTATION_PLAN.md)
  - use Y for the column and choose between the original product,
    inline arithmetic and shared tables. See the [compiler measurements](benchmarks/6502-row-products/compiler.md).
- [MIR6502 register-resident loop counters](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md)
  - implemented X and Y selection for byte loops, with separate pointer
    safety checks and measurements against Mad Pascal.
- [MIR6502 loop counter implementation plan](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_IMPLEMENTATION_PLAN.md)
  - six slices covering rotated byte loops, X and Y selection, direct
    pointer use and checks in Lander, Boing, Plasma and Unlimited Bobs.
- [MIR6502 loop layout with the entry test preserved](MIR6502_LOOP_LAYOUT_DESIGN.md)
  - move the jump to loop entry and check branch costs at the linked
    address. The [loop audit](benchmarks/6502-loop-layout/README.md)
    compares BSORT and both sieves with Oscar64 and Mad Pascal.
- [MIR6502 loop layout implementation plan](MIR6502_LOOP_LAYOUT_IMPLEMENTATION_PLAN.md)
  - seven slices covering linked layout evidence, candidate selection,
    one grouped trial, rollback and qualification on both runtimes.
- [MIR6502 register-value reuse](MIR6502_REGISTER_VALUE_REUSE_DESIGN.md)
  - reuse A after an indexed compare or paged address setup and use Y
    for a proved low-byte reload, with linked cycle measurements.
- [MIR6502 register-value reuse implementation plan](MIR6502_REGISTER_VALUE_REUSE_IMPLEMENTATION_PLAN.md)
  - eight slices covering the three reuse rules, guarded memory accesses,
    placement replay and [linked qualification on both runtimes](benchmarks/6502-register-value-reuse/README.md).
- [MIR6502 fused-compare reference repair](MIR6502_FUSED_COMPARE_REPAIR_IMPLEMENTATION_PLAN.md)
  - keep compare references current through operation removal and loop
    splitting and verify which instruction supplies the branch flag.
- [MIR6502 direct word-result store audit](benchmarks/6502-word-results/README.md)
  - identify live temporary bytes and measure direct stores after arithmetic,
    shifts and bitwise operations across 30 Atari images.
- [MIR6502 direct word-result implementation plan](MIR6502_DIRECT_WORD_RESULTS_IMPLEMENTATION_PLAN.md)
  - forward dead staged word results with one shared proof for arithmetic,
    bitwise operations and doubling.
- [MIR6502 indexed masked byte updates with X and Y](MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md)
  - direct table operands, a second counter across rows and scratch
    preservation, with [generated PAL and NTSC results](benchmarks/6502-loop-counters/README.md#generated-results).
- [MIR6502 indexed masked byte updates implementation plan](MIR6502_INDEXED_MASKED_UPDATES_IMPLEMENTATION_PLAN.md)
  - seven slices covering guarded memory accesses, direct AND/ORA,
    X across rows, scratch writes and verification of generated code.
- [MIR6502 branchless conditional constant selection plan](MIR6502_BRANCHLESS_CONSTANT_SELECTION_IMPLEMENTATION_PLAN.md)
  - fold one-bit tests selecting two constant bytes after register
    selection and qualify Plasma's display-list update on PAL and NTSC.
- [MIR6502 Boolean expression lowering plan](MIR6502_BOOLEAN_EXPRESSION_LOWERING_IMPLEMENTATION_PLAN.md)
  - lower pure byte comparisons to shared true and false returns while
    preserving eager evaluation. Includes Mr. Robot size and cycle targets.
- [MIR6502 address generation and reuse](MIR6502_ADDRESS_GENERATION_DESIGN.md)
  - rules for scaling record indices, using resident pointers and
    sharing row calculations safely.
- [MIR6502 direct indexed access through zero-page pointer homes](MIR6502_DIRECT_ZP_POINTER_HOMES_DESIGN.md)
  - removes pointer copies within a block and across one conditional edge.
    [Qualification](benchmarks/6502-direct-zp-qualification/README.md) covers both runtimes.
- [MIR6502 direct zero-page pointer access implementation plan](MIR6502_DIRECT_ZP_POINTER_HOMES_IMPLEMENTATION_PLAN.md)
  - six slices covering stores, scratch definitions, single-block accesses,
    guarded reads and qualification on both Atari runtimes.
- [MIR6502 pointer scratch and native indexed accesses](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)
  - unguarded byte copies for ordinary pointers and protection of
    volatile and explicit hardware accesses. [Boing measurements](benchmarks/6502-pointer-scratch/README.md)
    show how direct indexing and a Y counter reduce the cost of Blit.
- [MIR6502 pointer scratch and native indexed copy implementation plan](MIR6502_POINTER_SCRATCH_OBSERVATION_IMPLEMENTATION_PLAN.md)
  - seven slices covering volatile address tracking, scratch lifetimes,
    direct byte copies and Boing's column counter in Y.
- [MIR6502 address generation implementation plan](MIR6502_ADDRESS_GENERATION_IMPLEMENTATION_PLAN.md)
  - staged record, pointer and row optimizations with per-slice correctness,
    image size and cycle checks.
- [MIR6502 optimization pipeline audit](MIR6502_OPTIMIZATION_PIPELINE_AUDIT.md) -
  implemented phase order, value homes, fact lifetimes, layout authority and
  cleanup coverage, audited on 2026-11-13.
- [MIR6502 fact-contract audit](MIR6502_FACT_CONTRACT_AUDIT_2026-11-16.md) -
  unsafe effect projections, entry/result contract mismatches, physical
  preservation limits and a repair order, with TN and independent probes.
- [MIR6502 fact repair priorities](MIR6502_FACT_REPAIR_PRIORITIES.md) -
  prioritized issues from the audit, design-note requirements and the first
  implementation work.
- [MIR6502 phase tracing implementation plan](MIR6502_PHASE_TRACING_IMPLEMENTATION_PLAN.md) -
  six diagnostic slices for selected/trial history, home decisions, cleanup
  blockers and final emission, with unchanged generated artifacts.
- [MIR6502 phase tracing](MIR6502_PHASE_TRACING.md) - CLI usage, bounded artifacts,
  and evidence interpretation.
- [Phase-tracing qualification and TN findings](benchmarks/6502-phase-tracing/README.md) -
  frozen artifacts, six store histories, and the next cleanup boundary.
- [MIR6502 late store and producer cleanup design](MIR6502_LATE_CLEANUP_DESIGN.md) -
  implemented shared cleanup boundary, preserved frames, layout-dependent proof
  validation and exact-cost acceptance with rollback.
- [MIR6502 late cleanup implementation plan](MIR6502_LATE_CLEANUP_IMPLEMENTATION_PLAN.md) -
  sliced preservation proofs, store-only transaction, executable integration
  and backend qualification.
- [Late-cleanup qualification](benchmarks/6502-late-cleanup/README.md) -
  measured TN/staging savings, preserved homes, runtime checks and compiler work.
- [Late-producer cleanup qualification](benchmarks/6502-late-producers/README.md) -
  producer-only savings, liveness/read-purity controls, runtime oracles and work counts.
- [Late spill-pruning experiment](benchmarks/6502-late-spills/README.md) -
  opt-in allocation guards, measured zero additional TN savings and remaining proof gaps.
- [Core layout dependency census](benchmarks/6502-core-layout-census/README.md) -
  diagnostic observations of core address predicates, applied rewrite rounds and coverage gaps.
- [Ordinary word-result proof](benchmarks/6502-word-result-proof/README.md) -
  typed destination bounds, reduced planning-address dependencies and qualification.
- [Pointer setup proof](benchmarks/6502-pointer-setup-proof/README.md) -
  candidate-level attribution, ordinary-storage bounds and TN pruning reassessment.
- [Concrete spill movement audit](benchmarks/6502-spill-movement/README.md) -
  actual moved storage, selected-candidate evidence and the private-storage ownership gap.
- [INLINE routine implementation plan](INLINE_IMPLEMENTATION_PLAN.md) -
  declaration modifier, typed preference propagation, wider scalar
  inlining and Q4.12 wrapper rollout in six slices.
- [MIR6502_REWRITE_WORKFLOW_PLAN.md](MIR6502_REWRITE_WORKFLOW_PLAN.md) -
  implementation plan for routine-aware analyses and transactional MIR6502
  rewrites.
- [MIR6502_GENERAL_CODEGEN_OPTIMIZATION_PLAN.md](MIR6502_GENERAL_CODEGEN_OPTIMIZATION_PLAN.md)
  - active general plan for counted loops, register facts, and direct value
  consumers.
- [TN 6502 code-generation review (2026-11-13)](TN_6502_CODEGEN_REVIEW_2026-11-13.md)
  - source-referenced review of the supplied cartridge listing, covering pointer
    residency, dead spills, redundant loads, and arithmetic/addressing opportunities.
- [TN 6502 code-generation review (2026-11-10)](TN_6502_CODEGEN_REVIEW_2026-11-10.md)
  - static review of a supplied TN assembly listing, with concrete size/cycle
    improvements, optimization preconditions, and separate correctness observations.
- [TN C translation and Oscar64 comparison plan](TN_C_OSCAR64_TRANSLATION_PLAN.md)
  - staged faithful C port, Atari runtime and ABI qualification, shared behavior
    checks, and measured code-generation comparison.
- [Mr. Robot in modern Action!](MR_ROBOT_DESIGN.md) - Atari sample design,
  compatibility with the 22 built-in rooms, movement checks and rendering.
- [Mr. Robot implementation plan](MR_ROBOT_IMPLEMENTATION_PLAN.md) -
  practice room, playable room 1, remaining mechanics and 22-room replay checks.
- [Mr. Robot gameplay results](benchmarks/6502-mr-robot-feasibility/RESULTS.md)
  - reference comparisons, PAL deadlines, memory use and known differences.
- [Mr. Robot code generation assessment](benchmarks/6502-mr-robot-codegen/README.md)
  - frame costs, indexed records, constant strides, pointer access and zero-page placement.
- [MIR6502 address generation measurements](benchmarks/6502-address-generation/README.md)
  - incremental savings, whole-call measurements and 22-room PAL replays.
- [MIR6502 pointer retention through calls and loops](MIR6502_POINTER_RETENTION_PLAN.md)
  - design for call preservation, invariant loop bases and changing-pointer
    promotion, with alias and entry-contract requirements.
- [MIR6502 pointer retention implementation](MIR6502_POINTER_RETENTION_IMPLEMENTATION_PLAN.md)
  - implementation slices, qualified subsets, measurements and remaining blockers.
- [MIR6502_COMPARE_BRANCH_FUSION_PLAN.md](MIR6502_COMPARE_BRANCH_FUSION_PLAN.md)
  - implemented comparison-result copy elimination before branch selection, with
  shared use proofs, numeric-result fallbacks, and measured Mandelbrot validation.
- [MIR6502 direct comparisons and flag reuse](MIR6502_DIRECT_COMPARISONS_AND_FLAG_REUSE_PLAN.md)
  - implemented unsigned BYTE comparison selection from indirect loads, preserving
  captured operands and read order while feeding existing carry branches, with
  final cost qualification and measured TN results.
- [MIR6502 argument staging reduction](MIR6502_ARGUMENT_STAGING_DESIGN.md)
  - implemented high-byte forwarding for direct scalar calls, preserving
  captured values, ordered reads and ABI homes, with final physical/cost proofs.
- [MIR6502 argument staging implementation](MIR6502_ARGUMENT_STAGING_IMPLEMENTATION_PLAN.md)
  - four completed slices covering baseline/proofs, bounded scheduling,
  alias/effect qualification and [measured applicability](benchmarks/6502-argument-staging/README.md).
- [MIR6502 pointer byte constant arithmetic](MIR6502_POINTER_BYTE_CONSTANT_ARITHMETIC_PLAN.md)
  - implemented local `+1` fusion with typed machine effects, ordered-read
  proofs and final cost checks; [measured TN savings](benchmarks/6502-pointer-byte-plus-one/README.md)
  are five bytes per image and six cycles per sampled `Strcat` call.
- [MIR6502 pointer load sharing](MIR6502_POINTER_LOAD_SHARING_PLAN.md)
  - implemented reuse during arithmetic and indirect-read setup, with typed
  physical proofs and final costing; [measured results](benchmarks/6502-pointer-load-sharing/README.md)
  save six bytes and eight cycles per admitted site.
- [MIR6502 argument setup A to X forwarding](MIR6502_ARGUMENT_X_FORWARDING_PLAN.md)
  - implemented retained-store forwarding across setup with typed X/N/Z and
  physical proofs; [measured results](benchmarks/6502-argument-x-forwarding/README.md)
  save one or two bytes per site, including four bytes in TN.
- [MIR6502 register forwarding across branching tail calls](MIR6502_BRANCHING_TAIL_CALL_FORWARDING_IMPLEMENTATION_PLAN.md)
  - optimized builds keep X and Y across direct tail dispatch. Both
    [Toolkit SORT demos](benchmarks/6502-branching-tail-calls/README.md)
    save 46 bytes on cartridge and 44 standalone.
- [MIR6502 direct consumption of incoming parameter bytes](MIR6502_DIRECT_PARAMETER_BYTE_CONSUMPTION_IMPLEMENTATION_PLAN.md)
  - optimized indexed address calculations, entry stores and fourth-byte
    copies with [SORT measurements](benchmarks/6502-direct-parameter-bytes/README.md).
- [MIR6502 callee entry flag summaries](MIR6502_CALLEE_ENTRY_FLAG_SUMMARIES_PLAN.md)
  - implemented per-flag incoming requirements, conservative call boundaries
  and final validation against proposed callees; [measured results](benchmarks/6502-callee-entry-flags/README.md)
  save two bytes in the neutral fixture and one additional byte in TNDBG.
- [MIR6502 argument X forwarding through immediate bitwise setup](MIR6502_ARGUMENT_X_BITWISE_PLAN.md)
  - implemented AND/OR/XOR gap admission with retained stores and explicit
  proof policy; [measured results](benchmarks/6502-argument-x-bitwise/README.md)
  save one byte/cycle per admitted site, including `Tag` in both TN variants.
- [Strcat handwritten 6502 comparison](benchmarks/6502-strcat-idiomatic/README.md)
  - measured 113-byte compiler output against a 97-byte version retaining the
  ABI and parameter homes, and a 52-byte private-pointer control; identifies
  carry-input folding, direct capture and Y reuse as local opportunities.
- [MIR6502 bounded call pointer retention](MIR6502_BOUNDED_CALL_POINTER_RETENTION_PLAN.md)
  - context-specific machine write footprints prove pointer homes unchanged
  across bounded owned-buffer copies; [results](benchmarks/6502-bounded-call-retention/README.md)
  save ten bytes in the neutral case and retain TN's unknown-pointer fallback.
- [Checked arena allocation and pointer range proofs](TN_CHECKED_ARENA_AND_POINTER_RANGES_DESIGN.md)
  - proposed checked cursor/checkpoint contract for TN, derived NIR ranges,
  call-entry requirements and physical disjointness for pointer reuse.
- [Checked arena and pointer ranges implementation](TN_CHECKED_ARENA_AND_POINTER_RANGES_IMPLEMENTATION_PLAN.md)
  - eight commit slices covering runtime checks, derived NIR facts, coherent
  MIR ranges, copy disjointness, validated pair reuse and qualification.
- [MIR6502_WIDE_SHIFT_COPY_REDUCTION.md](MIR6502_WIDE_SHIFT_COPY_REDUCTION.md)
  - byte and nibble projections for constant wide shifts, preserving captured
  operands while reducing staging for narrow results.
- [MIR6502_COUNTED_LOOP_LATCH_RELAXATION_PLAN.md](MIR6502_COUNTED_LOOP_LATCH_RELAXATION_PLAN.md)
  - proposed follow-on for first-entry machine-state reconstruction and
  trip-count-aware latch profitability.
- [MIR6502_STATIC_ARRAY_AFFINE_INDEX_PLAN.md](MIR6502_STATIC_ARRAY_AFFINE_INDEX_PLAN.md)
  - focused follow-on for widened byte indexes, direct indexed accumulation,
  and full-range Y-carried loops.
- [MIR6502 rewrite workflow baseline](../surveys/tn/mir6502-rewrite-workflow-baseline.md)
  - reproducible TN artifacts and the checked migration inventory for that
  plan.
- [MIR6502 record base reuse plan](../surveys/tn/record-base-reuse-plan.md)
  - staged pointer-pair lifetime and alias proofs, field-sequence reuse and
  qualification against TN/TNDBG size and behavior.

## Tooling

- [ACTIONC_VM_USAGE.md](ACTIONC_VM_USAGE.md) - in-repo compiler
  VM workflow.
- [ALTIRRA_BRIDGE_USAGE.md](ALTIRRA_BRIDGE_USAGE.md) - AltirraBridge workflow
  notes.
- [CODEGEN_COMPARISON_TOOL.md](CODEGEN_COMPARISON_TOOL.md) - focused
  classic-vs-MIR6502 artifact diffs.
- [COMPARE_TOOL.md](COMPARE_TOOL.md) - original compiler comparison workflow.
- [MAP_QUERY_TOOL.md](MAP_QUERY_TOOL.md) - generated map query helper.
- [PROBE_SWEEP_PROCESS.md](PROBE_SWEEP_PROCESS.md) - original compiler probe
  process.
- [SEMIR_SWEEP.md](SEMIR_SWEEP.md) - SemIR sweep workflow.

## Language And Runtime Reference

- [Signed Q8.8 fixed point](FIXED_POINT_Q8_8.md) - embedded library using INT
  storage and LONGINT intermediates, with explicit rounding, wrapping, and
  division faults across all six compiler mode/runtime combinations.
- [Signed Q4.12 fixed point](FIXED_POINT_Q4_12.md) - a smaller range with
  twelve fractional bits, explicit floor multiplication, and unscaled wide squares.
- [IF and CASE expressions](tutorials/IF_CASE_EXPRESSIONS.md) - choosing integer
  and enum values, exhaustive variant matching, exact arm types and evaluation order.
- [Modules tutorial](tutorials/MODULES.md) - task-oriented guide to creating
  and running modular programs.
- [Native REAL tutorial](tutorials/REAL.md) - task-oriented guide to using the
  six-byte Atari packed-decimal type and its first-party libraries.
- [Variants and pattern matching](tutorials/VARIANTS.md) - constructors, immutable
  snapshots, generic records/variants, nested patterns, guards and fixed arenas.
- [Variant storage contract](VARIANT_STORAGE_CONTRACT.md) - identical/disjoint
  checked transfers, overlap faults and single-copy assignment lowering.
- [Untagged unions](tutorials/UNIONS.md) - overlapping typed storage, snapshots,
  generics, volatile access and the backend support matrix.
- [Union code-quality baseline](Action_2027/UNIONS_CODEGEN_AUDIT.md) - direct
  views versus explicit aliases, with aggregate copy costs accounted separately.
- [ADT code-quality baseline](ADT_CODEGEN_BASELINE.md) - executable comparison
  with handwritten tagged records, measured costs and existing optimization coverage.
- [ACTIONC_ANNOTATIONS.md](ACTIONC_ANNOTATIONS.md) - supported `;@actionc`
  annotations.
- [Shared 6502 callee facts](6502_SHARED_CALLEE_FACTS_DESIGN.md) covers reviewed
  assembly and caller-side optimization in classic codegen and MIR6502. The
  [implementation plan](6502_SHARED_CALLEE_FACTS_IMPLEMENTATION_PLAN.md) starts
  with TN's `Ascii` and `Internal`.
- [ACTION_SYMBOL_TABLE.md](ACTION_SYMBOL_TABLE.md) - Action! symbol table notes.
- [ATASCII_ESCAPES.md](ATASCII_ESCAPES.md) - textual ATASCII and ANTIC
  screen-code escape formats.
- [NAME_RESOLUTION.md](NAME_RESOLUTION.md) - name lookup rules.
- [Action 2027 modules and runtime usage](Action_2027/MODULES_AND_RUNTIME_USAGE.md)
  - named-module syntax, lookup, examples, and user-module versus runtime code
  inclusion.
- [RUNTIME_HELPER_EFFECTS.md](RUNTIME_HELPER_EFFECTS.md) - known runtime helper
  effects.
- [MIR6502 runtime and standard library contracts](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md)
  - shared entry, result and effect guarantees for helper/library composition
    and ZP residence, with implementation bindings and caller-buffer effects.
- [MIR6502 SArgs specialization implementation plan](MIR6502_SARGS_SPECIALIZATION_IMPLEMENTATION_PLAN.md)
  - choose between generic capture, a fixed-count loop, direct stores and
    unrolled copies while preserving the calling convention and BREAK handling.
- [Atari 6502 BREAK handling at routine entry](ATARI_BREAK_POLICY_DESIGN.md)
  - explicit `SYS.CheckBreak()` in modern programs and preservation
    of legacy SArgs polling on cartridge and standalone.
- [Atari 6502 BREAK implementation plan](ATARI_BREAK_POLICY_IMPLEMENTATION_PLAN.md)
  - [linked sizes, compiler work and Mr. Robot cycles](benchmarks/6502-break/README.md)
    for polling, shared copy and inline capture.
- [MIR6502 SArgs scratch observation audit](benchmarks/6502-sargs-observations/README.md)
  - which calls prevent inline capture, what broader SYS coverage would
    buy and how explicit buffer reads interact with scratch.
- [Mr. Robot direct parameter store audit](benchmarks/6502-sargs-direct/README.md)
  - which reads can see the three staging bytes, how the two entries
    share a size budget and what direct stores save over 64 ticks.
- [MIR6502 direct SArgs parameter stores](MIR6502_SARGS_DIRECT_STORES_DESIGN.md)
  - joint proof for removing staging stores, including caller reachability,
    physical entry facts and fallback during selection and replay. See the
    [results for both runtimes](benchmarks/6502-sargs-joint/README.md).
- [MIR6502 direct SArgs parameter stores implementation plan](MIR6502_SARGS_DIRECT_STORES_IMPLEMENTATION_PLAN.md)
  - six slices covering candidate binding, callers, physical reads,
    joint validation, selector replay and qualification on both runtimes.
- [MIR6502 runtime contracts across cartridge and standalone](MIR6502_RUNTIME_PROVIDER_CONSISTENCY_DESIGN.md)
  - separate private runtime scratch from observable storage in ZP placement
    and pointer retention. See the [provider measurements](benchmarks/6502-provider-consistency/README.md).
- [MIR6502 runtime provider consistency implementation plan](MIR6502_RUNTIME_PROVIDER_CONSISTENCY_IMPLEMENTATION_PLAN.md)
  - paired controls and shared contract checks for SArgs, pointer retention
    and named zero-page homes.
- [MIR6502 word products of zero-extended bytes](MIR6502_WIDENING_BYTE_MULTIPLY_IMPLEMENTATION_PLAN.md)
  - operand proofs, linked helper costs and full-word runtime checks.
- [MIR6502 multiplication specializations](MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md)
  - shared operand proofs, faster generated MultB and the conditions for
    specializing constant factors.
- [MIR6502 multiplication specialization implementation plan](MIR6502_MULTIPLICATION_SPECIALIZATION_IMPLEMENTATION_PLAN.md)
  - seven slices covering generated MultB, widening, a shared constant
    helper and linked qualification on both runtimes.
- [MIR6502 constant scaling and widened shifts](MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_DESIGN.md)
  - keep the high byte in A, compute full record offsets once and compare
    inline arithmetic with shared helpers using linked image sizes.
- [MIR6502 constant scaling and widened shifts implementation plan](MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_IMPLEMENTATION_PLAN.md)
  - eight slices covering private shifts, record offsets, inline products
    and verification on cartridge and standalone.
    [Results](benchmarks/6502-constant-scaling/README.md) cover the 30 linked
    images, arithmetic probes and individual practice sites.
- [MIR6502 implementation plan for redundant copies and comparisons](MIR6502_COPY_AND_COMPARISON_IMPLEMENTATION_PLAN.md)
  - direct stores after byte arithmetic, unsigned high-byte comparisons
    and guarded indexed loads that preserve the original reads.
    [Results](benchmarks/6502-copies-and-comparisons/README.md) include all
    seven kernels and 28 linked images.
- [MIR6502 implementation plan for faster inlining decisions](MIR6502_INLINING_COST_IMPLEMENTATION_PLAN.md)
  - reuse the selected program and measure early growth estimates against
    full trials before skipping automatic candidates.
- [MIR6502 design study plan for reducing whole-program emission](MIR6502_EMISSION_DESIGN_STUDY_PLAN.md)
  - compare shared measurements, exact sizing and early trial rejection
    against the [emission audit](benchmarks/6502-emission-reuse/README.md).
- [MIR6502 selector-local measurement reuse implementation plan](MIR6502_SELECTOR_LOCAL_MEASUREMENT_REUSE_IMPLEMENTATION_PLAN.md)
  - share costs and placement facts within each late selector, following
    the [emission study recommendation](MIR6502_EMISSION_MEASUREMENT_DESIGN.md).
- [MIR6502 verification and layout reuse across late selectors](MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
  - carry the selected program's successful checks and layout through
    adjacent selectors while rebuilding each physical view.
- [MIR6502 verification transfer implementation plan](MIR6502_VERIFICATION_TRANSFER_IMPLEMENTATION_PLAN.md)
  - move successful pre-emission checks with the selected MIR and measure
    the savings while keeping layout measurements local to each selector.
- [MIR6502 layout transfer implementation plan](MIR6502_LAYOUT_TRANSFER_IMPLEMENTATION_PLAN.md)
  - carry finalized placement with the selected MIR, rebuild each physical
    view and verify the saved emissions against fresh measurements.
- [Runtime and standard library contract implementation plan](MIR6502_RUNTIME_HELPER_CONTRACT_IMPLEMENTATION_PLAN.md)
  - SArgs capture first, then arithmetic and selected library contracts, with
    focused checks and a commit after each slice.
- [SYNTAX_EXTENSIONS.md](SYNTAX_EXTENSIONS.md) - supported syntax extensions.
- [ENUM and CASE design](Action_2027/ENUM_AND_CASE_DESIGN.md) - implemented modern
  BYTE enum types and non-fallthrough dispatch with ordered guards.
- [ENUM and CASE implementation plan](Action_2027/ENUM_AND_CASE_IMPLEMENTATION_PLAN.md)
  - sliced delivery of TYPE-based enums, enum function results, and CASE/ESAC,
    with backend/runtime acceptance gates; guard follow-on delivered by the ADT plan.
- [Algebraic data types](Action_2027/ALGEBRAIC_DATA_TYPES_IMPLEMENTATION_PLAN.md)
  - sliced delivery of aggregate values/calls, variants, generics and matching.
- [Untagged unions](Action_2027/UNIONS_IMPLEMENTATION_PLAN.md) - accepted plan for
  overlapping typed storage views; public support remains gated during delivery.
- [resident_library.md](resident_library.md) - resident library notes.

## Architecture And Status

- [SEMIR_NATIVE_REMOVAL_PLAN.md](SEMIR_NATIVE_REMOVAL_PLAN.md) - implemented
  decision record for removing the direct SemIR-native backend without a
  deprecation window while retaining shared MIR6502 emission infrastructure.
- [CODEGEN_PROOFS.md](CODEGEN_PROOFS.md) and
  [PROOF_ARCHITECTURE.md](PROOF_ARCHITECTURE.md) - proof/fact layer.
- [OBSERVABILITY_NORTH_STAR.md](OBSERVABILITY_NORTH_STAR.md) - observability
  direction.
- [BACKLOG.md](BACKLOG.md) - cross-cutting backlog.

## Triage Notes

- [bugs/](bugs/) - focused bug notes that still explain known or recently fixed
  behavior.
- [archive/implementation-plans/](archive/implementation-plans/) - historical
  plans, grouped by subsystem.
- [archive/notes/](archive/notes/), [archive/reviews/](archive/reviews/), and
  [archive/snapshots/](archive/snapshots/) - old investigation artifacts
  retained for archaeology.

- [Native 65816 context interface](MIR65816_CONTEXT_INTERFACE.md): task fabrication,
  assembly entry/restore and platform configuration.
