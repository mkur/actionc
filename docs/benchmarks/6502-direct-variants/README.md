# Direct variant construction on Atari 6502

29 December 2026 · [Design](../../DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_DESIGN.md) · [Plan](../../DIRECT_VARIANT_CONSTRUCTION_IMPLEMENTATION_PLAN.md) · [Storage contract](../../VARIANT_STORAGE_CONTRACT.md)

**Mr. Robot takes about half as long to compile.** With the same Action!
source, the practice build at `-O2` dropped from 19.68 to 9.71 seconds.
The compiler now knows it can construct all eight motion values directly.
It no longer builds two linked images to rediscover that fact. The final
XEX is 19 bytes smaller at `-O2` and `-O3`, and 20 bytes smaller at `-Os`.

## Release timings

Seconds per build, median of three serial runs after one warm-up. A is the
original compiler, B adds active-only construction for fresh values and
simple replacements, and C extends it to multiple and nested fields. The
last column gives XEX bytes from A to C. A single number denotes identical
binaries across all three builds.

| Image | A (s) | B (s) | C (s) | C lines/s | XEX bytes |
|---|---:|---:|---:|---:|---:|
| Practice `-O2` | 19.679 | 9.631 | 9.706 | 196.6 | 15768 → 15749 |
| Practice `-O3` | 23.862 | 11.655 | 11.719 | 162.8 | 15768 → 15749 |
| Practice `-Os` | 20.966 | 10.258 | 10.300 | 185.2 | 15675 → 15655 |
| Full `-O2` | 22.769 | 11.151 | 11.145 | 209.4 | 25200 → 25181 |
| Full `-O3` | 26.929 | 13.267 | 13.220 | 176.6 | 25200 → 25181 |
| Full `-Os` | 23.469 | 11.501 | 11.539 | 202.3 | 25099 → 25079 |
| TN cart `-O2` | 3.338 | 3.330 | 3.341 | 705.1 | 9168 |
| TN cart `-O3` | 3.331 | 3.371 | 3.343 | 704.8 | 9168 |
| TN cart `-Os` | 3.642 | 3.683 | 3.686 | 639.2 | 8832 |
| TN standalone `-O2` | 3.296 | 3.304 | 3.279 | 718.5 | 9182 |
| TN standalone `-O3` | 3.285 | 3.307 | 3.289 | 716.4 | 9182 |
| TN standalone `-Os` | 3.610 | 3.601 | 3.648 | 645.8 | 8846 |

**The 250 lines/s goal remains open.** Practice has 1,908 source lines,
so 250 and 500 lines/s allow 7.63 and 3.82 seconds. At `-O2` the gap to
the lower goal is 2.07 seconds. The full build has 2,334 lines including
the generated modules. Its budgets are 9.34 and 4.67 seconds, leaving
1.81 seconds to recover at `-O2`. TN has 2,356 lines and exceeds 500
lines/s in both runtimes at every goal.

## Where the time went

