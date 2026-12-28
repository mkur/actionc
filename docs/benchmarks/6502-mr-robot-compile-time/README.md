# Why Mr. Robot takes so long to compile

28 December 2026 · [Direct assignment results](../6502-mr-robot-motion/DIRECT_ASSIGNMENT.md) · [Earlier inlining measurements](../6502-inlining-cost/README.md) · [Game build](../../../samples/mr-robot/README.md#build-and-test)

**MIR6502 repeatedly compiles nearly the entire program to price small
changes.** The current practice build has 99 MIR routines. It takes 30
passes through core materialization at `-O2` and 102 at `-O3`. Both produce
the same 15,768-byte XEX. Six rejected inlining trials account for all 72
extra passes. Eliminating those trials alone would still leave the default
compiler well below 250 lines per second.

## Throughput

The target is 250–500 physical Action! source lines per wall second,
including comments and blank lines in the application modules. That gives
the 1,908-line practice game **7.63 s at 250 lines/s** or **3.82 s at
500 lines/s**. The full game has 1,944 handwritten lines plus 390 lines
of generated data. The table counts both. Runtime libraries are excluded.

| Standalone at $3000 | Wall seconds | CPU seconds | Lines/s | XEX bytes |
|---|---:|---:|---:|---:|
| Practice `-O2` | 32.28 | 32.08 | 59 | 15,768 |
| Practice `-O3` | 83.17 | 82.97 | 23 | 15,768 |
| 22 rooms `-O2` | 37.25 | 36.78 | 63 | 25,200 |
| 22 rooms `-O3` | 98.42 | 97.13 | 24 | 25,200 |

[Release measurements](release.csv) use the prebuilt CLI, source loading
through XEX writing, with no listing or trace. Practice figures are medians
of three runs per goal. Full game figures are one run per goal using
already generated modules. All measurements exclude Cargo, asset extraction,
disk packaging and emulator startup. Some repeats overlapped other jobs.
The [earlier 100.49 seconds](../6502-mr-robot-motion/DIRECT_ASSIGNMENT.md#release-compilation-time)
was a CPU median on a busier machine. The exact duration varies, but the
work counts reproduce.

The [launcher](../../../samples/mr-robot/run.sh) selects `-O3` for the
original graphics. For this snapshot, compiling at `-O2` gives the same
bytes at each game size, saving **61 seconds** on the full game. Counting
only handwritten lines gives 52 and 20 lines/s for the full game.
The practice compiler would still need a **4.2×** speedup at `-O2` or
**10.9×** at `-O3` to reach the lower target.

## How 102 materializations arise

A materialization runs [core lowering](../../../src/mir6502/materialize.rs)
across the program, including ABI setup, register and memory placement,
rewrites and callee analysis. An emission measures or writes an image.
It can probe several branch layouts internally. These are three different
counts. The practice build uses 132 emissions and 1,056 layout probes at
`-O2`, rising to 312 and 2,496 at `-O3`. Both 22-room builds have the
same materialization and emission counts as practice at the corresponding
goal, with 1,104 and 2,544 layout probes.

The [direct assignment selector](../../../src/mir6502/materialize/direct_aggregate.rs)
compares the unmodified program with one batch covering eight assignments.
Both go through inlining, placement and final layout. The batch wins on
the first try, saving 397 bytes in practice and 401 bytes with 22 rooms.
The compiler returns the winning image. There is no final rebuild here.

On each side, the [selection pipeline](../../../src/mir6502/mod.rs)
prices a change by running the remaining selectors for both the original
and the proposed program. In this example four decisions multiply.

| Decision in nesting order | Affected routines | Original side | Direct assignment side |
|---|---|---:|---:|
| Move a captured loop bound | `PLAY.FlexSpring` | ×2 rejected | ×2 rejected |
| Forward copies | `PLAY.Travel`, `Launch`, `Jump`, `Walk` | ×2 accepted | ×1 already handled |
| Forward scalar captures | `PLAY.PlayTick` | ×2 rejected | ×2 rejected |
| Simplify captured byte comparisons | `ROOM.Mark`, `MACHINE.Label` | ×2 accepted | ×2 accepted |
| **Core runs per input to this chain** | | **16** | **8** |

Each [inlining](../../../src/mir6502/materialize/inlining.rs) attempt
enters that entire chain. All three groups inline `PLAY.Ladder`. There
are four sites in `TryClimb`, one in `Jump` and one in `Walk`. Growth
estimates of 140, 35 and 35 bytes exceed the balanced allowances of 128,
32 and 32 even with the two-byte margin per site. The speed allowances
of 512, 192 and 192 admit all three groups. None meets the final speed
criterion on either side. The measured images grow by 192, 52–55 and
48 bytes respectively. All six [timing comparisons](../../../src/mir6502/materialize/inlining_cost.rs)
return `Uncertain`. Comparing the old minimum with the new maximum fails
to prove a speedup on every required path. This does not establish an
actual slowdown on the Atari. Each group consumes **16 + 8 core runs**.

After inlining, each side resumes twice for parameter placement and
once for widened byte multiplication. These six [checkpoint resumes](../../../src/mir6502/preparation.rs)
run core lowering and the downstream passes. They skip the nested search.

| Goal | Original side | Direct assignment side | Total |
|---|---:|---:|---:|
| `-O2` | 16 + 3 = 19 | 8 + 3 = 11 | **30** |
| `-O3` | 4 × 16 + 3 = 67 | 4 × 8 + 3 = 35 | **102** |

The earlier observation that 32 of 35 extra runs were inside inlining
included **eight baseline runs** and 24 actual candidate runs. Across
both sides, the three rejected groups cost 72 runs. At `-O2` there are
zero candidate runs even though the inliner owns 24 baseline runs.

## How the cost grew

These are single runs with counters in a scratch release compiler.
Historical rows use earlier game sources with today's compiler. The
third row holds the current source fixed and switches off only the outer
direct assignment comparison. Its XEX matches the pre-change release
compiler at both goals.

| Practice input | Lines | XEX bytes | Core runs O2 / O3 | CPU seconds O2 / O3 |
|---|---:|---:|---:|---:|
| Earlier benchmark at `23dd30d5` | 1,079 | 11,947 | 5 / 11 | 10.01 / 12.67 |
| Before motion variants at `91a516c2` | 1,846 | 15,453 | 7 / 19 | 13.12 / 20.93 |
| Current variant source, outer comparison off | 1,908 | 16,165 | 19 / 67 | 19.17 / 54.20 |
| Current variant source, normal selection | 1,908 | 15,768 | 30 / 102 | 32.05 / 83.83 |

The 1,846-line version already exercises loop motion and captured
comparisons. The variant build also triggers copy and scalar capture
trials. This quadruples the inner work on the original side, from four
to sixteen runs per input. The outer comparison then adds a second,
cheaper side. The source revisions also differ in other details, so the
counts give a better explanation than attributing the difference to
62 extra lines or to the language feature itself.

## Where the time goes

Non-overlapping wall times from the instrumented practice runs, in seconds.
The remainder includes source processing, lowering, other selection work
and final layout. The interval ends on return from the compiler API.

| Stage | O2 | O3 | O2 skipping rejected motion and scalar capture trials |
|---|---:|---:|---:|
| Baseline under the inliner | 16.86 | 16.98 | 4.00 |
| Additional inline candidates | 0 | 53.97 | 0 |
| Parameter selection on both sides | 8.25 | 8.12 | 8.11 |
| Widened product resumes | 3.80 | 3.75 | 3.79 |
| Remainder | 3.35 | 3.51 | 3.30 |
| **Total** | **32.26** | **86.33** | **19.20** |

The four parameter trials and two product trials together already cost
**about 12 seconds**. They remain even when every rejected trial in the
table above disappears. Resuming a checkpoint is expensive because it
reruns the later selectors and their analyses for the whole program.

## What repeats inside a materialization

### One lost register guarantee discards work across the program

Every practice materialization reaches the end of the
[checked callee analysis](../../../src/mir6502/materialize/callee_scope.rs)
and falls back. There are 30 such retries at `-O2` and 102 at `-O3`.
The 22-room `-O3` trace also counts 102 retries. These retries repeat
only the last part of the core and are **inside** the counts above.

The first failed [preservation check](../../../src/mir6502/analysis/known_callees/contracts.rs)
on every practice attempt concerns `MACHINE.PublishSlot` at `core-output`.
The trace for routine 72 explains why.

1. The loop in [PublishSlot](../../../samples/mr-robot/machine.act#L421)
   uses a local byte for `line` and Y for the array index. The compiler
   publishes a summary saying the routine preserves X.
2. Late [loop selection](../../../src/mir6502/materialize/cfg.rs) moves
   `line` into X. The loop now initializes, compares and increments X.
3. Callers may already rely on X surviving the call. The compiler correctly
   rolls back to the snapshot before callee-dependent rewrites and runs
   the conservative tail for all routines.

In the run with routine comparisons enabled, the discarded checked
attempts occupied 5.43 s at `-O2` and 18.52 s at `-O3`. The conservative
replay took 4.56 s and 15.41 s. These times overlap the selector timings
above. Moving the publication point or narrowing the guarantees needs to
preserve the fallback for every remaining dependency. Fixing X may reveal
another failure because the contract check stops at the first discrepancy.

### Most routines are structurally identical across alternatives

The scratch compiler kept distinct versions of each `MirRoutine` per
routine ID using Rust structural equality at each boundary. No hashes or
printed text were used for equality.

| Practice build | Routine visits at core entry | Distinct inputs | Distinct outputs | Distinct whole input routine lists |
|---|---:|---:|---:|---:|
| `-O2` | 2,970 | 157 | 158 | 28 of 30 |
| `-O3` | 10,098 | 165 | 166 | 100 of 102 |

Excluding the six placement and multiplication resumes, **87 of 99
routines never change at core entry** in either build. At `-O3`, those
96 initial runs visit 9,504 routines with just 123 distinct inputs.
Caching entire programs would miss nearly every time. Routine equality
is a useful upper bound on potential reuse. A routine can still depend
on changed callers, callees, ABI, runtime helpers, ZP assignments, global
addresses and the current optimization settings.

### Allocation and analysis amplify the search cost

An uninstrumented practice `-O2` release build sampled every 4 ms with
macOS `sample` yielded 7,004 samples on the compiler worker. Of those,
6,914 (98.7%) were inside MIR6502 output generation and **3,315 (47.3%)**
had their innermost frame in `libsystem_malloc`. That figure covers
allocation and deallocation. It says nothing about peak memory use.

| Function or group | Inclusive samples | Share | O2 calls | O3 calls |
|---|---:|---:|---:|---:|
| Core materialization | 4,200 | 60.0% | 30 | 102 |
| [Dataflow solver](../../../src/analysis/dataflow.rs) | 1,449 | 20.7% | — | — |
| [Classify one MIR operation](../../../src/mir6502/analysis/effects.rs) | 1,330 | 19.0% | 59,953,294 | 146,670,556 |
| [Callee exit facts](../../../src/mir6502/analysis/known_callees.rs) | 1,143 | 16.3% | 338 | 482 |
| [MIR verification](../../../src/mir6502/verify.rs) | 949 | 13.5% | 282 | 786 |
| [Emission with layout](../../../src/mir6502/emit.rs) | 881 | 12.6% | 132 | 312 |

Rows overlap. The call counts come from separate counter runs. Effect
summaries use vectors and ordered sets for temp, home and memory accesses.
Of the samples under `classify_op`, 776 also passed through the allocator.
Machine-value analysis and home definitions are the largest dataflow
consumers. Even eliminating the entire sampled emission cost would leave
about 87% of the `-O2` work.

## What can be skipped on this input

These are diagnostic builds of the practice game, one run per case.
Each row starts with the normal configuration for that goal. The
[measurements](measurements.csv) record the exact exclusions and XEX hashes.
The checked-tail experiment takes the existing conservative path immediately.
All rows below matched the production executable byte for byte.

| Goal | Work excluded | Materializations | Wall seconds | Lines/s |
|---|---|---:|---:|---:|
| `-O3` | Small leaf inlining | 30 | 31.79 | 60 |
| `-O2` | Loop motion | 18 | 23.55 | 81 |
| `-O2` | Scalar capture forwarding | 18 | 23.43 | 81 |
| `-O2` | Checked callee tail | 30 | 27.36 | 70 |
| `-O2` | Motion and scalar captures | 12 | 19.21 | 99 |
| `-O3` | Inlining, motion and scalar captures | 12 | 19.03 | 100 |
| `-O2` | Motion, scalar captures and checked tail | 12 | 17.70 | 108 |

The savings overlap. Once the number of core runs falls from 30 to 12,
avoiding the discarded callee attempts saves about 1.5 s in this sample.
The 17.70 s build still calls the verifier 139 times, analyzes callee
exit facts 272 times and classifies 33.3 million operations.

The parameter trials both win on each side. In the direct assignment
image ordinary parameter placement saves 240 bytes and cross-call
placement saves another 704 bytes before final layout. With motion and
scalar captures off, disabling ordinary parameter selection costs 934
final bytes and disabling widened byte products costs 15 bytes. Even
without both, unused-parameter elimination still runs. Disabling captured
comparisons and copy forwarding as well reaches 7.45 s, but adds **1,371
bytes** to the practice XEX. That output was measured for size only.
This would be a poor default trade for a full game with little room
below the font. Disabling the entire internal peephole switch also
disables required lowering and failed pre-emission verification, so it
provides no usable baseline.

## Recommended priorities

1. **Stop multiplying full-program trials.** Start with the small leaf
   inliner. Supplement its existing growth estimate with a cheap check
   of whether the caller can plausibly meet the cycle criterion before
   invoking downstream selection. Budget uncertain cases explicitly.
   Measure retained wins on other programs, including requested inlining. Then separate
   independent motion, copy, capture and comparison proposals from the
   full downstream search. Price a batch against a shared baseline with
   a bounded fallback. Keep final validation for interacting changes.
2. **Reuse work on unchanged routines, including placement resumes.**
   Begin with layout-independent analyses and lowering before assignment
   of physical homes. Track the dependencies each step actually reads.
   Recheck affected callers and placement-sensitive results. Keep both
   linked images where direct assignment needs their physical storage
   and timing proofs. Reducing the six resumes' cost is essential even
   if every rejected candidate becomes free.
3. **Address the X preservation rollback.** Examine moving local loop
   register selection before publishing preservation guarantees or
   recording which guarantees callers actually used. Test a caller
   that keeps X live across a call. Retain the conservative replay for
   any invalidated assumption.
4. **Reduce per-operation allocation.** Profile again after cutting trials.
   Check reuse of effect summaries within an immutable routine and compact
   representations for common empty or single-access effects. Measure the
   effect on both the dataflow solver and whole builds.

Track materializations, retries, routine visits, emissions and wall time
alongside XEX identity. Use the practice and full images at both goals
plus TN and the [release matrix](../6502-release-quality/cases.csv) to
detect displaced costs or lost code quality. No experiment here establishes
250 lines/s with the current output quality.

## Reproduction

Apple M1 Pro, macOS 15.8.5, rustc 1.99.0. The workspace was at
`538239ae` with local compiler and game edits, including the variant
version of `play.act`. A clean checkout of that revision alone lacks
those edits. The SHA-256 fingerprints of the compiler Rust sources
and practice modules respectively are
`513adc92a894b0c83de2a9355f1b0e7bb03ff32241cc80b694ba50217cb99d2b`
and `0eaf69011a7dc5a19048610630646070ed87f2d594181e5e0b0c2c76088e95ce`.
Each hash covers sorted repository-relative paths followed by a NUL,
file bytes and another NUL for each file. Include all `src/**/*.rs`
or the top-level and practice `.act` files in `samples/mr-robot`.

Run from the root with a fresh output directory. Time only the first
compiler command. Repeat with `-O3` and separate output paths.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
out=$(mktemp -d)
game=samples/mr-robot
time target/release/actionc --mode mir6502 --runtime standalone -O2 \
  --origin 0x3000 --module-path "$game/practice" -o "$out/game.xex" "$game/main.act"
target/release/actionc-emit --profile modern --backend mir6502 --runtime standalone -O2 \
  --origin 0x3000 --module-path "$game/practice" --trace-routine r72 \
  --trace-max-bytes 12000000 --trace-mir6502 "$out/trace" \
  --emit-load "$game/main.act" > "$out/traced.xex"
cmp "$out/game.xex" "$out/traced.xex"
```

For the full game replace the practice module path with the three
[original graphics module paths](../../../samples/mr-robot/run.sh).
Read aggregate work from `trace/manifest.json` even if detailed events
are truncated. Inspect `core-callee-contract-context` and the two
snapshots around the register change in the first checked attempt.
Routine numbers can change across revisions.

Additional counts and selector timings used temporary instrumentation in
an isolated source copy. Count entries to `verify_with_binding_phase`,
`analyze_exit_facts` and `classify_op`. Time the nested `Trace::run`
stages and the enclosing selection and resume functions. Record
`selection`, `inline-selection`, `goal-comparison` and contract declines
directly without serializing MIR snapshots. The CSV's `excluded` column
names internal `Mir6502Config` switches without the `enable_` prefix,
plus the two experimental paths described above. These switches are
diagnostic changes in the scratch compiler only.
