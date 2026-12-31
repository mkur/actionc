# 9. Arrays and strings

An array groups elements of one type under a single name. Its bound is
the number of elements. The first subscript is zero. The last is one
less than the bound. A four-element array has no element numbered 4.

### **Listing 9–1.** Total four rounds

```action
MODULE TOTALS
USE SYS

BYTE ARRAY hits(4)=[3 5 2 7]

CARD FUNC Total(BYTE ARRAY values CARD count)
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

`hits(2)` is the third byte. Its value changes from 2 to 6. The sum grows
by four. `values(i)` uses the same parentheses as a function call. The
declaration of `values` tells the compiler to select an element.

Inside an initializer list, `TRUE` supplies 1 and `FALSE` supplies 0.
`NIL` supplies zero for a missing address. In a pointer expression, use
[`NULL`](10-pointers.md#an-absent-pointer).

`ELEMENTS(hits)` is the number of elements. `SIZEOF(hits)` is the size
of the data in bytes. For `CARD ARRAY scores(4)` these answers would be
4 and 8. Each step in the index moves two bytes. See
[rectangular arrays](14-arrays.md)
for additional dimensions.

An array argument supplies a base address. A formal parameter like
`values` carries no element count. Pass that separately. The test
`i<count` also handles zero elements. Subtracting one from an unsigned
zero to form a last index could send the loop far beyond the array.

> **Check both ends.** Keep every index within the declared array.
> An out-of-range write can change the next variable or part of the
> program. The compiler cannot check a changing index for you.

## Declaring a buffer

| Declaration | Meaning |
| --- | --- |
| `BYTE ARRAY data(16)` | Space for sixteen bytes, numbered 0 through 15 |
| `CARD ARRAY notes=[262 330 392]` | Three words with an inferred count |
| `BYTE ARRAY view` | A cell to hold a base address. Supply one before indexing. |
| `BYTE ARRAY page(256)=$6000` | A view of existing memory starting at $6000 |

A declaration with fixed storage and an assignment to an element are
different operations. `view=data` points the unsized view at `data`.
Now `view(0)=9` changes `data(0)`. Small fixed byte arrays have no
assignable base. Use a loop or `SYS.MoveBlock` when you need a separate copy.

## Strings carry their length

An Action! string begins with a byte saying how many characters follow.
The string `"CAT"` occupies four bytes. Its count is 3. A zero count
identifies an empty string. Reserve one extra byte for the count, up to
256 bytes for 255 characters.

This is the layout used by `STRING` in the system library. On native
65816, [`CSTRING` and `c"CAT"`](../../docs/cstring.md) use a final zero
byte instead of a leading count.

| Subscript | 0 | 1 | 2 | 3 |
| --- | --- | --- | --- | --- |
| Stored byte | `$03` | `$43` | `$41` | `$54` |
| Meaning | length | C | A | T |

### **Listing 9–2.** Edit a copy

```action
MODULE WORDS
USE SYS

CHAR ARRAY word(9)

PROC Main()
  SYS.SCopy(word,"CAT")
  LET length=word(0)
  word(1)='B
  SYS.PrintE(word)
  SYS.PrintBE(length)
RETURN

ENDMODULE
```

```output
BAT
3
```

`SYS.SCopy(destination,source)` copies the length and characters. The
destination must have room for both. Replacing a character leaves the
length intact. When building a string by hand, write the count as well.
`SYS.PrintE` uses that count to decide where to stop.

`SCompare(a,b)` returns zero for equal text. A comparison of addresses
cannot tell you whether two buffers spell the same word. See the
[string routines](../../docs/resident_library.md) for conversion and
substring operations.

> **Try it.** Insert `word(0)=2` before `SYS.PrintE`. The display reads BA,
> then 3. The binding remembers the old length.

## Building a string one character at a time

A player can enter three initials. The program needs four bytes to hold
them. The first byte records how many letters have arrived. This time
we will build the string without `SYS.SCopy`.

### **Listing 9–3.** Fill a score table entry

```action
MODULE MONOGRAM
USE SYS

CHAR ARRAY initials(4)

PROC Append(CHAR ARRAY text CARD capacity CHAR letter)
  CARD next
  next=CARD(text(0))+1
  IF next<capacity THEN
    text(next)=letter
    text(0)=BYTE(next)
  FI
RETURN

PROC Main()
  initials(0)=0
  Append(initials,ELEMENTS(initials),'A)
  Append(initials,ELEMENTS(initials),'C)
  SYS.PrintE(initials)
  Append(initials,ELEMENTS(initials),'E)
  Append(initials,ELEMENTS(initials),'S)
  SYS.PrintE(initials)
RETURN

ENDMODULE
```

```output
AC
ACE
```

The caller supplies the **capacity**, including the count byte. The
procedure reads the **length** from the string. It assumes there is
room for at least the count byte. On each successful call it stores
the new character first, then updates the length.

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
