# 10. Pointers and addresses

Give the second player 25 points. Pass the address of that
player’s score to `Increase`. A **pointer** holds the address.
Its type tells the compiler what lives there.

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

The first call points `p` at the second score. `p^==+25` changes
200 to 225. The next call passes `NULL`, a missing address.
The test skips the update.

`first^` still reads 100. An index counts **elements**, so
`first(1)` reads 225 two bytes farther on.

![The pointer first selects scores(0). During the first call p selects scores(1).](../images/word-pointers.svg)

**Figure 10–1.** In the first call, `p^` and `first(1)` reach the same word.

> **Try it.** Change `Increase(@scores(1))` to `Increase(@scores(0))`.
> Both pointers now reach the first word. The program prints 125
> and 200.

## Choosing a routine at run time

Each hit earns 10 points in normal mode and 25 in hard mode.
Save the chosen scoring routine’s address in a **function pointer**.

### **Listing 10–2.** Choose a scoring rule for two waves

```action
MODULE RULES
USE SYS

CARD FUNC POINTER rule(BYTE hits)

CARD FUNC Normal(BYTE hits)
RETURN(CARD(hits)*10)

CARD FUNC Hard(BYTE hits)
RETURN(CARD(hits)*25)

PROC Main()
  SYS.PrintE("HARD MODE? 1 YES, 0 NO")
  IF SYS.InputB()=1 THEN
    rule=@Hard
  ELSE
    rule=@Normal
  FI
  SYS.PrintCE(rule(4))
  SYS.PrintCE(rule(6))
RETURN

ENDMODULE
```

```output
HARD MODE? 1 YES, 0 NO
```

```input
1
```

```output
100
150
```

Enter 1 and press RETURN. `rule=@Hard` saves the address of
`Hard`. The first call scores four hits for 100 points. The next
call scores six for 150. Both calls read the same pointer.

| Expression | Meaning after the choice |
| --- | --- |
| `@Hard` | Take the address without calling the function. |
| `Hard(4)` | Call the named function directly. |
| `rule(4)` | Call the function whose address is in `rule`. |

Both branches set `rule` before the first call. The compiler
checks the **signature**. Here each function must take one
`BYTE` and return a `CARD`.

> **Try it.** Enter 0. The two calls now go to `Normal` and print 40 and 60.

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

BYTE FUNC Find(CARD ARRAY table
               CARD count,wanted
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
  LET n=ELEMENTS(scores)
  IF Find(scores,n,wanted,@index) THEN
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
address of the caller’s cell. When `table(0)` matches 900,
`place^=i` puts zero in that cell. `RETURN(1)` tells `LookUp`
to print the index. The second 900 goes unexamined.

| Search | Flag from Find | Effect on the caller’s index |
| --- | --- | --- |
| `LookUp(900)` | 1 | Set it to 0. |
| `LookUp(700)` | 0 | Leave it alone. |

If the table is empty or no entry matches, `Find` leaves the cell
alone. Only read it on success. A stale value can look like a perfectly
good index. The caller must pass a writable address on every call.

> **Try it.** Replace 700 with 600. The second answer is INDEX 3.

## An absent pointer

Use `NULL` for a missing address. A declaration such as
`BYTE POINTER cursor=[NULL]` initializes a pointer cell. An
assignment `cursor=NULL` clears it later. The brackets matter
in a declaration, just as they do for a numeric variable.

`NULL` gets its type from a pointer assignment, parameter, result,
cast or equality test. Write `LET BYTE POINTER cursor=NULL` when
no other operand supplies the type. Test `cursor#NULL` before
following it. The test rules out address zero. You still need to
know that the object exists and the index stays within it.

## Working with known addresses

On Atari an address takes two bytes. `BYTE POINTER($0600)` treats
the number as a byte address. A cast reserves no memory there.
Check the memory map before using an absolute address.

A device may change between reads. Declare its register with
`VOLATILE BYTE VCOUNT=$D40B`. Each use reads the register again.
`LET line=VCOUNT` takes one reading for several calculations.
A volatile word still needs two byte accesses. An interrupt can
occur between them.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`CARD POINTER p`](#following-an-address) | Declare a pointer to a word. Give it an address before use. |
| `p=@scores(i)` | Take the address of element `i`. |
| `@p` | Take the address of the pointer variable itself. |
| `p^=n` | Store `n` in the object at the address in `p`. |
| `p(i)` | Count `i` elements from `p`. For a `CARD` pointer each step is two bytes. |
| [`p#NULL`](#an-absent-pointer) | Test for a nonzero address before reading, writing or calling through a pointer. |
| [`CARD FUNC POINTER rule(BYTE n)`](#choosing-a-routine-at-run-time) | Declare the result type before `FUNC` and the parameter after the pointer name. |
| `rule=@Hard` | Select a function with a matching signature. Use `rule(4)` to call it. |
| [`PROC POINTER draw(BYTE x)`](#calling-a-procedure) | Hold the address of a procedure taking one byte. Call it as a statement. |

**Passing an address.** In [Listing 10–1](#following-an-address),
`Increase` receives a copy of the address. Assigning to `p`
would change only that copy. Assigning through `p^` changes
the caller’s score. A `LET` binding such as `first` cannot be
redirected, but you can still change the scores it points to.

**Arrays.** An array name can supply a pointer to its first
element. Match the element type exactly. A `BYTE ARRAY` can
supply a `BYTE POINTER`. [Listing 20–3](20-interfaces.md#reading-a-library-interface)
converts a word address to a byte pointer to clear a table.

**Results.** In [Listing 10–3](#returning-two-answers) a flag
tells you when the index is ready to read. [Listing 17–1](17-generics.md)
returns both pieces of information in a single value.
