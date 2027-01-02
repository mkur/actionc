# 9. Arrays and strings

Your ship scored 3, 5, 2 and 7 hits in four waves. Store the four
counts in an **array** so you can total them, correct one count
and try again. All the elements have the same type.

### **Listing 9–1.** Count hits across four waves

```action
MODULE TOTALS
USE SYS

BYTE ARRAY hits(4)=[3 5 2 7]

CARD FUNC Total(BYTE ARRAY values
                CARD count)
  CARD i,sum
  sum=0
  i=0
  WHILE i<count DO
    sum==+values(i)
    i==+1
  OD
RETURN(sum)

PROC Main()
  LET n=ELEMENTS(hits)
  SYS.PrintCE(Total(hits,n))
  hits(2)=6
  SYS.PrintCE(Total(hits,n))
RETURN

ENDMODULE
```

```output
17
21
```

## Indexing and measuring

In the declaration, the **bound** 4 tells you how many elements
you have. A **subscript** selects one of them. Count from zero
to one below the bound. That makes `hits(2)` the third element.

| Wave | First | Second | Third | Fourth |
| --- | ---: | ---: | ---: | ---: |
| Subscript | 0 | 1 | 2 | 3 |
| Before | 3 | 5 | 2 | 7 |
| After | 3 | 5 | 6 | 7 |

The third count rises by four, taking the total from 17 to 21.
The compiler knows `values(i)` selects an element because `values`
is declared as an array.

`ELEMENTS` counts elements. `SIZEOF` counts bytes. Both give 4
for `hits`. For `CARD ARRAY scores(4)` they give 4 and 8.

`Total` receives the array’s address in `values`. Pass the count
separately. Testing `i<count` works even when the count is zero.

> **Try it.** Change the first call to `Total(hits,0)`. The first
> line becomes 0 because the loop never starts. The second call
> still counts all four waves and prints 21.

## Strings carry their length

The high-score table shows AXE. The player meant ACE. Which
element do you change?

An Action! string starts with a byte saying how many characters
follow. The first letter is at index 1. The string `"AXE"`
occupies four bytes.

| Subscript | 0 | 1 | 2 | 3 |
| --- | --- | --- | --- | --- |
| Stored byte | `$03` | `$41` | `$58` | `$45` |
| Meaning | length | A | X | E |

### **Listing 9–2.** Correct the middle initial

```action
MODULE CORRECTION
USE SYS

CHAR ARRAY initials(4)

PROC Main()
  SYS.SCopy(initials,"AXE")
  LET length=initials(0)
  initials(2)='C
  SYS.PrintE(initials)
  SYS.PrintBE(length)
RETURN

ENDMODULE
```

```output
ACE
3
```

`SYS.SCopy` copies the length and the three characters into
`initials`. Put the destination first and give it room for all
four bytes. `initials(2)='C` changes the X to C. The length stays
at 3, so `SYS.PrintE` prints all three letters.

> **Try it.** Insert `initials(0)=2` just before `SYS.PrintE`.
> You see AC, then 3. The E is still in the last byte, but the
> printer stops after two letters. `length` holds the earlier count.

## Comparing strings

Two players can enter the same initials in different buffers.
Use `SYS.SCompare(a,b)=0` to test whether the strings contain
the same text. Comparing their addresses would tell you only
whether they start at the same place in memory.

The system library uses `STRING` for this length-prefixed layout.
A count of zero marks an empty string. The largest count that
fits in a byte is 255, so the largest string takes 256 bytes.
See the [resident library reference](../../docs/resident_library.md)
for the other string operations.

## Building a string one character at a time

Now enter ACE one letter at a time. What happens if the player
tries to add a fourth letter? Give `Append` the size of the
buffer so it knows when to stop.

### **Listing 9–3.** Fill a score table entry

