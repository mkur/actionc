# 14. Rectangular and embedded arrays

Three players bowl four rounds. Give each player a row in a table
and each round a column. Then `pins(1,2)` tells you how many pins
the second player knocked down in the third round.

### **Listing 14–1.** Add up each player’s pins

```action
MODULE BOWLING
USE SYS

CONST Players=3,Rounds=4
BYTE ARRAY pins(Players,Rounds)=[
   3  5  2  7
   8  6  9  4
   5  8  6  1
]

PROC Main()
  BYTE player,round,total
  FOR player=0 TO Players-1 DO
    total=0
    FOR round=0 TO Rounds-1 DO
      total==+pins(player,round)
    OD
    SYS.PrintBE(total)
  OD
RETURN

ENDMODULE
```

```output
17
27
20
```

The first row is the array from [Listing 9–1](09-arrays.md).
The inner loop walks along a row. The outer loop starts each new
player with a fresh total. Even four perfect throws give only 40,
so the total fits in a byte.

## Dimensions and subscripts

Use one positive constant per dimension. Each subscript starts at
zero and has its own limit. Here the row goes up to 2 and the
column goes up to 3. Supply both every time. `pins(1)` cannot stand
for a whole row.

The compiler can reject `pins(0,4)` even though there’s another row
after row zero. Check variable subscripts yourself before using them.
For example, reject a player number read from the keyboard unless
it lies between 1 and 3, then subtract one.

A third dimension works the same way. To keep a week of results,
declare `BYTE ARRAY week(7,Players,Rounds)`. The entry
`week(0,1,2)` is the same player and round on the first day.

> **Try it.** Correct the second player’s third throw from 9 to 10.
> Put `pins(1,2)=10` before the loops. Only the middle total changes.

## Finding a row in memory

The rightmost subscript varies fastest. The initializer in Listing 14–1
could occupy one line. The compiler counts four elements per row
regardless of where you press RETURN. A short list leaves zeros at
the end of the array.

![Rows of four pin counts start at offsets 0, 4 and 8. The 9 at row 1 and column 2 is element 6.](../images/pin-table.svg)

**Figure 14–1.** Read across, then down. Skip four elements for the
first player and two more for the first two throws of the next player.
The 9 is six elements from the start.

For a table with `width` columns the element number is
`row*width+column`. Multiply by the element size to find the byte
offset. With `CARD` scores, element 6 begins at byte 12.
`ELEMENTS` counts all the elements. `SIZEOF` counts their bytes.

## Passing one row

A routine that works on a single row needs only the address of the
first element and a count. The caller knows where each row begins.

### **Listing 14–2.** Find one player’s best throw

```action
MODULE THROWS
USE SYS

BYTE ARRAY pins(3,4)=[3 5 2 7  8 6 9 4  5 8 6 1]

BYTE FUNC Best(BYTE POINTER row BYTE count)
  BYTE i,high
  high=0
  i=0
  WHILE i<count DO
    IF row(i)>high THEN high=row(i) FI
    i==+1
  OD
RETURN(high)

PROC Main()
  SYS.PrintBE(Best(@pins(1,0),4))
  SYS.PrintCE(ELEMENTS(pins))
RETURN

ENDMODULE
```

```output
9
12
```

`row(2)` now reaches the 9. The pointer carries no row length.
A count of 5 would include the next player’s first throw. For a
routine that takes the whole table, pass a flat array or a pointer
and supply the dimensions separately. Formal parameters cannot
declare several dimensions.

## Putting the row inside a record

Suppose a scorekeeper has to carry a player’s number and throws
from one table to another. Put the four throws inside the player’s
record. A single assignment then saves the entire entry.

### **Listing 14–3.** Correct a scorecard and keep the original

```action
MODULE SCORECARDS
USE SYS

TYPE Scorecard=[
  BYTE player
  BYTE ARRAY pins(4)
]
Scorecard live=[7  8 6 9 4],saved

PROC Correct(Scorecard POINTER cardPtr)
  cardPtr.pins(2)=10
RETURN

PROC Main()
  saved=live
  Correct(@live)
  SYS.PrintBE(live.player)
  SYS.PrintBE(saved.pins(2))
  SYS.PrintBE(live.pins(2))
  SYS.PrintCE(SIZEOF(Scorecard))
RETURN

ENDMODULE
```

```output
7
9
10
5
```

The first initializer, 7, supplies the player number. The next four
fill the array in order. All five bytes belong to the record.
`saved=live` copies them all. The pointer in `Correct` selects
the original scorecard, so the saved throw remains 9.

## An array field has a fixed home

The array begins one byte into each scorecard. You can pass
`@live.pins(0)` to `Best` along with `ELEMENTS(live.pins)`.
The field stays in the record. An assignment to `live.pins` alone
cannot redirect it or copy a row. Assign individual elements or
copy the enclosing record.

An embedded array may itself be rectangular. For example, a tile
with a one-byte identifier and `CARD ARRAY pixels(2,3)` takes 13 bytes
on the Atari. The [tile program](../../fixtures/runtime/multidimensional/example.act)
copies the last element of a matrix into the last pixel of a tile.

> **Try it.** Change the declaration of `pins` in Listing 14–3
> to `CARD ARRAY pins(4)`. Use `SYS.PrintCE` for both throws.
> The throws are unchanged. The last line now reads 9.
