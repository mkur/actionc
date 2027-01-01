# Implementation plan for MIR6502 static byte array updates

Implemented · Atari 6502 · Cartridge and standalone
· [Design](MIR6502_STATIC_BYTE_ARRAY_UPDATES_DESIGN.md)
· [Mode D measurements](KEFRENS_MODE_D.md#timing-and-checks)
· [Mode E measurements](../experiments/kefrens-mode-e/README.md#can-the-compiler-reach-60-cycles)

## Results

All seven steps are implemented in MIR6502. The language, ABI, SemIR
and verified NIR are unchanged. The measurements below use the input
and whole-routine timing convention described under [baseline](#measured-baseline).
At the default origin both runtimes and all three presets give the same
final code sizes and cycle counts for the three operations.

| Routine | Fixed bytes | Fixed cycles | Relocatable bytes | Relocatable cycles |
| --- | ---: | ---: | ---: | ---: |
| `CopyOne` | 13 | 24 | 13 | 24 |
| `CopyOther` | 21 | 35 | 21 | 35 |
| `SetFlags` | 27 | 43 | 27 | 43 |

The two source forms for a shared subscript differ. With `LET k=i`
both accesses use the same capture. In `newFlags(i)=oldFlags(i)` the
compiler still issues both reads of the fixed cell and uses the distinct
index sequence. The four consecutive copies in the mode E loop needed
one `LDY` and four pairs after step 3. That sequence took 39 cycles.
The final version already has the column in Y and takes 36.

The independent 96-record flags loop justified steps 5–7. After step 4
the routine occupied 45 bytes and took 5,674 cycles. A VM-tested model
used 37 bytes and 4,522 cycles. Generated code matched it, including
the stores of the two named locals. Reusing the Y value tested by
`CPY #96` on the back edge brought the total to **4,237 cycles** in
the same 37 bytes. The counter still ends at 96.

The [VM address tests](../tools/vm-runtime-tests/tests/address_generation.rs)
also exercise unaligned tables, overlapping views, repeated slots,
empty loops, early exits and a volatile port whose writes trigger
changes to the input tables.
With both lookup tables starting at page offset 255, each lookup
crosses a page 95 times. The expected total rises by 190 cycles.
The [test harness](../tools/vm-runtime-tests/tests/support/indexed_reads.rs)
adds the page penalty from the executed instructions because the
pinned VM charges the base cost for indexed reads.

The [mode E test](../tools/vm-runtime-tests/tests/kefrens.rs) separately
checks the 60-cycle deadline. The Action! implementation with both masks
and explicit `x` and `y` writes reached **60 / 57** cycles. Writing zero
at every wait still takes **62 / 59**. See the [experiment](../experiments/kefrens-mode-e/README.md#measurements)
for the intermediate builds and emulator checks.

The original plan and its acceptance criteria follow.

## Baseline and independent example

Use a packed flags table to exercise the three selections independently
of graphics. Add the cases to the [VM address tests](../tools/vm-runtime-tests/tests/address_generation.rs).

```action
BYTE i=$4F00,j=$4F01
BYTE ARRAY oldFlags(256)=$5000,newFlags(256)=$5100,
           keep(256)=$5200,bits(256)=$5300

PROC CopyOne()
  LET k=i
  newFlags(k)=oldFlags(k)
RETURN

PROC CopyOther()
  newFlags(i)=oldFlags(j)
RETURN

PROC SetFlags()
  LET k=i
  LET m=j
  newFlags(k)=(newFlags(k) AND keep(m))%bits(m)
RETURN

PROC Main()
  CopyOne()
  CopyOther()
  SetFlags()
RETURN
```

### Measured baseline

At `38b345b9` the VM measured **whole routines** from entry through
`RTS`, excluding the caller's `JSR`. Both runtimes and all three presets
gave the same results at the default origin. For the relocatable build,
omit the four array addresses and keep `i` and `j` fixed.

| Routine | Fixed bytes | Fixed cycles | Relocatable bytes | Relocatable cycles |
| --- | ---: | ---: | ---: | ---: |
| `CopyOne` | 30 | 48 | 30 | 48 |
| `CopyOther` | 33 | 52 | 33 | 52 |
| `SetFlags` | 49 | 76 | 45 | 70 |

The temporary VM harness seeded each array before every call. For
array number `a` (0–3 in declaration order) and offset `n`, use the
low byte of `59*n + 73*a + 19`. The harness checked array access order
and all 1,024 array bytes for the four combinations of 0 and 255 and
for 37 and 181 in both orders. Add partially overlapping views and a
page crossing to the permanent tests.

Both copies end in `STA ($AA),Y` and the logical operands pass through
zero page. In `CopyOne` the two addresses use one byte definition.
Also compile `newFlags(i)=oldFlags(i)`. It can lower to two loads of
`i`. Preserve independent reads unless a separate proof establishes
that one can be removed.

Record initial MIR, [rewrite decisions](MIR6502_PHASE_TRACING.md),
linked instructions, XEX bytes and cycles before and after each change.
Keep the origin and inputs fixed for comparisons. Measure a second placement
that crosses a page. Report results for `-Os`, `-O2` and `-O3` on both
runtimes under the [existing cost policy](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations).

## 1. Copy one byte with a shared index

Add a candidate in [indexes.rs](../src/mir6502/materialize/indexes.rs).
Try it in [analyzed_index_rewrite_candidate_at](../src/mir6502/materialize.rs)
after the specialized rules and before the generic pointer expansion.
Route it through [indexed_byte_copy_plan](../src/mir6502/rewrite/pilots.rs)
and the checked rewrite driver. Keep the current expansion available
when selection or validation fails.

Require an adjacent byte load and store, two ordinary static RAM bases,
unit strides and one captured unsigned byte index. Account for all uses
of removed definitions, live registers, flags and observable scratch.
Preserve addends, byte wrap before widening and the original read before
the write. Check incidental bus reads as well as effective addresses.

**Done when** `CopyOne` uses `LDA oldFlags,Y` and `STA newFlags,Y`
without building a pointer for fixed and relocatable arrays. Extend the
[copy tests](../src/mir6502/materialize/indexed_copy_tests.rs) with live
results, hardware addresses, wide indices, scaled elements and dynamic
pointers. Confirm the existing adjacent-element guard still rejects wrap.

## 2. Allow distinct source and destination indices

Reuse the same address proof. Prepare the destination in Y, then the
source in X. Preserve evaluation order and reject a plan that overwrites
an input, live register or flag. Give the two cases distinct trace names.

**Done when** `CopyOther` uses `LDA oldFlags,X` and `STA newFlags,Y`.
Test unequal values, an aliased source and destination, and a live X
that forces fallback. Check that dynamic destinations in the
[pointer copy tests](../tools/vm-runtime-tests/tests/static_table_pointer_copy.rs)
still use the indirect path.

## 3. Reuse an index across consecutive copies

Extend [fold_register_reloads](../src/mir6502/materialize/machine_value_census.rs)
after home assignment. Prove the incoming register value, removable
reload and dead N/Z results. Check writes against the index cell using
the [physical range analysis](../src/mir6502/analysis/machine_values.rs),
including the full possible indexed span and address wrap. Recheck after
placement. Keep a reload if the range or memory effects are unknown.

**Done when** four aligned copies with a private zero-page index take
one `LDY` and four load/store pairs (39 cycles, down from 48 with four
loads of Y). Put the index cell inside the first destination range in
a second case. Make the first store change the next index and verify
the next copy observes it when the source explicitly rereads the cell.

## 4. Merge packed bits in the accumulator

Extend [discover_direct_indexed_byte_binaries](../src/mir6502/materialize/indexes.rs)
after home assignment. Follow the old byte, mask and bits through private
temporaries. Reuse the verified `BinaryDirectIndexedByte` logical forms
with X, no carry input and ignored carry output. Keep the destination
in Y. Require the existing read order and prove removed stores invisible
on all paths, including later entry. Leave the [indirect compositor](MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md)
independent.

**Done when** `SetFlags` selects `LDA newFlags,Y`, `AND keep,X`,
`ORA bits,X`, `STA newFlags,Y` in order. Cover live intermediates,
aliased homes, intervening writes and flag consumers that block fusion.

**Review after step 4.** Report the individual size and cycle changes
for the flags routines and the [pure Action! loop](../experiments/kefrens-mode-e/README.md#pure-action-timing-comparison).
Model a counted loop that reads a record number from `records(row)`,
looks up its slot in `slots(recordNumber)` and applies the masks for
that record to `newFlags(slot)`. Compare the linked loop with a version
that frees the counter register. If the second version gives no benefit
on this independent workload, stop here and keep the local improvements.

## 5. Represent indexed loads into X and Y

Support `LDX table,Y` and `LDY table,X` together in the [MIR6502 contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md),
typed operations, verifier, printer, effects, cost model and emitter.
Read the index and memory, define the destination and N/Z, preserve A,
C and V. Verify legal register pairs, relocation bytes, instruction
length and the extra cycle on a page crossing before enabling selection.

## 6. Let a counted loop use both registers for data

Start with the flags loop and ordinary memory only. Compare one extra
assignment with the existing loop plan. Keep a private counter in memory,
use Y for the row, load the record number into X, then reuse Y for the
slot. Reload the next row at the back edge. Preserve zero trips, final
counter value and early exits. Use the existing [loop layout proof](MIR6502_LOOP_LAYOUT_DESIGN.md)
for any bottom test.

Cost the entire loop including setup, spills, exit stores, branch distances
and page crossings. Use the normal allocator for zero page. In the
[callee-first path](../src/mir6502/materialize/callee_scope.rs), select
before publishing summaries. Revalidate after layout and fall back to
the local selections if the plan loses. Check both scheduling paths
with the [loop](../tools/vm-runtime-tests/tests/loop_layout.rs) and
[callee-first](../tools/vm-runtime-tests/tests/callee_first.rs) VM tests.

## 7. Retain a captured index across one ordered store

First implement the [ordered store contract](MIR6502_INDEXED_REGISTER_RETENTION_DESIGN.md#separate-memory-ordering-from-cpu-state)
for a fixed absolute volatile byte write that encodes as one instruction.
Identify it from the typed store during lowering. Keep the separate
zero-page `WriteVolatileByte` contract. Verify exact CPU effects while
invalidating memory facts as before. Test this contract before allowing
any register reuse. Then allow an already captured X or Y to survive
that write when the selected instructions preserve it. Keep calls,
opaque machine blocks and unclassified barriers conservative.

**Done when** a VM test changes memory between writes and observes both
the original captured byte and a fresh subsequent read. Assert every
write's address, value and order. Reject conflicting register uses and
live flag dependencies. Select `STX` or `STY` only for the requested byte.

## Qualify the mode E demo separately

Add a dedicated mode E VM case alongside the [mirrored GTIA 10 tests](../tools/vm-runtime-tests/tests/kefrens.rs).
Track the pure loop from the baseline onward. Compare each line with an
independent pixel reference and report maximum paint and copy intervals.
Keep the timing threshold out of compiler selection.

The measured compiler baseline is **186 / 163** cycles. The edited XEX
reached **146 / 74** after direct copies and reload removal. The assembly
model retaining X and Y while writing zero to `WSYNC` still took
**62 / 61**. Measure generated instructions again after each step.

Try explicit `ANTIC.WSYNC=x` and `ANTIC.WSYNC=y` in the program first.
Keep both masks and the final zero write. That model reached **60 / 59**
with an ordinary RAM counter. Keep the zero-write version as a control.

Retire the inline assembly only when compiler output passes all 192
visible lines over 256 frames on cartridge and standalone at `-O2` and
`-O3`, with no interval above 60 cycles, exact wait values, correct
display restoration and matching PAL and NTSC output. Run the full
MIR6502 suite for final qualification.

## Qualify the mode D sample separately

Use the [Kefrens VM test](../tools/vm-runtime-tests/tests/kefrens.rs)
to compare the 40-byte row with an independent pixel reference after
each scanline. Require four writes in order during the repeat and no
row writes during the fetch. Check the exact `WSYNC` values, including
the final zero, and verify display restoration. Run all 256 frames on
cartridge and standalone at `-O2` and `-O3`. Keep the separate timing
budgets in the test and out of compiler selection.
