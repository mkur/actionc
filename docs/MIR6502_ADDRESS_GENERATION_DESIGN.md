# MIR6502 address generation and reuse

Design · 21 December 2026 · Atari 6502 · Optimized MIR6502

**Compute the cheapest correct address for one access. Reuse it only
while its value and physical location are both known.** These decisions
are independent. A cheaper record calculation can pay off even if the
very next instruction invalidates its scratch pair.

This note covers the first three [original priorities](archive/snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#earlier-address-generation-priorities).
The [implementation results](benchmarks/6502-address-generation/README.md)
give the accepted cases, the remaining alias barriers and the cost of the
rejected row expansion.
The [implementation plan](archive/implementation-plans/mir6502/MIR6502_ADDRESS_GENERATION_IMPLEMENTATION_PLAN.md)
orders the changes and defines the checks for each slice.
Keep the Action! record layout, evaluation order, ABI and ZP allocation
policy unchanged. Use the existing analyses and rewrite stages. No new
executable NIR form or general address cache is proposed.

## What each stage owns

| Stage | Responsibility |
|---|---|
| SemIR | Resolve fields, types and lvalues. Preserve source evaluation order. |
| Verified NIR | Carry typed base and index values, widths, conversions, strides, offsets and effects. Derive target-independent bounds and loop facts. |
| MIR6502 before placement | Choose how to scale a captured index and split an effective address between a base and a displacement. Retain the full-width fallback. |
| MIR6502 after placement | Select an actual pointer pair, prove it survives to each use and check register, flag, scratch and alias effects against final storage. |
| Emission | Resolve relocations, encode the selected instructions and provide final layout and cost information for validation. |

Use [`MirAddressUse`](../src/mir6502/analysis/address_uses.rs) for memory
accesses and [`ComputeAddress`](MIR6502_PSEUDO_MACHINE_CONTRACT.md#complete-address-values)
for a complete address value. A pointer passed to a routine, stored or
returned must be complete at that point. A load or store can leave part
of the calculation to the addressing mode.

## One address, three questions

After applying the original conversions, the effective byte address is
`(base + index × stride + displacement) mod 65536`. For a word, the
second byte follows with the same address wrap and the original access
order. Evaluate proof bounds in wider arithmetic so wrap cannot make a
failed bound look valid.

1. **Which value does the program use?** Distinguish an address captured
   earlier from a new read of a mutable pointer cell. If an intervening
   store changes the cell, an earlier capture can still be correct for its
   original consumer. A later evaluation must see the new value.
2. **How much fits in Y?** For unsigned offset bounds, putting the whole
   offset in Y requires `max_index × stride + displacement + width − 1 ≤ 255`.
   Otherwise move a constant part into the base and test the remainder
   again, or form the full address. Use the existing `MirIndirectWindow`
   for constant and unit-stride byte windows.
3. **Is the chosen representation still available?** Verify the defining
   values, both physical pointer bytes and any required Y value at the
   access. If any part is unknown, prepare the address again.

The CPU carries from the low byte of a pointer into its high byte for
`(zp),Y`. Incrementing Y itself wraps at 255. For example, a byte at
`$12FF + 1` is safe with Y equal to one. A word beginning at Y equal to
255 needs a different base or full-width preparation for its second byte.
Keep the existing [consumer restrictions](MIR6502_PSEUDO_MACHINE_CONTRACT.md#index-preserving-indirect-y-consumers)
on widths, stores and Y initialization.

## Indexed records

Start with a fixed storage base, a captured unsigned index and a constant
record stride. Handle one access before attempting reuse across fields.
Compare two representations with the current general expansion.

- If the scaled offset and the entire field fit in a byte, use a legal
  indexed access. The constant field offset can instead be included in
  the relocatable base if that makes the remaining range fit.
- Otherwise compute the complete record address in a pair and use Y
  for field displacements that fit. Preserve high-byte contributions from
  both the multiplication and the addition to the base.

For a seven-byte record and an index known to be 0–3, the record offset
is at most 21. A word field at displacement five ends at offset 27.
`8 × i − i` is one candidate for `7 × i`. The bound on the final product
alone does not prove that every intermediate fits. At 32 the intermediate
is 256 and the product is 224. Either prove the low-byte sequence correct
modulo 256 for the required result or keep the wider intermediate. At 37
the product itself is 259 and its high byte matters.

**Bind a bound to the exact captured index.** An array declaration gives
an extent. It cannot certify a runtime index. A dominating mask or checked
loop bound may establish the range for a particular definition. If existing
MIR facts suffice, use them. The current [NIR range projection](../src/mir6502/analysis/address_ranges.rs)
is scoped to calls. To use an NIR range here, associate its verified
routine, operation and value with the corresponding MIR use and generation.
Recompute or discard the association when a rewrite changes the definition
or control flow. A fact for another load of the same variable is insufficient.

Preserve the [existing scale-three contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#address-use-proofs),
which handles every byte index. For additional scales prefer existing typed
operations with explicit carry and clobber effects. Any new materialized
recipe needs matching verifier, effects, machine-value, cost and emission
support. Unknown bounds retain full-width semantics.

## Pointer operands and repeated fields

Extend [fixed ZP access](archive/implementation-plans/mir6502/MIR6502_FIXED_ZP_POINTER_INDEX_PLAN.md) and
[record base reuse](../surveys/tn/record-base-reuse-plan.md) at the point
where the selected physical homes are known.

| Available base | Candidate | Required evidence |
|---|---|---|
| Stable pointer in ZP | Read directly through `(zp),Y` | Both bytes are consecutive within ZP, hold the required value and survive index evaluation. |
| Pointer in ordinary memory | Prepare an existing scratch pair once for several accesses | The pair survives, and any eliminated source reads are ordinary, redundant and unobservable. |
| Prepared record address | Change the field displacement only | Base and index definitions still agree, the field fits, and the pair survives the preceding access. |

Begin with same-block reads. For a store, keep the original destination
capture and right-hand-side evaluation order. If either can overwrite a
pointer byte before use, retain the protective copy. A store through the
pair can itself change a pointer cell. Recheck the next access against
the entire write footprint, including both lanes of a word. Never replace
two ordered accesses with an instruction that changes their count or
order. Preserve volatile and explicit hardware access semantics.

**Ordinary byte copies may use native indexed addressing.** The
[indexed access policy](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses)
permits the incidental reads of `(zp),Y` even when the pointer value is
unknown at compile time. No RAM-range proof or page guard is needed
solely to select that addressing mode. The pair itself still needs
valid ZP storage. Keep the existing fallback for volatile operations,
known device addresses and unresolved physical restrictions.

For a loop such as [Boing's Blit](../samples/reaction/boing.act#L170),
prefer reading both resident pairs afresh as the column advances in Y.
This keeps pointer updates visible on each iteration. A cached base
requires a separate proof on first entry, every backedge and each row
transition. The native addressing policy does not supply that proof.
Moving a load before a zero-trip loop requires a separate safety proof.
Use [pointer retention](MIR6502_POINTER_RETENTION_PLAN.md) for edges and
calls. Joins require agreement on every incoming path. Unknown calls,
machine effects and possible overlapping writes end unproved reuse.

## Row arithmetic

For `cells(row,column)`, distinguish the numeric product `row × stride`
from the pointer obtained by adding it to the current grid base. Two
columns can share a product even when a descriptor must be read twice.
Reuse a complete row pointer only if the base also remains valid.

Keep [loop-invariant arithmetic and incremental offsets](INDEX_ARITHMETIC_OPTIMIZATION.md)
in NIR. MIR6502 compares helper calls with shifts and adds at the required
width. For a 40-byte row, row six begins at 240 and row seven at 280.
Even the last columns of row six cross the byte boundary. Preserve the
high byte, signed extensions and any source-width wrap before widening.

## Acceptance and fallback

Use the existing rewrite and final-layout checks. A removed setup can
also define A, X, Y, carry or flags consumed later, including by a caller.
Preserve those results or prove them dead. Check pair overlap with source
homes, live temporaries and ABI bytes in the proposed layout. Replay
layout-dependent proofs after placement changes. Keep the existing
sequence on an unsupported shape, stale proof or failed cost check.

Compare complete images, including helpers, branches, spills and homes.
Measure cycles through the affected calls and loop setup as well as the
inner instructions. Keep existing size and ZP budgets. Report a faster
but larger experiment separately from an accepted optimization.

| Check | Evidence |
|---|---|
| Arithmetic and field access | Compare against full-width evaluation for all byte indices, word boundaries, page crossings and wrap at `$FFFF`. Retain [three-byte record](../tools/vm-runtime-tests/tests/three_byte_records.rs) and [record alias](../tools/vm-runtime-tests/tests/record_base_reuse.rs) coverage. |
| Pointer stability | Exercise partial pair writes, changed indices, self-aliasing stores, volatile reads, calls and zero-trip paths. Check [TN Range](../tools/vm-runtime-tests/tests/tn_dispatch.rs) and [both blitters](../tools/vm-runtime-tests/tests/reaction.rs). |
| Application cost | Keep the [Mr. Robot record-based workload](benchmarks/6502-mr-robot-codegen/README.md#reproduce-the-baseline). Compare both VM workloads and the [PAL replay](../samples/mr-robot/README.md#build-and-test) when the game image changes. |

The [measured trials](benchmarks/6502-mr-robot-codegen/README.md#results)
justify starting with record arithmetic. Their cycle savings overlap.
Use each accepted change as the baseline for the next comparison.
