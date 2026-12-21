# MIR6502 address generation measurements

See the [implementation plan](../../MIR6502_ADDRESS_GENERATION_IMPLEMENTATION_PLAN.md).
Use the optimized Atari 6502 backend, standalone at `$3000` for Mr. Robot,
Boing and Lander and both runtimes at `$2C00` for TN. Compare each change
against the previous accepted image.

## Starting point

The [earlier measurements](../6502-mr-robot-codegen/README.md) identify
`7760d5a8` and the working build separately. Rebuilding that revision with
just the pending sparse constant multiply change in `materialize.rs`
reproduced **both** workspace XEX digests in [images.csv](../6502-mr-robot-codegen/images.csv).
That accounts for 384 fewer helper calls in TakeItem, 104,960 fewer
four-enemy cycles and 24 extra bytes. The other pending edits made no net
difference to these two images. Keep this change separate from new savings.

The practice trace (source `24f5746299b0dacd`, compiler `67e1748b5db2fc11`)
ends with a constant storage address in $AC/$AD followed by an advance
of seven times the index at each of these sites. Fields x, y and alive are
bytes at offsets 0, 1 and 2. dx and dy are words at offsets 3 and 5.

| Routine | Reads | Writes | Index at the access |
|---|---:|---:|---|
| StartEnemies | 1 | 5 | BYTE loop argument saved to a spill |
| MoveEnemy | 6 | 5 | First load follows a mask with 3. Subsequent loads read the mutable cursor again. |
| Resolve | 1 | 1 | Signed word in two spill lanes |
| Covered | 3 | 0 | Local BYTE tested by the loop guard |
| Missile | 3 | 0 | Incoming BYTE with no range guarantee |
| TrackEnemies | 4 | 0 | BYTE loop argument saved to a spill |

The 27 byte sites all advance from A. The other two retain a word operand.
The materialized setup has no loop guard attached. Compute the full product
for an unbounded byte to cover these cases without a cross-IR assumption.
The baseline also has 24 scratch pair copies in Compose, four in Range and
248 signed multiply calls in the four-enemy workload.

The [neutral test](../../../tools/vm-runtime-tests/tests/address_generation.rs)
caught a scale-two shortcut accepting every stride greater than one. At
index one, the constant word store to offset five landed at offset seven
instead of twelve. Restricting that shortcut to stride two repairs both
direct and pointer-based selection. Keep the fixture independent of the
declared array length.

## Row retention

Boing's standalone Blit computes `dest + col` in $AA/$AB and
`source + col` in $AC/$AD. The destination parameter is in ordinary
memory. The store has no proved footprint. Its first byte could change
either lane of that parameter or a retained pair before the backedge.
The [row copy test](../../../tools/vm-runtime-tests/tests/address_generation.rs)
makes both parameter aliases observable. It also checks zero trips, an
early return, a page crossing and updates by 40 between rows. Keep
per-access calculation here. Existing [pointer retention tests](../../../tools/vm-runtime-tests/tests/pointer_retention.rs)
cover the positive invariant case.

With the complete 52 × 12 copy, the standalone routine takes 45,055 cycles
aligned and 45,064 unaligned, unchanged. The cartridge routine uses ZP
parameters and takes 43,636 and 43,644 cycles, also unchanged. Both tests
check row padding, end guards, source bytes and stack balance.

## Row products

The four-enemy workload executes 248 signed products after the pending
loop optimization. That count is unchanged by the address rewrites.

| Caller | Calls | Operand |
|---|---:|---|
| PLAY.Support | 128 | Signed row passed to the support query |
| MACHINE.TrackEnemies | 64 | Shape offset at stride 48 |
| PLAY.MoveEnemy | 48 | 16 each for the current row, row below and row above |
| ROOM.Change | 8 | Row of a changed cell |

Summing exclusive cycles by instruction address gives 53,296 for MultI,
9,672 for SYSLIB MultB, 7,688 for SMOps and 1,488 each for SetSign and
SS1. That totals 73,632 cycles, excluding caller setup. The unsigned
compiler MultB is a different routine.

In a separate build of `7760d5a8` with only the pending sparse multiplier,
allowing factor 40 outside loops while retaining the adjacent unsigned
byte extension check removed 56 calls. It left 192 calls and 56,176
helper cycles. Play plus draw fell from 951,882 to 936,682 cycles and
peak fell from 16,904 to 16,752. Both images grew 90 bytes to 13,983
and 19,556. Reject this expansion under the size budget.

The remaining support query takes an INT. The three movement products
have different row operands and occur on conditional paths. The trace
gives no reason to carry a new product around a loop. The
[width and rebinding test](../../../tools/vm-runtime-tests/tests/address_generation.rs)
checks offsets 255 and 256 in row six, late columns in rows six and
seven, signed multiplication, a byte wrapping before widening and a
descriptor reassignment between reads. No NIR change was needed.
