# MIR6502 implementation plan for lazy pre-home analysis

**Complete.** The [qualification report](../../../benchmarks/6502-lazy-prehome/README.md)
and [measurements](../../../benchmarks/6502-lazy-prehome/measurements.json)
show a median of **3.662 s** for optimized cartridge TN at `$2C00` on the
reference Apple M1 Pro, down from 5.549 s. This meets the four-second
target. The 9,427-byte XEX, complete output, trace events and decision
report matched the eager compiler.

Each pre-home analysis now runs on first use within a single immutable
routine snapshot. CFG validation remains eager.

The [TN profile](../../../benchmarks/6502-tn-post-scheduling/README.md) measured
2.114 s in pre-home snapshot construction, including 1.696 s building
unread results. A separate four-pair release experiment with all six fields
deferred took 5.567 → 3.684 s. That result covers TN only. The table shows
observed demand and the cost of unused work in the eager compiler.
We measured the savings of each slice independently.

| Slice | Analysis | Snapshots built | Snapshots queried | Unread work |
|---|---|---:|---:|---:|
| A | Reaching definitions | 8,679 | 845 | 1,082 ms |
| B | Home liveness | 8,679 | 0 | 209 ms |
| B | Temporary liveness | 8,679 | 0 | 191 ms |
| C | Parameter register availability | 8,679 | 20 | 95 ms |
| C | Use-def index | 8,679 | 873 | 70 ms |
| C | Dominance | 8,679 | 863 | 43 ms |

## Scope and invariants

- Make the change in [PreHomeAnalysisSnapshot](../../../../src/mir6502/analysis/prehome.rs).
  The [rewrite driver](../../../../src/mir6502/rewrite/driver.rs) built 7,112 snapshots
  on TN. Direct callers built another 1,567. Both paths use the same accessors.
- Keep [MirRoutineSnapshot::new](../../../../src/mir6502/analysis/sites.rs) and CFG
  validation eager. Invalid CFGs must fail at construction even when discovery
  asks no questions. Preserve generation and program-point validation.
- Follow the existing machine-liveness pattern. Each field owns a typed
  `std::cell::OnceCell`. Its accessor returns the same shared reference type
  and runs the existing constructor with the snapshot's source and/or CFG.
  Keep initializers independent. Never share a cell across snapshots, including
  retries, replays or edits that reuse a routine ID and generation number.
- Preserve [proof queries](../../../../src/mir6502/rewrite/context.rs), blockers,
  discovery order, fixed-point limits and transaction invalidation. Leave
  post-home analysis, callee scheduling, zero-page placement and emission alone.

## Before slice A

Save an uninstrumented release driver and its outputs from the current eager
tree. Record the source fingerprint, input hashes, toolchain and local edits.
Use the same inputs and local changes for all builds. The [prior
measurements](../../../benchmarks/6502-tn-post-scheduling/measurements.json) include
uncommitted source changes. Establish a fresh baseline if the hashes differ.

The [profile generator](../../../benchmarks/6502-tn-post-scheduling/instrument.py)
and [control](../../../benchmarks/6502-tn-post-scheduling/control.py) match the eager
constructor at `9bda4c24`. Keep that version available for reproduction.
For the new work census, count actual builds inside each `get_or_init`
closure in a scratch copy. Count snapshot construction and first queries
separately. Keep counters and eager comparisons out of production and
timed builds. Check any changed generator on both LF and CRLF inputs.

## Slice A — Reaching definitions

1. Defer only `MirReachingDefinitions::analyze(self.source, self.cfg())`.
   Keep the constructor's CFG binding for the remaining eager fields.
2. Add snapshot-local tests following the [post-home coverage](../../../../src/mir6502/analysis/posthome.rs).
   Check an empty cell after construction and an unused round. Compare the
   first result with the direct eager analysis and check that repeated calls
   return the same reference. Machine liveness must remain uninitialized.
