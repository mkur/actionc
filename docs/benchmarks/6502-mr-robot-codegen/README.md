# Mr. Robot as a MIR6502 code generation test

> **Historical evidence.** See the [follow-up results](../6502-constant-scaling/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

21 December 2026 · Compiler and game at `7760d5a8` · Standalone · Origin `$3000`

**Prioritize indexed record access.** Accessing four enemies in an array of
seven-byte records generates 29 separate address calculations. They occupy
1,846 bytes, almost 16% of the 11,714 bytes of game procedures. A smaller
calculation that preserved the record layout saved 6.6% of the measured CPU
cycles. The next opportunities are constant row strides and indirect access
through pointers already in zero page.

Keep the [game source](../../../samples/mr-robot/README.md) as the test.
Changing it to parallel arrays would conceal the cost of writing ordinary
Action! records. The [earlier zero-page assessment](../6502-zp-placement-after-policy/README.md)
measured file sizes. This test adds execution frequency, rendering and a
real frame deadline.

## Results

The VM columns cover 64 consecutive practice ticks with four enemies.
The PAL column is the highest elapsed VCOUNT over a continuous 22-room
run with real display contacts. Lower values are better. Each trial starts
from the committed baseline, except for the separate workspace measurement.

| Trial | 22-room XEX bytes | VM cycles | Change in cycles | Busiest PAL update out of 156 |
|---|---:|---:|---:|---:|
| Committed compiler, `base` | 19,442 | 1,056,842 | — | 152 |
| Named home selection disabled, `off` | 19,870 | 1,073,115 | +1.5% | 154 |
| Parallel enemy arrays, `split` | 17,622 | 935,690 | −11.5% | 139 |
| Shorter record calculation, `stride` | 19,442 | 986,570 | −6.6% | 144 |
| Direct pointer operands, `pointers` | 19,442 | 998,378 | −5.5% | 150 |
| Pending compiler changes, `workspace` | 19,466 | 951,882 | −9.9% | 150 |

The two instruction experiments used copies of the game with the same
addresses and file lengths. Unused instruction space remained in place.
Their local byte counts below are estimates for compacted code. Only
`split` demonstrates the size of a newly linked alternative representation.
Savings from different trials overlap.

[Images and VM totals](images.csv) include both XEX digests and the
separate play, draw and peak costs. [Routine measurements](routines.csv)
attribute cycles to the instruction's containing procedure, including
runtime helpers as separate rows. [PAL measurements](pal.csv) give the
peak for each room and build. All six sessions had identical completion
ticks, scores, reserves and redraw check counts in every room. Each cleared
22 rooms in 38,481 ticks with zero missed gameplay deadlines. All 393
redraw comparisons passed in each run. These controlled routes do not
establish worst-case timing for every possible input.

## What to improve

### 1. Calculate the record address once when it is safe to reuse it

[MoveEnemy](../../../samples/mr-robot/play.act#L86) reads the selected
slot's activity, coordinates and direction, then writes back its new state.
The compiler builds the base pointer repeatedly. Each setup starts with
the base of `bots`, then adds the index, twice the index and four times the
index using two-byte scratch pairs. Each field access pays 63–65 bytes
before the indexed load or store. The four-slot scan in
[TrackEnemies](../../../samples/mr-robot/machine.act#L174) also pays this
cost for inactive slots.

| Procedure | Record array bytes | Parallel array bytes | Four-enemy cycles before | After |
|---|---:|---:|---:|---:|
| PLAY.MoveEnemy | 1,422 | 686 | 88,199 | 26,631 |
| PLAY.StartEnemies | 521 | 184 | 0 | 0 |
| MACHINE.TrackEnemies | 552 | 309 | 75,328 | 36,352 |
| MACHINE.Missile | 461 | 256 | 44,352 | 23,744 |
| PLAY.Covered | 284 | 79 | 0 | 0 |
| PLAY.Resolve | 344 | 246 | 3,469 | 3,469 |

The size columns use the 22-room build. The cycle columns use practice.
In `split`, five four-element arrays replace `bots` in a temporary source
tree. The three BYTE fields and two INT fields retain their widths. Each
access uses its original index. The PAL redraw check reads the same
coordinates and activity flags from those arrays. This separates the cost
of indexing records from the work of moving enemies.

The `stride` experiment kept all five fields together. For indices 0–3,
`8 × i − i` fits in a byte. After adding the low byte of the base, propagate
carry into its high byte. Preserve the original scratch result of `4 × i`.
Across the 29 sites this took 742 instruction bytes before the jumps over
unused space, a local difference of 1,104 bytes. The VM timing includes
those jumps. The experiment compared registers, flags and scratch results
at each continuation for all four indices in both images. It also exercised
a base crossing a page in the 22-room build.

For a compiler change, first prove the index range independently of the
array declaration. Preserve full-width arithmetic for unknown indices.
Reuse an address across field accesses only while the base, index and
scratch pair remain valid. Test page crossings, field stores, a changed
index and calls that invalidate the pair. The source layout and ABI can
stay unchanged.

### 2. Reduce repeated row arithmetic

The base VM run made 632 calls to the signed multiply helper. Of these,
384 came from [TakeItem](../../../samples/mr-robot/play.act#L201) scanning
two columns across three rows every tick. Another 128 came from support
queries. The multiply helper and its sign and byte-multiply routines
consumed 190,880 cycles, or 18.1% of the four-enemy run.

The working tree already emits shifts and adds for `y × 40` in
`TakeItem`. The 384 calls disappeared. The whole update saved 104,960
cycles across 64 ticks even though the body of `TakeItem` grew by 14 bytes
and its own exclusive cycle count increased. This illustrates why helper
cycles matter. The workspace includes several uncommitted changes. Its
figures describe the combined build. The [original game qualification](../6502-mr-robot-feasibility/RESULTS.md)
used that build too.

Check the remaining constant strides in support queries and enemy
movement. Where two accesses share the same row, measure computing the row
base once. Keep width and overflow semantics explicit.

### 3. Use resident pointers in the compositor

[Compose](../../../samples/mr-robot/machine.act#L143) already receives
three zero-page pointer pairs at `$E0`, `$E2` and `$E4`. Its eight-byte OR
path copies them into `$AC/$AD` 24 times. The `pointers` trial kept the
entry capture and blank-background path. Each nonblank byte used
`LDY #offset`, `LDA (source),Y`, `ORA (mask),Y` and `STA (dest),Y`.
Including the return, that path occupied 65 bytes in place of 378.
The four-enemy run saved 58,464 cycles. The empty run was unchanged.
General use requires proof that indirect stores cannot change the pointer
cells and that the register and flag effects are safe.

### Why zero-page placement comes later

With `Mir6502Config::optimized()` and the normal launch contract,
turning off only `enable_parameter_home_selection` increased both XEX
files by 428 bytes. The normal placement puts 69 named byte or word
objects, totaling 88 bytes across routines, on 16 distinct physical
addresses. Another 28 such objects occupy 33 inline bytes. The four
larger value copies and 51 inline spill bytes are separate. Fixed
arithmetic scratch and the ABI still operate in the disabled trial.
The 428 bytes measure the benefit of the selection already in use.
Neither the inline count nor this trial tells us how many additional
placements would be safe.

## Reproduce the baseline

Run the [VM test](../../../tools/vm-runtime-tests/tests/mr_robot.rs) from
the repository root. It requires no game image, emulator installation or
Python environment.

```sh
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test mr_robot practice_frame_cost -- --nocapture
```

The test compiles the complete practice executable once and starts a fresh
VM for each workload. Both hold right for 64 ticks with fire and contacts
clear and the decision byte at 255. One uses the ordinary practice room.
The other inserts four enemy markers and a strip of energizers before the
normal marker scan. This forces the renderer to combine nonblank
backgrounds with moving enemies. Both runs check movement, pickups, score
and stack balance. The second also checks sprite positions and composed
pixels.

`play` runs from entry to `PLAY.PlayTick` until `MACHINE.Paint`.
`draw` runs from there to the next `MACHINE.Sample`. Both counts include
the intervening main-loop instructions. The peak is the maximum sum
for a single tick. The output rows give the enemy flag, procedure name,
procedure bytes and exclusive cycles after the `mr-robot` prefix.
The sum of the procedure counts must match the measured total.

| Practice workload | Base play | Base draw | Base peak | Play limit | Draw limit | Peak limit |
|---|---:|---:|---:|---:|---:|---:|
| Empty | 363,336 | 131,503 | 8,916 | 370,000 | 135,000 | 9,250 |
| Four enemies | 457,663 | 599,179 | 18,539 | 465,000 | 610,000 | 19,000 |

These were the original limits, including a practice XEX ceiling of
14,000 bytes against a baseline of 13,869. The [address generation
measurements](../6502-address-generation/README.md#reproduction-and-checks)
give the updated limits enforced by the VM test.

The VM excludes setup, waits, input sampling, DMA and interrupts. For
the separate PAL check, follow the [build and replay instructions](../../../samples/mr-robot/README.md#build-and-test).
The Atari800 run includes DMA, OS interrupts, input sampling, live GTIA
contacts and sound register writes. One VCOUNT unit covers two scanlines.
The per-room peak excludes room transitions and bonus processing.
