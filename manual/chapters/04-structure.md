# 4. Modules and program structure

Where did `PrintE` come from in the [first program](../guide.md)?
It belongs to the system library, `SYS`. Here’s the same greeting
with the library named in the program.

### **Listing 4–1.** Give the greeting a module name

```action
MODULE HELLO
USE SYS

PROC Main()
  SYS.PrintE("Hello, world!")
RETURN

ENDMODULE
```

```output
Hello, world!
```

## Calling the system library

A **module** groups declarations and routines under one name.
`MODULE HELLO` names the module in this file. `ENDMODULE` closes it.
Place `USE SYS` before the declarations and routines to import the
system library. The compiler already knows where to find it.

Read `SYS.PrintE` as “the procedure `PrintE` in `SYS`.” The part before
the dot is the **qualifier**. It tells you where to look for the
procedure.

The compiler makes traditional routines such as `PrintE` available
by their short names. That’s why the three-line greeting works too.
From here on, the examples use `USE SYS` and spell out `SYS.PrintE`
so you can see which module supplies each call.

| Call | What it prints before ending the line |
| --- | --- |
| `SYS.PrintE("READY")` | A string |
| `SYS.PrintBE(7)` | An unsigned byte |
| `SYS.PrintCE(900)` | An unsigned word |
| `SYS.PrintIE(-2)` | A signed word |

Omit the final E to continue on the same line.

