# Standalone actionc compilation time and code quality

30 December 2026 · `d8780f5e` · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0

**TN compiles in 626 ms and full Mr. Robot in 1.436 s.** Both meet the
[existing targets](../6502-standalone-cost/README.md). The largest measured
opportunity is on Mr. Robot. Three optimization trials together cost
**262 ms (18.1%)** and left the executable unchanged. The same experiment
saved only 3 ms on TN, where late selection and cleanup consume half the time.

Keep the optimization defaults. Before adding another trial that revisits
every routine, measure what it buys in bytes and execution cycles. The
results below give a baseline for that decision.

## Current release

| Modern standalone MIR6502 `-O2` | TN at `$2C00` | Full Mr. Robot at `$3000` |
|---|---:|---:|
| [CLI median](summary.csv), six launches | 626.0 ms | 1,436.1 ms |
| [Range](samples.csv) | 624.9–631.8 ms | 1,428.5–1,451.0 ms |
| Process CPU median | 623.8 ms | 1,432.9 ms |
| [Previous mimalloc run](../6502-cli-allocator/README.md) | 607.9 ms | 1,451.9 ms |
| Worker allocation requests including resizes | 10.38 million | 24.98 million |
| XEX bytes, unchanged | 9,193 | 25,200 |
| Time target | 800 ms | 3,000 ms |

The previous run was on the same host in a separate session. The differences
of +18 ms and −16 ms do not isolate the effect of any compiler change.

### Where time goes

[Worker stages](phases.csv) partition a compile. Times are medians in
milliseconds. Each row excludes time charged to another row. Combined rows
sum the individual medians, so the columns need not sum to exactly 100%.

| Stage | TN ms | TN % | Robot ms | Robot % |
|---|---:|---:|---:|---:|
| Input, semantics, SemIR, linking and CLI remainder | 10.0 | 1.6 | 18.1 | 1.3 |
| Prepare and optimize linked NIR | 37.0 | 5.9 | 215.6 | 15.0 |
| MIR setup, initial core and initial emission plan | 85.4 | 13.6 | 184.3 | 12.9 |
| Try alternative core optimizations | 46.8 | 7.5 | **348.6** | **24.3** |
| Choose zero-page homes | 13.6 | 2.2 | 19.7 | 1.4 |
| Apply homes and rebuild affected code | 106.7 | 17.1 | 215.0 | 15.0 |
| Select late optimizations | **199.9** | **31.9** | 247.1 | 17.2 |
| Final cleanup and validation of earlier choices | **112.4** | **18.0** | 158.9 | 11.1 |
| Finalize image, encode bytes and check homes | 9.1 | 1.4 | 14.0 | 1.0 |
| Other backend work | 4.5 | 0.7 | 9.9 | 0.7 |

The [trace counters](work.csv) show one full materialization, zero-page
decision, layout solve and byte encoding per program, with no fallback.
Emitting the winning byte stream took under 0.1 ms. The compiler still
relinked regions nine times on TN and eight on Mr. Robot. It checked earlier
late choices by replaying them 15 and nine times respectively.

## Which optimizations earn their cost?

Each row measures the same study executable with one family disabled.
A positive byte or cycle count means the generated program became
larger or slower when that family was omitted. Compile-time savings are
paired differences against the same study executable with every family on.
They include downstream changes and cannot be added.

| Program | Family omitted | Compile time saved | XEX change | Selected VM cycle changes |
|---|---|---:|---:|---|
| TN | Captured byte comparisons | 42.8 ms | +34 B | Panel initialization −800 |
| TN | Register copy forwarding | 40.1 ms | +8 B | Panels −74, copies +20 / +108 |
| TN | Pointer retention across calls and loops | 93.7 ms | +193 B | Panels +60,928, copies +2,607 / +14,928 |
| TN | Late private store cleanup and dependent rewrites | 110.1 ms | +81 B | Panels +29,548, copies +952 / +4,945 |
| Robot | Small-leaf inlining | 85.5 ms | Identical | Unchanged |
| Robot | Captured loop-bound motion | 82.7 ms | Identical | Unchanged |
| Robot | Scalar capture forwarding | 85.6 ms | Identical | Unchanged |
| Robot | Captured byte comparisons | 80.9 ms | +18 B | Unchanged |
| Robot | Record base reuse | 57.1 ms | +828 B | Play +587, draw +443 |
| Robot | Late private store cleanup and dependent rewrites | 124.7 ms | +115 B | Play +30, draw +30 |

