# MIR6502 compile time after layout transfer

> **Historical evidence.** See the [follow-up results](production.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

23 December 2026 · Workspace at `47957c3e` · [Previous measurements](../6502-layout-transfer/README.md)
· [Production results](production.md)

**Pass the flag writes already computed in `apply_op` to its two Z/N
helpers.** This removes two identical effect classifications per reachable
instruction transfer. It needs no new lifetime, cache, verifier exemption
or change to the placement search. The [disposable experiment](flags.py)
won every pair on both workloads.

| Workload | Release median | With flag reuse | Median paired saving |
|---|---:|---:|---:|
| Mr. Robot practice, standalone | 5.383 s | 4.577 s | 794 ms (14.8%) |
| TN, cartridge | 2.985 s | 2.623 s | 357 ms (12.0%) |

These are the [four paired rounds](flags.csv) for the flag experiment.
Each measurement series has its own release control. Wall times drifted
between series, so compare builds within a round. All 128 timed and warm-up
compiles across the audit reproduced their release XEX. The checked runs
also matched listings and diagnostics. This audit used disposable builds.
The [implementation](production.md) subsequently adopted flag reuse and
remeasured the source-home opportunity.

### Priorities

1. **Reuse flag writes.** This is the largest measured saving on both
   programs and the smallest change. Qualify it independently, including
   register and flag provenance across calls.
2. **Reassess repeated source-home solves after that change.** A single
   previous result saved about 5% on each current workload. The solves
   themselves benefit from cheaper machine-value transfer, so their
   remaining payoff needs measuring before changing ownership.
3. **Defer longer-lived caches.** Keeping the last machine state saves
   another 207 / 41 ms after flag reuse. Retaining full rewrite inputs
   increases memory use. Keep the existing placement policy, and hold off
   on broader routine reuse or further emission work unless a fresh
   measurement clears the proposed 5% threshold.

## Where the time goes

The release compiler in this workspace took **5.621 s** for Mr. Robot practice
(standalone at `$3000`) and **3.138 s** for TN (cartridge at `$2C00`).
Median process CPU times were 5.579 s and 3.103 s. The two workloads spend
most of their time on a single compiler thread.

The [profile](profile.csv) assigns each interval to one row below. These
are milliseconds on the instrumented worker thread. The breakdown uses
elapsed time, with process CPU measured separately. Rows group independently
rounded medians, so they can differ slightly from the total.

| Work | Mr. Robot | TN |
|---|---:|---:|
| Whole-program callee analysis | 1,378 | 1,040 |
| Machine-value analysis and queries outside callee analysis and verification | 784 | 218 |
| Pre-home and post-home snapshots and first queries, including reaching definitions | 702 | 588 |
| Remaining pre-home and post-home rewrite driver work | 654 | 319 |
| MIR verification excluding callee analysis | 492 | 224 |
| Emission and layout excluding verification and maps | 257 | 121 |
| Building physical maps | 127 | 74 |
| Placement planning and physical checks after accounting for the work above | 146 | 81 |
| MIR program, routine and block clones outside the earlier analysis and emission scopes | 42 | 29 |
| Remaining late cleanup and preservation | 59 | 38 |
| Other core and backend work | 684 | 304 |
| Worker time outside `generate_output_impl`, including frontend, NIR and packaging | 324 | 115 |
| **Timed worker** | **5,674** | **3,160** |

Throughout, paired figures give Mr. Robot first and TN second.
Callee analysis takes **24.3% and 32.9%**. The rewrite policy costs
694 / 610 ms and the source-home policy 684 / 430 ms. The two policies
differ in what they can assume about normal returns, memory writes and
origin. Sharing between them would change the analysis contract.

The inclusive measurement of `emit_with_layout` is 834 / 514 ms. Charging
nested verification and maps to their consumers leaves **4.5% and 3.8%**
for emission itself, including 188 / 84 ms in the inner layout probes.
Even eliminating all those probes would fall short of a 5% improvement.
For cloning, 149 / 112 whole-program clones cost 34 / 24 ms including the
routines and blocks they own. Those figures omit copies inside other data
structures. For example, copying the query inputs into machine-value
analysis costs another 60 / 91 ms, including 27 / 62 ms for callee facts.
These are overlapping views of the table.

## The same operation gets classified three times

[Machine-value transfer](../../../src/mir6502/analysis/machine_values.rs#L402)
computes the [effects of an operation](../../../src/mir6502/analysis/effects.rs#L367)
to invalidate register and memory facts. Two more calls in
[`explicit_zn_result`](../../../src/mir6502/analysis/machine_values.rs#L997)
and [`explicit_zn_register_result`](../../../src/mir6502/analysis/machine_values.rs#L1062)
used to build the same summary again, just to read `machine.flag_writes`.
This happened in the dataflow solver and when reconstructing values at
an instruction. The two helpers have a single caller each.

| Per compilation | Mr. Robot | TN |
|---|---:|---:|
| All `classify_op` calls | 12,954,311 | 6,630,544 |
| In machine-value dataflow | 3,302,664 | 2,603,091 |
| In machine-value queries | 3,302,199 | 881,931 |
| Two redundant calls per reachable transfer | 4,403,242 | 2,323,348 |
| Share of all classifications | 34.0% | 35.0% |

These are dynamic calls from the untimed census. The redundant count
is two thirds of the sum of the preceding two rows. Passing the
existing `MirFlagSet` preserves the exact guaranteed writes, special
handling of calls, the distinction between a known byte and its
register, and the separate possible-write checks.

[Independent stack samples](sampling.csv) on the unmodified compiler
put 2,018 of 4,892 Mr. Robot samples (41%) and 916 of 2,719 TN samples
(34%) inside classification or destruction of an operation effect summary.
Of those, 1,251 and 493 respectively ended in the system allocator.
The summary owns vectors and ordered sets for several kinds of effects.
These samples include necessary work across analysis, verification and
rewriting. Only the two repeated calls are targeted here.

## What could actually be saved

The [flag experiment](flags.csv) saved 777–815 ms on Mr. Robot and
354–369 ms on TN. Median CPU savings were 794 / 357 ms. A second control
with the experimental machinery present and all switches off cost
20 / 9 ms compared with release. The flag variant uses that same machinery
with only the two redundant calls removed.

Combining flag reuse with the last machine-state cursor saved 1,013 / 402 ms
against release. Comparing directly with flag reuse alone gives the cursor
an incremental 4.5% / 1.6%. Separate paired medians need not sum to the
median of the combined change.

The [first series](experiments.csv) measured three changes independently
over five rounds. The two time columns give median paired wall time
saved against the unmodified release in the same round. The percentages are medians
of the individual paired percentages. Each active probe won all five pairs.

| Disposable change | Mr. Robot | TN | Paired peak RSS change, MiB |
|---|---:|---:|---:|
| Remember the last position in one machine-value analysis | 523 ms (9.7%) | 97 ms (3.3%) | +5.7 / +1.1 |
| Keep the most recent source-home solve | 291 ms (5.4%) | 152 ms (5.1%) | +3.0 / +2.7 |
| Keep every rewrite solve in a late pipeline | 191 ms (3.6%) | 289 ms (9.6%) | +18.0 / +10.8 |

Release medians in this series were 5.400 / 2.999 s. The same experimental
binary with all options off cost 31 / 14 ms relative to release. Paired
CPU savings were within 4 ms of the wall savings. Peak RSS varied more,
especially on Mr. Robot. Retaining full programs to look up all prior
rewrite summaries is expensive. A more focused alternative would save
only the facts attached to an already owned baseline or witness. Such
a change would need its own measurements and explicit lifetime rules.

## Repeated queries and callee solves

[`state_at`](../../../src/mir6502/analysis/machine_values.rs#L310)
starts at the block entry and walks every preceding instruction. Two
successive queries of A and Z/N at the same return repeat the entire walk.
Queries at increasing positions also repeat a growing prefix. Across all
callers, these queries took **700 / 179 ms**, including time already
charged to callee analysis and verification. On Mr. Robot, 198 ms went
to register-copy forwarding alone outside callee solves. The
[checked cursor experiment](checks.csv) retained one position and complete
state in each immutable analysis. A different block or an earlier position
starts over. This skipped 872,734 of 1,100,733 prefix operations on Mr. Robot
and 172,166 of 293,977 on TN. It overlaps the flag change because each
skipped instruction also avoids classification.

The following amounts are the inclusive time spent **after the first
request** for each matching input in the baseline. Each row is an upper
bound for that workload before paying any reuse cost. Do not add them.
Verification contains source-home analysis, and machine-value queries
run inside both callee policies.

| Request | Mr. Robot repeats / calls | Time | TN repeats / calls | Time |
|---|---:|---:|---:|---:|
| Source-home summaries with the same origin | 14 / 28 | 340 ms | 7 / 17 | 177 ms |
| Rewrite summaries | 20 / 54 | 261 ms | 30 / 55 | 332 ms |
| MIR verification at the same phase, binding readiness and origin | 15 / 55 | 293 ms | 7 / 35 | 124 ms |
| Reaching definitions for an equal routine | 610 / 880 | 121 ms | 440 / 845 | 240 ms |

Every source-home repeat matched the immediately preceding source-home
request. The [residence constructor](../../../src/mir6502/parameter_homes/calls.rs#L28)
also builds stage-specific facts. Only the plain summary at the same
origin was reused in the experiment. Entry analysis, verification,
physical checks and relocation checks still ran.

All repeated rewrite solves occurred inside individual late pipelines.
Of the 20 / 30 repeats, 12 / 14 were for a selected input also analyzed
by the immediately preceding selector (158 / 155 ms). TN's 11
[preservation replays](../../../src/mir6502/late_cleanup/preservation.rs)
accounted for another 121 ms of repeated solves within 166 ms of total
replay time. Mr. Robot never reached that replay loop. Even when a summary
matches, the replay must establish the transformation against the current
physical addresses.

The reaching-definition census compares complete typed routines across
the compile. Matching only the previous observation of the same routine
ID reduces the opportunity to 166 / 149 matches costing 29 / 70 ms.
Equality alone cannot authorize reuse across generations or placements.
A broader investigation of unchanged routines would need to account
for the individual analyses' dependencies and invalidation costs.

## Which decisions pay for the work

Each row includes all the work under the decision, including the analyses
above. The initial row includes two core runs for captured comparisons.
Each later executable resumes the chosen core input and completes the
late pipeline. Planning includes proposal discovery and the coordination
outside those attempts. The worker time outside the backend is omitted.

| Workload and decision | Time | Core runs | Verifier calls | Emissions | Maps |
|---|---:|---:|---:|---:|---:|
| Mr. Robot initial | 1,439 ms | 2 | 19 | 10 | 12 |
| Placement planning | 116 ms | 0 | 0 | 0 | 0 |
| Parameter homes | 1,035 ms | 1 | 12 | 7 | 12 |
| Cross-call homes | 1,410 ms | 1 | 12 | 7 | 12 |
| Byte products | 1,342 ms | 1 | 12 | 7 | 12 |
| TN initial | 1,412 ms | 2 | 20 | 12 | 16 |
| Placement planning | 76 ms | 0 | 0 | 0 | 0 |
| Cross-call homes | 1,548 ms | 1 | 15 | 10 | 16 |

The Mr. Robot cross-call and product trials each emit seven times,
as does the parameter trial. They request 13 and 12 source-home
solves, compared with one in the parameter trial. The TN cross-call trial
makes 16 such requests with two fewer emissions than the initial run.
Skipping a trial can change the selected program. The [earlier image comparison](../6502-emission-study/trials.csv)
recorded smaller executables after every one of these proposals. Keep
the selection policy and its correctness checks intact.

## Controls and reproduction

Measurements used an Apple M1 Pro, macOS 15.8.2, rustc 1.99.0 and
Python 3.15.3. The workspace includes pre-existing compiler edits.
The [source fingerprint](measure.py) over sorted Rust paths under `src`
and their SHA-256 values was
`a1ccaafb6d091d96c4c3e02a25dfaf345caf2144aaab0ddf44f853f6f1b1107f`.
Both reference XEX files (13,024 and 9,427 bytes) and both listings matched
the [earlier qualification](../6502-layout-transfer/qualification.csv)
by SHA-256. A clean checkout can have different inputs and results.

- [Baseline timings](timing.csv) use the
  [same fresh CLI runner](../6502-emission-study/run.py) as the layout
  study. Six serial rounds alternate release and instrumented builds after
  warming both. `wait4` supplies CPU time and peak RSS. The median paired
  elapsed overhead was 87 / 51 ms. The [timer](profile.rs) runs on the
  compiler worker. Process startup, joining and writing the timing record
  fall outside its total.
- The [instrumentation](instrument.py) records the hierarchy of scopes.
  Each aggregate clone uses the same fields as its derived implementation.
  Only a separate untimed run counts effect classifications and compares
  complete typed MIR values. Request identity includes policy and origin
  for callee solves, and phase, binding readiness and origin for verification.
  The [summary](summarize.py) checks scope and call counts and the ordered
  request paths and keys against each timed run. In `profile.csv`,
  `exclusive` and `trial` each partition the worker time. `inclusive`,
  `queries` and `by trial` describe overlapping scopes. In `requests`,
  milliseconds cover repeated calls only.
- The [cost probes](experiments.py) are generated in disposable copies of
  the source tree. The rewrite probe retains all distinct plain rewrite
  inputs for one late pipeline, including cleanup and replay. The source-home
  probe retains just the last program, origin and summary on the worker.
  Both compare complete typed inputs and charge for cloning retained programs
  and returning owned summaries. These tables measure a possible saving.
  The [existing ownership contract](../../MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md#pipeline-boundaries)
  still keeps the analyses scoped to their current owners.
- The [comparison runner](compare.py) rotates the order so every variant runs
  once in each position. Round zero is warm-up in every series. Timed runs
  check XEX bytes against the original release after each process. Separate
  checked runs enable the probes together and compare XEX, assembly listings
  and diagnostics with the release. They also recompute every reused callee
  result and every successful machine-state query from fresh inputs. This
  is a two-workload cost audit. Backend and VM qualification would be needed
  before adopting any of the experiments. All three source generators
  also produced equivalent Rust text from LF and CRLF copies of the sources.

Run the original experiment from the pre-change sources (`0e4429df` plus
the workspace edits) on a POSIX host with Python 3.10 or newer. The flag
probe expects both old classification calls. Use a fresh absolute output
directory and keep unrelated builds idle while timing. The generators
copy `src` and link other build inputs.

```sh
set -eu
here="$PWD/docs/benchmarks/6502-post-layout"
out="$(mktemp -d)"
mkdir "$out/base"
for v in base timed trials flags; do
    dest="$out/$v"
    case "$v" in
        base) manifest="$PWD/Cargo.toml" ;;
        timed) python3 -B "$here/instrument.py" "$dest" ;;
        trials) python3 -B "$here/experiments.py" "$dest" ;;
        flags) python3 -B "$here/flags.py" "$dest" ;;
    esac
    if test "$v" != base; then manifest="$dest/Cargo.toml"; fi
    CARGO_TARGET_DIR="$dest/target" cargo build --locked --release \
        --manifest-path "$manifest" --bin actionc
    cp "$dest/target/release/actionc" "$dest/"
done
python3 -B "$here/../6502-emission-study/run.py" "$out/cases" \
    "$out/base" "$out/base" release:ref --jobs 1
python3 -B "$here/measure.py" "$out"
python3 -B "$here/compare.py" "$out"
python3 -B "$here/compare.py" "$out" --flags
python3 -B "$here/summarize.py" "$out"
```

The optional sampling cross-check uses macOS `sample` with Rust v0
symbols. The [parser](samples.py) counts the worker only, subtracts
children from each stack node and counts each observed leaf once per
category. Sampling starts after launch and can miss inlined frames.

```sh
"$out/base/actionc" --mode mir6502 -o "$out/robot.xex" --runtime standalone \
    --origin 0x3000 --module-path samples/mr-robot/practice samples/mr-robot/main.act &
pid=$!
sample "$pid" 7 1 -file "$out/robot.sample"
wait "$pid"
"$out/base/actionc" --mode mir6502 -o "$out/tn.xex" --runtime cart \
    --origin 0x2C00 samples/tn/modern/TN.ACT &
pid=$!
sample "$pid" 4 1 -file "$out/tn.sample"
wait "$pid"
cmp "$out/robot.xex" "$out/cases/robot-standalone/release-ref0/image.xex"
cmp "$out/tn.xex" "$out/cases/tn-cart/release-ref0/image.xex"
python3 -B "$here/samples.py" "$out/robot.sample" "$out/tn.sample" > "$out/sampling.csv"
```
