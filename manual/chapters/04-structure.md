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

`PROC Main()` begins a **procedure**, a group of statements that
does a job. This one calls a second procedure to print the greeting,
then finishes with `RETURN`.

Read `SYS.PrintE` as “the procedure `PrintE` in `SYS`.” The part before
the dot is the **qualifier**. The parentheses hold what you want
to print. The quotes mark the beginning and end of the text.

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

The final E ends the line. Omit it to keep printing on the same
line. For example, `SYS.Print("SCORE ")` followed by
`SYS.PrintCE(900)` gives SCORE 900. The space after SCORE is
inside the quotes.

> **Try it.** Insert `SYS.Print("1. ")` just above the call to
> `SYS.PrintE` in `Main`. The two calls give one line, `1. Hello, world!`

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

The file you give the compiler is the **root file**. Its last
procedure with code is the **entry procedure**. By convention you
call it `Main`. If you add another procedure with a body below
`Main`, the new procedure becomes the entry point. Adding a function
there leaves the entry point unchanged.

`Main` sets `score` to zero and prints it. How can `score` be
equal to itself plus ten? In the **assignment** `score=score+POINTS`,
read the right side first. Take the old score, add 10 and store the
result in the variable on the left. The second call to
`SYS.PrintCE(score)` now prints 10. The final `RETURN` leaves the
entry procedure.

> **Try it.** Start with `score=490`. The first line reads 490
> and the second 500. Keep that last hit in mind for
> [Chapter 7](07-control.md).

## Names and punctuation

Start a name with an English letter or underscore. Continue with letters,
digits or underscores. `score_2`, `Score_2` and `SCORE_2` name the same
thing. Letter case still matters inside text.

Keep keywords such as `BYTE`, `PROC` and `RETURN` for their language
roles. Some words, including `CASE` and `BEGIN`, have a special meaning
only in particular positions. [Appendix A](../reference.md#a-keywords-and-identifiers)
lists the keywords, built-in names and symbols.

| Mark | How to read it |
| --- | --- |
| `;` | Ignore the rest of the line. The prefix `;@actionc` introduces a compiler annotation. |
| `,` | Separate names of the same type, arguments or subscripts. |
| `()` | Group arithmetic, supply arguments, index an array or convert a value. |
| `[]` | Enclose initial data, a type’s fields or a block of machine bytes. |
| `.` | Select a member. In `SYS.Print`, look up `Print` in `SYS`. |
| `=` | Introduce a definition, assign a value or test equality, according to context. |

## Lines and spacing

Spaces and line breaks normally separate the parts of a statement.
You can wrap a calculation after an operator. For instance, these
two lines do the same addition as Listing 4–2.

```text
score=score+  ; add one hit
      POINTS
```

The comment ends at the line break. The addition continues on
the next line. Keep each name, number and compound operator intact.
A colon can separate two statements, as in `x=0 : y=0`.

A few lines carry structure. Keep the module name on the `MODULE` line.
Give `BEGIN`, `END`, the `ASM` header and `ENDASM` their own lines.
Write a complete `ORG` directive on one line.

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

When a player types 7, the Atari supplies a character code. How
do you turn it into seven points? Put the character directly in
`key` so you can run the test without typing anything.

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

The first line prints a number. The second prints the code for the
character in the Atari character set, ATASCII. The third prints a
one-character string. On screen, the first and third lines look alike.

The codes for the digits run consecutively from 48 through 57. The last
line subtracts the code for zero, leaving 55 − 48, or 7. With
keyboard input, first check that the character is a digit.
[Listing 16–6](16-variants.md#returning-a-variant-from-a-function)
uses `key<'0 OR key>'9` to reject characters outside the range.

> **Try it.** Replace `'7` with `'0`. Only the second and fourth lines
> change. The new values are 48 and 0.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`MODULE name`](#calling-the-system-library) | Put the name on the same line. Close the module with `ENDMODULE`. |
| `USE SYS` | Import the system library before declaring data or routines. |
| `SYS.PrintE(text)` | Qualify the procedure with its module name. This works even if a local name hides `PrintE`. |
| [`PROC Main()`](#where-execution-begins) | Put the entry procedure last in the root file. End the procedure with `RETURN`. |
| [`score=score+POINTS`](#declaring-constants-and-variables) | Calculate the right side with the old value, then store the result on the left. |
| [`score_2`](#names-and-punctuation) | Start with a letter or underscore. Digits may follow. Case makes no difference in names. |
| [`65`, `$41`, `'A`](#writing-literal-values) | Write the same byte in decimal, in hexadecimal or as a character. |
| `"A"` | Store the length followed by the character. Double a quote to include it in a string. |
