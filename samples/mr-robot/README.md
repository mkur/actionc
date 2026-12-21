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