3. Exercise a unique dominating definition, conflicting definitions at a
   join and an unreachable block. Check the same proof or blocker as before.
   Drop the snapshot, edit the definitions and rebuild with the same IDs.
   Verify fresh facts, stale-point rejection after a generation advance and
   immediate errors for duplicate blocks.

**Exit check.** Run the pre-home, reaching-definition, site, rewrite context
and driver tests, plus `mir6502_direct_comparisons` and `mir6502_phase_trace`.
On the profiled TN tree expect 845 builds across 8,679 snapshots. Compare
the TN artifacts and paired timings with the eager baseline. Commit slice A.

## Slice B — Home and temporary liveness

1. Defer `MirHomeLiveness::analyze` and `MirTempLiveness::analyze` in
   separate cells. Preserve both accessors even when TN never calls them.
2. Check both query orders on fresh snapshots. Compare each result with
   its eager counterpart and verify that the other cell stays empty until
   queried. Exercise `temp_live_out` across a successor edge with a live
   lane and a dead lane. Exercise `pointer_pair_dead_after` with a dead
   fixed pair and a later read of either byte that blocks the rewrite.
3. Cover a stale point rejected before the liveness lookup and a successful
   edit that changes the answer in the next snapshot.

**Exit check.** Run the liveness, rewrite context and pointer proof tests,
plus `mir6502_pointer_setup`, `mir6502_parameter_pointers` and the direct
comparison VM target. Expect zero builds of both fields on the profiled TN
tree and unchanged slice A demand. Compare against slice A. Commit slice B.

## Slice C — Parameter availability, use-def and dominance

1. Defer `MirParamRegisterAvailability::analyze(self.source, self.cfg())`,
   `MirTempUseDefIndex::from_routine(self.source)` and
   `MirDominance::from_cfg(self.cfg())`. Remove the unused local CFG binding.
2. Check that all seven cells, including machine liveness, start empty.
   Compare each accessor independently with its eager result. Exercise
   captured parameters before and after a call clobber, extra lane uses,
   same-block definition order, and a definition that fails to dominate a
   join. Preserve the order of proof failures when a query stops early.
3. Exercise no-op discovery, blocked candidates, applied rewrites, a second
   fixed-point round and replay. Verify that every new snapshot starts empty.

**Exit check.** Run the parameter availability, use-def, dominance, argument
staging and comparison tests. Include `mir6502_argument_staging` and the
argument staging and parameter pointer VM targets. On the profiled TN tree
expect 20, 873 and 863 builds respectively. Compare against slice B and the
eager baseline. Commit slice C.

## Qualification and stopping criteria

- For each slice check the exact TN XEX, complete output, trace events and
  decision report. Keep measurements on the reference tree as benchmarks,
  outside CI assertions. Investigate any divergence before continuing.
- Use the [13 release cases](../../../benchmarks/6502-analysis-reuse/README.md#comparison-procedure)
  for final qualification. Compare each artifact byte for byte, including
  maps, relocations and trace IDs. Require traced and untraced output equality.
  TN should retain three core runs, one placement continuation, zero callee
  tail retries and the 9,904 → 9,427 byte placement decision.
- Run the full affected MIR6502 library, integration and VM suites, including
  raw and optimized NIR, both runtimes, ABI checks, MADS reconstruction and
  relocation, LF and CRLF coverage and the measured-image tests. Regenerate
  the direct comparison corpus before the TN search and print oracle.
- Use [paired release measurements](../../../benchmarks/6502-compile-time/pairs.py)
  for TN, SORT and Dijkstra. Warm each binary, alternate at least four serial
  pairs and repeat noisy cases. Record raw samples, medians, paired deltas,
  peak RSS and actual build counts. Require a reproducible net improvement
  and investigate regressions. Report the four-second target separately
  from correctness.
- Publish the results and mark this plan complete in a qualification commit.
  Reprofile before proposing any reuse of callee summaries across selectors.
