# MIR6502 implementation plan for eliminating redundant analysis on unchanged MIR

**Implemented.** Within a late optimization or final emission, consumers
share a successful check of one immutable program at one origin. Consumers
of plain rewrite facts borrow one summary bundle. Both follow the
[existing validity contract](../../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md#summary-validity-across-transformations).
The [qualification report](../../../benchmarks/6502-analysis-reuse/README.md)
compares the results with the original compiler and with each form of reuse
disabled independently.

## Evidence and scope

The [TN reprofile](../../../benchmarks/6502-tn-reprofile/README.md#repeated-inputs)
measured the optimized cartridge build at `$2C00`. The uninstrumented median
was **13.74 s**. The timers below include nested work.

| Consumer | Calls | Distinct inputs | Inclusive time |
|---|---:|---:|---:|
| MIR verification | 112 | 32 | 3.21 s |
| Verification inside emission | 81 | 18 | 2.48 s |
| All callee analysis | 156 | 37 | 4.87 s |
| Callee analysis inside verification | 52 | 9 | 2.38 s |
| Direct callee analysis in late families | 60 | 14 | 1.40 s |
| Direct callee analysis in late cleanup | 34 | 17 | 0.80 s |
| Callee analysis in the core scope | 8 | 8 | 0.19 s |

Of 96 pre-emission checks, 55 matched the previous input in that phase.
Within emission alone, 40 of 81 matched the previous emission's verifier input.
Those comparisons span different owners, including rejected proposals. Count
which repeats occur within a single immutable borrow before estimating savings.
A verification hit already saves any nested residence analysis. Count its
time once.

Leave [core publication and recovery](../../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md#delayed-callee-analysis),
placement search, captured-comparison selection and memory-effect precision
unchanged. Defer [post-home snapshots](../../../../src/mir6502/analysis/posthome.rs).
They also depend on routine generation, memory maps and external facts.

## Reuse boundaries

| Result | Evidence the owner must hold | End of reuse |
|---|---|---|
| Successful [verification](../../../../src/mir6502/verify.rs) | One immutable [`MirProgram`](../../../../src/mir6502/ir.rs), `PreEmission`, bindings ready, one origin | End of the borrow, different origin, phase or binding state |
| [Rewrite summaries](../../../../src/mir6502/analysis/known_callees.rs) | One immutable program under `analyze_for_rewriting` | Change of program, policy or proof source |
| Precise entry flags | The same bodies and the exact requested target set | Changed bodies or target set, or return to a consumer of plain summaries |

- Keep the proof and its inputs together. Use private fields, immutable
  borrows and ordinary local variables. Avoid full-program clones, hash or
  pointer keys, generation registries and state in the trace session.
- Baseline, proposal, filtered proposal, resumed placement and fallback each
  own their checks. End the borrow before mutation, including in-place routine
  restoration, helper resolution, spill changes and frame edits. Even equal
  clones start independently. A rejected candidate leaves no reusable state.
- Keep immutable-return, rewrite, residence and origin-specific source-home
  policies separate. Rebuild [`ResidenceCalls`](../../../../src/mir6502/parameter_homes/calls.rs)
  on every full check that needs it. Never publish its mutable query state or
  substitute rewrite summaries for successful-return facts.
- Every [emission](../../../../src/mir6502/emit.rs) still computes its requested layout,
  relaxation, physical references, maps, relocations and costs. Replay proofs
  with the applicable memory map even when the baseline MIR is unchanged.

## Slice 1 — Measure the work each owner can avoid

Adapt the [scratch probe](../../../benchmarks/6502-tn-reprofile/instrument.py) and its
copy of the [driver](../../../../tools/compare6502/placement_trials.rs). Preserve
the original profile and record new results under
`docs/benchmarks/6502-analysis-reuse/`.

1. Label initial and resumed executables, selector invocation, baseline,
   proposal, filtering, replay and finalization. Within each, identify the
   exact input used by each consumer. Compare full MIR and policy in a
   separate untimed run. Distinguish equal clones from repeated borrows.
2. Count verification requests, full checks, failures and successful reuses.
   Count rewrite requests, builds and reuses by policy and owner. Count unused
   requests removed separately. Attribute nested callee solves to full checks.
   Require `verification requests = full checks + reuses` and
   `rewrite requests = builds + reuses`. Failed checks count as full checks.
3. Keep a reference build from before each change. In the scratch build,
   allow forced fresh verification and fresh rewrite analysis independently.
   On a validation run recompute each reuse and compare the
   complete result. Exclude these extra checks from work and timing runs.
   Add no public compiler switches.

**Exit check.** Reproduce the baseline bytes, decisions and counts for the
[recorded source fingerprint](../../../benchmarks/6502-tn-reprofile/measurements.json),
or document the source differences and establish a new paired baseline.
Rank the late selectors by avoidable work within each invocation.

## Slice 2 — Remove the unused scratch-read analysis

In [`read_observations`](../../../../src/mir6502/late_cleanup/mod.rs), the summary
loop only consumes callee reads when `scratch_lifetimes` is false. Return
after adding machine observations on the scratch path, before constructing
the bundle. Retain all direct, structured, pair and machine reads, plus the
terminator and native numeric observations added by `scratch_read_aliases`.

**Exit check.** Exercise both modes with a transitive absolute or fixed-ZP
read, explicit assembly operands and a pointer scratch alias. Compare the
ordered observations and cleanup decisions with the reference. Require zero
rewrite solves from that loop in scratch mode. Keep ordinary transitive reads.

## Slice 3 — Carry successful verification into final emission

1. Introduce a private [pre-emission input](../../../../src/mir6502/pre_emission.rs)
   borrowing one program and holding its origin. At the first check run the
   complete bound verifier, including fixed-sharing claims. Remember success
   only. A later check of that input can reuse success. Keep failures on the
   normal diagnostic path. Expose no unchecked emitter or caller-set boolean.
2. Let the common emission body take the program and origin from this input.
   Raw MIR entry points create a fresh input and check it at the existing
   point inside the emission trace. Retain all other phase checks, including
   both sides of helper resolution.
3. Bring the last preparation check and emission into one borrow scope
   in [`finalize_image`](../../../../src/mir6502/mod.rs) for initial and
   [resumed](../../../../src/mir6502/preparation.rs) output. Keep the preparation check
   before the final trace snapshot and preserve its diagnostic prefix.
   Preparation-only callers still receive checked MIR. The separate pre-spill
   image and any raw or edited program enter through `finalize_output`
   and retain their original emission diagnostics.

**Exit check.** For each prepared final image, observe two requests and one
full check. On the recorded TN path, initial output and one continuation
should reduce full pre-emission checks from 96 to 94 in this slice alone.
Test a malformed raw input, repeated failure, a different origin,
unresolved helpers and a mutation after preparation. Compare ordered
diagnostics, phase attribution and selected trace artifact with fresh checks.

## Slice 4 — Reuse verification within late decisions

Start with [register copies](../../../../src/mir6502/materialize/register_copies.rs)
and [late cleanup](../../../../src/mir6502/late_cleanup/mod.rs). Give each immutable
baseline and proposal its own input. Pass it through explicit checks,
physical-map requests, [cost measurement](../../../../src/mir6502/materialize/address_values.rs)
and image sizing where they already verify. Keep the first check lazy so
early declines do exactly the work they do today.

For example, the register-copy proposal can first be checked during physical
replay, then checked explicitly, then costed. Require one full verification
on that successful path. Keep the baseline as the source of replay references
and preserve both emission requests. A failed layout still fails the request.

Extend to remaining measured repeats in separate family commits. In
[pointer](../../../../src/mir6502/materialize/pointer_load_sharing.rs) and
[word load sharing](../../../../src/mir6502/materialize/word_load_sharing.rs), split
the all-accepted path from partial restoration. Keep the original borrow
only on the path without edits. Recheck the filtered candidate before use.
Apply the same rule to [spill pruning](../../../../src/mir6502/late_cleanup/pruning.rs).

**Exit check.** Exercise accept-all, partial acceptance, rejection, failed
emission and rollback. Vary physical references on identical MIR and force
inline storage to move. Preserve emission counts, costs, physical checks,
[preservation replays](../../../../src/mir6502/late_cleanup/preservation.rs) and reasons
for declines. Reprofile before extending the work to callee consumers.

## Slice 5 — Share rewrite summaries at the point of use

Keep the existing candidate guards. Build the plain bundle where the first
consumer needs it and lend it with its [source program](../../../../src/mir6502/late_rewrite.rs)
to subsequent consumers.
Migrate one transaction per commit in the order supported by slice 1.

| Transaction | Share | Recompute or keep separate |
|---|---|---|
| Register copies | Baseline discovery, observable accumulator comparison and baseline replay | Proposal exits and map-dependent proofs |
| [Pointer retention and promotion](../../../../src/mir6502/materialize/pointer_retention.rs) | Initial baseline facts with the old exit check, proposal facts with replay when `proofs` is the proposal | Replay rewrites the baseline using proposal proofs. Rebuild `CallWrites` and scratch observations for the replay map |
| Pointer and word load sharing | Baseline discovery and replay, initial and final proposal exits on the unedited path | Rebuild after restoring any routine. Isolate `with_precise_entry_flags` from plain consumers |
| Late cleanup | Baseline logical discovery, physical deletion, contract comparison and replay | Analyze the actual post-deletion input to [register reuse](../../../../src/mir6502/late_cleanup/register_reuse.rs) and the final candidate independently |

Keep the [frozen batch rules](../../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md#frozen-summaries-during-a-rewrite-batch).
Avoid cloning a whole bundle merely to add entry flags without measuring that
cost. Keep a fresh solve where ownership or policy remains unclear.

**Exit check.** Assert one plain build per migrated immutable input with
multiple consumers. Change a descendant's writes, an observable accumulator
exit, a machine operand, backing or a home while retaining the same IDs.
Test pointer replay with different baseline and proposal effects, partial
restoration and precise entry flags for different subsets. Compare full
bundles, compatibility decisions, fallbacks and returned MIR with fresh runs.

## Slice 6 — Qualify correctness and compile time

- Compare fresh, verification-only reuse, rewrite-only reuse and both on TN.
  Isolate slice 2 against its parent. Use the same compiler inputs, options,
  runtime and origin for each pair. Require identical diagnostics or complete
  `CodegenOutput`, XEX, maps, relocations, selected routines and decisions.
  Compare traced and untraced output and check trial and replay counts.
- On the pinned optimized cartridge input retain **9,427 bytes**, the recorded
  hash, four core runs, zero tail retries, one 9,904 → 9,427 byte placement
  trial, 81 emissions, 486 layout probes and 11 preservation replays.
  Report actual reductions in full verifier runs and callee solves by policy,
  including nested work.
- Use the [prior qualification matrix](../../../benchmarks/6502-placement-and-callee-analysis/README.md#other-effects).
  Cover TN, TNDBG and SORT on both runtimes, the cartridge controls including
  the non-graphics suite, a small shifted-origin case, conservative settings
  and staged placement with early analysis. Compare each to its own reference.
- Time prebuilt release binaries without tracing or probes. Warm up and
  alternate at least four paired runs. Record raw samples, medians, paired
  differences and peak memory. Repeat noisy comparisons. Keep extensions
  that reduce measured work and improve TN beyond run-to-run variation
  without unexplained control regressions. Keep timing thresholds out of CI.
  Report repeats outside the chosen lifetimes for separate consideration.

### Checks for implementation commits

Run affected targets during each slice. Before final qualification run the
full MIR6502 suite, including ABI, MADS reconstruction, relocation, runtime
and cross-platform fixture checks. Exercise LF and CRLF through any changed
text instrumentation path. Use the measured images or prove byte identity
with the images used by the VM tests.

| Scope | Focused targets |
|---|---|
| Library | `mir6502::verify`, `mir6502::emit`, `mir6502::preparation`, `mir6502::late_cleanup`, affected materializers and `mir6502::analysis::known_callees` |
| Integration | `mir6502_phase_trace`, `mir6502_register_copy_forwarding`, `mir6502_pointer_retention`, `mir6502_pointer_load_sharing`, `mir6502_word_load_sharing`, `mir6502_late_cleanup`, `mir6502_late_register_reuse`, `mir6502_late_spill_pruning`, `mir6502_callee_entry_flags`, `mir6502_parameter_homes`, `mir6502_call_abi` |
| [VM tests](../../../../tools/vm-runtime-tests/tests) | `callee_facts`, `callee_entry_flags`, `register_copy_forwarding`, `pointer_retention`, `pointer_load_sharing`, `word_load_sharing`, `late_private_store_cleanup`, `late_register_reuse`, `late_spill_pruning`, `parameter_homes`, `tn_dispatch`, `placement_trials` |
