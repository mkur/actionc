# 5. Variables, constants and scope

Red and Blue start with ten marbles each. Red rolls a die. Blue gives
Red that many marbles. What happens if Red rolls a four? Type 4 and
press RETURN.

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

**A binding** gives a result a local name. Each time the program reaches
`LET roll=SYS.InputB()`, it reads one number from the keyboard. Both
calculations use that number. You cannot assign to `roll` or take its address.

Both `CONST` and `LET` infer the type if you omit it. Here `roll` is a
`BYTE`. Writing `LET CARD roll=SYS.InputB()` [converts the result](06-expressions.md#converting-a-value)
after the call.

> **Try it.** Remove the `LET` line. In the two calculations, replace
> `roll` with `SYS.InputB()`. Run the program and enter 4. When it waits
> for another number, enter 2. Red has 14 marbles and Blue has 8.
> **Where did the two extra marbles come from?**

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

`CHAR` suggests a character. Its numeric range is the same as `BYTE`.
The distinction matters when passing a typed pointer. A `CHAR POINTER`
expects characters. A `BYTE POINTER` expects bytes.

`ADDRESS` holds a numeric address and `SIZE` holds a count or size.
Both are unsigned 16-bit integers on the Atari. Their widths depend
on the target computer.

Atari memory holds the least significant byte first. A `CARD` containing
`$1234` reads as `$34` at its address and `$12` one byte higher. An `INT`
whose two bytes are both `$FF` reads as −1. A `CARD` with the same bytes
reads as 65,535. Decimal fractions need a different representation. See
[real and fixed-point numbers](13-numbers.md).

## Which name is visible?

Search from the point of use outwards. First look in the innermost
`LET` or explicit block, then among parameters and routine locals, then
in the module or global declarations, and finally in the resident library.
A nearer declaration hides a more distant one. Two declarations in the same
scope cannot share a name.

### **Listing 5–2.** A temporary name inside a loop

```action
MODULE SCOPE
USE SYS

PROC Main()
  BYTE i
  LET points=10
  FOR i=1 TO 2 DO
    BEGIN
      LET points=points+i
      SYS.PrintBE(points)
    END
  OD
  SYS.PrintBE(points)
RETURN

ENDMODULE
```

```output
11
12
10
```

A loop or branch alone opens no scope. Put `BEGIN` and `END` inside it
to introduce one. A `LET` can appear among statements and lasts to the
end of its block or routine. In `LET points=points+i`, the right side
still sees the outer 10. The new name disappears at `END`.

Visibility and lifetime are different. On Atari, leaving a block hides
its ordinary local names. It does not reset their storage. See
[keeping state across calls](08-routines.md#keeping-state-across-calls).

## Choosing storage

Declare module variables before the routines that use them. Put local
declarations just after the routine header or a `BEGIN`, before statements.

| Declaration | What happens on an Atari |
| --- | --- |
| `BYTE shade` | Reserve one byte. Assign a value before reading it. |
| `BYTE shade=[82]` | Start the byte at decimal 82. |
| `BYTE shade=$02C6` | Name the existing byte at address $02C6. |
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

In a statement the same spelling can mean something else. Declare
`BYTE saved` and put `saved=lo` before `lo=0`. The assignment reads 232
and puts it in a separate cell. After the change `saved` still holds 232.

> **Try it.** Change the starting value to 511. Predict all three lines
> before running the program. Now try 512. The low byte goes from 255
> to 0 and the high byte goes from 1 to 2.
