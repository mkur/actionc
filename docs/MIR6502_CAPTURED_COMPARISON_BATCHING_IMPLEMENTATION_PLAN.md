# Batch captured byte comparisons in MIR6502

30 December 2026 · Implementation plan · Modern Atari 6502 · Standalone `-O2`
· [Procedure design](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#tn--comparison-selection-through-a-call-boundary)
· [Time audit](benchmarks/6502-standalone-time-audit/README.md)

**Completed.** The [release comparison](benchmarks/6502-captured-comparison-batching/README.md)
qualified batching on the initial zero-page path. Paired savings were
140 ms on TN and 151 ms on full Mr. Robot. The mixed case needed one
additional pass and took 1.2 ms longer. Other configurations retain
their existing selectors.

**Goal.** Keep the existing legality checks for each routine. Try all
eligible captured byte comparisons in one call to
[`Driver::patch`](../src/mir6502/selection/region.rs#L47). If the group
fails, let the current selector choose the individual winners.

The [audit](benchmarks/6502-standalone-time-audit/breakdown.csv) measured
147 ms for three passes over all TN routines during core trials and
543 ms for five passes on full Mr. Robot. The `procedure-capture` events
show that every comparison trial won on these inputs.

| Standalone input | Accepted routines | Comparison trials | All core trial passes | Reference XEX |
|---|---|---:|---:|---:|
| TN | 51, 52, 15 | 3 → 1 | 3 → 1 | 9,193 bytes |
| Full Mr. Robot | 66, 2 | 2 → 1 | 5 → 4 | 25,200 bytes |

The other three game trials remain. At the observed average cost per
pass, the opportunity is roughly 100 ms on TN and 110 ms on the game.
Measure the net saving including failed attempts. Routine IDs describe
the reference builds only.

## 1. Isolate the existing selector

Extract the ordered per-routine loop in
[captured comparisons](../src/mir6502/materialize/captured_comparisons.rs#L304)
as the control and fallback. Keep discovery, the baseline and final
reporting shared. Use the actual input after inlining and scalar edits.
Preserve the original read, call ordering and dead-state checks. Leave
`KeepDualIndirect` routines untouched.

**Check** the existing [standalone procedure tests](../src/mir6502/selection/transaction_tests.rs#L462).
Record the ordered decisions, output hashes and work counts on both
applications. Require the extraction to leave them unchanged.

## 2. Try one combined candidate

Use a private experiment switch on the existing initial zero-page
standalone path. Leave other presets and the public CLI unchanged.
Use the control directly for fewer than two participating routines or
an incomplete schedule. Count routines, even when one has several sites.

Build one candidate from the current input and the selected participants.
Patch against the entering winner once with comparison selection disabled.
Keep the existing helper, witness, contract, layout and verifier checks.
Accept the complete group only when all of the following hold.

- Both measurements exist and total bytes do not increase.
- Each participant passes [`does_not_grow`](../src/mir6502/materialize/address_values.rs#L661)
  for code and storage separately against the entering baseline.
- Occupied zero-page bytes remain a subset of the baseline set.

Retain the winning plan and its placement checkpoint once. Emit one
decision per routine. Record group attempts, wins and fallback reasons
separately so one trial remains distinguishable from several winners.

**Check** zero, one and several eligible routines, two sites in one
routine, a preserved call and a dual-indirect sibling. Compare the
group's expansion and checkpoint with fresh expansion of the same edits.
Verify that a successful group triggers one `procedure_tail_replays`
increment and no individual retry.

## 3. Preserve independent winners on failure

On any failed patch, missing cost or rejected group, discard the
candidate and [retain the entering measurement](../src/mir6502/selection/transaction.rs#L339).
Run the control once in its original order, with the original source,
winner and checkpoint. Keep [request-wide work limits](../src/mir6502/selection/work.rs)
and charge the failed attempt. Never publish speculative decisions or
start another batch during fallback.

**Check** a profitable edit paired with a growing sibling, a changed
zero-page set and injected failures during analysis, contract checking
and linking. Compare the surviving decisions, placement, diagnostics
and bytes to a clean control. Verify that earlier edits survive and
subsequent placement can still run.

A combined saving can hide an intermediate increase that the ordered
selector would reject. Include a layout-sensitive case in the comparison.
Run both strategies independently in tests. Investigate any disagreement
before adoption, even if the combined program is smaller.

## 4. Measure and decide

Adapt the [paired release measurements](benchmarks/6502-zero-page-allocation/study.py)
to compare control and batch builds from the same revision. Warm up each
build. Run six serial rounds per input, alternating order and repeating
the control to estimate noise. Time the ordinary CLI through XEX writing.
Collect traces and allocation counts separately. Include a mixed-result
case to quantify the cost of falling back.

Check the [standalone trace integration case](../tests/mir6502_phase_trace.rs#L19)
and compare tracing off, truncated and complete on a group that wins.
Use the [standalone VM loader](../tools/vm-runtime-tests/tests/support/selection.rs)
for [TN directory, panel and copy operations](../tools/vm-runtime-tests/tests/tn_dispatch.rs#L966)
and the [full game frame](../tools/vm-runtime-tests/tests/mr_robot.rs#L860).

**Adopt** only if both applications meet the pass counts above without
fallback, preserve the selected routines, diagnostics, exact XEX bytes
and VM cycles, and show repeatable savings above control noise in both
orders. Require one placement decision, one late pass, one full layout
solve and one encoding. Otherwise keep the control as default and
publish the reason. Keep broader batching outside this experiment.

Commit each slice after its focused standalone checks. Publish the
paired samples, work counts and decision with the final slice.
