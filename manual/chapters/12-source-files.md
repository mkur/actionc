# 12. Source files and directives

Start with one source file. Give it a module name when you want to use
qualified library names or share declarations with another file. Compile
the file that contains the entry procedure. This is the **root file**.

### **Listing 12–1.** Give the library a short name

```action
MODULE MESSAGE
USE SYS AS IO

CONST BYTE ROUNDS=3

PROC Main()
  LET last=ROUNDS-1
  IO.Print("LAST INDEX ")
  IO.PrintBE(last)
RETURN

ENDMODULE
```

```output
LAST INDEX 2
```

## Using a module

`MODULE MESSAGE` opens the named unit. `ENDMODULE` closes it. Write
the module name on the same line as `MODULE`. Place imports before the
declarations that use them. The program above calls two library routines
through a local name for `SYS`.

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
Part III covers [module lookup and visibility](../outline.md#18-modules-and-imports).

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

`DEFINE` supplies replacement text in quotes. In older source,
`DEFINE STRING="CHAR ARRAY"` lets `STRING label(16)` stand for an array
declaration. The replacement can contain several tokens. Read a use of
the name as though the replacement appeared there.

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

> **Try it.** Save Listing 12–1 as `message.act`. Compile it with
> `actionc --mode optimized --listing message.asm message.act`. Add
> `ORG $4000` above the module header and compare the two listings.
> The displayed last index is still 2.
