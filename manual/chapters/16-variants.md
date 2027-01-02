# 16. Variants and pattern matching

A joystick move gives you two distances. A key gives you one character
code. The fire button needs no extra information. How can one routine
handle all three?

### **Listing 16–1.** Move the ship and fire

```action
MODULE SHIP
USE SYS

TYPE Event=VARIANT [
  NONE
  KEY [BYTE code]
  MOVE [INT dx,dy]
  FIRE
]
INT x=[20],y=[10]

PROC Handle(Event input)
  CASE input OF
    WHEN Event.MOVE(across,down) THEN
      x==+across
      y==+down
    WHEN Event.FIRE THEN
      SYS.Print("FIRE AT ")
      SYS.PrintI(x)
      SYS.Print(",")
      SYS.PrintIE(y)
    WHEN Event.KEY(k) THEN
      SYS.PrintBE(k)
    WHEN Event.NONE THEN RETURN
  ESAC
RETURN

PROC Main()
  Handle(Event.MOVE(12,-3))
  Handle(Event.FIRE)
RETURN

ENDMODULE
```

```output
FIRE AT 32,7
```

## Constructing a value

A **variant** holds one of several **alternatives** at a time.
`Main` supplies two events so you can run the program without a joystick.
The **constructor** `Event.MOVE(12,-3)` makes a move with `dx` set to 12
and `dy` to −3. Supply the fields in declaration order.

The **pattern** `Event.MOVE(across,down)` after `WHEN` takes the move
apart. The names `across` and `down` are read-only and local to this
arm. The ship moves right from 20 to 32 and up from 10 to 7.

The next call prints where the shot starts. Write `Event.FIRE` without
parentheses. Like `Event.NONE`, which means the controls are idle,
it has no fields.

> **Try it.** Replace the move with `Handle(Event.NONE)`. The first
> call returns at once. The shot starts at the old position, FIRE AT 20,10.

## What the tag protects

Suppose the game saves a key for the next frame and clears the input.
Will the saved key survive?

### **Listing 16–2.** Keep a copy of a key

```action
MODULE KEYBUFFER
USE SYS

TYPE Event=VARIANT [
  NONE
  KEY [BYTE code]
  MOVE [INT dx,dy]
  FIRE
]
Event pending

PROC Main()
  pending=Event.KEY(65)
  LET saved=pending
  pending=Event.NONE
  CASE saved OF
    WHEN Event.KEY(k) THEN
      SYS.PrintBE(k)
    ELSE SYS.PrintE("NO KEY")
  ESAC
  SYS.PrintCE(SIZEOF(Event))
RETURN

ENDMODULE
```

```output
65
5
```

The first line is the code for A. `LET saved=pending` copied the
whole event. Assigning a new event to `pending` leaves `saved` alone.
The second line gives the size of **each** event in bytes.

![Each Event occupies five bytes. NONE and FIRE have distinct tags. KEY uses one payload byte and MOVE uses four.](../images/event-bytes.svg)

**Figure 16–1.** Event bytes in hexadecimal. The first byte is the
**tag**. It identifies the active alternative. Its fields form the
**payload**. A dash marks an unused byte whose contents are unspecified.

