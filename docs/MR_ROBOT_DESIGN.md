# Mr. Robot in modern Action!

Implemented design · 2 January 2027 · Atari XL/XE, 64 KB, PAL · Standalone MIR6502

**Use the original 22 packed rooms and write the rules in readable Action!**
One room grid stores terrain and pickups. The game advances
one tick at a time from explicit inputs. The Atari display can be rebuilt
from the grid and the actors at any point.

The [feasibility study](benchmarks/6502-mr-robot-feasibility/README.md)
verified all 17,600 decoded cells, initial actor positions, transporter
order and pickup counts against the supplied Micro-DOS edition. The design
targets the same playable routes, timing and consequences of player input.
The [gameplay results](benchmarks/6502-mr-robot-feasibility/RESULTS.md)
document all 22 completions, timing and known differences. The construction
set, other disk editions, music and high-score persistence
are outside the initial scope.

## What a reader should see

Start at `Main` and follow `PlayRoom` into `PLAY.PlayTick`. In `AdvanceRobot`,
open the movement procedure for the state of interest. Use [named modules](tutorials/MODULES.md) under
[the sample directory](../samples/mr-robot/README.md). Each row describes who can
change a piece of state.

| Module | Responsibility |
|---|---|
| `PACK` | Read-only offsets and compressed bytes for the selected room set. |
| `ROOM` | Decode a room, index its markers, own the terrain grid, update pickups and record changed cells. |
| `PLAY` | Own the session, actors and timers. Remember the last transporter pad. Apply one tick of rules and return the outcome. |
| `ARTWORK` | Supply the selected graphics, animate tiles, draw the player and shield and select enemy masks. |
| `MACHINE` | Sample Atari input and collision registers, pace frames and compose the playfield, enemies and status strip. |
| [`AUDIO`](../samples/mr-robot/audio.act) | Own the four POKEY channels, effect priorities and timing. |
| `MAIN` | Run the room selector, schedule drawing and sound, enter rooms and handle pause, retry, completion and game over. |

`ROOM` reads `PACK`. `PLAY` uses `ROOM`. `MACHINE` reads their public state.
Only `MAIN` calls both the simulation and the hardware layer. A test driver
can replace `MAIN` and supply inputs to `PLAY` without initializing video.
Keep the large arrays in their owning modules and pass small records or
indices. A player, four enemy slots and a few timers need no general entity
system.

Prefer records with named fields, byte-backed enums, small `CASE` statements
and local `LET` bindings. The [grid experiment](benchmarks/6502-mr-robot-feasibility/grid.act)
produced the same executable with numeric alternatives to the enums and
branches. Start with ordinary Action! and `SYS` block operations. If a
measured display deadline is missed, optimize the responsible routine and
keep its caller readable.

## From disk to room

The [launcher](../samples/mr-robot/run.sh) defaults to the 22 rooms and
artwork from the [supplied disk](../corpora/mr-robot/atr). The disk-free
sample build and `--practice` use a small, independently authored room
through the same `PACK` interface. Use the [audited disk reader](benchmarks/6502-mr-robot-feasibility/audit.py)
on the host, verify the program revision, and keep generated data and
executables under `build/`. A disk that fails validation must produce a
diagnostic identifying the problem. Never silently substitute the practice room.

The pack declares a constant room count, one more `CARD` offset than rooms, and the
original compressed records. Offsets are relative to the first record.
Display room numbers starting at one and index the pack starting at zero.
For the supplied disk, the first 23 offsets delimit 5,577 bytes. The two
presentation screens following them stay outside the pack. The graphics
extractor reads the title and ending separately. The Atari needs no disk
driver or filesystem knowledge during play.

### Choosing a starting room

`MAIN.ChooseRoom` opens at room 1 and wraps at `PACK.RoomCount`. A horizontal
joystick movement steps once, then repeats after a delay. Each SELECT press
advances one room. Fire or START confirms the number. Wait for release
before entering the game so the start press cannot trigger a jump.
Single-room packs show the practice prompt without a selector.

