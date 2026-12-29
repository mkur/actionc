# MIR6502 loop registers and callee summaries

29 December 2026 · [Design](../../MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md)
· [Plan](../../MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_IMPLEMENTATION_PLAN.md)

**Mr. Robot kept its X loop and eliminated all ten conservative retries per
build.** Every timed game pair improved. At `-O2` the full game compiled in
11.58 s, down from 13.21 s. Callers kept enough optimizations to save
29 bytes. All six TN images, listings and work counters were unchanged.

## Cost of compilation

A is the retained [Boolean lowering build C](../6502-boolean-lowering/README.md).
B includes the selector and schedule changes through `3c6e2220`. Each row
uses one warm-up per compiler and three timed pairs with alternating order.
Times include the serial release CLI and XEX write, with tracing and listings
off. A positive saving means A took longer. Its median is computed per pair.
[Individual rounds](rounds.csv) include warm-ups as round zero.
[Image records](images.csv) include both compilers' ranges and digests.

| Program | Goal | Median A → B, s | Paired saving, s (min / median / max) | B lines/s |
|---|---|---:|---:|---:|
| Practice | `-O2` | 11.660 → 10.246 | 1.348 / 1.389 / 1.441 | 186 |
| Practice | `-O3` | 11.686 → 10.321 | 1.221 / 1.382 / 1.482 | 185 |
| Practice | `-Os` | 11.980 → 10.648 | 1.289 / 1.366 / 1.388 | 179 |
| Full game | `-O2` | 13.214 → 11.583 | 1.624 / 1.632 / 1.641 | 202 |
| Full game | `-O3` | 13.172 → 11.567 | 1.593 / 1.605 / 1.728 | 202 |
| Full game | `-Os` | 13.596 → 11.969 | 1.579 / 1.631 / 1.680 | 195 |
| TN cart | `-O2` | 3.232 → 3.225 | 0.005 / 0.006 / 0.009 | 730 |
| TN cart | `-O3` | 3.304 → 3.246 | 0.001 / 0.079 / 0.632 | 726 |
| TN cart | `-Os` | 3.697 → 3.664 | 0.010 / 0.038 / 0.051 | 643 |
| TN standalone | `-O2` | 3.304 → 3.331 | −0.036 / −0.032 / −0.001 | 707 |
| TN standalone | `-O3` | 3.300 → 3.304 | −0.019 / −0.004 / 0.008 | 713 |
| TN standalone | `-Os` | 3.637 → 3.633 | −0.034 / 0.004 / 0.019 | 648 |

The [line count](../6502-bounded-selection/measure.py) includes the game
modules and generated data. Practice has 1,908 lines, full has 2,334
and TN has 2,356. At `-O2` practice still needs to save 2.61 s to reach
250 lines/s and 6.43 s to reach 500. Full needs 2.25 s and 6.92 s.
Both TN modes exceed 500 lines/s.

Two [repeat series](repeats.csv) check the TN cart `-O3` outlier and the
small standalone `-O2` slowdown. In the first series the medians moved
from 3.372 to 3.513 s and 3.443 to 3.619 s respectively under variable
host load. Six more pairs starting in the opposite order gave 3.342 →
3.343 s and 3.288 → 3.293 s. Median paired savings were −10 ms and
less than 1 ms. The apparent slowdown did not reproduce consistently.

## What disappeared

The [scope](../../../src/mir6502/materialize/callee_scope.rs) now publishes
the X clobber transitively. In the two complete `-O2` traces each of ten
attempts converted `MACHINE.PublishSlot` once before `post-zp-remapping`
and finished in checked mode. The first snapshot after slot allocation
still has the memory counter. The snapshot before call-result reuse
already contains `inc x`. Both home proposals were accepted in each image.

- Each game image went from ten machine-contract declines and ten retries
  to zero. B records ten early conversions, zero late conversions and
  one retained counter in the winner. The control predates the split
  work counters, so those cells are blank. TN has no early win or retry.
- At `-O2` and `-O3` rewrite analysis builds fell from 110,390 to 80,601 in
  practice and 113,350 to 82,851 in full. At `-Os` the corresponding
  counts are 110,647 → 80,856 and 113,626 → 83,125. The discarded
  conservative tail accounted for about 27% of this work.
