# Where standalone compilation spends time after batching and pointer deferral

30 December 2026 · Compiler `49c23ffb` · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0

**TN compiles in 1.209 s and full Mr. Robot in 2.527 s.** Against the
[first audit](../6502-standalone-time-audit/README.md) the median fell by
251 ms (17.2%) and 208 ms (7.6%). The largest changes were in core
trials and late selection. These are separate runs on the same machine.
The [comparison batching](../6502-captured-comparison-batching/README.md)
and [pointer validation](../6502-late-pointer-validation/README.md)
experiments provide paired measurements of each change.

| Standalone MIR6502 `-O2` | TN | Full Mr. Robot |
|---|---:|---:|
| Release CLI elapsed time, six-run median | 1,209 ms | 2,527 ms |
| Range | 1,204–1,219 ms | 2,523–2,546 ms |
| Process CPU median | 1,207 ms | 2,524 ms |
| Worker allocation requests, previous → current | 16.56M → 14.15M | 30.33M → 28.44M |
| XEX bytes, unchanged | 9,193 | 25,200 |
| [Time target](../6502-standalone-cost/README.md) | 800 ms | 3,000 ms |

## First experiment

**Try answering reaching-definition queries within a basic block
before solving the entire routine.** The current compiler computes
which assignments can reach each use of a temporary byte. In both
applications, most consumers only ask about assignments earlier in
the same straight-line sequence of operations.

| [Observed queries](queries.csv) | TN | Full Mr. Robot |
|---|---:|---:|
| Single earlier definition in the same block | 6,930 of 6,934 | 6,983 of 7,059 |
| Other answers | 4 | 76 |
| Entire analyses with only local answers | 531 of 535 | 518 of 565 |
| Time constructing those analyses | 156.2 ms | 67.6 ms |
| Allocation requests constructing them | 3,183,934 | 1,483,413 |

The remaining queries each returned a single definition. The observations
exclude definitions later in the block that may arrive over a loop backedge.
Neither input exercised an empty, ambiguous or erroneous query.

