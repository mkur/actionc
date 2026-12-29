# 11. Records and enumerations

A record gives related values one name. An enumeration gives names
to the possible states of one value. A player can have a position, a
score and a state. You can save the whole player or change one field.

### **Listing 11–1.** Keep a checkpoint

```action
TYPE Player=[BYTE x CARD score]
Player live=[7 100],saved

PROC Award(Player POINTER who)
  who.score==+50
RETURN

PROC Main()
  saved=live
  LET before=live
  Award(@live)
  PrintCE(live.score)
  PrintCE(saved.score)
  PrintBE(before.x)
RETURN
```

```output
150
100
7
```

## Fields and layout

`TYPE Player=` introduces a type. Inside the brackets, each field has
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
is an error. [Chapter 14](../outline.md#14-rectangular-and-embedded-arrays)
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
  PrintBE(BYTE(old))
  PrintBE(BYTE(current.state))
RETURN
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
