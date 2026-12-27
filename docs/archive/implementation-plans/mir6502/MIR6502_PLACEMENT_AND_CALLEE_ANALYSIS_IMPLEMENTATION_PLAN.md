# MIR6502 placement consolidation and delayed callee analysis

**Implemented and [qualified](../../../benchmarks/6502-placement-and-callee-analysis/README.md).**
Optimized builds enable both controls. Staged placement and early publication
remain independently selectable. The conservative preset is unchanged.
The [placement design](../../../MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#consolidating-leaf-and-cross-call-placement-trials)
defines selection and cost. The [callee contract](../../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md#delayed-callee-analysis)
defines publication and recovery inside each core materialization.

## Original experiments and motivation

The [allocation audit](../../../benchmarks/6502-zp-allocation-audit/README.md)
found two different sources of repeated work. Consolidation can eliminate
one complete placement continuation, including late cleanup and emission.
Delayed analysis can avoid repeating the core tail when spill assignment
would invalidate a callee's earlier write set. The latter can help even
when there is no placement proposal.

| TN cartridge experiment at `$2C00` | Core runs | Tail retries | XEX bytes | Seconds |
|---|---:|---:|---:|---:|
| Staged, early | 5 | 5 | 9,544 | 20.33 |
| Skip leaf trial unconditionally | 4 | 4 | 9,544 | 15.75 |
| Staged, delayed | 5 | 0 | 9,474 | 17.75 |
| Skip leaf trial unconditionally, delayed | 4 | 0 | 9,474 | 14.45 |

These are single observations from experimental builds. Unconditional
skipping grew SORT by 44 bytes. The final implementation proves coverage
and checks the entering layout before skipping a leaf executable.
The [final measurements](../../../benchmarks/6502-placement-and-callee-analysis/measurements.json)
include both runtimes and all four policies.

Keep the existing allocators, admission rules, ABI, source ownership,
verification and layout replay. Leave captured-comparison selection,
cross-candidate caching, per-rewrite dependency tracking and more precise
unknown-write analysis out of scope. No SemIR, NIR or emission contract changes.

## Slice 1 — Establish independent controls and baseline measurements

Add two independent opt-ins to the [MIR6502 configuration](../../../../src/mir6502/passes.rs).
Use `enable_placement_consolidation` and `enable_delayed_callee_analysis`,
initially false in both presets. Check explicit config literals and preserve
the settings through checkpoints, upstream trials and resumed materializations.
Keep the conservative preset and existing parent gates intact. No new public
command-line switches are needed.

Use the [placement comparison driver](../../../../tools/compare6502/placement_trials.rs)
to select one configuration per compilation. It applies the modern compiler's
entry-reachable link before lowering the audit programs.
Start from the same optimized preset and override only these two settings.
Record effective settings. Exercise each new path explicitly as it lands.

| Run | Placement | First publication | Comparison |
|---|---|---|---|
| A | Staged | `post-home` | Current reference |
| B | Consolidate when eligible | `post-home` | B against A isolates placement |
| C | Staged | `post-zp-remapping` | C against A isolates publication |
| D | Consolidate when eligible | `post-zp-remapping` | D against C checks placement again. D against B checks publication again. |

Capture A using the [eight audit inputs](../../../benchmarks/6502-zp-allocation-audit/measurements.json).
Pin the source tree including local changes, included files, toolchain,
runtime, origin and options. To reproduce the audit fingerprint, sort Rust
paths by component as in `sorted(Path("src").rglob("*.rs"))`. Check that A
matches the unmodified compiler's output and work counts. Use the same
build and inputs for paired measurements. Reuse earlier results only while
their inputs and behavior remain unchanged. Production compilation always
chooses one path.

## Slice 2 — Prove eligibility without building a leaf executable

Keep selection staged while testing the decision in isolation. Add a small
decision helper beside [`select_placements`](../../../../src/mir6502/parameter_homes.rs)
that returns the covered proposal or the first reason to stay staged.

1. Retain the checkpoint and bounded-alias checks in `select_output`. Require
   `acyclic_call_homes_enabled()`. Zero-call routines participate under this
   gate even with multiple calls disabled. Keep both sequences staged when
   fixed-local sharing has a competing plan. Decide this before forking them
   because the ordinary sequence receives an empty sharing set.
2. Obtain the leaf proposal with `propose_with_layout`. Stay staged if it is
   empty. Check for intervening work on **both** the entering input and
   the proposed leaf input to cover leaf rejection and acceptance.
   Use [`abi_only::propose`](../../../../src/mir6502/parameter_homes/abi_only.rs).
   When handoff is enabled, share the [handoff feasibility checks](../../../../src/mir6502/parameter_homes/handoff.rs)
   without the selected image's inline-storage savings filter. A possible
   handoff, ABI-only proposal or proof needing the missing intermediate
   layout keeps the staged path. Keep the actual staged filters unchanged.
3. Run [`cross_call::propose_configured`](../../../../src/mir6502/parameter_homes/cross_call.rs)
   from the same entering input, executable, memory, checkpoint config and
   origin as ordinary discovery. Let the planner propagate callee reservations
   before choosing caller homes. Never append leaf bindings afterwards.
4. Require two nonempty proposals. For the first implementation, match by
   stable routine ID and require equal typed `MirRoutine` values in both
   proposals for every routine the leaf planner changed. This covers parameter
   identity, register and byte lanes, pointer pairs, SArgs frames, omitted
   captures, removed stores and reservations. Require an additional binding
   in another routine. Missing IDs, partial matches, spill-only work and any
   uncertainty keep the staged path.

Test a covered pair and independently vary a lane, capture, removed store,
reservation, register choice and pointer width. Include the same occupied
bytes with different owners, a live handoff, ABI-only work, disabled gates,
sharing alternatives and reordered routines. Assert no continuation, trial
counter or emission during discovery. Keep tentative trace details separate
from the decisions of the selected path.

A discovery-only probe on the audit sources found exact agreement for
`Instr` and `Fnamecmp`, the only routines changed by the leaf planner in TN
and TNDBG under both Atari runtimes. SORT differed in 11 of 11 routines
changed by the leaf planner on cartridge and 9 of 11 standalone.
Reproduce these decisions through the helper. These
observations predict eligibility only. Use independent controls for safety
and keep all sample names out of the compiler.

## Slice 3 — Submit one covered trial and qualify placement alone

Enable the helper under the placement opt-in. If ineligible, reuse the
unchanged leaf proposal and follow the [staged order](../../../MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#cost-rollback-and-preservation).
Discover cross-call homes and any spill-only opportunity from the actual
selection after handoff and ABI-only processing. Discard any tentative
cross-call proposal made against a superseded input.

For an eligible pair, pass the complete proposal once to `try_proposal` as
`cross-call-homes`. Reuse [`resume_output`](../../../../src/mir6502/preparation.rs),
including spill discovery on the new materialization. Check all affected
callers against expanded facts, including displaced scratch and unchanged
callers. Keep helper resolution, terminal preservation, [relocation checks](../../../../src/mir6502/parameter_homes/physical.rs)
and `select_trial_result`. Require the same routine inventory and a strictly
smaller packaged image via `Executable::improves`.

On rejection retain the entering `SelectedPlacement` intact. Check input,
bindings, reservations, program, memory, costs, output, map, relocations and
trace identity. Never retry a leaf or subset. Run existing unused-capture
selection last on either outcome. Test failures in expansion and replay,
changed inventory, equal and larger images, and a successful saving.
Assert one continuation and one cross-call trial for the pair, independent
of any subsequent unused-capture trial.

Test the cost tradeoff explicitly. A verified 9,960-byte proposal wins
against 10,023 bytes and loses against an already selected 9,935-byte leaf
image. Only the staged run measures that leaf. Record any such lost saving
in the comparison report.

**B against A** must retain byte-identical TN and TNDBG images with one
fewer core run for each runtime. SORT must stay staged on the observed
mismatch and must not grow. Verify VM behavior and review all other size
and work deltas before considering a default change.

## Slice 4 — Delay the first publication inside the existing core tail

Change [`finish_core_callee_tail`](../../../../src/mir6502/materialize.rs) behind
the second opt-in. Preserve the early path. Keep one fresh [`Scope`](../../../../src/mir6502/materialize/callee_scope.rs)
per materialization and the same checkpoint before either policy starts.

| Boundary | Action with delayed analysis |
|---|---|
| `post-home` | Leave the scope unpublished. Pass an explicit `Some(&known_callees)` with `MirKnownCalleeSummaries::default()` to both structural and cleanup groups. Keep mandatory lowering, slot assignment, local proofs and spill remapping. |
| `post-zp-remapping` | After physical slot allocation, call `Scope::refresh` for the first time on the complete program. Use `analyze_for_rewriting` and provide its bundle to call-result reuse. There is no earlier bundle to compare. |
| `post-call-result-zp-reuse` | Refresh before later CFG, register, flag and dead-definition rewrites. Reuse an unchanged bundle. For changed MIR require the same domain and [compatible guarantees](../../../../src/mir6502/analysis/known_callees/contracts.rs). |
| `core-output` | After resolving address consumers, apply the same check against the last published guarantees. |

Audit both early groups, including register reload folding. They must
decline rewrites requiring unavailable native callee facts. Prevent private
reconstruction, substitution of immutable facts or reuse across candidates.
Keep placement analysis, prior proof obligations and terminal replay active.
Trace the first publication separately from a check or a decline.

Use an independent caller with a required reload and a callee whose spill
acquires a physical ZP write. Check that the reload survives, the first
published bundle includes that write and the later consumer can still use
a genuinely preserved value. Reverse routine order. Verify early analysis
still detects the original invalidation and delayed analysis avoids it.

## Slice 5 — Exercise recovery and qualify delayed analysis alone

Use the existing `run_with` boundary to invalidate a consumed guarantee
separately after call-result reuse and at core output. Cover a widened
footprint, a lost machine guarantee and a domain change. Include an
unchanged program and a compatible change. Check both visitation orders.

On failure restore the complete pre-tail program, home-fate records and
selected statistics. Retry the tail once with no scope and conservative
facts throughout. Count both attempts and retain only the selected one's
statistics. Assert no additional placement trial or core materialization.
If mandatory lowering fails again, reject a speculative placement or
propagate a required baseline error. Never switch to the other policy.

**C against A** holds staged selection fixed. On TN and TNDBG, verify
first publication after remapping includes the physical writes in `Pull`
and removes the corresponding retries. Use fixed Mandelbrot to exercise
the same problem without a placement batch. Identify lost early rewrites
and review size and VM results, especially the audit's six-byte Dijkstra
growth, equal-size SORT change and two later retries in the non-graphics
suite. Keep later checks effective even if retries remain. Document any
accepted size tradeoff before enabling delayed analysis.

## Slice 5b — Preserve word-result placement after publication

The first delayed run lost the word-result rewrite in Dijkstra's `Main`
and failed the existing layout census control. Delay that pass until the
checked bundle and remapped layout are available after call-result reuse.
Keep the early policy unchanged and run the pass at most once. Require
the original Dijkstra image and the existing LF/CRLF layout test to pass.
Repeat the delayed measurements and check the affected images in the VM.

## Slice 6 — Check interaction and decide defaults

Run D after B and C have independent results. Recompute eligibility for
the delayed baseline. Repeat the TN, TNDBG and SORT placement gates for
**D against C**. Use **D against B** to attribute changes in retries, code
and time to publication timing. Compare D with A for the total effect.

Force a later callee failure inside a covered trial. Test both a successful
conservative retry and a failed candidate. Verify one placement continuation,
at most one tail retry within it, exact selection on rejection and fresh
facts for subsequent unused-capture work. Include an ineligible staged case
with an accepted earlier stage and a rejected later one.

Require a repeatable reduction in TN compilation time alongside the
expected reduction in core runs or retries. Review the cost to the other
inputs before promotion. Promote only qualified policies in
`Mir6502Config::optimized()`. Record each default decision separately
with the measurements and update both
design notes. Keep a policy off if its safety, output or performance
evidence is incomplete. If only the combination fails, retain a qualified
single policy and document the interaction. Preserve independent reference
settings for regression tests and leave the conservative preset unchanged.

## Slice 6b — Preserve staged placement for observed inline storage

The forwarded numeric pointer control exposed a 13-byte lost leaf saving.
The combined move would relocate a parameter observed in the entering
layout. Reject consolidation before emission when the existing physical
checks cannot rule that out. Verify that staged placement accepts the leaf,
rejects the later move and retains the complete leaf output. Repeat the
placement comparisons with this guard enabled.

## Checks and measurement record

Use focused tests while implementing. Select the affected targets below
and verify that each filter executes tests.

| Scope | Existing targets to extend |
|---|---|
| Selector and continuation | `cargo test --locked --lib mir6502::parameter_homes` and `cargo test --locked --lib mir6502::preparation` |
| Publication and recovery | `cargo test --locked --lib mir6502::materialize::callee_scope` and `cargo test --locked --lib mir6502::analysis::known_callees` |
| Integration | `mir6502_parameter_homes`, `mir6502_parameter_argument_handoff`, `mir6502_cross_call_homes`, `mir6502_parameter_pointers`, `mir6502_phase_trace`, `mir6502_late_cleanup`, `mir6502_call_abi`, `mir6502_callee_entry_flags` |
| [VM runtime tests](../../../../tools/vm-runtime-tests/Cargo.toml) | `parameter_homes`, `parameter_pointer_homes`, `parameter_argument_handoff`, `cross_call_homes`, `home_admission`, `callee_facts`, `tn_dispatch`, `dijkstra`, `huff_dec`, `oscar64_mandelbrot` |

Exercise cartridge and standalone TN, TNDBG, SORT and independent controls.
Include a shifted origin on a small layout-sensitive control. Run all eight
audit inputs in their original cartridge configuration, including KALSCOPE
and Huffman. Execute the measured images in the VM or establish byte identity
with the images under test. Extend the [TN harness](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
where its default compilation would miss an opt-in or runtime. Before
promotion, run the full affected MIR6502 suite, including supported modes,
runtime, ABI and cross-platform fixture checks. Exercise LF and CRLF through
any changed source-loading or instrumentation path.

Record results under `docs/benchmarks/6502-placement-and-callee-analysis/`.

- For each run save input identity, effective config, eligibility or first
  blocker, trial decisions, actual before/after packaged bytes, image hash,
  VM results and the reason for any regression. Compare trace on and off
  within a configuration for identical XEX, map and relocations.
- Record `materializations`, `parameter_home_trials`, `cross_call_home_trials`
  and `emission_invocations`. Separate leaf, handoff, ABI-only, cross-call
  and unused-capture trials. Record first publication, `core_callee_summary_builds`,
  `core_callee_contract_checks`, `core_callee_scope_fallbacks` and the
  boundary and reason for each decline.
- Time prebuilt release compilers without tracing. Warm up, alternate paired
  runs and report raw samples and medians. Check the cost of discovery on
  staged fallbacks as well as time saved on covered inputs. Investigate
  unexplained regressions before promotion. Keep wall time out of CI assertions.
