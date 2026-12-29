# Generalized Boolean lowering on Atari 6502

29 December 2026 · [Design](../../MIR6502_GENERALIZED_BOOLEAN_LOWERING_DESIGN.md)
· [Plan](../../MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md)
· [Machine contract](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#shared-boolean-returns)

**Mr. Robot saves 57 bytes and 49–59 cycles per tested call to
`AUDIO.Movement`.** Sharing comparisons accounts for the entire image
reduction. Repricing inline copies makes three additional attempts at
`-O2` and `-Os` without changing the selected code. All six TN images
remain byte-identical to the control.

## What changed in the game

The [two adjacent bindings](../../../samples/mr-robot/audio.act#L64-L72)
previously stored four comparison results into two reusable spill bytes.
Each binding now loads its input once and tests two constants before
producing a single 0 or 1. The original store still executes once.
Each binding fell from 49 to 21 bytes. Including the preceding direction
mask and store, this part of the full `-O3` routine fell from 106 to 50
bytes and from 98–102 to 41–52 cycles.

| Full standalone at `-O3` | Historical A | Production C |
|---|---:|---:|
| `Movement` code | 335 bytes | 279 bytes |
| Spill storage for the routine | 2 bytes | 1 byte |
| Cycles through return | 149–282 | 96–233 |
| XEX | 25,181 bytes | 25,124 bytes |
| Space before the work font at `$9800` | 1,095 bytes | 1,152 bytes |

A later calculation still needs one spill. The 56 bytes of code and
one byte of storage account for the whole saving. All 112 other listed
procedures kept their sizes. The work-font check includes the 128-byte
bitmap address table beyond the loaded image. At `-Os` the full game
occupies 25,022 XEX bytes and leaves 1,254 bytes before the font.

In each selected game image, the compiler kept both direct returns
(13 leaves), selected two of five value candidates (four leaves) and
rejected three shapes outside the supported tree. No additional branch-only
tree survived earlier fusion. TN had no candidates. [Counts](images.csv)
refer to the final materialization and exclude discarded trials.

## Inlining

The same [ordered groups](decisions.csv) occur in practice and full builds.
Growth is total bytes for the group. The first allowance applies to
`-O2` and `-Os`, the second to `-O3`. A used the previous estimate and
measured the proposals only at `-O3`. B retained this search policy.
C measured all three groups at every goal.

| Caller of `PLAY.Ladder` | Sites | Allowance | Estimate B → C | Actual A, `-O3` | Actual B, `-O3` and C, all goals |
|---|---:|---:|---:|---:|---:|
| `TryClimb` (30) | 4 | 128 / 512 | 140 → 68 | +192 | +56 |
| `Jump` (34) | 1 | 32 / 192 | 35 → 17 | +55 | +9 |
| `Walk` (37) | 1 | 32 / 192 | 35 → 17 | +48 | +12 |

**No game caller won.** The [linked timing check](../../../src/mir6502/materialize/inlining_cost.rs)
compares the old minimum with the new maximum per region and exit,
including relocation penalties. All three comparisons returned
`Uncertain`. Balanced builds need a proven saving of four cycles per
site. A zero in the balanced trace means zero credited cycles.
The size goal rejected the increases in occupied extent.
The one-site `Either` test does win a linked trial. The two-site control
loses. Both match full search, as do the eager XOR budget control,
mixed groups and the search-window boundary.

## Compilation cost

The [historical A measurements](../6502-direct-variants/images.csv) are
build C of the direct-variant study. Its compiler and images were reused.
B and C both include the full Boolean rewrite. B uses the earlier growth
estimate and retains A's call choices. C uses the new estimate.
B and C produced identical listings and binaries in all 12 cases.
The release builds used rustc 1.99.0 on an Apple M1 Pro.

| Image | A (s) | B (s) | C (s) | C lines/s | C bytes |
|---|---:|---:|---:|---:|---:|
| Practice `-O2` | 9.706 | 9.947 | 11.815 | 161.5 | 15,692 |
| Practice `-O3` | 11.719 | 11.359 | 11.678 | 163.4 | 15,692 |
| Practice `-Os` | 10.300 | 10.207 | 11.964 | 159.5 | 15,598 |
| Full `-O2` | 11.145 | 11.070 | 13.182 | 177.1 | 25,124 |
| Full `-O3` | 13.220 | 13.181 | 13.213 | 176.6 | 25,124 |
| Full `-Os` | 11.539 | 11.472 | 13.586 | 171.8 | 25,022 |
| TN cartridge `-O2` | 3.341 | 3.400 | 3.394 | 694.1 | 9,168 |
| TN cartridge `-O3` | 3.343 | 3.411 | 3.453 | 682.2 | 9,168 |
| TN cartridge `-Os` | 3.686 | 3.680 | 3.666 | 642.6 | 8,832 |
| TN standalone `-O2` | 3.279 | 3.298 | 3.293 | 715.4 | 9,182 |
| TN standalone `-O3` | 3.289 | 3.293 | 3.329 | 707.8 | 9,182 |
| TN standalone `-Os` | 3.648 | 3.619 | 3.621 | 650.6 | 8,846 |

The [serial rounds](rounds.csv) contain a warm-up (round 0) and three
timed runs for each build and case, rotating B and C. Every output matched
its listing build byte for byte. Times are medians in seconds. A was
measured separately, so the paired B and C runs are the direct comparison
for the cost of repricing. The explicit estimate changes which groups
reach the existing selector. Lowering a tree itself requires no linked
trial.

Three additional trials raised the median by 1.87 seconds for practice
and 2.11 seconds for the full game at `-O2`. At `-Os` the increases
were 1.76 and 2.11 seconds. The `-O3` trial counts stayed fixed and the
differences were within the observed timing ranges. Practice `-O3` had
the widest spread in C, 11.38–12.06 seconds. TN medians differed by
at most 0.042 seconds between B and C.

**The 250–500 lines/s goal remains open for Mr. Robot.** Practice has
1,908 lines, allowing 7.63 or 3.82 seconds at those rates. C needs to
recover 4.18 seconds at `-O2` to reach 250 lines/s. The full game has
2,334 lines including generated modules, allowing 9.34 or 4.67 seconds.
The gap at `-O2` is 3.85 seconds. Even B falls short. TN has 2,356
lines and exceeds 500 lines/s at every goal.

| Case | Materializations B → C | Emissions B → C | Layout probes B → C | Prefix hits / requests B → C |
|---|---:|---:|---:|---:|
| Practice `-O2` | 7 → 10 | 41 → 44 | 328 → 352 | 287/693 → 479/990 |
| Practice `-O3` | 10 | 44 | 352 | 479/990 |
| Practice `-Os` | 7 → 10 | 42 → 45 | 330 → 354 | 287/693 → 479/990 |
| Full `-O2` | 7 → 10 | 41 → 44 | 352 → 376 | 290/707 → 484/1010 |
| Full `-O3` | 10 | 44 | 376 | 484/1010 |
| Full `-Os` | 7 → 10 | 42 → 45 | 358 → 382 | 290/707 → 484/1010 |
| TN, either runtime, `-O2` and `-O3` | 3 | 24 | 144 | 66/291 |
| TN, either runtime, `-Os` | 3 | 25 | 150 | 66/291 |

Single entries mean B and C agree. A and B have identical counts of
materializations, emissions and probes. No build needed a forced winner
replay. At `-O3`, practice prefix hits fell from 575 in A to 479 in B.
The expanded private input inventory mismatched on 97 visits, including
one that previously missed on routine identity. The full build recorded
98 such misses. The prefix cache compares the inventory for the whole
program. Scoping it to the facts each routine actually consumes would
require another proof. Reducing the cost of rejected proposals is the
larger opportunity at `-O2` and `-Os`.

## Correctness and cycle checks

- The [VM probes](../../../tools/vm-runtime-tests/tests/comparison_values.rs)
  compared every byte with sharing disabled and enabled on both runtimes
  at `$3000` and `$41C7`. All 256 inputs improved at both origins.
  Including the fixed call harness, adjacent and mixed bindings took
  380–388 → 226–245 cycles. A 40-leaf return with distant targets took
  1,042–1,044 → 35–197 cycles. The tests cover page changes, relaxed
  branches, grouping, masks, volatile reads and visible side effects.
- [Linked paths](paths.csv) compare A, B and C by input, including called
  routines. For each of six game configurations the probe exercised
  2,404 `Movement` cases, comparing ordered POKEY writes and stack balance.
  It also checked 108 climbing, 32 jumping and three walking paths and
  all 256 inputs of each public Boolean return, checking both the
  accumulator and `$A0`.
  The prefix row includes direction preparation. Its spill count is the
  number of distinct spill labels referenced in that prefix.
- `PLAY.Ladder` kept its 18-byte body and 16–20 cycles at `-O2` and `-O3`.
  The size build shares return tails with `ROOM.Known` and takes 14 bytes
  and 19–23 cycles. `Known` stayed at 54 bytes. In the full game, moving
  it by one byte changed its range from 17–56 to 16–57 cycles. The final
  `BNE` moved from `$57FE` to `$57FD`. Its target remains on page
  `$58`, so 222 taken branches now cost one extra cycle.
  Practice `Jump` and `Walk` also show one-cycle layout differences.
  The three full-game caller controls kept their measured cycle counts.
- The [game tests](../../../tools/vm-runtime-tests/tests/mr_robot.rs)
  passed all 21 cases, including motion, sound, transport and arrival.
  The short full `-O3` Atari800 PAL replay matched A on the title and
  level selector, trampolines, colors, bots, shields, room 1 completion
  and restart. Each isolated replay used the corresponding full listing
  and XEX as `build/mr-robot/atari.asm` and `atari.xex` with
  [pal.py](../../../tools/mr-robot/pal.py) and `--original-graphics`.
- The [consolidated release audit](../../MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification)
  still covers the 62-case matrix, relocation, routes and both full
  22-room PAL progressions.

## Reproduction

The retained workspace is `build/boolean-lowering`. A points to
`build/variant-direct/C`. B and C use the compiler at `9a42679d` with
the local changes also present for the earlier study. The benchmark
used the [same input hashes](../6502-bounded-selection/inputs.csv),
including the generated game modules. The paths in the manifest are
relative to the project root except for the four small placement probes
in the work directory. The [game instructions](../../../samples/mr-robot/README.md#build-and-test)
cover the local inputs. An isolated export of the committed compiler
also passed the focused Boolean, prefix and inlining checks without the
other working-tree changes.

To rebuild, use separate source and Cargo target directories for B and C.
Build both binaries with
`cargo build --locked --release --bin actionc --bin actionc-emit`
in each tree. Place the executables in the corresponding work
subdirectory. In B's private copy of
[inlining.rs](../../../src/mir6502/materialize/inlining.rs), pass
`false` as the last argument to `image.estimate_growth`. The measurement
harness would also have vetoed a new win for an automatic Boolean group
that A had declined.
That guard never fired. The decision trace confirms the old estimate
alone reproduced the choices in these cases. No forced choices ship.

Use the retained A directory and input manifest. Run from the repository
root with the tracing jobs separate from the timed ones.

```sh
work=build/boolean-lowering
study=docs/benchmarks/6502-boolean-lowering
for build in B C
do
  python3 "$study/images.py" "$work" "$build"
  python3 "$study/decisions.py" "$work" "$build"
done
python3 docs/benchmarks/6502-bounded-selection/measure.py "$work" \
  --builds BC --cases robot-standalone robot-full tn-cart tn-standalone \
  --output "$work/rounds.jsonl"
python3 "$study/report.py" "$work" "$work/report"
build/mr-robot/.venv/bin/python "$study/paths.py" "$work" "$work/report/paths.csv"
```

[Image collection](images.py) checks tracing against the final XEX.
[Decision collection](decisions.py) records estimates and linked outcomes.
[Reporting](report.py) validates the manifest and output hashes.
[Path checks](paths.py) use py65. The listing reader gave the same results
with LF and CRLF copies of the old and new full game listings.
