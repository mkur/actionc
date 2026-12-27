# Mr. Robot abstraction review

27 December 2026 · [Design](MR_ROBOT_DESIGN.md) · [PAL measurements](benchmarks/6502-mr-robot-feasibility/RESULTS.md)

**Keep the five-module structure and the explicit input to each game tick.**
The strongest boundary is between the simulation and Atari hardware. The
first change worth making is to separate sound from drawing. The rest of
the hardware layer can evolve as a second renderer or audio driver needs it.

## What works today

| Module | Responsibility worth preserving |
| --- | --- |
| [PACK](../samples/mr-robot/practice/pack.act) | Supplies the room count, offsets and compressed bytes. Selecting a different pack at build time leaves the rules unchanged. |
| [ROOM](../samples/mr-robot/room.act) | Validates and expands one room, indexes markers and records changed spans in the terrain grid. |
| [PLAY](../samples/mr-robot/play.act) | Advances actors, timers and scoring from a small input record. Returns a named outcome to the caller. |
| [MACHINE](../samples/mr-robot/machine.act) | Samples controls and collisions, paces frames and presents the current state on Atari hardware. |
| [MAIN](../samples/mr-robot/main.act) | Coordinates room entry, pause, retries, completion and game over. |

A reader can follow a normal frame through `MACHINE.Sample()`,
`PLAY.PlayTick(MACHINE.keys)` and, while play continues, `MACHINE.Paint()`.
The input record includes the random byte and the previous display's collision
bits. A test driver can supply both without starting the display. Preserve the
identity of each enemy slot when interpreting those bits, even when an enemy
moves or disappears during the tick.

The terrain grid remains authoritative. The renderer composes moving enemies
over it and restores affected spans from the grid. This makes an independent
redraw useful as a correctness check. The named `Motion`, `Cell` and `Outcome`
values also make the rules easier to follow without a general entity system.

## Changes worth making

### Give audio one owner

Today `Paint()` invokes `Audio()` and then writes POKEY channel 1 again during
transport. `Show()` also calls `Paint()`, while pause, blanking and game over
silence the channel separately. Tying a music tick to drawing would make an
extra redraw advance playback and a skipped redraw stall it.

Move the effects envelope, transporter override and silence handling into
`AUDIO` first. Keep `PLAY.cue` as the simulation's request. Give music one
explicit update per scheduled tick and define what pause and the sound
toggle do. Preserve the transporter's priority over ordinary effects and
reserve channel 1 if a music driver shares the same POKEY.

### Keep related state changes together

- Let `PLAY.LoseLife()` consume one reserve. Keep the retry or game-over
  decision in `MAIN` and preserve the current last-life behavior.
- Let `ROOM.CollectLight()` change a light to spent terrain, mark the cell
  for redraw and decrement `remaining` exactly once. Keep score in `PLAY`.
- Retain direct reads of public state where they keep rendering cheap.
  Concentrate writes that must preserve an invariant in the owning module.

### Keep the hardware interface small

Keep `MACHINE` as the entry point for the main loop. If the hardware code
grows, group display-list, font and playfield work in `VIDEO`, actor drawing
in `ACTORS`, status formatting in `HUD` and hardware sampling in `INPUT`.
Extract each group when there is a concrete benefit.

The existing pack selection provides a model for choosing implementations
at build time. A VBXE renderer could replace character composition with blits.
It would still need to supply the same collision bits, slot ordering and
sampling time to `PLAY`. Verify those inputs before assuming the two versions
play identically. Fixed slots and direct calls suit this workload. Dynamic
allocation, virtual dispatch and a general event queue would add complexity.

## Open question about fuse timing

On the last tick of a transporter trip, `PlayTick()` calls `Fuses()` before
`Travel()`. When `Travel()` reduces `transit` to zero, control reaches
`Resolve()`, which calls `Fuses()` again. A bomb that is still active can
therefore advance twice in that tick. Whether the original game requires
this behavior remains open.

Add a case to the [VM tests](../tools/vm-runtime-tests/tests/mr_robot.rs)
with an active fuse and one transport tick left. A fuse starting at 22
distinguishes the two outcomes clearly. One decrement leaves it at 21.
Two decrements reach 20, trigger the blast and award 50 points. Compare
the timing with the original before changing the rule.

## Performance checks for future changes

The recorded 22-room PAL replay completed 38,481 play ticks without a
missed gameplay deadline. The busiest measured tick, room 10 at tick 230,
left about 12 scanlines. The measurement excludes loading, room transitions
and bonus processing.

After a change to the frame loop, repeat the VM checks and the PAL replay.
Compare missed deadlines, peak elapsed VCOUNT, collision inputs and redraws.
For an audio change, also check pause and resume, room entry and transport
with music and effects active together.