The supplied Micro-DOS program starts its built-in game in room 1. This
version offers all 22 starting rooms with either set of graphics. The title
robot moves independently of `PLAY`. Choosing a room starts a fresh session.
After game over, the title returns with room 1 selected.

### Entering a room

1. Stop play and select the half-open byte range between adjacent offsets.
   Validate the range. Adapt the [Action! decoder](benchmarks/6502-mr-robot-feasibility/decode.act)
   to read directly from that range. Its fixed addresses belong to the test
   harness. Require exactly 800 cells and a terminator at the end of the range.
2. Translate the external codes into a 20 × 40 array of named cell kinds.
   The screen buffer can hold the raw expansion while the display is blank.
   Validate before casting. Preserve distinct platform ends, ladder halves
   and compound shapes. An unknown code or malformed run stops room entry
   with the room number and input position. No tick sees a partial room.
3. Scan rows 19 down to 0, each from column 39 down to 0. Append enemies
   and transporters in that order. Each player marker replaces the previous
   start. Remove every player and enemy marker from the grid. Transporters
   stay. Count only required pickups. Use signed loop counters for this scan.
4. Initialize actors and timers, clear stale hardware contacts and draw
   the complete room. A retry decodes the original record again. The session
   owns lives and score across retries. A fresh game starts in the chosen room.
   Completing the last room wraps to the first, as in the supplied edition.

`ROOM.Load` returns a `Status`. A missing start or too many markers is a
problem with the expanded grid. For `.NoStart` and `.TooMany`, display the
room and error code alone. For a decoding error, include the byte offset
from `ROOM.position`.

Use an explicit flag for a missing start. Room 14 has three markers and the
last one encountered is (0, 0). Room 18 also starts at (0, 0). Both cases
follow the same rule. A room number selects data and has no role in movement
or collision decisions.

## One tick of play

Target one simulation tick per PAL frame during normal play. The foreground
loop owns state changes. A paused game freezes the simulation, including
timers and the next enemy slot. In `Walk`, check `fireHeld` before updating
it. That way `firePressed` starts a jump only on a fresh press.

The order below follows the main loop at `$7F7C` in the supplied program.
Each step has a short, named procedure. Return a terminal outcome as soon as
a transition ends play in the current room.

1. Sample joystick direction, fire and console controls once. Capture the
   preceding display's missile-to-player contacts before clearing the latches.
   Preserve the slot identity of those contacts until they are resolved.
2. Advance the tick counter and visit the next enemy slot, including empty
   slots. Advance active magnetic effects.
3. Check the player's contact point at the current position when aligned
   with a cell row. Dispatch by movement state, then apply displacement.
   A change in the player's displayed position does not itself collect a cell.
4. Advance the shield, active bombs and trampoline animation. Resolve enemy
   contacts, update the score and apply the periodic energy change. During
   teleportation and death, use explicit states to control which timers advance.
5. While play continues, call `AUDIO.Update()` once before `MACHINE.Paint()`.
   The mixer reads the actor state and the events for this tick. Repeated
   redraws leave sound alone. Pause mutes every channel and freezes the
   effects. Room changes, retry, game over and sound off clear them.

`PlayTick` returns `.Running`, `.Cleared` or `.Died(cause)`. The cause records
which rule ended play even when the tick ends before a terrain check.
`PlayRoom` plays a rising tone for `.Died(.Blast)`. An enemy collision, a long
fall and energy depletion lead straight to the same loss of a life.

After the last light, `MAIN` schedules a pulse every other frame while
`PLAY.AwardBonus()` converts one energy unit into 100 points.

On the last death, replace the room and sprites with **THE END** and show
the final score below it. `MAIN` gives the unlit bombs, burning fuses and
explosions 75 frames each. It passes the same tile and frame within that
stage to `MACHINE` and `AUDIO`, so muting sound leaves the picture moving.
Return directly to the title after the blast. A fresh fire press skips
the sequence. Wait for held fire or START to be released on the title
before accepting another start.

