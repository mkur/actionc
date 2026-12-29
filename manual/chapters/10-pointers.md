# 10. Pointers and addresses

A pointer holds the address of an object. Its type tells the compiler
what occupies that address. On the Atari the address itself takes two
bytes, whether the object is a single byte or an entire record.

### **Listing 10–1.** Change the middle word

```action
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
  PrintCE(first^)
  PrintCE(first(1))
RETURN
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

An index counts **elements**. `first(1)` is two bytes past `first(0)`.
When adding a byte offset to an address by hand, account for the element
size. Prefer `@scores(i)` when you already know the subscript.

Array names can supply a pointer to their first element. Match the element
type exactly. A `BYTE ARRAY` can supply a `BYTE POINTER`. A `CARD` alone
does not tell the compiler what kind of object to read through it.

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
BYTE FUNC POINTER rule(BYTE value)

BYTE FUNC Double(BYTE value)
RETURN(value+value)

BYTE FUNC Bonus(BYTE value)
RETURN(value+5)

PROC Main()
  rule=@Double
  PrintBE(rule(6))
  rule=@Bonus
  PrintBE(rule(6))
RETURN
```

```output
12
11
```

The call stays the same. The address changes. Both functions take one
byte and return one byte. A procedure pointer instead selects a routine
called as a statement. Use an explicit routine address with `@` in
modern source.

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