- The schedule preserved materializations and summary builds at 10 and
  20 per game build, 3 and 6 per TN build. It added no emission, internal
  probe, inline attempt, placement or loop layout trial. At `-O2` and
  `-O3` practice and full still use 44 emissions and respectively 352 and
  376 internal probes. The games each have three inline trials and two
  placement evaluations. Every named ZP binding matched A in all 12 pairs.
- The remaining counter changes concern linked branches. Practice accepts
  one extra same-page carry branch at `-O2` and `-O3`. Each `-Os` game
  finds one extra branch sharing candidate with no additional trial.

## Linked output

The game XEX, main segment and occupied extent all shrink by the same
amount. Clearance runs from the end of the final 128-byte `MACHINE.bitmap`
allocation to the work font at `$9800`.

| Game | Goal | XEX bytes A → B | Clearance A → B |
|---|---|---:|---:|
| Practice | `-O2`, `-O3` | 15,692 → 15,664 | 10,260 → 10,288 |
| Practice | `-Os` | 15,598 → 15,571 | 10,354 → 10,381 |
| Full | `-O2`, `-O3` | 25,124 → 25,095 | 1,152 → 1,181 |
| Full | `-Os` | 25,022 → 24,993 | 1,254 → 1,283 |

Comparing instructions with symbolic operands across 113 routines per
game image accounts for every byte. `Present` and `PublishSlot` retain
their instruction sequences. Earlier callers account for the difference.

| Routines | Bytes B − A | Reason |
|---|---:|---|
| `PLAY.MoveEnemy` | −8 | Preserve column X and use A after two more `TileAt` calls. |
| `PLAY.Support`, `Contact`, `Travel`, `TryClimb` | −2, −6, −2, −4 | Store byte results directly from A. |
| `PLAY.MoveAcross` | −4 | Use the high byte returned in A by `Horizontal` and avoid a second low-byte load. |
| `MAIN.Main` | −4 | Use both `ChooseRoom` results directly. |
| `ROOM.Unpack` | +3 | Moving the unknown-code return to the end adds a jump on that error path. |
| `ROOM.Load`, `PLAY.TakeItem`, `Jump`, `Walk` | 0 | Test A with `CMP #0` in place of reloading `$A0`. This also occurs in `Unpack`, `MoveEnemy` and `Main`. |
| `ARTWORK.Player`, full only | −2 | Store the pose result directly. |
| `MACHINE.Label`, practice `-O2` and `-O3` only | −1 | Relocation enables a same-page `BCC` in place of `JMP`. |

## Frame and path checks

The [linked probes](paths.py) use py65 and compare corresponding
[paths](paths.csv). They check all four slot offsets, every dirty mask
with a one-byte span, copied glyphs, untouched slots, sentinels, room
loading through the first out-of-bounds index, 12 enemy decisions and
the existing [motion cases](../6502-direct-variants/cycles.py). The 22
rooms produced the same grids and marker data. Climbing saved 2–6 cycles
and the enemy cases saved 1–13.

**The linked X loop costs eight extra cycles in three images.** Its 63
bytes still include `LDX #0`, `INX` and `CPX #8`. A smaller preceding
routine can put the branch and its target on different pages.

- Practice `-O2` and `-O3` now branch from `$6031` to `$5FFC`. Full `-Os`
  branches from `$8429` to `$83F4`. Eight taken branches raise the cost
  from 690 to 698 cycles per dirty slot. The other three stay at 690.
- The four-slot cost in `Present` rises by 32 cycles in practice at
  `-O2` and `-O3` and by 33 in full at `-Os`. The extra cycle comes from
  `MoveBlock` branching at `$8FFA` across the page for a short span.
  Practice `-Os` adds 4–8 cycles in its own slot scan. Full `-O2` and
  `-O3` are unchanged on these paths.

The [VM game tests](../../../tools/vm-runtime-tests/tests/mr_robot.rs)
passed all 21 cases including actor and no-actor limits. The pinned VM
charges fixed costs for taken branches and indexed reads. The separate
[64-frame probe](frames.rs) adds actual NMOS page crossings on the same
instruction stream. It runs from `PlayTick` through audio and painting
to the next `Sample`. Totals exclude waiting and ANTIC DMA. `-O2` and
`-O3` use identical XEX files in each pair.