[Handle](../../../samples/tn/modern/TN.ACT#L1075) alone accounted for
102.4 ms and 2.05 million allocation requests across 23 solves. Its
largest input had 74 blocks. All 540 queries had a local answer.
Initial lowering and rebinding each ran 11 solves and asked 268 questions.
Every rebinding solve repeated an earlier input. One further solve during
a core trial took 8.9 ms to service four queries. The largest game routine
by this measure, the player artwork routine, took 8.9 ms across 18 solves.
The [routine table](routines.csv) ranks the four largest contributors
to each local analysis.

The [snapshot](../../../src/mir6502/analysis/prehome.rs#L67) already
builds the result lazily, once per snapshot. The first request still
[solves all reachable blocks](../../../src/mir6502/analysis/reaching_defs.rs#L102).
The [consumer](../../../src/mir6502/rewrite/context.rs#L254) asks about
a specific byte. Look for its last definition strictly before the use
in the same reachable block, including block parameters where applicable.
Keep the existing solver for any unresolved query, entry-state question
or invalid site. Compare answers against the existing solver before
measuring release time. Include joins, loops, byte lanes of word values,
unreachable code and a definition in the querying operation itself.

The table measures existing work. Local lookup, building an index and
falling back all have costs. Even saving the entire 156 ms would leave
TN about 253 ms above its target.

## Where the time went

Each [stage](phases.csv) owns a separate part of the compiler worker.
Individual medians need not sum to the worker median. The last two
columns count allocation requests, including reallocations.

| Stage | TN old → new ms | Game old → new ms | TN M | Game M |
|---|---:|---:|---:|---:|
| Frontend and CLI remainder | 15 → 15 | 31 → 32 | 0.15 | 0.47 |
| Prepare and optimize linked NIR | 67 → 66 | 382 → 382 | 0.79 | 4.21 |
| Set up the MIR core | 8 → 8 | 25 → 25 | 0.12 | 0.37 |
| Build the initial core | 233 → 228 | 346 → 342 | 3.33 | 4.70 |
| Freeze the initial plan | 5 → 5 | 11 → 11 | 0.06 | 0.12 |
| **Try core optimizations** | **235 → 98** | **772 → 628** | 1.18 | 7.09 |
| Choose parameter and local homes | 23 → 23 | 33 → 33 | 0.26 | 0.42 |
| **Apply placement, rebuild and resolve spills** | **280 → 272** | **420 → 421** | 3.71 | 5.29 |
| **Late selection** | **375 → 267** | **419 → 370** | 2.42 | 3.06 |
| Late cleanup | 185 → 189 | 241 → 247 | 1.73 | 2.12 |
| Finalize the image | 23 → 22 | 33 → 34 | 0.22 | 0.32 |
| Check chosen homes | 9 → 9 | 11 → 11 | 0.12 | 0.13 |
| Other backend work | 9 → 8 | 18 → 18 | 0.06 | 0.15 |
| **Worker total** | **1,467 → 1,214** | **2,749 → 2,561** | **14.15** | **28.44** |

The [trace counts](work.csv) still show one placement decision, one
verified image, one late pass, one cleanup, one full layout solve and
one encoding per application. Neither optimization retried. Preservation
replay fell from 171 to 71 ms on TN and from 149 to 105 ms on the game.
The remaining register-copy replays took 19 and 40 ms respectively.

### What a small core edit still costs

The [pass after local lowering](../../../src/mir6502/materialize.rs#L1796)
assigned physical bytes and revisited every routine once during TN trials
and four times during game trials. In the first audit the counts were
three and five. The latest [trial breakdown](breakdown.csv) shows
2.7 and 27.5 ms of local lowering, followed by **48.5 and 437.2 ms**
in those whole-program passes. On the game, 100, 99, 99 and 98 of 101
input routines were identical to the preceding pass. Across the four
trials, structural rewriting still ran 404 times. A matching routine
alone cannot establish that its callees or addresses stayed unchanged.

Choosing homes took 23 and 33 ms. Applying the choice invalidated local
lowering for 53 and 70 routines. During [rebinding](../../../src/mir6502/preparation/leaf.rs#L122),
local lowering took 162 and 209 ms, and the pass over all routines took
another 48 and 109 ms. Spill discovery took 22 and 39 ms. All these
costs are included in the placement row.

## Which analyses repeat

A separate run compared actual MIR inputs. A repeat means the same
input appeared earlier in the request, possibly in a different stage.
The [input counts](repeated.csv) show inclusive time. For example,
verification calls callee analysis, which can run machine-value analysis.
Adding those times would count some work three times.

| Analysis | TN repeats / calls | TN repeated ms | Game repeats / calls | Game repeated ms |
|---|---:|---:|---:|---:|
| Verify MIR | 8 / 30 | 58.3 | 15 / 49 | 120.4 |
| Callee exit facts | 13 / 34 | 95.1 | 11 / 29 | 114.1 |
| Machine values | 8,179 / 11,151 | 108.2 | 8,779 / 12,528 | 143.8 |
| Storage definitions | 1,882 / 2,196 | 47.4 | 3,602 / 4,169 | 187.4 |
| Reaching definitions | 132 / 535 | 72.3 | 170 / 565 | 27.3 |

Counting each [outermost repeat](overlap.csv) once gives **303 ms and
3.93 million requests on TN**, **482 ms and 5.84 million on the game**.
These intervals overlap the stage totals and the local-query experiment.
They include work needed to establish valid facts. They say nothing about
the cost of retaining, looking up or invalidating those facts.

### Three boundaries worth investigating

On both inputs the [verifier history](passes.csv) shows an identical
pre-emission input checked a second time at each of these boundaries.

| Second check | TN ms | Game ms |
|---|---:|---:|
| [First late selector after binding](../../../src/mir6502/preparation/leaf.rs#L194) | 16.6 | 24.6 |
| [Cleanup measures its entering program](../../../src/mir6502/late_cleanup/mod.rs#L62) | 16.3 | 24.2 |
| [Final image after accepted cleanup](../../../src/mir6502/mod.rs) | 16.1 | 24.5 |

Together these account for about 49 and 73 ms. Investigate keeping
[verification evidence](../../../src/mir6502/pre_emission.rs#L12)
with the same owned, unchanged program across those boundaries. A change
of program, phase, origin or binding context still needs its own check.
Full verification took 228 and 378 ms, including 119 and 131 ms computing
callee exit facts. The first audit measured 253 and 401 ms.

The [caller breakdown](callers.csv) also explains why a single saved
result per routine would help some analyses much more than others.
For machine values, matching the latest input for the routine accounts
for only 19 and 33 ms of the 108 and 144 ms in repeats. Within the
verifier, consecutive matches for storage definitions account for 25
and 76 ms. The latter is a promising follow-up for Mr. Robot. Measure
it after removing redundant verification so the estimates stay separate.

## Method and checks

- The [summary](summary.csv) and [samples](samples.csv) cover the
  ordinary release CLI and an instrumented build of the same revision.
  Each case ran six serial pairs after warm-up, alternating order.
  The timer build added a median 10.5 and 40.9 ms to elapsed time.
  The [function totals](scopes.csv) time the worker and exclude
  writing the event tree. A separate allocator build counts requests.
  All images matched the original XEX hashes. CLI diagnostics matched
  the warm-up. The work counters agreed with timer counts for core
  trials, binding, late selection, cleanup, preservation replays,
  regional relinking and finalization.
- Three [stack samples](profile.csv) per program captured 3,097 and
  6,457 worker stacks. The allocator was the innermost frame on 39.7%
  and 36.8%. The dataflow solver appeared on 30.7% and 21.5%.
  With the original four analysis probes plus verification, inclusive
  intervals counted once fell from 619 to 496 ms and 915 to 845 ms.
  This audit adds reaching definitions, bringing the totals to 653
  and 925 ms. Use `original_scope` in the overlap table for comparison.
- [Input recording](inputs.rs) runs separately from timers and allocation
  counting. It compares values by Rust equality. For verification, the
  key includes full MIR, phase, bindings ready, origin and presence of
  a borrowed home analysis. For callee facts it includes full MIR, mode
  and source-home origin. Local analyses compare the complete routine
  and CFG. Machine values also compare callee summaries and memory maps.
  The core pass records its entering MIR for comparison only. The
  [report](repeated.py) requires identical event trees in all runs.
- In the pass table, routine counts compare with the preceding call in
  the same mode. `same_as` identifies the first equal event. For local
  analyses, `consecutive` compares with the latest call of the same kind
  for that routine across all stages. Caller lines refer to the instrumented
  checkout. A separate bounded trace supplies display names.
- The [query probe](queries.py) logs each solved routine and the original
  answer to every byte query. It checks routine order against the timer
  tree. Only solves with at least one query and exclusively earlier local
  answers contribute to `only_local_ms`. The cost covers construction
  of the analysis. No local alternative was executed or timed.

## Reproduce

Use the audited revision with this directory and the updated
[original harness](../6502-standalone-time-audit/audit.py) present.
Prepare the [full game assets](../../../samples/mr-robot/README.md#build-and-test).
Run from the repository root on macOS.

```sh
audit=docs/benchmarks/6502-standalone-time-reaudit
python3 "$audit/refresh.py"
python3 "$audit/queries.py"
```

The [driver](refresh.py) builds probes in disposable worktrees. It checks
source transformations and stack parsing with LF and CRLF. Raw data and
regenerated CSVs go to `build/zp/reaudit`. The compiler sources in the
main checkout stay unchanged. This was a standalone compiler audit only.
