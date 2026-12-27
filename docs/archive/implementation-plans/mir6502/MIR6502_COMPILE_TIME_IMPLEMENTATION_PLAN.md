# MIR6502 implementation plan for faster optimized builds

**Implemented.** The [qualification report](../../../benchmarks/6502-compile-time/README.md)
records the results and reproduction steps. Optimized TN now uses two
comparison runs and one placement continuation, retaining the 9,427-byte
cartridge image and the faster search and print loops. Post-home snapshots
build facts on demand. The callee solver schedules affected callers for
rewrite and source-home analysis. A median below five seconds on the
reference machine is the longer-term goal.

## Evidence and budget

The [analysis reuse qualification](../../../benchmarks/6502-analysis-reuse/README.md)
measured a 10.994 s median on optimized cartridge TN at `$2C00`. A follow-up
experiment used the same Rust source fingerprint at `9a9e8b42`, including
the recorded local changes. A temporary copy of the
[placement driver](../../../../tools/compare6502/placement_trials.rs) changed only
`enable_captured_byte_comparisons` in policy D. After warming both settings,
two serial pairs ran in opposite orders on the same Apple M1 Pro.

| Captured comparisons | Pair 1 | Pair 2 | Median | XEX bytes |
|---|---:|---:|---:|---:|
| Enabled | 11.113 s | 11.055 s | 11.084 s | 9,427 |
| Disabled | 7.475 s | 7.453 s | 7.464 s | 9,445 |

