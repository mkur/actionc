# Mr. Robot as a Modern Action! showcase

28 December 2026 · [Sample](../samples/mr-robot/README.md) · [Abstraction review](MR_ROBOT_ABSTRACTIONS.md) · [Design](MR_ROBOT_DESIGN.md)

Use Mr. Robot to show how expressive Modern Action! can be on a 6502 and to
measure what those abstractions cost. The sample already uses named modules,
records, enums, a movement variant, a two-dimensional grid and explicit
input for each tick. Keep those boundaries. Start with rules whose meaning
becomes clearer when expressed as a value, a pattern or a group of related
fields.

The snippets below are proposed refactorings. The measurements at the end
describe the earlier baseline. See the [current PAL results](MR_ROBOT_ABSTRACTIONS.md#pal-timing-for-both-graphics-options)
for the version with the movement variant.

## 1. Express movement decisions as values

In [PLAY](../samples/mr-robot/play.act), `Horizontal` selects a signed
displacement. An [IF expression](tutorials/IF_CASE_EXPRESSIONS.md) makes
the choice explicit and preserves left priority when both bits are set.

```action
INT FUNC Horizontal(BYTE stick)
RETURN(
  IF stick & StickLeft THEN INT(-1)
  ELSEIF stick & StickRight THEN INT(1)
  ELSE INT(0)
  FI
)
```

The displacement calculation inside `Jump` is a good fit for a range-based
`CASE` expression. Give every arm the same signed result type.

```action
INT FUNC JumpDelta(BYTE phase)
RETURN(CASE phase OF
  WHEN 0 TO 8   THEN INT(2)
  WHEN 9 TO 14  THEN INT(1)
  WHEN 17 TO 22 THEN INT(-1)
  WHEN 23 TO 30 THEN INT(-2)
  ELSE INT(0)
ESAC)
```

In the existing branch that advances the jump, the update becomes
`robot.y==+JumpDelta(phase)`. Keep landing, rebound, phase countdown and
horizontal movement in their current order. Check that phases 15, 16 and
31 still produce zero vertical displacement. Compare the generated code
with the original comparisons before deciding whether to request `INLINE`.

## 2. Return a variant from the room loader

[ROOM.Load](../samples/mr-robot/room.act) returns a status. The caller
also reads the public `ROOM.position` to report an error. A packed-data
failure has a useful byte offset. A missing start marker is a property of
the expanded room. A [variant](tutorials/VARIANTS.md) can distinguish them.

```action
PUBLIC TYPE LoadResult=VARIANT [
  Loaded
  DecodeError [Status reason CARD offset]
  MarkerError [Status reason]
]
```

Keep the decoder position private. Construct the appropriate result in
`Load` after `Unpack` or `IndexMarkers`. In [MAIN](../samples/mr-robot/main.act),
the room-entry block could then match the result exhaustively.

```action
BEGIN
  USE ALL FROM ROOM.LoadResult
  CASE ROOM.Load(index) OF
  WHEN Loaded THEN
    PLAY.Enter()
    MACHINE.Show(index+1)
  WHEN DecodeError(reason,offset) THEN
    MACHINE.LoadError(index+1,BYTE(reason),offset)
    RETURN
  WHEN MarkerError(reason) THEN
    MACHINE.MarkerError(index+1,BYTE(reason))
    RETURN
  ESAC
END
```

The proposed `MACHINE.MarkerError` would omit the offset. This example
demonstrates aggregate function results, local constructor imports,
immutable pattern bindings and exhaustiveness checking outside the frame
deadline. The [test driver](../tools/mr-robot/test.act) calls the two
loader stages separately, so add coverage of the public result as well.

## 3. Group parallel arrays in a record

The bomb pool has three parallel arrays and two counters. Using
[fixed-length arrays inside records](SYNTAX_EXTENSIONS.md#fixed-length-arrays-inside-records)
keeps each array contiguous and gives the pool a single name.

```action
CONST MaxBombs=16

TYPE BombPool=[
  BYTE ARRAY fuse(MaxBombs)
  BYTE ARRAY x(MaxBombs),y(MaxBombs)
  BYTE nextSlot,active
]

BombPool bombs
```

The fuse loop can still index a byte array directly.

```action
IF bombs.fuse(i) THEN
  bombs.fuse(i)==-1
FI
```

Keep the pool in static storage and preserve the ring's allocation order.
A busy next slot delays ignition even if another slot is free. The same
layout could group the enemy drawing cache in
[MACHINE](../samples/mr-robot/machine.act) or the first and last dirty
columns in ROOM. Check the listing for any extra address calculations.

## 4. Use a guard for item collection

`TakeItem` checks the cell kind, tests whether an enemy covers the item,
then applies its effect. A guarded `CASE` expresses when collection is legal.

```action
CASE tile OF
WHEN Cell.Power,Cell.Sound,Cell.Life,
     Cell.MagnetL,Cell.MagnetR
     IF Covered(x,y)=0 THEN
  CollectItem(tile,x,y)
  RETURN
ESAC
```

Only matching tiles need the coverage test. The proposed `CollectItem`
would apply the effect, clear the cell, award points and set the sound cue.
Keep the early return in `TakeItem` so the scan collects at most one bonus.

## 5. Group state by lifetime

The robot can jump while a magnet pulls it sideways. Changing `robot.state`
from walking to jumping leaves the `robot.magnetic` timer running.
Teleporting pauses the timer and `Enter` clears it on room entry.

Session values survive room entry. Contact values describe the most recent
terrain probe. Make those lifetimes visible in the declarations.

```action
TYPE Session=[
  CARD score,thousands
  BYTE lives,sound
]

TYPE PlayerEffects=[
  BYTE shield,bounce
  INT pull
]

TYPE ContactInfo=[
  BYTE row,col
  Cell floor,above,below
]
```

Use static instances such as `gameSession.lives`, `effects.shield` and
`contact.floor`. The movement variant already separates the lifetimes of
`Motion.Teleporting(ticksLeft)` and the room's last destination. The countdown
ends on arrival and the destination survives for the next trip.

Preserve the points at which contact values are refreshed. A fresh grid
read on every use could change the order of landing and collection.
Measure the cost of any record passed by value inside the frame loop.

## 6. Choose features by purpose

| Priority | Feature | Candidate use |
|---|---|---|
| High | `LET` | Intermediate calculations and snapshots of volatile reads |
| High | `IF` and `CASE` expressions | Direction, jump displacement and sound selection |
| High | Guarded `CASE` | Terrain interactions and collectible items |
| High | Embedded arrays | Bomb pool, enemy cache and dirty spans |
| High | Variants | Room loading and diagnostics |
| Medium | Record results | Small groups of calculated values |
| Medium | `INLINE` | Small scalar functions with measured call overhead |
| Low | Generics | A shared result type if several APIs need the same structure |
| Low | Function pointers | Implementations that must switch at runtime |
| Low | Unions | Hardware layouts with overlapping representations |

## 7. Use the game as a compiler benchmark

The [recorded PAL replay](benchmarks/6502-mr-robot-feasibility/RESULTS.md)
provides a reference for the standalone MIR6502 build.

| Measurement | Recorded baseline |
|---|---:|
| Rooms completed in one session | 22 |
| Gameplay ticks | 38,481 |
| Missed gameplay deadlines | 0 |
| Full game XEX | 19,466 bytes |
| Busiest measured frame | Room 10, tick 230 |
| Margin in that frame | About 12 scanlines |

Loading, room transitions and bonus processing fall outside the gameplay
deadline measurement. Rebuild the unchanged sample with the same compiler
and options before comparing a refactoring against it.

1. Change one construct at a time. Compare XEX size and the affected
   routines in the assembly listing.
2. Run the [VM tests](../tools/vm-runtime-tests/tests/mr_robot.rs).
   Update any test probes that depend on renamed symbols or field offsets.
   Preserve the [two fuse updates on arrival](MR_ROBOT_ABSTRACTIONS.md#preserve-both-fuse-updates-on-arrival).
3. Follow the [build and replay instructions](../samples/mr-robot/README.md#build-and-test).
   Compare room completion, collision inputs, redraws, peak elapsed VCOUNT
   and missed deadlines. Record which packs and routes were exercised.
4. If a clearer construct produces expensive code, isolate the cost in a
   small compiler test. Look for an optimization that also benefits other
   Action! programs.
