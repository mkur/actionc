# 4. Program structure and notation

A program is a sequence of declarations and routines. Start with the names
the routines share. Follow them with the routines themselves. Put the
procedure that starts the program last.

### **Listing 4–1.** Score a round

```action
MODULE SCOREBOARD
USE SYS

CONST BYTE POINTS=10

CARD FUNC Score(BYTE hits)
RETURN(CARD(hits)*POINTS)

PROC Main()
  LET hits=7                 ; Seven targets fell
  SYS.Print("SCORE ")
  SYS.PrintCE(Score(hits))
RETURN

ENDMODULE
```

```output
SCORE 70
```

## Where execution begins

Read the listing from `PROC Main()`. The Atari loads the executable and
starts the **last procedure that emits code in the root file**. The name
`Main` is a convention. A following function does not become the entry
point. A following procedure with a body does.

`LET` gives the number of hits a name. `SYS.Print` writes the quoted
characters, including the space after SCORE. To call `SYS.PrintCE`, the
program first calls `Score`. The function receives a copy of 7 and returns
the product. `PrintCE` writes the unsigned decimal number and ends the
line. The final `RETURN` leaves the entry procedure.

## Reading the file from the top

`MODULE SCOREBOARD` names this unit. `USE SYS` makes the system library
available as `SYS`. The constant and the function belong to the module.
The parameter `hits` belongs to `Score`. It has no connection to the name
`hits` in `Main` other than the value passed by the call.

A single file can also start directly with declarations or a procedure.
Unqualified library names such as `PrintE` are available in that form.
[Chapter 12](12-source-files.md) describes the two file layouts.

> **Try it.** Rename `Main` to `Play` and change the argument of `Score`
> to `hits+1`. The program still starts in the same place and prints 80.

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

## Lines and spacing

Spaces and line breaks normally separate tokens. You can wrap a long
calculation after an operator and put a short `IF` on one line. Keep each
name, number and compound operator intact. Indentation helps the reader
see nesting. The closing words `FI`, `OD` and `END` tell the compiler.

A few lines carry structure. Keep the module name on the `MODULE` line.
Give `BEGIN`, `END`, the `ASM` header and `ENDASM` their own lines.
Write a complete `ORG` directive on one line. A comment always ends at
the line boundary.

> **Reading a diagnostic.** If the compiler points at the first word of
> the next line, check the preceding line for an unfinished expression,
> a missing parenthesis or an open quote.