In the third row, read each pair of bytes low byte first. The distances
are `$000C` and `$FFFD`, or 12 and −3. Every event has room for both.
Even an idle frame and a shot have distinct tags. With a
[union in Chapter 15](15-unions.md#choosing-a-view) you had to keep
track of the active view yourself.

> **Try it.** Change `CASE saved OF` to `CASE pending OF`. You get
> NO KEY and 5. Even if the old 65 remains in memory, the tag says NONE.

## Trying the most specific case first

Press SPACE to pause, or type 1, 2 or 3 to choose a wave. Any other
key asks for help. To try three commands together, type 2, a space
and 4, then press RETURN.

### **Listing 16–3.** Read a line of commands

```action
MODULE KEYS
USE SYS

TYPE Event=VARIANT [
  NONE
  KEY [BYTE code]
  MOVE [INT dx,dy]
  FIRE
]
CHAR ARRAY keys(256)

PROC Command(Event input)
  USE ALL FROM Event
  CASE input OF
    WHEN KEY(32) THEN
      SYS.PrintE("PAUSE")
    WHEN KEY(k) IF k>='1 AND k<='3 THEN
      SYS.Print("WAVE ")
      SYS.PrintBE(k-'0)
    WHEN KEY(_) THEN
      SYS.PrintE("HELP")
    ELSE RETURN
  ESAC
RETURN

PROC Main()
  CARD i
  SYS.PrintE("COMMANDS?")
  SYS.InputS(keys)
  FOR i=1 TO keys(0) DO
    Command(Event.KEY(keys(i)))
  OD
RETURN

ENDMODULE
```

```output
COMMANDS?
```

```input
2 4
```

```output
WAVE 2
PAUSE
HELP
```

`keys(0)` holds the length. The loop sends one event per character,
including the space. Inside `Command`, `USE ALL FROM Event` lets you
write `KEY` for `Event.KEY`. In `Main` you still need the full name.

`KEY(32)` matches the space character exactly. `KEY(k)` accepts any
key and gives its code the name `k`. The extra test after `IF` is a
**guard**. It checks whether the key selects a wave. If that test
fails, `KEY(_)` accepts the key and ignores its code.

> **Try it.** Type `13` and press RETURN. You get two lines, WAVE 1
> and WAVE 3. The loop sees two separate digits.

## Order and coverage

`CASE` takes a copy of the selector once. It tries arms in order
and tests a guard only after a match. Trace the keys in Listing 16–3.

| Event | First arm that succeeds |
| --- | --- |
| `KEY(50)` for 2 | The guard succeeds. Subtract `'0` (48) to get 2. |
| `KEY(32)` for SPACE | The literal matches. The guard never runs. |
| `KEY(52)` for 4 | The guard fails. `KEY(_)` gives help. |

Put `KEY(_)` first and the compiler rejects the other key arms as
unreachable. The final `ELSE` covers moves, shots and idle frames.

## Accounting for every alternative

For a replay, save a one-byte code followed by just the fields each event needs.

### **Listing 16–4.** Count the bytes in a recording

```action
MODULE REPLAYSIZE
USE SYS

TYPE Event=VARIANT [
  NONE
  KEY [BYTE code]
  MOVE [INT dx,dy]
  FIRE
]

PROC ShowSize(Event input)
  LET extra=CASE input OF
    WHEN Event.NONE THEN 0
    WHEN Event.KEY(_) THEN 1
    WHEN Event.MOVE(_,_) THEN 4
    WHEN Event.FIRE THEN 0
  ESAC
  SYS.PrintBE(1+extra)
RETURN

PROC Main()
  ShowSize(Event.NONE)
  ShowSize(Event.KEY(65))
  ShowSize(Event.MOVE(12,-3))
  ShowSize(Event.FIRE)
RETURN

ENDMODULE
```

```output
1
2
5
1
```

Each underscore skips one field. `MOVE` has two. The `CASE` expression
gives the payload size in bytes. Add one for the code.

These patterns cover every alternative. An **exhaustive** variant match
can omit `ELSE` even in an expression. Only unguarded arms count toward coverage.

> **Try it.** Remove the `FIRE` arm. The compiler names the missing
> alternative. Restore it. The four entries total 9 bytes in the file
> and take 20 bytes in memory.

## Matching a value inside another value

Between games, a recording plays back a demonstration. Each command
either waits a few ticks or sends an event. Find the moves that take
the ship straight across the screen.

### **Listing 16–5.** Inspect the replay

```action
MODULE PLAYBACK
USE SYS

TYPE Event=VARIANT [
  NONE
  KEY [BYTE code]
  MOVE [INT dx,dy]
  FIRE
]
TYPE Command=VARIANT [
  WAIT [BYTE ticks]
  SEND [Event item]
]

PROC Inspect(Command entry)
  USE ALL FROM Command
  CASE entry OF
    WHEN SEND(Event.MOVE(dx,0)) THEN
      SYS.Print("HORIZONTAL ")
      SYS.PrintIE(dx)
    WHEN SEND(Event.MOVE(_,_)) THEN
      SYS.PrintE("OTHER MOVE")
    WHEN SEND(_) THEN
      SYS.PrintE("OTHER EVENT")
    WHEN WAIT(n) THEN
      SYS.Print("WAIT ")
      SYS.PrintBE(n)
  ESAC
RETURN

PROC Main()
  USE ALL FROM Command
  Inspect(SEND(Event.MOVE(-4,0)))
  Inspect(SEND(Event.MOVE(2,1)))
  Inspect(SEND(Event.FIRE))
  Inspect(WAIT(2))
RETURN

ENDMODULE
```

```output
HORIZONTAL -4
OTHER MOVE
OTHER EVENT
WAIT 2
```

Read the first pattern from the outside in. Is the command a `SEND`?
Does it carry a `MOVE`? Is the vertical distance zero? Only the
first command passes all three tests. Its `dx` is −4, four pixels left.

The next arm accepts the diagonal move. The third accepts any remaining
event, including `FIRE`. A wait has no event inside it, so only the
last arm can match it.

> **Try it.** Change the second move to `Event.MOVE(2,0)`. It now
> reaches the first arm. The second line becomes HORIZONTAL 2.

## Returning a variant from a function

Two digit keys set the ship’s starting column and row on a ten-by-ten
grid. If you mistype the row, can you still use the column?

### **Listing 16–6.** Keep the last good coordinate

```action
MODULE GRID
USE SYS

TYPE Digit=VARIANT [
  OK [BYTE value]
  ERROR [CHAR key]
]
BYTE x,y

Digit FUNC Decode(CHAR key)
  IF key<'0 OR key>'9 THEN
    RETURN(Digit.ERROR(key))
  FI
RETURN(Digit.OK(key-'0))

PROC MoveTo(CHAR column,row)
  CASE Decode(column) OF
    WHEN Digit.OK(n) THEN x=n
    WHEN Digit.ERROR(_) THEN
      SYS.PrintE("KEEPING COLUMN")
  ESAC
  CASE Decode(row) OF
    WHEN Digit.OK(n) THEN y=n
    WHEN Digit.ERROR(_) THEN
      SYS.PrintE("KEEPING ROW")
  ESAC
RETURN

PROC Main()
  MoveTo('3,'7)
  MoveTo('5,'X)
  SYS.PrintB(x)
  SYS.Print(",")
  SYS.PrintBE(y)
RETURN

ENDMODULE
```

```output
KEEPING ROW
5,7
```

`Decode` uses the [digit test from Chapter 4](04-structure.md#numbers-characters-and-strings).
It returns the digit’s value on success and the offending key on
failure. Zero is a valid digit, so `Digit.OK(0)` is a useful result.

The two `CASE` statements can reuse `n` because each arm has its own scope.

| Call | Column result | Row result | Position |
| --- | --- | --- | --- |
| `MoveTo('3,'7)` | `OK(3)` | `OK(7)` | 3,7 |
| `MoveTo('5,'X)` | `OK(5)` | `ERROR('X)` | 5,7 |

The second call accepts column 5 and keeps row 7.
[Listing 18–2](18-errors.md#handling-an-error-in-a-procedure) uses
the same keys but requires **both** digits to be good before moving
the ship. Its final position is 3,7.

> **Try it.** Replace the second call with `MoveTo('X,'0)`. The
> message changes to KEEPING COLUMN and the ship moves to 3,0.

## Syntax and rules

In these forms, `T` names a variant type and `v` holds a value of
that type. The programmer chooses names such as `NONE` and `KEY`.

| Form | Rule |
| --- | --- |
| [`TYPE T=VARIANT […]`](#constructing-a-value) | Declare alternatives inside the brackets. Each value has one active alternative. |
| `KEY [BYTE code]` | Declare the fields carried by one alternative in their own brackets. |
| `v=T.NONE` | Select an alternative with no fields. Omit the parentheses. |
| `v=T.KEY(k)` | Supply every field in order. The program evaluates arguments once, left to right. |
| [`LET saved=v`](#what-the-tag-protects) | Copy the value. Later changes to `v` leave the copy intact. |
| [`CASE v OF … ESAC`](#order-and-coverage) | Evaluate the selector once. Try arms in order and stop at the first successful match. |
| `WHEN T.KEY(k) THEN …` | Give the field a read-only name local to this arm. |
| `WHEN T.KEY(32) THEN …` | Match exactly the value 32. |
| [`WHEN T.KEY(_) THEN …`](#trying-the-most-specific-case-first) | Match any key and ignore its code. |
| `WHEN T.KEY(k) IF test THEN …` | Check the pattern before the guard. On a false guard, try the next arm. |
| [`ELSE …`](#accounting-for-every-alternative) | Handle the remaining valid values. Omit it only if unguarded patterns cover every case. |
| [`WHEN SEND(T.FIRE) THEN …`](#matching-a-value-inside-another-value) | Match the outer alternative and then the variant inside it. |
| `USE ALL FROM T` | Use short constructor names from here to the end of the routine or `BEGIN` block. |
| [`Digit FUNC Decode(CHAR key)`](#returning-a-variant-from-a-function) | Return a complete variant. A caller can match the result directly with `CASE`. |

**Leading dots.** When a parameter, assignment, annotated `LET` or
function result supplies the type, write `.KEY(k)` for `T.KEY(k)`.
In `WHEN .KEY(k) THEN`, the selector supplies the type and `k` binds
the key code. The same rule works for enum values and labels such
as `mode=.Idle` and `WHEN .Idle THEN`. See
[the nested search](17-generics.md#reading-a-nested-type).

**Short names.** Put local declarations before `USE ALL FROM T`.
Use a variant name or a [type alias](17-generics.md#giving-a-type-a-shorter-name)
for a particular variant. If a constructor clashes with another visible
name, omit the `USE` and keep the prefix, as in `T.KEY`.

**Changing a value.** Assign a complete new variant. You cannot write
its tag or change one payload field directly. Copies include nested
values. A copied pointer still points to the same object.

**Checking the tag.** Construct a value before reading or copying it.
The tag zero is invalid. Even `NONE` has its own nonzero tag. On Atari,
an invalid tag in the active value, including a nested variant, raises
[Error 105](../../docs/ATARI_RUNTIME_ERRORS.md) before an arm runs.
`ELSE` cannot catch it.

**Saving events.** Write the event code and its active fields. Two
separately constructed `Event.KEY(65)` values can differ in their unused
bytes. See
[Variant storage and checked transfers](../../docs/VARIANT_STORAGE_CONTRACT.md).

**Choosing a result.** A `CASE` expression can produce an integer or
enumeration. All arms must agree on the result type, as in
[Chapter 7](07-control.md#choosing-a-result-type).
[Chapter 17](17-generics.md) uses one variant definition for several
different types of result.
