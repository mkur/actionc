# MIR6502 indexed masked byte updates with X and Y

Implemented · 23 December 2026 · [Implementation plan](archive/implementation-plans/mir6502/MIR6502_INDEXED_MASKED_UPDATES_IMPLEMENTATION_PLAN.md)
· [Current loop selector](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md)
· [Generated results](benchmarks/6502-loop-counters/README.md#generated-results)
· [Listing trials](benchmarks/6502-loop-counters/masked-updates.csv)

**Select the masked update first.** Reading the tables directly with
`AND table,X` and `ORA table,X` was sufficient for eight bobs at 50 Hz
on PAL. NTSC reached 60 Hz when X also survived row boundaries and the
compiler scratch byte received its final value once per sprite. Make
each improvement independently conditional. Keep ordinary Action! loops,
named locals, the current ABI, placement and demo defaults.

These results come from hand-edited MADS listings of the experimental
Action! compositor. They establish a target for the compiler. They do
not establish that every omitted store or reordered read is legal.

## The source and the target

The [demo](../samples/demoscene/unlimited-bobs.act) has a working-tree
alternative called `CompositeBobAction`. Its relevant source is reproduced
here so the proposal can be read from a clean checkout.

```action
dest=bobDestination
index=bobSpriteIndex
FOR row=1 TO BOB_HEIGHT DO
  FOR col=0 TO BOB_WIDTH_BYTES-1 DO
    mask=shiftedMasks(index)
    pixel=shiftedPixels(index)
    dest(col)=(dest(col) AND mask) OR pixel
    index==+1
  OD
  dest==+SCREEN_BYTES
OD
```

[Today's selector](../src/mir6502/materialize/cfg/rotated.rs) loads X
from the sprite index for each pair of table reads. It writes the two
results to locals, stages Y in scratch, loads the bitmap byte, applies
the two locals, stores the result and increments the memory index.
It already keeps the column in Y and uses a resident destination pair.

The proposed hot loop has one accumulator expression and two independent
byte counters. This is the measured eight-instruction body, using symbolic
names. The guard, initialization, row advance, outer test and exit stores
are outside this excerpt.

```asm
row     LDY #0
column  LDA (dest),Y
        AND shiftedMasks,X
        ORA shiftedPixels,X
        STA (dest),Y
        INX
        INY
        CPY #3
        BCC column
```

### What each change buys

The first draw includes all eight sprites and their position and status
work. The rates count newly published frames during active animation.
All rows use the same source parameters, tables and screen layout.

| Listing | Routine bytes | Cycles per sprite | Draw cycles | PAL fps | NTSC fps |
|---|---:|---:|---:|---:|---:|
| Current compiler, Y column | 84 | 2,884 | 25,615 | 25 | 30 |
| Carry X across rows, keep locals | 81 | 2,596 | 23,311 | uneven | 30 |
| Direct AND/ORA, memory index | 76 | 2,308 | 21,007 | 50 | 30 |
| Direct AND/ORA, X across rows | 73 | 2,020 | 18,703 | 50 | 30 |
| Direct AND/ORA, X across rows, scratch once per row | 75 | 1,956 | 18,191 | 50 | 30 |
| Direct AND/ORA, X across rows, scratch once per sprite | 75 | 1,881 | 17,591 | 50 | 60 |
| Omit scratch altogether, upper bound on savings | 71 | 1,876 | 17,551 | 50 | 60 |
| Handwritten compositor, separate control | 80 | 1,781 | 16,664 | 50 | 60 |

The direct operands save 12 cycles per byte in this layout. X saves
another six by replacing `LDX zp` and `INC zp` with `INX`. Moving 48
three-cycle scratch stores to one five-cycle initialization saves 139
cycles per sprite. The combined trial saved 8,024 cycles per draw and
nine bytes of linked code. Deleting the final scratch value would save
only 40 more cycles per draw. With X alone, PAL alternated irregularly
between one and two vertical blanks per update (1,017 and 1,489
intervals respectively).

## Three independent proofs

### 1. Read the bitmap first and consume both tables directly

This is a narrow extension to the [earlier order rule](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#choosing-the-register).
Match a single straight-line region with two absolute byte reads using
one unchanged X, two direct byte definitions and one indirect byte
read, AND, OR and store through the same complete pair and Y. Require
the exact reaching definitions and operand roles. Preserve the mask
before the pixel and the bitmap read before its store.

* The input reads mask, pixel, bitmap. The target reads bitmap, mask,
  pixel. Prove these three reads commute in this iteration. Admit only
  stable ordinary RAM, with disjoint bitmap and table footprints for the
  first implementation. Include the pointer fetches, any moved scratch
  store and each indexed access's possible page-crossing bus reads.
  Keep all addresses, widths and access counts for the three data reads
  and bitmap write. Never move a read across another iteration's store.
* The tables are writable arrays initialized at startup. Prove their
  placement and extent from the selected image. Do not infer immutability
  from their names or from the sample. Reject ordered or volatile memory,
  hardware, uncertain banks, observable concurrent access, intervening
  writes, calls, helpers, machine blocks and barriers.
* The named mask and pixel cells are source locals. Require address
  control, one defining store for each consumed value, no other use
  before redefinition, and no observable final or incoming value through
  any exit, alias or later invocation. Check actual physical readers,
  including other owners of shared lanes. In the trial, $E1 and $E2
  also serve other routines. Reuse [invocation lifetime evidence](../src/mir6502/parameter_homes/observations.rs)
  and [physical read checks](../src/mir6502/late_cleanup/scoped.rs).
  Retain the declarations and reservations. If either store matters,
  keep both locals and the original read order.

A bounded physical proof is needed here. The current [range projection](../src/mir6502/analysis/address_ranges.rs)
covers call arguments. For this loop, recognize a dominating unsigned
constant interval check on a coherent word followed by a copy to the
destination pair. Bind the compared bytes to the actual copied value.
The sample checks the high byte and reloads the word. Prove no intervening
write or volatile access can change it. Intersect the accepted edges,
require the rejected edges to bypass the region, and propagate the exact
row step and trip counts using checked wide arithmetic. Decline on wrap,
unknown bounds, alternate entry or a write that can reach the pair.
Use typed MIR identities and current edges throughout.

In Bobs the guard admits $1000 through $6BFF. The largest displacement
is 15 × 40 + 2 = 602, giving $6E59 as the highest accessed byte.
Check the full span, including gaps and any dummy reads, against RAM,
execution ranges and all dependencies. The post-final pointer increment
still occurs. It does not imply a seventeenth row of accesses.

The two 256-byte tables start at $810B and $820B. Admit every byte
index, including wrap. Check each declared extent and the possible
wrong-page reads below the base, starting at $8100 and $8200 here.
Use [ordinary global ranges and physical layout](../src/mir6502/analysis/record_bases.rs)
with the active runtime's RAM mapping. The existing retention RAM
query stops at $8000. Keep that limit for unknown pointers. A separate
proof for linked, RAM-backed data must account for the bus footprint
outside the declared object. Unknown mapping blocks this choice.

### 2. Carry a second byte through the enclosing loop

Extend the [rotated-loop analysis](../src/mir6502/analysis/counted_loops/rotated.rs)
with a bounded description of one entered inner loop and its enclosing
row loop. Recognize the inner region before replacing its memory latch,
then treat it as one region when checking the outer path. The row loop
itself retains its existing counter and comparison. Avoid a general
nested-loop allocator.

For zero-based row number r, column c, width W and initial table index
s, prove X = (s + r × W + c) modulo 256 and Y = c on entry to the
byte update. Y is the only inner exit test. X wraps like the source
BYTE and advances exactly once per executed update. Its initial value
need not be constant. Only Y restarts at a row boundary.

* Require one dominating index initialization after the guard, one
  unit increment on every inner path and no other induction uses except
  the matched reads and final writeback. Reject extra entries, early
  exits, skipped updates and divergent definitions. Check both private
  counters against their original identities and the selected map.
* Load X at the original initialization. Keep `INX` in the old increment
  position. Preserve both lanes and carry of the destination advance,
  the outer latch, the Y writeback on row exit and all register and
  flag requirements across the row transition.
* Write X to the original index home on the sole normal exit before any
  observation. The source leaves 48 added modulo 256. The incoming
  register values must be dead or reproduced. The new exit X is one
  greater than the last table index left in X by the old loop. Check
  that difference at successors, calls and forwarding or escaped entries.
  A summary that says X is clobbered alone cannot prove an exact live
  result. Preserve live A, Y and flags as well.
* If only the inner region is safe, consider loading X once per row
  and writing it back at row exit. Charge both operations. X alone in
  that form grew the measured routine by one byte. Reject that result.
  The original memory index remains eligible for direct AND/ORA.

### 3. Preserve the final staging byte at low cost

The old loop executes `STY scratch` before each bitmap read. The trial
uses $E3, shared with `BuildShiftedBobs.maskCarry`. A virtual temporary
with no further logical readers is insufficient evidence to delete its
physical output.

When no intermediate observation or conflicting write is possible,
collapse the stores to one write of the final byte, W − 1. Require a
nonempty, fully entered nest, the same staging home on every iteration
and the same last value on every normal path. Check logical and physical
reads, wider operands, pointer lanes, ABI, overlapping homes, asynchronous
observers and all operations between the new and original sites. A
rejected destination must leave scratch untouched.

In the preferred trial, `LDA #2` and `STA scratch` follow the guarded
index load and precede the original `LDA #1` for row initialization.
That next load redefines A and N/Z. If early placement is unsafe, a
single exit store is possible when the old state can be restored. The
exit trial reloads the final row and repeats its compare to reproduce
A and flags. It took 17,631 cycles per draw and also sustained 60 Hz.
Otherwise retain the per-byte store. Full deletion requires a separate
physical deadness proof and is unnecessary for the timing target.

## MIR contract and selection

Keep the work in MIR6502. It needs no new Action! syntax, SemIR facts,
NIR operation, home or ABI. The [existing indexed byte operation](../src/mir6502/ir.rs)
already carries the logical base and register. Extend the legal forms
of `BinaryDirectIndexedByte` for `Absolute { base, index: X }` with
`And` and `Or`, `carry_in: None` and `carry_out: Ignore`. Preserve the
existing add and indirect rules. Keep the existing post-home phase
restriction. Reject combinations with carry dependencies, invalid
registers or unresolved bases in the [verifier](../src/mir6502/verify.rs).

The operations read A, X and the indexed byte, replace A, write N/Z
and preserve X, Y, C and V. Audit [effects](../src/mir6502/analysis/effects.rs),
liveness, reaching values, cost and listing consumers. A read of the
base alone cannot certify the indexed extent. Add the absolute-X methods
to the [tracked emitter](../src/codegen/tracked_emitter.rs) using the
[existing encodings](../src/codegen/emitter.rs). Dispatch in
[MIR emission](../src/mir6502/emit.rs) with the normal relocatable
operand. Never narrow absolute indexing to wrapping zero-page indexing.
Update the [machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#counted-loop-facts-and-latch-selection)
when implementing these legal forms.

Use one local selection in the [late pointer transaction](../src/mir6502/materialize/pointer_retention.rs)
after the direct pair and shared-index edits settle. Retain the current
Y candidate as a fallback. Build alternatives from the same immutable
routine and physical map. Bound the choices to the two expression forms,
three X lifetimes and one best legal scratch placement per combination.
Share the range and machine facts. Validate the entire affected region, including
the outer paths. Never infer a fact from a half-edited candidate.
Use the normal generation, liveness and fused-producer checks. Apply a
winner atomically and rebuild facts before another selection.

**For this family, rank qualifying alternatives by conservative cycle
saving over the whole nest, then bytes and stable rule order.** This
changes the earlier size-first ranking locally. A 73-byte routine missed
every other NTSC frame while the 75-byte routine met the deadline.
Require every candidate to shrink the routine and save cycles against
the original memory loop, including any setup, restoration, pointer
carry, taken branches, possible crossings and branch expansion. Compare
like paths and cancel identical accesses only. Keep the current Y form
if no alternative beats it on cycles without growing that routine.
Leave unrelated size policies unchanged.

Keep the existing linked cost gate, frame and callee checks, verification
and [placement replay](../src/mir6502/late_cleanup/preservation.rs).
Recheck identities, ranges, alias proofs and the winner on each proposed
map. Reject a stale transaction. No per-alternative emission or placement
search. Report the chosen X lifetime, operand selection, scratch decision
and first failed proof for each rejected improvement. Count only the
selected attempt in results.

## Evidence and acceptance

The [12 trials](benchmarks/6502-loop-counters/masked-updates.csv) start
from `81ddf61f`, the workspace demo with `ACTION_COMPOSITOR=1`, MIR6502
standalone, eight sprites and origin $8000. MADS 2.1.8 reassembled the
control byte-for-byte. The edits keep the destination guard, bitmap
stride, row test and Y writeback. X lifetime `memory` reloads the index
per byte, `row` loads and saves it per row, and `sprite` replaces its
initial copy with LDX and saves X at normal exit. The `direct_and_ora`
column records whether both local round trips were removed. The scratch
column locates the remaining write. The row variant stores 2 immediately
after the column writeback. Omission is a measurement control.

CPU counts use the [existing call conditions](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#measurement-scope)
with both tables at page offset $0B. The first draw and the sprite calls
exclude interrupts and DMA. The entry-store trial also matched the
compiler control for all 256 initial indexes at $0FFF, $1000, $30FE,
$6BFF and $6C00. Checks covered ordered bitmap reads and writes,
guard bytes, the destination pair, row, column, index, scratch, A, Y,
flags and stack. On accepted paths X changed to the final index and
the two named local cells stopped receiving writes. Those differences
require the proofs above even if the image looks correct.

For frame timing, run Atari800 7.3.1 with the bundled XL AltirraOS,
BASIC off, screen refresh 1 and normal demo DMA. Break at the branch
immediately after the `frameReady` load in `FrameVbi`. Sample A at
5,100 consecutive vertical blanks per build and TV system. Count the
gaps between ready frames for the first four complete effects. Exclude
startup, screen clears separating effects and the final black publication
of each effect. The CSV counts one- and two-blank intervals. The
entry-store trial had 3,992 single intervals on PAL and 4,792 on NTSC,
with no doubles. These are emulator observations for this layout and OS.
They do not guarantee timing on other machines.

The optimization requires the following checks.

* Use independent [Action! and VM fixtures](../tools/vm-runtime-tests/tests/address_generation.rs)
  on cartridge and standalone. Keep the existing exact read-order check
  where the destination is unbounded. Add a guarded case with explicit
  expectations for the permitted read order and the unchanged bitmap
  access sequence. Test all starting bytes, short rows, carry and wrap,
  both rejected pages, the last admitted start and the next invocation.
* Change one proof at a time. Include a second entry, a skipped update,
  a live X across a row or after a tail call, a consumed flag, address
  exposure, a persistent mask, a scratch reader, an aliased table,
  a pointer lane overwrite, a stale guard and a dummy read outside RAM.
  Retain every independent legal saving when a stronger form fails.
* Qualify emitted opcodes, effects and rejected MIR forms, both gates
  off and on, reassembly at a second origin, LF and CRLF instrumentation,
  placement replay, unchanged ZP demand and compiler work. Recheck
  [other loop workloads](benchmarks/6502-loop-counters/README.md#qualification).
* Repeat the four-effect frame test with generated code. Keep the
  assembly default until the eight-bob build publishes on every active
  vertical blank on both systems and passes the memory and ABI checks.
  Changing the demo default is a separate decision.
