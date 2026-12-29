# 9. Arrays and strings

An array groups elements of one type under a single name. Its bound is
the number of elements. The first subscript is zero. The last is one
less than the bound. A four-element array has no element numbered 4.

### **Listing 9–1.** Total four rounds

```action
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
  PrintCE(Total(hits,n))
  hits(2)=6
  PrintCE(Total(hits,n))
RETURN
```

```output
17
21
```

## Indexing and measuring

`hits(2)` is the third byte. Its value changes from 2 to 6. The sum grows
by four. `values(i)` uses the same parentheses as a function call. The
declaration of `values` tells the compiler to select an element.

`ELEMENTS(hits)` is the number of elements. `SIZEOF(hits)` is the size
of the data in bytes. For `CARD ARRAY scores(4)` these answers would be
4 and 8. Each step in the index moves two bytes. See
[rectangular arrays](../outline.md#14-rectangular-and-embedded-arrays)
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
assignable base. Use a loop or `MoveBlock` when you need a separate copy.

## Strings carry their length

An Action! string begins with a byte saying how many characters follow.
The string `"CAT"` occupies four bytes. Its count is 3. A zero count
identifies an empty string. Reserve one extra byte for the count, up to
256 bytes for 255 characters.

| Subscript | 0 | 1 | 2 | 3 |
| --- | --- | --- | --- | --- |
| Stored byte | `$03` | `$43` | `$41` | `$54` |
| Meaning | length | C | A | T |

### **Listing 9–2.** Edit a copy

```action
CHAR ARRAY word(9)

PROC Main()
  SCopy(word,"CAT")
  LET length=word(0)
  word(1)='B
  PrintE(word)
  PrintBE(length)
RETURN
```

```output
BAT
3
```

`SCopy(destination,source)` copies the length and characters. The
destination must have room for both. Replacing a character leaves the
length intact. When building a string by hand, write the count as well.
`PrintE` uses that count to decide where to stop.

`SCompare(a,b)` returns zero for equal text. A comparison of addresses
cannot tell you whether two buffers spell the same word. See the
[string routines](../../docs/resident_library.md) for conversion and
substring operations.

> **Try it.** Insert `word(0)=2` before `PrintE`. The display reads BA,
> then 3. The binding remembers the old length.
