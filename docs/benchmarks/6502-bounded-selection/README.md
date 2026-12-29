# MIR6502 bounded selection and exact routine reuse

28–29 December 2026 · [Design](../../MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md) · [Plan](../../MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_IMPLEMENTATION_PLAN.md)

**Both changes qualify. The 250 lines/s floor is still open.** In
the 22-room build at `-O3`, bounded selection alone took the median
from 93.44 to 27.70 seconds. Reusing routine work brought it to 26.63.
The practice build at `-O2` took 20.21 seconds. The 250 and 500 lines/s
budgets are 7.63 and 3.82 seconds for practice, 9.34 and 4.67 seconds
for the full build. TN exceeded 500 lines/s at all three goals.

## Release CLI results

Seconds per build on an Apple M1 Pro, macOS 15.8.5, rustc 1.99.0.
A uses the nested search, B adds reuse, C uses the bounded search
alone and D combines both changes. Throughput uses the physical
application lines including imports, 1,908 for practice, 2,334 for
the 22-room build including generated data, 2,356 for TN and 11 for
the small control.

| Program | Goal | A | B | C | D | A / D | D lines/s |
|---|---|---:|---:|---:|---:|---:|---:|
| Practice | `-O2` | 31.073 | 29.682 | 20.664 | 20.214 | 1.54× | 94.4 |
| Practice | `-O3` | 81.034 | 75.993 | 24.471 | 23.835 | 3.40× | 80.0 |
| Practice | `-Os` | 31.685 | 30.360 | 21.307 | 20.855 | 1.52× | 91.5 |
| 22 rooms | `-O2` | 35.065 | 33.224 | 23.143 | 22.342 | 1.57× | 104.5 |
| 22 rooms | `-O3` | 93.441 | 86.559 | 27.698 | 26.631 | 3.51× | 87.6 |
| 22 rooms | `-Os` | 36.147 | 34.547 | 23.903 | 23.324 | 1.55× | 100.1 |
| TN cart | `-O2` | 3.373 | 3.322 | 3.353 | 3.333 | 1.01× | 706.9 |
| TN cart | `-O3` | 3.370 | 3.281 | 3.309 | 3.351 | 1.01× | 703.0 |
| TN cart | `-Os` | 3.624 | 3.581 | 3.586 | 3.621 | 1.00× | 650.7 |
| TN standalone | `-O2` | 3.419 | 3.342 | 3.400 | 3.355 | 1.02× | 702.2 |
| TN standalone | `-O3` | 3.270 | 3.244 | 3.236 | 3.264 | 1.00× | 721.7 |
| TN standalone | `-Os` | 3.715 | 3.703 | 3.729 | 3.694 | 1.01× | 637.8 |
| ALLOCATE cart | `-O2` | 0.107 | 0.106 | 0.107 | 0.107 | 0.99× | 102.3 |
| ALLOCATE cart | `-O3` | 0.106 | 0.106 | 0.108 | 0.107 | 0.99× | 102.7 |
| ALLOCATE cart | `-Os` | 0.111 | 0.111 | 0.110 | 0.109 | 1.02× | 100.8 |

The [240 process measurements](rounds.csv) contain one warm-up and
three serial rounds per combination with rotating build order.
The `-O2` warm-up used the implicit default. Every run includes loading
through writing the XEX, with byte checks outside timing. No listings,
reports or traces ran during timing. [Summary statistics](timings.csv)
give medians, ranges, CPU seconds and peak RSS.

Across the 18 measured Robot processes per build, C took 424.84 wall
and 423.12 CPU seconds. D took 411.87 and 410.59. Reuse reduced every
Robot median, by 2.1–3.9% over C. Peak RSS across these runs was 200.9
MiB with C, 207.2 MiB with D and 217.4 MiB with A. For TN the difference
between C and D changes sign across goals. All six D medians remained
within 0.07 seconds of A. The small case had zero hits and changed by
at most a few milliseconds.

### Normal release recheck

After enabling both defaults, a fresh ordinary release passed another
[60 output checks](release-rounds.csv) using the same inputs, warm-ups
and three repetitions. [Normal release medians](release.csv) include
loading, compilation and XEX writing. D and the normal release
were measured at different times. Use A through D
above for the paired comparison.

| Program | `-O2` seconds | `-O3` seconds | `-Os` seconds |
|---|---:|---:|---:|
| Practice | 20.21 | 23.70 | 20.87 |
| 22 rooms | 22.54 | 26.62 | 23.27 |
| TN cart | 3.41 | 3.41 | 3.73 |
| TN standalone | 3.29 | 3.28 | 3.61 |

## Where the savings came from

The two Robot providers have the same counts for core runs and
emissions. The core includes mandatory helper resolution. Emissions
also include layout and other selectors outside the bounded search.

