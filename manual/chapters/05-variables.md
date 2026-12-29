# 5. Variables, constants and scope

A high score changes as you play. The points for one target are fixed.
The score at the start of a round is known only when the round begins.
These three numbers call for three different declarations.

### **Listing 5–1.** Keep the opening score

```action
CONST CARD BONUS=50
CARD score=[100]

PROC Main()
  LET opening=score
  score==+BONUS
  PrintCE(opening)
  PrintCE(score)
RETURN
```

```output
100
150
```

## Three kinds of name

**A variable** names storage. `CARD score=[100]` reserves a two-byte cell
and gives it an initial value. `score==+BONUS` adds to that cell. You can
write `CARD score,recordScore` to declare two cells of the same type.
Initialize each one you intend to read.

Declare shared variables before the routines that use them. Put local
declarations immediately after the routine header or at the start of
a `BEGIN` block, before executable statements.

**A constant** names a value the compiler can calculate. `CONST CARD BONUS=50`
allocates no cell. Use the name in array sizes, initial data and calculations.
Entries are evaluated from left to right. `CONST BYTE ROWS=4,LAST=ROWS-1`
therefore gives `LAST` the value 3. Omit the type to infer it. Calls and
reads of variables cannot supply constant values.

**A binding** gives one result a local name. The program evaluates the
right side of `LET opening=score` once when it reaches that statement.
Changing `score` leaves the saved value alone. A later `LET opening=opening+1`
introduces a new name. The right side still sees the previous one.
Assignment to a `LET` name and taking its address are errors.

Use `LET CARD opening=score` to request a particular type. The conversion
takes place after evaluation. [Chapter 6](06-expressions.md) shows why the
position of a conversion matters.

## Choosing storage

| Declaration | What happens on an Atari |
| --- | --- |
| `BYTE shade` | Reserve one byte. Assign a value before reading it. |
| `BYTE shade=[82]` | Start the byte at decimal 82. |
| `BYTE shade=$02C6` | Name the existing byte at address $02C6. |
| `shade=82` in a routine | Store 82 each time this statement runs. |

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

Atari memory holds the least significant byte first. A `CARD` containing
`$1234` reads as `$34` at its address and `$12` one byte higher. An `INT`
whose two bytes are both `$FF` reads as −1. A `CARD` with the same bytes
reads as 65,535. Decimal fractions need a different representation. See
[real and fixed-point numbers](../outline.md#13-real-and-fixed-point-numbers).

## Which name is visible?

Search from the point of use outwards. First look in the innermost
`LET` or explicit block, then among parameters and routine locals, then
in the module or global declarations, and finally in the resident library.
A nearer declaration hides a more distant one. Two declarations in the same
scope cannot share a name.

### **Listing 5–2.** A temporary name inside a loop

```action
PROC Main()
  BYTE i
  LET points=10
  FOR i=1 TO 2 DO
    BEGIN
      LET points=points+i
      PrintBE(points)
    END
  OD
  PrintBE(points)
RETURN
```

```output
11
12
10
```

A loop or branch alone opens no scope. Put `BEGIN` and `END` inside it
to introduce one. Write ordinary declarations first. A `LET` can appear
among statements and lasts to the end of its block or routine. Each pass
here starts with the outer 10. The inner value disappears at `END`.

Visibility and lifetime are different. On Atari, leaving a block hides
its ordinary local names. It does not reset their storage. See
[keeping state across calls](08-routines.md#keeping-state-across-calls).
