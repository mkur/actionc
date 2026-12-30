# 26. Machine code and inline assembly

Write 6502 instructions as bytes or in assembly language. In either
form you can refer to an Action! variable by name.

### **Listing 26–1.** Add one three ways

```action
MODULE TIMER
USE SYS

BYTE ticks=[40]

PROC Main()
  ticks==+1
  SYS.PrintBE(ticks)
  [$EE @ticks]
  SYS.PrintBE(ticks)
  ASM
    inc ticks
  ENDASM
  SYS.PrintBE(ticks)
RETURN

ENDMODULE
```

```output
41
42
43
```

## Reading a code block

In the declaration, `[40]` supplies data. In the procedure, `[$EE @ticks]`
is a **code block**. The processor executes its bytes as instructions.

`$EE` increments the byte at the following address. The compiler
fills in `@ticks` low byte first, even if [`ORG`](12-source-files.md#choosing-the-load-address)
moves the program. Write `<ticks` or `>ticks` for just the low or high
byte. Outside a routine, [`DATA`](../../docs/SYNTAX_EXTENSIONS.md#labeled-data-blocks)
gives a block of bytes a name.

## Writing the instruction by name

Put `ASM` and `ENDASM` on separate lines around NMOS 6502 instructions.
Here `lda #40` loads the immediate value 40 and `lda ticks` reads memory.
`ASM OPAQUE` blocks optimization across the code. The assembler still
checks the instructions.

Both blocks run in place. Execution continues at the next print call.
An `RTS` here would return from the surrounding routine.

## Comparing the three instructions

Save Listing 26–1 as `ticks.act`. Ask for a [listing](../../USAGE.md#mads-compatible-listings).

```sh
actionc --mode optimized --runtime standalone --listing ticks.asm ticks.act
```

Search `ticks.asm` for `INC.A global_TIMER_ticks`. In this build all three
forms produced the same bytes, `EE 00 30`. The last two bytes give
the address of `ticks`, `$3000`. Writing the instruction by hand saved no space.

> **Try it.** Replace `inc ticks` with `dec ticks`. The last line
> becomes 41. Which of the three bytes in the listing changed?

## How arguments reach the 6502

For a call to a machine routine, count **bytes** from left to right.
A `BYTE` uses one position. A `CARD`, `INT` or Atari pointer uses two,
low byte first. The first three bytes go into the processor registers
A, X and Y. The fourth goes into memory at `$A3`, the fifth at `$A4`
and so on through `$AF` in the traditional sixteen-byte area.

### **Listing 26–2.** Catch the incoming bytes

```action
MODULE REGISTERS
USE SYS

BYTE aByte,xByte,yByte,fourth

PROC Capture=*(BYTE player CARD score BYTE lives)
ASM
  sta aByte
  stx xByte
  sty yByte
  lda $A3
  sta fourth
  rts
ENDASM

PROC Main()
  Capture(7,900,5)
  SYS.PrintBE(aByte)
  SYS.PrintBE(xByte)
  SYS.PrintBE(yByte)
  SYS.PrintBE(fourth)
RETURN

ENDMODULE
```

```output
7
132
3
5
```

`=*` places the entry here in the program. This machine routine saves
the incoming registers before it does anything else. Its `RTS` returns
to the caller. The caller supplies three arguments and four bytes.

| Argument | Hexadecimal | Where it arrives |
| --- | --- | --- |
| Player 7 | `$07` | A |
| Score 900 | `$0384` | `$84` in X, `$03` in Y |
| Lives 5 | `$05` | `$A3` |

The caller leaves no spare copies of the register arguments at
`$A0` through `$A2`. Save any bytes you still need before another
instruction or call can replace them.

> **Try it.** Change the score to 256 and lives to 2. The four lines
> should read 7, 0, 1 and 2.

## Calling a routine at a fixed address

The Atari operating system supplies a central input/output routine,
CIO, at `$E456`. Its caller selects a channel by putting an offset in X.
Here is the declaration often used in Action! programs.

```text
PROC CIO=$E456(BYTE filler,offset)
```

This declaration has no body. It tells the compiler where to call and
which bytes to send. Compare it with `PROC Capture=*` in Listing 26–2.
There the program supplied the instructions. Here the OS supplies them.

Each channel has a sixteen-byte **input/output control block** (IOCB)
in memory starting at `$0340` for channel zero. For channel 2, the
offset is 2 × 16, or `$20`. The channel’s block starts at `$0360`.
Read the call `CIO(0,$20)` one argument at a time.

| Argument | Purpose |
| --- | --- |
| First byte, 0 | Occupies A so the offset goes into X |
| Second byte, `$20` | Selects the block at `$0340+$20` |

This explains the apparently useless first argument in older listings.
The call assumes the channel and its command are ready. For example,
a buffer transfer needs a valid address and length in the IOCB. The OS
returns a status in Y. An ordinary `PROC` call gives you no Action!
result for that register. Use the [system library](../../embedded/modules/sys.act)
for routine file operations.

## Naming a hardware register

A fixed address on a variable gives the program direct access to
that location. To change the background color partway down the screen,
give names to three registers.

```text
VOLATILE BYTE VCOUNT=$D40B
VOLATILE BYTE WSYNC=$D40A
VOLATILE BYTE COLBAK=$D01A
```

Read `VCOUNT` to find the vertical position in units of two scan
lines. Writing `WSYNC=0` makes the processor wait for horizontal
synchronization. A following `COLBAK=$34` changes the hardware
background color. The OS can replace that color from its copy in RAM
during vertical blank. For a steady color, change the OS copy at
`$02C8` (`OS.COLOR4`).

See [the rainbow program](../../samples/modules/rainbow.act) for
a complete loop using the hardware modules. In the
[fine scroller](../../samples/inline-asm-fine-scroll.act), look for
`lda #<dlist` and `lda #>dlist`. These load the low and high bytes of
an address, just as the compiler supplied two address bytes for `ticks`.

> **Before running machine code.** Check the addresses, the register
> conventions and the return path. Raw bytes can overwrite the program,
> unbalance the stack or jump into data. Try changes in an emulator first.
