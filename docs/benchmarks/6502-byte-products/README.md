# MIR6502 word products of zero-extended bytes

22 December 2026 · Atari 6502 · [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_WIDENING_BYTE_MULTIPLY_IMPLEMENTATION_PLAN.md)

The optimized compiler can use the existing unsigned byte multiplier for
a word expression such as `CARD(y)*40`. It passes the captured byte in A
and 40 in X. Both result bytes survive. In Mr. Robot's `ROOM.Change` this
removes 16 bytes of staging, including the stores to $84 and $85. The
multiplier still owns its documented scratch space.

The [checkpoint replay audit](../../archive/reviews/MIR6502_BYTE_PRODUCT_COST_AUDIT.md)
records a subsequent reduction in compiler CPU time. It also covers the
[two additional savings in Lander](replay-changes.csv). All other images
and assembly listings match the initial measurements below.

## Initial results

The [54 paired images](images.csv) cover 27 program and runtime combinations
in each tree. Five shrank and 49 were byte-identical. All baseline hashes
match the [provider measurements](../6502-provider-consistency/images.csv).
The clean comparison runs from `5c21eead` to `f1b44bc2`. The workspace pair
holds the pre-existing edits fixed, including loop multiplication by
shift and add. Compare within each pair.

| Program and runtime | Clean XEX bytes | Workspace XEX bytes |
|---|---:|---:|
| Mr. Robot practice, standalone | 13,074 → 12,948 | 13,098 → 13,024 |
| Bench, standalone | 5,904 → 5,884 | unchanged |
| Lander, cartridge | unchanged | 7,908 → 7,888 |
| Lander, standalone | unchanged | 8,704 → 8,688 |

### Mr. Robot

Both builds remove 16 bytes from Change and 58 from three products in
MoveEnemy. The clean build also removes 16 from TakeItem and 36 from two
products in Setup. The workspace already uses shift and add for those
three sites. Support still has a signed word operand.

| Four enemies over 64 ticks | Clean | Workspace |
|---|---:|---:|
| Cycles before | 958,272 | 853,312 |
| Cycles after | 924,144 | 848,212 |
| Cycles saved | 34,128 (3.56%) | 5,100 (0.60%) |
| Peak tick | 16,966 → 16,177 | 15,326 → 14,989 |
| MultI calls | 632 → 192 | 248 → 192 |
| Calls switched to generated MultB | 440 | 56 |

The [VM measurements](frames.csv) include empty runs and separate play
and drawing times. Change executes eight times and the three MoveEnemy
sites execute 16 times each. TakeItem accounts for 384 more calls in the
clean run. Setup is outside the measurement interval. The cycle totals
include placement effects. For example, drawing takes 20 more cycles
in the four-enemy workspace run.

The [workspace PAL replay](pal.csv) completed 22 rooms in 38,481 frames
with 393 redraw checks and no missed frames. The peak fell from 138 to
136 of 156 VCOUNT units in room 6. Every other column agrees with the
[earlier replay](../6502-provider-consistency/pal.csv). Practice, restart,
pause, overlap, clipping, death and retry checks also passed.

### Lander and Bench

The workspace cartridge version of Lander saves 52 bytes in DrawDigit
and 11 in DrawLives. One newly linked 43-byte MultB leaves 20 bytes saved.
The standalone image already had that helper and saves 16 in DrawDigit.
In the clean build the proposed products initially saved 55 bytes on
cartridge and 51 standalone. The candidate then lost a 71-byte placement
saving in MakeTables. Final sizes would have grown by 16 and 20 bytes.
The compiler retained the original images.

In the clean benchmark suite the multiplier for `CARD(glyphRow)*40`
changes in LIPSUM.WriteGraphics8. The wider `CARD(y)*320` stays on MultI.
The workspace already reduces the inner loop product.

| Whole procedure, including callees | Before cycles | After cycles |
|---|---:|---:|
| Clean standalone WriteGraphics8, row 0 | 164,886 | 150,686 |
| Clean standalone WriteGraphics8, row 23 | 165,220 | 151,020 |
| Workspace cartridge DrawDigit | 13,254 | 12,769 |
| Workspace standalone DrawDigit | 12,846 | 12,769 |
| Workspace cartridge DrawLives | 7,227 | 7,220 |
| Workspace standalone DrawLives | 7,222 | 7,222 |

