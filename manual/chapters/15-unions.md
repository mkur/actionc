# 15. Unions and storage views

An Atari file stores a score as two bytes, low byte first. Your game
wants to compare the score with a `CARD`. A **union** lets you put
the bytes in place as you read them and then use the whole word.

### **Listing 15–1.** Read a score from its two bytes

```action
MODULE SCOREBOARD
USE SYS

TYPE Score=UNION [
  CARD points
  BYTE ARRAY bytes(2)
]
Score entry

PROC Main()
  entry.bytes(0)=$84
  entry.bytes(1)=$03
  SYS.PrintCE(entry.points)
  entry.points==+50
  SYS.PrintBE(entry.bytes(0))
  SYS.PrintBE(entry.bytes(1))
RETURN

ENDMODULE
```

```output
900
182
3
```

The assignments stand in for two reads from the [score table in
Chapter 11](11-records.md#reading-an-old-table). The word is `$0384`,
or 900. After a bonus of 50 the word is `$03B6`. The next two calls
read the same storage one byte at a time. `$B6` is 182 in decimal.

## Where the members start

Each member starts at the beginning of the union. `OFFSETOF(Score,points)`
and `OFFSETOF(Score,bytes)` both give zero. The array puts its own
elements side by side, so `bytes(1)` starts one byte farther along.

| Declaration | Byte 0 | Byte 1 |
| --- | --- | --- |
| `[BYTE low,high]` | `low` | `high` |
| `UNION [BYTE low,high]` | Both names | No second byte |
| `Score` above | Low byte of `points` | High byte of `points` |

The order of the bytes depends on the target. On the Atari the low
byte comes first. If a file puts the high byte first, read it into
`bytes(1)` and the next byte into `bytes(0)`.

> **Try it.** Start with `$FF` and `$00`. The score starts at 255.
> The addition carries into the high byte. The two bytes become
> 49 and 1.

## Saving the whole union

A color is often stored alongside a score so that the game can
highlight the winning entry. Give the three bytes two views. The
first is an array for reading and writing the complete entry. The
second is a word for updating the points.

### **Listing 15–2.** Clear the score and keep the color

```action
MODULE ENTRIES
USE SYS

TYPE Entry=UNION [
  BYTE ARRAY data(3)
  CARD points
]
Entry current

PROC Main()
  current.points=900
  current.data(2)=$28
  LET saved=current
  current.points=0
  SYS.PrintCE(saved.points)
  SYS.PrintCE(current.points)
  SYS.PrintBE(current.data(2))
  current=saved
  SYS.PrintCE(current.points)
RETURN

ENDMODULE
```

```output
900
0
40
900
```

`SIZEOF(Entry)` is 3 on the Atari. The longest member needs three
bytes. On a target with stricter alignment there may be padding at
the end. `LET saved=current` copies the whole union. Writing zero
to `points` changes just the first two bytes. The color survives.
The last assignment restores all three bytes from the snapshot.

## Choosing a view

Assign members before reading them. The compiler supplies no tag
to say which member was written last. A write to a short member
leaves the remaining bytes as they were. A positional initializer
such as `[900 40]` cannot initialize a union. To give both fields
names, put them together in a record and use that record as a member.

Select a member before doing arithmetic, comparing two scores or
using `CASE`. The [word example](../../samples/union-views.act)
adds a signed view and a pair of named bytes. Reading a different
member interprets the bits already there. It performs no numeric
conversion.

> **Which type?** Use a record when the score and color always travel
> together. Add a union when you also need access to the raw bytes.
> When the program must tell which of several kinds of value it has
> received, use a [variant](16-variants.md).
