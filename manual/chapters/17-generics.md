# 17. Generic types and routines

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
occupies six. The declaration of `Total` specifies `Round<BYTE>`,
so you can pass either `hits` or `saved`. To accept several types
in one routine, give the routine its own type parameter as in
[Listing 17–5](#choosing-a-capacity).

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
  ERROR [BYTE index]
]
CARD ARRAY scores(2)=[900 250]

Search FUNC Find(CARD goal BYTE count)
  BYTE i
  i=0
  WHILE i<count DO
    IF i>=ELEMENTS(scores) THEN
      RETURN(.ERROR(i))
    FI
    IF scores(i)=goal THEN
      RETURN(.OK(.SOME(i)))
    FI
    i==+1
  OD
RETURN(.OK(.NONE))

PROC Report(Search answer)
  CASE answer OF
    WHEN .OK(.SOME(i)) THEN
      SYS.Print("INDEX ")
      SYS.PrintCE(i)
    WHEN .OK(.NONE) THEN
      SYS.PrintE("MISSING")
    WHEN .ERROR(i) THEN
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
still needs one more. `Find` returns `.ERROR(2)` before trying to
read `scores(2)`.

> **Try it.** Change the last call to `Find(900,3)`. The search can
> answer at once, so the last line becomes INDEX 0.

## Reading a nested type

Read the result of Listing 17–4 from the outside in. On `ERROR`
the index tells you where the search stopped. Only on `OK` can
you ask whether there was a match.

| Result | What you know |
| --- | --- |
| `.OK(.SOME(0))` | Entry 0 holds the first 900. |
| `.OK(.NONE)` | Neither of the two promised entries holds 700. |
| `.ERROR(2)` | The third entry is missing. It might have held 700. |

A **leading dot** takes the member name from the type expected at
that position. In `RETURN(.OK(.SOME(i)))`, the result of `Find` is
`Search`, so `.OK` means `Search.OK`. Its field is an `Option<CARD>`,
so `.SOME` means `Option<CARD>.SOME`. The dots follow the same path
in a pattern.

Compare `WHEN .OK(.NONE) THEN` with `WHEN .OK(item) THEN`. The first
matches only a missing score. The second gives you the whole option
as `item`. Write `.OK(_)` to ignore it. A spelling mistake such as
`.NNOE` is an unknown member and the compiler reports it.

## Supplying two types

Suppose several routines need different kinds of answers and
different ways to report a failure. Make both fields generic.

```text
TYPE Result<T,E>=VARIANT [
  OK [T value]
  ERROR [E error]
]
```

In `Result<Option<CARD>,BYTE>`, the first argument is the whole
type `Option<CARD>`. The second is `BYTE`. This describes the same
two questions as `Search`. The two declarations create distinct
types, so a call to `Report` still needs a `Search`.

On Atari MIR6502 the library modules [`OPTIONS`](../../embedded/modules/options.act)
and [`RESULTS`](../../embedded/modules/results.act) supply these generic
types. With `USE OPTIONS`, write `OPTIONS.Option<CARD>` for the
library type. Use the same definition in the caller and the routine.

## Giving a type a shorter name

Suppose the score routines all report a byte on failure. Import the
two library types and give the result a name.

```text
USE Result FROM RESULTS
USE Option FROM OPTIONS
TYPE Checked<T>=Result<T,BYTE>
TYPE Lookup=Checked<Option<CARD>>
```

`Lookup` is a **type alias**. You can pass it directly to a routine
that expects `Result<Option<CARD>,BYTE>`. The two spellings name
the same type. The separately declared `Search` in Listing 17–4
still has its own identity.

Write `LET Lookup answer=.OK(.NONE)` when the initializer needs a
type. With `LET answer=Lookup.OK(.NONE)`, the qualified constructor
supplies it. In `LET answer=.OK(.NONE)` the compiler has no way to
choose a type.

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

## Choosing a capacity

Suppose you want to save sixteen keystrokes or eight screen addresses.
Give the stack a type parameter `T` for the item and a **constant
parameter** `N` for the capacity. The same `Push` routine works with
both stacks.

> **Build setting.** On Atari, generic routines and constant parameters
> require MIR6502.

### **Listing 17–5.** Push a key and an address