## Selection and cost

The [operand proof](../../../src/mir6502/materialize/runtime/products.rs)
uses typed MIR and existing use and definition facts. It accepts both
orders and keeps the original byte computation, including its wraparound.
Two unsigned extensions can surround a load of the second input. That
load stays in place. The extension must have no other consumer.
Earlier constant and loop strength reductions retain priority.

[Selection](../../../src/mir6502/byte_products.rs) compares one group of
opportunities against normal helper selection. It skips the alternative
without a proven candidate and a surviving general multiply in a candidate
routine. The alternative also permits direct byte products to share the
generated routine on cartridge. The final executable comparison includes
runtime dependencies, placement and branch sizes. The alternative now
starts from the chosen placement when a valid checkpoint is available.
Otherwise the compiler rebuilds it from the original MIR. A tie, unmeasurable
candidate or failed alternative retains the control. The materialized MIR
inspection path uses its own linked size before final parameter placement.

The [small programs](cases.csv) use the declarations in the selector
tests. The MultB and MultI columns count static call sites. With only `c=CARD(a)*40`, cartridge keeps the 46-byte image and
resident MultI. Standalone drops from 190 to 73 bytes when its last
general multiply disappears. Adding `d=w*40` keeps both original images.
Adding `e=a*b` as well makes MultB available in standalone and saves 16
bytes. Four eligible products together save nine bytes on cartridge.
The private `SYSLIB::MultB` dependency of MultI has a different calling
contract from the generated `ACTIONC::MultB`.

The [stride-20 test](../../../src/mir6502/materialize/address_values.rs)
holds helper selection fixed when evaluating indexed addresses and then
checks the combined result. In standalone mode the indexed local read
removes the last required general multiply, allowing two byte calls in
Address and AddressExpanded. With indexed addresses enabled, the final
XEX shrinks from 771 to 641 bytes. Both cartridge versions are 627 bytes.

### Compile-time tradeoff

The initial implementation repeated the entire backend search for an
eligible program. The [checkpoint replay measurements](../../archive/reviews/MIR6502_BYTE_PRODUCT_COST_AUDIT.md#compiler-cost)
show how much of that cost remains. A requested peephole report replays
the winner for diagnostics.

The original [workspace timings](timing.csv) use a warm-up (iteration zero) and
three alternating measurements per compiler. The qualification jobs ran
concurrently, so the table reports median process CPU seconds. All output
files were checked against the corresponding XEX.

| Program and runtime | Before | After |
|---|---:|---:|
| Mr. Robot, standalone | 10.333 | 20.034 |
| TN, cartridge | 4.412 | 4.363 |
| TN, standalone | 4.483 | 4.294 |

Mr. Robot paid for the comparison. TN has direct byte products and skips
the trial. Small timing differences on TN are within run-to-run variation.

## Reproduction and checks

Use the release compiler with `--mode mir6502`, the runtime, origin and
source from the image table, plus `--module-path samples/mr-robot/practice`
for Mr. Robot. The [practice VM test](../../../tools/vm-runtime-tests/tests/mr_robot.rs)
specifies the input, counters, display checks and tick boundaries.
The [PAL instructions](../../../samples/mr-robot/README.md#build-and-test)
describe the optional local original room pack.

The procedure checks use py65 from entry through RTS with a sentinel
at $2000 and a stack check. WriteGraphics8 uses the linked 40-character
text at column 0, screen $8000 and synthetic glyph byte `(17*i+3)&255`
at $E000+i. Compare the entire screen and guard bytes to the expected
eight glyph rows. For Lander use row pointers to $8000+40*i and fill the
screen and guards with $55. Draw digit 9 at x=35 in color 3 or draw two
lives, then compare every byte with a reference pixel update.

Initial release qualification passed 1,759 MIR6502 library tests and 206
integration tests across the MIR6502 and MADS targets in the workspace.
The first library run exposed the stride-20 assertion described above.
The full library selection passed after updating that test. The clean
export passed 618 tests across the 141 binaries in the 6502 VM crate.
The harness reported 29 ignored host tests and 16 ignored VM tests.
The workspace also passed the arithmetic and TN address VM tests,
the practice timing check and the Boing and Lander replays.
