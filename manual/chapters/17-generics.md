# 17. Generic types

The first score in the table is 900. Its index is zero. What can
a search return for 700, which has no index at all? In
[Listing 10–3](10-pointers.md#returning-two-answers) you supplied a
pointer and checked a flag. This time return `SOME(0)` for the
first search and `NONE` for the second.

### **Listing 17–1.** Return an optional index

```action
MODULE SEARCH
USE SYS

TYPE Option<T>=VARIANT [
  NONE SOME [T value]
]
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
    WHEN Option<CARD>.NONE THEN
      SYS.PrintE("MISSING")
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

## Supplying a type

The `T` in `Option<T>` is a **type parameter**. Supply `CARD` as the
**type argument** and the field `T value` becomes `CARD value`.
The same definition can make other types. That’s what **generic**
means here.

The first call stops at index 0, before the second 900. The next
call examines all four scores. Only the `SOME` arm has an `index`
to read, so the second call can never print the old index by mistake.

> **Try it.** Replace 700 with 600. The second line becomes INDEX 3.

## One definition for two searches

Find the first free enemy slot from [Listing 7–6](07-control.md#testing-before-or-after-a-pass)
and the next score that earns a bonus. A slot number fits in a
`BYTE`. A goal of 900 needs a `CARD`. Either search can come up empty.

### **Listing 17–2.** Find room and set a goal

```action
MODULE BONUS
USE SYS

TYPE Option<T>=VARIANT [
  NONE SOME [T value]
]
BYTE ARRAY slots(5)=[4 2 0 7 0]
CARD ARRAY goals(3)=[250 600 900]

Option<BYTE> FUNC FreeSlot()
  BYTE i
  FOR i=0 TO ELEMENTS(slots)-1 DO
    IF slots(i)=0 THEN
      RETURN(Option<BYTE>.SOME(i))
    FI
  OD
RETURN(Option<BYTE>.NONE)

Option<CARD> FUNC NextGoal(CARD score)
  BYTE i
  CARD goal
  FOR i=0 TO ELEMENTS(goals)-1 DO
    goal=goals(i)
    IF goal>score THEN
      RETURN(Option<CARD>.SOME(goal))
    FI
  OD
RETURN(Option<CARD>.NONE)

PROC Main()
  CASE FreeSlot() OF
    WHEN Option<BYTE>.SOME(i) THEN
      SYS.Print("SLOT ")
      SYS.PrintBE(i)
    ELSE SYS.PrintE("FULL")
  ESAC
  CASE NextGoal(600) OF
    WHEN Option<CARD>.SOME(n) THEN
      SYS.Print("GOAL ")
      SYS.PrintCE(n)
    ELSE SYS.PrintE("ALL CLEAR")
  ESAC
RETURN

ENDMODULE
```

```output
SLOT 2
GOAL 900
```

Both searches stop at element 2. `FreeSlot` returns the **index**
of the first zero. `NextGoal` returns the **value** at that index
in the sorted list of goals. You’ve already earned the bonus at 600.

> **Try it.** Call `NextGoal(900)`. The first line stays SLOT 2.
> No goal exceeds 900, so the second line reads ALL CLEAR.

## A record with a type parameter

In three waves you hit two targets, then none, then three. What if
the game missed a hit in the middle wave? Save the original counts
so you can compare the totals.

### **Listing 17–3.** Correct a score without losing the original

```action
MODULE WAVES
USE SYS

TYPE Round<T>=[T ARRAY wave(3)]
Round<BYTE> hits=[2 0 3]
Round<CARD> points=[100 250 300]

CARD FUNC Total(Round<BYTE> tally)
  CARD sum
  BYTE i
  sum=0
  FOR i=0 TO 2 DO
    sum==+tally.wave(i)*points.wave(i)
  OD
RETURN(sum)

PROC Main()
  LET saved=hits
  hits.wave(1)=1
  SYS.PrintCE(Total(saved))
  SYS.PrintCE(Total(hits))
RETURN

ENDMODULE
```

```output
1100
1350
```

The array lives inside the record, so `LET saved=hits` copies all
three counts. `Total` multiplies each count by the points per hit
in that wave. The correction adds one hit worth 250 points.

| Wave | Points per hit | Original points | Corrected points |
| --- | ---: | ---: | ---: |
| 1 | 100 | 2 × 100 = 200 | 200 |
| 2 | 250 | 0 | 250 |
| 3 | 300 | 3 × 300 = 900 | 900 |
| **Total** | | **1,100** | **1,350** |

## Which types go together?

`Round<BYTE>` occupies three bytes on the Atari and `Round<CARD>`
occupies six. **Routines have concrete types.** You can declare
`Round<T>`, but you cannot declare a generic `Total<T>`. The
parameter of `Total` accepts a `Round<BYTE>`.

> **Try it.** Replace `Total(hits)` with `Total(points)`. The compiler
> rejects the call. Both records have three elements, but their
> element types differ.

## Combining two questions

You have read two entries from a high-score file. Can you report a
missing score if the file promised three? The outer variant says
whether the search could finish. Inside `OK`, an `Option<CARD>`
says whether it found the score.

### **Listing 17–4.** Search a partly loaded table

```action
MODULE SCORES
USE SYS

TYPE Option<T>=VARIANT [
  NONE SOME [T value]
]
TYPE Search=VARIANT [
  OK [Option<CARD> match]
  FAILED [BYTE index]
]
CARD ARRAY scores(2)=[900 250]

Search FUNC Find(CARD goal BYTE count)
  BYTE i
  USE ALL FROM Search
  i=0
  WHILE i<count DO
    IF i>=ELEMENTS(scores) THEN
      RETURN(FAILED(i))
    FI
    IF scores(i)=goal THEN
      RETURN(OK(Option<CARD>.SOME(i)))
    FI
    i==+1
  OD
RETURN(OK(Option<CARD>.NONE))

PROC Report(Search answer)
  USE ALL FROM Search
  CASE answer OF
    WHEN OK(Option<CARD>.SOME(i)) THEN
      SYS.Print("INDEX ")
      SYS.PrintCE(i)
    WHEN OK(Option<CARD>.NONE) THEN
      SYS.PrintE("MISSING")
    WHEN FAILED(i) THEN
      SYS.Print("UNREAD ")
      SYS.PrintBE(i)
  ESAC
RETURN

PROC Main()
  Report(Find(900,2))
  Report(Find(700,2))
  Report(Find(700,3))
RETURN
ENDMODULE
```

```output
INDEX 0
MISSING
UNREAD 2
```

`count` is the number of entries the file promised. The last call
still needs one more. `Find` returns `FAILED(2)` before trying to
read `scores(2)`.

> **Try it.** Change the last call to `Find(900,3)`. The search can
> answer at once, so the last line becomes INDEX 0.

## Reading a nested type

Read the result of Listing 17–4 from the outside in. On `FAILED`
the index tells you where the search stopped. Only on `OK` can
you ask whether there was a match.

| Result | What you know |
| --- | --- |
| `OK(SOME(0))` | Entry 0 holds the first 900. |
| `OK(NONE)` | Neither of the two promised entries holds 700. |
| `FAILED(2)` | The third entry is missing. It might have held 700. |

The program gives the outer variant its own name, `Search`.
[`USE ALL FROM Search`](16-variants.md#matching-a-value-inside-another-value)
makes `OK` and `FAILED` available inside each routine. The inner
variant is generic, so keep its type argument in each pattern.

## Supplying two types

Suppose several routines need different kinds of answers and
different ways to report a failure. Make both fields generic.

```text
TYPE Result<T,E>=VARIANT [
  OK [T value]
  FAILED [E error]
]
```

In `Result<Option<CARD>,BYTE>`, the first argument is the whole
type `Option<CARD>`. The second is `BYTE`. This describes the same
two questions as `Search`. The two declarations create distinct
types, so a call to `Report` still needs a `Search`.

## How much space does an option need?

![SOME(2) in Option of BYTE occupies two bytes. SOME(900) in Option of CARD occupies three. Both tags are 02.](../images/option-bytes.svg)

**Figure 17–1.** The two results from Listing 17–2 in hexadecimal.
The [variant tag](16-variants.md#what-the-tag-protects) selects
`SOME`. Its field holds 2 in one byte or 900 in two bytes, low
byte first.

Each type needs room for its largest alternative. A value of
`Option<CARD>.NONE` still occupies three bytes. Only the tag is
meaningful in that case. The compiler knows the field type from
the declaration, so the Atari needs no extra byte to identify `T`.

## Syntax and rules

A **type parameter** such as `T` stands for a type in a definition.
A **type argument** such as `BYTE` supplies the type for a particular use.

| Form | Rule |
| --- | --- |
| [`TYPE Option<T>=VARIANT […]`](#supplying-a-type) | Use a type parameter in the fields of an alternative. |
| [`TYPE Round<T>=[…]`](#a-record-with-a-type-parameter) | The fields can include an array with a fixed number of elements of type `T`. |
| `TYPE View<T>=UNION […]` | The fields share storage. The largest field determines the size on Atari. |
| [`TYPE Result<T,E>=VARIANT […]`](#supplying-two-types) | Supply one type for each parameter, in order. |
| `Option<BYTE> slot` | Declare a variable of a complete type. Construct a value before reading it. |
| [`Option<BYTE>.SOME(i)`](#one-definition-for-two-searches) | Supply the type argument on the constructor. |
| `Option<BYTE>.NONE` | Keep the type argument even when the alternative has no fields. |
| `WHEN Option<BYTE>.SOME(i) THEN …` | Match the selector’s type exactly. The arm gets a read-only `BYTE` named `i`. |
| `LET saved=hits` | Infer the complete type from the value and copy it. |
| [`Option<CARD> FUNC Find(…)`](#supplying-a-type) | Declare a concrete result. Procedures and functions cannot take type parameters. |
| [`Result<Option<CARD>,BYTE>`](#reading-a-nested-type) | A complete generic type can itself be a type argument. |

**Compatibility.** For a whole-value assignment, use the same
definition with the same arguments on both sides. Even `Option<BYTE>`
and `Option<CHAR>` are distinct types despite having the same size.
Two import aliases for the same module still refer to the same
definition. See [Chapter 19](19-modules.md#choosing-a-name-for-an-import).

**Arguments.** You can supply a scalar, a record, a union, a variant
or a data pointer. To store an array, put its bound in a record
as in `Round<T>`. An array declaration, `STRING` storage or a
routine name cannot stand in for `T`.

**Links between values.** A tree node cannot contain two more complete
nodes of its own type. It can contain pointers to them. In
[`samples/generic-types.act`](../../samples/generic-types.act),
`TreeOf<T>` uses an array of three nodes. Copying a node copies
the pointers, so the children remain shared.
[`samples/variant-tree.act`](../../samples/variant-tree.act)
shows how to visit a larger tree with an explicit stack.

**Handling failures.** Use `CASE` to decide what to do for every
outcome. [Chapter 18](18-errors.md) shows how a failed check can
return from a routine before the next operation.