```action mir6502
MODULE CAPACITY
USE SYS

TYPE Stack<T,CONST BYTE N>=[BYTE count T ARRAY items(N)]
TYPE ByteStack<CONST BYTE N>=Stack<BYTE,N>
ByteStack<16> keys
Stack<CARD,8> addresses

BYTE FUNC Push<T,CONST BYTE N>(Stack<T,N> POINTER s T item)
  IF s^.count>=N THEN RETURN(0) FI
  s^.items(s^.count)=item
  s^.count==+1
RETURN(1)

PROC Main()
  keys.count=0
  addresses.count=0
  IF Push(@keys,27) THEN SYS.PrintBE(keys.items(0)) FI
  IF Push(@addresses,$4000) THEN SYS.PrintCE(addresses.items(0)) FI
RETURN
ENDMODULE
```

```output
27
16384
```

The alias `ByteStack<16>` supplies `BYTE` and passes 16 on to
`Stack`. You could also write `Stack<BYTE,16> keys`.

Each stack takes 17 bytes. One byte holds the count. The other
sixteen hold the items. `N` takes no room in the record. The compiler
knows its value when it lays out the array and generates the comparison.

In `Push(@addresses,$4000)`, the first argument tells the compiler
that `T` is `CARD` and `N` is 8. The second argument is the address
to save. You can write `Push::<CARD,8>(@addresses,$4000)` to make
the choice explicit.
If a routine only sees an untyped number, give it a type with
`CARD(1)` or supply the complete list after `::`.

Use `CONST BYTE` for values from 0 to 255. For a 256-entry queue,
use `CONST CARD` and a word count. A capacity used as an array
bound must be positive. You can supply a named constant or put an
expression in parentheses, as in `Stack<BYTE,(8+8)>`.

The [complete example](../../samples/generic-routines/game.act) calls
`S.Pop(@addresses)` and checks for an empty stack. To save that routine
in a matching function pointer, write `@S.Pop::<CARD,8>`. A direct call
and a pointer call to the same specialization share its `OWN` variables.
Another capacity gets a separate copy. Ordinary module variables stay
shared.

> **Try it.** Replace `$4000` with `1`. The second line becomes 1.
> The stack still holds eight words because `addresses` determines
> the item type and capacity.

## Passing a value to the next call

In the [stack example](../../samples/option-result/stack.act), each digit
is worth a hundred points. `Pop` returns an option. To score a digit
only when there is one, pass the option to `Map` and give it the
name of the scoring function.

```text
Pop(@digits) |> Map(Score)
```

This **pipeline** means `Map(Pop(@digits),@Score)`. The compiler
inserts the value on the left as the first argument of the call on
the right. `Pop` runs once. The callback parameter tells the compiler
to take the address of `Score`. The library calls it for `SOME(0)`
just as it does for `SOME(7)`. It skips it for `NONE`.

Stages run from left to right. Write `x |> F()` for `F(x)`.
A later call still receives an absent value. To return early, use
[the option check](18-errors.md#returning-an-absent-value).
Write `x? |> F()` to check the input or `(x |> F())?` to check the result.

The [complete score example](../../samples/option-result/score.act)
combines these forms. Run it to see why a score of zero, a missing
digit and a read error need separate answers.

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
| [`Option<BYTE>.SOME(i)`](#one-definition-for-two-searches) | A qualified constructor supplies its own type. |
| `Option<BYTE>.NONE` | Write `.NONE` when the type is known. |
| `WHEN Option<BYTE>.SOME(i) THEN …` | Match the selector’s type exactly. The arm gets a read-only `BYTE` named `i`. |
| `LET saved=hits` | Infer the complete type from the value and copy it. |
| [`Option<CARD> FUNC Find(…)`](#supplying-a-type) | Declare a function that always returns an option with a `CARD` field. |
| [`Result<Option<CARD>,BYTE>`](#reading-a-nested-type) | A complete generic type can itself be a type argument. |
| [`Stack<T,CONST BYTE N>`](#choosing-a-capacity) | Use a type and a compile-time value to define a stack. |
| `Push(@keys,27)` | Infer the type and capacity from the stack. |
| `Push::<CARD,8>(@addresses,1)` | Supply all type and constant arguments in declaration order after `::`. |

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
