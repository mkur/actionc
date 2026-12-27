# MIR6502 code generation priorities

**Historical snapshot.** The rankings below reflect the decisions at
`e2e18774`. Relative links have been adjusted for this location.
See the [release assessment](../../benchmarks/6502-release-quality/README.md#earlier-recommendations)
for the status of each proposal.

23 December 2026 · Argument capture qualification

**Priorities 1 through 4 are implemented.** The multiplication
[qualification results](../../benchmarks/6502-multiplication-specializations/README.md)
confirm eight smaller images, twenty byte-identical images and a 40.5%
cycle reduction in MONTECARLO. The shared constant helper qualifies for
the rectangle workload. Mr. Robot retains the general multiplier because
its whole-image scratch check also rejects calls, machine blocks and
other helper uses.

The [copy and comparison results](../../benchmarks/6502-copies-and-comparisons/README.md)
show a further 41 bytes saved in the suite on each runtime. The
[row address audit](../../benchmarks/6502-row-products/README.md) measures the
remaining opportunity against the faster general helper. In four-enemy
practice the specialized multiplier alone saves 4.78% of cycles. After
the five indexed table loads it saves just 0.10% of the remaining cycles.
The [compiler results](../../benchmarks/6502-row-products/compiler.md) measure
the five generated loads, including the compiler's own placement choices.

[SArgs specialization](../../benchmarks/6502-sargs/README.md) is enabled.
The stock matrix is byte-identical. With an explicit default-vector
promise, four-enemy practice saves six bytes and 4.65% of its cycles.
The next question for wide calls is whether the compiler can prove
vector preservation across more bounded writes and cover the remaining
runtime scratch readers. Expanding the copy strategies alone cannot
address either refusal.

## Current order

| Priority | Observed opportunity | First step |
|---|---|---|
| 1. Shorten generated MultB (done) | 290 → 171 cycles on average, 43 → 32 bytes. LIPSUM saves 20–28%, Lander DrawDigit 11%, standalone TN SwapWin 9% and four-enemy practice 4.2%. | Rotate the partial product through A and the low byte. Preserve scratch and the ABI. Check flag consumers, all 65,536 pairs and linked decisions on both runtimes. |
| 2. Recognize an unsigned extension followed by the other byte load (done) | MONTECARLO improves 14.6% alone and 40.5% with priority 1. | Use the same proof in candidate discovery and selection. Preserve both original reads and compare linked sizes. |
| 3. [Scale a bounded index and use Y for the column](../implementation-plans/mir6502/MIR6502_ROW_ADDRESS_IMPLEMENTATION_PLAN.md) (done) | Five Mr. Robot loads save 131 bytes with the original products. The compiler selects one shared table and saves 80 bytes and 14.45% of four-enemy cycles. | Keep an indexed fallback for unbounded products and observable helper scratch. Require a smaller linked image and replay the proof after placement. |
| 4. [Remove copies and simplify comparisons](../implementation-plans/mir6502/MIR6502_COPY_AND_COMPARISON_IMPLEMENTATION_PLAN.md) (done) | Direct stores save 20% in GUESSING. High-byte comparisons save about 8% in both sieves. Folding the index saves 11.2% in BSORT while keeping the read. | Check both result lanes and preserve observable reads. The BSORT swap still reads its right operand twice. |
| 5. [Carry private loop counters in registers](../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md) | Boing saves 11.8% using X while retaining both full addresses. Lander saves 17.7% using Y. | Prove counter privacy and register liveness across the loop and on exit. Keep the existing scratch and bus restrictions. |

For **image size**, the largest measured opportunities are still
[reachability around assembly and pure Boolean returns](../../benchmarks/6502-codegen-refresh/README.md#image-size).
Keep these separate from arithmetic. Leave general zero-page placement
and compile-time tuning alone.

The [shared-index selector](../../benchmarks/6502-shared-index/README.md),
[runtime consistency work](../../benchmarks/6502-provider-consistency/README.md)
and [widened byte products](../../benchmarks/6502-byte-products/README.md)
are in the baseline. Both blitters now have their pointer pairs in ZP.
Boing still computes both addresses. Its large conditional savings need
proofs about scratch writes and hardware reads.

## Earlier address-generation priorities

The following ranking predates the address-generation changes.

The [address generation and reuse design](../../MIR6502_ADDRESS_GENERATION_DESIGN.md)
defines the shared correctness and cost rules for priorities 1–3.
The [measured implementation](../../benchmarks/6502-address-generation/README.md)
records which opportunities paid off and which remain open.

The ranking weighs measured cycles, whole-image size, how many programs
benefit and how much new proof is needed. The [Mr. Robot assessment](../../benchmarks/6502-mr-robot-codegen/README.md)
uses compiler revision `7760d5a8`. Its percentages below cover 64 practice
ticks with four enemies. The experiments overlap.

| Rank | Work | Evidence | First step |
|---:|---|---|---|
| 1 | Shorten indexed record addresses | Mr. Robot spends 1,846 instruction bytes on 29 address calculations. A shorter sequence cut cycles by 6.6% with the record layout intact. | Select cheaper scaling for a proven bounded index. Measure reuse across adjacent fields separately. |
| 2 | Use existing ZP pointer pairs directly | Mr. Robot saved 5.5% in the compositor trial. TN, Lander and Boing also repeat pointer work. | Start with indexed reads from a stable pair, then add stores and read-modify-write expressions. |
| 3 | Reduce repeated row arithmetic | The workspace build removes 384 multiply calls in Mr. Robot and saves 9.9% overall for 24 more XEX bytes. | Isolate and qualify the pending changes, then measure the remaining row products in support queries and enemy movement. |
| 4 | Prove array write destinations across calls | [SORT](../../benchmarks/6502-zp-placement-after-policy/README.md#sort) has 90 bytes of conditional savings per image. | Prove the two bounded writes to `List` in `AddList` first, then handle all three swap paths together. |
| 5 | Prune unused routines around inline assembly | [PMG](../../../samples/toolkit/modern/PMG.ACT) saved 114–664 bytes in exploratory links across two demos and two runtimes. | Treat this as a separate linker project. Prove complete dependencies and layout independence before dropping a routine. |
| 6 | Reuse expired parameter slots under pressure | [CIRCLE](../../benchmarks/6502-intra-routine-zp-sharing/README.md#circle-has-two-useful-lifetimes-at-entry) saved 32 bytes per image and 1.7% inside `Circle`. The same approach gave little benefit elsewhere. | Revisit when a frame runs out of legal slots. Verify lifetimes through final placement, including spills and ABI capture. |

### Original implementation order

1. **Record indexing.** Use a small array of ordinary records to expose
   the cost of constructing `base + index × stride`. Compare a bounded
   byte index with an unrestricted word index. Prove the product fits
   before narrowing it and propagate carry when adding the base. Cover
   page crossings, changed indices and aliased writes. Extend the
   [existing record base reuse work](../../../surveys/tn/record-base-reuse-plan.md)
   where the base, index and physical pair remain valid. The experiment
   suggests 1,104 fewer instruction bytes before relinking. The separate
   1,820-byte XEX saving required rewriting the source as parallel arrays.
2. **Pointer operands.** Extend the [fixed ZP selector](../implementation-plans/mir6502/MIR6502_FIXED_ZP_POINTER_INDEX_PLAN.md)
   to eligible compiler-assigned pairs. Use TN's `Range` and Lander's
   `BlitXor` for direct `(zp),Y` accesses. Then tackle Boing's case where
   one pointer lives in ordinary memory. Preserve access order, pointer
   updates, alias behavior and live registers and flags.
3. **Row arithmetic.** Compare helper calls, shift/add sequences and reuse
   of a common row base. Keep target-independent range and loop facts in
   verified NIR and choose 6502 instructions in MIR6502. Count the helper
   and its callees. The workspace result includes several pending changes,
   so measure each contribution before attributing the gain.

### Why pointer work comes before more row arithmetic

The [Mr. Robot measurements](../../benchmarks/6502-mr-robot-codegen/routines.csv)
show a large row arithmetic cost. The working tree already removes the
dominant multiply site. Checking other programs found repeated pointer
setup inside two graphics loops and four eight-byte copies in
[TN's Range](../../../samples/tn/modern/LIB.ACT#L779) on both runtimes.

| Standalone routine | Bytes processed per call | CPU cycles per call | Cycles spent on address setup |
|---|---:|---:|---:|
| [Boing Blit](../../../samples/reaction/boing.act#L170) | 624 | 45,055 | 23,712 (52.6%) forming two addresses per byte |
| [Lander BlitXor](../../../samples/reaction/lander.act#L84) | 48 | 3,665 | 1,152 (31.4%) copying two ZP pairs per byte |

These are costs in the existing code. Replacement instructions will
consume some of those cycles. The [standalone builds](../../../samples/reaction/README.md#build-and-run)
at `$3000` ran in py65 from routine entry through RTS. Source and
destination started at `$7000` and `$9000`. Repeating with `$70FF` and
`$90FE` took 45,064 and 3,678 cycles respectively. The setup counts
were unchanged. Both runs checked output, row gaps, buffer guards,
source preservation and stack balance.

### Earlier deferrals

- **General ZP retuning.** Only three of 161 inline byte and word
  declarations lost a legal slot to competition in the
  [ten-program audit](../../benchmarks/6502-zp-placement-after-policy/README.md#what-keeps-storage-inline).
  Preserve the 428 bytes already saved by placement in Mr. Robot.
- **Further compile-time tuning.** Keep [TN release timings](../../benchmarks/6502-tn-post-lazy/README.md)
  as a regression check. Reopen this if new work makes compilation materially slower.
- **TN entry stores.** At `7760d5a8` both runtimes already emit a five-byte
  `Position` and a twelve-byte `Relpos` without saving unused arguments.
  Keep the [behavior checks](../../../tools/vm-runtime-tests/tests/tn_checked_arena.rs#L332).

For each change, compare complete XEX sizes, cycles on the affected path
and correctness on the applicable runtimes. Use the
[Mr. Robot VM test](../../benchmarks/6502-mr-robot-codegen/README.md#reproduce-the-baseline)
for quick feedback and the [22-room PAL replay](../../../samples/mr-robot/README.md#build-and-test)
to check frame deadlines when the game changes. Keep sample-specific
logic out of the compiler.
