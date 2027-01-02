# Mr. Robot for the Atari XL/XE

Use a 64 KB PAL XL/XE with BASIC disabled and an emulator supported by
[actionc-run](../../docs/ACTIONC_RUN.md). The launcher defaults to all
22 rooms with the original Atari artwork and display list interrupts
(DLIs) for the playfield colors.

On the title screen, move joystick 1 **left or right** to choose any of
the 22 rooms. Hold the stick to scroll, or tap SELECT to advance one room.
The list wraps in both directions. Press and release **fire or START** to
play. Practice mode has one room and goes straight to the start prompt.

During play, use the joystick to move and climb. Press fire to jump or
activate a transporter. Press SELECT to pause or resume. On the practice
route, clear the lower walkway, return to the ladder, climb and sweep the
upper walkway.

After the last life, bombs spell **THE END** above your final score.
The game returns to the title automatically after the explosion.
Press **fire** to skip the animation. Release it and press again to play.

Clear all the lights before energy runs out. The status strip shows the
room, remaining lights, score, spare lives (L) and energy (E). Energizers
let you defeat enemies. They and extra lives are optional. A lost life
restores the room. Clearing the last room returns to the first.

All three builds play the Atari sound effects using the four POKEY channels.
Listen for the changing footstep pitch, ladder clicks and the sweep as the
robot jumps. Ordinary lights are silent. The sound switch toggles all
effects. At room completion each remaining energy unit earns 100 points
and sounds one pulse.

## Play the 22 Atari rooms

The launcher reads the Datamost image in [corpora](../../corpora/mr-robot/atr).
From the repository root, set up Python 3.10 or later once with the first
two commands. Use the last command to play.

```sh
python3 -m venv build/mr-robot/.venv
build/mr-robot/.venv/bin/python -m pip install py65==1.2.0
./samples/mr-robot/run.sh
```

The launcher also accepts `PYTHON` for an existing interpreter with py65.
To use a different copy of the [supported Micro-DOS image](../../docs/benchmarks/6502-mr-robot-feasibility/README.md),
set `DISK` to its path.

| Command | Rooms | Graphics |
|---|---|---|
| `./samples/mr-robot/run.sh` | 22 | Datamost with DLI colors |
| `./samples/mr-robot/run.sh "$DISK"` | 22 | Datamost with DLI colors |
| `./samples/mr-robot/run.sh --sample-graphics` | 22 | Sample |
| `./samples/mr-robot/run.sh --practice` | Practice | Sample |

`--original-graphics` remains an alias for the default. Both artwork
options accept a disk path. Practice mode needs no Python or disk image.

The launcher checks the game digest and runs its relocation code in py65.
It generates the room pack and, when selected, the [graphics module and previews](../../tools/mr-robot/README.md)
under `build/mr-robot/`. An invalid image stops the launch.

The original graphics option uses the extracted tiles, animation frames,
letters, digits, enemies, robot poses and shield. The robot's feet meet
the platform and the shield sparkles even when the robot stands still.
It flashes as protection runs out. The 20 playfield rows use 16 color
changes per frame. One more interrupt gives the single-line status strip
white text on a black background. GTIA detects hits against the player
pixels. The taller robot can hit enemies that the smaller sprite clears.

## Read the code

[ChooseRoom](main.act) runs the selector while [MACHINE](machine.act)
draws the title and moves the robot along the belt. The Atari build uses
the logo from the supplied disk. The sample build draws its own letters.

Start in [PlayRoom](main.act). Each frame it samples the controls and,
unless paused, calls [PLAY.PlayTick](play.act). Read the four patterns in
order. `.Running` updates [sound](audio.act) and [paints the frame](machine.act).
`.Cleared` ends the room. `.Died(.Blast)` plays the explosion before the
player loses a life. `.Died(_)` handles every other cause of death.

Inside `PlayTick`, follow `AdvanceRobot` to see how movement works.
The guard on `.Climbing` keeps the robot moving between rows. At the next
row, `Walk` checks the floor and reads the stick again. The `Motion` variant
carries a phase while jumping and a countdown while teleporting.
Follow `.Teleporting(ticksLeft)` into `Teleport`.
The countdown starts at 116. With 60 ticks left, the robot moves
to the next pad. The sound and color routines read the same countdown.
`lastPad` remembers the destination for the next trip.

