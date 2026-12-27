# MIR6502 analysis reuse on unchanged programs

The median compile time for optimized TN on cartridge fell from
**13.834 s to 10.994 s** (20.5%). The 9,427-byte XEX was byte-identical.
All 13 reference comparisons matched, including decisions and trace events.

The [plan](../../archive/implementation-plans/mir6502/MIR6502_ANALYSIS_REUSE_IMPLEMENTATION_PLAN.md) restricts reuse
to a single immutable program within each transaction. The baseline uses
`d4c1c0c5` plus the local changes recorded in the
[TN profile](../6502-tn-reprofile/measurements.json). Its Rust source tree
hash, TN cartridge XEX hash at `$2C00`, 112 verifier runs, 156 callee builds
and 81 emissions all matched that profile.

The [measurements](measurements.json) include the reference and candidate
source hashes. The final compiler changes are at `4401e188`. Both release
builds used the same local changes. A clean checkout also passed the
library build check.

## Paired release timings

These are uninstrumented cartridge builds on an Apple M1 Pro. Each time
column gives the median in seconds. Savings within pairs use the median
of individual differences. Percentages use the two compiler medians.
Peak RSS gives the largest resident set observed for each build in MiB.

| Input | Pairs | Reference | Reuse | Time reduction | Saved per pair | Peak RSS before → after |
|---|---:|---:|---:|---:|---:|---:|
| TN | 4 | 13.834 | 10.994 | 20.5% | 2.830 | 89.9 → 91.0 |
| SORT | 4 | 2.932 | 2.882 | 1.7% | 0.043 | 36.8 → 35.9 |
| Dijkstra | 8 | 0.853 | 0.833 | 2.3% | 0.019 | 25.0 → 26.1 |

Every TN pair saved between 2.80 and 2.97 seconds. The slowest run with
reuse (11.031 s) finished well ahead of the fastest reference (13.778 s).
All SORT pairs improved. One Dijkstra pair took 16 ms longer, so we ran
a second set of four pairs and kept all eight. Seven improved.

## Local opportunities

The [baseline census](baseline.json) separates the first executable from
the resumed cross-call placement. Each ran each listed selector once.
The three captured-comparison checks used three different inputs.

| Consumer across both executables | Pre-emission checks | Repeats within immutable inputs |
|---|---:|---:|
| Pointer load sharing | 16 | 12 |
| Word load sharing | 16 | 12 |
| Argument X forwarding | 16 | 12 |
| Pointer byte plus one | 12 | 8 |
| Pointer retention | 10 | 6 |
| Register copies | 7 | 3 |
| Cleanup | 6 | 2 |
| Final preparation and emission | 4 | 2 |
| Other | 9 | 0 |

Sharing those 57 successful checks leaves 39 full runs. A selector may use
the baseline again after costing its proposal. That accounts for the higher
count than the 55 consecutive matches in the original profile.

The scratch-read loop built four unused rewrite summaries. Pointer retention
also builds summaries inside physical call-write discovery. Replay recomputes
the address-dependent projections and shares only the input summaries.
Cleanup's repeated register-reuse inputs are independent deletion results.

## Effect of each change

Every row uses the same TN source, runtime and origin. All rows after the
reference skip the four unused scratch-read solves. The scratch compiler
can force fresh verification and fresh rewrite analysis independently.

| Configuration | Full pre-emission checks | Source-home solves | Rewrite solves | Fixed-point rounds |
|---|---:|---:|---:|---:|
| Reference | 96 | 55 | 101 | 890 |
| Skip unused scratch solves | 96 | 55 | 97 | 870 |
| Also carry verification into final emission | 94 | 54 | 97 | 863 |
| All verification reuse only | 39 | 25 | 97 | 660 |
| Rewrite reuse only | 96 | 55 | 57 | 670 |
| Both | 39 | 25 | 57 | 460 |

All 16 checks in other phases remained. Total verification fell from 112 to
55 full runs. Callee analysis dropped from 156 to 82 solves, including the
30 saved inside verification. The solver evaluated 31,280 routine summaries
across all rounds, down from 60,520. The eight core summary builds remained.

[Pre-emission inputs](../../../src/mir6502/pre_emission.rs) received 96
requests. The 39 full checks and 57 successful reuses match the local
inventory above. [Rewrite inputs](../../../src/mir6502/late_rewrite.rs)
served 71 requests with 31 builds and 40 reuses. The other 26 rewrite
solves are outside these inputs. Physical call-write projection, layout
probes and replay still run against their own maps. Refining entry flags
for word loads and cleanup copied the plain bundle four times, taking
about 0.04 ms in the final instrumented run.

