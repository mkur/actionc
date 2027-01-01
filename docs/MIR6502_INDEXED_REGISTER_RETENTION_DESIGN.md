# MIR6502 indexed byte copies and register retention

Partially implemented · Atari 6502 · Cartridge and standalone

Ordinary sequences of indexed stores can reuse Y when the intervening
instructions preserve both Y and its source byte. The standard forward
effect fit the 60-cycle budget in pure Action! even before these changes.

The [mirrored routine](#action-raster-routine) saves and restores pixels.
The original Action! trial peaked at **163 cycles**. The hand-written
sequence reached 59. Commit `429b89b6` preserves the mirrored GTIA 10
demo and its VM test for reproducing these measurements.

The [static byte array design](MIR6502_STATIC_BYTE_ARRAY_UPDATES_DESIGN.md)
extends this approach to masked updates where two derived indices occupy
X and Y and the loop counter stays in memory.

## Standard Kefrens bars

Keep the GTIA mode 10 palette, wave tables, two alternating screen rows
and four-byte stroke. Draw all 96 pairs forward. Remove `MoveFold`, the
saved bytes and the reverse loop. Each interval below ends with a write
of zero to `WSYNC`. The table shows the largest cycle count over 256
frames at the default origin with compiler `5f35eadf`. Both runtimes
gave the same results at `-O2` and `-O3`.

| Loop | Even | Odd |
| --- | ---: | ---: |
| `FOR row=0 TO ROWS-1`, wait after each copy | 72 | 46 |
| `DO`, increment before the second wait, test after it | 66 | 52 |
| `FOR row=0 TO ROWS-1`, wait before each copy | 57 | 61 |
| `DO`, wait before each copy, stop on byte wrap | **57** | **59** |
| Hand-edited third build with redundant Y loads removed | **48** | **52** |

Moving the waits splits the table lookup and loop control across two
lines. Move the final lead-in wait from `Run` to the top of `Raster`'s
loop, wait again before painting the odd copy and issue one final wait
after the loop. This keeps the first stroke and the total wait count
unchanged.

For the fourth build, `PrepareFrame` writes `positions(0..95)` at
`$59A0..$59FF`. A second array view starts at `$5900`. Start the byte
counter at `256-ROWS` and read the column through that view. After the
second wait, increment the counter, paint the odd copy using the same
column, then test `UNTIL row=0`. The wrap saves the two-cycle comparison
with 96. The 890-byte standalone XEX matched every pixel on all 192
visible lines in 417 consecutive PAL frames and 501 NTSC frames in
Atari800.

### A local improvement

In the third build each group of four stores reloads Y from `$E4` four
times. The indexed stores cannot reach that byte, Y is unchanged and
the next immediate load replaces N and Z. Removing the last three
`LDY` instructions from each group saves nine cycles per line. The
last table row measures that edit to the linked XEX, with the branch
displacement repaired. The first load after each wait stays in place.

The [reload analysis](../src/mir6502/materialize/machine_value_census.rs#L67)
now records fixed ordinary RAM array spans to prove disjointness from a
placed zero-page index. It still checks address wrap, aliases, observable
reads and live flags. This needs no loop recognition or knowledge of
`WSYNC`.

## What mirroring adds

ANTIC reads one 40-byte row while the CPU paints the other. One stroke
covers four bytes. The first scanline saves the left two bytes and updates
one copy. The second saves the right two bytes from the other copy and
updates it. At the fold, the program repeats the last pair of lines and
then restores the covered bytes in reverse order.

The row advances once per pair. Its column comes from `positions(row)`
and stays fixed for both lines. Assigning Y to the row and X to the
column makes all three operations cheap.

| Action! operation | Candidate instructions |
| --- | --- |
| `LET x=positions(row)` | `LDX positions,Y` |
| `saved0(row)=even0(x)` | `LDA even0,X` then `STA saved0,Y` |
| `even0(x)=saved0(row)` | `LDA saved0,Y` then `STA even0,X` |

### Measured limits

The following measurements used compiler `5f35eadf` with the working
GTIA mode 10 version of the demo, the default origin and standalone
runtime. Each cell gives the **largest even / odd interval** during
256 frames. Balanced and speed gave the same results. The VM checked
every row and counted CPU cycles without DMA stalls or wait time.
Each 114-cycle scanline reserves 40 cycles for playfield data, three for
the display list, nine for refresh and two for headroom.

| Implementation | Paint | Reflect |
| --- | ---: | ---: |
| Action! with fixed zero-page indices | 156 / 144 | 215 / 182 |
| Action! with a zero-page temporary for each copy | 104 / 92 | 117 / 84 |
| Action! with private locals and the early comparison below | 156 / 163 | 162 / 138 |
| Hand model with direct copies and index reloads | 96 / 86 | 98 / 66 |
| Hand model keeping X and Y, comparing after the wait | 63 / 54 | 55 / 42 |
| Hand model comparing early, loading X via `LDA` and `TAX` | 61 / 58 | 57 / 42 |
| Hand model comparing early, using `LDX` and `TYA` / `CMP` | 59 / 60 | 57 / 42 |
| Hand model comparing early, using `LDX` and `CPY` | **59 / 58** | **55 / 42** |
| Demo's inline assembly | 57 / 56 | 53 / 40 |

The hand models are executable instruction choices tested through inline
assembly. They establish feasibility. The first three rows show what
the compiler generated in the original trial. The hand models
and Action! write zero to `WSYNC`. The demo writes whatever is in A.
The compiler must preserve the value specified by the source.

## Where the pointer comes from

For `saved0(row)=even0(x)`, optimized NIR and initial MIR retain both
static bases, both byte indices and the unit element size. The original
[phase trace](MIR6502_PHASE_TRACING.md) reported `indexed-byte-copy`
applied. After the same-base case, the [generic copy selector](../src/mir6502/materialize/indexes.rs#L1317)
built the destination in `$AA/$AB` before trying a direct indexed source.
An ordinary [indexed write](../src/mir6502/materialize/indexes.rs#L4346)
already has a direct form, but it uses Y, the register used by the source
read as well.

For the first copy in the fixed zero-page trial, building the destination
takes 29 cycles. The load, resetting Y and indirect store take another
15. With the destination index captured first, the following sequence
takes 15 cycles in total, or nine if X and Y already hold the indices.
The load stays on the same page in this example.

```asm
    LDY row
    LDX x
    LDA even0,X
    STA saved0,Y
```

### Select both addresses together

Add a candidate to the existing typed byte-copy selection before the
general pointer expansion. Keep the two bases and indices visible to
the loop selector through the chosen indexed loads and stores. Apply
the same addressing rules as [indirect byte stores](MIR6502_INDIRECT_BYTE_STORES_DESIGN.md).

- Require an adjacent byte load and store of its result, with no lost
  uses. Resolve both bases to fixed or relocatable objects. Initially
  require unit stride, unsigned byte indices and representable offsets.
  Keep symbol identity, addends and relocations through emission.
- Preserve destination evaluation before the source and the actual
  source read before the write. A saved index remains a snapshot.
  Re-reading its cell requires proof that nothing could have changed it.
  Overlapping arrays are legal when the same byte transactions happen
  in the same order. Check aliasing separately before reusing a value
  across stores.
- Prove both registers available, including implicit uses, live flags
  and any displaced [scratch definitions](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md).
  Preserve byte wrap before widening. Never exchange absolute indexing
  for a zero-page mode that wraps the address at `$FF`.
- Start with ordinary data. Retain the current path for unproved index
  widths, dynamic pointers, volatile elements, unsafe incidental bus
  reads or any failed proof. Keep the existing single-index choice when
  both operands can share it.

This improvement can ship independently. The 96-cycle paint interval
shows why it cannot solve the raster loop on its own.

## Keep one counter and one derived index

Use the [existing loop register selector](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md)
after physical home placement. Try the current plan, Y as counter with X
as column, and the reverse assignment where legal. The column has a
single definition per iteration and dies before the next lookup. This
bounds the search to two assignments, with no global register allocator,
additional source annotations or new NIR operation.

1. **Recognize the loop.** Extend the [byte loop analysis](../src/mir6502/analysis/counted_loops.rs#L621)
   to describe a unit step with an equality or inequality test against
   a runtime byte. Retain the exact bound read, the tested value before
   or after the step, the branch polarity and the entry guard. The paint
   loop executes at least once. The restore loop can execute zero times.
   Keep byte wrap and the original termination test. A runtime bound
   alone proves neither a trip count nor a safe address range.
2. **Prove the register contents.** Track the reaching counter definition
   on every entry and backedge. Capture the column once. Check every
   explicit and implicit use, join, flag dependency, scratch use and
   clobber through its last consumer. For the first version, keep the
   region single-entry and call-free. Decline unknown effects, helpers,
   inline machine blocks and incompatible joins.
3. **Preserve observable storage.** Begin with private, unexposed bytes.
   A fixed zero-page address is externally observable unless proved
   otherwise. Apply the [storage access contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
   and check physical overlap at the current layout. Write back live
   values before any observation, including a later invocation. In
   particular, the row at paint exit feeds the fold and descending loop.
   Prove the handoff or charge the store and reload.
4. **Select the complete candidate.** Follow the existing
   [order for publishing callee summaries](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md#checked-order).
   Select eligible leaves after zero-page remapping and before the first
   publication. Recheck layout and published guarantees after subsequent
   changes. If a loop plan fails, retain independently valid local copies.

### Machine instructions

Cross-register loads and direct memory comparisons with X are implemented.
The [mode D loop](../samples/demoscene/kefrens.act) compares its row counter
with the immediate bound 96.

| Operation | Selection and proof |
| --- | --- |
| `LDX table,Y` or `LDY table,X` | [Indexed loads](../src/mir6502/emit.rs#L2945) read the index and one byte of memory, define the other register and N/Z, and preserve A, C and V. Same-register indexed loads are invalid. Page crossings cost one extra cycle. |
| `CPX bound` | [Flags-only comparisons](../src/mir6502/emit.rs#L6667-L6694) accept an immediate, zero-page or absolute byte. Preserve A and both indices, define N/Z/C, and keep the bound read at its original site. |
| `CPY bound` | Immediate bounds use CPY. Direct memory operands still use TYA followed by CMP. |

### Captured limit in X

[Register selection](../src/mir6502/materialize/limit_register.rs) can keep
a private byte in X across several blocks. The right time to choose X
depends on how the byte is loaded.

**Indirect reads at routine entry.** A leaf with the ordinary Action
byte result ABI can use X before parameter forwarding and publication
of callee register facts. Keep the indirect read at offset zero and
replace its spill store with TAX. Require a single entry with no incoming
edges, an unconditional jump to the unsigned test, and no other uses
of the private cell. Reject calls, barriers, machine code, explicit X
preservation and any use or clobber of X after the entry block.
The [comparison rule](../src/mir6502/materialize/compare_branch.rs#L4272-L4320)
requires A, N and C to be dead on both successors before changing
`counter <= limit` to `CPX counter` with a carry-set branch. Callers
then see the selected register effects from the first analysis.

**Direct loads after spill coloring.** A single physical spill can hold
successive limits. Check every definition and use before retiring
the cell. Select at most one such cell per routine.

* Each entry must end with a direct byte load and store to the spill,
  then jump unconditionally to the test. LDX reads the same byte at
  the original point. Require X to be dead there.
* Follow the spill's liveness through every branch and backedge. Reject
  entry-live or exposed storage, additional uses, calls, machine blocks,
  barriers and any path that uses or clobbers X during that lifetime.
* The header reloads A and performs an unsigned byte comparison. If
  both outgoing paths can discard A, compare X directly with the counter.
  Otherwise TXA restores the original value before CMP. Treat A and X
  as observable at return.

The entry value remains a snapshot even when the body changes the source.
This choice requires no zero-page reservation and grants no additional
sharing across callbacks.

**Pointer copies in indexed scans.** When parameter forwarding uses X
for the high byte of a scratch pair, [pointer retention](../src/mir6502/materialize/pointer_retention/direct.rs)
can use the resident pair directly. For a read in a later block, require
an entry store of X to the high byte, a stable X and no other writes to
that physical byte on any path. Keep the Y load and the indirect read.
The usual scratch liveness and physical observer checks still apply.

## Keep the comparison on the right scanline

In the Action! trial, `done=(row=foldRow)` precedes `ANTIC.WSYNC=0`.
Only the loop branch consumes `done`. If the Boolean has no observable
storage use, the branch can consume Z directly.

```asm
    INY
    LDA #0
    CPY foldRow
    STA WSYNC
    BNE paint
```

`LDA #0` must precede `CPY` because it overwrites Z. `STA` preserves
Z. Testing the bound after the wait costs 63 / 54 cycles. Putting the
four-cycle comparison before the wait yields 59 / 58. These plans have
the same total. Their worst scanlines differ.

| Steady paint interval | Cycles for the measured placement |
| --- | ---: |
| Taken branch 3, column lookup 4, two saves 18, four immediate writes 28, zero and wait 6 | 59 |
| Two saves 18, four immediate writes 28, increment 2, load zero 2, compare 4, wait 4 | 58 |

When the column dies and A is free, a fallback can use `LDX #0`, `TYA`,
`CMP foldRow`, `STX WSYNC` and `BNE paint`. It just fits at 60 cycles
on the second line. Loading the column through A costs two extra cycles
on the first line and misses the deadline even with `CPY`.

### Separate memory ordering from CPU state

[Volatile lowering](../src/mir6502/lower.rs#L1692) now emits
[`WriteVolatileByte`](../src/mir6502/ir.rs#L867) for a direct, source-fixed
byte store. The absolute form carries an explicit register and encodes
as one instruction without hidden address calculation. Fixed zero-page
RAM retains its A-only contract. Generic barriers retain their current
effects. The [loop selector](../src/mir6502/materialize/cfg/table_indices.rs)
can keep captured data in X and Y across these writes. Moving a comparison
across a wait remains outside this selection.

- Keep the full memory fence and exactly one ordered write of the
  specified byte to the specified address. Invalidate memory-derived
  facts as before. Never remove, combine or move device accesses, or
  assume that writing a register updates ordinary RAM.
- Model the exact register read and preserved CPU registers and flags
  of the selected store. A captured value can survive even if its
  source in memory can no longer be reused. Prove that the retained
  value itself is still the one the program requires.
- Teach the loop selector to admit only that proved operation. Keep
  the branch tied to its exact same-block flag producer. Reject any
  possible intervening write to the tested flag, including one hidden
  in an expansion. A source comparison **after** the wait stays there
  unless a separate proof permits the change.

The [pseudo-machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md)
specifies the ordered store and register effects. SemIR continues to own evaluation order and volatile
meaning. NIR keeps its current typed loads, stores and control flow.

## Implementation and acceptance

1. **Index reloads.** Check repeated stores to fixed and relocatable
   arrays with disjoint and overlapping index storage. Preserve volatile
   reads, live flags and reloads after unknown writes.
2. **Direct copies.** Test distinct and equal indices, overlapping views,
   reads that could change an index, byte wrap, wider indices and unsafe
   bus accesses. Check the selected MIR and the final machine code. A
   simple static copy should need neither a pointer pair nor a helper.
3. **Register instructions.** Test legal and rejected load and compare
   forms, live A and flags, zero-page placement, relocation and page
   crossings. Verify that measurement and emission agree.
4. **Loop selection.** Cover ascending and descending runtime bounds,
   zero-trip entry, counter wrap, aliases, observable final values,
   conflicting register users and nontrivial exits. Exercise a second
   workload such as copying pixels from one table into several planes.
5. **Ordered stores and branches.** Test a private comparison on each
   side of a volatile write, a live Boolean with another consumer, and
   an intervening flag clobber. Assert the exact device address, value,
   count and order. Keep calls, opaque machine blocks and unproved
   indirect effects conservative.

Follow the [optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations)
for selection. Charge code size, initial loads, exit stores, branch
reach and possible page crossings at the final layout. Prefer a plan
that improves both size and cycles across goals. The demo checks each
interval independently. A smaller total cannot justify a missed
scanline in that test.

**Reproducing the mirrored comparison.** Use the sample and VM test
from `429b89b6`. At the default origin, compile the following source
with MIR6502 for cartridge and standalone at `-O2` and `-O3`. Verify
all 192 scanlines and the palette on every frame of the 256-frame
cycle. Check setup, both waits at the fold, display restoration and
the 60-cycle maximum. Compare the linked XEX in PAL and NTSC emulation
with the reference image sequence to catch dropped frames and tearing.
Keep `-Os` in the correctness and size comparisons.

## Action! raster routine

In a copy of the mirrored GTIA mode 10 sample, replace `PROC Raster()`
through its final `RETURN` with the declarations and routine below.
Keep `PrepareFrame`, `MoveFold` and `Run` unchanged. Each array view
starts at a constant offset from the same row. This isolates register
selection from the separate problem of proving that `x+1` cannot wrap.

```action
BYTE ARRAY even0(WIDTH-1)=EVEN_LINE+1
BYTE ARRAY even1(WIDTH-2)=EVEN_LINE+2
BYTE ARRAY even2(WIDTH-3)=EVEN_LINE+3
BYTE ARRAY even3(WIDTH-4)=EVEN_LINE+4
BYTE ARRAY odd0(WIDTH-1)=ODD_LINE+1
BYTE ARRAY odd1(WIDTH-2)=ODD_LINE+2
BYTE ARRAY odd2(WIDTH-3)=ODD_LINE+3
BYTE ARRAY odd3(WIDTH-4)=ODD_LINE+4

PROC Raster()
  BYTE row,done
  row=0
  DO
    BEGIN
      LET x=positions(row)
      saved0(row)=even0(x)
      saved1(row)=even1(x)
      even0(x)=$87
      even1(x)=$65
      even2(x)=$43
      even3(x)=$24
      ANTIC.WSYNC=0
      saved2(row)=odd2(x)
      saved3(row)=odd3(x)
      odd0(x)=$87
      odd1(x)=$65
      odd2(x)=$43
      odd3(x)=$24
      row==+1
      done=(row=foldRow)
      ANTIC.WSYNC=0
    END
  UNTIL done
  OD
  IF row=lastRow THEN RETURN FI
  row==-1
  ANTIC.WSYNC=0
  ANTIC.WSYNC=0
  WHILE row#lastRow DO
    BEGIN
      LET x=positions(row)
      even0(x)=saved0(row)
      even1(x)=saved1(row)
      even2(x)=saved2(row)
      even3(x)=saved3(row)
      ANTIC.WSYNC=0
      odd0(x)=saved0(row)
      odd1(x)=saved1(row)
      odd2(x)=saved2(row)
      odd3(x)=saved3(row)
      ANTIC.WSYNC=0
      row==-1
    END
  OD
RETURN
```

To reproduce the baseline, save the resulting module as `kefrens-action.act`
and inspect `Raster` in the listing.

```sh
cargo run --release --bin actionc -- --mode mir6502 --runtime standalone \
  -O2 --listing kefrens-action.asm -o kefrens-action.xex kefrens-action.act
```

The private-local baseline produced a 1,349-byte XEX and the same
156 / 163 paint and 162 / 138 reflection timings on both runtimes at
`-O2` and `-O3`. Both fold waits were within 30 cycles. To measure a
build that exceeds 60 cycles, use a temporary copy of the VM test with
that module as input. Record the maximum cycles between consecutive
`WSYNC` writes for painting, the fold and reflection, separating even
and odd lines. Allow for the slower raster in the timeout guards and
retain the image checks. Keep the production test's limits intact.
