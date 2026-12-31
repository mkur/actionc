# Late pointer validation on the Atari 6502

30 December 2026 · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0
· [Implementation plan](../../MIR6502_LATE_POINTER_VALIDATION_IMPLEMENTATION_PLAN.md)
· [Validation contract](../../MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md#pointer-retention-across-provisional-edits)

**Enable deferral on the initial standalone zero-page path at `-O2`.**
Both applications already checked pointer retention during terminal
cleanup. Keeping the preceding edits provisional removed four full
pointer replays on TN and one on Mr. Robot. No other preservation
check changed.

| Input | Immediate median | Deferred median | Paired saving | Control noise | Forced retry penalty |
|---|---:|---:|---:|---:|---:|
| TN | 1,301.1 ms | 1,212.7 ms | 92.0 ms (7.1%) | 3.0 ms | 348.0 ms |
| Full Mr. Robot | 2,568.6 ms | 2,525.6 ms | 45.1 ms (1.8%) | 11.2 ms | 356.7 ms |

All six pairs favored deferral on each input. With the immediate
compiler first and second respectively, TN saved 89.7 and 94.3 ms
against 3.2 and 2.7 ms of noise. Mr. Robot saved 40.1 and 50.2 ms
against 6.7 and 16.2 ms. Percentages divide the paired saving by the
immediate median.

| Input | Pointer replays | All preservation replays | Allocation requests | XEX bytes |
|---|---:|---:|---:|---:|
| TN | 5 → 1 | 18 → 14 | 15,118,742 → 14,154,662 | 9,193 |
| Full Mr. Robot | 2 → 1 | 10 → 9 | 28,756,174 → 28,441,599 | 25,200 |

Both programs kept their decisions, diagnostics and XEX bytes.
Each used one zero-page decision, one verified placement, one late
pass, one cleanup, one full layout solve and one encoding. Neither
needed a retry. The forced retry restored the same winners without
repeating placement, the full solve or encoding. It ran cleanup twice
and raised the total replay count to 31 for TN and 16 for the game.

Standalone VM cycles matched exactly. TN took 639,458 for panel
initialization, 874 for each swap and 35,791 and 234,339 for the copy
cases. The full game took 3,669 for play and 9,206 for drawing.

## Focused checks

The [selector tests](../../../src/mir6502/selection/transaction_tests/pointer.rs)
force rejection after the first changed edit and at the end of the
group. They compare the restored choices and bytes with the immediate
control. They cover unavailable placement, broken history, a failed
pointer replay, disabled cleanup, cleanup rejected after validation,
no changed follower and an active constant selector. Tracing off,
truncated and complete produces the same bytes.

In the [moved-table test](../../../src/mir6502/materialize/pointer_retention_tests.rs#L2294),
moving the mask table to `$500B` makes it overlap the screen. Immediate
validation rejects that layout. Deferral accepts the original pointer
choice only if a later layout removes the overlap. This tests the
physical decision with two controlled maps. It does not imply the
two search policies must choose identical intermediate edits on all
programs. A rotated loop counter that loses its home also fails replay.

The focused standalone run includes the preservation tests, both
[cleanup integration cases](../../../tests/mir6502_late_cleanup.rs),
[trace independence](../../../tests/mir6502_phase_trace.rs) and the
[X forwarding VM matrix](../../../tools/vm-runtime-tests/tests/argument_x_forwarding.rs#L475).

## What the comparison measures

The [control](baseline.csv) records the release before this change
at `4f5f3429`. All three measured builds use `7508f139` with captured
comparison batching enabled. The [driver](compare.py) sets the private
build option `ACTIONC_LATE_POINTER` to `immediate`, `defer` or `retry`.
The last variant forces the group to fail after cleanup, then repeats
selection in order. That measures the cost of a late failure. It gives
no estimate of how often real programs need a retry.

The [standalone release harness](../6502-zero-page-allocation/study.py)
compiles modern TN at `$2C00` and full Mr. Robot at `$3000` with `-O2`.
Each variant warms up once per input. In each of six serial rounds,
the first two launches alternate between immediate and deferred first.
Another immediate run measures noise. The forced retry runs last.
Every run compares the XEX and diagnostics with the warmup.

[Samples](samples.csv) and [summary statistics](timing.csv) use
microseconds. Savings are the median paired difference in elapsed
time. Noise is the median absolute difference between the two controls
in each round. The retry penalty compares the forced retry to the
first control. CPU time covers the child process.

Separate runs count [allocation requests and work](work.csv) and
[attribute preservation checks](checks.csv). The decision digest
covers ordered selection events, late family outcomes and cleanup
acceptance. Discarded attempts still count as work. A deferred check
counts separately from a replay and a cache hit. The [VM runs](vm.csv)
check the exact XEX before executing the standalone workloads.

## Reproduce

Prepare the [original Mr. Robot assets](../../../samples/mr-robot/README.md#build-and-test).
Run from the repository root with this study directory present.

```sh
python3 docs/benchmarks/6502-late-pointer-validation/compare.py build timed audit vm
```

The driver writes to `build/lateptr`. The [control recorder](measure.py)
can regenerate the [original check sequence](control-checks.csv)
with the immediate build. The published baseline used the earlier
default compiler. Keep the results directory to check the unconfigured
release compiler against the selected policy.

```sh
python3 docs/benchmarks/6502-late-pointer-validation/compare.py verify defer
```

The default release reproduced the deferred build's XEX, diagnostics,
ordered decisions and complete work counters for both programs.
