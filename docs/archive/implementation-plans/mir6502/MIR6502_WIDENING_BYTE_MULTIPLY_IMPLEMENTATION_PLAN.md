# MIR6502 word products of zero-extended bytes

Implemented for optimized MIR6502 on both runtimes. See the
[image sizes and execution times](../../../benchmarks/6502-byte-products/README.md)
and the [cost of replaying the alternative from the chosen placement](../../reviews/MIR6502_BYTE_PRODUCT_COST_AUDIT.md).

## Goal

Use the existing unsigned eight-by-eight multiply for a word product
when both inputs fit in a byte. Preserve the complete result in A/X,
including $FE01 for 255 × 255. The backend already implements this
operation for direct byte inputs. An explicit unsigned BYTE to CARD
extension can hide the same fact from helper selection.

The [runtime contract](../../../MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md) and
[provider policy](../../../MIR6502_RUNTIME_PROVIDER_CONSISTENCY_DESIGN.md) apply.
MIR6502 owns this change. Keep source typing, NIR, the runtime bodies,
and the ABI unchanged. Defer signed range reasoning, including the
guarded INT in Mr. Robot's Support, and general value propagation.

## Delivery order

1. **Prove the two operands.** Extend the existing unsigned division
   and modulo input exposure in `materialize/runtime.rs`. Work after
   constant multiplication reduction and before helper selection. Use
   typed MIR and routine-wide definition and use facts. Accept adjacent
   unsigned byte extensions of captured values, in either operand, when
   both low bytes are known and the high lanes are zero. Permit
   a second captured byte load between the extensions
   when it feeds the second operand and stays in place. Keep the byte
   computation itself, including wraparound. Reject ambiguous definitions,
   additional consumers of the extended word, intervening barriers,
   memory rereads, signed extensions, live carry and unknown high bytes.
   Use the same rule in arithmetic home reconstruction. Exercise the
   proof and its rejection boundaries before enabling it by default.

2. **Select by linked cost.** Keep the existing selection as the control,
   including standalone direct byte products and cartridge resident
   multiplication. Use the same typed selector and rewrite checks for
   eligible products on both runtimes. Charge the generated MultB once,
   account for remaining MultI dependencies, and distinguish the private
   SYSLIB entry of the same name. Compare a single group of opportunities
   against the control. Require a strict linked size saving and retain
   the control on failure. Skip the alternative when no relevant product
   survives. Avoid per-site searches and preserve the selected placement
   and trace. Cover small and shared helper costs, mixed widths, disabled
   optimization and priority of existing strength reductions.

3. **Check execution.** Run targeted 6502 VM programs in cartridge and
   standalone modes. Verify both result bytes, operand order, dynamic
   values, wrap before widening, stores and further arithmetic. Check
   that true word and negative operands keep their original semantics.
   Verify the generated and resident helper paths separately.

4. **Qualify and record.** Run the affected backend and VM suites.
   Compare the [provider baseline](../../../benchmarks/6502-provider-consistency/README.md)
   with new images at matching origins and runtimes. Separate the clean
   checkout from outstanding workspace edits, particularly loop reduction.
   Recount calls in Change, MoveEnemy and TakeItem. Measure the 64-tick
   practice workload and check the PAL runs. Record actual image and cycle
   costs, including regressions and any remaining blockers.

Commit each slice independently. Keep the feature off outside optimized
helper selection. Require a repeatable saving on the motivating workload
and no growth in the measured image set before accepting the change.
