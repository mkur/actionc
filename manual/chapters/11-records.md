# 11. Records and enumerations

A record gives related values one name. An enumeration gives names
to the possible states of one value. A player can have a position, a
score and a state. You can save the whole player or change one field.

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

`TYPE Player=` introduces a type. For a record you can also write
`RECORD Player=`. Inside the brackets, each field has
its own declaration. The next line creates two objects of that type.
The values in `[7 100]` initialize the fields in declaration order.
A word takes one initializer even though it occupies two bytes.

On Atari, fields are packed together. The address of a field is the
base of the record plus its offset in bytes. Here is `live` after the
award, when the score is 150 or `$0096`.

| Byte offset | Field | Stored byte |
| ---: | --- | --- |
| 0 | `x` | `$07` |
| 1 | low byte of `score` | `$96` |
| 2 | high byte of `score` | `$00` |

`SIZEOF(Player)` gives 3 and `OFFSETOF(Player,score)` gives 1. Use
these queries when code must agree with the layout. `ALIGNOF(Player)`
gives the required alignment. Another target may insert padding.

A declaration such as `Player ARRAY team(2)=[7 100 8 200]` supplies
values for two consecutive players. `team(1).score` selects 200.
A partial list fills the remaining fields with zero. An excess value
is an error. [Chapter 14](14-arrays.md)
puts an array inside a record.

## Copying or sharing

`saved=live` copies the whole record. The destination must have the same
declared record type. Matching field layouts alone are insufficient.
`LET before=live` takes an immutable snapshot. The copy includes any
embedded array. A copied pointer still points to the same object.

`Award(@live)` passes the address of the original. With a record pointer
the dot can select a field directly. `who.score` therefore changes the
original score. Pass a record value when a routine needs its own copy
and a pointer when the caller should see its changes.

## States with names

### **Listing 11–2.** Advance a game

```action
MODULE STATES
USE SYS

TYPE Phase=ENUM [TITLE PLAYING PAUSED=5]
TYPE Game=[Phase state BYTE lives]
Game current=[Phase.TITLE 3]

PROC Main()
  LET old=current.state
  current.state=CASE old OF
    WHEN Phase.TITLE THEN Phase.PLAYING
    WHEN Phase.PLAYING THEN Phase.PAUSED
    ELSE Phase.TITLE
  ESAC
  SYS.PrintBE(BYTE(old))
  SYS.PrintBE(BYTE(current.state))
RETURN

ENDMODULE
```

```output
0
1
```

Each member occupies one byte. Numbering starts at zero and advances by
one unless you supply a value. Here `TITLE` is 0, `PLAYING` is 1 and
`PAUSED` is 5. Duplicate names, duplicate values and numbers outside
0 through 255 are errors.

Use the type name to qualify a member. Two enumerations can both have
a `TITLE` and remain distinct. Compare members of the same type. A
`WHEN` can list several members separated by commas. Integer ranges
do not apply to enumeration labels.

`BYTE(old)` exposes the numeric code. `Phase(4)` converts the other way.
It produces a valid but unnamed value. This is why the selection needs
an `ELSE` even if every named state has its own arm. A conversion does
not validate input from a file.

> **Try it.** Start the game in `Phase.PLAYING`. The program prints
> 1 and 5. Start with `Phase.PAUSED` to test the fallback.

## From a byte table to an array of records

How do you store the number of the player beside each score?
Cartridge programs often kept a packed byte array and moved a record
pointer through it. The original manual calls each group of bytes a
**virtual record**. With modern Action! you can declare the table in
terms of its entries.

### **Listing 11–3.** Break a tie in favor of the first player

```action
MODULE WINNER
USE SYS

TYPE Entry=[BYTE player CARD score]
Entry ARRAY board(4)=[7 900  3 250  5 900  2 600]

PROC Main()
  BYTE i,best
  best=0
  FOR i=1 TO 3 DO
    IF board(i).score>board(best).score THEN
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

This table always has at least one entry. Use the first as the
provisional winner. Player 5 draws level with player 7. The test
uses `>`, so matching the best score leaves the winner unchanged.

## Reading an old table

On the Atari the same twelve bytes could appear in an older program
as the following declaration. Each group holds a player number,
the low byte of a score and the high byte.

```text
BYTE ARRAY data(12)=[
  7 $84 $03   3 $FA $00   5 $84 $03   2 $58 $02
]
```

![Four groups of three bytes. In board(2) the score bytes are 84 and 03 in hexadecimal at offsets 7 and 8.](../images/record-table.svg)

**Figure 11–1.** The boxes show hexadecimal bytes. The numbers below
count bytes from the start of the table. The highlighted pair holds
`$0384`, or 900.

For entry 2, skip two groups of three bytes to reach player 5. The
score starts one byte farther on at offset 7. In general the byte
offset of a score is `i*SIZEOF(Entry) + OFFSETOF(Entry,score)`.
The compiler does this calculation for `board(i).score`. When reading
a file, check that its field order, widths and byte order agree first.

> **Try it.** Change `>` to `>=`. Now player 5 wins the tie.