Initialize `enemySlot` to the number of enemies. Increment it modulo
four **before** each visit. The first four visits are 1, 2, 3, 0 in room 1
and 2, 3, 0, 1 in room 14. The sole enemy in room 14 occupies slot 0 and
gets its first update on tick 3. The original slot order was
checked over the first four ticks in all 22 rooms.

Keep controls and contact bits in a small input record. Supply any random
choices used by enemy movement through a replayable source. A cosmetic
palette change must not consume the next enemy decision. A test can replay
an input sequence and compare the state at the end of each tick.

### Movement and interaction rules

Store positions in playfield units. One cell spans four horizontal color
clocks and eight scanlines. Use signed arithmetic for offsets near an edge.
Write grid indices as `cells(row,column)` and report coordinates as
`(column,row)`. A checked query handles points outside the grid before
indexing. Keep the decision to fall, stop or lose a life in the movement
rule. This matters when an actor extends above the first row.

Use the `Motion` variant for walking, jumping, falling, climbing, sliding,
teleporting and riding an elevator. Only `Jumping(phase)` has a jump phase.
Phase zero still means the robot is airborne until it lands. Only
`Teleporting(ticksLeft)` has a countdown. Keep the last destination for
the next trip.

`input.stick` holds the current joystick reading. At takeoff or on a
rebound, the robot copies it into `robot.moveDir`. Moving the stick
mid-jump leaves that direction unchanged. `robot.facing` remembers the
last horizontal direction even when the robot stops.

Screen Y increases downward, so a higher point has a smaller Y.
On landing, `robot.y - robot.peakY` gives the fall distance in scanlines.
The shield and magnet timers can span several movement states.

Model the jump with integer displacements indexed by phase.
Let surface rules handle treadmill direction, elevator motion, ladder
alignment and trampoline launches. Keep the display origin consistent
between `MACHINE` and the selected `ARTWORK` implementation.

| Rule | State and invariant |
|---|---|
| Start and arrival | The player's contact point starts at `(4 × column, 8 × (row + 1))`. Arrival on a transporter uses `(4 × column, 8 × row)`. |
| Elevator | On `Cell.Escalator`, `Walk` calls `RideElevator` and the robot enters `Motion.RidingElevator`. The elevator lifts the robot one scanline every fourth tick. At the next row boundary, the tile underfoot determines whether the ride continues. |
| Pickup | Change a required pickup to spent terrain, credit it once and decrement the remaining count together. Reaching zero completes the room. Energizers, lives and bombs are independent. |
| Transporter | Set `lastPad` to zero on room entry. Teleporting requires four pads. Advance modulo four, skip the entrance and save the selected pad in `lastPad` for the next trip. |
| Bomb | Keep dormant bombs in the grid. Track only ignited bombs in 16 timer slots. The original tries the next circular slot and defers ignition if that slot is busy. |
| Trampoline | A jump landing bends the center of the struck mat for eight ticks, including the flat first and last frames. A long fall relaunches the robot without bending the mat. Keep the collision grid and shared font unchanged. |
| Enemy | Preserve slot numbers across the room. A defeated enemy leaves an inactive slot. Keep its rendering and collision data out of terrain. |

## Rendering on a stock Atari

Use a fixed ANTIC mode 4 playfield and a separate status strip. Draw the
player with two hardware players and reserve the other pair for the shield.
The original uses a missile for each enemy's contact test. Keep that small
hardware interface behind `MACHINE` so replay tests can inject the same bits.

`MACHINE` passes the completed display list to `ARTWORK.Setup` while the
screen is blank. The Atari artwork requests an interrupt on the preceding
row whenever the next row changes color. Vertical blank restores the top
color every frame. Keep the table and flag selection in Action! and limit
assembly to the interrupt handler. It must preserve the interrupted
registers and leave the program's zero page untouched.

