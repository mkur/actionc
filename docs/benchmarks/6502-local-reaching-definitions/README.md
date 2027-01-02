# Block-local reaching definitions on the Atari 6502

30 December 2026 · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0
· [Implementation plan](../../MIR6502_LOCAL_REACHING_DEFINITIONS_IMPLEMENTATION_PLAN.md)
· [Time audit](../6502-standalone-time-reaudit/README.md)

| Standalone MIR6502 `-O2` | Solver median | Local median | Paired saving | Control noise |
|---|---:|---:|---:|---:|
| TN | 1,205.1 ms | 1,011.3 ms | 189.6 ms (15.7%) | 4.0 ms |
| Full Mr. Robot | 2,528.0 ms | 2,439.5 ms | 87.7 ms (3.5%) | 21.2 ms |

**Local lookup is enabled by default.** Each application compiled faster
in all six pairs. With the solver first and second respectively, TN
saved 188.1 and 198.9 ms against 5.2 and 2.8 ms of noise. Mr. Robot
saved 98.4 and 86.1 ms against 7.9 and 27.1 ms. The first Mr. Robot
pair saved only 9.1 ms, within that round's noise. The median gain
cleared the noise in both orders.

TN still takes about 211 ms longer than its
[800 ms target](../6502-standalone-cost/README.md).

| [Untimed queries](queries.csv) | Local hits / queries | Misses | Full solves | Allocation requests |
|---|---:|---:|---:|---:|
| TN | 6,930 / 6,934 | 4 | 535 → 4 | 14,154,659 → 10,746,309 |
| Full Mr. Robot | 6,983 / 7,059 | 76 | 565 → 47 | 28,441,591 → 26,768,841 |

Several queries can share the solution for a single snapshot. This
explains why 76 misses on Mr. Robot required only 47 solves. Both
solve counts match the audit's prediction.

The audit timed construction of the whole-routine solutions. The new
path also skips [copying the incoming state and replaying prior writes](../../../src/mir6502/analysis/reaching_defs.rs#L165)
for each local hit. The end-to-end measurements include both savings
and the cost of the backward scans.

## Output and guest cycles

The two builds matched the previous release captures for ordered
decisions, diagnostics and XEX bytes. TN stayed at 9,193 bytes and
full Mr. Robot at 25,200 bytes. Both builds had identical trace work
counts, including 14 preservation replays for TN and 9 for the game.

All four standalone VM runs passed. TN initialized the panels in
639,458 cycles, took 874 cycles for each swap and 35,791 and 234,339
for the two copies. Mr. Robot took 3,669 cycles for play and 9,206
for drawing. Every count matched the
[previous results](../6502-late-pointer-validation/vm.csv).

The unconfigured release also reproduced the local build's XEX,
diagnostics, ordered decisions and complete trace work counts.
Allocation requests fell by 24.1% on TN and 5.9% on Mr. Robot.
Repeating the same TN executable produced both 10,746,308 and
10,746,309 requests. The [default build check](default.csv) records
three samples per application and requires all three to improve on
the solver. The artifact and decision checks require exact equality.

## What changed

A write to a temporary byte replaces all earlier definitions of that
byte on every path through a block. The [lookup](../../../src/mir6502/analysis/reaching_defs.rs#L275)
checks reachability and scans the operations before the query, newest
first. If none writes that byte, a block parameter can still define it.
The operation at the query site can read its old value before writing
a new one. An entry query sees incoming values before parameter writes.

The [snapshot](../../../src/mir6502/analysis/prehome.rs#L76) falls back
to its existing solver for any unresolved query. Its first miss builds
the solution for that routine and generation. Further misses reuse it.
No lookup state survives a rewrite. A reaching definition still has to
pass the caller's dominance, window and use checks.

The [standalone study](../../../src/mir6502/analysis/prehome_study.rs)
counts queries and actual solver constructions in untimed test runs.
The comparison run returns the reference result and checks every hit
against the complete singleton set. All 13,913 hits agreed. The
[focused tests](../../../src/mir6502/analysis/prehome_tests.rs) also
exercise cases absent from the games, including empty and multiple
answers, unreachable blocks and invalid sites. The standalone capture
and [trace tests](../../../tests/mir6502_phase_trace.rs#L19) cover
disabled, truncated and complete traces.

## Measurement

Both releases use compiler `97ca8b1f`, comparison batching and deferred
pointer checks. The [driver](compare.py) sets the private build option
`ACTIONC_LOCAL_REACHING` to `solver` or `local`. The control always
asks the whole-routine solver. Neither release includes the test counters
or comparison assertions.

The [CLI harness](../6502-zero-page-allocation/study.py) compiles modern
TN at `$2C00` and full Mr. Robot at `$3000` with standalone MIR6502
`-O2`. Each executable warms up once per input. Six serial rounds
alternate which executable runs first. A second control run ends each
round. Every invocation checks exact XEX and diagnostic bytes against
the warmup.

[Samples](samples.csv) and [timing summaries](timing.csv) record elapsed
and child CPU time in microseconds. The paired saving is the median of
the control time minus the local time within each round. Timing
percentages use the control median as denominator. Noise is the
median absolute difference between the two controls in each round.

Separate runs count [allocation requests](work.csv) and collect
[selection decisions](../6502-late-pointer-validation/measure.py).
The digest covers ordered selections, late family outcomes and cleanup
acceptance. The driver also compares all trace work counters between
builds. The [VM tests](vm.csv) use the captured standalone images.

## Reproduce

Prepare the [original Mr. Robot assets](../../../samples/mr-robot/README.md#build-and-test).
Run from the repository root on macOS with the study directory present.

```sh
python3 docs/benchmarks/6502-local-reaching-definitions/compare.py build queries timed audit vm
python3 docs/benchmarks/6502-local-reaching-definitions/compare.py verify
```

The driver writes the measurements under `build/local-defs`. The
second command builds the unconfigured release and compares it with
the selected build.
