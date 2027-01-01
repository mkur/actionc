# 5. Variables, constants and scope

Red and Blue start with ten marbles each. Red rolls a die. Blue
gives Red that many marbles. How do you use one roll to update
both totals? Type 4 and press RETURN.

### **Listing 5–1.** Twenty marbles

```action
MODULE MARBLES
USE SYS

CONST BYTE START=10
BYTE red=[START],blue=[START]

PROC Main()
  SYS.PrintE("What did Red roll?")
  LET roll=SYS.InputB()

  red=red+roll
  blue=blue-roll

  SYS.Print("Red has ")
  SYS.PrintBE(red)
  SYS.Print("Blue has ")
  SYS.PrintBE(blue)
RETURN

ENDMODULE
```

```output
What did Red roll?
```

```input
4
```

```output
Red has 14
Blue has 6
```

## Three kinds of name

**A constant** names a value known at compile time. `START` takes no
storage. Use constants in calculations, array sizes and initial values.
A constant cannot depend on a call or a variable. The compiler reads
`CONST BYTE START=10,TOTAL=2*START` from left to right, so `TOTAL` is 20.

**A variable** holds a value that can change. `red` and `blue` occupy
one byte each. The brackets in `[START]` give each byte its initial value, 10.

**A binding** gives a result a local name. Each time the program
reaches `LET roll=SYS.InputB()`, it reads one number from the
keyboard. Both calculations use that number. Red gains four and
Blue loses four. You still have twenty marbles.

