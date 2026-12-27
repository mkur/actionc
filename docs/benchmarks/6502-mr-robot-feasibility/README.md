# Mr. Robot level compatibility on Atari 8-bit

> **Historical study.** See the [gameplay results](RESULTS.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

21 December 2026 · Feasibility study · Stock 64 KB PAL XL/XE · Modern Action! · Standalone MIR6502

The [gameplay results](RESULTS.md) cover the subsequent implementation,
including the continuous PAL replay of all 22 rooms.

One high-level Action!
[decoder](decode.act) reproduced all **17,600 cells** in the 22 built-in
rooms of the supplied Atari disk. The game uses one setup routine for all
of them. The study below covers room entry.

## What was verified

The [room inventory](rooms.csv) gives sizes, starts, object counts and
decoder cycles for each room. Coordinates are zero-based, column first.

| Measurement | Result |
|---|---:|
| Playable rooms | 22 |
| Grid per room | 40 columns × 20 rows |
| Distinct codes over all rooms | 33 |
| Packed room records including terminators | 5,577 bytes |
| Smallest and largest records | 141 and 479 bytes |
| Player markers / effective starts | 24 / 22 |
| Enemy starts / maximum per room | 75 / 4 |
| Transporters | 16 in four rooms |
| Required pickups / bomb cells | 1,333 / 569 |

The [Atari manual](https://www.atarimania.com/8bit/files/Mr_Robot_and_his_Robot_Factory.pdf#page=8)
distinguishes the built-in rooms from the [26 editor slots](https://www.atarimania.com/8bit/files/Mr_Robot_and_his_Robot_Factory.pdf#page=9).
This audit covers the built-in set only. The supplied 133,120-byte file
has an `.atr` extension but contains 1,040 raw 128-byte sectors with no
ATR header. It boots a Micro-DOS II/D compilation. The directory entry
`MRROBOT.COM` spans 133 sectors and yields 16,512 bytes. The audit checks
the program digest before running its code. Other releases may differ.

### Room records

After relocation, the room loader at `$9B81` indexes little-endian offsets
at `$6800` relative to `$6832`. The table has 25 offsets delimiting 24
records. The progression code at `$8072` wraps at 22. The game-over and
title paths at `$8D0D` and `$877B` use the last two records. No extra
level scripts appear in the playable records.

Each record expands left to right, top to bottom. A byte below `$80`
is one cell. A high bit introduces a run of the low seven bits, with the
following byte giving the number of **additional** copies. A token of
`$FF` ends the record. The original loop treats a zero extra count as 256
additional copies and maps cell `$10` to `$90`. Neither case occurs in the
22 rooms. The probe tests both separately.

### What changes the design

* **Keep marker order.** The game scans from bottom right to top left
  at `$9CBB`. It appends enemy and transporter positions in that order.
  Each player marker overwrites the previous start. All actor markers
  are erased from both terrain and display.
* **Accept multiple starts.** Room 14 has markers at (32, 18), (16, 18)
  and (0, 0), in scan order. The result is (0, 0). Room 18 also starts at
  the origin. Use an explicit presence flag if needed.
* **Transporters rotate.** Rooms 6, 7, 9 and 11 have four each. The selector
  at `$8B0A` advances a cursor and skips the entrance. A table of fixed
  source/destination pairs would change routes. All 64 combinations of
  room, entrance and cursor were checked against the original routine.
* **Keep only active timers.** Room 17 contains 149 bomb cells and five
  required pickups. The original has 16 active bomb timers at `$4036`.
  Room 13 has 114 required pickups, 195 energizers and no enemies.
  These make useful stress tests for a count updated on collection.

### Cell vocabulary

Values below are hexadecimal. Preserve the distinctions in the decoded
grid until gameplay tests justify combining any of them.

| Codes | Interpretation in this build |
|---|---|
| `00` | Empty |
| `01`, `06` / `02`, `05` | Move right / left on a treadmill, including end pieces |
| `03`, `04` | Escalator, pole |
| `08`, `0B` | Energizer, transporter |
| `0C`, `0D`, `0E`, `0F` | Left and right magnetic effects, sound switch, extra life |
| `11`, `12`, `13` | Spent grid, required pickup, bomb |
| `14`, `15`, `16`, `17` | Platform ends and two ladder halves |
| `18`, `19`, `1A` | Trampoline ends and spring surface |
| `20`–`27` | Two 2 × 2 motifs in rooms 10 and 22, which also contain magnets. Preserve their cells. Exact contact behavior remains to be tested. |
| `2B`, `2C` | Enemy and player markers |

The movement checks at `$93CB`–`$94F4`, landing code at `$9518` and
interactions at `$9674`–`$977C` support these interpretations. In particular,
the completion counter tracks `$12` only. A room can contain many other
items with no effect on that counter.

## Keep the program easy to follow

Make the main loop read in the order things happen. Sample the controls,
advance the player and moving objects, resolve contacts, then draw changes.
Keep the simulation callable with a recorded input and no Atari hardware.

| Responsibility | Action! representation |
|---|---|
| Room | A two-dimensional array of named cell kinds, a start position and a short list of objects. Keep a count of remaining pickups. |
| Movement | An actor record, a movement enum and a short `CASE` dispatch to named procedures. Keep timed effects separate from movement. |
| Interactions | A procedure per rule. Collect a pickup exactly once. Keep the transporter cursor and selection rule together. |
| Display and sound | One hardware-facing module owns screen codes, player/missile memory, register writes and sound. |

Start with [byte enums](../../SYNTAX_EXTENSIONS.md#byte-enums),
[fixed multidimensional arrays](../../SYNTAX_EXTENSIONS.md#fixed-multidimensional-arrays),
records, [`LET`](../../../samples/let-bindings.act) and
[`CASE`](../../../samples/enum-case.act). Use a checked cell accessor at
room boundaries because dynamic array indices are unchecked. Use signed
intermediates where a position can cross zero. Keep the logical grid
independent of the artwork so animation cannot change collision behavior.
No new compiler feature or assembly routine is needed for the first experiment.

## What the high-level constructs cost

The [grid probe](grid.act) uses an array of point records, a 24 × 40 array of
four enum values, local `LET` bindings and a `CASE` function. It sums the
weights in five small regions and then across the entire grid. This synthetic
workload has four more rows than the original room grid.

| Operation | Cells read | Checked sum | CPU cycles |
|---|---:|---:|---:|
| Five 2 × 2 regions | 20 | 55 | 3,897 |
| Entire grid | 960 | 2,640 | 173,819 |

Three controls replaced the enum with bytes and numeric cases, used bytes
with an `IF` chain, or replaced the two `LET` bindings with mutable byte
locals. All four builds produced **byte-identical 1,858-byte XEX files**.
All used the same point records and two-dimensional array layout. This
comparison isolates the syntax choices in this example. It does not measure
the cost of records against parallel arrays.

The headless VM counted from each procedure's entry to its caller's next
instruction, adding six cycles for the calling JSR. The totals include RTS
and exclude setup, video DMA, rendering and audio. Compile with standalone
MIR6502 at `$3000` and inspect the word at `$8000` after each return.
`Finish` loops so a debugger can inspect the final sum.

**Limit the work per frame.** Check nearby cells, keep moving objects in a
small list and update the pickup count as the room changes. Reserve full
scans for room loading. The simple code can stay in place until profiling
identifies an expensive operation.

## Display and memory

The original uses a fixed [ANTIC mode 4](https://en.wikipedia.org/wiki/ANTIC)
playfield. Its display list at `$9E3F` has 20 playfield rows plus a separate
status area. Two hardware players form the main character. The other two
supply an effect while energized. Missiles contribute collision information.

Enemies use **character graphics**. The update at `$986F` visits one of four
slots per call. The game restores a 3 × 2 cell rectangle from the underlying
grid, combines the new shape with its background in six private glyphs and
points the display at those glyphs. This bounds the drawing work even when
several enemies share a row. Try this approach before adding a multiplexer.
Keep collision decisions separate from the temporary display codes.

| Illustrative allocation | Bytes |
|---|---:|
| 22 packed records and 23 offsets including the end | 5,623 |
| 40 × 20 playfield | 800 |
| Logical grid at one byte per cell | 800 |
| Active character set | 1,024 |
| Single-line player/missile allocation | 2,048 |
| **Subtotal** | **10,295** |

Keeping all 22 packed rooms resident looks practical. A build tool can
read the user's image locally and retain just the room block. This estimate
excludes alignment, status area, display list, actor frames, other artwork,
audio, program, runtime and OS reservations.

A PAL frame has [35,568 cycles before DMA](https://www.atarimax.com/jindroush.atari.org/atanttim.html).
The [Action! probe](decode.act) produced a 419-byte XEX including
`SYS.SetBlock`. It took 38,670–107,820 CPU cycles per room in the isolated
CPU test. Decode once on entry. These times exclude setup of the actors
and drawing. See the [gameplay measurements](RESULTS.md) for timing with DMA and interrupts.

## Reproduce the room comparison

The [read-only harness](audit.py) requires Python 3 and `py65` (tested with
1.2.0). Set `DISK` to the supplied compilation image. From the repository
root, run the following commands.

```sh
d=docs/benchmarks/6502-mr-robot-feasibility
mkdir -p build/room-grid-study
cargo build --release --locked --bin actionc
target/release/actionc --mode mir6502 --runtime standalone --origin 0x3000 \
  -o build/room-grid-study/decode.xex "$d/decode.act"
python3 "$d/audit.py" "$DISK" build/room-grid-study/decode.xex
```

The harness runs the original relocation routine and starts each room at
`$80BA` with its index in `$BF`. It advances the clock during the original
wait loop. At `$9C23` it compares every byte of the original expansion with
the Action! result. At `$7F7C` it checks actor positions, transporter order,
pickup counts and both terrain buffers. It exercises the destination selector
separately. The reported Action! cycles run from the XEX entry through the
status write. The CSV contains measurements, with no source disk or room
payload required in version control.

## Design and first experiment

The [design note](../../MR_ROBOT_DESIGN.md) defines room loading, tick
order and rendering. Its first experiment uses room 1 for movement, ladders,
pickup timing and four enemies. Use room 14 for start selection, room 7 for
transporter order and room 17 for bomb timing.
