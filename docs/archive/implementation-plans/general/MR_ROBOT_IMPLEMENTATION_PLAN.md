# Mr. Robot implementation plan

Implemented · 21 December 2026 · 64 KB PAL Atari XL/XE · Standalone MIR6502

[All 22 rooms cleared in a continuous PAL run](../../../benchmarks/6502-mr-robot-feasibility/RESULTS.md).
See the [sample](../../../../samples/mr-robot/README.md) for builds, controls and replay commands.
The steps below describe the implementation and its acceptance checks.

**Finish room 1 on a PAL Atari emulator first.** Write the game in readable
Action! and test all four enemies, ladders, pickup timing, death and retry.
Measure the complete frame before deciding whether any routine needs
assembly. Then add the remaining mechanics and prove a route through each
of the 22 built-in rooms.

The [design note](../../../MR_ROBOT_DESIGN.md) defines the game. The
[feasibility study](../../../benchmarks/6502-mr-robot-feasibility/README.md)
establishes how to read the supplied disk and what the original does on
room entry. The production loader and playable routes have independent
checks in the [test tools](../../../../tools/mr-robot/).

Make each numbered slice a separate commit with its tests. Keep the editor,
other disk editions, title sequence, music, persistent high scores and
compiler changes outside this plan.

## Code and builds

Put the sample in `samples/mr-robot/`. A reader should be able to follow
one frame from `Main` through `PLAY.PlayTick` to a named movement procedure.

| File | Responsibility |
|---|---|
| `main.act` | Select the room, coordinate entry, sample once, step once, present the result and handle session transitions. |
| `play.act` | Own session and actor records, movement, timers, enemy decisions and outcomes. |
| `room.act` | Decode, index and change the grid. Maintain the pickup count and changed spans. |
| `machine.act` | Own the clock, input, collision latches, display memory, register writes and sound. |
| `practice/pack.act` or generated `pack.act` | Supply the room count, packed byte length, relative `CARD` offsets and read-only records. |