Both `CONST` and `LET` infer the type if you omit it. Here `roll` is a
`BYTE`. Writing `LET CARD roll=SYS.InputB()` [converts the result](06-expressions.md#converting-a-value)
after the call.

> **Try it.** Change only Blue’s line to `blue=blue-SYS.InputB()`.
> Enter 4. When the program waits again, enter 2. Red has 14 and
> Blue has 8. Where did the two extra marbles come from? The second
> call reads a fresh number. Red gained four but Blue lost only two.

## Which name is visible?

You have 490 points. Show what your score would be after the next
hit, then show the score you actually have. Inside a **block**
between `BEGIN` and `END`, you can reuse the name `score` for the
preview.

### **Listing 5–2.** Preview the next hit

```action
MODULE PREVIEW
USE SYS

CONST CARD POINTS=10

PROC Main()
  CARD score
  score=490
  SYS.PrintCE(score)
  BEGIN
    LET score=score+POINTS
    SYS.PrintCE(score)
  END
  SYS.PrintCE(score)
RETURN

ENDMODULE
```

```output
490
500
490
```

The part of the program where a name is visible is its **scope**.
In `LET score=score+POINTS`, the right side still sees the
variable holding 490. After the addition the new binding hides
that variable until `END`.

| Where you print | Which score you read | Value |
| --- | --- | ---: |
| Before `BEGIN` | The local variable | 490 |
| After `LET` | The temporary binding | 500 |
| After `END` | The local variable again | 490 |

> **Try it.** Remove just the word `LET`. Now `score=score+POINTS`
> updates the variable. The three lines read 490, 500 and 500.

## Looking up a name

Start in the innermost block and work outwards. Check the routine’s
local names and parameters, then the module or global declarations,
then the resident library. A nearer declaration hides a more distant
one. Two declarations in the same scope cannot share a name.

A `LET` can appear among statements. Its name lasts to the end of
the block or routine. A loop or branch alone opens no new scope.
Use `BEGIN` and `END` when you need one.

Visibility and lifetime are different. On Atari, leaving a block hides
its local names. Ordinary local variables keep their storage. See
[Chapter 8](08-routines.md#keeping-state-across-calls).

## Choosing storage

Declare module variables before the routines that use them. Put local
declarations just after the routine header or a `BEGIN`, before statements.

| Declaration | What happens on an Atari |
| --- | --- |
| `BYTE shade` | Reserve one byte. Assign a value before reading it. |
| `BYTE shade=[82]` | Start the byte at decimal 82. |
| `BYTE shade=$02C6` | Name the existing byte at address `$02C6`. |
| `shade=82` in a routine | Store 82 each time this statement runs. |

## Two names for the same memory

Suppose a game saves its high score as two bytes. You want to see the
bytes in the order the Atari stores them, then read the score as a
single number. Give each byte a name of its own.

### **Listing 5–3.** Inspect the two halves of a score

```action
MODULE HALVES
USE SYS

CARD score=[1000]
BYTE lo=score,hi=score+1

PROC Main()
  SYS.PrintBE(lo)
  SYS.PrintBE(hi)
  lo=0
  SYS.PrintCE(score)
RETURN

ENDMODULE
```

```output
232
3
768
```

The brackets around 1000 give `score` its starting value. There are no
brackets around `score` or `score+1` in the second declaration. Here
the compiler needs addresses. It gives `lo` the address of `score`
and `hi` the address of the next byte. These extra names are **aliases**.
All three names together occupy just two bytes.

| When | First byte (lo) | Second byte (hi) | Word (score) |
| --- | ---: | ---: | ---: |
| On entry | 232 | 3 | 1,000 |
| After `lo=0` | 0 | 3 | 768 |

Each unit in the high byte is worth 256. The original score was
3 × 256 + 232. Clearing the low byte leaves 3 × 256. The next read of
`score` sees the change at once. These aliases belong to this
one score. To give every score its own byte view, use a
[union in Chapter 15](15-unions.md#choosing-a-view).

## Taking a copy

In a declaration, `BYTE saved=lo` gives the low byte another
name. Clearing `lo` clears `saved` too. To keep the old value,
put `LET saved=lo` just before `lo=0`. The binding still holds 232
after the change.

> **Try it.** Start with `CARD score=[512]`. The three lines read
> 0, 2 and 512. Clearing the low byte leaves the score unchanged.

## Integer types

A byte holds eight bits. A word holds two bytes. Unsigned types use every
bit for magnitude. Signed types use two’s complement. Use a signed type
for a difference that can fall below zero.

| Type | Bytes | Minimum | Maximum |
| :--- | ---: | ---: | ---: |
| `BYTE`, `CHAR` | 1 | 0 | 255 |
| `INT` | 2 | −32,768 | 32,767 |
| `CARD` | 2 | 0 | 65,535 |
| `LONGINT` | 4 | −2,147,483,648 | 2,147,483,647 |
| `LONGCARD` | 4 | 0 | 4,294,967,295 |

`CHAR` suggests a character. Its range is the same as `BYTE`.
The distinction matters for [pointers in Chapter 10](10-pointers.md).
A `CHAR POINTER` expects characters. A `BYTE POINTER` expects bytes.

`ADDRESS` holds a numeric address and `SIZE` holds a count or size.
Both are unsigned 16-bit integers on the Atari. Their widths depend
on the target computer.

Atari memory holds the least significant byte first. A `CARD` containing
`$1234` reads as `$34` at its address and `$12` one byte higher. An `INT`
whose two bytes are both `$FF` reads as −1. A `CARD` with the same bytes
reads as 65,535. For fractions, see [Chapter 13](13-numbers.md).

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`CONST BYTE START=10`](#three-kinds-of-name) | Give a value a name at compile time. Later constants can use it. Omit the type to let the compiler infer it. |
| `BYTE red=[START]` | Reserve a byte and give it an initial value. You can change the variable later. |
| `LET roll=SYS.InputB()` | Evaluate the right side once each time you reach the binding. You cannot assign to `roll` or take its address. |
| `LET CARD n=expression` | Convert the result to the stated type after evaluating the expression. |
| [`BEGIN … END`](#which-name-is-visible) | Open a local scope. Put each keyword on its own line. Declare local variables before statements. |
| [`BYTE shade=$02C6`](#choosing-storage) | Use the byte at the given address. The declaration leaves its contents alone. |
| [`BYTE lo=score`](#two-names-for-the-same-memory) | Give the first byte of `score` another name. On the Atari this is the low byte. |
| [`LET saved=lo`](#taking-a-copy) | Keep a copy of the value. Later changes to `lo` leave the copy intact. |
