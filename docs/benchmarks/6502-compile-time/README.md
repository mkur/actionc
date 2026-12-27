# MIR6502 compile time

Median compile time for optimized cartridge TN at `$2C00` fell from
**10.964 s to 5.435 s** with the same 9,427-byte XEX. Both builds enabled
captured comparisons, placement consolidation and delayed callee analysis.
The [follow-up TN profile](../6502-tn-post-scheduling/README.md) measures
the remaining work and tests delayed pre-home analysis in a scratch build.
The five-second goal remains open for the production compiler.

## Release timing

The [implementation plan](../../archive/implementation-plans/mir6502/MIR6502_COMPILE_TIME_IMPLEMENTATION_PLAN.md)
compares prebuilt release drivers on an Apple M1 Pro. We warmed each
binary once per input, then ran four serial sweeps in alternating order.
The interval covers source loading through XEX packaging. Each run checked
its image against the reference outside that interval. Peak resident memory
covers the entire process and reports the maximum per build across samples.

| Cartridge | Pairs | Reference | Final | Time saved | Paired savings | Peak MiB |
|---|---:|---:|---:|---:|---:|---:|
| TN | 4 | 10.964 s | 5.435 s | 50.4% | 5.418–5.554 s | 88.9 → 87.5 |
| SORT | 4 | 2.840 s | 1.610 s | 43.3% | 1.222–1.252 s | 28.3 → 30.8 |
| Dijkstra | 8 | 0.821 s | 0.369 s | 55.1% | 0.445–0.473 s | 25.1 → 24.3 |

Each row below compares medians in seconds within a single measurement
group. The groups ran separately, so a shared build can have different
medians between rows.

| Change | TN | SORT | Dijkstra |
|---|---:|---:|---:|
| Filter comparison proposals | 10.879 → 9.177 | 2.845 → 2.849 | 0.824 → 0.824 |
| Lazy home and parameter facts | 9.444 → 7.602 | 3.036 → 2.145 | 0.842 → 0.477 |
| Lazy machine facts | 7.602 → 6.963 | 2.145 → 1.846 | 0.477 → 0.386 |
| Schedule rewrite callers | 6.710 → 5.990 | 1.705 → 1.633 | 0.374 → 0.370 |
| Schedule source-home callers | 5.990 → 5.435 | 1.633 → 1.610 | 0.370 → 0.369 |

The comparison change saved a full trial only on TN among these three
inputs. The small differences on SORT and Dijkstra changed sign across
pairs. The table includes four additional pairs for each of those two
controls. We also repeated the final Dijkstra group. Scheduling source-home
callers skipped no additional routines there and the paired difference
varied from a 7 ms slowdown to a 12 ms saving. SORT's peak RSS rose by
2.5 MiB in the final group. The samples overlap across builds.

## Where the time went

On optimized TN the selector keeps the baseline, the three-routine
proposal and the parameter placement continuation. It leaves the original
two-pointer comparison available for normal lowering. The
[decision rule](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md) applies only to
a single legal capture competing with a proven dual-indirect comparison.
Multiple sites still go through layout and costing. A local preference can
miss a win if later rewrites prevent the competing plan from firing. The
reference census below found no such win.

| TN cartridge work | Reference | After comparison selection | Final |
|---|---:|---:|---:|
| Core runs | 4 | 3 | 3 |
| Core callee summary builds | 8 | 6 | 6 |
| Emission requests | 81 | 80 | 80 |
| Inner emission probes | 486 | 480 | 480 |
| Rewrite analysis builds | 32,012 | 24,292 | 24,292 |
| Home definitions | 23,927 | 18,248 | 580 |
| Home liveness | 23,927 | 18,248 | 42 |
| Machine liveness | 23,927 | 18,248 | 2,227 |
| Machine values | 23,927 | 18,248 | 1,791 |
| Parameter availability | 23,927 | 18,248 | 187 |
| Solver rounds | 460 | 450 | 450 |
| Routine evaluations | 31,280 | 30,600 | 12,910 |

The [post-home driver](../../../src/mir6502/rewrite/driver.rs) accounted
for 17,180 rounds after the comparison change. It found 1,519 candidates,
recorded 1,797 blocked sites and applied 1,241 rewrites. The per-family
counts and demand for all five fields stayed identical through the later
changes. The table includes snapshots outside that driver. Timers in a
separate instrumented build put home definitions first at 1.28 s, with
only 580 requests across 18,248 snapshots. The compiler now validates the
CFG eagerly and computes each field once on demand for the lifetime of
that snapshot. There is no cross-pass cache.

