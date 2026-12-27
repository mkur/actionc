# MIR6502 optimization goals implementation plan

Implemented · 25 December 2026 · [Design](../../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md)
· [Code generation profiles](../../../CODEGEN_PROFILES.md)
· [Qualification results](../../../benchmarks/6502-optimization-goals/README.md)

**Deliver the three goals through the existing inliner first. Then let
size builds share repeated address calculations.** The first milestone
is a usable compiler, runner and inspection tool after slice 5. The
second is a qualified size optimization across routines after slice 8.

Commit each numbered slice with its focused tests. Use the same policy
for cartridge and standalone. Omission and explicit `balanced` must keep
today's output, trial counts and emission counts. Leave SemIR, NIR, source
syntax, the ABI, placement policy and sample sources unchanged.

## 1. Establish controls and carry the goal through MIR6502

* Before editing the compiler, record the revision, local changes,
  toolchain, release settings, sources, origins and runtimes. Build the
  [30 control images](../../../benchmarks/6502-constant-scaling/images.csv) and
  [TNDBG](../../../../samples/tn/modern/TNDBG.ACT) on both runtimes. Keep large
  artifacts under an ignored build directory. Save hashes, maps,
  relocations, listings, allocated ends and [work counts](../../../MIR6502_PHASE_TRACING.md).
  Compare builds from the same source tree throughout.
* Define `OptimizationGoal::{Size, Balanced, Speed}` in the
  [compiler API](../../../../src/compiler/mod.rs). Give
  [Mir6502Config](../../../../src/mir6502/passes.rs) a concrete goal. Initialize
  both constructors to `Balanced` and preserve their distinct pass
  switches. Use explicit backend configurations in tests until slice 5.
* Factor the duplicated configuration construction in `compile_mir6502`
  and both [inspection paths](../../../../src/cli.rs) into one builder. Preserve
  the launch handler, default vector and integer output settings.
  Check config copies through [checkpoints and resumed selections](../../../../src/mir6502/preparation.rs).
  Include the goal in any key that reuses a selection. Retain the
  existing lifetime of raw measurements for an identical input.

**Exit check.** All three internal settings still reproduce the controls.
Check the conservative configuration, disabled peepholes, caller-supplied
switches, tracing and replay. No new emission or materialization.

## 2. Compare measured candidates without changing selection

