# MIR6502 incremental callee analysis

30 December 2026 · Modern Atari 6502 · Standalone · Apple M4 Pro
· [Design](../../MIR6502_PROCEDURE_COMPILATION_DESIGN.md#incremental-callee-analysis-across-trials)
· [Plan](../../MIR6502_INCREMENTAL_CALLEE_ANALYSIS_IMPLEMENTATION_PLAN.md)
· [Previous qualification](../6502-procedure-compilation/README.md)

## Decision

**Keep the established search (B) as the compiler default.** Use
incremental rewrite analysis within the private Strict and Estimated
policies. On TN, sharing a winner alone removed 282 routine visits.
Rechecking only changed bodies and their users, plus sharing immutable
late inputs, removed another 5,572 visits. Late selectors and cleanup
account for 80% of the total reduction.

### Paired release times

Median seconds at `-O2`, including the compiler process and XEX write.
Base is the pre-change release of the **same policy**. Fresh, Local and
Delta use the same source revision. Local shares the entering winner
and Delta adds incremental updates and immutable late inputs.

| Policy | Input | Base | Fresh | Local | Delta | Delta vs Fresh |
|---|---|---:|---:|---:|---:|---:|
| Strict | TN | 1.989 | 1.992 | 1.947 | 1.823 | −8.48% |
| Strict | Full Mr. Robot | 3.087 | 3.101 | 3.053 | 3.005 | −3.10% |
| Estimated | TN | 1.905 | 1.921 | 1.920 | 1.782 | −7.23% |
| Estimated | Full Mr. Robot | 3.478 | 3.498 | 3.476 | 3.322 | −5.05% |

Fresh took 0.12–0.86% longer than Base in these samples. Differences
below 1% are too small to separate reliably from run variation here.
Winner-only reuse saved at most 2.27%. Delta improved on Local by
1.57–7.20%. The paired data include revision management, copying,
dependency checks and rebuilding. They cannot isolate the time cost
of an individual graph walk or comparison.

[Raw paired samples](samples.csv) and [medians and RSS](times.csv)
come from a [serial run](pairs.py). Each case warms the builds once
and times three alternating rounds without tracing. The [timing rule](../6502-whole-program-planning/timing.py)
reverses order and repeats noisy or slower pairs. Shared rounds appear
in multiple pairs. Compare the two columns from the same pair. Each
timed XEX had to match its captured bytes.

### Standalone matrix

Incremental analysis was faster in **all 54 paired rounds** across
the 18 policy and workload combinations. The medians below use seconds.
Estimated passed all nine VM checks. Strict passed seven. Its four-actor
practice draw still took 550,187 cycles at `-O2` and `-O3`, above the
540,000-cycle limit. The faster compilation leaves that runtime cost
unchanged.

| Input | Goal | Strict fresh | Strict incremental | Change | Estimated fresh | Estimated incremental | Change |
|---|---|---:|---:|---:|---:|---:|---:|
| Full game | `-O2` | 3.101 | 3.005 | −3.10% | 3.498 | 3.322 | −5.05% |
| Full game | `-O3` | 3.079 | 2.919 | −5.19% | 3.503 | 3.317 | −5.30% |
| Full game | `-Os` | 3.869 | 3.662 | −5.34% | 3.299 | 3.135 | −4.96% |
| Practice | `-O2` | 2.660 | 2.538 | −4.58% | 2.993 | 2.844 | −4.98% |
| Practice | `-O3` | 2.631 | 2.490 | −5.37% | 2.996 | 2.866 | −4.33% |
| Practice | `-Os` | 3.338 | 3.150 | −5.62% | 2.849 | 2.692 | −5.50% |
| TN | `-O2` | 1.992 | 1.823 | −8.48% | 1.921 | 1.782 | −7.23% |
| TN | `-O3` | 1.915 | 1.778 | −7.17% | 1.929 | 1.778 | −7.86% |
| TN | `-Os` | 1.939 | 1.795 | −7.43% | 1.900 | 1.773 | −6.69% |

The previous [code quality gaps](../6502-procedure-compilation/README.md#standalone-results)
remain open. The matrix holds selection fixed and makes no new claim
about distant inline sites or loop rotation.

### Allocation and CPU probes

The [allocation probe](allocations.csv) counts requests, cumulative
bytes, resizes and peak live bytes. This table uses decimal MB.

| `-O2` control | Fresh requests | Delta requests | Fresh peak MB | Delta peak MB |
|---|---:|---:|---:|---:|
| TN, either policy | 20,903,187 | 19,597,771 | 69.575 | 69.576 |
| Full game, Strict | 33,812,382 | 32,598,407 | 102.414 | 102.414 |
| Full game, Estimated | 36,644,480 | 35,297,563 | 125.018 | 125.042 |

Peak live memory barely changed. On TN, cumulative requested bytes fell
from 4.49 to 4.06 GB. The [worker profiles](profiles.csv) also include
Base and Local. On Estimated TN, callee analysis accounted for 507 of
1,420 Fresh samples and 442 of 1,488 Delta samples. On the full game
those counts were 519 of 2,635 and 444 of 2,643. Expansion still took
1,236 Delta samples on the game. The [profiler](../6502-procedure-compilation/controls.py)
attributes samples to the innermost matching symbol, with separate
categories for expansion, analysis, selection, linking and visible
clones. Inlining can move charges between categories. Use paired times
to judge the overall effect.

## What changed

The [revision owner](../../../src/mir6502/selection/revisions.rs) keeps
a winner's lazy bundle alive across siblings. Losing a trial discards
its own bundle. Promotion carries both program and facts forward.
Reading a winner needs no scan or clone of its program.

A [changed input](../../../src/mir6502/analysis/known_callees/incremental.rs)
does cost two graph walks, structural comparisons, a new inventory,
machine analysis and copies of retained exits. Those costs are included
in the elapsed times. A changed native body runs once after its callees.
The solver consults the complete typed bodies and frames, including
calls behind blockers. Equal exits stop propagation. The candidate must
still pass the [call contract](../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md#frozen-summaries-during-a-rewrite-batch)
and the existing entry, placement, timing and relocation checks.

The core scope first publishes after remapping. Each rebinding starts
an independent scope. Late selectors can share facts only while holding
the immutable input. Restoring even one rejected routine ends that
proposal's lifetime. Each cleanup step checks the actual edited program
against its frozen input. Residence, precise entry requirements, source
homes, indexed writes and handler discovery keep their own analyses.

### Work by cause

[Totals](work.csv) include unsuccessful trials. [Per-site charges](phases.csv)
include the binding and regional expansions whose inner journals are
disabled. Diagnostic comparisons have their own rows and are excluded
from totals. The original release had no census, so its work cells are
blank. A hit includes using a promoted candidate's facts. An update
reconstructs the candidate bundle and evaluates only affected native
bodies. Visits count those transfers and full-solve transfers. Machine
summaries are recomputed separately. An equal result is a recomputed
exit that matched the old exit, including leaves with no users.

| `-O2` control | Fresh visits | Winner only | Incremental | Full builds | Updates | Hits |
|---|---:|---:|---:|---:|---:|---:|
| TN, either policy | 17,740 | 17,458 | 11,886 | 72 | 34 | 10 |
| Full game, Strict | 10,246 | 9,268 | 5,607 | 30 | 25 | 8 |
| Full game, Estimated | 14,272 | 13,620 | 8,972 | 48 | 29 | 8 |

The last three columns partition the incremental requests. The following
table attributes the visits saved against Fresh to the consuming sites.
These are counts of work, independent of the timing comparisons.

| `-O2` control | Winner | Proposal | Core refresh, including bindings | Late selectors | Late cleanup |
|---|---:|---:|---:|---:|---:|
| TN, either policy | 282 | 420 | 480 | 2,514 | 2,158 |
| Full game, Strict | 978 | 1,128 | 836 | 803 | 894 |
| Full game, Estimated | 652 | 805 | 650 | 1,441 | 1,752 |

Across 18 incremental captures, 540 updates evaluated 8,772 changed
bodies and 288 additional users. Of those 9,060 evaluations, 8,148
produced equal exits. Even eliminating every dependency-only evaluation
would save less than 0.2% of the 165,323 visits. Keep whole-exit
dependencies. A [two-return case](../../../src/mir6502/analysis/known_callees/contract_tests.rs)
shows that a memory observation can survive a loss of X preservation.
The earlier register-dependent decision must still be rejected.

No incremental attempt in this matrix needed a conservative rebuild.
That count excludes initial solves and intentionally separate policies.
Focused tests force fallback for recursion on either side, unresolved
edges, changed fixed backing, helper changes and different publication
policies. Open calls retain conservative effects.

### Correctness and coverage

The [audit](callee_report.py) checked all 44 captures against the
[previous procedure builds](../6502-procedure-compilation/README.md#procedure-builds).
Each policy preserved its ordered decisions, selected MIR identity,
proof records, diagnostics, XEX, listing, map, relocations, occupied end
and VM observations. Each capture has one materialization, complete form
pass, layout solve and encoding, with zero sizing walks and zero selection
fallbacks. The [images and VM evidence](qualification.csv) record hashes
and cycle counts. A known Strict failure is required to match the
recorded failure, including cycle counts.

The historical Strict compiler predates `9fcd0ad9`. It logged a different
limit for two optional inline predictions on the full `-O2` game.
Only Estimated consumes this limit. For historical Strict comparisons
the audit verifies that no prediction skipped a candidate and compares
the remaining fields. It compares all fields across the new releases,
except elapsed microseconds.

The [Fixed test](../../../src/mir6502/selection/fixed/workload.rs)
independently recomputed the two `-O2` controls. TN reproduced 3 core
tail trials, 1 binding and 18 regional links for each policy. The
full game reproduced 7, 1 and 12 under Strict and 5, 1 and 15 under
Estimated. The test replays the typed inputs without a journal.
Failure injection checks that a subsequent sibling sees the same winner
after rejection following analysis, contract checks or linking.

The final focused library run covered 60 standalone cases. The
release replay ran separately with independent checks for cache hits,
updated exits, precise entry evidence and contract verdicts.
The five default standalone cases in the trace, late cleanup, parameter
home and home invalidation integration targets passed. Running the same
assertions against private Strict reproduced three failures on both the
pre-change and incremental builds. The cleanup case declines with
`ObservableAlias`, the parameter-home case lacks the `parameter_home_trials` count,
and `CheckRoom` has 75 bytes where the test expects 73. The five
standalone X forwarding VM cases and the standalone cross-call home
case passed with incremental Strict. No cartridge cases ran.

## Reproduction

Use the [procedure build instructions](../6502-procedure-compilation/README.md#procedure-builds)
with identical standalone input paths and fresh directories. Keep the
original Strict and Forecast captures in `OLD`. Check the [input manifest](inputs.csv)
and [compiler hashes](builds.csv). Use `ACTIONC_MIR6502_SELECTION=strict`
for the `S` prefix and `estimated` for `E`. Set `ACTIONC_MIR6502_ANALYSIS`
at compile time. Leave verification and matrix overrides unset.
After qualification, an unset analysis mode selects incremental reuse
only inside Strict and Estimated. The default compiler still selects B.
The release measurements use the explicit settings below.

| Suffix | Revision | Analysis | Capture |
|---|---|---|---|
| Base | `1049a8c9` | Pre-change | Two controls |
| Fresh | `423f5294` | `fresh` | `--final` |
| Local | `423f5294` | `identical` | Two controls |
| Delta | `423f5294` | `incremental` | `--final` |

Capture each image, ledger and VM log with the matching build. Use
the exact standalone full-frame, practice-frame and TN directory-panel
tests. Preserve both known Strict practice failures. From the repository
root, on macOS, use the following commands with the report scripts from
this revision. `WORK` and `OLD` denote paths to the new and previous
captures. Keep the profiling, allocation and timing runs separate.

```sh
d=docs/benchmarks/6502-incremental-callee-analysis
p=docs/benchmarks/6502-procedure-compilation
q=docs/benchmarks/6502-selection-and-layout
python3 "$d/callee_report.py" WORK OLD
for label in SBase SFresh SLocal SDelta EBase EFresh ELocal EDelta
do
  python3 "$p/controls.py" WORK profile "$label"
done
python3 "$q/allocations.py" WORK SFresh SDelta EFresh EDelta
python3 "$d/pairs.py" WORK
python3 "$d/callee_times.py" WORK
python3 -m unittest discover -s "$d"
ACTIONC_PROCEDURE_CAPTURES=OLD cargo test --locked --release --lib \
  selection::fixed::workload::standalone_fixed_workloads -- --ignored --nocapture
```