```action
MODULE MONOGRAM
USE SYS

CHAR ARRAY initials(4)

PROC Append(CHAR ARRAY text
            CARD capacity CHAR letter)
  CARD next
  next=CARD(text(0))+1
  IF next<capacity THEN
    text(next)=letter
    text(0)=BYTE(next)
  FI
RETURN

PROC Main()
  LET room=ELEMENTS(initials)
  initials(0)=0
  Append(initials,room,'A)
  Append(initials,room,'C)
  SYS.PrintE(initials)
  Append(initials,room,'E)
  Append(initials,room,'S)
  SYS.PrintE(initials)
RETURN

ENDMODULE
```

```output
AC
ACE
```

The caller supplies the **capacity**, including the count byte.
The procedure reads the **length** from the string. The parameter
`text` shares the storage of `initials`. Each successful call
writes the new letter there, then updates the count.

| Letter offered | Next index | Length after call | Text |
| --- | ---: | ---: | --- |
| A | 1 | 1 | A |
| C | 2 | 2 | AC |
| E | 3 | 3 | ACE |
| S | 4 | 3 | ACE |

Index 4 is outside this array. The last call leaves both the count
and the letters alone. In a full 256-byte buffer the next index would
be 256. Converting the count to `CARD` **before** adding one keeps that
index from wrapping to zero and overwriting the length byte.

> **Try it.** Give `initials` five elements. The procedure needs no
> changes. The last line becomes ACES.

## Plotting an enemy flight path

An enemy ship climbs, dives and climbs again as it crosses the
screen. Store its height at each of 32 positions in a **lookup
table**. You can preview the whole flight by printing a star
for each position.

### **Listing 9–4.** Trace a swoop across the screen

```action
MODULE SWOOP
USE SYS

BYTE ARRAY height(32)=[
  4 5 6 6 7 7 8 8
  8 8 8 7 7 6 6 5
  4 3 2 2 1 1 0 0
  0 0 0 1 1 2 2 3
]

PROC Main()
  BYTE row,col
  FOR row=8 TO 0 STEP -1 DO
    SYS.Put('|)
    FOR col=0 TO ELEMENTS(height)-1 DO
      IF height(col)=row THEN
        SYS.Put('*)
      ELSE
        SYS.Put(' )
      FI
    OD
    SYS.PrintE("|")
  OD
RETURN

ENDMODULE
```

```output
|      *****                     |
|    **     **                   |
|  **         **                 |
| *             *                |
|*               *               |
|                 *             *|
|                  **         ** |
|                    **     **   |
|                      *****     |
```

Every byte is a height, including `height(0)`. The outer loop
prints the top row first. The inner loop visits all 32 columns
on each row. Column 8 has height 8, so its star appears on the
first line. Column 24 has height 0, so its star appears on the
last. The space after the apostrophe in `SYS.Put(' )` fills
each empty position.

The heights follow one cycle of a sine wave. To make the table,
divide a turn into 32 steps of 11.25° each. Multiply the sine
of each angle by 4, add 4 and round to the nearest whole number.
During play you need only read `height(col)`.

> **Try it.** Replace `height(col)` with `height((col+8) MOD 32)`.
> The ship starts at height 8. After column 23 the next lookup
> wraps from index 31 to index 0.

## Generating a table

A **generator** fills part or all of an array when you compile the
program. Each `YIELD` adds one element and execution continues with
the next statement. `RETURN` ends the generator.

Replace the `height` array in Listing 9–4 with this generator and its call.

```text
BYTE GENERATOR SineWave(
    BYTE stride,radius)
  BYTE phase
  INT offset
  phase=0
  DO
    offset=SIN256(phase,radius)
    YIELD(BYTE(INT(radius)+offset))
    phase==+stride
  UNTIL phase=0
  OD
RETURN

CONST BYTE ARRAY height=[SineWave(8,4)]
```

One turn has 256 phases. Starting at zero and adding eight visits
32 phases before the byte wraps to zero. The compiler counts the
values supplied by `YIELD`, so `ELEMENTS(height)` gives 32.
At phase 64, `SIN256(64,4)` gives 4. Adding the radius
gives 8, the height in column 8. The Atari loads the finished table.
It never runs the loop that calculated it.

