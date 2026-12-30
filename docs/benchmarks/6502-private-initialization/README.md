# Private byte initialization in the MIR6502 verifier

30 December 2026 · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0
· [Implementation plan](../../MIR6502_PRIVATE_INITIALIZATION_IMPLEMENTATION_PLAN.md)
· [Previous release](../6502-verification-handoffs/README.md)

**The private initialization check is enabled by default.** It reduced
the time spent on this check by 79% on TN and 77% on full Mr. Robot.
The full analysis remains available to optimizations that need store
identities.

| Standalone MIR6502 `-O2` | Full analysis | Private check | Paired saving | Control noise |
|---|---:|---:|---:|---:|
| TN | 967.0 ms | 946.3 ms | 20.5 ms (2.1%) | 2.6 ms |
| Full Mr. Robot | 2,365.8 ms | 2,287.0 ms | 73.8 ms (3.1%) | 5.2 ms |

The private check was faster in all six pairs on each input. With
the full analysis first and second respectively, TN saved 19.4 and
21.6 ms against 4.7 and 1.4 ms of control noise. Mr. Robot saved
73.0 and 78.5 ms against 5.0 and 5.3 ms of noise. TN remains about
146 ms above its [800 ms target](../6502-standalone-cost/README.md).

## Time in the verifier query

| Input | Calls per compile | Full query | Private check | Reduction |
|---|---:|---:|---:|---:|
| TN | 1,479 | 32.5 ms | 6.7 ms | 79.4% |
| Full Mr. Robot | 2,188 | 104.9 ms | 24.3 ms | 76.8% |

Both implementations ran the same number of checks. Each value
is the median total time in this query per compile. The measurements
include collecting home effects and constructing the diagnostic list.
They exclude CFG construction and the rest of the verifier. These
separate timings should not be added to the release savings.

## Output and work

| Input | Allocation requests | Reduction | XEX bytes |
|---|---:|---:|---:|
| TN | 10,263,545 → 9,935,400 | 328,145 (3.2%) | 9,193 |
| Full Mr. Robot | 26,058,880 → 24,978,319 | 1,080,561 (4.1%) | 25,200 |

Both releases reproduced the preceding release's XEX bytes,
diagnostics and recorded selection decisions. All trace work counters
agreed between the two releases. The ordinary release built without
an explicit setting reproduced the private build's XEX, diagnostics,
decisions, trace work and allocation counts.

The standalone VM runs kept the same cycle counts. TN initialized the
panels in 639,458 cycles, swapped in
874 cycles each time and copied in 35,791 and 234,339 cycles. Mr. Robot
took 3,669 cycles for play and 9,206 for drawing.

## What the verifier needs

The [verifier](../../../src/mir6502/verify.rs#L728) asks which reads of
private spill and virtual zero-page bytes might occur before a definite
write. It keeps its phase gate, CFG check, site formatting and diagnostics.
The [full analysis](../../../src/mir6502/analysis/home_definitions.rs)
still answers optimizer questions about which stores reach which uses.

The [private check](../../../src/mir6502/analysis/private_reads.rs)
uses the same byte effects and allocated aliases. It walks reachable
blocks in diagnostic order, recording reads before the first guaranteed
write to each private byte. A fixed-address store can initialize an
allocated virtual byte. A possible write cannot. Within one operation,
reads happen before writes.

If a routine has no private bytes, the check stops after collecting the
effects. If all remaining reads are in the entry block, those reads
already have an uninitialized path. That includes the first iteration
of a loop. Otherwise the existing forward CFG solver propagates only
the bytes that could reach one of the recorded reads uninitialized.
A join takes the union of incoming sets. A block removes bytes it
definitely writes. The check filters the original list of reads in
place, keeping their order and any repeated sites.

## Checks

The comparison build at `72020651` returned the full answer and
asserted equality of every ordered list of sites and bytes in both
standalone workloads. Neither program produced a missing-definition
diagnostic. The [focused verifier tests](../../../src/mir6502/verify.rs#L3472)
cover missing lanes, address aliases, branches, an entry backedge,
read-modify-write, projected conditions and unknown writes. The
[analysis tests](../../../src/mir6502/analysis/home_definitions.rs#L613)
also compare the two analyses, including a loop with out-of-order block
IDs, an unreachable read and an alias written on only one predecessor.

The experimental build passed 25 focused MIR6502 unit tests, including
cleanup, placement, pointer rollback and final-image validation, plus
the [standalone trace test](../../../tests/mir6502_phase_trace.rs#L19)
with tracing disabled, truncated and complete.

## Measurement

The [timing probe](probe.py) instruments temporary source exports.
It times the entire query after CFG validation, including producing
the list and dropping the analysis. It writes one record per invocation
after stopping the clock. Each input warms up once before three runs.
The [baseline](baseline.csv) uses `b16240c2` and the
[candidate](candidate.csv) uses `a49f8192`. These scope times and
the older [caller audit](../6502-standalone-time-reaudit/callers.csv)
cover different work and compiler revisions. The disposable candidate
probe bypasses the full query, so Rust reports that method as unused
in the probe build. The release builds retain both entry points.

The [paired driver](paired.py) builds two uninstrumented releases at
`a49f8192` with the private build setting `ACTIONC_PRIVATE_READS`
set to `full` or `private`. Both use the normal standalone MIR6502
`-O2` settings, modern TN at `$2C00` and full Mr. Robot at `$3000`.
Each build warms once per application. Six serial rounds alternate
which build runs first, followed by another control run.

[Samples](samples.csv) and [timing summaries](timing.csv) record elapsed
and child CPU time in microseconds. The paired saving is the median
of the full time minus the private time within each round. Percentages
use the full median. Noise is the median absolute difference between
the two controls in each round. Separate runs collect
[allocation requests and decisions](work.csv) and [VM cycles](vm.csv).

## Reproduce

Prepare the [original Mr. Robot assets](../../../samples/mr-robot/README.md#build-and-test).
Run from the repository root on macOS with the referenced Git commits
available. Results go under `build/private-reads`.

```sh
python3 docs/benchmarks/6502-private-initialization/probe.py
python3 docs/benchmarks/6502-private-initialization/paired.py build timed audit vm verify
```
