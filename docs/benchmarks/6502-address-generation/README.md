# MIR6502 address generation measurements

See the [implementation plan](../../archive/implementation-plans/mir6502/MIR6502_ADDRESS_GENERATION_IMPLEMENTATION_PLAN.md).
The measurements use optimized MIR6502 at `$3000` for Mr. Robot, Boing
and Lander and at `$2C00` for TN. Mr. Robot uses standalone. The other
three programs use both standalone and cartridge runtimes.

**The address changes save 777 bytes in each image and 98,276 CPU
cycles over 64 ticks with four enemies.** The savings hold both on
`7760d5a8` alone and with the working tree's pending multiply optimization.
No sample source, ABI, ZP allocation policy or NIR contract changed.

The [shared-index follow-up](../6502-shared-index/README.md) measures
the next changes to Boing and Lander against this compiler revision.

## Incremental results

Each row after `workspace` includes the previous row's changes. The
[image data](images.csv) include SHA-256 digests, separate play and draw
counts and both peaks. The [PAL data](pal.csv) give per-room results.

| Build | Practice bytes | 22-room bytes | Empty cycles | Four-enemy cycles | Cycles saved this step | Peak tick | PAL peak |
|---|---:|---:|---:|---:|---:|---:|---:|
| workspace | 13,893 | 19,466 | 389,879 | 951,882 | — | 16,904 | 150 |
| reads · `4f3883f0` | 13,705 | 19,278 | 380,471 | 933,130 | 18,752 | 16,606 | 147 |
| stores · `32d8cc27` | 13,623 | 19,196 | 380,471 | 928,954 | 4,176 | 16,542 | 147 |
| fields · `e019d287` | 13,408 | 18,981 | 380,471 | 907,706 | 21,248 | 16,210 | 146 |
| zp · `600afa7c` | 13,280 | 18,853 | 380,471 | 883,614 | 24,092 | 15,826 | 140 |
| combo · `72a5addf` | 13,116 | 18,689 | 380,471 | 853,606 | 30,008 | 15,355 | 138 |

The working build saves 10.3% over the four-enemy workload. To isolate
the commits, a separate build used only the compiler changes through
`72a5addf` on top of `7760d5a8`. It reduced 1,056,842 cycles to
958,566 (9.3%), peak tick from 18,539 to 16,990 and PAL peak from
152 to 146. The images shrank from 13,869 and 19,442 bytes to 13,092
and 18,665. The two comparisons overlap completely.

Each accepted image ran all 22 rooms. Every room matched the reference
completion tick, score, reserves and redraw count. All runs took 38,481
ticks with 393 redraws and finished with score 217,830 and ten reserves.
There were zero missed deadlines and zero redraw overlaps. The PAL peak
is measured in VCOUNT units against a 156-unit budget.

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

## Accepted address sequences

The [selector](../../../src/mir6502/materialize/record_bases/scaled.rs)
runs in the existing costed transaction after home placement. This gives
immediate and delayed evaluation one common input and a concrete memory
map for the proof. The first 17 read sites comprise one masked access and
16 unrestricted bytes. Ten byte-indexed stores then qualify. The two
signed-word sites in Resolve retain the general expansion.

A captured byte with a proved product uses low-byte `8*i-i` followed by
full-width base addition. The carry and overflow results of the replaced
sequence must be dead. The unrestricted calculation uses `(base + (4*i-i)) + 4*i`
in two lanes. Both leave the complete address in the original pair and
retain the original field displacement in Y. Neither needs an extra home.
The unrestricted neutral read shrank from 82 to 70 bytes and the masked
one from 84 to 48. This covers the loop sites without another NIR fact.

Adjacent read reuse then removes three more setups from MoveEnemy (11 to
8) and one from TrackEnemies (4 to 3). The final 25 setups comprise one
bounded byte, 22 unrestricted bytes and two general word calculations.
An uncertain write to a pair or the index ends reuse.

## Whole calls and zero page