The [callee solver](../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md#scheduling-within-one-exit-solve)
cut TN's 30,600 evaluations to 19,435 by scheduling rewrite callers, then
to 12,910 by scheduling source-home callers. All three builds recorded
7,514 changes. SORT exposed 78 reads of non-direct targets per runtime.
Indexed-cell write projection can follow
descendants, so those callers still run every round. A scratch build
recomputed all 111,033 skipped bodies across 13 cases before publishing
each round. Every exit matched, including all 17,690 skipped on TN
cartridge. General residence and immutable return-flag analysis retain
full rounds.

## Output and correctness

All 13 [release comparisons](../6502-analysis-reuse/README.md#output-and-correctness)
matched in XEX bytes, complete code generation results including maps
and relocations, selected routines and placement decisions. The driver
compared traced and untraced results within each build. TN still accepted
the 9,904 → 9,427 byte placement with one continuation, no callee tail
retries and 11 late cleanup preservation replays.

The [artifact checker](check_outputs.py) also compares every retained
trace event after mapping attempt and snapshot IDs. The removed TN and
TNDBG proposal accounts for one core run and its cost request. Staged
TN also loses the retry inside that discarded run. Both SORT traces
lose three events from a repeated cost request. Six other traces match
without any remapping. The peephole report records a local decline as
`captured-byte-compare-declined-dual-indirect` and reserves
`captured-byte-compare-declined-final-cost` for actual trials.

A scratch test forced 11 failures in the partial-restoration case.
It dropped the initial or restored proposal, failed each of the three
cost measurements, increased the final image, routine or ordinary home
size, removed a home count, or added fixed or allocated ZP bytes. Each
case returned the entire baseline including its checkpoint. The control
accepted the profitable routine.

| Qualification | Passed |
|---|---:|
| MIR6502 library tests | 1,714 |
| MIR6502 and MADS integration tests across 38 targets | 206 |
| Additional MADS reconstruction and relocation tests | 16 |
| Direct comparison corpus generation | 1 |
| VM runtime tests | 583 |
| Additional measured-image VM tests | 3 |

The suites used their normal ignore lists plus the indicated extra tests.
The VM exercised the measured placement images, including standalone
TNDBG and both SORT runtimes. The separate
[direct comparison corpus](../../../src/mir6502/materialize/captured_compare_measurements.rs)
disables three other optimizations to isolate the feature. Both compilers
produced identical bytes for all 128 corpus files, including all 32 XEX
images. The [VM oracle](../../../tools/vm-runtime-tests/tests/direct_comparison_measurements.rs)
checked search and print behavior on both runtimes. On cartridge TN, a
200-byte unsuccessful search still took 11,068 cycles with captures and
12,477 without. Printing an eight-byte string took 585 versus 650 cycles
for Print and 455 versus 506 for PrintFname.

The MADS and VM tests exercised LF and CRLF inputs. The scratch probe
generators produced matching Rust on LF and CRLF source trees after
normalizing host paths and line endings. A separate export of the committed
compiler without local source edits passed 13 focused tests.

## Comparison reference

The [reference census](reference.json) uses the working tree at `35ef308e`.
Its source hash matches the [analysis reuse build](../6502-analysis-reuse/measurements.json).
The [implementation plan](../../archive/implementation-plans/mir6502/MIR6502_COMPILE_TIME_IMPLEMENTATION_PLAN.md)
records the separate timing experiment.

Each row below gives the code bytes for one routine in three materialized
programs. Ordinary home counts for these routines stayed constant.

| Input | Routine | Baseline | All legal captures | After restoration |
|---|---|---:|---:|---:|
| TN | Fnamecmp | 185 | 211 | 185 |
| TN | Instr | 66 | 60 | 60 |
| TN | Print | 58 | 52 | 52 |
| TN | PrintFname | 58 | 52 | 52 |
| Mixed | Pair | 47 | 55 | 47 |
| Mixed | Keep | 30 | 24 | 24 |

The local prediction identified block 9 of Fnamecmp in TN and TNDBG and
block 0 of Pair in the mixed regression. Baseline lowering chose the
dual-indirect comparison in each of those blocks. All three captures
grew and the original selector restored all three. No accepted capture
in the corpus had this competing plan. Earlier comparisons in the same
routine can use the dual-indirect form independently.

The trial sizes are emitted image bytes before later optimizations and
packaging. TN took four core runs, including one placement continuation,
with zero callee tail retries. Turning off captured comparisons gave two
runs and grew the cartridge XEX from 9,427 to 9,445 bytes.

To reproduce, use [comparisons.py](comparisons.py) on the reference tree
with the [profile build procedure](../6502-tn-reprofile/README.md#reproduction).
The driver accepts TN, DBG or the path to one of the
[corpus inputs](../../../src/mir6502/materialize/captured_compare_measurements.rs).
Use policy D, cartridge and time mode. For the mixed case use the source
from the [two-routine regression](../../../src/mir6502/materialize/captured_comparisons.rs).
The probe writes the site, trial and decision records to standard error
and the work counts to standard output. Set `CAPTURE_OFF=1` for the
disabled control. A final cost measurement in the reference can repeat
the proposal measurement without repeating core lowering.

## Reproduction

Use the [release driver](../6502-analysis-reuse/driver.py) and the
[13 comparison cases](../6502-analysis-reuse/README.md#comparison-procedure)
with separate output directories. Run [check_outputs.py](check_outputs.py)
with the reference and candidate directories, in that order. The checker
expects the enabled reference and the final compiler. It verifies the
specific trace edits described above.

For timings, pass the reference image directory followed by the paths of
the prebuilt drivers to [pairs.py](pairs.py). Give the executables distinct
names. Use the groups `base s3`, `s3 s4a s4` and `base s4 s5a final`.
Append `--cases Sort Dijk` to repeat just the two controls. The
[measurements](measurements.json) map the names to commits and include
individual samples, paired savings and peak RSS. The same local edits
were present on both sides, including changes to fixed storage and the
KALSCOPE input. The commit alone does not reproduce the source tree.
The Rust fingerprint hashes sorted lines of the form
`src/path.rs SHA256-of-file` with a trailing LF per line.

For work counts, use the [instrumented build procedure](../6502-tn-reprofile/README.md#reproduction)
with [profile.py](profile.py) as the generator. Use policy D and the
`time` driver argument to avoid including trace replays. Use
`CHECK_SOLVER=1` on a separate run to validate every skipped routine
against the full round. Policies A and E cover the staged and shifted
controls. Keep the matching version of the instrumentation with each
compiler. For the eager snapshot counts use `profile.py` from `f12c1046`
with the compiler and timer generator from `2f182443`. For the earlier
reference census use the generator and timer from `4f4c328c`.
