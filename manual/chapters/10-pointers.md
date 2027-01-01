# 10. Pointers and addresses

A pointer holds an address. Its type tells the compiler what lives
there. On Atari the address takes two bytes, whatever the object’s size.

### **Listing 10–1.** Change the middle word

```action
MODULE ADJUST
USE SYS

CARD ARRAY scores(3)=[100 200 300]

PROC Increase(CARD POINTER p)
  IF p#NULL THEN
    p^==+25
  FI
RETURN

PROC Main()
  LET CARD POINTER first=@scores(0)
  Increase(@scores(1))
  Increase(NULL)
  SYS.PrintCE(first^)
  SYS.PrintCE(first(1))
RETURN

ENDMODULE
```

```output
100
225
```

## Following an address

| Expression | What it selects |
| --- | --- |
| `scores(1)` | The second word in the array |
| `@scores(1)` | Its address |
| `p^` | The object at the address held in `p` |
| `p(0)` | The same object, selected by index |
| `p(1)` | The next object of the same type |
| `@p` for a pointer variable | The address of the pointer cell itself |

`Increase` receives an address by value. Assigning to `p^` changes the
caller’s word. Reassigning `p` would change only the local copy of the
address. A pointer held in a `LET` binding cannot be redirected, but
a writable object reached through it can still change.

An index counts **elements**. Here `first(1)` is two bytes past `first(0)`.
Use `@scores(i)` to let the compiler calculate the byte offset.

![The pointer first selects scores(0). During the first call p selects scores(1).](../images/word-pointers.svg)

**Figure 10–1.** In the first call, `p^` and `first(1)` reach the same word.

An array name can supply a pointer to its first element. Match the
element type exactly. A `BYTE ARRAY` can supply a `BYTE POINTER`.

## An absent pointer

Use `NULL` for a missing address. A declaration such as
`BYTE POINTER cursor=[NULL]` initializes a pointer cell. An assignment
`cursor=NULL` clears it later. The brackets matter in a declaration,
just as they do for a numeric variable.

`NULL` gets its type from a pointer assignment, parameter, result, cast
or equality test. Write `LET BYTE POINTER cursor=NULL` when no other
operand can supply that information. Test `cursor#NULL` before following
it. This checks only for the zero address. You still need to know that
the object exists and that access stays inside it.

## Choosing a routine at run time

### **Listing 10–2.** Change the scoring rule

```action
MODULE RULES
USE SYS

BYTE FUNC POINTER rule(BYTE value)

BYTE FUNC Double(BYTE value)
RETURN(value+value)

BYTE FUNC Bonus(BYTE value)
RETURN(value+5)

PROC Main()
  rule=@Double
  SYS.PrintBE(rule(6))
  rule=@Bonus
  SYS.PrintBE(rule(6))
RETURN

ENDMODULE
```

```output
12
11
```

The call stays the same. The address changes. Both functions take one
byte and return one byte.

### Calling a procedure

For a procedure, declare `PROC POINTER draw(BYTE x)`.
If `Mark` takes one byte, `draw=@Mark` selects it. Call `draw(7)`
as a statement. A procedure supplies no result to print.

If the procedure is optional, initialize the pointer to `NULL` and
test it before calling it. With `IF draw#NULL THEN draw(7) FI`,
the call runs only when `draw` holds a nonzero address.

For a procedure with no parameters, declare `PROC POINTER tick()`.
After `tick=@Count`, call it with `tick()`. Keep the parentheses
even when the argument list is empty.

## Working with known addresses

`BYTE POINTER($0600)` treats a number as the address of a byte. A cast
does not reserve memory there. Check the memory map before using an
absolute address. For bulk transfers, [the memory routines](../../samples/modules/sys-memory-qualified.act)
take a byte address and a size in bytes.

A device may change between reads. Declare its register with
`VOLATILE BYTE VCOUNT=$D40B`. Each use reads the register again.
`LET line=VCOUNT` takes one reading for several calculations. A volatile
word still needs two byte accesses. An interrupt can occur between them.

> **Try it.** Change `Increase(@scores(1))` to `Increase(@scores(0))`.
> The two printed values become 125 and 200.

## Returning two answers

A game keeps a table of scores. Does the table contain 900? If it does,
which entry comes first? Returning zero for a missing score would be
ambiguous because zero is also the first valid subscript.

Let the function return 1 for success or 0 for failure. Give it a
pointer to a cell where it can put the index on success.

### **Listing 10–3.** Find the first matching score

```action
MODULE SEARCH
USE SYS

CARD ARRAY scores(4)=[900 250 900 600]

BYTE FUNC Find(CARD ARRAY table CARD count,wanted
               CARD POINTER place)
  CARD i
  i=0
  WHILE i<count DO
    IF table(i)=wanted THEN
      place^=i
      RETURN(1)
    FI
    i==+1
  OD
RETURN(0)

PROC LookUp(CARD wanted)
  CARD index
  IF Find(scores,ELEMENTS(scores),wanted,@index) THEN
    SYS.Print("INDEX ")
    SYS.PrintCE(index)
  ELSE
    SYS.PrintE("MISSING")
  FI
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

Follow `@index` into the call. The parameter `place` receives the
address of the caller’s cell. The assignment `place^=i` puts zero
in that cell. The early return leaves the second 900 unexamined.

If the table is empty or no entry matches, `Find` leaves the cell
alone. Only read it on success. A stale value can look like a perfectly
good index. The caller must pass a writable address on every call.

> **Try it.** Replace 700 with 600. The second answer is INDEX 3.