| Robot goal | Core runs A → D | Emissions A → D | D hits / requests, practice | D hits / requests, full |
|---|---:|---:|---:|---:|
| `-O2` | 30 → 15 | 132 → 83 | 667 / 1,485 | 674 / 1,515 |
| `-O3` | 102 → 21 | 312 → 89 | 1,243 / 2,079 | 1,256 / 2,121 |
| `-Os` | 30 → 15 | 134 → 85 | 667 / 1,485 | 674 / 1,515 |

At `-O2` the two aggregate sides consume two baselines, seven family
proposals, four placement resumes and two product resumes. At `-O3`
six inline trials add six runs. Neither case needs a subset retry.
TN still needs three core runs and 24 emissions at `-O2`. Reuse serves
66 of its 291 routine visits.

In practice at `-O2`, 818 of 1,485 visits still execute the prefix.
The first mismatching dependency accounts for each miss. There are
194 cold, 388 layout, 194 settings and 12 routine mismatches plus 30
machine bypasses. A changed layout prevents checking for further
differences. Counting all 388 as potential hits would overstate the
opportunity. At `-O3` the corresponding counts are 194, 388, 194, 18
and 42. A smaller layout key would require proof of every dependency,
including failed lookups.

The instrumented comparisons recomputed 63,942 hits under the nested
schedule and 8,826 under the bounded schedule. All agreed exactly.
The paired decision, prepared state, output and report checks also
agreed. Across the two different schedules, nine Robot cases have
different decision and prepared-state histories. Expansions no longer
repeat later choices. Final XEX, listings and diagnostics match. Site
reports change in 33 cases, covering Robot, the three benchmark
programs and Lander. The bounded driver drops speculative reports and
selected-path replays from the nested search.

### Remaining cost

A separate macOS `sample` run on the normal `-O2` practice build
collected 3,177 compiler worker stacks, sampling every 5 ms while
the compiler ran. The emitted image matched the control. The counts
include descendants and overlap. For example, a placement resume
can execute both callee analysis and late cleanup.

| Stack contains | Samples | Share |
|---|---:|---:|
| Placement or product resume, `preparation::resume_image` | 1,773 | 55.8% |
| Any late cleanup function | 1,337 | 42.1% |
| `parameter_homes::select_placements` | 1,250 | 39.3% |
| Known callee analysis | 879 | 27.7% |
| `selection::Driver::fixed` | 805 | 25.3% |
| `materialize::callee_scope::run` | 764 | 24.0% |
| Verification | 630 | 19.8% |

All 15 practice core runs at `-O2` still take the callee fallback.
The six resumes account for more samples than initial fixed evaluation.
Investigate repeated callee work and cleanup on those resumes before
extending the prefix. Reusing an earlier placement proof or callee
summary would require its own dependency and rollback checks.

## Runtime checks

The full MIR6502 library and 43 integration targets exercised optimized
and unoptimized paths, ABI, placement, reporting and relocation.
After the fixes the affected targets passed, including all 16 phase
trace tests. Twenty optional MADS tests covered reassembly, relocation
and line endings. The VM suite ran both runtimes. The two initial scalar
failures were fixed and the affected VM targets passed on rerun.
Both optional SORT tests passed using the measured
entry points and images. A separate tree built from the staged compiler
and tests also passed the copy, constructor, scalar and selector checks.
It retained the committed checkpoint policy. The measured workspace
includes an existing local change that keeps the placement checkpoint
when copy forwarding retains all stores, with its matching test changes. The TN and TNDBG directory, panel, menu and copy checks
passed at `$2C00` on both runtimes.

The practice and full PAL checks covered pause, overlap, clipping,
redraws, game over and restart. [All 22 rooms](pal.csv) completed in
38,315 frames, with zero missed frames and a peak VCOUNT of 154.
The full `-O3` XEX is 25,200 bytes. The loaded segment ends at
`$9263`. Including the final 128-byte bitmap places the first free
byte at `$93CC`, 1,076 bytes below `$9800`.

## What was measured

The [compile-time audit](../6502-mr-robot-compile-time/README.md)
used local compiler and game edits. The control includes those edits,
the motion variant and eight direct assignments. The release comparison
used one later compiler snapshot with two private switches. The four
ordinary binaries have no profiling hook or policy option on the CLI.

| Build | Search | Exact routine prefix reuse |
|---|---|---|
| A | Nested | Off |
| B | Nested | On |
| C | Bounded | Off |
| D | Bounded | On |

The [inputs](inputs.csv) fingerprint the application entry points, the
four generated probes, both Robot providers and the TN sources. Also
see the [case definitions](../6502-release-quality/cases.csv). The
historical hashes for that suite refer to other source revisions.
Use the pre-change release built from the same working tree as the
control. A clean checkout alone cannot reproduce pending edits.

