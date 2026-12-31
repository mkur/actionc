# Standalone MIR6502 release comparison

31 December 2026 · Apple M4 Pro · [Reproduction](#reproduction)

**Callee-first cuts full Mr. Robot compile time by 32% at `-O2` and
67% at `-Os`.** TN saves 11% and 29%. Both applications and the
practice game fit in the same or fewer bytes. All 64 scheduled builds
finish without a zero-page fallback.

The comparison uses three release builds with identical standalone inputs.

| Label in data | Compiler | `-O2` selection | `-Os` selection |
|---|---|---|---|
| `main` | `a33860a2` | Initial zero page | Established |
| `default` | `494b6778` | Initial zero page | Established |
| `scheduled` | `494b6778` | Callee-first | Callee-first |

The two branch builds isolate the effect of selection. All three read the
[updated Music sample](../../../samples/toolkit/modern/MUSIC.DEM) with
its relocatable `DATA` display list. This is the only changed sample.
The [trace records](work.csv) agree on source identity and optimized NIR
identity across the three builds for each case and preset. Command-line
diagnostics match throughout.

## Compile time

Median wall time in seconds. Savings compare scheduled with `main`.
The last column reports the median and range of the six within-round
differences in milliseconds. Wall-time percentages use the two medians.

| Application | Goal | Main | Default | Scheduled | Saved | Paired ms |
|---|---|---:|---:|---:|---:|---:|
| TN | `-O2` | 0.636 | 0.637 | 0.567 | 10.8% | 68 (67–70) |
| Full Mr. Robot | `-O2` | 1.440 | 1.437 | 0.974 | 32.3% | 465 (460–480) |
| Practice | `-O2` | 1.272 | 1.273 | 0.878 | 30.9% | 399 (387–420) |
| TN | `-Os` | 1.152 | 1.153 | 0.820 | 28.8% | 332 (319–347) |
| Full Mr. Robot | `-Os` | 3.970 | 3.968 | 1.297 | 67.3% | 2,675 (2,672–2,686) |
| Practice | `-Os` | 3.515 | 3.512 | 1.153 | 67.2% | 2,362 (2,346–2,370) |

Scheduled beat both controls in all 36 application rounds. At `-O2`,
TN and full Mr. Robot both meet the [0.8 s and 3.0 s targets](../../MIR6502_CALLEE_FIRST_COMPILATION_IMPLEMENTATION_PLAN.md#11-run-the-matched-standalone-qualification).
TN at `-Os` took 0.820 s. The public branch default stayed within 0.4%
of `main` on the six application measurements.

The sums below add 32 per-program medians. They give each case one
compilation and include TN, TNDBG and both game builds. Longer compiles
contribute more to the total. The count of faster programs compares
individual medians with `main`.

| Goal | Main | Default | Scheduled | Saved vs main | Saved vs default | Faster |
|---|---:|---:|---:|---:|---:|---:|
| `-O2` | 7.773 s | 7.584 s | 5.822 s | 25.1% | 23.2% | 28 / 32 |
| `-Os` | 17.072 s | 16.752 s | 7.620 s | 55.4% | 54.5% | 29 / 32 |

The exceptions in both presets are three small fixtures (`different`,
`differentzp` and `late`), all within 0.9 ms of `main`. At `-O2`,
Sort DM2 also regresses from 125.7 to 130.3 ms. It loses all six
rounds against both controls despite dropping a fallback and saving
287 bytes. Its callee analysis visits rise from 920 to 2,331. A profile
would be needed to attribute the extra time.

## Allocation and peak memory

Each pair shows `main` → scheduled. Requests count allocations and
resizes. Requested GB count cumulative traffic, including the full
new size of each resize. Peak live MiB measure outstanding requested
storage. Peak RSS MiB measure the resident process footprint.

| Application | Goal | Million requests | Requested GB | Peak live MiB | Peak RSS MiB |
|---|---|---:|---:|---:|---:|
| TN | `-O2` | 10.38 → 8.71 | 1.83 → 1.59 | 51.2 → 45.7 | 77.9 → 72.1 |
| Full Mr. Robot | `-O2` | 24.98 → 15.68 | 4.25 → 2.73 | 96.5 → 96.5 | 135.4 → 134.4 |
| Practice | `-O2` | 21.68 → 13.72 | 3.68 → 2.39 | 79.4 → 79.4 | 115.4 → 114.6 |
| TN | `-Os` | 18.00 → 12.33 | 3.40 → 2.25 | 61.4 → 45.7 | 89.9 → 72.2 |
| Full Mr. Robot | `-Os` | 64.61 → 19.48 | 11.19 → 3.42 | 110.2 → 96.5 | 149.1 → 134.6 |
| Practice | `-Os` | 56.19 → 17.03 | 9.87 → 3.00 | 91.1 → 79.4 | 125.1 → 114.7 |

The [allocation data](allocations.csv) come from one separate run of
the [counting system allocator](../6502-compiler-performance/alloc.rs)
per configuration. RSS comes from another run using `/usr/bin/time -l`
and the ordinary mimalloc CLI. Small RSS differences can be noise.
At `-O2` the two games allocate much less over the whole compilation
while the peak live count stays the same.

## Where the work went

The two controls match on every work count in [work.csv](work.csv). These totals
cover 32 programs per preset.

| Work | `-O2` controls | `-O2` scheduled | `-Os` controls | `-Os` scheduled |
|---|---:|---:|---:|---:|
| Program scans for zero page | 52 | 32 | 73 | 32 |
| Whole-program materializations | 39 | 32 | 96 | 32 |
| Routines lowered | 1,329 | 1,107 | 4,713 | 1,107 |
| Layout solves | 39 | 32 | 480 | 70 |
| Byte encodings | 32 | 32 | 71 | 70 |
| Zero-page fallbacks | 7 | 0 | 0 | 0 |
| Pointer group retries | 0 | 0 | 0 | 0 |
| Procedure binding trials | 35 | 0 | 0 | 0 |
| Pipeline attempts | 1,018 | 371 | 1,434 | 371 |
| Regional relinks | 99 | 74 | 0 | 74 |
| Late cleanup preservation replays | 86 | 87 | 193 | 159 |

Each scheduled image has one scan, one placement decision and one verified
result. Each scheduled routine has one visit, one lowering and one
publication. The established `-Os` path has no initial zero-page
decision to fall back from. Its work includes 40 parameter-home trials
and 28 cross-call home trials. Scheduled `-Os` keeps 15 outlining, 13
branch sharing and 10 loop layout trials. These explain all 38 additional
layout solves and encodings. Pipeline attempts include individual stages
within a compilation.

For full Mr. Robot at `-Os`, materializations drop from 10 to one,
routine lowerings from 1,010 to 101 and layout solves from 45 to four.
The compiler still encodes four times. At `-O2` the game already had
one materialization and one solve. There the gains accompany a drop
from 30 pipeline attempts to 11 and eight regional relinks to five.
The counters do not assign a time saving to any one change.

## XEX sizes

The [complete matrix](images.csv) reports file bytes. Delta and
smaller / equal / larger counts compare scheduled with `main`.
Equal length can hide different instructions or operand addresses.
Six scheduled `-O2` images and eight `-Os` images match `main` byte
for byte. The public default matches `main` on 63 of 64 images.

| Goal | Main | Default | Scheduled | Delta | Smaller / equal / larger |
|---|---:|---:|---:|---:|---:|
| `-O2` | 131,788 | 131,788 | 130,620 | −1,168 | 12 / 10 / 10 |
| `-Os` | 128,469 | 128,428 | 128,449 | −20 | 5 / 12 / 15 |

| Program | `-O2` main → scheduled | `-Os` main → scheduled |
|---|---:|---:|
| TN | 9,193 → 9,193 | 8,846 → 8,846 |
| Full Mr. Robot | 25,200 → 25,196 | 24,999 → 24,995 |
| Practice | 15,690 → 15,684 | 15,577 → 15,573 |
| Music | 3,604 → 3,597 | 3,601 → 3,594 |
| Boing | 7,034 → 6,759 | 6,850 → 6,753 |
| Kalscope | 4,007 → 3,839 | 3,835 → 3,839 |
| Lander | 8,369 → 8,387 | 8,330 → 8,333 |

At `-O2`, all seven programs that triggered a fallback on `main` shrink.
Boing, Kalscope, both PMG demos, both Sort demos and the rotate fixture
save 1,209 bytes between them. The other 25 cases grow by 41 bytes in
total. The largest increases are 18 bytes in Lander and both Circle demos.

At `-Os`, **Boing determines the sign of the result**. Its 97-byte
saving against `main` includes 41 bytes already saved by the public
branch default (6,809 bytes). The other 31 cases cost 77 extra bytes.
Across all 32 cases, switching selection on the branch therefore **adds
21 bytes**. The largest increases are the parameter homes fixture
(+16), Printf (+14) and Bobs (+13). The [earlier Music measurements](../6502-helper-storage/LAYOUT.md#remaining-standalone-fallbacks)
used an embedded machine block. On matched `DATA` inputs, the selector
itself saves seven bytes in each preset.

## Standalone execution

The [TN and game results](vm.csv) cover 24 test runs on 18 captured
images. The [VM loader](../../../tools/vm-runtime-tests/tests/support/selection.rs)
checks exact XEX equality before execution. Both controls agree on all
recorded costs and states. Values below are CPU cycles.

| Workload | `-O2` main → scheduled | `-Os` main → scheduled |
|---|---:|---:|
| TN panel initialization, 64 files | 639,458 → 639,458 | 702,616 → 702,616 |
| TN two copies combined | 270,130 → 270,130 | 300,264 → 300,264 |
| TN 12 menus combined | 60,101 → 60,101 | 61,614 → 61,614 |
| Full game play | 3,669 → 3,659 | 3,679 → 3,669 |
| Full game draw | 9,206 → 9,206 | 9,196 → 9,196 |
| Practice play, no enemies | 175,922 → 175,474 | 176,546 → 176,290 |
| Practice draw, no enemies | 119,266 → 119,266 | 119,266 → 119,266 |
| Practice play, four enemies | 220,937 → 220,393 | 221,625 → 221,273 |
| Practice draw, four enemies | 482,875 → 481,697 | 480,721 → 480,721 |

[TN](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs) matches on each
swap, copy and menu script. Menu drawing and keyboard input are simulated.
[Practice](../../../tools/vm-runtime-tests/tests/mr_robot.rs) covers 64
scripted frames per scene with stack, state, score, pixel and cycle checks.
The full game covers one tick and six isolated movement paths. All six
paths match at `-O2`. At `-Os`, the three walks match and the three jumps
cost more, with identical motion states.

| Full game `-Os` path | Both controls | Scheduled | Extra cycles |
|---|---:|---:|---:|
| Ladder, phase 8 | 128 | 150 | 22 |
| Landing, phase 8 | 110 | 135 | 25 |
| Early jump, phase 25 | 74 | 79 | 5 |

The `-Os` listings explain why [Jump](../../../samples/mr-robot/play.act#L406)
got slower. Both controls keep `phase` in X and compare `floor` directly
with `$16` and `$17`. Scheduled code calls `PLAY.Ladder` and saves
`phase` at `$A2` on entry. The phase-25 path skips the call but still
pays for the save and two reloads. `PLAY.Jump` shrinks from 186 bytes
to 180. Elsewhere `ROOM.TileAt` saves two bytes while `PLAY.FlexSpring`
and `ARTWORK.EndingGlyph` grow by two each. These four changes account
for the entire four-byte saving in the full game.

The [sample replays](examples.csv) add 24 passing tests. The
[driver](examples.py) uses temporary copies of the repository tests,
sets the matrix goal and origin, and requires byte equality with the
captured image. [Boing and Lander](../../../tools/vm-runtime-tests/tests/reaction.rs)
match the reference bitmaps over 120 frames each.
[Kalscope](../../../tools/vm-runtime-tests/tests/kalscope.rs) checks
the framebuffer, row tables and joystick changes. The
[Music test](../../../tools/vm-runtime-tests/tests/music.rs) calls
`Graphics15` directly and verifies the screen pointers and all 176
display-list bytes. It does not run the full music application.

| Cycles after the first frame, 119 updates | `-O2` main → scheduled | `-Os` main → scheduled |
|---|---:|---:|
| Boing | 5,104,538 → 1,958,344 | 1,958,344 → 1,958,344 |
| Lander | 858,916 → 857,488 | 854,937 → 854,937 |

The first frame includes setup. At `-O2` it costs 882 more cycles in
Lander and 187,020 fewer in Boing. At `-Os` the corresponding changes
are +2 and −84,626. VM coverage is limited to these seven programs and
the named paths.

## Recommendation

Evaluate `-O2` first for a separate default change. The three
applications compile faster with no measured execution penalty in this
preset. Keep the `-Os` choice separate. Before changing it, decide
whether the 15 larger images and the jump costs are acceptable.
Start with cases that grow in both presets, particularly parameter
homes, Printf and Bobs. Preserve the single lowering per routine while
investigating. This comparison leaves both defaults unchanged.

## Reproduction

Use macOS on Apple silicon, Rust 1.99.0 and Python 3.9 or newer.
This run used macOS 15.8.5. Run from the repository root with the
sources and tests at `494b6778` and the benchmark directory present.
Prepare the [Mr. Robot modules](../../../samples/mr-robot/README.md)
under `build/mr-robot/original` and `build/mr-robot/graphics`.
The [input list](cases.csv) fixes origins and module search order.
The four generated fixtures use the [existing generator](../6502-address-across-calls/focused.py).

```sh
mkdir -p build
work=$(mktemp -d "$PWD/build/standalone-release.XXXXXX")
bench=docs/benchmarks/6502-standalone-release
python3 -B "$bench/qualify.py" "$work" build matrix vm allocations timing listings report
python3 -B "$bench/examples.py" "$work"
```

The [driver](qualify.py) builds the pinned compilers in detached
worktrees, enabling `ACTIONC_MIR6502_SELECTION=callee-first` only for
the scheduled build. It runs them all on the same checkout with
`--mode mir6502 --runtime standalone`. Each separate trace must
complete and reproduce the untraced image. The driver checks every
timed XEX and its diagnostics against that capture.

One warm-up per compiler precedes six serial rounds per case and goal.
The six permutations put each build in each position twice, alternating
which of `main` and scheduled runs first. The [raw timings](timing.csv)
and [medians](medians.csv) are in microseconds. The paired columns
give control minus scheduled wall time, with wins counting positive
differences. The timer includes process startup and XEX writing.
Traces, listings, allocation probes and VM runs are separate. The driver writes
measurements and generated test sources under `$work`.