> **Try it.** Bring the greeting from [Chapter 3](../contents.md#3-reading-a-name-from-the-keyboard)
> into `HELLO`. Replace the whole procedure, keeping the module header
> and `ENDMODULE`. Use `SYS.InputS(name)`, `SYS.Print` and `SYS.PrintE`.

## Declaring constants and variables

Each target is worth ten points. Your score changes with every hit,
but the value of a target stays the same. Save this program in a new
file and run it to see the score before and after the first hit.

### **Listing 4–2.** Score the first hit

```action
MODULE SCOREBOARD
USE SYS

CONST CARD POINTS=10
CARD score

PROC Main()
  score=0
  SYS.PrintCE(score)
  score=score+POINTS
  SYS.PrintCE(score)
RETURN

ENDMODULE
```

```output
0
10
```

The two lines above `PROC Main()` are **declarations**. Both use
`CARD`, the Action! type for an unsigned word.

- `CONST CARD POINTS=10` gives the number 10 a name. `POINTS` is a
  **constant**. Its value stays fixed while the program runs.
- `CARD score` reserves space for a number. `score` is a **variable**.
  The program can store a new number there whenever you hit a target.

## Where execution begins

The file you give the compiler is the **root file**. Execution starts
at the **last procedure that emits code in that file**. Here that’s
`Main`. The name is a convention. A following function leaves the entry
point unchanged. A following procedure with a body becomes the new
entry point.

`Main` sets `score` to zero and prints it. In the **assignment**
`score=score+POINTS`, the Atari first adds 10 to the current score.
It then stores the result back in `score`. The same call to
`SYS.PrintCE(score)` now prints 10. The final `RETURN` leaves the
entry procedure.

> **Try it.** Score a second hit by repeating `score=score+POINTS` and
> `SYS.PrintCE(score)` just before `RETURN`. Change `POINTS` to 25 and
> run the program again. The three scores should be 0, 25 and 50.

## Names and punctuation

Start a name with an English letter or underscore. Continue with letters,
digits or underscores. `score_2`, `Score_2` and `SCORE_2` name the same
thing. Letter case still matters inside text.

Keep keywords such as `BYTE`, `PROC`, `IF` and `RETURN` for their language
roles. Some newer words, including `CASE` and `BEGIN`, acquire a special
meaning only in particular positions. Choose names that make their role
clear even when read in isolation.

| Mark | How to read it |
| --- | --- |
| `;` | Ignore the rest of the line. The prefix `;@actionc` introduces a compiler annotation. |
| `,` | Separate names of the same type, arguments or subscripts. |
| `()` | Group arithmetic, supply arguments, index an array or convert a value. |
| `[]` | Enclose initial data, a type’s fields or a block of machine bytes. |
| `.` | Select a member. In `SYS.Print`, look up `Print` in `SYS`. |
| `=` | Introduce a definition, assign a value or test equality, according to context. |

## Lines and spacing

Spaces and line breaks normally separate tokens. You can wrap a long
calculation after an operator and put a short `IF` on one line. Keep each
name, number and compound operator intact. Indentation helps the reader
see nesting. The closing words `FI`, `OD` and `END` tell the compiler.
A colon can separate two statements, as in `x=0 : y=0`.

A few lines carry structure. Keep the module name on the `MODULE` line.
Give `BEGIN`, `END`, the `ASM` header and `ENDASM` their own lines.
Write a complete `ORG` directive on one line. A comment always ends at
the line boundary.

> **Reading a diagnostic.** If the compiler points at the first word of
> the next line, check the preceding line for an unfinished expression,
> a missing parenthesis or an open quote.

## Writing literal values

A **literal** gives a value directly in the source. Decimal `65`, hexadecimal
`$41` and the character `'A` all give the same byte. The apostrophe consumes
the next character. There is no closing apostrophe. An apostrophe followed
by a space gives a space. Two apostrophes together give one apostrophe.

Double quotes enclose a string. `"A"` contains a length byte followed by
one character. `""` is an empty string. Double a quote inside a string to
include it, as in `"Say ""GO"""`. A semicolon inside quotes is data.

An [ATASCII escape](../../docs/ATASCII_ESCAPES.md) starts with a backslash
and a left brace. `'\{RETURN}` gives one end-of-line byte, `$9B`.
`"A\{RETURN}B"` contains three characters. `\{SCREEN:A}` inside a string
gives the display code for A. Use ordinary ATASCII with the print routines.

## Numbers, characters and strings

A player types the digit 7. The Atari’s text input routine returns a
character code. Before you can add seven to a score, you need to turn
that code into a number.

### **Listing 4–3.** Three ways to write a seven

```action
MODULE DIGITS
USE SYS

PROC Main()
  CHAR key
  key='7
  SYS.PrintBE(7)
  SYS.PrintBE(key)
  SYS.PrintE("7")
  SYS.PrintBE(key-'0)
RETURN

ENDMODULE
```

```output
7
55
7
7
```

The first line prints a number. The second prints the number assigned to
a character in the Atari character set, ATASCII. The third prints a
one-character string. On screen, the first and third lines look alike.

The codes for the digits run consecutively from 48 through 57. The last
line subtracts the code for zero, leaving 55 − 48, or 7. Before doing
this with a real keystroke, test `key>='0 AND key<='9`. A letter also
has a code and the subtraction alone would accept it.

> **Try it.** Replace `'7` with `'0`. Only the second and fourth lines
> change. The new values are 48 and 0.

## Words to recognize

This table groups common words by job. For an alphabetical list with
modern additions such as `OWN` and `VOLATILE`, see [Appendix A](../reference.md#a-keywords-and-identifiers).

| Job | Words |
| --- | --- |
| Declare data | `BYTE` `CHAR` `CARD` `INT` `ARRAY` `POINTER` `TYPE` `RECORD` |
| Calculate | `MOD` `LSH` `RSH` `AND` `OR` `XOR` |
| Choose | `IF` `THEN` `ELSEIF` `ELSE` `FI` |
| Repeat | `DO` `OD` `FOR` `TO` `STEP` `WHILE` `UNTIL` `EXIT` |
| Define a routine | `PROC` `FUNC` `RETURN` |
| Organize the source | `DEFINE` `INCLUDE` `SET` `MODULE` |

A local name can hide a short library name such as `PrintE`. Writing
`SYS.PrintE` selects the library procedure. See
[which name is visible](05-variables.md#which-name-is-visible).
