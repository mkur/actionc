# Byte loop endings and displaced byte indices in MIR6502

> **Historical evidence.** See the [follow-up results](release/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

26 December 2026 · `a746c6e3` · Atari 6502 · `-Os`
· [Design](../../MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md)
· [All 62 images](images.csv) · [Reproduction](REPRODUCE.md)

**Start with two small changes for TN.** Branch back on the carry
that the loop guard already established, and use `INY` or `DEY` for
small offsets on a byte index. Together they save **20 bytes per TN
image** and 173 bytes across 25 images. A general simplification of
unsigned comparisons against one brings that to **327 bytes across
27 images**. It helps the benchmark suites, MrRobot and Lander.
TN gets the same 20 bytes either way.

The largest single TN opportunity is the filename copy in `Handle`.
It saves a further **14 bytes with both index reads preserved**, or
**16** if one read can serve both accesses. All four matches come
from that one source pattern in TN and TNDBG. Treat it as a separate
decision. The other gains need no change to pointer handling.

These are linked experiments on the current compiler's selected layouts.
No optimizer changes were made. A production pass could change placement,
outlining, branch sharing or loop rotation.

## What shrinks

Savings are bytes **per image**. The first three columns split the
recommended general rules into disjoint contributions. The comparison
rule gets priority when two rules compete for the same guard.

| Program | Carry | Compare with one | Y steps | Total | With one-read copy |
|---|---:|---:|---:|---:|---:|
| TN and TNDBG | 12 | 0 | 8 | **20** | **36** |
| MrRobot | 2 | 4 | 5 | **11** | 11 |
| Full and compatibility suites | 0 | 34 | 6 | **40** | 40 |
| Nongraphics suite | 0 | 14 | 6 | **20** | 20 |
| Boing and byte rotate fixture | 0 | 0 | 3 | **3** | 3 |
| Lander | 0 | 2 | 0 | **2** | 2 |
| MUSIC, both PMG demos and SORT.DM2 | 1 | 0 | 0 | **1** | 1 |
| Plasma, cart only | 1 | 0 | 0 | **1** | 1 |
| Other 35 images | 0 | 0 | 0 | 0 | 0 |
| **Matrix total** | **61** | **176** | **90** | **327** | **391** |

Cart and standalone agree wherever both were built. Plasma and Bobs
have one build each. The 32 release images contribute 201 of the 327
bytes across 21 images. The 30 extra images contribute 126 across six.
The three suite variants share code, as do the PMG demos and MUSIC.
The six suite builds alone account for **200 bytes**. The remaining
56 images save 127 bytes. A zero means no qualifying site in this scan.

| XEX | Control cart / standalone | General rules | With two reads | With one read |
|---|---:|---:|---:|---:|
| TN | 8,864 / 8,878 | 8,844 / 8,858 | 8,830 / 8,844 | 8,828 / 8,842 |
| TNDBG | 11,506 / 11,520 | 11,486 / 11,500 | 11,472 / 11,486 | 11,470 / 11,484 |

## 1. Shorter loop endings

The [loop inventory](loops.csv) starts with 479 backward absolute
jumps to the original MIR successor. Of those, 234 end a block with a
byte update. At 111 sites a single update follows the fallthrough of
a carry branch. **83** pass the entry and reach checks.

At `Print` in TN cart the control has this ending. The last line can
be `BCC loop` with displacement −25.

```asm
        LDA i
        CMP #$FF
        BCS done
        INC i
        JMP loop
```

On fallthrough carry is clear. `INC` leaves it clear. This preserves
the guard, both counter reads, the read-modify-write instruction and
all architectural outputs. Even if the byte becomes `$FF` between
the test and `INC`, the original jumps back after wrapping to zero.
A `BNE` would exit incorrectly. In the reverse direction `BCC` leaves
carry set on fallthrough and `DEC` preserves it, so `BCS` works.
The proof also covers a register update in Plasma and a different
guard in MrRobot's `TakeItem`.

| Guard before update | Seen | Carry branch fits | Too far | Other entry |
|---|---:|---:|---:|---:|
| Compare counter with `$FF`, increment | 64 | 58 | 6 | 0 |
| Compare counter with one, decrement | 38 | 22 | 16 | 0 |
| Other carry guards | 9 | 3 | 0 | 6 |

Six `Sieve1028` sites have another entry into the update. They cannot
rely on the preceding guard. Reach is signed from the new branch end.
TN's `Copy` needs −141, TNDBG's needs −255 and MrRobot's `DrawRow`
needs −167. None of the joint trials brings these into range.
All 12 TN successes survive, including three in `Window`.

### The more valuable descending case

Where an immediately preceding `LDA` set Z, `CMP #1 / BCC` can become
`BEQ`. The inverse `CMP #1 / BCS` becomes `BNE`. Require an unsigned
byte comparison, no alternate entry and dead C, N and Z differences on
both successors. Keep the existing branch target and polarity relative
to the tested value, including branches around a `JMP`.

This saves two bytes even if the back edge must remain absolute.
Among the 38 descending sites, 34 qualify and four have live flags.
**22 overlap** the carry rule. Removing the compare also removes the
proof about carry, so keep the absolute jump there. The narrow loop
total is `83 − 22 + 34 × 2 = 129` bytes.

The [wider scan](compares.csv) found **114** such compare/branch
pairs. Ten lack a preceding load in the same block and 16 have live
flags. The 88 remaining sites include the 34 above and 54 more,
including `Room.Unpack`, `Play.Jump` and `Lander.Play`. Together with
the remaining 61 carry branches this gives **237 bytes**. Adding
the 90 bytes from short Y adjustments gives 327.

### Register alternative

`LDX i / INX / BEQ done / STX i / BNE loop` saves two bytes in
total at an ascending site. It leaves `$FF` in memory on exit.
It changes A, X and carry, removes a read and replaces a memory
read-modify-write. It needs ordinary stable storage, no observable
bus effects, and proof that callers can tolerate any newly clobbered
registers. Local liveness alone does not establish those facts.

The conservative register trial substitutes this sequence at 50 of
the 58 in-range ascending sites. It adds only **one byte per site**
over carry branching. TN gains ten further bytes. Keep carry branches
in `Instr` and `FindNext` under the audit's conservative return policy.
`Instr` also has a genuine X input at the header for the high pointer
byte. Defer this extension unless the existing caller and storage
proofs cover it cheaply.

## 2. Constant offsets in byte indices

The [index inventory](indices.csv) follows immediate byte additions and
subtractions in selected MIR into a move to Y, indexed address
materialization or an address advance. It includes both signs and
absolute and indirect accesses. It does not search arbitrary expressions
through spills, calls or block boundaries.

**38 short adjustments in 16 images** save 90 bytes. For a direct
load, replace `LDA i / CLC / ADC #1 / TAY` with `LDY i / INY`.
One, two and three steps save three, two and one bytes respectively.
Use `DEY` for subtraction. If A already holds the index, `TAY / INY`
saves two bytes. Y wraps modulo 256 before the 16-bit base is added.
Changing the base instead gives the wrong address at wraparound.

The load must permit the new addressing mode and preserve the original
read. Check that the old A, carry and overflow results are dead.
The final Y, N and Z agree under the compiler's binary arithmetic
contract. TN gains three bytes each in
[Range and InputLine](../../../samples/tn/modern/LIB.ACT#L779)
and two in [Init](../../../samples/tn/modern/LIB.ACT#L982).
MrRobot's `Number` uses −1 and −2. Boing's `MakeTools` uses +1.

Of the **104** candidates, four use a complete pointer advance, discussed
below. The other 62 exclusions are 18 with live outputs in `PrintResult`,
16 without a size win, 14 scaled indices, 12 parts of word arithmetic
including eight outlined occurrences, and two call arguments. In
particular, TN's `Draw`, `TagAll` and `SetWin` use scale two. An
eight-bit step cannot replace their full address calculation.

### A larger saving in one source pattern

[Handle](../../../samples/tn/modern/TN.ACT#L1134) assigns
`s(i-2) = fname(i)`. The current 25 bytes after base capture subtract
two, advance `$AA/$AB` by the resulting byte, read `i` again, load
the source, reset Y and store. The following **11 bytes** retain the
two reads in order. The first selects the destination and the second
selects the source.

```asm
        LDY i
        LDX i
        LDA fname,X
        DEY
        DEY
        STA ($AA),Y
```

The **nine-byte** version omits `LDX i` and loads `fname,Y`.
It requires both reads to agree. TN declares
[i at $E0](../../../samples/tn/modern/LIB.ACT#L21) as an ordinary
byte. Both trials require the original base capture, a dead scratch
pair afterwards, dead changed flags and index registers, and ordinary
memory where the changed indexed-store bus cycles are unobservable.
They retain the source read before the destination write. The
[two-read form](cpu.csv) also passed an injected change of `i` between
the reads. The test covers the changed value. Interrupt timing remains untested.

A separate trial keeps Y across the five adjacent stores in
`SaveIterations` after checking the whole 256-byte destination range
against the offset cell. This saves **24 bytes instead of six**.
All six occurrences share one support routine. It contributes no TN
bytes. Defer a general cross-store reuse analysis.

## Verification and implementation order

All control hashes matched the [branch-sharing release](../6502-branch-destinations/release/production.csv).
MADS assembled 62 controls and 105 distinct changed images from LF and
CRLF listings at two origins. Every result matched independent relocation.
The shifted MUSIC trials needed a [display-list correction](REPRODUCE.md#music-listing)
in the audit copies. Fresh compilation at the second origin confirmed
both controls.

The [CPU checks](cpu.csv) passed **210,902 paired executions** over
all distinct changed artifacts, including all 256 byte values, page
crossings and intervening changes. In the general trial five of the
61 new back branches cost one extra cycle on the taken path because
they crossed a page. The remaining 56 were cycle neutral. The short
Y sequences saved zero to four cycles. The two filename variants
saved 18 and 21 cycles respectively.

All [32 TN and TNDBG runs](timings.csv) passed the maintained VM
checks with stubbed I/O on both runtimes. Panel stack usage peaked at
ten bytes. The general trial moved TN's copy arena to `$5960` and
`$596E`. Opening 64 files cost 1,042 extra cycles on cart and 214 on
standalone, at most 0.15%. Swap was unchanged. These are size choices.
The other programs received local CPU checks at changed sites, with
no whole-program execution claim.

1. For TN, prioritize the carry branch and short Y steps. Decide
   carry reach in [branch relaxation](../../../src/mir6502/emit.rs#L537)
   with one incoming edge, no pinned jump or protected entry and the
   original target block. Recheck final layout and loop pricing.
2. Generalize the compare-with-one simplification in MIR6502 before
   choosing carry branches. Use the existing
   [machine liveness](../../../src/mir6502/analysis/machine_liveness.rs)
   for both this rule and the Y steps. Preserve fused producer identities.
   Avoid a new full-image trial per site.
3. For a further TN reduction, evaluate the filename pattern using
   existing [indexed addresses](../../../src/mir6502/ir.rs#L1257).
   Prefer the two-read form when stability is unknown and X is free.
   Keep the register-counter and cross-store variants separate.
