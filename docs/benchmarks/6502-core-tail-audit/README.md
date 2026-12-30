# How much MIR6502 work repeats after a local edit?

30 December 2026 · Compiler `08f3df97` · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0

**Timing environment.** This run inherited `MallocNanoZone=0` on macOS.
The times and potential savings below apply to that setting. The
[performance baseline](../../MIR6502_COMPILER_PERFORMANCE_REFACTOR.md#standalone-baseline)
uses the macOS default with the variable unset. Compare routine counts
across these environments and remeasure elapsed time before choosing
an optimization.

**Start with the first loop over routines in
[`finish_core_callee_tail`](../../../src/mir6502/materialize.rs#L1796).**
During optimization trials, this loop spent **18.0 ms on TN and
142.1 ms on full Mr. Robot** redoing work for which the routine,
local layout, configuration, callee facts and incoming home tracker
matched the initial build. Every matching visit reproduced its MIR,
home tracker and optimization records. These times measure the work
in those visits. An implementation would also pay to retain results,
check inputs and restore outputs.

## What a trial actually costs

| Standalone MIR6502 `-O2` | TN | Full Mr. Robot |
|---|---:|---:|
| Ordinary release, complete compile | 955.8 ms | 2,318.9 ms |
| Core trials that ran the tail | 1 | 4 |
| Routines compiled locally during those trials | 3 | 5 |
| Time in the local lowering driver | 2.3 ms | 23.3 ms |
| Routine visits in the trial tails | 97 | 404 |
| Time in the trial tails | 47.3 ms | 424.7 ms |
| Trial tail share of release time, approximate | 5.0% | 18.3% |
| Allocation requests in the trial tails | 488,638 | 4,475,191 |

The [procedure driver](../../../src/mir6502/materialize/procedure.rs#L131)
already retains local results. Once it has assembled the routines,
the [caller](../../../src/mir6502/materialize.rs#L1729) runs the tail
over the whole program. Both inputs also ran the tail once during
initial compilation and once when binding parameter homes. Those
calls are separate from the trial totals. Neither workload retried
the [callee checks](../../../src/mir6502/materialize/callee_scope.rs#L247).

| Visit | Local compilations | Tail time | Changed from initial at entry | Count at exit |
|---|---:|---:|---|---:|
| TN initial | 97 | 47.3 ms | — | — |
| TN captured comparisons | 3 | 47.3 ms | Print, Instr, PrintFname | 3 |
| TN binding | 53 | 47.5 ms | 31 | 31 |
| Mr. Robot initial | 101 | 104.2 ms | — | — |
| Mr. Robot inlining | 1 | 106.8 ms | Play.TryClimb | 1 |
| Mr. Robot bound motion | 1 | 105.3 ms | Play.FlexSpring | 1 |
| Mr. Robot scalar captures | 1 | 107.6 ms | Play.PlayTick | 1 |
| Mr. Robot captured comparisons | 2 | 105.2 ms | Room.Mark, Machine.Label | 2 |
| Mr. Robot binding | 70 | 106.1 ms | 34 | 34 |

The [routine list](routines.csv) gives exact MIR names and IDs. In
each trial the routines that differed from the initial build at entry
were exactly the ones that differed at exit. That leaves 94 of 97 TN
visits and 399 of 404 Mr. Robot visits with identical inputs and
outputs relative to the initial build. Comparing each trial with the
immediately preceding execution instead gives 94 and 396. For example,
the motion trial starts with the original TryClimb again.

## Where the trial time goes

| Work inside the tail | TN | Mr. Robot |
|---|---:|---:|
| Address lowering, structural rewrites and cleanup | 18.3 ms | 177.2 ms |
| Parameter homes and dead arithmetic | 0.2 ms | 5.5 ms |
| Program passes including spills and zero page | 2.1 ms | 29.3 ms |
| Layout construction and early loop validation | 0.02 ms | 0.14 ms |
| Callee fact publication and checks | 7.7 ms | 49.9 ms |
| Later per-routine rewrites | 17.8 ms | 152.5 ms |
| Post-home verification | 1.2 ms | 10.7 ms |

The [stage measurements](stages.csv) are disjoint within this table.
Individual medians, loop overhead and drops outside the measured
statements account for small differences from the total. The two
zero-page assignment calls together took under 0.03 ms in each
workload. Spill remapping took 0.9 and 11.7 ms.

### Why the second pass matters

[Local compilation](../../../src/mir6502/materialize/procedure.rs#L99)
already runs structural rewrites and cleanup. The
[first loop in the tail](../../../src/mir6502/materialize.rs#L1824)
runs both again with a fresh layout. It also materializes branch
terminators during cleanup. In the initial build, the local structural
group changed 50 TN routines and 79 Mr. Robot routines. The second
execution changed 6 and 14 respectively. Cleanup on that second
execution changed 40 and 61.

A trial can recompute a useful change that the initial build already
made. The last column counts visits that made the same change to the
same input as the preceding execution of that group.

| Trial work | Time | Visits | Changed MIR | Repeated changes |
|---|---:|---:|---:|---:|
| TN structural rewrites | 12.0 ms | 97 | 6 | 6 |
| TN cleanup | 6.0 ms | 97 | 42 | 39 |
| Mr. Robot structural rewrites | 112.4 ms | 404 | 57 | 54 |
| Mr. Robot cleanup | 62.5 ms | 404 | 245 | 237 |

Of the 24 [structural steps](../../../src/mir6502/materialize.rs#L3185)
that ran in the trial tails, 20 on TN and 19 on Mr. Robot left every
routine unchanged. For example, the structural SSA byte rewrite
changed neither workload. The later
[cleanup version](../../../src/mir6502/materialize.rs#L3353) allows
cross-block rewrites and changed 13 and 140 visits. Structural dead
scratch store removal changed no TN routines, but cost 42.4 ms and
changed 28 visits on Mr. Robot. No single step accounts for most of
the repeated time. The [pass measurements](passes.csv) also show how
often each step left MIR unchanged.

## Which results could be reused?

The [comparison](contexts.csv) checks the loop from address lowering
through cleanup against the **initial** execution. A match requires
equal routine MIR including the frame, configuration, early callee
summaries, incoming [home tracker](../../../src/mir6502/materialize/home_census.rs#L163)
and the existing [per-routine layout check](../../../src/mir6502/materialize/layout.rs#L48).
That check includes global and static storage, the current routine's
storage, origin and ordinary storage bounds.

| Trial | Same routine | Also matched context | Time in matches |
|---|---:|---:|---:|
| TN captured comparisons | 94 | 94 | 18.0 ms |
| Mr. Robot inlining | 100 | 39 | 12.1 ms |
| Mr. Robot motion | 100 | 100 | 43.1 ms |
| Mr. Robot scalar captures | 100 | 100 | 43.6 ms |
| Mr. Robot captured comparisons | 99 | 99 | 43.1 ms |

In all 432 matching visits the resulting MIR, updated home tracker,
added optimization counts and ordered site records agreed exactly.
The matching work made 201,163 allocation requests on TN and
1,672,182 on Mr. Robot. Of the 142.1 ms on Mr. Robot, 112.3 ms was
spent in visits that **changed** MIR. Skipping passes that usually
do nothing would miss much of this cost.

The [coverage comparison](coverage.csv) shows why the initial build
is a useful reference. Inlining changed the layout for many routines.
Comparing motion with inlining finds only 39 matches. Comparing
motion with the initial build finds 100. Over all four trials, the
previous execution covers 275 visits and 108.6 ms. The initial build
covers 338 visits and 142.1 ms. During parameter binding the same
test covers only 1.3 ms on TN and 0.9 ms on Mr. Robot.

## Recommended experiment

Retain one result per routine from the initial build for **this loop
only**, alongside the existing [procedure results](../../../src/mir6502/materialize/procedure.rs#L116).
Start with exact whole-layout equality. That covers 200 Mr. Robot
visits costing 86.7 ms and none on TN. Use the per-routine check
only after confirming that every layout query in the loop is covered
by it. These two programs cannot establish that guarantee for every
layout and calling convention.

On a match restore the routine, home tracker and
[optimization records](../../../src/mir6502/materialize/stats.rs#L26)
in order. Recompute on a miss, during tracing or on a conservative
retry. Keep the current pass as a comparison path and check the
restored result against full execution before timing a release build.
Include retention, copying and lookup costs in the end-to-end result.

Leave spill remapping, [callee analysis](../../../src/mir6502/materialize/callee_scope.rs#L19),
later rewrites and verification in place. The final callee summaries
differed from the initial build in TN's trial and in Mr. Robot's
inlining and motion trials. Routine equality alone would miss this.
Even eliminating the entire matching cost would account for about
1.9% of TN compile time and 6.1% of Mr. Robot compile time.

## Measurement and reproduction

The [probe](probe.py) instruments a temporary checkout. It uses the
[standalone timing driver](../6502-standalone-time-audit/audit.py)
with modern TN at `$2C00` and full Mr. Robot at `$3000`. After warmup,
six [paired runs](samples.csv) alternate the ordinary and measured
release CLIs. The median paired overhead was 5.7 ms on TN and 7.1 ms
on Mr. Robot, including writing the event tree after compilation.
Scope times are medians of per-compile sums from the measured build.

Separate runs count allocation requests and [compare MIR](census.rs)
by Rust equality for each routine ID. The [report](report.py) checks
the order and nesting of events before joining runs. In the
[visit](visits.csv), stage and pass tables, `changed` compares entry
with exit. For tail passes `same_input` compares the same stage with
the preceding invocation, `different_result` counts unequal results
given equal routine inputs, and `same_pair_ms` times visits with both
ends equal to the prior pair. Subset times apply only to individually
timed routines. Group times include their children.

The [output checks](work.csv) reproduced the
[previous release](../6502-private-initialization/README.md) image
and selection digests. Ordinary and measured builds agreed on XEX
bytes, diagnostics, recorded decisions and trace work counters.
TN produced 9,193 bytes and Mr. Robot 25,200. Whole-process allocation
counts varied by one request on TN. Each tail's count agreed on both
allocation runs. No compiler behavior changed.

Prepare the [Mr. Robot assets](../../../samples/mr-robot/README.md#build-and-test).
Run from the repository root with the audit files present. The
ordinary release uses the current checkout. For the historical comparison
use the compiler sources and benchmark driver from `08f3df97`, the revision
pinned by the probe, with `MallocNanoZone=0`. Results go under
`build/core-tail`.

```sh
python3 docs/benchmarks/6502-core-tail-audit/probe.py
python3 docs/benchmarks/6502-core-tail-audit/report.py
```
