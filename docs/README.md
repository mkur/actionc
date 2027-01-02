# Documentation Index

This directory is for current documentation. Historical implementation plans and
old investigation notes live under `archive/` so they can be searched without
crowding the active reference set.

## Start Here

- [Modern Action! — Programmer’s Manual](../manual/README.md) covers the
  [modern core language](../manual/contents.md#part-ii-the-core-language) and
  [advanced types, generic routines, error handling and modules](../manual/advanced.md).
  [Read the PDF](../manual/actionc-manual.pdf) or save the
  [offline HTML edition](../manual/actionc-manual.html).
- [../USAGE.md](../USAGE.md) - command-line reference for `actionc` and the run
  helper.
- [ACTIONC_RUN.md](ACTIONC_RUN.md) - cross-platform `actionc-run` usage,
  emulator discovery, and artifact lifetime.
- [Building actionc from source](DEVELOPMENT.md) covers installation,
  compiler inspection, tests and repository layout.
- [Modules tutorial](tutorials/MODULES.md) - step-by-step introduction to
  project modules, imports, embedded Atari interfaces, and runtime selection.
- [ATARI_SIO_LIBRARY_DESIGN.md](ATARI_SIO_LIBRARY_DESIGN.md) - FujiNet-focused
  SIO library design with device constants, variant results, convenient network
  calls and optional buffering.
- [Native REAL tutorial](tutorials/REAL.md) - practical introduction to REAL
  arithmetic, conversions, storage, math, and I/O.
- [C strings on native 65816](cstring.md) covers literals and the `CSTRING` library.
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
- [MIR68K_GAP_AUDIT.md](MIR68K_GAP_AUDIT.md)
  - initial MIR6502 and MIR68K comparison, including the ten-sample baseline,
    P0 and P1 priorities, runtime gaps and code size measurements.
- [MIR68K_EXECUTION_CONTRACT.md](MIR68K_EXECUTION_CONTRACT.md)
  - stable storage and control-flow facts, native ABI metadata, and verifier guarantees.
- [MIR68K_MODERN_LANGUAGE_QUALIFICATION_PLAN.md](MIR68K_MODERN_LANGUAGE_QUALIFICATION_PLAN.md)
  - P0 fixes for aggregate copies during loop promotion and native pointer
    returns, with permanent bare and Amiga execution tests.
- [MIR68K_TYPED_ERROR_PROPAGATION_PLAN.md](MIR68K_TYPED_ERROR_PROPAGATION_PLAN.md)
  - P1 support for postfix `?` and local `ON` handlers, with
    compiler, bare VM and Amiga fault checks.
- [MIR68K_AMIGA_EXECUTABLE_IMPLEMENTATION_PLAN.md](MIR68K_AMIGA_EXECUTABLE_IMPLEMENTATION_PLAN.md)
  - implemented runtime adapters, relocatable HUNK output, Shell startup and
    console I/O; the AmigaOS 3.1 smoke run passed in vAmiga.
- [AMIGA.md](AMIGA.md)
  - experimental Amiga CLI, supported calls, examples and reproducible vAmiga smoke procedure.
- [MIR68K_AMIGA_KEFRENS_BARS_DESIGN.md](MIR68K_AMIGA_KEFRENS_BARS_DESIGN.md)
  - proposed 320 × 256 PAL demo in Action! with pixel-precise motion, Copper
    reflection, AmigaOS restoration and a frame timing budget.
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
- [Direct aggregate construction and assignment](DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_DESIGN.md)
  - direct variant construction in SemIR and MIR6502 handling of remaining
    fills and copies, with snapshot and zero-page placement guarantees.
- [Direct variant construction implementation plan](DIRECT_VARIANT_CONSTRUCTION_IMPLEMENTATION_PLAN.md)
  - six slices covering active field writes, safe replacement, nested
    constructors and checks for redundant linked builds.
- [Direct variant construction results](benchmarks/6502-direct-variants/README.md)
  - paired compiler timings, code size, routine cycles and 22-room PAL runs.
- [Earlier MIR6502 aggregate implementation plan](DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_IMPLEMENTATION_PLAN.md)
  - seven slices covering recognition, direct stores, placement checks,
    temporary storage removal and qualification on both Atari runtimes.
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
  - scope, frozen inputs and checks for all five completed slices.
- [MIR6502 audit inventory and archive](benchmarks/6502-release-quality/CONSOLIDATION.md)
  - earlier plans, superseded recommendations and retained replay inputs.
- [MIR6502 optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md)
  - size, balanced and speed policies for inlining and sharing
    repeated address calculations on both Atari runtimes.
- [MIR6502 optimization goal results](benchmarks/6502-optimization-goals/README.md)
  - 32 linked images, TN directory and copy workloads, cycle tests at
    two origins and the extra compiler work for speed builds.
- [Generalized Boolean expression lowering](MIR6502_GENERALIZED_BOOLEAN_LOWERING_DESIGN.md)
  - shared comparisons for byte assignments, `LET` bindings and
    inline continuations, with eager evaluation and ABI guarantees.
  - [Implementation plan](MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md)
    and [focused measurements](benchmarks/6502-boolean-lowering/README.md)
    for value lowering and inlining decisions.
- [MIR6502 direct branching on known return values](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md)
  - fold the caller's comparison at each inline exit for Boolean
    expressions and constant byte or enum returns.
  - [Implementation plan](MIR6502_DIRECT_PREDICATE_INLINING_IMPLEMENTATION_PLAN.md)
    and [linked measurements](benchmarks/6502-direct-returns/README.md)
    for direct branches and omitted result stores.
- [MIR6502 inline profitability](MIR6502_INLINE_PROFITABILITY_IMPLEMENTATION_PLAN.md)
  - [Standalone measurements and traces](benchmarks/6502-inline-profitability/README.md)
    for branch alignment, shared tests, register transfers and path savings
    in `Walk`, `TryClimb` and `Jump`.
  - [Reject unprofitable inlining trials earlier](MIR6502_EARLY_INLINE_REJECTION_IMPLEMENTATION_PLAN.md)
    and [standalone results](benchmarks/6502-early-inline-rejection/README.md)
    cover prediction accuracy and the cost of rejected `-Os` trials.
- [MIR6502 generalized code outlining and tail merging](MIR6502_GENERALIZED_OUTLINING_DESIGN.md)
  - [implemented size savings](benchmarks/6502-generalized-outlining/README.md)
    from sharing common endings and instruction sequences under `-Os` with
    separate stack proofs for leaves and final direct calls.
- [MIR6502 local branch destination sharing](MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md)
  - `-Os` reuse of nearby jumps in single-condition terminators,
    including branches with a jump on each arm. The [release results](benchmarks/6502-branch-destinations/release/README.md)
    cover 58 jump deletions and the effect on loop layout.
- [MIR6502 byte loop endings and displaced indices](MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md)
  - [production results](benchmarks/6502-loop-ends-and-offsets/release/README.md)
    for comparisons against one, short branches and byte offsets in Y
    across the three optimization goals.
- [MIR6502 indirect byte stores with the destination index in Y](MIR6502_INDIRECT_BYTE_STORES_DESIGN.md)
  - `STA (zp),Y` for indexed copies and scalar stores, with
    [release measurements for TN, QR_1D and REAL](benchmarks/6502-displaced-stores/release/README.md).
- [MIR6502 register-resident loop counters](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md)
  - implemented X and Y selection for byte loops, with separate pointer
    safety checks and measurements against Mad Pascal.
- [MIR6502 indexed byte copies and register retention](MIR6502_INDEXED_REGISTER_RETENTION_DESIGN.md)
  - redundant index loads in ordinary stores, with separate measurements
    for standard and mirrored Kefrens bars.
- [MIR6502 copies and masked updates between static byte arrays](MIR6502_STATIC_BYTE_ARRAY_UPDATES_DESIGN.md)
  - direct array operands and two data indices
    in X and Y, with timing measurements for
    [ANTIC mode D](KEFRENS_MODE_D.md#timing-and-checks) and
    [mode E](MIR6502_STATIC_BYTE_ARRAY_UPDATES_DESIGN.md#what-the-measurements-establish).
  - [Implementation plan and measured results](MIR6502_STATIC_BYTE_ARRAY_UPDATES_IMPLEMENTATION_PLAN.md)
- [MIR6502 loop layout with the entry test preserved](MIR6502_LOOP_LAYOUT_DESIGN.md)
  - move the jump to loop entry and check branch costs at the linked
    address. The [release comparison](benchmarks/6502-release-quality/INSPECTION.md#controlled-native-comparisons)
    compares BSORT and both sieves with Oscar64 and Mad Pascal.
- [MIR6502 register-value reuse](MIR6502_REGISTER_VALUE_REUSE_DESIGN.md)
  - reuse A after an indexed compare or paged address setup and use Y
    for a proved low-byte reload, with linked cycle measurements.
- [MIR6502 indexed masked byte updates with X and Y](MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md)
  - direct table operands, a second counter across rows and scratch
    preservation, with [generated PAL and NTSC results](benchmarks/6502-loop-counters/README.md#generated-results).
- [MIR6502 address generation and reuse](MIR6502_ADDRESS_GENERATION_DESIGN.md)
  - rules for scaling record indices, using resident pointers and
    sharing row calculations safely.
- [MIR6502 direct indexed access through zero-page pointer homes](MIR6502_DIRECT_ZP_POINTER_HOMES_DESIGN.md)
  - removes pointer copies within a block and across one conditional edge.
    [Qualification](benchmarks/6502-direct-zp-qualification/README.md) covers both runtimes.
- [MIR6502 pointer scratch and native indexed accesses](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)
  - unguarded byte copies for ordinary pointers and protection of
    volatile and explicit hardware accesses. [Boing measurements](benchmarks/6502-pointer-scratch/README.md)
    show how direct indexing and a Y counter reduce the cost of Blit.
- [MIR6502 measurement and whole-program emission](MIR6502_EMISSION_MEASUREMENT_DESIGN.md)
  - reuse measurements within a selector and verify the selected layout.
- [MIR6502 bounded selection and reuse of unchanged routines](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md)
  - implemented limits on nested optimization trials and the conditions for
    sharing routine work across candidates and placement changes.
  - [Implementation plan](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_IMPLEMENTATION_PLAN.md)
    with independent checks for output equivalence, code quality and compile time.
- [MIR6502 compiler performance refactor](MIR6502_COMPILER_PERFORMANCE_REFACTOR.md)
  - M4 Pro standalone profiles and changes to reduce allocation
    and repeated analysis while preserving optimization decisions and XEX bytes.
  - [Implementation plan](MIR6502_COMPILER_PERFORMANCE_IMPLEMENTATION_PLAN.md)
    with six slices and focused checks.
  - [Standalone benchmark results](benchmarks/6502-compiler-performance/README.md)
    with before-and-after timings, allocation counts and output comparisons.
- [MIR6502 selection and layout before emission](MIR6502_SELECTION_AND_LAYOUT_DESIGN.md)
  - standalone builds use planned instruction forms and branch relaxation
    with the established search. The two-build policy remains experimental.
  - [Implementation plan](MIR6502_SELECTION_AND_LAYOUT_IMPLEMENTATION_PLAN.md)
    with an X forwarding pilot and separate checks for layout accuracy,
    search limits and generated-code quality.
  - [Standalone qualification](benchmarks/6502-selection-and-layout/README.md#standalone-qualification)
    with compile times, work counts, image sizes and VM results.
- [Whole-program planning for MIR6502](MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md)
  - experimental call and storage planning, routine-local comparisons and
    two rules for choosing which alternative gets a second build.
  - [Implementation plan](MIR6502_WHOLE_PROGRAM_PLANNING_IMPLEMENTATION_PLAN.md)
    with separate experiments for scheduling, joint placement, local
    decisions and final selection under the standalone work limits.
  - [Standalone qualification](benchmarks/6502-whole-program-planning/README.md)
    with paired timings, allocation counts, VM results and the decision
    to retain the established search.
- [Procedure compilation for MIR6502](MIR6502_PROCEDURE_COMPILATION_DESIGN.md)
  - [Callee-first compilation](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#current-boundary-and-default)
    is the default for eligible standalone `-O2` requests. The
    [release comparison](benchmarks/6502-standalone-release/README.md)
    covers compile time, memory, code size and execution cycles.
  - [Implementation status](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md#implementation-status)
    with remaining work on callee contracts and symbolic placement.
  - [Standalone qualification](benchmarks/6502-procedure-compilation/README.md)
    with one-build measurements for Strict and Estimated, code quality
    checks and the decision to keep the established search.
  - [Storage requirements before zero-page allocation](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md)
    explains wide `SArgs` frames and branch conditions in the callee-first allocator.
    The [implementation results](MIR6502_BRANCH_CONDITION_STORAGE_IMPLEMENTATION_PLAN.md#combined-results)
    link [capture placement](benchmarks/6502-sargs-placement/README.md) with
    [combined standalone measurements](benchmarks/6502-branch-storage/README.md).
    The [release gap audit](benchmarks/6502-branch-storage/RELEASE_GAP.md)
    accounts for the remaining code and storage bytes.
  - [Lipsum capture audit](benchmarks/6502-lipsum-capture/README.md)
    traces a redundant string pointer capture and its removal in the
    standalone `-O2` scheduler.
  - [TN loop limit and zero-page placement audit](benchmarks/6502-scheduled-spills/TN_FOR_LIMIT.md)
    traces the lost byte for `PopUp.d` and measures the effect of restoring
    it on menu handling and directory display.
  - [TN FOR code size audit](benchmarks/6502-scheduled-spills/TN_FOR_GROWTH.md)
    accounts for the 141-byte increase and measures two ways to reduce
    it while evaluating each loop limit once.
  - [Helper storage implementation plan](MIR6502_HELPER_STORAGE_IMPLEMENTATION_PLAN.md)
    covers early placement across arithmetic helpers and the facts that
    callers need for arithmetic and `SArgs`.
  - [Incremental callee analysis](MIR6502_INCREMENTAL_CALLEE_ANALYSIS_IMPLEMENTATION_PLAN.md#implementation-status)
    and [standalone measurements](benchmarks/6502-incremental-callee-analysis/README.md)
    for shared winners, changed callers, Fixed replay and the decision
    to enable reuse in Strict and Estimated.
  - [Incremental validation of late rewrites](MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md)
    covers reuse of successful proofs across layout changes.
    The [implementation status](MIR6502_INCREMENTAL_REWRITE_VALIDATION_IMPLEMENTATION_PLAN.md#implementation-status)
    and [standalone measurements](benchmarks/6502-incremental-rewrite-validation/README.md)
    separate the effects of pointer proofs, immutable history sharing
    and register-copy validation.
  - [Persistent procedure analysis and incremental rebinding](MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_DESIGN.md)
    covers reuse of callee facts on frozen MIR. The
    [implementation status](MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_IMPLEMENTATION_PLAN.md#implementation-status)
    and [standalone measurements](benchmarks/6502-persistent-procedure-analysis/README.md)
    explain which facts survive and why source-home borrowing, local
    lowering reuse and operand rebinding remain experimental.
  - [Standalone compiler costs](benchmarks/6502-standalone-cost/README.md)
    compares linked NIR, basic emission, local optimizations and Estimated
    on TN and the full Mr. Robot game. It measures the work repeated
    after parameter placement and checks how the larger images run.
  - [Early parameter placement](MIR6502_EARLY_PARAMETER_PLACEMENT_DESIGN.md)
    measured the cost of finishing the ordinary image. The
    [standalone results](benchmarks/6502-early-parameter-placement/README.md#decision-after-discovery)
    explain why the [experiment](MIR6502_EARLY_PARAMETER_PLACEMENT_IMPLEMENTATION_PLAN.md)
    stopped after predicting both assignments correctly.
  - [Zero-page allocation in six 6502 compilers](MIR6502_ZERO_PAGE_ALLOCATION_AUDIT.md)
    compares workspace reservations, calls, overflow and placement costs
    with the checks for moving parameters in actionc.
  - [Standalone zero-page allocation](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#decision-for-standalone-mir6502)
    uses a shared pool and bottom-up placement before late optimization
    for the standard standalone `-O2` preset. The
    [implementation plan](MIR6502_ZERO_PAGE_ALLOCATION_IMPLEMENTATION_PLAN.md)
    and [release measurements](benchmarks/6502-zero-page-allocation/README.md)
    cover TN and full Mr. Robot, including XEX sizes and VM cycles.
  - [Where standalone compilation spends its time](benchmarks/6502-standalone-time-audit/README.md)
    separates zero-page selection, procedure expansion, optimization trials,
    verification and emission before comparison batching. It also
    measures allocation requests by stage on TN and full Mr. Robot.
  - [Batching captured byte comparisons](MIR6502_CAPTURED_COMPARISON_BATCHING_IMPLEMENTATION_PLAN.md)
    lets several routine edits share one whole-program pass. The
    [release results](benchmarks/6502-captured-comparison-batching/README.md)
    include the cost of retrying edits individually when the group fails.
  - [Deferred pointer retention validation](MIR6502_LATE_POINTER_VALIDATION_IMPLEMENTATION_PLAN.md)
    checks the surviving layout once across several late edits. The
    [release results](benchmarks/6502-late-pointer-validation/README.md)
    cover replay counts, standalone timings and the cost of retrying in order.
  - [Updated standalone time audit](benchmarks/6502-standalone-time-reaudit/README.md)
    measures repeated MIR inputs and how often a rewrite asks for a
    definition already present in the same basic block.
  - [Local reaching definitions implementation plan](MIR6502_LOCAL_REACHING_DEFINITIONS_IMPLEMENTATION_PLAN.md)
    covers the backward scan in the current block and the fallback
    to the whole-routine solver. The [release results](benchmarks/6502-local-reaching-definitions/README.md)
    show how many solves the default lookup avoids and how much time it saves.
  - [Pre-emission verification handoffs](MIR6502_VERIFICATION_HANDOFFS_IMPLEMENTATION_PLAN.md)
    keep a successful check with the selected program through binding,
    cleanup and final emission. The [release results](benchmarks/6502-verification-handoffs/README.md)
    compare each transfer and their combined effect.
  - [Private byte initialization](MIR6502_PRIVATE_INITIALIZATION_IMPLEMENTATION_PLAN.md)
    checks spills and virtual zero-page reads without building store-use
    maps in the verifier. The [release results](benchmarks/6502-private-initialization/README.md)
    separate verifier time from the end-to-end compile time.
  - [Standalone core trial audit](benchmarks/6502-core-tail-audit/README.md)
    measures which routines change when a local edit triggers another
    pass over the program, including layout and callee dependencies.
  - [Compiler allocator measurements](benchmarks/6502-cli-allocator/README.md)
    compare the default mimalloc executables with the system allocator
    and isolate the effect of the macOS benchmark environment.
- [MIR6502 loop registers and callee summaries](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md)
  - selection of X and Y loop counters in leaf routines before
    publishing register guarantees to callers.
  - [Implementation plan](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_IMPLEMENTATION_PLAN.md)
    with layout checks and caller tests.
  - [Release measurements](benchmarks/6502-loop-registers/README.md) for
    Mr. Robot and TN, including retry counts and linked frame costs.
- [MIR6502 phase tracing](MIR6502_PHASE_TRACING.md) - CLI usage, bounded artifacts,
  and evidence interpretation.
- [MIR6502 late store and producer cleanup design](MIR6502_LATE_CLEANUP_DESIGN.md) -
  implemented shared cleanup boundary, preserved frames, layout-dependent proof
  validation and exact-cost acceptance with rollback.
- [Late-producer cleanup qualification](benchmarks/6502-late-producers/README.md) -
  producer-only savings, liveness/read-purity controls, runtime oracles and work counts.
- [Late spill-pruning experiment](benchmarks/6502-late-spills/README.md) -
  opt-in allocation guards, measured zero additional TN savings and remaining proof gaps.
- [Ordinary word-result proof](benchmarks/6502-word-result-proof/README.md) -
  typed destination bounds, reduced planning-address dependencies and qualification.
- [Pointer setup proof](benchmarks/6502-pointer-setup-proof/README.md) -
  candidate-level attribution, ordinary-storage bounds and TN pruning reassessment.
- [Concrete spill movement audit](benchmarks/6502-spill-movement/README.md) -
  actual moved storage, selected-candidate evidence and the private-storage ownership gap.
- [INLINE routine implementation plan](INLINE_IMPLEMENTATION_PLAN.md) -
  declaration modifier, typed preference propagation, wider scalar
  inlining and Q4.12 wrapper rollout in six slices.
- [TN C translation and Oscar64 comparison plan](TN_C_OSCAR64_TRANSLATION_PLAN.md)
  - staged faithful C port, Atari runtime and ABI qualification, shared behavior
    checks, and measured code-generation comparison.
- [Mr. Robot in modern Action!](MR_ROBOT_DESIGN.md) - Atari sample design,
  compatibility with the 22 built-in rooms, movement checks and rendering.
- [Mr. Robot gameplay results](benchmarks/6502-mr-robot-feasibility/RESULTS.md)
  - reference comparisons, PAL deadlines, memory use and known differences.
- [MIR6502 address generation measurements](benchmarks/6502-address-generation/README.md)
  - incremental savings, whole-call measurements and 22-room PAL replays.
- [MIR6502 pointer retention through calls and loops](MIR6502_POINTER_RETENTION_PLAN.md)
  - design for call preservation, invariant loop bases and changing-pointer
    promotion, with alias and entry-contract requirements.
- [MIR6502 argument staging reduction](MIR6502_ARGUMENT_STAGING_DESIGN.md)
  - implemented high-byte forwarding for direct scalar calls, preserving
  captured values, ordered reads and ABI homes, with final physical/cost proofs.
- [Strcat handwritten 6502 comparison](benchmarks/6502-strcat-idiomatic/README.md)
  - measured 113-byte compiler output against a 97-byte version retaining the
  ABI and parameter homes, and a 52-byte private-pointer control; identifies
  carry-input folding, direct capture and Y reuse as local opportunities.
- [Checked arena allocation and pointer range proofs](TN_CHECKED_ARENA_AND_POINTER_RANGES_DESIGN.md)
  - proposed checked cursor/checkpoint contract for TN, derived NIR ranges,
  call-entry requirements and physical disjointness for pointer reuse.
- [MIR6502_WIDE_SHIFT_COPY_REDUCTION.md](MIR6502_WIDE_SHIFT_COPY_REDUCTION.md)
  - byte and nibble projections for constant wide shifts, preserving captured
  operands while reducing staging for narrow results.
- [MIR6502 rewrite workflow baseline](../surveys/tn/mir6502-rewrite-workflow-baseline.md)
  - TN artifacts and the migration inventory for the
    [archived workflow](archive/implementation-plans/mir6502/MIR6502_REWRITE_WORKFLOW_PLAN.md).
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

- [Compile-time generators](Action_2027/COMPILE_TIME_GENERATORS_DESIGN.md) -
  `GENERATOR` and `YIELD` for display lists and integer sine tables,
  inferred array lengths, `CONST` arrays and Atari XEX placement with `AT`.
  - [Implementation plan](Action_2027/COMPILE_TIME_GENERATORS_IMPLEMENTATION_PLAN.md) -
    compiler changes, validation and the Kefrens Mode D migration.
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
- [Typed error propagation](Action_2027/TYPED_ERROR_PROPAGATION_DESIGN.md) -
  postfix `?` and routine-scoped `ON` handlers for modern Atari MIR6502 and MIR68K.
  - [MIR6502 implementation plan](Action_2027/TYPED_ERROR_PROPAGATION_IMPLEMENTATION_PLAN.md)
  - [MIR68K execution and qualification](MIR68K_TYPED_ERROR_PROPAGATION_PLAN.md)
  - [Standalone CIO and Koala measurements](Action_2027/TYPED_ERROR_PROPAGATION_RESULTS.md)
  - [Faster checked results on Atari MIR6502](Action_2027/TYPED_RESULT_OPTIMIZATION_DESIGN.md) - proposed inlining and result elimination
- [Checked Atari CIO](Action_2027/ATARI_CIO_LIBRARY_DESIGN.md) - a byte-sized
  `IOError`, local handling, block reads and cleanup.
  - [CIO implementation plan](Action_2027/ATARI_CIO_LIBRARY_IMPLEMENTATION_PLAN.md)
  - [Standalone CIO results](Action_2027/ATARI_CIO_LIBRARY_RESULTS.md)
  - [Buffered input with ATARI.CIO.BUFFER](Action_2027/ATARI_CIO_BUFFER_DESIGN.md)
    covers checked byte, block and skip operations.
    - [Buffer and Koala implementation plan](Action_2027/ATARI_CIO_BUFFER_IMPLEMENTATION_PLAN.md)
    - [Standalone buffer and Koala results](Action_2027/ATARI_CIO_BUFFER_RESULTS.md)
- [Variant storage contract](VARIANT_STORAGE_CONTRACT.md) - active fields,
  unspecified inactive bytes, checked transfers and overlap faults.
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
- [Atari 6502 BREAK handling at routine entry](ATARI_BREAK_POLICY_DESIGN.md)
  - explicit `SYS.CheckBreak()` in modern programs and preservation
    of legacy SArgs polling on cartridge and standalone.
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
- [MIR6502 runtime contracts across cartridge and standalone](MIR6502_RUNTIME_PROVIDER_CONSISTENCY_DESIGN.md)
  - separate private runtime scratch from observable storage in ZP placement
    and pointer retention. See the [provider measurements](benchmarks/6502-provider-consistency/README.md).
- [MIR6502 multiplication specializations](MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md)
  - shared operand proofs, faster generated MultB and the conditions for
    specializing constant factors.
- [MIR6502 constant scaling and widened shifts](MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_DESIGN.md)
  - keep the high byte in A, compute full record offsets once and compare
    inline arithmetic with shared helpers using linked image sizes.
- [MIR6502 verification and layout reuse across late selectors](MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
  - carry the selected program's successful checks and layout through
    adjacent selectors while rebuilding each physical view.
- [SYNTAX_EXTENSIONS.md](SYNTAX_EXTENSIONS.md) - supported syntax extensions.
- [ENUM and CASE design](Action_2027/ENUM_AND_CASE_DESIGN.md) - implemented modern
  BYTE enum types and non-fallthrough dispatch with ordered guards.
- [ENUM and CASE implementation plan](Action_2027/ENUM_AND_CASE_IMPLEMENTATION_PLAN.md)
  - sliced delivery of TYPE-based enums, enum function results, and CASE/ESAC,
    with backend/runtime acceptance gates; guard follow-on delivered by the ADT plan.
- [Algebraic data types](Action_2027/ALGEBRAIC_DATA_TYPES_IMPLEMENTATION_PLAN.md)
  - sliced delivery of aggregate values/calls, variants, generics and matching.
- [Generic routines and constant parameters](Action_2027/GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_DESIGN.md)
  - Compile-time specialization of modern Atari MIR6502 routines and
    fixed-capacity types, with a [stack example](../samples/generic-routines/game.act).
  - [Implementation plan](Action_2027/GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_IMPLEMENTATION_PLAN.md)
  - [Standalone measurements](Action_2027/GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_RESULTS.md)
- [Option and Result library design](Action_2027/OPTION_RESULT_LIBRARY_DESIGN.md)
  - Bundled modules for optional values and typed failures, with
    [CIO and stack examples](../samples/option-result/README.md).
  - [Implementation plan](Action_2027/OPTION_RESULT_LIBRARY_IMPLEMENTATION_PLAN.md)
  - [Standalone measurements](Action_2027/OPTION_RESULT_LIBRARY_RESULTS.md)
- [Type aliases and expression syntax](Action_2027/MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md)
  - Imports, aliases, contextual members, callbacks, pipelines and
    propagation of absent values. See the [score example](../samples/option-result/score.act)
    and [standalone comparison](Action_2027/OPTION_RESULT_LIBRARY_RESULTS.md#type-aliases-and-expression-syntax).
  - [Implementation order](Action_2027/OPTION_RESULT_SYNTAX_IMPLEMENTATION_ORDER.md)
- [Direct calls for known callbacks](Action_2027/KNOWN_CALLBACK_OPTIMIZATION_IMPLEMENTATION_PLAN.md)
  - [Dispatch and capture audit](Action_2027/KNOWN_CALLBACK_AUDIT.md)
  - [Standalone results](Action_2027/KNOWN_CALLBACK_RESULTS.md)
  - [Removing unused callback arguments](Action_2027/KNOWN_CALLBACK_FRAME_RESULTS.md)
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
