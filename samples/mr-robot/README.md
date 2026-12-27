# Mr. Robot for the Atari XL/XE

Use a 64 KB PAL XL/XE with BASIC disabled. From the repository root,
run the practice room with an emulator supported by
[actionc-run](../../docs/ACTIONC_RUN.md).

```sh
./samples/mr-robot/run.sh
```

Use joystick 1 to move and climb. Press fire to jump or activate a
transporter. Press SELECT to pause or resume. After game over, press
and release fire to start again. On the practice route, clear the lower
walkway, return to the ladder, climb and sweep the upper walkway.

Clear all the lights before energy runs out. The status strip shows the
room, remaining lights, score, spare lives (L) and energy (E). Energizers
let you defeat enemies. They and extra lives are optional. A lost life
restores the room. Clearing the last room returns to the first.

## Play the 22 Atari rooms

Set `DISK` to the path of the [supported Micro-DOS image](../../docs/benchmarks/6502-mr-robot-feasibility/README.md).
Use Python 3.10 or later. These commands create the local environment once
and launch the game.

```sh
python3 -m venv build/mr-robot/.venv
build/mr-robot/.venv/bin/python -m pip install py65==1.2.0
./samples/mr-robot/run.sh "$DISK"
```

The launcher also accepts `PYTHON` for an existing interpreter with py65.
It verifies the program digest, runs the relocation code in py65 and
generates `build/mr-robot/original/pack.act`. An invalid disk stops the
launch. The disk, generated module and derived images stay local. Running
the launcher without an argument always selects the practice pack.

## Read the code

Follow one frame through [Main](main.act), [PlayTick](play.act) and
[Paint](machine.act). `STEP` is a language keyword. [ROOM](room.act)
expands a bounded record, then scans the 20 × 40 cells from bottom right
to assign slots. Only [PACK](practice/pack.act) changes between builds.
The game uses Action! records, enums, named procedures and SYS block
operations. It contains no inline assembly.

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

For the full comparison, use the same shell and the environment above.
Supply exactly one PACK directory to the compiler.

```sh
py="$out/.venv/bin/python"
"$py" tools/mr-robot/pack.py "$DISK" &&
"$py" tools/mr-robot/pack.py --check "$DISK" &&
target/release/actionc --mode mir6502 --runtime standalone \
  --module-path "$out/original" --listing "$out/original.asm" \
  -o "$out/original.xex" samples/mr-robot/main.act &&
"$py" tools/mr-robot/check.py "$DISK" --routes
```

The [comparison](../../tools/mr-robot/check.py) runs the production loader
and movement rules against the Atari program. Omit `--routes` to run the
room, transporter and short movement checks alone. For full-machine
checks, install Atari800 with its text monitor and SDL dummy video driver.
Run on a POSIX host with the XEX files and matching listings from above.

```sh
"$py" tools/mr-robot/pal.py --original
"$py" tools/mr-robot/pal.py --progression > "$out/progress.csv"
```

The first command tests practice, rendering, pause, live death and retry,
game over and restart. Without `--original` it only needs the practice
build. The second runs a continuous 22-room session. The monitor supplies
controls and a deterministic decision byte at the return from input
sampling. GTIA supplies the collisions. The synthetic overlap test runs
separately.
