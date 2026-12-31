# 12. Source files and directives

The [greeting in Chapter 4](04-structure.md#calling-the-system-library)
imports `SYS`. You can bring in your own modules the same way. Compile
the file that contains the entry procedure. This is the **root file**.

### **Listing 12–1.** Print the last index

```action
MODULE MESSAGE
USE SYS

CONST BYTE ROUNDS=3

PROC Main()
  LET last=ROUNDS-1
  SYS.Print("LAST INDEX ")
  SYS.PrintBE(last)
RETURN

ENDMODULE
```

```output
LAST INDEX 2
```

## Using a module

`MODULE MESSAGE` opens the named unit. `ENDMODULE` closes it. Write
the module name on the same line as `MODULE`. Place imports before the
declarations that use them. The examples use the first form below.
The other two spellings change how you refer to the imported procedures.

| Import | Write the call as |
| --- | --- |
| `USE SYS` | `SYS.PrintE("READY")` |
| `USE SYS AS IO` | `IO.PrintE("READY")` |
| `USE ALL FROM SYS` | `PrintE("READY")` |

An import gives access to public names. It does not run the module.
If a library needs setup, call its initialization procedure explicitly.
Use `PUBLIC` on declarations other modules need. The entry procedure
can remain private.

For a separate file named `demo/color.act`, give the module the name
`DEMO.COLOR`. In the root file, `USE DEMO.COLOR AS PALETTE` makes
`PALETTE.Advance()` available if the procedure is public. Read
[the caller](../../samples/modules/project/main.act) beside
[the implementation](../../samples/modules/project/demo/color.act).
Part III covers [module lookup and visibility](18-modules.md).

A plain file needs no opening or closing words. In older programs a
line containing just `MODULE` starts another section of global
declarations. Both sections share a namespace. A bare `MODULE` has
no `ENDMODULE`.

## Including source text

`INCLUDE "tables.act"` brings a fragment into the current source.
Relative filenames start in the directory containing the including file.
For a host file, the loader recognizes traditional Atari device prefixes
such as `D:` in `INCLUDE "D:TABLES.ACT"`. Keep the filename’s case
consistent with the file on disk.

Use an include for a list of declarations or routines that belongs to
the surrounding file. It shares the surrounding namespace. Repeating an
include can declare the same name twice. A named module with its own
interface belongs in a separate file reached with `USE`.

## DEFINE and CONST

`DEFINE` supplies a definition in quotes. For example,
`DEFINE STRING="CHAR ARRAY"` lets `STRING label(16)` stand for an array
declaration. The cartridge manual describes a general text substitution.
`actionc` recognizes particular uses, including type aliases. A numeric
`DEFINE` cannot take the place of a `CONST` in a bracketed initializer.

For a number use `CONST`, as in Listing 12–1. A constant has a type and
participates in expression checking. For a value read or calculated at run
time, use `LET` or a variable. Do not put quotation marks around numeric
expressions in a `CONST` declaration.

## Choosing the load address

Atari programs normally start their first load segment at `$3000`.
When a program reserves that region for a display or a data buffer,
choose another free range. Write `ORG $4000` on a line of its own
before the named module header. The directive takes a constant expression
and may occur once in the root file. An included fragment cannot set it.

The compiler chooses the origin in this order.

1. An explicit command-line option such as `--origin 0x4000`.
2. The root file’s `ORG` directive.
3. An address inferred from traditional code-pointer `SET` directives.
4. The default origin.

Older listings often pair `SET $E=$4000` with `SET $491=$4000`.
These refer to the cartridge compiler’s code pointer and code base.
`SET` supplies a compiler setting. To write to memory during execution
use an assignment through a declared address or pointer.

Changing the origin moves generated code and data with it. Fixed
addresses stay fixed. The load address and the starting procedure can
have different addresses. Inspect both in the [generated listing](../../USAGE.md).

> **Try it.** Save Listing 12–1 as `message.act`. Use the
> [first build command](../guide.md#run-it-on-your-atari) with `message.act`
> in place of `hello.act` and add `--listing message.asm`. Then put
> `ORG $4000` above the module header and compile again. Which addresses
> changed? The displayed last index is still 2.

## Splitting a working program

Here’s how an older program might share a score printer between games.
The bare `MODULE` starts a new section in the same file. The calls to
`Print` and `PrintCE` use the traditional short names.

### **Listing 12–2.** A shared score printer

```action
DEFINE BONUS="50"

PROC ShowScore(CARD points)
  Print("SCORE ")
  PrintCE(points)
RETURN

MODULE
CONST CARD WIN=900
CARD best=[WIN]

PROC Main()
  Print("BONUS ")
  PrintBE(BONUS)
  ShowScore(best+BONUS)
RETURN
```

```output
BONUS 50
SCORE 950
```

The compiler reads `BONUS` in the calculation as 50. Inside the
quoted heading the word BONUS remains ordinary text. The bare
`MODULE` lets us introduce `best` after a procedure. The printer
receives a parameter, so it can also work in a game that calls its
high score something else.

## Making two files

Save the listing as `game.act`. Move the four lines from `PROC ShowScore`
through its `RETURN` into `show.act` beside it. In `game.act` put this
line where the procedure used to be.

```text
INCLUDE "show.act"
```

Compile `game.act` as before. The compiler encounters `ShowScore`
before its call and the last procedure is still `Main`. If a second
game includes the same file, it gets its own copy of the printer.
An include can itself include a file. Resolve each relative path
from the file containing that particular `INCLUDE`.

> **Try it.** Replace the first line with `CONST BYTE BONUS=50`.
> The display stays the same. Change `WIN` to 750 and build again.
> This time only the second line changes.
