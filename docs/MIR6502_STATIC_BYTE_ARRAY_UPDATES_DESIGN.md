# MIR6502 copies and masked updates between static byte arrays

Implemented · Atari 6502 · Cartridge and standalone
· [Implementation plan](MIR6502_STATIC_BYTE_ARRAY_UPDATES_IMPLEMENTATION_PLAN.md)

MIR6502 can copy between two static arrays with one index in Y. Four
aligned copies with a shared zero-page index take 39 cycles including
the first load of Y. Different source and destination indices use X
and Y. The compiler can also keep two derived indices in registers
while a counted loop keeps its counter in memory. The [mode E experiment](../experiments/kefrens-mode-e/README.md)
uses all three selections. The [earlier proposal](MIR6502_INDEXED_REGISTER_RETENTION_DESIGN.md#keep-one-counter-and-one-derived-index)
covers a counter and a single derived index.

## What survives lowering

The [pure Action! loop](../experiments/kefrens-mode-e/README.md#pure-action-timing-comparison)
contains three useful cases.

| Operation | Selection once X holds `x` and Y holds `y` |
| --- | --- |
| `oddLine(y)=evenLine(y)` | `LDA evenLine,Y` then `STA oddLine,Y` |
| `even1(y)=ink1(x)` | `LDA ink1,X` then `STA even1,Y` |
| `even3(y)=(even3(y) AND keepRight(x))%ink3(x)` | `LDA even3,Y`, `AND keepRight,X`, `ORA ink3,X`, `STA even3,Y` |

At revision `5f35eadf`, the initial MIR has a single byte definition for
each lookup, `x=positions(row)` and `y=column(x)`. The six copies still
have both static bases, their index definitions and unit strides. The
[phase trace](MIR6502_PHASE_TRACING.md) reports `indexed-byte-copy`
applied at all six sites. Materialization builds each destination in
`$AA/$AB`, then uses a direct indexed source. The masked expressions
spill intermediate values and table bytes into zero page.

SemIR retains ownership of source evaluation order. Verified NIR
already supplies the typed operations. MIR6502 chooses addresses,
registers and instruction order. Emission writes the selected forms.
The language, ABI and NIR are unchanged.

## 1. Select both addresses before building a pointer

[Copy selection](../src/mir6502/materialize.rs) offers a
[direct candidate](../src/mir6502/materialize/indexes.rs) alongside
the generic pointer expansion. The adjacent-element rule retains its
no-wrap guard and priority. The [layout check](../src/mir6502/materialize/layout.rs)
accepts bases from `$0400` through `$7F00` after applying the addend.
The whole 256-byte span and the preliminary read on the base page
must fit ordinary RAM.

* Require an adjacent byte load and store of its result. Prove that all
  uses of the removed definition are accounted for. Resolve both bases
  to fixed or relocatable objects in ordinary RAM. Keep the two object
  identities, addends and relocations. Require unit stride and unsigned
  byte indices. Preserve byte wrap before widening.
* Use one Y load when the two accesses consume the same captured byte.
  Equal names or storage addresses alone do not prove equal values.
  For distinct indices, prepare the destination in Y before loading
  the source index into X. Reject any plan that destroys a still-needed
  input, register, flag or [scratch value](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md).
* Preserve the source read before the destination write, including
  overlapping views. Never group several reads ahead of their stores.
  Check incidental bus reads as well as final addresses. If a proof
  fails, keep the current expansion.

For one copy in the measured build, pointer construction takes 17 cycles
and the remaining load and indirect store sequence takes 15. A zero-page
`LDY` costs three cycles, an absolute indexed read four and a store five.
Apply [reload elimination](../src/mir6502/materialize/machine_value_census.rs#L67)
separately. Before dropping a reload, prove the incoming register value,
dead N/Z results, a removable read and no possible write to the index
cell. Check the full indexed range at the final placement. Distinct
array symbols can overlap.

## 2. Consume tables directly in A

The [masked update selector](../src/mir6502/materialize/indexes/masked.rs)
runs after zero-page allocation. It follows the reaching definitions of
the old byte, mask and replacement bits through private staging cells.
Start with the exact read order shown in the table. Preserve each read
and the final store. Do not commute operands to fit this pattern.

The [existing loop selector](../src/mir6502/materialize/cfg/rotated/masked.rs#L33)
already builds `BinaryDirectIndexedByte` for `AND` and `ORA`. Reuse that
form and its [encoding](../src/mir6502/emit.rs#L6494). The
[verifier](../src/mir6502/verify.rs#L1810) admits these absolute logical
operands only after home assignment, with X as index, no carry input
and ignored carry output. Keep that contract. Use Y for the destination.

Only remove staging stores if no surviving consumer can observe them,
including on later entry to the routine. Check all aliases of physical
homes, intervening register uses, flag dependencies and possible page
crossings. Keep the [existing indirect compositor](MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md)
and its read-reordering proofs independent. A fixed array expression
requires neither a particular loop nest nor a pointer increment.

## 3. Let Y change roles

The [loop selector](../src/mir6502/materialize/cfg/table_indices.rs)
handles a head-tested, ascending byte loop with unit step and a single
body block ending in the increment. It preserves named local stores.
Across ordered writes it accepts only private captures. It leaves the
counter in memory and reuses Y after the position lookup consumes it.

| Point | X | Y |
| --- | --- | --- |
| Before `LDX positions,Y` | free | row |
| Across first ordered store | position | old row can die |
| After `LDY column,X` | position | column |
| Across second ordered store and through the copies | no longer needed | column |
| After incrementing and reloading the counter | free | next row |

The two indexed loads need the [cross-register forms](MIR6502_INDEXED_REGISTER_RETENTION_DESIGN.md#machine-instructions).
The column lookup stays after the first ordered store. The copies read
the completed bytes after the second. Carrying a captured index across
a store gives no permission to reuse a memory read across it.

Require the [ordered store contract](MIR6502_INDEXED_REGISTER_RETENTION_DESIGN.md#separate-memory-ordering-from-cpu-state)
before retaining registers through a volatile write. Ordinary barriers,
calls and opaque machine blocks remain conservative. The loop needs no
live flag across either store. Preserve the entry test, trip count,
counter width, final value and exit wait. Use a bottom test only when
the [loop layout proof](MIR6502_LOOP_LAYOUT_DESIGN.md) permits it.

Selection runs after placement and before [publishing callee
summaries](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md#checked-order).
The body must shrink and save more than one cycle per iteration,
allowing for a branch page crossing. Setup, exit stores and the indexed
addresses stay the same. A separate, proven loop rotation can reuse the
counter in Y after a comparison with an immediate bound. The first entry
still loads it. If either proof fails, earlier local improvements remain.

## What the measurements establish

The [trial results](../experiments/kefrens-mode-e/README.md#can-the-compiler-reach-60-cycles)
measure maximum CPU cycles between consecutive waits at the default
origin. The generated Action! loop reaches **60 / 57** with both
masks, two explicit data writes and a final zero. The control with all
zero writes takes **62 / 59**.

The original compiler baseline was **186 / 163** for paint and copy.
Editing only the indexed copies and redundant loads gives **146 / 74**.
The remaining numbers come from hand-written instruction models.

* Direct arithmetic, cross-register loads and a bottom test give
  **68 / 67** with spills around the waits. This trial changes several
  things together. It does not isolate the cost of the logical operations.
* Keeping X through the first wait and Y through the second saves one
  three-cycle store and one three-cycle reload on each line. That gives
  **62 / 61**. A zero-page counter reduces the second line to **59**.
* The unmodified two-mask expression with zero writes still misses the
  60-cycle target. The experiment can use an OR alone for its white rim
  to reach **58 / 59**. Alternatively, the source can request writes of
  `x` and `y` at the two waits and zero at exit. Direct `STX` and `STY`
  give **60 / 59** with both masks and an ordinary RAM counter.

These last two choices belong in the program. The compiler must honor
every requested store value. No selection rule depends on a device
address, palette, stroke length or timing threshold.

The [mode D sample](KEFRENS_MODE_D.md#timing-and-checks) uses a single
row. The two masked edges take 34 cycles and the two middle copies take
18. Loading X and Y takes six cycles, and loading the column and writing
`WSYNC` takes seven. That gives 65 cycles between waits while ANTIC
repeats the row. The next interval, including the loop branch and two
lookups, takes at most 40 cycles.

## Acceptance

1. Extend the [indexed copy tests](../src/mir6502/materialize/indexed_copy_tests.rs)
   with equal and distinct indices, overlapping views, byte wrap and
   an index cell inside the destination range. Retain the dynamic
   pointer, scaled element and wide index fallbacks. Inspect selected
   MIR and linked instructions for a standalone array copy.
2. Extend the [VM address tests](../tools/vm-runtime-tests/tests/address_generation.rs)
   with a fixed-array masked update outside a loop. Check the read and
   write trace, live intermediates, flag consumers, aliases, relocations
   and page boundaries. Include a second workload such as merging
   packed status bits from two tables.
3. Test the register plan with an ordinary volatile destination. Assert
   the count, order, address and data of writes, changed memory between
   writes, observable counters, conflicting uses of X/Y and early exits.
   Keep the comparison and call barrier rejection tests.
4. Report linked size and cycles for each independent change under the
   [optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations).
   Qualify the mode E demo separately on cartridge and standalone at `-O2`
   and `-O3`. Require all 192 visible lines over 256 frames, the exact
   source wait values, display restoration, no interval above 60 cycles
   and matching PAL and NTSC output before retiring the assembly.
5. Check the [mode D raster](../samples/demoscene/kefrens-mode-d.act)
   against its separate budgets for repeat and fetch. Require all four
   writes during the repeat and none during the fetch.