The former compiler constructed a private value, filled its unused bytes
and copied it. A single MIR6502 trial across all eight sites compared a
complete control with a proposed direct transfer. For practice at `-O2`
these required eight and seven materializations, respectively. Removing
the need for that comparison saves the entire control build. The
[clearing prototype](../../DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_DESIGN.md#why-this-matters)
already used 41 emissions. Omitting the inactive writes improves the
generated program further.

| Image | Materializations | Emission requests | Inner layout probes | ZP names | Inline names |
|---|---:|---:|---:|---:|---:|
| Practice `-O2` | 15 → 7 | 83 → 41 | 664 → 328 | 102 | 77 |
| Practice `-O3` | 21 → 10 | 89 → 44 | 712 → 352 | 102 | 77 |
| Practice `-Os` | 15 → 7 | 85 → 42 | 668 → 330 | 102 | 77 |
| Full `-O2` | 15 → 7 | 83 → 41 | 712 → 352 | 99 | 93 |
| Full `-O3` | 21 → 10 | 89 → 44 | 760 → 376 | 99 | 93 |
| Full `-Os` | 15 → 7 | 85 → 42 | 724 → 358 | 99 | 93 |

Both B and C recorded zero direct aggregate trials and zero control or
proposal runs. Their images and reported work match exactly. For TN,
all three builds used three materializations and 24 emission requests
(144 probes), or 25 requests (150 probes) at `-Os`.

ZP and inline columns count local and parameter names in the listing,
including shared addresses. Counts are unchanged. Every ZP name kept its
address. The inline labels agree after accounting for private symbol
renumbering. TN kept 60 ZP names, 39 inline labels and eight other
origin-relative local or parameter names.

The remaining practice materializations have independent causes. The
`-O3` trace identifies the routines involved.

- One baseline and three batches evaluate loop motion in `PLAY.FlexSpring`,
  scalar captures in `PLAY.PlayTick` and captured comparisons in `ROOM.Mark`
  and `MACHINE.Label`. The first two proposals were rejected and the third
  was accepted.
- Two runs evaluate placement. A further run selects a widened byte
  product in `MACHINE.Setup`.
- At `-O3`, three additional runs try inlining `PLAY.Ladder` into
  `TryClimb`, `Jump` and `Walk`. They were rejected with measured growth
  of 192, 55 and 48 bytes respectively. At `-O2` the estimate declines
  them before measurement.

## The eight motion assignments

The [cycle probe](cycles.py) runs 1,281 inputs for each game image and
goal, comparing return values where applicable, the actor fields, the
motion tag and its active payload. It uses py65 and counts instructions
through the return, including called routines. These are isolated CPU
cycles. The PAL runs below include display activity and interrupts.

| PLAY routine | New state | Routine bytes, full `-O3` | Change in cycles on tested paths |
|---|---|---:|---:|
| StartWalking | Walking | 11 → 6 | −6 |
| TryClimb | Climbing | 197 → 192 | −6 on success, 0 otherwise |
| Fall | Falling | 22 → 19 | −4 |
| Slide | Sliding | 71 → 66 | −7 |
| Launch | Jumping(31) | 11 → 11 | 0 |
| Jump | Jumping(phase−1) | 184 → 180 | −6 for a positive phase, 0 at zero |
| Walk | Transport(116) | 292 → 292 | −6 on portal entry, including StartWalking |
| Travel | Transport(ticksLeft) | 166 → 169 | +5 on ordinary transit frames |

Each empty state writes just the tag at actor offset 9. Each populated
state stores the new payload at offset 10 before the tag. At `-Os`
`Launch` and `Walk` jump to the shared final store in `StartWalking`.
The [individual paths](cycles.csv) include layout-dependent differences.

`Jump` can store the subtraction result directly from A before loading
the new tag. `Fall` loses its clear but still needs to reset the stick.
`Travel` shares the decremented result with the payload store, then
reloads the countdown for comparison after the tag replaces A. This
costs five cycles on the 114 ordinary countdown values. The game tests
exercise the separate pad-selection and arrival paths.

## Game qualification

All 22 route replays matched. The PAL checks covered title and restart,
controls, animation, shielding, transport and room progression. Each
artwork mode followed its own routes with the same frame counts, scores,
reserves, redraws and overlaps as its control. Neither run missed a
gameplay deadline.

| Artwork with 22 rooms | Frames | Score | Reserves | Peak VCOUNT |
|---|---:|---:|---:|---:|
| Practice | 38,481 | 217,830 | 10 | 147 |
| Original | 38,315 | 220,530 | 10 | 154 |

The [per-room comparison](pal.csv) shows a one-count reduction in
practice room 2. The full `-O3` image and the 128-byte bitmap address
table end at `$93B8` inclusive. That leaves 1,095 bytes before the work
font at `$9800`, up from 1,076.

## Compiler checks

The [NIR fixtures](../../../fixtures/nir) passed the snapshot check
and the 52-file sweep. The raw and optimized snapshots for `case_guards`,
`case_variant_dynamic`, `variant_match` and `nested_patterns` changed
intentionally. The direct assignments lose the saved pointer, private
constructor stores and final copy. Required CASE captures remain.

The workspace compiler suite passed 5,065 tests with 66 ignored. The
focused VM run across 20 targets passed 126 tests after correcting an
old inactive-byte expectation. Two optional SORT tests require external
measurement images and remained ignored. The [layout checks](../../../tests/variant_initialization.rs)
verify both NIR forms on all four targets. The existing 65816 automatic
object limit still excludes lowering the page-crossing case on that
backend. Atari runs it with poisoned storage.

An isolated export of the commits also passed the focused MIR6502
selector tests, 19 IR and fixture tests and 53 VM tests covering fresh
initialization, variants, copy forwarding and Mr. Robot. This run omitted
the local changes to the placement policy.

## Scope and reproduction

The controls use the working compiler at `fd574ee7` with the local
changes present at the start of this work, including the motion variant.
B and C use the corresponding lowering at `e5f2ac5b` and `c5e74b78` with
the same local compiler changes. Only [SemIR aggregate lowering](../../../src/semantic/ir/aggregate.rs)
changed the release compiler between builds.
The same [input hashes](../6502-bounded-selection/inputs.csv) apply to
all runs. Both game builds use standalone at `$3000`. TN uses `$2C00`.

The [timing driver](../6502-bounded-selection/measure.py) rotated build
order and checked every XEX against that compiler's separately generated
listing build. The [raw rounds](rounds.csv) include warm-ups as round 0.
The [image and work data](images.csv) include SHA-256, medians and
separate trace counters. Runs used an Apple M1 Pro and rustc 1.99.0.
Background checks ran at low priority during parts of the measurements.
Small timing differences between B and C are within run-to-run variation.

Use the [benchmark setup](../6502-bounded-selection/README.md) with
release `actionc` and `actionc-emit` builds in `$work/{A,B,C}` and the
corresponding listings and XEX files in each goal directory. The
[game instructions](../../../samples/mr-robot/README.md#build-and-test)
describe the local assets and PAL checks.

```sh
python3 docs/benchmarks/6502-bounded-selection/measure.py "$work" \
  --builds ABC --cases robot-standalone robot-full tn-standalone tn-cart \
  --output "$work/rounds.jsonl"
build/mr-robot/.venv/bin/python docs/benchmarks/6502-direct-variants/cycles.py "$work"
```

Pointer and indexed destinations, effectful or volatile inputs, potentially
faulting arithmetic, REAL operations and checked nested values retain
staging. Private buffers still receive backing bytes before a complete
transfer. Copying an existing value preserves its entire image, including
inactive storage. The new contract applies only to construction.
