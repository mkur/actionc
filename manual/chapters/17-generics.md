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
TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E code]]

PROC Report(Result<Option<CARD>,BYTE> answer)
  CASE answer OF
    WHEN Result<Option<CARD>,BYTE>.OK(Option<CARD>.SOME(i)) THEN
      SYS.Print("INDEX ")
      SYS.PrintCE(i)
    WHEN Result<Option<CARD>,BYTE>.OK(Option<CARD>.NONE) THEN
      SYS.PrintE("MISSING")
    WHEN Result<Option<CARD>,BYTE>.ERROR(code) THEN
      SYS.Print("READ ERROR ")
      SYS.PrintBE(code)
  ESAC
RETURN

PROC Main()
  LET found=Option<CARD>.SOME(0)
  LET absent=Option<CARD>.NONE
  Report(Result<Option<CARD>,BYTE>.OK(found))
  Report(Result<Option<CARD>,BYTE>.OK(absent))
  Report(Result<Option<CARD>,BYTE>.ERROR(1))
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

## Returning early on a failed read

Suppose a score occupies two bytes in a file, high byte first. If the
first read fails, there’s no reason to try the second. Modern Action!
on Atari MIR6502 lets you put a question mark after each read.

In this example the two bytes are in memory. Change the number of bytes
available to try a short file without using a disk.

### **Listing 17–4.** Read a score

```action
; MIR6502
MODULE SCORES
USE SYS

TYPE Read<T>=VARIANT [OK [T value] FAILED [BYTE code]]
BYTE left

Read<BYTE> FUNC Next()
  IF left=0 THEN RETURN(Read<BYTE>.FAILED(1)) FI
  left==-1
  IF left THEN RETURN(Read<BYTE>.OK(1)) FI
RETURN(Read<BYTE>.OK(44))

Read<CARD> FUNC Score()
  LET high=Next()?
  LET low=Next()?
RETURN(Read<CARD>.OK((CARD(high) LSH 8)%low))

PROC Show(BYTE available)
  ON BYTE(code)
    BEGIN
      SYS.Print("READ ERROR ")
      SYS.PrintBE(code)
      RETURN
    END

  left=available
  SYS.PrintCE(Score()?)
RETURN

PROC Main()
  Show(2)
  Show(1)
  SYS.PrintE("DONE")
RETURN
ENDMODULE
```

```output
300
READ ERROR 1
DONE
```

On the first call, `Next()?` gives `high` the value 1 and `low` the
value 44. The score is 256 + 44. On the second call, only one byte is
available. The second `Next()?` returns a failure from `Score`.
Both result types carry a `BYTE` error, so the compiler can pass the
code along even though the score is a `CARD`.

The question mark in `Show` delivers that code to `ON BYTE(code)`.
The call to `PrintCE` never takes place. The handler prints the code
and returns from `Show`. The caller goes on to print `DONE`.

Use exactly two alternatives named `OK` and `FAILED`. Listing 17–3
uses `ERROR`, so it still needs its explicit `CASE`. Give `FAILED`
one field. Give `OK` one field for an expression or no fields for a
statement such as `CIO.SkipExact(@input,extra)?`.

Put each `ON` after the routine’s declarations and any initial
`USE ALL FROM` lines. It controls one statement. Use `BEGIN` and
`END` on their own lines to group several statements. A handler
must return on every path. Its error value is a private copy. You
can read it but cannot assign to it or take its address.

A matching handler takes priority over passing the error along.
Without one, a function needs a result with the same error type.
A procedure always needs a handler for a checked failure. If you want
to retry, or another operation can fail inside a handler, use `CASE`.

An early return leaves earlier work in place. If you opened a file,
keep its result in a local variable, close the file and then inspect
the result. The [Koala reader](../../samples/graphics/koala/koala.act)
does this in `LoadPIC` so that even a bad picture gets its file closed.

## Links between values

An inline field must have a finite size. A tree node cannot contain
two more complete nodes of its own type. It can contain pointers
to them. The [generic types program](../../samples/generic-types.act)
declares `TreeOf<T>` and reserves three nodes in an array. A pair
of pointers joins the root to its children.

Copying a node copies its pointers. The children are still shared.
The [larger tree](../../samples/variant-tree.act) shows how to check for
space and visit the nodes with an explicit stack.
