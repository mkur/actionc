# 27. Machine code and inline assembly

You can write 6502 instructions as bytes or use assembly language, as in `inc ticks`.

### **Listing 27–1.** Add one three ways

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
byte. You can also [store an address in a data block](#addresses-in-data).

## Writing the instruction by name

Put `ASM` and `ENDASM` on separate lines around NMOS 6502 instructions.
Here `lda #40` loads the immediate value 40 and `lda ticks` reads memory.
`ASM OPAQUE` blocks optimization across the code. The assembler still
checks the instructions.

Both blocks run in place. An `RTS` here would return from `Main`.

## Comparing the three instructions

Save Listing 27–1 as `ticks.act`. Ask for a [listing](../../USAGE.md#mads-compatible-listings).

```sh
actionc --wait-for-key --listing ticks.asm ticks.act
```

Find `INC.A global_TIMER_ticks` in `ticks.asm`. All three forms give
`EE 11 30`. The last two bytes locate `ticks` at `$3011`, just after the
17 bytes for `--wait-for-key`. Omit that option and `ticks` moves to `$3000`.

> **Try it.** Replace `inc ticks` with `dec ticks`. The last line
> becomes 41. Which of the three bytes in the listing changed?

## How arguments reach the 6502

For a call to a machine routine, count **bytes** from left to right.
A `BYTE` uses one position. A `CARD`, `INT` or Atari pointer uses two,
low byte first. The first three bytes go into the processor registers
A, X and Y. The fourth goes into memory at `$A3`, the fifth at `$A4`
and so on through `$AF` in the traditional sixteen-byte area.

### **Listing 27–2.** Catch the incoming bytes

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
which bytes to send. Compare it with `PROC Capture=*` in Listing 27–2.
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

## Addresses in DATA

The [flight path in Listing 9–4](09-arrays.md#plotting-an-enemy-flight-path)
holds 32 heights in a byte array. Suppose a 6502 routine expects
one byte for the number of heights followed by two bytes for
the address of the table. How can you put those three bytes
together before you know where the table will be?

Use `DATA` at module level to name a block of writable bytes.
You can mix numbers and addresses in the block. The compiler
fills in each address when it lays out the program.

### **Listing 27–3.** Read four points along the flight path

```action
MODULE QUARTERS
USE SYS

TYPE Wave=[
  BYTE count BYTE POINTER samples
]

DATA curve=[32 @sine]
DATA sine=[
  4 5 6 6 7 7 8 8
  8 8 8 7 7 6 6 5
  4 3 2 2 1 1 0 0
  0 0 0 1 1 2 2 3
]

PROC Main()
  BYTE i
  LET w=Wave POINTER(@curve)
  LET height=w.samples
  LET quarter=w.count RSH 2
  FOR i=0 TO 3 DO
    SYS.PrintBE(height(i*quarter))
  OD
RETURN

ENDMODULE
```

```output
4
8
4
0
```

`@curve` and `@sine` each give the address of the first byte
in a block. You can refer to `sine` before its declaration.
If the heights start at `$3140`, the [field layout rules in Chapter 11](11-records.md#fields-and-layout)
give the following bytes for the `Wave` record at `@curve`.

| Offset | Byte | Meaning |
| --- | --- | --- |
| 0 | `$20` | 32 samples |
| 1 | `$40` | Low byte of the address |
| 2 | `$31` | High byte of the address |

`w` points to the record. `height` points to the samples. Shifting
the count right two places divides it by four. The loop reads
samples 0, 8, 16 and 24, starting in the middle and passing through
the crest, the middle again and the trough.

In a `DATA` block, integers from 0 to 255 take one byte and those
from 256 to 65535 take two. A full address takes two on the 6502.
There’s no automatic count byte. The 32 in `curve` is the count
you supplied. See [Labeled Data Blocks in `docs/SYNTAX_EXTENSIONS.md`](../../docs/SYNTAX_EXTENSIONS.md#labeled-data-blocks).

> **Try it.** Replace `[32 @sine]` with `[32 <@sine >@sine]`.
> The two parts of the address are now explicit. The output stays
> the same.