Use the same `main.act` for both builds. Pass **one** `--module-path` for
`PACK`, either the checked-in `practice/` directory or the generated
`build/mr-robot/original/` directory. Keep `pack.act` out of the directory
containing `main.act` because [module lookup](../../../tutorials/MODULES.md#add-shared-module-directories)
searches there first. The default build and CI use the practice room.

Use small records, byte enums, `CASE`, local `LET` bindings and `SYS` block
operations. The [grid experiment](../../../benchmarks/6502-mr-robot-feasibility/grid.act)
shows how to combine a two-dimensional array with named cell kinds.
Keep the arrays in their owning modules. Only `MAIN` coordinates `PLAY` and
`MACHINE`. A separate test entry point can run the same rules without video.
Room numbers select data. Never branch on them to make a route work.

## First playable room

### 1. Load an independently authored practice room

Start with `PACK`, `ROOM` and a minimal `MAIN` that reports load status,
start and remaining pickups. Author a small route with two platforms, a
ladder, pickups and room to jump. Register the executable and its dependencies
in the [sample catalog](../../../../tests/sample_build_matrix.rs) as they appear.
Set `mir6502_only_reason` to explain the target and use the standalone
runtime with the practice module path. Document the default build in the
sample README.

Adapt [decode.act](../../../benchmarks/6502-mr-robot-feasibility/decode.act) to read
between adjacent checked offsets. Remove the probe's fixed addresses and
512-byte staging buffer. Bound each read and expansion, require exactly
800 cells and a final terminator, and validate codes before conversion to
the cell enum. A run adds its count to the first cell, with zero meaning
256 additional copies. Keep unpacking separate from consuming markers so
a test can inspect both stages.

Scan from bottom right with signed counters. Track start presence explicitly,
append enemy and transporter positions in scan order, remove actor markers
and count only `$12`. Reject missing starts, excess slots and malformed
records with the room and input position. Keep play stopped on failure.

**Check** the practice room in the VM, including a second load after a
mutation. Use small synthetic packs for multiple starts, origin starts,
bad offsets, short and long output, missing counts, missing or early
terminators, trailing data and unknown codes. Test the zero extra count
and `$10` conversion at the unpacking boundary as in the probe. Check
buffer guards on success and failure.

### 2. Compare the production loader with all 22 Atari rooms

Add a local pack generator under `tools/mr-robot/`. Share the verified
Micro-DOS reader and relocation logic with the
[audit](../../../benchmarks/6502-mr-robot-feasibility/audit.py). Check the program
digest before executing the relocation routine. Read 23 offsets at `$6800`
relative to `$6832`, starting at zero and increasing to 5,577. Exclude the
two presentation records. Emit the module only after validation succeeds.
An explicit disk error must stop the build even if an old pack exists.
Keep the disk, original program, generated pack and derived images out of Git.

Run the production loader in a test build. Compare all 17,600 expanded
cells with the original at `$9C23`, then compare terrain, effective starts,
ordered slots and counts at `$7F7C`. Resolve the test program's symbols from
its listing. Retain the original probe as an independent regression check.

**Check** all 33 codes and the [room inventory](../../../benchmarks/6502-mr-robot-feasibility/rooms.csv),
including three player markers in room 14 and starts at `(0, 0)` in rooms
14 and 18. Test a bad sector chain and an unknown revision.
Verify that switching builds changes the room count from one to 22 and back.

### 3. Replay walking, jumping, climbing and falling

Add `PLAY` and a headless driver. Make `PlayTick` take a sampled input record
and return an outcome. Track press edges, movement state, direction, jump
phase and last supported height separately. Use integer phase displacements,
signed offsets and checked queries into `cells(row,column)`. Begin at
`(4 × column, 8 × (row + 1))`. Test aligned contact before displacement.
Collect once, change the cell, credit the score and decrement the count
together. End the room immediately when the count reaches zero.

Extend the local reference harness to reproduce the
[two room 1 traces](../../../MR_ROBOT_DESIGN.md#evidence-for-accepting-the-design).
Record controls, prior display contacts and the random bytes consumed in
order. Compare position, movement phase and remaining pickups after each
tick. Report the first differing field, tick and inputs. Add focused
traces for ladder entry and exit, reversing, held fire, a ledge, a
dangerous fall and movement above the top row.

**Check** both five-point traces. With right held and fire pressed only on
tick 3, the player reaches `(21, 152)` on tick 34 with 109 pickups left.
Tick 35 has the same position and 108 left. Reproduce the ordering on a
synthetic platform in CI.

### 4. Put the player and terrain on screen

Add `MACHINE` and connect the foreground loop. Reserve a fixed ANTIC 4
playfield, status strip, character set and aligned player/missile area.
Start with newly drawn glyphs and two hardware players for the robot.
Keep the display origin in `MACHINE`. Blank the display during entry,
draw the full room, clear stale contacts and start the frame clock.
Read the joystick and console once per frame. Pause must freeze the tick,
timers and enemy cursor without creating a fresh fire press on resume.

Keep the first and last changed column per row. Restore changed terrain
from the grid and update the status strip. Add a launcher using
[actionc-run](../../../ACTIONC_RUN.md) with the selected pack. Document controls,
the PAL emulator configuration and how to build with the local disk.

**Check** both link maps for code, data, display, runtime and OS overlap.
The estimated 10,295 bytes for the full pack and main buffers plus 40 bytes
for spans exclude alignment, code and artwork. Walk the practice route on
the emulator. Compare changed cells with a full redraw after collection,
pause and entry.

### 5. Resolve enemies, protection and session changes

Trace enemy decisions, shield duration, contact priority, scoring, energy
loss and retry in the original before fixing constants. Follow the
[tick order](../../../MR_ROBOT_DESIGN.md#one-tick-of-play). Initialize the cursor
from the enemy count and increment modulo four before each visit, including
empty slots. Preserve slot identity after defeat. Feed enemy decisions from
a replayable source separate from cosmetic effects.

Resolve the previous display's contact bits against the corresponding
slots. Test shield expiry and collection on a contact tick. Implement the
sound switch, death, retry, completion, game over and fresh start.
Keep lives and score in the session. Reload the packed record on retry,
reset room state and discard pending display changes. Wrap after the final
room. If a route reaches an unfinished rule, report the cell and contact
position in the test driver instead of treating it as empty space.

**Check** the first four visits in every room. Expect `1, 2, 3, 0` in
room 1 and `2, 3, 0, 1` in room 14. Inject contact masks in the VM to
exercise protected and unprotected hits, an inactive slot, simultaneous
events and retry. Compare score, lives, energy and restored terrain.

### 6. Finish room 1 and measure the frame

Give each enemy six private glyphs for its 3 × 2 footprint and one missile
for contacts. Mark both old and new spans, restore terrain, then recompose
all intersecting enemies in stable slot order. Clip writes to the changed
area and screen. Use the other two players for the shield. Read contact
latches before clearing them. Add short sound effects and honor the switch.

**Check** screen codes and visible glyph bytes against a full redraw for
overlaps, an enemy crossing a pickup, disappearance and edge clipping.
Verify missile alignment and one-frame contact timing on a PAL emulator
with DMA enabled. Record a normal room 1 completion and a death followed by
a successful retry. Replay them with all four enemies active at entry.

Measure the busiest frame including sampling, simulation, rendering and
sound. Record missed frames separately from room setup. If play misses
the one-tick-per-frame target, locate the expensive procedure, reduce its
work in Action! and remeasure. Consider a small assembly helper only for a
remaining measured bottleneck, with the same replay and display checks.

## Remaining mechanics

For each slice, first capture the relevant Atari interaction, then implement
the rule in `PLAY`, terrain mutations in `ROOM` and presentation in `MACHINE`.
Add a synthetic VM case and replay a real route as soon as its rules are
available. Use the following rooms to isolate failures.

### 7. Moving surfaces and poles

Implement treadmill direction and ends, escalator motion and pole sliding.
Rooms 2 and 3 isolate treadmills and escalators respectively. Check pole
exit in room 16 and direction changes at treadmill ends in room 21.

### 8. Bombs

Leave dormant bombs in terrain. On ignition try the next of 16 circular
timer slots and defer if busy. Trace detonation, support loss and damage
while crossing the bombs in room 4. Exercise timer wrap, a busy next slot
with another free, simultaneous explosions and retry. Room 17 must handle
149 bomb cells while tracking only five required pickups.

### 9. Trampolines and extra lives

Trace launch phase, landing and spring animation in room 5, which has no
enemies. Check repeated launches and extra-life collection in room 8.
Verify that taking a life or an energizer leaves the completion counter
unchanged. Room 13 must finish after 114 required pickups regardless of
its 195 energizers.

### 10. Transporters

Start the cursor at zero, advance modulo four, skip the entrance and retain
the selection. Arrive at `(4 × column, 8 × row)`. Trace input and timers
during transport. Compare all 64 entrance and cursor combinations in rooms
6, 7, 9 and 11 with the original selector at `$8B0A`. Repeat trips without
resetting the cursor and check the first tick after arrival.

### 11. Magnets

Keep `$20`–`$27` distinct. Trace both directions, contact on each part
of the 2 × 2 shapes, release and interaction with other movement. Advance
active effects before player motion. Compare rooms 10 and 22. Resolve
ambiguous cells against the supplied program before merging behavior.
Check simultaneous magnetic, surface and bomb effects in room 22.

## 12. Qualify the 22-room build

Record a successful input sequence from normal entry for **every** room.
Keep initial session state and decision inputs with each replay. Compare
the same route in the original and the Action! build under controlled
inputs. Separately, complete rooms in the emulator using contacts generated
by the display hardware, with no injected hits or position changes.
Exercise progression through room 22 back to room 1, plus game over and
restart. Investigate the first differing tick of any failed route. A
matching initial grid alone cannot establish playability.

Publish a compact results table alongside the feasibility study. Include
room, completion tick, score and lives, retry result, worst frame and missed
frames. Record build settings, emulator configuration, memory ranges and
the busiest simultaneous effects. Require stable input and one simulation
step per active PAL frame. Keep setup timings separate. Document remaining
discrepancies and keep any unverified room marked open.

## Validation during implementation

- **Ordinary checkout.** Run `cargo test --locked --test sample_build_matrix`
  with the `sample_catalog` and `advertised_mir6502` filters in separate
  runs. Add `tools/vm-runtime-tests/tests/mr_robot.rs` following the
  [ReAction VM tests](../../../../tools/vm-runtime-tests/tests/reaction.rs).
  Run the `mr_robot` target with the practice pack and synthetic inputs.
  Batch cases per compiled image.
  Exercise LF and CRLF through any new host text parsing path. Preserve
  binary inputs byte for byte.
- **Local disk.** Give the generator a check mode. Run it with the supplied
  image, the original audit, production loader comparison and affected
  replays. Keep extracted data and detailed traces under `build/`. CI
  must run without the image, a local disk path or downloaded game data.
- **Atari emulator.** Check both builds after display changes. Use a full
  PAL machine for DMA, collision alignment and frame measurements. VM
  cycle counts are useful for comparing procedures in isolation.