Write the count when your code needs a particular number of entries.
For example, a byte index can reach every entry in this table.

```text
CONST BYTE ARRAY wave(256)=[SineWave(3,46)]
```

Changing the stride from 3 to 4 would produce only 64 entries.
The `(256)` makes the compiler catch that mistake.

`SIN256` and `COS256` take a byte phase and amplitude and return a
signed `INT` rounded to the nearest integer, with ties away from zero.
Cosine leads sine by 64 phases. Both functions require values the
compiler can calculate. The `BYTE` conversion in this example is safe
because the sum stays between 0 and 8.

The `CONST` makes the array read-only. You can read `height(col)`
and take its numeric address. You cannot assign to an element,
redirect the array or pass it as a writable pointer or array.
Omit `CONST` to edit the heights during play. A second name for the
same RAM, a machine routine or a device can still change those bytes.

### Choosing an Atari address

Here are two alternative declarations for the same address.

```text
BYTE ARRAY heights(32)=$5500
CONST BYTE ARRAY heights AT $5500=[SineWave(8,4)]
```

The first declaration gives a name to bytes already in memory.
The second loads the 32 heights at `$5500–$551F`. Moving the main
program leaves the table in place.

Generated tables and `CONST` arrays work on the Atari, 65816 and
68000 targets. Initialized `AT` arrays require Atari XEX output.
Choose free RAM. The compiler rejects wrapping ranges and conflicts
with another loaded array, the program or loader vectors. It cannot
tell which memory your own hardware or machine routines use.

## Building an ANTIC display list

ANTIC reads a **display list** to find out what to draw on the screen.
The [Kefrens demo](../../samples/demoscene/kefrens.act) tells ANTIC to
read the same 40 bytes at `$5400` for each of 96 rows. In mode D each
row spans two scanlines, so 96 rows fill 192 scanlines. A generator
lets you write the three bytes for one row and repeat them 96 times.

### **Listing 9–5.** Count the bytes in a display list

The program loads the list at `$5000` and prints its size on the usual text screen.

```action
MODULE ROWS
USE SYS
USE ATARI.ANTIC

BYTE GENERATOR RepeatedRows(
    BYTE count, CARD screen)
  BYTE i
  FOR i=1 TO count DO
    YIELD(ANTIC.MODE_D+ANTIC.DL_LMS)
    YIELD(BYTE(screen))
    YIELD(BYTE(screen RSH 8))
  OD
RETURN

CONST BYTE ARRAY displayList AT $5000=[
  ANTIC.BLANK_8
  ANTIC.BLANK_8
  ANTIC.BLANK_8
  RepeatedRows(96,$5400)
  ANTIC.JVB <displayList >displayList
]

PROC Main()
  SYS.PrintCE(ELEMENTS(displayList))
RETURN
ENDMODULE
```

```output
294
```

The first `YIELD` combines mode D (`$0D`) with the instruction to load
a memory address (`$40`). The next two split `$5400` into its low byte
and high byte, in the order ANTIC reads them.

| Array indices | Bytes in hexadecimal | What ANTIC does |
| --- | --- | --- |
| 0–2 | `70 70 70` | Leave 24 scanlines blank. |
| 3–290 | `4D 00 54` × 96 | Read each row from `$5400`. |
| 291–293 | `41 00 50` | Wait for vertical blank and restart at `$5000`. |

You can mix ordinary values and generator calls in the same list.
The compiler counts all three parts, giving 3 + 96 × 3 + 3 = 294.
`<displayList` and `>displayList` supply the low and high bytes of the
list’s own address. The last instruction points back to the first.

> **Try it.** Change `96` to `48` in the call to `RepeatedRows`. The
> program prints 150. The first and last three bytes stay the same.

## Declaring a buffer