There were no verifier failures on this TN input. Forcing a fresh check and
recomputing every reused summary produced the same answers. The initial
image remained 9,904 bytes and the single accepted cross-call proposal
still produced 9,427 bytes. Four core runs, zero tail retries, 81 emissions,
486 layout probes and 11 preservation replays were unchanged.

### Remaining repeats

The 39 full pre-emission checks cover 18 structurally distinct inputs.
The 57 rewrite solves cover 27 and the 25 source-home solves cover 10.
These counts use full MIR equality within each policy. They include
independently owned programs, such as the two results of cleanup's
deletion passes, and programs that pass between selectors. Extending
reuse across those boundaries would require a separate validity argument.
The counts overlap because a full verification can trigger a source-home
solve.

## Output and correctness

All 13 comparisons matched the reference, including the complete compiler
output, XEX, map, relocations, decision report and trace event stream.
Tracing preserved the output in each process. The same TN artifacts also
matched after forcing fresh verification, fresh rewrite solves or both, and
when explicitly validating every reuse.

| Input | Optimized cartridge bytes | Optimized standalone bytes |
|---|---:|---:|
| TN | 9,427 | 9,566 |
| TNDBG | 12,394 | 12,535 |
| SORT | 3,855 | 4,722 |
| Dijkstra | 2,387 | — |
| KALSCOPE | 3,046 | — |
| Fixed Mandelbrot | 1,693 | — |
| Huffman | 3,768 | — |
| Non-graphics suite | 4,029 | — |

The two additional cartridge controls were TN with staged placement and
early publication (9,544 bytes), and Dijkstra with default MIR settings
at `$3700` (2,413 bytes).

The library suite caught a diagnostic change on edited parameter-home
trials. Raw MIR now follows the original emission error path. Only prepared
images receive the `pre-emission` prefix before the final trace snapshot.
The original regression test passed unchanged on rerun.

| Qualification | Passed |
|---|---:|
| MIR6502 library tests | 1,709 |
| MIR6502 and MADS integration tests across 38 targets | 206 |
| Additional MADS reconstruction and relocation tests | 16 |
| VM runtime tests | 583 |
| Additional measured-image VM tests | 2 |

The default suites ran with their usual ignore lists. The additional
MADS tests covered LF and CRLF, including private spill compaction and
pruning. The scratch generators produced matching output on LF and CRLF
source trees after normalizing checkout paths and host line endings.
The VM suite used `ACTIONC_PLACEMENT_IMAGES` to check the measured TN
images. The two additional tests exercised standalone TNDBG panels and
file copying, and checked both directions of SORT against a host sort on
each runtime.

## Probe build

Follow the [profile build procedure](../6502-tn-reprofile/README.md#reproduction)
from the repository root, substituting [probe.py](probe.py) for its original
generator. Use `TN_COMPARE_INPUTS=1` for the
untimed profile and pass its JSON to [counts.py](counts.py). Each observation
identifies a complete structural MIR input and policy, a call path and an
address hint. For distinct inputs, group the calls by policy key before
`@` and count unique MIR indices in each group. Inspect the selector's
actual borrows and mutations before grouping equal inputs. Stack addresses
alone can repeat after edits or moves.
The preparation-to-emission handoff moves its program without editing it.

[driver.py](driver.py) takes an output Rust filename. Build it like the
ordinary placement driver. It saves the complete debug representation of
the output and the trace events alongside the XEX and decision report for
cross-build comparison. Policy E uses default MIR controls at `$3700`.

## Comparison procedure

Use the same [driver generator](driver.py) for both builds. Run it from
each source root, then compile its output against the matching
release library as in the [original driver build](../6502-placement-and-callee-analysis/README.md#reproduction).
Keep a separate output directory for each driver. Run policy D for TN, DBG
and Sort on both runtimes and Dijk, Kal, MB, Huff and Suite on cartridge.
Also run A on cartridge TN and E on cartridge Dijk. Check the XEX, output,
events and JSON for each pair. The driver also asserts exact equality
between traced and untraced output in each process.

For the untimed controls use [probe.py](probe.py) as described above.
Set either or both of `FRESH_VERIFY=1` and `FRESH_REWRITE=1` for the
independent controls. The latter reruns the solve and checks the full
bundle for equality on each reuse. Use `CHECK_REUSE=1` separately to
recheck each successful verification and compare each shared bundle.
These validation calls are excluded from the reported reuse counts.
Link the ordinary comparison driver to the instrumented library to check
complete outputs and events under these controls. To reproduce the baseline,
use the generator and compiler sources at `c6ac6922` with the recorded local
changes.

For release timing, run [pairs.py](pairs.py) with the two uninstrumented
executables, the reference image directory and case names as positional
arguments. Each case warms both binaries and runs four serial pairs in
alternating order. The compiler interval includes loading the source
through packaging the XEX. Each process checks the bytes outside that
interval. Peak resident memory covers the entire process.