All [individual configurations](families.csv) passed the [standalone VM
checks](family-vm.csv). These measure TN panel setup, swaps and two copies,
and one full game frame. Paths outside these checks may behave differently.
“Identical” means every byte of the XEX matched. Equal cycle counts alone
do not establish that.

### Mr. Robot pays for three trials that leave the final image unchanged

The [combined experiment](combined.csv) omitted inlining, loop-bound motion
and scalar capture forwarding together. The game fell from 1,444.5 to
1,182.0 ms. It was faster in [all six pairs](combined-samples.csv). The
median paired saving was 261.8 ms. TN went from 634.8 to 631.2 ms with a
2.6 ms paired saving. Both XEX files, diagnostics and [VM cycles](combined-vm.csv)
matched the controls.

The game went from four trial passes over the whole program to one. The
[stage breakdown](breakdown.csv) shows why. Local procedure lowering for
all four trials took just 12.7 ms. The [work that follows local lowering](../../../src/mir6502/materialize.rs#L1796)
took 259.6 ms across 404 routine visits. It assigns storage, updates
callee information, rewrites routines and checks the resulting program.
The three unproductive families cost 89.9, 80.5 and 92.0 ms in the
[instrumented compiler](scopes.csv). TN spent 1.3 ms on those families
combined and only entered the full trial path for captured comparisons.

Start with the candidate decisions for [Ladder in TryClimb](../../../samples/mr-robot/play.act#L354),
[FlexSpring](../../../samples/mr-robot/play.act#L385) and
[PlayTick](../../../samples/mr-robot/play.act#L493). The inliner considers
four calls, the motion pass edits one routine and scalar forwarding edits
another. Record the first reason each proposal loses, including its local
size, storage requirements and final cost. Test a cheap rejection before
[rebuilding the candidate](../../../src/mir6502/selection.rs#L486) when
those facts already rule out a win. Keep full evaluation for uncertain
cases. Check against examples where each transformation wins. The 262 ms
measures the cost of omitting all three on this input. A safe filter may
recover less.

### TN benefits from the expensive late work

Keep pointer retention and cleanup enabled. Omitting either alone adds
thousands of cycles to the longer copy. Register copy forwarding is a
better candidate for investigation. It saves eight bytes, and replay
checks rise from nine to 15. Inspect how much of that work depends on
the actual change before adding more late optimizations.

## Repeated analysis

An [untimed comparison](repeats.py) matched each analysis input to
earlier inputs in the same compile using Rust equality. The table shows
**inclusive** times from [the timed runs](repeated.csv). A repeat means
an earlier call had equal measured inputs, even if other calls intervened.

| Analysis | TN calls | TN time | TN repeats | Robot calls | Robot time | Robot repeats |
|---|---:|---:|---:|---:|---:|---:|
| Callee exit facts | 32 | 144 ms | 11 / 48 ms | 26 | 169 ms | 8 / 52 ms |
| Register and memory values | 10,792 | 112 ms | 7,819 / 78 ms | 11,634 | 158 ms | 7,885 / 100 ms |
| Physical home definitions | 425 | 22 ms | 214 / 11 ms | 1,642 | 84 ms | 1,141 / 55 ms |
| MIR verification | 27 | 98 ms | 5 / 3 ms | 46 | 146 ms | 12 / 15 ms |

These rows overlap. For example, TN verification includes 57 ms of
callee analysis. Taking only the [outermost repeated calls](overlap.csv)
across the measured analyses, including reaching definitions, gives
**116 ms on TN and 201 ms on the game**. Those costs also overlap the
optimization trials. They bound the opportunity before paying for storage,
invalidation, lookup and restoring results.

The first place to look on TN is the [callee analysis](../../../src/mir6502/analysis/known_callees.rs#L441).
Late selection and cleanup account for 24 of its 32 full builds and 107 ms.
The [caller breakdown](callers.csv) attributes 53 ms of repeated register
and memory analysis to solving callee exit facts. [SetWin and Copy](routines.csv)
account for 765 register and memory analyses between them.

- Start with the [repeated program inputs](passes.csv) in
  [source-home analysis](../../../src/mir6502/parameter_homes/calls.rs#L29).
  TN computes the same facts three times during binding, then three times
  on a different program across late selection and cleanup. Five repeated
  source-home calls cost about 32 ms in total. Check whether each unchanged
  owner can pass those facts to its next consumer. Keep program, origin,
  call policy and physical bindings explicit.
- A single last-result cache for machine values has limited reach. Only
  1,842 of TN's 7,819 repeats matched the previous input for that routine,
  worth 16 ms. Measure the cost of retaining facts before adding a broader
  cache. A routine's code can stay the same while its callees or addresses
  change.
- Leave the [NIR scheduling issue](../../BACKLOG.md#nir-optimizer-scheduling-and-verification)
  deferred while working on generated code. The game spends 216 ms in
  linked NIR, including 89 ms in 83 verification calls. Fifty of those
  checks occur inside [storage cleanup](../../../src/nir.rs#L122).
  TN spends 37 ms in linked NIR. Reducing repeated whole-program passes
  would benefit the game more. Preserve the verification guarantees.

Two other costs are visible in both the [timers](scopes.csv) and
[stack samples](profile.csv). Building MIR control-flow graphs took 39 ms
on TN and 82 ms on the game, across 53,251 and 64,580 calls. Constructing
the [physical memory map](../../../src/mir6502/emit.rs#L251) took 41 ms
and 68 ms across 22 and 17 builds. It scans earlier program snapshots and
[searches the existing entries](../../../src/mir6502/analysis/record_bases.rs#L199)
on each insertion. Measure duplicate references and lookup lengths before
choosing an index. Neither entire cost is available as a saving.

## Priorities for the next code quality work

1. Preserve record base reuse on Mr. Robot and pointer retention on TN.
   They deliver the largest measured size and speed gains in this study.
   Keep the full-game frame and both TN copy paths in the comparison.
2. If compile time becomes a constraint, investigate early rejection of
   the three Mr. Robot trials first. Use the same candidate rules on every
   program and check for missed wins on other inputs.
3. For TN, measure passing callee summaries through unchanged program
   boundaries. Include the cost of checking and carrying those summaries.
   The final byte writer and another allocator change are low priorities.

## Measurement and reproduction

Run from the repository root on macOS with the compiler sources at
`d8780f5e`, these audit scripts and the [Mr. Robot assets](../../../samples/mr-robot/README.md#build-and-test).
Use the default release CLI with mimalloc. The shared driver clears
`MallocNanoZone` and inherited `ACTIONC_*` settings. All inputs use
standalone MIR6502. The probes build in disposable worktrees.

```sh
python3 docs/benchmarks/6502-standalone-profile/measure.py
python3 docs/benchmarks/6502-standalone-profile/repeats.py
python3 docs/benchmarks/6502-standalone-profile/families.py
```

- [Phase driver](measure.py) uses the [original CLI harness](../6502-standalone-time-audit/audit.py)
  and nested timers, including the current finalization and encoding paths.
  Six serial pairs alternate order after warmup. Ordinary CLI wall times
  include process launch, file I/O and exit. Instrumentation added a median
  8.1 ms and 9.1 ms per pair. A [first batch](first-samples.csv) contained
  a 6.008 s game run with 4.205 s CPU time. The reported batch repeats
  both programs in full. Every measured launch checked diagnostics against
  the warmup and the XEX against a reference hash.
- Counts use a separate counting allocator linked to the instrumented
  library. The [stack samples](profile.csv) cover three ordinary CLI
  launches per program at 1 ms intervals. Sampling starts after the process
  launches and can miss the frontend. The columns count stacks containing
  each symbol and can overlap. Use the timers for phase shares.
  The `original_scope` row in the overlap report follows the instrumented
  analysis set, which now also includes dominance and graph construction.
- [Input comparison](../6502-standalone-time-reaudit/inputs.rs) records
  whole-program equality and mode, or routine and graph equality plus
  callee summaries and memory maps for machine values. The report checks
  event order and nesting against the timed and counting runs. Equality
  here is evidence for an experiment. A reusable result must also cover
  any external state, including the concrete bound homes behind the
  verifier's presence flag. Caller lines refer to the instrumented sources.
- [Family driver](families.py) extends the existing
  [study switches](../../../src/mir6502/selection/planning.rs#L156) only
  in the temporary build, after normal zero-page eligibility. Each study
  warms every configuration, then alternates forward and reverse order for
  six rounds. [Individual samples](family-samples.csv) and the separate
  combined study each use their own control. Savings are medians of
  within-round wall time differences. Traces and VM checks run separately.
  The VM harness recompiles and checks the exact XEX before executing it.

Results go under `build/standalone-profile`. The two study subdirectories
`families` and `combined` each produce `families.csv`, `runs.csv` and
`vm.csv`. The checked-in files use distinct names for the two studies.