The 3.62 s difference measures turning off the entire feature. It includes
changes to downstream work. The [earlier profile](../../../benchmarks/6502-tn-reprofile/README.md#cost-by-compiler-decision)
put each core run at about 1.8 s. Remeasure after each change. The earlier
23,927 post-home snapshots include work inside comparison trials, so their
cost cannot be added to the feature-off difference.

The [original comparison measurements](../../../benchmarks/6502-direct-comparisons/README.md)
explain why the optimizer should stay enabled. Three routines each saved six
bytes. The search loop used 11.3% fewer cycles in the measured case. A fourth
routine grew by 26 bytes when the rewrite displaced an existing dual-indirect
comparison. These are historical observations to reproduce on the current
compiler.

## Decision boundary

The original [selector](../../../../src/mir6502/materialize/captured_comparisons.rs)
materialized the original, tried every legal capture, and restored routines
whose code or homes grew. Partial acceptance required materializing the
filtered program again. TN then ran the core once more for parameter placement.

**Use local evidence to decline a competing rewrite before the first
proposal.** Keep exact costing for the surviving set. On the measured TN
case the intended sequence is the baseline, a three-routine proposal and
the placement continuation. This removes the four-routine trial. It still
measures the three-routine result in its actual combined layout.

The local rule establishes a preference between two legal alternatives.
It cannot guarantee which one would win after allocation on every input.
Check for missed wins against the enabled reference, including cases where
the other passes prevent the predicted alternative from firing.

Preserve the [comparison contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md)
and the [existing legality proofs](../../../../src/mir6502/rewrite/pilots.rs).
Local byte estimates cannot establish final home sizes, zero-page use or
branch distances. Removing the baseline for a nonempty proposal would
require equivalent evidence for those checks or a separate change to the
profitability contract. Keep that decision outside this plan.

## Slice 1 — Establish the reference and test the local decision

1. Extend the [scratch probe](../../../benchmarks/6502-tn-reprofile/instrument.py)
   and [comparison driver](../../../benchmarks/6502-analysis-reuse/driver.py).
   Record source and input hashes, configuration, origin and runtime.
   Keep the current enabled compiler as the reference and the disabled
   setting as a separate control. Use a fresh paired baseline if the source
   fingerprint differs from the [recorded tree](../../../benchmarks/6502-analysis-reuse/measurements.json).
2. Count baseline, unfiltered, filtered and reporting runs separately from
   placement continuations. For each routine, record legal sites, competing
   plans, code bytes, ordinary homes, final selection and reason. Record
   the whole image and occupied zero-page (ZP) set for each trial. Keep
   probes out of production and out of timed builds.
3. On the original immutable pre-home routine, check which legal capture
   sites overlap a proven dual-indirect BYTE plan at the same branch.
   Compare the prediction with the alternative actually chosen during
   baseline lowering. Earlier core passes can change the available shapes.
   Run this comparison on TN, TNDBG, the mixed `Keep`/`Pair` regression
   and the [comparison corpus](../../../../src/mir6502/materialize/captured_compare_measurements.rs).

**Exit check.** Reproduce the four legal TN routines, three accepted, three
comparison runs, one placement continuation and zero callee tail retries.
Identify any profitable routine that the proposed rule would exclude.
Narrow the rule or leave those shapes on the existing path. Never match
routine names or infer success from a candidate count.

## Slice 2 — Recognize an overlapping dual-indirect comparison

- Start with a routine containing one proven capture site. Require an
  alternative that consumes the same two byte reads and comparison, defines
  the same branch condition and produces `MirOp::CompareIndirectBytes`.
  Match the block, operation ranges and definitions within one generation.
- Share the existing [dual-indirect matcher](../../../../src/mir6502/materialize/compare_branch.rs)
  and the proof checks in `discover_dual_indirect_compares_impl`. Use a
  typed distinction for the five-operation pointer-load form. Exclude
  indexed alternatives, unrelated windows and matches based only on the
  reporting string. Restrict discovery to candidate blocks.
- Check the actual frame, pointer sources, offsets, resident pairs,
  scratch conflicts, removed definitions and applicable liveness proofs.
  Leave the original operations for the normal dual-indirect pass to
  validate again. Do not install its replacement early.
- Preserve capture availability, ordered reads, exclusive condition use,
  loaded-temp death, dead outgoing machine state and the transaction's
  invalidation rules. Multiple sites, ambiguous competition or unavailable
  evidence retain the normal trial. Keep the rule observational in this slice.

**Exit check.** Exercise both unsigned predicates, a genuine competing
pair, an independent profitable site, extra uses, mismatched offsets,
resident and conflicting pointer pairs, indexed loads, effects between
reads and a mixed routine. The classifier must leave MIR, diagnostics and
selection unchanged. Confirm its cost is small relative to a saved run.

## Slice 3 — Filter the proposal and keep the final cost checks

1. Separate legal routines, locally declined routines, trial participants
   and final acceptances. Preserve the existing feature and peephole guards.
   Use one selection path for all report modes. Keep the explicit report
   replay separate from the normal compile-time budget.
   Construct the proposal from the original with only the participating
   routines changed. With no participants, materialize the original once.
2. For a nonempty proposal use the existing baseline and
   [cost measurement](../../../../src/mir6502/materialize/address_values.rs). Compare
   emitted code and ordinary homes separately per participating routine.
   Restore growing routines from the original. If none survive, return the
   baseline. If only some survive, rematerialize and remeasure the edited
   program. When all survive, reuse the successful measurement of that
   exact proposal and avoid the duplicate cost emission.
3. Still require no growth in combined emitted bytes, no growth in either
   per-routine metric for survivors and an occupied ZP subset of the
   baseline. Preserve baseline diagnostics. A failed trial, missing cost,
   failed final check or failed recheck returns the complete valid baseline.
   Never splice independently materialized routines into a finished image.
4. Return the selected [prepared program and checkpoint](../../../../src/mir6502/preparation.rs)
   together. Resume parameter placement from that input. Preserve helper
   resolution, verification, observable memory checks and rollback. Avoid
   repeating upstream searches during placement.
5. Keep legal-site and applied counts meaningful. Give local competition
   its own decline reason and reserve final-cost declines for actual trials.
   Keep trace decisions over the original candidate set. Reporting modes
   must select the same program and reproduce the selected statistics.
   Document the reason and priority in the existing comparison contract.

**Exit check.** Cover no candidates, all locally declined, all accepted,
partial restoration, rejection, failed emission and a combined layout that
invalidates a tentative win. Check branch relaxation, ordinary homes and
fixed and allocated ZP separately. On optimized TN with reporting off,
require **four → three total core runs**, three accepted routines, the
same 9,904 → 9,427 byte placement
decision, one continuation and zero tail retries. Check the original and
selected XEX, map, relocations and routine decisions against the reference.
Account explicitly for removed trace events and the new decline reason.

## Slice 4 — Reduce work inside each remaining post-home round

Reprofile after slice 3. In the [post-home driver](../../../../src/mir6502/rewrite/driver.rs),
count rounds by family, candidate and mutation counts, and which
[snapshot facts](../../../../src/mir6502/analysis/posthome.rs) discovery and validation
actually query. Time home definitions, liveness and machine values
separately. Distinguish an empty discovery from a round that still needs
facts to prove a rejection.

Start with the largest measured source of unused work. For a family with
a cheap necessary shape test, skip discovery only when that test rules out
every candidate and preserves diagnostics. For widely unused facts, build
one field on first query within the same immutable snapshot. Keep CFG
validation eager. Start with home definitions if the new profile supports
it. Make each independently useful change a separate commit.

End reuse on any edit or change to the routine generation, callee facts,
entry targets or memory map. Keep map construction and physical proofs
specific to each layout. Avoid a cross-pass cache. Compare against eager
construction on no-op, blocked, changed and replayed routines.

**Exit check.** Record fewer actual fact builds and a paired time saving.
Require identical plans, blocked reasons, invalidation, diagnostics and
selected output. Drop changes whose overhead consumes the saving.

## Slice 5 — Revisit only affected callers within a solve

Measure the [solver](../../../../src/mir6502/analysis/known_callees.rs) again. The
analysis reuse build evaluated 31,280 routine summaries in 460 rounds.
Record which summaries changed and which routines read them. Start with
the rewrite policy and retain the full solver as a differential reference.

1. Audit summary lookups in machine values, preservation, reads and writes.
   Build a conservative reverse dependency relation for the current solve.
   If a dependency cannot be bounded, revisit that consumer every round
   or keep the full solve. Direct call targets alone need justification.
2. Start with all non-machine routines. Read the previous round's summaries
   throughout each round. Schedule every consumer of a changed summary for
   the next round, including self edges and recursive groups. Keep stable
   routine order, conservative initial facts and the existing round limit.
3. Reset scheduling for every solve, including the second solve after
   handler discovery. Preserve its existing starting summaries. Keep
   [policy and validity boundaries](../../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md#summary-validity-across-transformations)
   for rewrite, successful-return and origin-specific facts. Extend to
   another policy only after measuring it and proving its dependencies.

**Exit check.** Compare complete summaries with the full solver after each
round in a scratch build. Cover long chains, unrelated leaves, diamonds,
recursion, changed descendant effects, indirect calls, native code, handler
contexts and overlapping storage. Require fewer routine evaluations, equal
facts and a measurable net improvement including dependency construction.
Do not carry solver state between MIR programs.

## Qualification and stopping criteria

- During each slice use the affected MIR6502 tests. Start with
  [captured comparison proofs](../../../../src/mir6502/materialize/captured_compare_tests.rs),
  the mixed selector regression, `mir6502_direct_comparisons`,
  `mir6502_parameter_pointers` and `mir6502_phase_trace`. Follow snapshot
  and solver changes with their rewrite, callee, ABI and placement consumers.
- Run the [direct comparison VM tests](../../../../tools/vm-runtime-tests/tests/direct_comparisons.rs)
  with raw and optimized NIR, both runtimes, LF and CRLF, page crossings,
  aliases and hardware reads. Generate fresh artifacts with
  `captured_compare_measure_corpus` before running the ignored
  [TN search and print oracle](../../../../tools/vm-runtime-tests/tests/direct_comparison_measurements.rs).
  Check cycles against the enabled reference. Exercise TN dispatch and
  parameter pointer homes on the selected images.
- Before final qualification run the full affected MIR6502 suite, including
  MADS reconstruction and relocation. Test changed text probes on LF and
  CRLF inputs. Repeat the [13 release comparisons](../../../benchmarks/6502-analysis-reuse/README.md#output-and-correctness).
  Check traced and untraced output, diagnostics, complete code generation
  results, decisions and exact XEX bytes. Investigate any divergence before
  enabling a change.
- Time prebuilt uninstrumented release binaries with the same inputs,
  options, origin and runtime. Warm both, alternate at least four serial
  pairs and repeat noisy controls. Record samples, medians, paired deltas,
  peak memory and work counts for TN, SORT and Dijkstra. Compare each slice
  to its parent and the final compiler to the original enabled reference.
  Keep improvements that exceed run-to-run noise without unexplained
  regressions. Publish measurements with the plan. Keep timing out of CI.