`STEP` is a language keyword. [ROOM](room.act)
expands a bounded record, then scans the 20 × 40 cells from bottom right
to assign slots. The module paths select [PACK](practice/pack.act) for
room data and either the [sample](practice/artwork.act) or
[Atari](atari/artwork.act) implementation of `ARTWORK`.
The game uses Action! records, enums, named procedures and SYS block
operations. The only assembly is the Atari artwork's 31-byte `RowDli`
handler. Action! builds the color table and selects the interrupt rows.

See the [design](../../docs/MR_ROBOT_DESIGN.md), [plan](../../docs/archive/implementation-plans/general/MR_ROBOT_IMPLEMENTATION_PLAN.md)
and [measurements and differences](../../docs/benchmarks/6502-mr-robot-feasibility/RESULTS.md).

## Build and test

The ordinary checkout needs no disk or Python for this build or VM test.

```sh
cargo build --release --locked --bin actionc
out=build/mr-robot
mkdir -p "$out"
target/release/actionc --mode mir6502 --runtime standalone \
  --module-path samples/mr-robot/practice --listing "$out/game.asm" \
  -o "$out/game.xex" samples/mr-robot/main.act
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test mr_robot
```

The [compiler assessment](../../docs/benchmarks/6502-mr-robot-codegen/README.md)
measures executable size and CPU cycles with zero and four enemies.
Add `practice_frame_cost -- --nocapture` to the VM test command to see
costs by routine.

For the full comparison, put the generated room pack first in the module
search order. The practice directory supplies the sample artwork.

```sh
py="$out/.venv/bin/python"
"$py" tools/mr-robot/pack.py "$DISK" &&
"$py" tools/mr-robot/pack.py --check "$DISK" &&
target/release/actionc --mode mir6502 --runtime standalone \
  --module-path "$out/original" --module-path samples/mr-robot/practice \
  --listing "$out/original.asm" \
  -o "$out/original.xex" samples/mr-robot/main.act &&
"$py" tools/mr-robot/check.py "$DISK" --routes
```

The [comparison](../../tools/mr-robot/check.py) runs the production loader,
movement rules and sound effects against the Atari program. The replay
checks each active channel's frequency and control byte on running ticks,
including all 116 frames of each trip through a transporter. Omit `--routes`
to run the room, transporter and short movement checks alone. For full-machine
checks, install Atari800 with its text monitor and SDL dummy video driver.
Run on a POSIX host with the XEX files and matching listings from above.

```sh
"$py" tools/mr-robot/pal.py --original
"$py" tools/mr-robot/pal.py --progression > "$out/progress.csv"
```

The first command tests practice, room selection, rendering, pause, live
death and retry, game over and restart. Without `--original` it only needs the practice
build. The second runs a continuous 22-room session. The monitor supplies
controls and a deterministic decision byte at the return from input
sampling. GTIA supplies the collisions. The synthetic overlap test runs
separately.

For the extracted artwork, the launcher uses `-O3` to fit the additional
animation and enemy compositing into the PAL frame. To build and test this
version separately, use the same shell and generated room pack.

```sh
"$py" tools/mr-robot/graphics.py "$DISK" &&
"$py" tools/mr-robot/graphics.py --check "$DISK" &&
target/release/actionc --mode mir6502 --runtime standalone -O3 \
  --module-path "$out/original" --module-path samples/mr-robot/atari \
  --module-path "$out/graphics" --listing "$out/atari.asm" \
  -o "$out/atari.xex" samples/mr-robot/main.act &&
"$py" tools/mr-robot/pal.py --original-graphics &&
"$py" tools/mr-robot/pal.py --original-graphics --progression > "$out/atari-progress.csv"
```

The first PAL check compares the title logo with the disk image, tests
room selection and starts directly in room 22. After five deaths it checks
the ending against the disk's screen codes and animation frames, then
verifies that the title returns automatically.
Both graphics modes check the first bounce in room 5, where only one of
seven trampolines should flex. The Atari graphics check samples live GTIA
colors on all 20 playfield rows and the status strip, then checks the
palette after vertical blank. It compares video memory with the extracts and
checks the robot's footing, missile alignment and shield animation.
Both 22-room builds also check room 1 during the upper bot's first move.
The monitor stops on scanlines 64, 72 and 199 to catch an erased bot or a
partially updated glyph before the next input sample. The progression
uses [alternate inputs](../../tools/mr-robot/routes/atari) in the
11 rooms where the original player shape changes the route. Both keep
hardware collision detection active.