The cycle columns include parameter capture through RTS. For blitters,
the two inputs use source and destination at $7000/$9000 and $70FF/$90FE.
For Range they are the decrement and increment cases. Linked bytes refer
to the whole XEX. ZP counts distinct physical bytes used by named byte
and word locals and parameters across the image, excluding temporary
spills and fixed arithmetic scratch. The final emission trace and the
listing agree on placement. All named ZP addresses stayed unchanged.

| Routine | Runtime | XEX before → after | Routine bytes before → after | Cycles before | Cycles after | ZP bytes |
|---|---|---:|---:|---:|---:|---:|
| Range | standalone | 9,566 → 9,566 | 160 → 160 | 327 / 350 | 327 / 350 | 10 |
| Range | cart | 9,427 → 9,427 | 160 → 160 | 327 / 350 | 327 / 350 | 10 |
| Blit | standalone | 7,108 → 7,108 | 103 → 103 | 45,055 / 45,064 | 45,055 / 45,064 | 5 |
| Blit | cart | 6,315 → 6,307 | 92 → 92 | 43,636 / 43,644 | 43,636 / 43,644 | 8 |
| BlitXor | standalone | 8,770 → 8,762 | 87 → 79 | 3,665 / 3,678 | 3,089 / 3,102 | 19 |
| BlitXor | cart | 7,929 → 7,909 | 83 → 63 | 3,659 / 3,672 | 2,219 / 2,232 | 19 |

**TN.** All four copies in Range remain on both runtimes. The length read
precedes Getchar with no guaranteed scratch overwrite. The loop's first
string read supplies the pair to the alternate branch for the next byte.
The decrement and increment branches each keep a captured destination
through a load, arithmetic and store. Neither branch proves a complete
overwrite before an opaque observer. Both independent tests of `c^`
already use the assigned pair directly.

**Lander.** Direct source reads save 576 cycles on both runtimes. The
cartridge build also replaces the second pair copy and the payload spill
with an indirect XOR, leaving one column spill per byte. Standalone
retains a destination copy and both spills per byte. Its last scratch
definition has no proved overwrite before a possible observation.

**Compose.** The practice image uses 16 named ZP bytes, including $E0–$E5
for the three pointers. The procedure shrank from 415 to 287 to 123 bytes.
The blank path stays at 395 cycles. The aligned OR path drops from 802
to 610 to 372 cycles. With source at $70FF and mask at $72FE it drops from
808 to 616 to 378. Pair copies fall from 24 to 8 to 1, and temporary
stores from 24 to 24 to 1. The last destination copy and payload spill
remain because there is no later independent scratch overwrite.

## Reproduction and checks

Use the [practice workload](../6502-mr-robot-codegen/README.md#reproduce-the-baseline)
and [live PAL replay](../../../samples/mr-robot/README.md#build-and-test).
The [VM test](../../../tools/vm-runtime-tests/tests/mr_robot.rs) limits the
practice XEX to 13,250 bytes. Empty play, draw and peak limits are 365,000,
130,000 and 9,000 cycles. Four-enemy limits are 435,000, 540,000 and
17,300. These guard both compiler configurations.

For the whole-call measurements use py65 with the linked image, a nonzero
BREAK flag at $11 and a return sentinel at $2000. Pass arguments in A, X,
Y and $A3 onward. Use the cartridge SArgs bank for cartridge Range. Supply
a two-character string `ab` at $7000, maximum 5 and a counter initialized
to 1 at $7500. Replace Getchar with an immediate load of the chosen key and
RTS to exclude keyboard waiting. Check the returned key and the counter.
For each blitter use source byte `(17*i+3) & 255` and initialize destination
and guards to $5A. For Compose use source bytes $A5, mask bytes 0–7 and a
destination at $7400. Use source $A400 for the blank path.

The [neutral VM cases](../../../tools/vm-runtime-tests/tests/address_generation.rs)
compare raw and optimized NIR, selection controls, page crossings and
ordered memory effects. The mixed record and pointer listing assembled
byte-for-byte at $3000 and relocated to $41C7 on both runtimes with LF
and CRLF. All six TN and blitter listings and the practice image also
reassembled exactly with both newline conventions.
