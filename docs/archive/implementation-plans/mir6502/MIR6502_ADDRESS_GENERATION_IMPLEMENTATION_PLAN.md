# MIR6502 address generation implementation plan

Implemented and measured · 21 December 2026 · Optimized Atari 6502

The [results and qualification](../../../benchmarks/6502-address-generation/README.md)
cover the clean compiler and the working tree separately. The record
selector runs after placement, where immediate and delayed evaluations
have the same form. Slice 7 retains per-access setup when a store can
change the next column's pointer. Slice 8 leaves the existing multiply
policy intact after a larger trial. Neither required a shared IR change.

Implement the first three [original priorities](../../snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#earlier-address-generation-priorities)
under the [address generation and reuse design](../../../MIR6502_ADDRESS_GENERATION_DESIGN.md).
**Deliver a cheaper single record read first.** Measure that result before
sharing work across fields. Direct pointer access and row arithmetic can
proceed independently if record reuse proves unprofitable.

Each numbered slice is a separate commit with focused tests and a recorded
result. Keep source layout, ABI, ZP policy and sample programs unchanged.
Use existing typed MIR, analyses and selection stages. No new executable NIR
form, allocation trial or general address cache is planned.

## 0. Establish the comparison

Freeze the exact compiler revision, pending patch set, inputs, runtime,
origin and optimization options used for the first comparison. Keep a
clean reference and the working build separate. The [measured images](../../../benchmarks/6502-mr-robot-codegen/images.csv)
give two distinct starting points for Mr. Robot at `$3000`.

| Compiler | Practice XEX | 22-room XEX | Four-enemy cycles over 64 ticks | Peak tick |
|---|---:|---:|---:|---:|
| `7760d5a8` | 13,869 | 19,442 | 1,056,842 | 18,539 |
| Assessed workspace | 13,893 | 19,466 | 951,882 | 16,904 |

Add a neutral fixture with seven-byte records, byte and word fields, a
masked index, a counted loop and unrestricted BYTE and CARD inputs.
Include a captured index and a fresh load after a write. Compare actual
addresses and memory against an independent full-width calculation.

Use [phase tracing](../../../MIR6502_PHASE_TRACING.md) and listings to classify
the 29 original record setups by index definition, stride, field width,
available bound and final sequence. Distinguish the masked cursor in
[`MoveEnemy`](../../../../samples/mr-robot/play.act#L86), the loop in
[`TrackEnemies`](../../../../samples/mr-robot/machine.act#L174) and the incoming
slot in `Missile`. Record which sites lost a fact and where. Freeze pointer
copies and multiply calls alongside these counts. Generated code stays
identical in this slice.

## 1. Prove the scaled offset at the access

Extend [address-use analysis](../../../../src/mir6502/analysis/address_uses.rs).
For a `MirAddressUse`, obtain an unsigned upper bound on the captured
definition after its conversions. Start with constants, byte width and
dominating masks. A masked store followed by a reload needs a reaching
definition with no intervening clobber. Array capacity supplies no bound.

Compute `max_index × stride` in wide arithmetic. If the result fits in
a byte, pass it to `MirIndirectWindow::byte_index` with the field displacement
and access width. Return either a legal Y window with its base adjustment
or a requirement for full-width preparation. Keep the query read-only.

If measured loop sites need NIR facts, add a separate commit before using
them. The [current projection](../../../../src/mir6502/analysis/address_ranges.rs)
covers calls. Bind verified range results to the exact NIR routine, block,
operation and temp and the corresponding MIR use and generation. Drop
ambiguous or stale mappings after definition or CFG changes. Test disagreeing
joins, changed loads, calls and backedges. Report coverage with identical
output before enabling selection.

## 2. Shorten one indexed record read

In [index materialization](../../../../src/mir6502/materialize/indexes.rs), share
the decision between ordinary and delayed index evaluation. Begin with a
fixed relocatable base and captured unsigned index. Compare the existing
expansion with a bounded scaled index and a complete pair plus field
displacement. Fold a constant into the relocation when that makes the
whole access fit. Keep escaping `ComputeAddress` results complete.

Include eligible memory accesses in the [costed selection](../../../../src/mir6502/materialize/address_values.rs)
even in a routine with no indexed `ComputeAddress`. Keep the old sequence
available for rollback. Skip the trial when no site qualifies.

Start with shift and subtract for stride seven. Capture the index once.
Prove any truncated intermediate correct for the required result and
propagate carry into the base high byte. Keep the full-width path for
unproved products, wider strides and unsupported bases. Preserve existing
scale-one, scale-two and [scale-three behavior](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#address-use-proofs).

Exercise every byte input against the reference, including fallback.
Check CARD indices 255, 256 and 65535 and these byte boundaries.

| Case | Expected decision or result |
|---|---|
| `i ≤ 3`, word at offset 5 | Last byte at most 27 |
| `i = 32` | `8 × i` reaches 256, yet `7 × i` is 224 |
| `i = 36`, word at offset 3 | First byte at 255, rebase or prepare a complete address |
| `i = 37` | Preserve the high byte of 259 |
| Base `$12FF` plus one | Reach `$1300` without rebasing |
| Word at `$FFFF` | Read the second byte at `$0000` |

Require a smaller or faster neutral read within the final budgets. Report
accepted and declined game sites separately. If no hot site qualifies,
identify the missing fact before adding more scale recipes.

## 3. Apply the same selection to record stores

Reuse the read decision for byte and ordered word stores. Preserve the
original destination capture through right-hand-side evaluation, including
calls, changes to the index and writes to the pointer cell. Keep a saved
address when its inputs cannot safely be read again. Test both lanes,
overlapping source and destination, live flags and a right-hand side that
changes the next access. Measure stores with field reuse still disabled
for the new shapes.

## 4. Reuse an address across adjacent fields

Extend the [resident pair analysis](../../../../src/mir6502/analysis/record_bases.rs)
and [existing transaction](../../../../src/mir6502/materialize/record_bases.rs).
Start with same-block reads sharing the exact base and index definitions.
Extend both the four-operation `setup_pair` scan and its proof replay to
recognize the new complete pair. A value left partly in Y requires proof
of Y as well. Compare the whole field sequence with the
accepted single-access code, including any extra initial setup.

Use the existing write proof only for complete, disjoint physical
footprints. End reuse on either pair byte changing, an index reload of
unknown origin, an unproved store, a call or a machine barrier. Retain the
high-byte load when its A/N/Z results matter. Test changed placement,
partial writes and rollback. Count additional setups removed in
`MoveEnemy` after the arithmetic saving.

## 5. Read through a compiler-assigned ZP pointer

Extend [fixed ZP access](MIR6502_FIXED_ZP_POINTER_INDEX_PLAN.md) in
[pointers](../../../../src/mir6502/materialize/pointers.rs) and index selection.
Once homes are final, replace a scratch copy and byte read with a legal
`(zp),Y` access. Require consecutive nonwrapping lanes holding the captured
value through index preparation. Check source ownership, scratch aliases,
Y initialization and all live results of the removed setup.
Use `IndirectIndexedY` for a verified virtual slot and `FixedIndirectIndexedY`
only for an existing fixed slot. Preserve frame reservations.

Test a low lane at `$FE` and reject one at `$FF`, clobbered lanes, volatile
sources and intervening calls with unknown effects. Inspect the four
copies in [TN's Range](../../../../samples/tn/modern/LIB.ACT#L779) on both runtimes.
Explain why each remaining copy is needed.

## 6. Preserve ordered pointer reads and stores

Extend the same proof to byte stores and then combine compatible reads,
OR or XOR and a store with a shared Y. Use legal post-home operands.
Keep [`LiveIndirectIndexedY`](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#index-preserving-indirect-y-consumers)
within its read and compare contract. Preserve bus access order, destination
capture and the value of every pointer at its own use.

Test overlapping buffers, a store into either pointer lane, an index
changed by the right-hand side and a second access after a possible alias.
Revalidate each subsequent use. Measure [Lander's BlitXor](../../../../samples/reaction/lander.act#L84)
and both paths of [Compose](../../../../samples/mr-robot/machine.act#L143), including
entry capture and return. Count remaining pair copies and spills.

## 7. Retain an ordinary-memory base inside a loop

Use [pointer retention](../../../../src/mir6502/materialize/pointer_retention.rs)
for [Boing's Blit](../../../../samples/reaction/boing.act#L170). Check whether the
destination can be prepared once per row in an existing scratch pair
while the column advances in Y. Prove first entry, agreement on every
backedge, disjoint writes, pointer updates between rows and exit state.
Keep setup on the executed path unless speculation is independently safe.

Test zero, one and several iterations, early exit, row carry, a clobbered
backedge and a destination that can overwrite the pair. Keep per-access
setup where the footprint is unknown. Measure the complete call with
aligned and unaligned buffers, including row updates and guards.

## 8. Isolate remaining row arithmetic

Reproduce the pending changes independently before choosing a new
transformation. The [workspace measurement](../../../benchmarks/6502-mr-robot-codegen/README.md#results)
already includes 384 fewer multiply calls in `TakeItem` and 24 extra XEX
bytes. Attribute each change separately. Count remaining products in
support queries and enemy movement, including helper callees.

Compare constant multiplication with shifts and adds at the required
width in MIR6502. Share a numeric product only for equivalent operands
and conversions. Sharing the resulting pointer also needs an unchanged
base. Test rows six and seven at stride 40, late columns, signed extension,
source-width wrap and a descriptor update between accesses.

If repeated arithmetic remains across iterations, extend the existing
[verified NIR loop work](../../../INDEX_ARITHMETIC_OPTIMIZATION.md) in a separate
commit only where measured. Check dominance, zero trips, induction wrap
and all exits. Stop if existing changes cover the profitable cases.

## 9. Qualify the combined result

Use these checks throughout implementation and publish the final comparison
alongside the [baseline](../../../benchmarks/6502-mr-robot-codegen/README.md#reproduce-the-baseline).

- **Selection.** Compare each change off and on with identical optimized
  settings and all earlier accepted changes enabled. Use existing controls
  or a test override. Preserve unoptimized output. Report incremental and
  cumulative results separately. The experimental savings overlap.
- **Safety and cost.** Use the [existing final cost checks](../../../../src/mir6502/materialize/address_values.rs)
  and replay physical proofs against the proposed layout. Preserve live
  registers, flags, scratch and caller-visible exit facts. Reject failed
  verification, stale proofs or growth beyond routine, home, image or ZP
  budgets. Keep stricter existing checks. Report faster, larger trials separately.
- **Contracts.** If a new materialized operation is necessary, update typed
  IR, verifier, printer, effects, machine values, costs, emission and the
  [pseudo-machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md) together.
  Update [NIR target shape](../../../NIR_TARGET_SHAPE.md) for any shared boundary change.

| Slices | Focused VM targets and measurements |
|---|---|
| 0–4 | `three_byte_records`, `embedded_record_arrays`, `record_consumer_boundaries`, `record_base_reuse`, `mr_robot` |
| 5–6 | `parameter_pointer_homes`, `pointer_setup_bounds`, `tn_dispatch`, `reaction`, `mr_robot` |
| 7 | `pointer_retention`, `bounded_call_pointer_retention`, `checked_pointer_ranges`, `dynamic_word_pointer_loop`, `reaction` |
| 8 | `static_array_affine_index`, `dynamic_word_pointer_loop`, `mr_robot` |

Pair affected VM cases with focused MIR6502 unit and integration tests.
Cover raw and optimized NIR, relocation, cartridge and standalone where
supported. Exercise LF and CRLF through changed text fixture paths. Run
the full affected backend suite for substantial emission changes and final
qualification. Shared NIR changes also require `cargo test nir_fixtures_match_snapshots`,
`cargo run --bin actionc-nir-sweep -- fixtures/nir` and `cargo test`.

Record linked sizes, ZP occupancy and whole-call cycles for TN and the
[two blitters](../../snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#why-pointer-work-comes-before-more-row-arithmetic).
For Mr. Robot, record both XEX sizes, play, draw and peak cycles with zero
and four enemies. When the game image changes, repeat the
[22-room PAL replay](../../../../samples/mr-robot/README.md#build-and-test).
Compare completion ticks, scores, reserves and redraws with the reference.
Require zero missed gameplay deadlines and report peak VCOUNT.
