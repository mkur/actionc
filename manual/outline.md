# Part III. Advanced types and modules

A record describes several fields that belong together. A **variant**
describes alternatives. A key event carries a code. A move event carries
two coordinates. The program can find out which kind arrived and give
names to just the values it needs.

### **Part III preview.** Read a move event

```action
MODULE INPUTDEMO
USE SYS

TYPE Event=VARIANT [NONE KEY [BYTE code] MOVE [INT x,y]]

PROC Main()
  LET eventNow=Event.MOVE(12,-3)
  CASE eventNow OF
  WHEN Event.KEY(k) THEN SYS.PrintBE(k)
  WHEN Event.MOVE(x,y) THEN SYS.PrintIE(x+y)
  WHEN Event.NONE THEN SYS.PrintE("IDLE")
  ESAC
RETURN

ENDMODULE
```

```output
9
```

Change the initializer to `Event.KEY(65)` to print 65. The name `k`
belongs to the key arm. The two coordinates belong to the move arm.
The following chapters are planned around these examples.

## 13. Real and fixed-point numbers

In the [decimal example](../samples/real-basics.act), `CONST REAL UnitPrice=1.25`
gives the price an exact decimal representation. Compare this with
[fixed-point scaling](../samples/fixed-point/README.md) for fast repeated
calculations.

## 14. Rectangular and embedded arrays

`CARD ARRAY matrix(3,4)` gives twelve words in three rows. The
[example](../fixtures/runtime/multidimensional/example.act) copies
`matrix(2,3)` into `image.pixels(1,2)`, an array inside a record.

## 15. Unions and storage views

A union can give the same bytes more than one interpretation. In the
[word example](../samples/union-views.act), `original.bytes(0)=$78`
changes the low byte of `original.word`. A saved `LET` snapshot keeps
the previous contents when the original changes.

## 16. Variants and pattern matching

Use a constructor such as `Event.KEY(65)` to build a value. A pattern
such as `Event.KEY(k)` extracts it. Follow the [matching guide](../docs/tutorials/VARIANTS.md)
from a simple event to nested alternatives, guards and exhaustive cases.

## 17. Generic types

`Option<BYTE>` can hold a byte or represent its absence. The
[generic types program](../samples/generic-types.act) combines an option
and an error result, then builds a tree with typed links in a fixed arena.

## 18. Modules and imports

Follow `USE DEMO.COLOR AS PALETTE` from the [root program](../samples/modules/project/main.act)
to a [public procedure](../samples/modules/project/demo/color.act).
Choose which names to export and how much of a module to open.

## 19. Interfaces and initialization

An imported module can expose a `PUBLIC PROC Init()` for runtime setup.
Call it from the entry procedure before other routines need its state.
The [modules tutorial](../docs/tutorials/MODULES.md#initialize-module-state)
shows how to keep the state private.

# Part IV. Programming the Atari

## 20. The Atari memory model

Locate code, data, screen memory and system variables. Plan around ROM,
reserved memory and the [selected runtime](../docs/tutorials/MODULES.md).
Read the addresses in a listing.

## 21. Text, ATASCII and screen codes

Distinguish a character sent to the editor from a byte written to the
display. Build strings with [named escapes](../docs/ATASCII_ESCAPES.md)
and lay out a screen buffer.

## 22. Graphics and color

Choose a graphics mode, set a palette and draw points and lines.
Move from a [plotted landscape](../samples/graphics/landscape.act)
to the packed pixels of a bitmap.

## 23. Sound and input

Choose a POKEY voice, change pitch and volume and silence the channels.
Read a stick, trigger or paddle. Compare a buffered keypress with a
[held key](../samples/reaction/lander.act).

## 24. Files, devices and CIO

Open a channel, select an access mode, transfer characters or numbers
and close the file. Check for end of file and handle device errors.
See the [system interfaces](../embedded/modules/sys.act).

## 25. Registers and interrupts

Access hardware with VOLATILE declarations and
[qualified register names](../samples/modules/rainbow.act).
Work with shadow registers, vertical blank and display list interrupts.

## 26. Machine code and inline assembly

Read a machine block, reference an Action! variable from assembly and
pass arguments to a routine at a fixed address. Trace the
[fine-scrolling example](../samples/inline-asm-fine-scroll.act).

# Part V. Library reference

## 27. The system library

Look up [SYS routines](../embedded/modules/sys.act) by task. Find the
parameter types, return value, side effects and runtime availability
for text, files, memory, graphics, sound and controller input.

## 28. Mathematics

Select a [MATH routine](../embedded/modules/math.act), choose a rounding
rule, convert between representations and compare signed
[integer shifts](../docs/INTEGER_SHIFTS.md) with fixed-point scaling.

## 29. Atari hardware and OS modules

Find OS variables, device registers and constants in
[ATARI.OS](../embedded/modules/atari/os.act), ANTIC, GTIA, PIA and POKEY.
Distinguish read and write meanings at shared addresses.

## 30. Devices and expanded hardware

Read a [disk sector](../samples/sio/README.md), open a
[FujiNet stream](../samples/fujinet/README.md) and detect a
[VBXE board](../samples/vbxe/README.md). Check device requirements
and handle an unavailable peripheral.

# Part VI. Practical programming

## 31. Making a program fit

Budget bytes for data, code and runtime routines. Inspect a load file,
compare a cartridge build with a [standalone program](../samples/standalone/standalone-runtime.act)
and reserve room for screen buffers.

## 32. Loops and arithmetic on the 6502

Move work out of a loop, trade calculation for a table and choose an
index width. Compare listings and measure a change with the
[benchmark programs](../samples/benchmarks/README.md).

## 33. Porting a cartridge program

Preserve text encoding and original addresses, establish a working
compatibility build and modernize one routine at a time. Follow the
[Toolkit](../samples/toolkit/README.md) and
[TOMS Navigator](../samples/tn/README.md) ports.

## 34. Worked programs

Precompute animation frames in [Boing](../samples/reaction/boing.act),
restore a background with XOR in [Lander](../samples/reaction/README.md)
and follow the organization of [Mr. Robot](../samples/mr-robot/README.md).

# Appendices

## A. Keywords and identifiers

Reserved words, contextual names and differences between profiles.

## B. Operator precedence

Binding order, associativity and parenthesized equivalents of common expressions.

## C. Sizes, ranges and conversions

Scalar ranges, pointer sizes by target, widening, truncation and signedness.

## D. Library index

An alphabetical lookup by routine name, module, signature and runtime.

## E. Errors and recovery

Compiler diagnostics, [runtime codes](../docs/ATARI_RUNTIME_ERRORS.md) and OS status values.

## F. Differences from Action! 3.6

[Cartridge behavior](../surveys/probes/original-compiler/MANUAL_CROSSCHECK.md),
intentional differences and migration advice.

## G. Modes and targets

Atari modes and runtimes, [65816](../docs/MIR65816_EMISSION_CONTRACT.md),
[MC68000](../docs/MIR68K_CHECKPOINT.md) and [Amiga](../docs/AMIGA.md) support.

## H. Known limits

Unchecked operations, resource limits and features restricted to particular builds.

## I. Command-line options

[Compiler flags](../USAGE.md), [runner options](../docs/ACTIONC_RUN.md)
and [source annotations](../docs/ACTIONC_ANNOTATIONS.md).

## J. Example programs

[Programs by topic](../samples/README.md) with build settings, hardware requirements and expected results.