The enemies themselves use character graphics. Reserve six glyphs per
enemy for its 3 × 2 footprint. When an enemy moves, restore the old cells
from the logical grid, combine its shape with the current background and
place the resulting glyph codes on the display. Clip at screen boundaries.
Only the selected enemy advances, but restoring its old cells can uncover
another enemy.

For each row, track the first and last column needing a redraw. A pickup,
explosion or moving enemy marks its affected span. Restore these spans in
working memory, then draw intersecting actors in slot order. Clip each write
to the changed cells. An overlapping enemy reads the earlier slot's staged
glyph. A full redraw of the same state is the reference for overlap tests.

Keep both the live character codes and the enemy glyphs stable while ANTIC
scans the playfield. Once scanline 199 has passed, copy the changed slots
and spans for the next display. Check the visible rows during scanout as
well as the finished frame. The player and missile registers still follow
the current simulation tick so that GTIA tests the same positions as before.

The [memory estimate](benchmarks/6502-mr-robot-feasibility/README.md#display-and-memory)
accounts for 10,295 bytes for room offsets and records, terrain, screen,
active character set and player/missile allocation. The four sets of six
glyphs fit inside the active character set. The compositor uses 192 bytes
for staged enemy glyphs at `$9940–$99FF` and an 800-byte working playfield
at `$9C00–$9F1F`. Only changed spans need to be initialized on each tick.
Check the actual link map for alignment, row tables, artwork, status, code,
runtime and OS reservations. The longest measured decode took 107,820 CPU
cycles. Keep it between rooms and measure gameplay separately with DMA on.

## Evidence for accepting the design

**Room 1 exposes a timing error that a screenshot would miss.** In two
isolated runs of the supplied 6502 code, hold right from the first tick.
In the second run press fire only on tick 3. The starting pickup count is
110. The table gives the contact point and remaining count after each tick.

| Tick | Walk right | Walk right and jump |
|---:|---|---|
| 1 | (4, 152), 109 | (4, 152), 109 |
| 9 | (8, 152), 108 | (8, 142), 109 |
| 19 | (13, 152), 107 | (13, 130), 109 |
| 34 | (21, 152), 105 | (21, 152), 109 |
| 35 | (21, 152), 105 | (21, 152), 108 |

The jump reaches floor height on tick 34. Collection follows on tick 35.
Use these as the first movement checkpoints. The reference starts at
`$8016` after relocation, advances the clock waits, holds random input
and collision reads at zero, and samples each return to `$7F7C`. The table
uses `$AB − 44`, `$AC − 72` and `$5412`. This is a CPU trace with controlled
inputs. Hardware timing and collision alignment need a full Atari emulator.

| Check | Evidence required |
|---|---|
| Room setup | Match all cells, starts, ordered enemy slots, pickup counts and 64 transporter selections in the [audit](benchmarks/6502-mr-robot-feasibility/audit.py). Compare the production loader too. |
| Movement | Compare input traces at ladder ends, falls, moving surfaces, bounce and teleportation. Confirm magnetic contact behavior in rooms 10 and 22 before combining any of their cell kinds. |
| Changes during play | Test simultaneous effects, a busy bomb slot, overlapping enemies, death and retry. Check the displayed cells against a full redraw. |
| Playability | Complete each of the 22 rooms from normal entry with recorded input. Track the first divergent tick when a route fails. |
| Timing | Measure the busiest update including video and audio on PAL. Record missed frames and verify that movement and input cadence remain stable. |

The [implementation plan](archive/implementation-plans/general/MR_ROBOT_IMPLEMENTATION_PLAN.md) starts with
room 1 and adds the remaining mechanics in testable slices. The measured
[PAL run](benchmarks/6502-mr-robot-feasibility/pal.csv) met the frame
target using Action! and the standard runtime.
