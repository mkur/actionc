# Mr. Robot

Guide the robot across platforms, climb ladders and step on every light
before your energy runs out. This Action! version includes **all 22 original
Atari rooms**, the Datamost artwork and POKEY sound effects.

**[Download XEX](https://github.com/mkur/actionc/releases/download/nightly/mr-robot.xex)** · [Source code](main.act) · [Build and run](#build-and-test)

![Room 1 with the robot on the bottom platform and 104 lights left](../../docs/images/mr-robot.png)

## Start playing

1. Set up a **64 KB PAL Atari XL/XE** with BASIC disabled. In an
   [emulator](../../docs/ACTIONC_RUN.md), map your controls to joystick port 1.
2. Load `mr-robot.xex`. The download includes the rooms and graphics.
3. Leave the selector on room 1 and press and release **Fire** or **START**.
   To try room 22 instead, move the stick left once from room 1.

Walk right along the bottom platform. Each light you touch goes out,
the **LIGHTS** counter drops and you earn 10 points. Jump over gaps and
avoid the moving enemies. Pick up an energizer to defeat them while
your shield lasts.

| Control | On the title screen | In a room |
|---|---|---|
| Left / right | Choose a room | Walk |
| Up / down | — | Climb a ladder |
| Fire | Start the selected room | Jump or activate a transporter |
| SELECT | Advance one room | Pause or resume |

**L** shows spare lives and **E** shows energy. Each unit of energy left
when you clear a room earns 100 bonus points. Losing a life resets the
room. Finish room 22 and you’re back in room 1. After your last life,
press **Fire** to skip the ending or wait for the title screen to return.

## Read the code

Start with the lights. In [play.act](play.act), find `Contact` and look
for `Cell.Light`. Three lines change the tile, count down the lights
and add points.

```action
Change(row,col,.Spent)
remaining==-1
Credit(10)
```

The [update](../../manual/chapters/07-control.md#updating-a-value)
`remaining==-1` subtracts one from `remaining`. Try changing `Credit(10)`
to `Credit(20)` and running the [practice room](#try-the-practice-room).
After six lights, the score should read 120 instead of 60.

For the whole game loop, follow `PlayRoom` in [main.act](main.act).
It reads the joystick, calls `PlayTick` in [play.act](play.act) and
decides whether to draw another frame, restart the room or move on.
[machine.act](machine.act) draws the screen, [audio.act](audio.act) plays
the sounds and [room.act](room.act) unpacks the next room.

## Build and test

Get the [actionc sources](https://github.com/mkur/actionc) with **Code → Download ZIP**
and extract them. Run the commands below in the folder that contains `samples`.
For compiler work, see the [XEX builds and replay tests](DEVELOPMENT.md#build-and-test).

### Try the practice room

With [actionc-run](../../docs/ACTIONC_RUN.md) on your path and Atari800
or Altirra installed, you can test changes in one small room with sample
graphics. The [nightly package](../../README.md#download) includes `actionc-run`.

```sh
actionc-run --module-path samples/mr-robot/practice samples/mr-robot/main.act
```

Clear the lower walkway, head back to the ladder and climb to the upper
walkway. Turn left to collect the remaining lights.

### Play the 22 Atari rooms

The [launcher](run.sh) builds the full game from source and opens it in
your emulator. It uses Bash, [Rust and Cargo](../../docs/DEVELOPMENT.md)
and Python 3.10 or later. Run the first two commands once to install the
tool that reads the [included Atari disk image](../../corpora/mr-robot/atr).
After that, just run the last command.

```sh
python3 -m venv build/mr-robot/.venv
build/mr-robot/.venv/bin/python -m pip install py65==1.2.0
./samples/mr-robot/run.sh
```

Use `./samples/mr-robot/run.sh --practice` to start the practice room
with the same launcher. The [development notes](DEVELOPMENT.md) explain
the graphics options, movement rules and sound effects.