| Rust sources | SHA-256 |
|---|---|
| Control before the implementation | `513adc92a894b0c83de2a9355f1b0e7bb03ff32241cc80b694ba50217cb99d2b` |
| Qualification before changing the switches | `52232ae5a83ef01206040271d097cb1e7bcbae800565771b918c757303655c7a` |

The Rust source digest after enabling both switches was
`d7880239de347120b9a4eaa057d7aef457a0407ca76933a93b3c35b0c83ea82c`.

The [build script](build.py) hashes sorted repository-relative Rust
paths under `src`, each followed by a NUL, file bytes and a NUL.
It creates temporary source copies. The [matrix](matrix.py) compiles
62 cases plus the 22-room image at each goal, with diagnostics and
listings. [Each row](images.csv) records the XEX length and SHA-256
of the XEX, listing and diagnostics. All four builds and the frozen
control agreed on every row. [Reassembling](assemble.py) all 189
listings with MADS produced the same bytes.

### Independent checks

The [instrumented compiler](profile_work.py) recomputes each hit and
compares the typed routine and ordered local statistics. It also
captures normalized decisions and identities for prepared programs,
checkpoint inputs, selected MIR and the complete generated output,
including the maps and relocations. These identities are comparisons
for the experiment. Eligibility in the compiler uses typed equality.
[Paired observations](observations.csv) compare A with B and C with D.
These detailed runs include site reporting. The nested search can
replay work to produce reports, so use [ordinary counters](work.csv)
to assess actual work without reporting.

[Profiling](profiling.csv) separates checking the shared context,
comparing individual inputs, copying and executing the prefix. These
are cumulative nanoseconds in separate, instrumented runs under
concurrent load. The recomputation assertions are outside those timers.
The storage counter sums newly retained routine structures, blocks,
operations and temp arrays. It excludes nested allocations and is a
lower bound on cumulative copying. Use peak process RSS for memory
comparisons.

### Interaction found by the VM suite

A nonvolatile aggregate copy to an indirect result buffer can satisfy
the proof that all reads are named. Expanding it to individual pointer
stores loses that proof. In the first
[argument capture case](../../../tools/vm-runtime-tests/tests/scalar_captures.rs)
the copy saved three bytes. Scalar capture elimination alone saved
60. A reduced case with a single nested call instead favored the copy
by one byte.

The selector detects that conflict on the source when a winning copy
would prevent a pending scalar batch from removing stores while keeping
their homes. The two proposals then use the same baseline. They pass
their own checks independently. The smaller measured image wins and a
tie keeps the copy. Only the winner's witnesses and report survive.
The [regression](../../../src/mir6502/selection.rs) checks both outcomes
with exactly three evaluations including the baseline. A separate test
checks four nonempty families in five evaluations with one or several
sites. Another moves a callee parameter into ZP without editing its
caller and verifies that the earlier call proof fails.

## Reproduction

Run from the root with a fresh work directory on a POSIX host. Use
the generated modules from the [sample setup](../../../samples/mr-robot/README.md).
The full case uses `build/mr-robot/original/pack.act` and
`build/mr-robot/graphics/atariart.act`. Prepare them before timing.
The four small generated probes use the existing
[LF and CRLF fixture generator](../6502-address-across-calls/focused.py).

```sh
bench=docs/benchmarks/6502-bounded-selection
work=build/bounded-qualification
mkdir -p "$work"
export PYTHONDONTWRITEBYTECODE=1
unset ACTIONC_MIR6502_PEEPHOLES
PYTHONPATH=docs/benchmarks/6502-address-across-calls \
  python3 -c 'from focused import cases; list(cases())' "$work"
python3 "$bench/build.py" "$work" A B C D
for variant in A B C D; do
  python3 "$bench/matrix.py" "$work" "$variant"
done
cmp "$work/inputs.csv" "$bench/inputs.csv"
python3 "$bench/assemble.py" "$work/D"
python3 "$bench/build.py" "$work/observer" --profile-work D
python3 "$bench/profile_work.py" "$work" "$work/observer/D/actionc-emit" \
  --output "$work/reports.jsonl"
python3 "$bench/measure.py" "$work" --counts --output "$work/counts.jsonl"
python3 "$bench/measure.py" "$work" --control "$work/A" \
  --cases allocate-cart tn-cart tn-standalone robot-standalone robot-full \
  --output "$work/times.jsonl"
python3 "$bench/results.py" "$work" --dest "$work" \
  --profiles "$work/reports.jsonl" --counts "$work/counts.jsonl" \
  --timings "$work/times.jsonl"
```

[Measurement](measure.py) requires `os.wait4`. Keep the machine idle
during the serial timing run. The [result checks](results.py) require
each build, case, goal and round, check the hashes and reconcile the
work counts. Recheck the normal release by copying its `actionc` binary
to `$work/R/actionc` and running the same measurement with
`--builds R --control "$work/A"` and a separate output path. Supply that file to `results.py` with
`--release` to recreate both release tables.