| Replay | Goal | Logic A → B | Drawing A → B | Peak frame A → B |
|---|---|---:|---:|---:|
| Practice | `-O2`, `-O3` | 177,179 → 175,834 | 119,393 → 119,410 | 6,509 → 6,495 |
| Four actors | `-O2`, `-O3` | 222,429 → 220,876 | 481,147 → 481,932 | 12,203 → 12,190 |
| Full room 1 | `-O2`, `-O3` | 220,684 → 219,780 | 631,836 → 632,848 | 14,580 → 14,581 |
| Practice | `-Os` | 180,386 → 176,626 | 119,543 → 120,802 | 6,652 → 6,531 |
| Four actors | `-Os` | 225,700 → 221,812 | 481,348 → 483,838 | 12,256 → 12,230 |
| Full room 1 | `-Os` | 221,680 → 219,925 | 631,083 → 631,699 | 14,594 → 14,557 |

Full room 1 at `-O2` and `-O3` adds 108 cycles across 64 frames and
one cycle at peak. All other totals and peaks improve. These layout
costs remain relevant to the [procedure ordering backlog](../../BACKLOG.md).
The broader image matrix and both PAL progressions remain part of
[release qualification](../../MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification).

## Reproduction

Apple M1 Pro, macOS, rustc 1.99.0. Both compilers used the same local
edits outside this work. The [42 input digests](../6502-bounded-selection/inputs.csv)
match, including the locally spaced `room.act` and the two generated
[game inputs](../../../samples/mr-robot/README.md#build-and-test).
The control digests match all twelve [build C images](../6502-boolean-lowering/images.csv).
The focused unit, trace and caller checks also passed in a separate
export of `c65a4fe9` with the new fixture converted to CRLF.

From the repository root, use a work directory containing the retained
`A` directory, `inputs.csv` and the same four local Action! probes as
[the prior study](../6502-boolean-lowering/README.md). Place the two
executables from `cargo build --locked --release --bin actionc --bin actionc-emit`
in `B`. Use the same toolchain for both. Run the jobs serially after
the image collector has finished.

```sh
work=build/loop-registers
study=docs/benchmarks/6502-loop-registers
timing=docs/benchmarks/6502-bounded-selection/measure.py
python3 docs/benchmarks/6502-boolean-lowering/images.py "$work" B
python3 "$timing" "$work" --builds AB \
  --cases robot-standalone robot-full tn-cart tn-standalone \
  --output "$work/rounds.jsonl"
for batch in repeat reverse
do
  order=AB
  rounds=3
  if test "$batch" = reverse
  then
    order=BA
    rounds=6
  fi
  python3 "$timing" "$work" --builds "$order" --rounds "$rounds" \
    --cases tn-standalone --goals O2 --output "$work/${batch}standalone.jsonl"
  python3 "$timing" "$work" --builds "$order" --rounds "$rounds" \
    --cases tn-cart --goals O3 --output "$work/${batch}cart.jsonl"
done
python3 "$study/report.py" "$work" "$work/report"
build/mr-robot/.venv/bin/python "$study/paths.py" "$work" > "$work/report/paths.csv"
```

For the two full `-O2` traces use the `actionc-emit` invocation from
[the collector](../6502-boolean-lowering/images.py) with
`--trace-routine M_MACHINE_PUBLISHSLOT_9C183931 --trace-max-bytes 134217728`.
Require a complete manifest, compare the emitted bytes with the listing
build and group the [events](../../MIR6502_PHASE_TRACING.md) by attempt.

For the frame check, copy [frames.rs](frames.rs) beside
[mr_robot.rs](../../../tools/vm-runtime-tests/tests/mr_robot.rs) in a
temporary checkout. Set `IMAGE` to the absolute path of each game's
listing without the `.asm` extension. Run
`cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test frames paired_frames -- --nocapture`
for each A and B pair. The path and frame probes gave identical results
with LF and CRLF listings.
