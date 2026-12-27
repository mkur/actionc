# MIR6502 implementation plan for faster inlining decisions

22 December 2026 · Reference `30f0072d` with existing workspace edits

Slices 1–4 are implemented. See the [measurements and qualification](../../../benchmarks/6502-inlining-cost/README.md)
for the decision on slice 5.

**Reuse the selected program first. Then reduce the number of automatic
inline trials.** Keep inlining enabled in optimized builds. Preserve the
existing emitted-code checks for every expansion that reaches the output.
Commit and measure each slice separately.

## What costs time

The [Mr. Robot practice build](../../../../samples/mr-robot/README.md#build-and-test)
uses standalone MIR6502 at $3000. Three quiet release CLI runs took
10.55, 10.16 and 10.49 seconds. The earlier [12.60-second result](../../reviews/MIR6502_BYTE_PRODUCT_COST_AUDIT.md#compiler-cost)
measured process CPU time during concurrent qualification.

For a separate backend experiment, prepare optimized NIR once. Alternate
`enable_small_leaf_inlining` off and on with all other settings fixed.
Time generation through XEX packaging. All six outputs matched the
[13,024-byte workspace reference](../../../benchmarks/6502-byte-products/images.csv)
byte for byte.

| Backend elapsed seconds | Pair 1 | Pair 2 | Pair 3 | Median |
|---|---:|---:|---:|---:|
| Inlining off | 6.341 | 6.394 | 6.197 | 6.341 |
| Current inliner | 10.039 | 9.704 | 9.698 | 9.704 |

The 3.36-second difference measures the opportunity on this input.
The [inliner](../../../../src/mir6502/materialize/inlining.rs) tries all calls
from one caller to one leaf as a group. Three groups target
[`PLAY.Ladder`](../../../../samples/mr-robot/play.act). Each exceeds its growth
allowance before the cycle check.

| Caller | Sites | Growth charged | Maximum allowed |
|---|---:|---:|---:|
| Climb | 4 | 196 bytes | 128 bytes |
| Jump | 1 | 57 bytes | 32 bytes |
| Walk | 1 | 46 bytes | 32 bytes |

The trace shows two core materializations per group because
[captured comparison selection](../../../../src/mir6502/materialize/captured_comparisons.rs)
prices two alternatives each time. The baseline and final replay also
cost two each. Parameter placement adds two and byte products add one.

| Work on the measured input | Core runs |
|---|---:|
| Current compiler | 13 |
| Return the already selected program | 11 |
| Also avoid one, two or three rejected groups | 9, 7 or 5 |

These are input-specific work targets. The two placement trials and the
byte-product comparison remain enabled. Target a median within 10% of the
matched inlining-off backend on this all-rejected workload, roughly seven
seconds here. Track CLI elapsed time separately.

## Slice 1 — Establish the reference

Use the [existing trace](../../../../src/mir6502/trace.rs) to separate baseline,
candidate, helper-layout, final replay and downstream work. Count actual
core materializations under each attempt. A layout probe can emit again
without running the core. Keep the existing work totals independent of
tracing, filters and journal truncation.

Add a small all-rejected automatic case and an accepted group followed
by a rejection. Reuse the [positive automatic](../../../../tests/fixtures/leaf_inline.act)
and [requested](../../../../tests/fixtures/inline_requested.act) fixtures. Record
the selected MIR, checkpoint availability, site outcomes, charged bytes,
cycle estimates, final listings and XEX. Include a no-candidate control.
Use deterministic work counts in tests. Keep timing outside CI assertions.

## Slice 2 — Return the winning materialization

In `materialize_traced`, the initial `baseline` already owns the
[`PreparedProgram`](../../../../src/mir6502/preparation.rs). Only an accepted
trial advances `current`, `baseline` and `baseline_image` together.
When reporting is off, return that winner after the existing origin
verification. Cover the all-rejected path first, then accepted groups.

- Preserve the selected checkpoint exactly, including guarded or absent
  checkpoints. A later rejected group cannot supply the returned program.
- The winning trial already includes any accepted helper moves. Apply
  them once. Compare requested wide-helper layouts with the old replay
  path before enabling reuse for them. Fall back to replay when the
  selected layout cannot be reproduced.
- Use `stats::reporting_enabled` for both configuration and environment
  requests. Keep the existing reporting replay and suppress speculative
  reports. Preserve the empty-group path. Trace the actual returned
  artifact even when the last attempted candidate lost.

Require equality with the old replay for the program, usable checkpoint
input, helper order, placement decisions and output. Check both the
materialized dump and executable paths. On the reference build expect
13 → 11 core runs with all three rejections unchanged.

The [phase trace test](../../../../tests/mir6502_phase_trace.rs) currently requires
`inline-final-rematerialization`. Replace that unconditional assertion with
two cases. Normal selection returns the winning program without replay.
An explicit diagnostic request still replays it. Retain the assertions
about attempt ownership, equivalent snapshots and traced output equality.

## Slice 3 — Test an early growth estimate for automatic groups

Start with a measurement-only experiment against the unfiltered selector.
At each eligible group, use the **current** baseline
[`Image`](../../../../src/mir6502/materialize/inlining_cost.rs) and that caller's
remaining budget. Work before whole-program cloning. Exclude explicit
`INLINE` requests and helper placement alternatives.

1. Start with `sites × retained body bytes − replaced caller bytes`.
   Use the baseline block ranges to count the leaf once, excluding
   identifiable entry and return overhead. Retain public result stores.
   At each site deduct the call and any argument or result moves the
   expansion can remove. Keep the normal trial if provenance is missing,
   an actual can fold to a constant or the call is a tail transfer.
2. Compare the estimate with the smallest remaining allowance across
   site count, caller, automatic program growth and combined growth.
   Record the estimate, allowance, measured charge and normal decision
   per group. Include small accepted branches, repeated calls, constants,
   discarded results, tail calls and callers near page boundaries.
3. Check every predicted rejection against the full decision. Inlining
   can simplify branches and temporary copies. Measure how much the
   estimate overstates growth per site and leave at least that much
   margin before declining a group. Validate on separate programs and
   origins. This remains a heuristic. Drop or narrow the rule if it
   misses a winning group or costs more than it saves.

## Slice 4 — Skip expensive trials that the estimate rules out

Enable only the validated automatic rule. Keep the [leaf census](../../../../src/mir6502/analysis/leaf_routines.rs),
ordering, caller legality checks and current budgets. Preserve each
skipped group's place in the 16-trial allowance so it cannot change which
later groups get considered. Count full trials and early declines
separately. Charge growth only for accepted groups. Report an estimated
decline distinctly from a measured rejection.

An early decline leaves `current`, the winning program and image, helper
order and growth totals untouched. Every surviving group still goes
through expansion, verification, actual layout and the existing growth,
surrounding-routine and cycle checks. Test mixed accepted and rejected
groups, exactly exhausted budgets, and an eligible seventeenth group.
Compare all site decisions with the unfiltered reference, including later
groups. Keep a test-only way to run that reference.

## Slice 5 — Try caller-local costing only if warranted

Reprofile first. If the measured target is met and rejected trials no
longer dominate, stop. Otherwise identify which remaining groups pay for
unchanged routines. Pilot one automatic byte-only caller at a time.

- Use the existing [materialization stages](../../../../src/mir6502/materialize.rs)
  on a private caller copy. Reuse global facts only with unchanged
  inputs. Check the ABI, storage layout, helper inventory, call effects,
  scratch reservations and pre-home choices. A removed call can change
  those facts even when every other source routine is identical.
- Measure the caller in the baseline layout, including branch relaxation.
  Compare the estimate and work with a real trial across origins. Use
  this path only to decline expensive groups. Require full selection on
  uncertain dependencies or possible wins. Never splice speculative
  machine code into the executable.
- Abandon the pilot if it needs a second lowering pipeline, a general
  incremental compiler or a broad cache to beat the simpler filter.
  Record the remaining cost and the reason.

## Qualification and completion

Preserve the [inlining contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining).
An inline can legitimately grow code to save cycles. Keep the existing
charge of the larger of caller and image growth, retained callee bodies,
public stores, single evaluation of arguments, helper barriers and the
four-cycle minimum saving per expanded call. Keep the separate final
byte-product image comparison intact. No language, NIR or ABI changes.

- Run the affected MIR6502 inliner, cost, checkpoint, placement, trace
  and byte-product library tests. Include the [CLI reports](../../../../tests/mir6502_leaf_inline_cli.rs)
  and phase trace integration tests. Check explicit and environment-driven
  reporting, disabled optimization and trace truncation.
- Exercise both runtimes in the VM with [scalar inlining](../../../../tools/vm-runtime-tests/tests/inline_scalar.rs),
  [Q4.12](../../../../tools/vm-runtime-tests/tests/fixed_q4_12.rs) and
  [Mr. Robot](../../../../tools/vm-runtime-tests/tests/mr_robot.rs). Preserve the
  [requested helper-placement wins](../../../INLINE_Q4_12_VALIDATION.md) at their
  measured origins. Include a profitable automatic control and TN as a
  control for unrelated work. Qualify the full affected backend before
  rollout. Check LF and CRLF through any changed fixture parsing path.
- Compare against the same source tree with the previous selector.
  Separate clean and workspace results. Require identical XEX and listings
  across the [existing corpus](../../../benchmarks/6502-byte-products/images.csv)
  and no lost profitable expansions in the validation set. Investigate
  differences before enabling a filter. If no reliable filter emerges,
  retain exact reuse and report the gap.
- Warm each release build, alternate order across at least three serial
  pairs and measure without tracing or concurrent qualification. Publish
  elapsed and CPU medians, work counts, site decisions and image hashes.
  Compare the optimized build with both the original and the same build
  with inlining disabled. Keep timing targets separate from correctness.