Add a small MIR6502 comparison function and table tests for every row of
the [decision table](../../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md#choosing-between-legal-candidates).
Keep legality, cost collection, growth accounting and the existing
balanced decision in their selectors. Pass only evidence for a legal
candidate to the comparison. Return a decision and a reason.

* Use signed candidate-minus-selected byte deltas. Count the entire
  linked image at the same origin and runtime. [Atari packaging](../../../../src/codegen/output.rs)
  currently adds 12 invariant bytes. Check the length calculation against
  actual XEX output. A caller delta and the cumulative charge are separate
  quantities.
* Retain the occupied end from the converged [allocation plan](../../../../src/mir6502/emit.rs)
  in the emission summary, including deferred globals and routine slots.
  Use checked, widened end arithmetic. Decline a new size decision on
  overflow, unavailable evidence or increased extent. Carry the scalar
  into the [inline image](../../../../src/mir6502/materialize/inlining_cost.rs)
  on its existing plain emission. Avoid building a physical inventory
  just to measure a length.
* Distinguish proved improvement, equality, penalty and uncertain timing.
  Preserve conservative bounds as bounds. Keep failed correspondence
  outside the comparison. Exact ties retain the selected artifact.
  Only selectors that explicitly allow slower code may spend cycles for
  a strict size win.
* Extend opt-in [traces](../../../../src/mir6502/trace.rs) with goal, selector,
  signed image delta, occupied end, cycle evidence, proposed and committed
  charge and decision reason. Leave unmeasured fields absent or null.
  Preserve existing event meanings and regular CLI output.

**Exit check.** Cover a shrinking image with a growing caller, a smaller
XEX with more deferred RAM, exact ties, missing facts, address-space
boundaries and an invalid candidate that appears profitable. Test
disabled and truncated tracing. The comparison performs no emission.

## 3. Make scalar leaf inlining honor size

* In the [path walk](../../../../src/mir6502/materialize/inlining_cost.rs), separate
  incomplete proof from a completed comparison that misses the current
  four-cycle minimum per site. Preserve the balanced early return and
  reporting. For a smaller size candidate, continue through every region,
  including regions with no expanded sites. Check exits, ordered helper
  calls, input witnesses, private renamings and relocation penalties.
  Retain the walk's fuel and cycle limits.
* Never interpret `None` as a legal slow expansion or `Some(0)` as equal
  timing. A negative lower bound alone cannot prove a slowdown. For a
  strict size win allow inconclusive **timing** only after all structural
  checks succeed. An unsupported walk still declines. For equal bytes
  require a proved cycle win across corresponding paths. Reject growth.
* In [group selection](../../../../src/mir6502/materialize/inlining.rs), apply the
  check against the latest selected image. Retain automatic and requested
  eligibility, requested priority, surrounding-routine checks, all
  original bodies and existing expansion limits. Keep `INLINE` a
  preference. Check each permitted helper placement independently.
  Advance the input, prepared result, image, helper order and ledgers
  together only on acceptance.

**Exit check.** Add a missed timing threshold followed by a mismatched
helper in a later region. Require rejection under every goal. Exercise a
valid slower saving, an equal-size win, a retained last callee, a growing
`INLINE` request, a declined layout retry and exact winner replay.
Extend the [scalar VM cases](../../../../tools/vm-runtime-tests/tests/inline_scalar.rs)
to compare results, public stores, effects and stack balance.

## 4. Allow bounded growth for speed

Use one limit lookup for the automatic estimate, actual expansion and
requested helper placement retries. Keep [leaf eligibility](../../../../src/mir6502/analysis/leaf_routines.rs)
independent of the lookup. Qualify the following initial allowances.

| Group | Per site | Per caller | Per program |
|---|---:|---:|---:|
| Automatic, balanced or size | 32 | 128 | 256 |
| Automatic, speed | 192 | 512 | 1,024 |
| Requested, every goal | 192 | 512 | 1,024 |

* Retain the existing charge, the larger of positive image growth and
  positive caller growth. Keep separate automatic and requested accounts,
  the 1,280-byte combined ceiling and the net growth check against the
  initial image. A shrink never refunds a charge.
* Preserve the eight-site group cap, 16 trial slots per class, estimate
  margin and slot accounting, including early declines and placement
  retries. Never grant automatic leaves requested-only operations.
* Require a proved cycle improvement for same-size or growing speed
  candidates. For smaller ones require evidence of equal or better
  timing. Check each affected region, including relocated helpers.
  An aggregate saving cannot mask a regressing path.

**Exit check.** Test each inclusive boundary and one byte beyond, mixed
classes, cumulative exhaustion, rollback and the early estimate versus
full trial. Start with the [existing over-budget fixture](../../../../src/mir6502/materialize/inlining_trial_tests.rs).
Find a generic eligible group whose growth alone prevents balanced
selection. Require a measured speed win on linked code and equal results
for all byte inputs. Check selected reuse against forced replay.

## 5. Expose one public setting across the three tools

Carry `Option<OptimizationGoal>` through `CompileOptions`,
`with_optimization_goal`, `CompileRequest` and source-setting resolution.
Validate an explicit value against the resolved target, profile, backend,
runtime and requested output before defaulting omission to `Balanced`.

| Entry point | Work and acceptance |
|---|---|
| [actionc](../../../../src/cli.rs) and [library](../../../../src/compiler/mod.rs) | Match object bytes and source listings through mode, explicit profile/backend and source-selected MIR6502. Keep `-o` independent. |
| [actionc-run](../../../../src/runner/mod.rs) | Use the same flag parser and compile options. Check the packaged executable through `--no-run` without launching an emulator. Preserve OS-native paths. |
| [actionc-emit](../../../../src/cli.rs) | Keep its profile/backend syntax. Forward the goal to materialized MIR, final generation and traced generation. Reject tokens, link plans, SemIR, NIR, statistics and raw MIR dumps. |

Accept `--optimize-for value`, `--optimize-for=value` and case-sensitive
`-Os`, `-O2`, `-O3` for size, balanced and speed respectively. Normalize
before checking repeats. Accept identical goals and reject conflicts in
either order, unknown or missing values and reserved spellings including
`-O0`, `-O1` and `-Oz`. Reject explicit goals, including `-O2`, on classic
and native paths before dispatch or writing files. Preserve source
defaults, classic `--mode optimized`, native controls and the 65816 driver.

**Exit check.** Exercise the [API](../../../../tests/compiler_api.rs),
[compiler](../../../../tests/actionc_cli.rs), [runner](../../../../tests/actionc_run_cli.rs),
[inspection](../../../../tests/cli_emit_modes.rs) and [native](../../../../tests/native_cli.rs)
tests. Use one fixture with distinct selection outcomes to catch dropped
options. Check both runtimes and error exits. Update help, the main
README and profiles guide. Describe only the delivered inlining behavior.

## 6. Identify repeated, safe address setups

Start a private MIR6502 selector operating on the winning
[Executable](../../../../src/mir6502/preparation.rs). Gate it on size, peepholes
and an internal outlining switch, off until qualification. Keep discovery
read-only. Use the existing final traversal to retain only the needed
operation offsets. A trace or disassembly cannot establish identity.

* Start with scale-two `MaterializeIndexedAddress` for
  [ScaledIndirectIndexedY](../../../../src/mir6502/ir.rs). Keep the index load
  at each caller. Share the straight-line suffix beginning at `ASL A`
  in [emit_scaled_y_index_plus_base_to_pointer](../../../../src/mir6502/emit.rs).
  Leave the following indirect load or store at its original site.
* Key sites by routine, block and operation index. Group by identical
  typed recipe, ordinary base storage and offsets, relocation kind and
  target, resolved pointer pair and effects. Prove matching A input,
  scaled Y, ninth-bit carry, pair writes, X preservation, final A and
  flags. Retain the caller's scaled-Y offset state. Exclude overlapping
  ranges, interior entries, barriers, volatile or hardware access,
  calls, machine code and uncertain placement.
* Require evidence for two transient return-address bytes and no
  observable stack alias. One way to bound peak stack use is to find
  an existing non-tail `JSR` that dominates the site at the same stack
  depth. Prove a balanced intervening stack and check interrupt and
  callback assumptions. Separately exclude exposed stack reads and
  writes. Restoring SP alone cannot prove the overwritten bytes dead.
  Decline uncertain sites and record exclusions to assess coverage.
* Rank by estimated saving `N × (L − 3) − (L + 1)` for N sites of L
  shared bytes. Use stable IDs to break ties. Select at most one positive
  group. Validate the estimate of 216 bytes for 21 copies of a 14-byte suffix
  independently of any sample or symbol name.

**Exit check.** Discover a legal group across routines with distinct
index producers. Test the break-even boundary, different base identities
at equal addresses, mismatched ZP pairs, stack observers, interior
fixups and stale sites. Inventory TN and TNDBG. No output change or trial.

## 7. Finalize one outlined group and validate the result

* Run once after [image selection](../../../../src/mir6502/mod.rs) and before
  loop layout. The implementation uses this order so rotations are
  priced at their actual addresses after any code shrink. Reuse the
  selected executable as the control. Carry a checked, immutable site
  plan into a fresh candidate
  finalization. Keep the helper private to the backend and outside the
  inlining census. The materialized MIR dump still shows address setup.
  Final listings, maps and traces show the actual calls and helper.
* Share the suffix emitter between inline and helper forms. Use a
  relocatable `JSR` at each selected site and one helper ending in `RTS`
  at a closed code boundary. Resolve labels and storage through the
  normal emitter. Use the same plan in size probes, relaxation and final
  emission. Check that every planned site is realized exactly once.
  Keep the entry point, public signatures and runtime bindings intact.
* Verify the private plan against the exact MIR and origin. Give the
  trial its own layout evidence. Check helper and caller instruction
  ranges, relocation targets and addends, branch destinations, physical
  homes, deferred allocation movement and protected execution ranges.
  Replay affected [placement](../../../../src/mir6502/parameter_homes/physical.rs)
  and [earlier rewrite proofs](../../../../src/mir6502/late_cleanup/preservation.rs)
  against the new layout. Retain required witnesses with the winner.
  Recheck any affected [loop layout](../../../../src/mir6502/loop_layout/validation.rs)
  guarantees. Decline if a necessary proof cannot be repeated.
* Accept only a strict linked XEX saving with no increase in occupied
  extent. Publish the entire winning artifact including trace ownership.
  On failed finalization, invalidation, tie or growth, return the original
  executable intact. Never rerun placement or try a second group.

**Exit check.** Compare inline and outlined execution for all 256 indices,
page crossings, both word lanes, reads and writes, live registers, flags,
stack and guard bytes. Force failed replay, branch relaxation, wrong
fixups and a lost saving. Check relocated MADS listings and trace
selection on success and rollback. Require zero extra emissions without
a proposal and at most one extra whole-program emission otherwise.
Count ordinary branch relaxation probes separately.

## 8. Qualify and enable both strategies

Repeat the slice 1 measurements with one goal per invocation. Compare
size with outlining off and on to isolate the helper's contribution.
Publish reproducible commands, per-image results and decline reasons
under `docs/benchmarks/6502-optimization-goals/`.

| Check | Release criterion |
|---|---|
| Default and balanced | Omission, `-O2` and long-form balanced match the original images, maps, relocations, selections and work counts. |
| Size | Demonstrate a linked saving on a generic repeated-address fixture. Measure TN and TNDBG at `$2C00`, including XEX, occupied end, copy space, directory cycles, [panels and file copies](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs). Explain any missed sites or regressions. |
| Speed | Demonstrate a real cycle win within budget. Check counted loops, Plasma, Unlimited Bobs and flight kernels at two suitable origins using [page-aware measurements](../../../benchmarks/6502-word-results/qualification.md). Review every growth and slowdown before fixing the provisional limits. |
| Compiler work | Compare trials, materializations, emissions and release build timings for TN and Mr. Robot. Attribute extra work to admitted trials. Trace filtering and truncation must leave winners and counts unchanged. |

Use the [backend qualification commands](MIR6502_LOOP_LAYOUT_IMPLEMENTATION_PLAN.md#7-qualify-both-runtimes-and-decide-the-default)
for the MIR6502 library, integration and VM/runtime suites. Cover both
runtimes, including ABI, relocation, [listing reassembly](../../../../tests/mads_listing.rs),
[phase traces](../../../../tests/mir6502_phase_trace.rs) and CLI regressions.
Reassemble at the original and a second origin. Separately recompile
at the second origin to exercise fresh placement and branch decisions.
Check changed host-text fixtures through LF and CRLF paths, rebuilding
embedded fixtures in an isolated CRLF checkout where needed. Compare
binary and ATASCII fixtures exactly.

Enable the qualified outline switch in the optimized configuration
under the size gate. Confirm that the public `-Os` build matches the
qualified explicit configuration. Update the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md),
user documentation, trace guide and design status. Record measured
limits and remaining exclusions. The TN listing experiment is a reference
point. Its broader 330-byte saving includes other helpers, including
indirect reads, which remain outside this plan.