| Declaration | What it provides |
| --- | --- |
| `BYTE ARRAY slots(16)` | Space for sixteen bytes, numbered 0 through 15. |
| `CARD ARRAY goals=[250 600 900]` | Three words. The compiler counts the values in the list. |
| `BYTE ARRAY view` | A cell to hold a base address. Supply one before indexing. |
| `BYTE ARRAY page(256)=$6000` | A view of existing memory starting at `$6000`. |

`view=slots` makes both names refer to the same bytes.
Now `view(0)=9` changes `slots(0)`. You can redirect `view`,
but `slots` has a fixed address. To make an independent copy,
use a second buffer and a loop or `SYS.MoveBlock`. For a string,
use `SYS.SCopy`.

`goals(2)` gives 900. Each `CARD` takes two bytes, so
`ELEMENTS(goals)` gives 3 and `SIZEOF(goals)` gives 6.
These numbers describe the original list even if you redirect
`goals` later. Keep track of the new buffer’s capacity yourself.
The declaration of `view` gives the compiler no count for either query.

An ordinary writable array can reserve more room than its list fills.

```text
BYTE ARRAY scores(4)=[5 7]
```

Here `ELEMENTS(scores)` gives 4. The last two bytes start at zero.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`BYTE ARRAY hits(4)=[3 5 2 7]`](#indexing-and-measuring) | Declare four bytes. The first subscript is 0 and the last is 3. |
| [`BYTE GENERATOR Rows()`](#generating-a-table) | Supply bytes to an array initializer at compile time. End with `RETURN`. |
| [`YIELD(n)`](#building-an-antic-display-list) | Append one element and continue the generator. |
| [`CONST BYTE ARRAY a AT $5000=[…]`](#choosing-an-atari-address) | Load a read-only table at a fixed Atari address. |
| `hits(i)=n` | Replace one element. All other elements keep their values. |
| `ELEMENTS(hits)` | Count elements using the written bound or the length of the initial list. |
| `SIZEOF(hits)` | Count bytes. A `CARD` element uses two. |
| `BYTE ARRAY values CARD count` | Pass the array and its element count as separate arguments. The routine can change the caller’s elements. |
| [`CHAR ARRAY initials(4)`](#strings-carry-their-length) | Reserve one byte for the length and three for letters. |
| `initials(0)=0` | Make the string empty. The old letters can still be in the buffer. |
| [`SYS.SCopy(dest,src)`](#strings-carry-their-length) | Copy the length and characters. Check the destination capacity first. |
| [`SYS.SCompare(a,b)=0`](#comparing-strings) | Test whether two strings are equal. |

**Bounds.** Check both ends of a changing index. A write beyond
the array can damage another variable or the program itself.
If the count might be zero, test `i<count`. Subtracting one from
an unsigned zero would give a very large last index.

**Capacity.** Reserve at least one byte for the length.
For a string of length `n` the letters occupy positions 1 through
`n`. To append one, check that `n+1` is below the capacity and
that the new length will fit in a byte.

**Initializers.** In an initializer list, `TRUE` supplies 1,
`FALSE` supplies 0 and `NIL` supplies a zero address.
[Chapter 10](10-pointers.md#an-absent-pointer) uses `NULL` for
a missing pointer in an expression.

**Generator and array limits.** Declare generated tables, `CONST` arrays and initialized
`AT` arrays at module scope with one dimension. Use `BYTE`, `CHAR`,
`CARD` or `INT` and match the generator’s result type to the array.
The compiler counts literals, address selectors and every value yielded.
If you write a bound, the final count must match it exactly.
The complete list must occupy 1 to 65,535 bytes. The compiler stops
an initializer after 1,000,000 evaluation steps.
Use constant arguments, scalar locals, arithmetic, tests and loops.
Runtime calls and reads from changing memory are errors.

**Tables.** [Chapter 14](14-arrays.md) arranges enemy slots in
rows and columns. [Chapter 27](27-machine-code.md#addresses-in-data)
stores the length of the flight path alongside its address.
