# 11. Records and enumerations

Save a checkpoint before awarding the player 50 points. A **record**
lets you copy the position and score together, then change just
the live score.

### **Listing 11–1.** Keep a checkpoint

```action
MODULE CHECKPOINT
USE SYS

TYPE Player=[BYTE x CARD score]
Player live=[7 100],saved

PROC Award(Player POINTER who)
  who.score==+50
RETURN

PROC Main()
  saved=live
  LET before=live
  Award(@live)
  SYS.PrintCE(live.score)
  SYS.PrintCE(saved.score)
  SYS.PrintBE(before.x)
RETURN

ENDMODULE
```

```output
150
100
7
```

## Fields and layout

`Player` has two **fields**, a byte for `x` and a word for `score`.
`[7 100]` sets them in declaration order. The Atari packs the fields
together. After the award, `live` holds 7 and 150 (`$0096`).

| Byte offset | Field | Stored byte |
| ---: | --- | --- |
| 0 | `x` | `$07` |
| 1 | low byte of `score` | `$96` |
| 2 | high byte of `score` | `$00` |

`SIZEOF(Player)` gives 3. The score starts one byte into the
record, so `OFFSETOF(Player,score)` gives 1.

## Copying or sharing

`saved=live` copies both fields. `LET before=live` takes a read-only
copy. `Award(@live)` passes the address of the original. The dot
in `who.score` follows the pointer to that field. Only `live.score`
rises to 150. The copies still hold 100 and position 7.

> **Try it.** Replace `Award(@live)` with `Award(@saved)`. Now
> the three lines read 100, 150 and 7.

## States with names

START begins play, pauses the game and resumes it. How can you
tell which action comes next? Give each phase a name in an
**enumeration**. The program simulates three presses of START
and then the loss of one ship.

### **Listing 11–2.** Start, pause and resume a game

```action
MODULE STATES
USE SYS

TYPE Phase=ENUM [
  TITLE PLAYING PAUSED=5 GAME_OVER
]
TYPE Game=[Phase state BYTE lives]
Game current=[Phase.TITLE 1]

PROC Show()
  CASE current.state OF
    WHEN Phase.TITLE THEN
      SYS.PrintE("TITLE")
    WHEN Phase.PLAYING THEN
      SYS.PrintE("PLAYING")
    WHEN Phase.PAUSED THEN
      SYS.PrintE("PAUSED")
    WHEN Phase.GAME_OVER THEN
      SYS.PrintE("GAME_OVER")
    ELSE SYS.PrintE("UNKNOWN")
  ESAC
RETURN

PROC Start()
  IF current.state=Phase.PLAYING THEN
    current.state=Phase.PAUSED
  ELSE
    current.state=Phase.PLAYING
  FI
  Show()
RETURN

PROC Main()
  Show()
  Start()
  Start()
  Start()
  current.lives==-1
  IF current.lives=0 THEN
    current.state=Phase.GAME_OVER
  FI
  Show()
RETURN

ENDMODULE
```

```output
TITLE
PLAYING
PAUSED
PLAYING
GAME_OVER
```

Only the second press finds the game already in `Phase.PLAYING`.
It pauses play. The third press resumes it. Losing the last ship
then takes the game to `Phase.GAME_OVER`.

> **Try it.** Start with `[Phase.TITLE 2]`. One ship survives,
> so the last two lines both read PLAYING.

## From a byte table to an array of records

Two players have 900 points. Which one reached that score first?
Keep each player number beside its score in an array of records
in the order the scores arrived.

### **Listing 11–3.** Break a tie in favor of the first player

```action
MODULE WINNER
USE SYS

TYPE Entry=[BYTE player CARD score]
Entry ARRAY board(4)=[
  7 900  3 250  5 900  2 600
]

PROC Main()
  BYTE i,best
  best=0
  FOR i=1 TO 3 DO
    IF board(i).score
       >board(best).score THEN
      best=i
    FI
  OD
  SYS.Print("PLAYER ")
  SYS.PrintBE(board(best).player)
  SYS.PrintCE(board(best).score)
RETURN

ENDMODULE
```

```output
PLAYER 7
900
```

Player 7 starts in the lead. Player 5 draws level. The `>` test
changes `best` only for a higher score, so player 7 wins.

## Reading an old table

The cartridge manual calls each group of bytes in a packed table
a **virtual record**. Here are the same four entries as bytes.

```text
BYTE ARRAY data(12)=[
  7 $84 $03   3 $FA $00
  5 $84 $03   2 $58 $02
]
```

![Four groups of three bytes. In board(2) the score bytes are 84 and 03 in hexadecimal at offsets 7 and 8.](../images/record-table.svg)

**Figure 11–1.** Each group holds a player number and a score, low
byte first. The highlighted bytes hold `$0384`, or 900.

For `board(2).score` skip two three-byte entries and one player
number. The score starts at offset 7. For any `board(i).score`
the byte offset is `i*SIZEOF(Entry) + OFFSETOF(Entry,score)`.

> **Try it.** Change `>` to `>=`. Now player 5 wins the tie.

## What a phase stores

Each `Phase` value in [Listing 11–2](#states-with-names) occupies
one byte. Numbering starts at zero unless you choose a different
start. Setting `PAUSED=5` leaves a gap. Counting continues from
there, so `GAME_OVER` gets 6.

| Member | Stored byte in decimal |
| --- | ---: |
| `Phase.TITLE` | 0 |
| `Phase.PLAYING` | 1 |
| `Phase.PAUSED` | 5 |
| `Phase.GAME_OVER` | 6 |

`BYTE(Phase.PAUSED)` gives 5. The reverse conversion, `Phase(5)`,
gives `Phase.PAUSED`. But what if you read a 4 from a saved game?
`Phase(4)` produces a value of the right type with no member name.
Converting a byte does not check whether the game recognizes it.

Insert `current.state=Phase(4)` just before the first `Show()`
in `Main`. The first line reads UNKNOWN. Keep an `ELSE` arm for
unrecognized values even when you’ve listed every named member.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`TYPE Player=[BYTE x CARD score]`](#fields-and-layout) | Declare fields in storage order. `RECORD Player=…` is another spelling. |
| `Player live=[7 100]` | Supply one value per scalar field. Missing trailing fields start at zero. Extra values are an error. |
| [`saved=live`](#copying-or-sharing) | Copy the whole record. Both sides must have the same declared record type. |
| `LET before=live` | Keep a read-only copy of the value at this point. |
| `Player POINTER who` | Use `who.score` to reach the field in the original player through its address. |
| [`Entry ARRAY board(4)`](#from-a-byte-table-to-an-array-of-records) | Store four records. Select a field of the third with `board(2).score`. |
| `SIZEOF(Player)` | Count the bytes in one record. `ALIGNOF(Player)` gives its required alignment. |
| `OFFSETOF(Player,score)` | Count bytes from the start of the record to the field. |
| [`TYPE Phase=ENUM […]`](#states-with-names) | Give each member a distinct name and a distinct code from 0 to 255. |
| `WHEN Phase.PLAYING THEN …` | Match a member of the selector’s type. Separate several members with commas. Integer ranges are illegal here. |

**Copies.** Pass a record value when the routine needs its own
copy and a pointer when it should update the caller’s record.
The copy includes any embedded arrays, as in
[Chapter 14](14-arrays.md#putting-the-initials-inside-a-record).
A copied pointer still points to the same object.

**Enumerations.** Qualify each member with its type name. Two
enumerations can both have a `TITLE`. Assign and compare values
of the same type. Use `BYTE` to get the numeric code for arithmetic
or indexing.
