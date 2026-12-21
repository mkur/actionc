# MIR6502 code generation priorities

21 December 2026 · Recommended order for Atari 6502 code size and execution speed

**Start with indexed records.** Then make better use of pointers already in
zero page. Both changes let programmers keep readable Action! records and
array expressions in fast loops. Keep the current ZP placement order.

The [address generation and reuse design](MIR6502_ADDRESS_GENERATION_DESIGN.md)
defines the shared correctness and cost rules for priorities 1–3.
The [measured implementation](benchmarks/6502-address-generation/README.md)
records which opportunities paid off and which remain open.

The ranking weighs measured cycles, whole-image size, how many programs
benefit and how much new proof is needed. The [Mr. Robot assessment](benchmarks/6502-mr-robot-codegen/README.md)
uses compiler revision `7760d5a8`. Its percentages below cover 64 practice
ticks with four enemies. The experiments overlap.

| Rank | Work | Evidence | First step |
|---:|---|---|---|
| 1 | Shorten indexed record addresses | Mr. Robot spends 1,846 instruction bytes on 29 address calculations. A shorter sequence cut cycles by 6.6% with the record layout intact. | Select cheaper scaling for a proven bounded index. Measure reuse across adjacent fields separately. |
| 2 | Use existing ZP pointer pairs directly | Mr. Robot saved 5.5% in the compositor trial. TN, Lander and Boing also repeat pointer work. | Start with indexed reads from a stable pair, then add stores and read-modify-write expressions. |
| 3 | Reduce repeated row arithmetic | The workspace build removes 384 multiply calls in Mr. Robot and saves 9.9% overall for 24 more XEX bytes. | Isolate and qualify the pending changes, then measure the remaining row products in support queries and enemy movement. |
| 4 | Prove array write destinations across calls | [SORT](benchmarks/6502-zp-placement-after-policy/README.md#sort) has 90 bytes of conditional savings per image. | Prove the two bounded writes to `List` in `AddList` first, then handle all three swap paths together. |
| 5 | Prune unused routines around inline assembly | [PMG](../samples/toolkit/modern/PMG.ACT) saved 114–664 bytes in exploratory links across two demos and two runtimes. | Treat this as a separate linker project. Prove complete dependencies and layout independence before dropping a routine. |
| 6 | Reuse expired parameter slots under pressure | [CIRCLE](benchmarks/6502-intra-routine-zp-sharing/README.md#circle-has-two-useful-lifetimes-at-entry) saved 32 bytes per image and 1.7% inside `Circle`. The same approach gave little benefit elsewhere. | Revisit when a frame runs out of legal slots. Verify lifetimes through final placement, including spills and ABI capture. |

## What to do first

1. **Record indexing.** Use a small array of ordinary records to expose
   the cost of constructing `base + index × stride`. Compare a bounded
   byte index with an unrestricted word index. Prove the product fits
   before narrowing it and propagate carry when adding the base. Cover
   page crossings, changed indices and aliased writes. Extend the
   [existing record base reuse work](../surveys/tn/record-base-reuse-plan.md)
   where the base, index and physical pair remain valid. The experiment
   suggests 1,104 fewer instruction bytes before relinking. The separate
   1,820-byte XEX saving required rewriting the source as parallel arrays.
2. **Pointer operands.** Extend the [fixed ZP selector](MIR6502_FIXED_ZP_POINTER_INDEX_PLAN.md)
   to eligible compiler-assigned pairs. Use TN's `Range` and Lander's
   `BlitXor` for direct `(zp),Y` accesses. Then tackle Boing's case where
   one pointer lives in ordinary memory. Preserve access order, pointer
   updates, alias behavior and live registers and flags.
3. **Row arithmetic.** Compare helper calls, shift/add sequences and reuse
   of a common row base. Keep target-independent range and loop facts in
   verified NIR and choose 6502 instructions in MIR6502. Count the helper
   and its callees. The workspace result includes several pending changes,
   so measure each contribution before attributing the gain.

## Why pointer work comes before more row arithmetic

The [Mr. Robot measurements](benchmarks/6502-mr-robot-codegen/routines.csv)
show a large row arithmetic cost. The working tree already removes the
dominant multiply site. Checking other programs found repeated pointer
setup inside two graphics loops and four eight-byte copies in
[TN's Range](../samples/tn/modern/LIB.ACT#L774) on both runtimes.

| Standalone routine | Bytes processed per call | CPU cycles per call | Cycles spent on address setup |
|---|---:|---:|---:|
| [Boing Blit](../samples/reaction/boing.act#L170) | 624 | 45,055 | 23,712 (52.6%) forming two addresses per byte |
| [Lander BlitXor](../samples/reaction/lander.act#L84) | 48 | 3,665 | 1,152 (31.4%) copying two ZP pairs per byte |

These are costs in the existing code. Replacement instructions will
consume some of those cycles. The [standalone builds](../samples/reaction/README.md#build-and-run)
at `$3000` ran in py65 from routine entry through RTS. Source and
destination started at `$7000` and `$9000`. Repeating with `$70FF` and
`$90FE` took 45,064 and 3,678 cycles respectively. The setup counts
were unchanged. Both runs checked output, row gaps, buffer guards,
source preservation and stack balance.

## What can wait

- **General ZP retuning.** Only three of 161 inline byte and word
  declarations lost a legal slot to competition in the
  [ten-program audit](benchmarks/6502-zp-placement-after-policy/README.md#what-keeps-storage-inline).
  Preserve the 428 bytes already saved by placement in Mr. Robot.
- **Further compile-time tuning.** Keep [TN release timings](benchmarks/6502-tn-post-lazy/README.md)
  as a regression check. Reopen this if new work makes compilation materially slower.
- **TN entry stores.** At `7760d5a8` both runtimes already emit a five-byte
  `Position` and a twelve-byte `Relpos` without saving unused arguments.
  Keep the [behavior checks](../tools/vm-runtime-tests/tests/tn_checked_arena.rs#L332).

For each change, compare complete XEX sizes, cycles on the affected path
and correctness on the applicable runtimes. Use the
[Mr. Robot VM test](benchmarks/6502-mr-robot-codegen/README.md#reproduce-the-baseline)
for quick feedback and the [22-room PAL replay](../samples/mr-robot/README.md#build-and-test)
to check frame deadlines when the game changes. Keep sample-specific
logic out of the compiler.
