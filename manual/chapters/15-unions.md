# 15. Unions and storage views

A saved game gives you the bytes `$84` and `$03`, low byte first.
You want to add 50 points to the score, then write the two bytes
back. A **union** gives the same two bytes a second name and type
so you can do the addition in one step.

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

The first two assignments stand in for two reads from the file.
These are the score bytes from [Figure 11–1](11-records.md#reading-an-old-table).
The Atari reads them as the word `$0384`, or 900. After the bonus,
`entry.points` holds `$03B6`. The last two calls print the bytes
in decimal. `$B6` is 182.

| When | Low byte | High byte | Score |
| --- | ---: | ---: | ---: |
| On loading | `$84` | `$03` | 900 |
| After the bonus | `$B6` | `$03` | 950 |

> **Try it.** Start with `$FF` and `$00`. The score starts at 255.
> Adding 50 carries into the high byte. The last two lines read
> 49 and 1.

## Where the members start

Both `points` and `bytes` start at byte 0. The array puts its
elements side by side, so `bytes(1)` reaches the high byte.
Declaring `UNION [BYTE low,high]` would give you two names for
byte 0 and no room for a second byte.

## Saving the whole union

A saved game starts with a three-byte header. Two bytes hold the
score and the third holds the number of lives. You need the bytes
in order for the file and named fields for the game. Make the
fields a record and put that record in a union with the byte array.

### **Listing 15–2.** Restore a saved game after losing a ship

```action
MODULE SAVES
USE SYS

TYPE Header=[CARD score BYTE lives]
TYPE Save=UNION [
  BYTE ARRAY data(3)
  Header fields
]
Save current

PROC Main()
  current.data(0)=$84
  current.data(1)=$03
  current.data(2)=2
  LET saved=current
  current.fields.score==+50
  current.fields.lives==-1
  SYS.PrintBE(current.data(0))
  SYS.PrintBE(current.data(1))
  SYS.PrintBE(current.data(2))
  current=saved
  SYS.PrintCE(current.fields.score)
  SYS.PrintBE(current.fields.lives)
RETURN

ENDMODULE
```

```output
182
3
1
900
2
```

`LET saved=current` copies all three bytes. You earn the same
bonus as before and lose one ship. The first three lines give
the bytes you would write to the file now. The last two show the
score and lives after `current=saved` restores the original header.

| Byte offset | 0 | 1 | 2 |
| --- | --- | --- | --- |
| Array element | `data(0)` | `data(1)` | `data(2)` |
| Record field | Low byte of `score` | High byte of `score` | `lives` |
| Saved bytes | 132 | 3 | 2 |
| After play | 182 | 3 | 1 |

> **Try it.** Leave out `current=saved`. The last two lines now
> read 950 and 1. The first three stay the same.

## Choosing a view

In [Listing 5–3](05-variables.md#two-names-for-the-same-memory),
`BYTE lo=score,hi=score+1` gives two more names to parts of one
existing variable. If you declare a second score, those aliases
still refer to the first one.

In [Listing 15–1](15-unions.md) the two views belong
to the **type**. Declare `Score best` and you immediately have
`best.points` and `best.bytes`. Copy the score with `best=entry`
and each variable still has its own two bytes.

| What you need | What to use |
| --- | --- |
| Another name for a particular address | An [alias in Chapter 5](05-variables.md#two-names-for-the-same-memory) |
| A score and lives stored side by side | A [record in Chapter 11](11-records.md#fields-and-layout) |
| The same header as fields and as bytes | A [union with a record member](#saving-the-whole-union) |
| A key or a move, with a way to tell which arrived | A [variant in Chapter 16](16-variants.md) |

A union has no tag to tell you which member was written last.
Reading a different member interprets the bits in place. There
is no numeric conversion. A write to a short member leaves the
remaining bytes alone. Initialize every byte you intend to read.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`TYPE Score=UNION […]`](#where-the-members-start) | Start each member at offset zero. Assign members in a routine. A positional list cannot initialize a union. |
| `OFFSETOF(Score,bytes)` | Give the offset of a direct member, always zero. Fields inside a record member keep their usual offsets. |
| `SIZEOF(Save)` | Allow room for the largest member, rounded up for alignment. The Atari header takes three bytes. |
| [`current.fields.score`](#saving-the-whole-union) | Select the record, then its field. Select a scalar member or field before arithmetic, comparisons or `CASE`. |
| `LET saved=current` | Keep a read-only copy of the complete union. |
| `current=saved` | Copy all bytes back. Both values must have the same union type. |

> **Portability.** Check the file’s byte order against the target’s.
> For a high-byte-first file on the Atari, put the first byte in
> `bytes(1)` and the next in `bytes(0)`. [Chapter 18](18-errors.md#returning-early-on-a-failed-read)
> shows how to handle a missing byte.

See [samples/union-views.act](../../samples/union-views.act)
for a signed word and a pair of named bytes in the same union.
