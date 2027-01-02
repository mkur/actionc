# 14. Rectangular and embedded arrays

The enemies line up in three rows of four. Each slot holds an
enemy number or a zero for empty space. Which rows can still fire
at your ship? Count the occupied slots in each row.

### **Listing 14–1.** Count the enemies left in each row

```action
MODULE FORMATION
USE SYS

CONST ROWS=3,COLS=4
BYTE ARRAY slots(ROWS,COLS)=[
  3 5 2 7
  0 0 9 4
  0 0 0 0
]

PROC Main()
  BYTE row,col,count
  FOR row=0 TO ROWS-1 DO
    count=0
    FOR col=0 TO COLS-1 DO
      IF slots(row,col)#0 THEN
        count==+1
      FI
    OD
    SYS.PrintBE(count)
  OD
RETURN

ENDMODULE
```

```output
4
2
0
```

The outer loop starts each row with a fresh count. The inner loop
moves across the columns. In row 1 it skips two empty slots, counts
enemy 9 once and enemy 4 once. The result is 2. Row 2 is clear.

> **Try it.** Take out enemy 9. Put `slots(1,2)=0` just before
> the outer loop. Only the middle count changes. It falls to 1.

## Dimensions and subscripts

A **rectangular array** has the same number of columns in every
row. Give each dimension a positive constant bound. As in
[Chapter 9](09-arrays.md#indexing-and-measuring), count from zero.
Here the row runs from 0 to 2 and the column from 0 to 3.

Supply both subscripts. `slots(1)` cannot stand for a row. The
compiler rejects `slots(0,4)` because column 4 is out of bounds.
Check variable subscripts before using them.

## Finding a row in memory

![Rows of four slots start at elements 0, 4 and 8. Enemy 9 occupies element 6, in row 1 and column 2.](../images/enemy-rows.svg)

**Figure 14–1.** Skip four slots for row 0 and two empty slots
in row 1. Enemy 9 is six elements from the start of the array.

The rightmost subscript varies fastest. The element number is
`row*COLS+col`. Multiply by the element size to get the byte offset.
Here element 6 starts at byte 6. In a table of `CARD` scores it
would start at byte 12.

## Passing one row

Your ship needs the column of the first enemy in row 1. Pass the
address of the row’s first slot and the number of slots to search.

### **Listing 14–2.** Find the first enemy in a row

```action
MODULE TARGETS
USE SYS

CONST COLS=4
BYTE ARRAY slots(3,COLS)=[
  3 5 2 7  0 0 9 4  0 0 0 0
]

BYTE FUNC First(BYTE POINTER row
                BYTE count)
  BYTE col
  col=0
  WHILE col<count DO
    IF row(col)#0 THEN RETURN(col) FI
    col==+1
  OD
RETURN(count)

PROC Main()
  SYS.PrintBE(First(@slots(1,0),COLS))
RETURN

ENDMODULE
```

```output
2
```

`row(2)` reaches enemy 9. `First` returns its column, 2.
Column 0 is a possible answer, so an empty row needs a different
signal. `count` is one past the last legal column.

> **Try it.** Change `@slots(1,0)` to `@slots(2,0)`. The empty
> row gives 4. Check for this result before using it as a subscript.

## Putting the initials inside a record

In [Listing 9–2](09-arrays.md#strings-carry-their-length) you
corrected AXE to ACE. Now you want to keep a copy of the original
entry, score and all. Put the four bytes of the string inside the
record with the score.

### **Listing 14–3.** Correct a high-score entry and keep the original

```action
MODULE HIGHSCORES
USE SYS

TYPE Entry=[
  CARD score
  CHAR ARRAY initials(4)
]
Entry live=[900 3 'A 'X 'E],saved

PROC Correct(Entry POINTER who)
  who.initials(2)='C
RETURN

PROC Main()
  saved=live
  Correct(@live)
  SYS.PrintE(saved.initials)
  SYS.PrintE(live.initials)
  SYS.PrintCE(live.score)
  SYS.PrintCE(SIZEOF(Entry))
RETURN

ENDMODULE
```

```output
AXE
ACE
900
6
```

The first initializer, 900, fills the two-byte score. The next
four fill the **embedded array**. The 3 gives the string length.
The letters follow it.

| Byte offset | 0 | 1 | 2 | 3 | 4 | 5 |
| --- | --- | --- | --- | --- | --- | --- |
| `saved` | `$84` | `$03` | 3 | A | X | E |
| `live` | `$84` | `$03` | 3 | A | C | E |

`saved=live` copies all six bytes. `Correct(@live)` changes only
`live.initials(2)`, four bytes from the start of `live`. Each
record has its own copy of the string.

> **Try it.** Call `Correct(@saved)` instead. The first line
> becomes ACE and the second AXE. The last two lines stay the same.

## Passing the right count

The pointer in [Listing 14–2](#passing-one-row) carries no length.
If you start at `@slots(1,0)` and search five slots, the fifth
belongs to row 2. Choose the count to match the job.

| What you want to count | Expression | Result |
| --- | --- | ---: |
| Slots in one row | `COLS` | 4 |
| Slots in the whole formation | `ELEMENTS(slots)` | 12 |
| Bytes in the formation | `SIZEOF(slots)` | 12 |
| Elements reserved for initials | `ELEMENTS(live.initials)` | 4 |
| Letters in the string | `live.initials(0)` | 3 |
| Bytes in one high-score entry | `SIZEOF(Entry)` | 6 |

For a routine that takes the whole table, pass a pointer or a
one-dimensional array parameter and supply the dimensions separately.
A parameter declaration cannot specify several dimensions.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`BYTE ARRAY slots(3,4)`](#dimensions-and-subscripts) | Reserve three rows of four slots. Each bound must be a positive constant. |
| `slots(row,col)` | Supply one subscript per dimension. Each must be below its own bound and at least zero. |
| `=[3 5 2 7 0 0 9 4]` | Fill across each row, then down. Line breaks do not start a new row. Missing trailing elements start at zero. |
| [`@slots(row,0)`](#passing-one-row) | Take the address of the first slot in a row. Pass its width separately. |
| `BYTE ARRAY waves(7,3,4)` | Add a dimension for seven formations. `waves(0,1,2)` selects row 1, column 2 of the first wave. |
| [`CHAR ARRAY initials(4)`](#putting-the-initials-inside-a-record) | Inside a record, reserve four bytes in every instance. The array stays at a fixed offset. |
| `who.initials(2)='C` | Write one element through a record pointer. You can also take an element’s address with `@live.initials(0)`. |
| `saved=live` | Copy the enclosing record, including the array. You cannot redirect or copy the embedded array by assigning to `live.initials` alone. |

**Rectangular fields.** An embedded array can have several dimensions.
A tile with a one-byte identifier and `CARD ARRAY pixels(2,3)` takes
13 bytes on the Atari. The [tile program](../../fixtures/runtime/multidimensional/example.act)
copies the last element of a matrix into the last pixel of a tile.
