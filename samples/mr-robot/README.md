# Mr. Robot for the Atari XL/XE

This standalone MIR6502 sample starts with a practice room. From the
repository root, build it with

```sh
cargo build --release --locked --bin actionc
mkdir -p build/mr-robot
target/release/actionc --mode mir6502 --runtime standalone \
  --module-path samples/mr-robot/practice -o build/mr-robot/game.xex \
  samples/mr-robot/main.act
```

[ROOM](room.act) expands one bounded record, then scans the 20 × 40 cells
from bottom right to assign actor slots. [PACK](practice/pack.act) is the
only module that depends on the selected set of rooms. See the
[design](../../docs/MR_ROBOT_DESIGN.md) and
[implementation plan](../../docs/MR_ROBOT_IMPLEMENTATION_PLAN.md).

Run the disk-independent checks with

```sh
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test mr_robot
```

## Local Atari rooms

Use Python 3 with py65 installed. Set `DISK` to the supplied headerless
Micro-DOS disk image. The generator verifies MRROBOT.COM before running
its relocation routine. Keep this image and all derived builds local.

```sh
python3 tools/mr-robot/pack.py "$DISK" &&
python3 tools/mr-robot/pack.py --check "$DISK" &&
python3 tools/mr-robot/check.py "$DISK"
```

For the 22-room build replace the practice module path with
`build/mr-robot/original`. Use only one pack path. The comparison runs
the game modules in a separate test driver and checks them against the
original program. See the [earlier decoder measurements](../../docs/benchmarks/6502-mr-robot-feasibility/README.md)
for the supported revision and disk layout.

## Playing

Run `./samples/mr-robot/run.sh` for the practice room. To play the supplied
rooms, run `./samples/mr-robot/run.sh "$DISK"` with py65 installed. Set
`PYTHON` to an interpreter path if using a separate virtual environment.
Use a PAL XL/XE with 64 KB and BASIC disabled. Use joystick 1, fire to
jump and SELECT to pause or resume. Clear the lower walkway, return to
the ladder, climb and sweep the upper walkway.

[Main](main.act) coordinates [PlayTick](play.act) and [the display](machine.act).
`STEP` is a language keyword. The display occupies `$A000–$AFFF`, including
the private character set and the single-line player/missile area. The
remaining grid stays in ordinary program data.

To run the Atari800 practice replay, add `--listing build/mr-robot/game.asm`
to the default build and run `python3 tools/mr-robot/pal.py`. The monitor
supplies only joystick and trigger samples at the return from input sampling.
