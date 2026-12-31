# 17. Generic types

The [search in Chapter 10](10-pointers.md#returning-two-answers)
gave two answers. A flag told us whether we’d found a score. A
separate variable held the index. We can return both answers in
one value. Either we found an index, which might be zero, or we
found nothing.

### **Listing 17–1.** Return an optional index

```action
MODULE SEARCH
USE SYS

TYPE Option<T>=VARIANT [NONE SOME [T value]]
CARD ARRAY scores(4)=[900 250 900 600]

Option<CARD> FUNC Find(CARD wanted)
  CARD i
  FOR i=0 TO ELEMENTS(scores)-1 DO
    IF scores(i)=wanted THEN
      RETURN(Option<CARD>.SOME(i))
    FI
  OD
RETURN(Option<CARD>.NONE)

PROC LookUp(CARD wanted)
  CASE Find(wanted) OF
    WHEN Option<CARD>.SOME(index) THEN
      SYS.Print("INDEX ")
      SYS.PrintCE(index)
    WHEN Option<CARD>.NONE THEN SYS.PrintE("MISSING")
  ESAC
RETURN

PROC Main()
  LookUp(900)
  LookUp(700)
RETURN

ENDMODULE
```

```output
INDEX 0
MISSING
```

The first match ends the search. Only the `SOME` arm has a name
for the index. The `NONE` arm has no old index to read by mistake.

## Supplying a type

The letter `T` in `Option<T>` is a **type parameter**. In the
result of `Find` we supply `CARD` for `T`. The compiler can now lay
out the value and check its uses. Write the same type argument on
the constructors and in the patterns.

A keyboard routine could use `Option<BYTE>` to return a key code
or report an empty buffer. Both uses share the definition of
`Option`. Each has its own payload type and storage size.

> **Try it.** Replace 700 with 600. You get INDEX 3, just as in
> Chapter 10, without passing the address of a result variable.

## A record with a type parameter

A drawing program remembers the last three pen colors and the last
three horizontal positions. A color fits in a byte. A position may
lie to the left of the drawing area, so give it a signed integer.
The records have the same shape.

### **Listing 17–2.** Store two kinds of history

```action
MODULE REPLAYS
USE SYS

TYPE History<T>=[T ARRAY items(3)]
History<BYTE> colors=[4 3 2]
History<INT> positions=[-12 0 15]

PROC Main()
  LET saved=positions
  positions.items(0)=8
  SYS.PrintBE(colors.items(0))
  SYS.PrintIE(saved.items(0))
  SYS.PrintCE(SIZEOF(colors))
  SYS.PrintCE(SIZEOF(positions))
RETURN

ENDMODULE
```

```output
4
-12
3
6
```

The two declarations allocate space for three bytes and three
integers. The array is inside each record, so saving the positions
copies all six bytes. `LET` works out the type of `saved` from the
right side. The compiler needs no type information stored alongside
the array at run time.

## Which types go together?

Even `History<BYTE>` and `History<CHAR>` are different types despite
taking the same number of bytes. To copy an entire record, both
sides must use the same definition with the same arguments.

Supply a complete type for each parameter. A record, a variant or a
data pointer can be a type argument. For an array like the one above,
put the bound in the definition and supply the element type. An
array declaration itself cannot stand in for `T`.

Generic definitions are available for records, unions and variants.
Routines take concrete types. You could write
`PROC Restore(History<INT> old)` for positions. A routine written
this way accepts only that kind of history.

> **Try it.** Use `History<CARD>` for the colors. Change the
> first print call to `SYS.PrintCE`. Both sizes are now 6.

## Combining two questions

A search in a file can fail before it reaches the end. There’s a
difference between “no such score” and “couldn’t read the file.”
Use a second variant to distinguish success from a read error.
On success it carries the optional index from Listing 17–1.

### **Listing 17–3.** Report the result of a search

```action
MODULE RESULTS
USE SYS

TYPE Option<T>=VARIANT [NONE SOME [T value]]
TYPE Result<T,E>=VARIANT [OK [T value] FAILED [E code]]

PROC Report(Result<Option<CARD>,BYTE> answer)
  CASE answer OF
    WHEN Result<Option<CARD>,BYTE>.OK(Option<CARD>.SOME(i)) THEN
      SYS.Print("INDEX ")
      SYS.PrintCE(i)
    WHEN Result<Option<CARD>,BYTE>.OK(Option<CARD>.NONE) THEN
      SYS.PrintE("MISSING")
    WHEN Result<Option<CARD>,BYTE>.FAILED(code) THEN
      SYS.Print("READ ERROR ")
      SYS.PrintBE(code)
  ESAC
RETURN

PROC Main()
  LET found=Option<CARD>.SOME(0)
  LET absent=Option<CARD>.NONE
  Report(Result<Option<CARD>,BYTE>.OK(found))
  Report(Result<Option<CARD>,BYTE>.OK(absent))
  Report(Result<Option<CARD>,BYTE>.FAILED(1))
RETURN

ENDMODULE
```

```output
INDEX 0
MISSING
READ ERROR 1
```

The three calls supply test cases so you can run the program
without a disk. Read `Result<Option<CARD>,BYTE>` from the inside
out. A successful search carries an `Option<CARD>`. An error
carries a `BYTE`. The error arm never looks for an index.

In a routine with an `ON BYTE(code)` handler you could write
`CASE answer? OF`. The [question mark in Appendix E](../reference.md#checking-a-result)
checks only the outer variant. Both `OK(SOME(0))` and `OK(NONE)`
succeed. The `CASE` then has just two patterns to try,
`Option<CARD>.SOME(i)` and `Option<CARD>.NONE`.

## Returning early on a failed read

A game saves each score in two bytes, high byte first. Here’s a
short file you can try without a disk. We’ve put three bytes in
an array. There’s room for one whole score and half of the next.

### **Listing 17–4.** Read a score

```action
; MIR6502
MODULE SCORES
USE SYS

TYPE Read<T>=VARIANT [OK [T value] FAILED [BYTE offset]]
BYTE ARRAY data(3)=[1 44 2]
BYTE pos=[0]

Read<BYTE> FUNC Next()
  IF pos>=ELEMENTS(data) THEN RETURN(Read<BYTE>.FAILED(pos)) FI
  LET b=data(pos)
  pos==+1
RETURN(Read<BYTE>.OK(b))

Read<CARD> FUNC Score()
  LET high=Next()?
  LET low=Next()?
RETURN(Read<CARD>.OK((CARD(high) LSH 8)%low))

PROC Show()
  ON BYTE(offset)
    BEGIN
      SYS.Print("MISSING BYTE AT ")
      SYS.PrintBE(offset)
      RETURN
    END

  SYS.PrintCE(Score()?)
RETURN

PROC Main()
  Show()
  Show()
  SYS.PrintE("DONE")
RETURN

ENDMODULE
```

```output
300
MISSING BYTE AT 3
DONE
```

The first call reads 1 and 44. Shifting 1 left eight places gives
256. The bitwise `%` combines it with 44 to give 300.

## Following the missing byte

The second call starts at offset 2. That byte gives us the high
part of the score. Follow the attempt to read the low part.

| Routine | Where control goes | Result or output |
| --- | --- | --- |
| `Next` | The index has reached the end of the array. | `Read<BYTE>.FAILED(3)` |
| `Score` | The second `Next()?` returns early. | `Read<CARD>.FAILED(3)` |
| `Show` | `Score()?` runs `ON BYTE(offset)` and skips `PrintCE`. | `MISSING BYTE AT 3` |
| `Main` | Execution continues after the second `Show()`. | `DONE` |

`Score` has no `ON`. It can **forward** the failure because both
result types carry exactly the same error type, `BYTE`. Their
success types can differ. If the first read fails, `Score`
returns without attempting the second read.

Each question mark checks one result in its own routine. Remove
the one after `Score()` and you have a `Read<CARD>` to examine with
`CASE`. You could then offer to read a different file.

> **Try it.** Change the declaration to `BYTE ARRAY data(4)=[1 44 2 0]`.
> The second score is now 512. The zero is a perfectly good low byte.

[Appendix E](../reference.md#reading-a-score-with-cio) shows how a
handler can distinguish a short file from a device error.

## Links between values

An inline field must have a finite size. A tree node cannot contain
two more complete nodes of its own type. It can contain pointers
to them. The [generic types program](../../samples/generic-types.act)
declares `TreeOf<T>` and reserves three nodes in an array. A pair
of pointers joins the root to its children.

Copying a node copies its pointers. The children are still shared.
The [larger tree](../../samples/variant-tree.act) shows how to check for
space and visit the nodes with an explicit stack.
