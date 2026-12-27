# MIR6502 generated code after shared indexing and byte products

> **Historical evidence.** See the [follow-up results](../6502-multiplication-specializations/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

23 December 2026 · Atari 6502 · Clean compiler and inputs at `b6a2cf4b`

**Shorten the compiler-generated unsigned byte multiplier first.** A
32-byte version of the 43-byte routine improved four workloads without
changing their source or adding an optimizer pass. Eight of 28 images
shrank. The other 20 stayed byte-identical. Then let the existing selector
recognize a byte loaded immediately after a widening conversion. Together
the two compiler experiments cut MONTECARLO from 8.59 to 5.11 million cycles.

For **Mr. Robot specifically**, the bigger opportunity is computing
`row * 40 + column` when the caller has already checked the row. For
**Boing**, a private counter in X is a useful first step even while
the compiler must retain both full addresses.

[December priorities](../../archive/snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#current-order) · [Reproduction and checks](reproduce.md) ·
[Clean images](images.csv) · [Workspace images](workspace.csv) · [Compiler experiments](changes.csv)

## Current quality

The compiler produced a smaller XEX than the older `--mode optimized`
backend in all 26 comparable builds. Median reductions across the 13
programs were **8.3% standalone** and **12.1% cartridge**. The older
backend still rejects the compound condition in
[Climb](../../../samples/mr-robot/play.act#L295) on both runtimes.
These are corpus medians. Several Toolkit programs share library code.

| Program | Older standalone | MIR6502 standalone | MIR6502 cart | Standalone change since `b15d0a7e` |
|---|---:|---:|---:|---:|
| Integer and pointer suite | 6,816 | 5,884 | 5,085 | −27 |
| Boing | 10,412 | 7,036 | 6,305 | −72 |
| Lander | 9,117 | 8,576 | 7,776 | −105 |
| TN | 10,864 | 9,566 | 9,427 | 0 |
| Mr. Robot practice | unsupported | 12,948 | 12,602 | −144 |
| KALSCOPE | 4,087 | 3,990 | 3,069 | −32 |
| SORT.DM1 | 4,809 | 4,722 | 3,855 | 0 |

Against the [pre-indexing baseline](../6502-shared-index/images.csv),
seven of 27 clean builds shrank, two changed without growing and 18
matched byte for byte. The practice cartridge build is new to this
comparison. The main changes came from [shared indexing](../6502-shared-index/README.md),
[runtime placement](../6502-provider-consistency/README.md) and
[byte products](../6502-byte-products/README.md). The subsequent
[compile-time work](../6502-post-layout/production.md) preserved output.

**Keep the two trees separate.** Pending compiler and sample changes
alter eight current images across Bench, KALSCOPE, Lander and Mr. Robot.
In particular the workspace already replaces a hot multiplication with
shifts. It also changes the KALSCOPE source. All 28 workspace executables
and listings matched the [previous qualification](../6502-layout-transfer/qualification.csv).
The following compiler experiments start from clean sources.

## 1. Shorten generated MultB

The [current helper](../../../src/mir6502/runtime.rs#L9) shifts a
two-byte multiplicand left and conditionally adds both bytes to a
two-byte result. The trial keeps the high product byte in A. It shifts
one multiplier bit into carry, conditionally adds the multiplicand to A,
then rotates the carry, A and the low product byte right together. The
next multiplier bit is now in carry. Eight rounds produce the full word.
The same compiler-owned helper serves both runtimes. SYSLIB's separate
multiply routine and the cartridge ROM remain unchanged.

| Measured path | Current cycles | Helper trial | Saving |
|---|---:|---:|---:|
| One call, uniform average over all 65,536 pairs | 290 | 171 | 41.0% |
| LIPSUM.WriteGraphics8, row 0, cartridge | 164,563 | 118,683 | 27.9% |
| Same row, standalone | 150,686 | 120,286 | 20.2% |
| Lander DrawDigit, either runtime | 12,769 | 11,345 | 11.2% |
| TN SwapWin, standalone | 963 | 874 | 9.2% |
| TN Copy, three files, standalone | 38,934 | 37,684 | 3.2% |
| TN Copy, twenty files, standalone | 249,902 | 245,966 | 1.6% |
| Mr. Robot, 64 ticks with four enemies | 924,144 | 885,064 | 4.2% |

There are two effects. Seven existing users save 11 linked bytes each.
In the cartridge suite the smaller helper also changes the compiler's
decision. The caller code shrinks by 36 bytes, paying for the new
32-byte helper with four bytes to spare. The cartridge TN image
still uses the ROM multiply and its timings stay unchanged. These
distinctions are why the [linked comparison](../../../src/mir6502/byte_products.rs)
should stay in place.

The [exhaustive check](check_helper.py) ran the actual linked routines
in binary mode. At the practice addresses every pair ran faster
(214–366 cycles before, 155–187 after). Every product, Y, stack pointer,
final scratch byte at $82–$87 and adjacent guard matched. The overflow
flag differed for 19,299 pairs. The [private ABI](../../../src/mir6502/runtime_contracts/signatures.rs#L4)
allows flag clobbers. Check consumers of inferred exit facts before
shipping. Keep the existing scratch reservation. Extend the
[unit test interpreter](../../../src/mir6502/runtime.rs#L406) for both
forms of ROR and requalify the real linked callers and page crossings.

## 2. Accept the second captured byte

In [MONTECARLO](../../../samples/benchmarks/bench/montecarlo.act#L15),
`CARD(randomValue)*randomValue` still calls MultI. MIR loads a byte,
extends it to a word, loads the other byte, then multiplies. The
[precheck](../../../src/mir6502/materialize/runtime/products.rs#L55)
expects the last operation before multiplication to be an extension.
The operand proof also stops at the intervening load.

The experiment accepts that load when it supplies the other input.
Both captures stay in order. It needs no assumption that the two
reads are equal. A separate source control adding an explicit `CARD`
around the right operand produced exactly the same two images as the
selector trial with the original source.

| Compiler experiment | Suite cart bytes | Suite standalone bytes | MONTECARLO cycles |
|---|---:|---:|---:|
| Current | 5,085 | 5,884 | 8,587,153 |
| Shorter helper | 5,081 | 5,873 | 8,587,153 |
| Recognize the second load | 5,049 | 5,841 | 7,337,517 |
| Both changes built together | 5,038 | 5,830 | 5,108,882 |

The selector change by itself affected only these two builds. Check
distinct and repeated inputs, both operand orders, intervening effects,
multiple users and signed extensions. A cast must preserve the original
byte computation, including wrap. Keep volatile reads at their original
sites. The workload checked all 20,000 simulated input reads and 7,793
hits against an independent calculation.

## 3. Use proven bounds in address calculations

In [TakeItem](../../../samples/mr-robot/play.act#L201) the outer loop
checks the row against 20. [Support](../../../samples/mr-robot/play.act#L176)
rejects negative values and rows at or above 20. In the four-enemy
workload those two paths account for 384 calls to generated MultB
and 128 to MultI respectively. On each accepted path, five times the
row is at most 95. The listing trial forms that byte, shifts it left
three more times and carries only the last two shifts into the high
byte. The final variant keeps the low byte in A for the column addition.

| Practice image, four enemies | XEX bytes | Cycles for 64 ticks | Peak tick |
|---|---:|---:|---:|
| Current clean build | 12,948 | 924,144 | 16,177 |
| Only TakeItem | 12,957 | 834,672 | 14,779 |
| Only Support | 12,951 | 885,936 | 15,580 |
| Both row products | 12,960 | 796,464 | 14,182 |
| Both, with direct column addition | 12,945 | 790,960 | 14,096 |
| Direct addition and shorter helper together | 12,934 | 786,056 | 13,875 |
| Current workspace | 13,024 | 848,212 | 14,989 |
| Workspace with direct addition and both row products | 12,991 | 790,960 | 14,096 |

The two-site trial saves **14.4% clean** and **6.75% in the workspace**.
The helper benefit overlaps, falling to 4,904 cycles once these sites
are handled. On the workspace alone, substituting the shorter helper
in the listing saves 5,084 cycles. The pending strength reduction has
already removed 384 of 440 generated helper calls.

This is a larger compiler project. Prove the bounds on every incoming
path, including the inner backedge through Covered. Keep both signed
guards. Check input stability, register and scratch lifetimes, carry,
required memory reads and the full linked cost. Use typed range facts
and general constant scaling. Avoid a special case for 40 or screen
coordinates. [All practice results](practice.csv) include a no-enemy
control. [Exclusive costs](routines.csv) show DrawRow and Paint still
take 100,792 and 76,048 cycles on clean HEAD. SArgs takes 65,560 across
400 calls. Frame specialization remains a separate size-sensitive task.

## 4. Remove copies and simplify comparisons

[Seven standalone kernels](kernels.csv) keep their previous cycle
counts despite the smaller suite image. MIR6502 wins five comparisons.
GUESSING and MONTECARLO still trail the older backend by 21.6% and 2.3%.

| Kernel | Older optimized | MIR6502 | Trial | Change tested |
|---|---:|---:|---:|---|
| COUNTDOWN_FOR | 42,444,446 | 22,065,346 | — | No change |
| COUNTDOWN_WHILE | 36,222,235 | 18,666,674 | — | No change |
| BSORT | 7,511,081 | 2,306,991 | 1,918,371 | Keep the right element in A |
| SIEVE1028 | 10,454,387 | 9,586,528 | 8,811,923 | Compare the high byte |
| SIEVE1899 | 16,112,914 | 16,089,786 | 14,835,086 | Compare the high byte |
| GUESSING | 14,190,293 | 17,252,712 | 13,808,456 | Directly store both lanes |
| MONTECARLO | 8,392,633 | 8,587,153 | 5,108,882 | Combined compiler trial above |

* **GUESSING** stages the byte subtraction and a zero in two spills,
  then reloads both to store a word. Four absolute instructions execute
  215,266 times apiece. Direct stores save 12 bytes and 3,444,256 cycles.
  Only the suite contains this exact pattern, three sites per runtime.
  Treat it as a focused fix. Prove both destination lanes, source order,
  dead staging and the absence of overlap.
* **BSORT** reloads the right element through Y after comparing it via
  `$8001,X`. Reusing A saves eight bytes and 388,620 cycles. Require the
  same effective address, ordinary memory and a still-valid value.
* **Both sieves** can test an inclusive unsigned $1FFF bound with the
  high byte alone. This saves eight bytes per kernel and about 8% in
  each. Preserve observable low-byte reads and live flags.
* The two countdown loops end with different counter values. Keep their
  source semantics distinct.

## 5. Improve loop counters independently of pointer proofs

[Measured calls](calls.csv) match across cartridge and standalone on
both alignments. The following numbers include entry through RTS.

| Routine and experiment | Body bytes | Aligned cycles | Crossing cycles |
|---|---:|---:|---:|
| Boing Blit, current | 90 | 42,388 | 42,396 |
| Carry the column in X, retain both address calculations | 84 | 37,396 | 37,404 |
| Direct indexed accesses, memory counter | 64 | 19,936 | 19,953 |
| Direct indexed accesses, Y counter | 58 | 13,696 | 13,713 |
| Lander BlitXor, current | 62 | 2,171 | 2,184 |
| Carry the column in Y, keep the $E2 store | 58 | 1,787 | 1,800 |

The two counter-only changes save **11.8% and 17.7%**. Each writes the
final column after the inner loop. Prove the counter private, register
availability on every edge, and exit state including caller-visible
registers. Both tests also passed with three overlapping buffer layouts.

Boing's more aggressive trials are conditional. The destination comes
from [OS.SAVMSC](../../../samples/reaction/boing.act#L200). Changing to
indexed mode can introduce a preliminary read on a different page.
[Scratch use and page safety](../6502-shared-index/README.md#why-boing-keeps-the-additions)
still need independent proofs. RAM overlap tests cannot resolve hardware
side effects. No change to alias policy follows from these timings.

In [TN Range](../../../samples/tn/modern/LIB.ACT#L779), replacing four
copies to $AC/$AD with direct parameter-pair accesses saves 32 bytes.
The two measured key paths fall from 327/350 to 291/314 cycles with a
stubbed Getchar. Prove the scratch state dead across all paths and
preserve the pointer reads around calls and writes. The real panel and
copy workload above is the stronger reason to prioritize multiplication.

## Image size

* The largest remaining measured savings come from **linker reachability**
  around inline assembly. Removing unused PMHit and Graphics in temporary
  [PMG](../../../samples/toolkit/modern/PMG.ACT) sources saved 114 bytes
  cartridge and 347 standalone in DM1. Removing PMCreate too saved 328
  and 656 in DM2. These are size controls. A linker must prove references,
  relocations, internal entry points, fallthrough and layout independence.
* **Boolean returns** in [Known](../../../samples/mr-robot/room.act#L40)
  and [Ladder](../../../samples/mr-robot/play.act#L291) still create 13
  intermediate Boolean stores. Direct return paths in source copies
  shrank the practice file by 233 bytes and saved 3,072 cycles in 64
  ticks. Both functions returned the expected result in A and $A0 for
  every byte. Restrict changes to pure comparisons and preserve required
  evaluations. Known executes outside the timed interval.
* Leave general **zero-page allocation** alone. The fast paths above
  already have usable ZP operands. The remaining costs arise from
  arithmetic, staging and repeated address formation. The
  [placement audit](../6502-zp-placement-after-policy/README.md)
  found little competition for legal slots.
