# MIR6502 shared-index byte accesses

22 December 2026 · Atari 6502 · Optimized MIR6502

**Boing saves 1,248 cycles per Blit call and Lander saves 48 per
BlitXor call.** The savings hold on both alignments and runtimes.
The [selector](../../../src/mir6502/materialize/pointer_retention/shared_index.rs)
can remove both additions when it proves the pointer pages safe. Boing
still calculates both addresses. Its saving comes from reusing Y = 0.

## Whole calls

The table compares the working tree at `b15d0a7e` and `50ea403c`, with
the same pending changes on both sides. Procedure bytes include the
entry sequence. XEX bytes cover the linked file. ZP counts distinct bytes
addressed by direct ZP operands or indirect pointer pairs in the measured
procedure. These counts stayed constant in all four cases.

| Routine | Runtime | Procedure bytes | XEX bytes | Aligned cycles | Unaligned cycles | ZP bytes |
|---|---|---:|---:|---:|---:|---:|
| [Boing Blit](../../../samples/reaction/boing.act#L170) | cartridge | 92 → 90 | 6,307 → 6,305 | 43,636 → 42,388 | 43,644 → 42,396 | 8 |
| Blit | standalone | 103 → 101 | 7,108 → 7,106 | 45,055 → 43,807 | 45,064 → 43,816 | 7 |
| [Lander BlitXor](../../../samples/reaction/lander.act#L84) | cartridge | 63 → 62 | 7,909 → 7,908 | 2,219 → 2,171 | 2,232 → 2,184 | 7 |
| BlitXor | standalone | 79 → 78 | 8,762 → 8,761 | 3,089 → 3,041 | 3,102 → 3,054 | 11 |

Final placement traces also show the same named parameter and local
homes across each program. They occupy eight distinct ZP bytes in Boing
cartridge, five in standalone and 19 in both Lander builds.

## When both additions disappear

The [neutral program](bytes.act) isolates the selections. Both runtimes
produce the same sizes and timings at `$3000`. One and Mixed copy 256
bytes from `$54FE` to `$50FF`. Mix XORs five bytes with reversed argument
order. Each measurement starts with freshly initialized buffers.

| Procedure | Selection | Procedure bytes | Whole-call cycles | ZP bytes |
|---|---|---:|---:|---:|
| One | Both pointer pairs in ZP | 78 → 51 | 18,722 → 9,504 | 9 → 5 |
| Mixed | Inline destination, ZP source | 94 → 75 | 19,250 → 13,104 | 7 → 5 |
| Mix | Ordered XOR | 29 → 26 | 201 → 181 | 6 → 5 |

One transfers the index from A to Y, loads through the source and stores
through the destination. Mixed transfers the index first, then copies the
two destination bytes to `$AA/$AB` before each source read. The counter
stays in memory. All 256 index values execute, including page crossings.

The linked program starts at 248 bytes. The index transfer in `53d3d071`
reduces it to 245 bytes, the resident pair selection in `9212e26e` to 218,
and inline destination support in `7e34cdc7` to 199. The zero-offset
fallback leaves these three procedures unchanged. The transfer accounts
for the entire Lander improvement and the fallback for the entire Boing
improvement.

## Why Boing keeps the additions

The incoming A value agrees with the column reload on entry and on
the backedge. Both scratch pairs die after the store. Two independent
checks still prevent removal of the full addresses.

* The selected layout uses `$AA/$AB` for named storage in other routines,
  including MakeFrames. The global scratch check cannot certify these
  bytes as private.
* Both bases come from unrestricted pointer arguments. An indexed
  store reads a preliminary address, and a crossing load can read an
  extra address. For example, `$D0FF + 1` can read `$D000` before
  accessing `$D100`. The selector requires a known high byte on every
  incoming path and checks the entire range from the page start through
  offset 510 against ordinary RAM and the execution map. This covers
  every low byte and index, including the preliminary read.

The fallback keeps the two full calculations and both scratch pairs.
It drops the second `LDY #0` only when N and Z are dead. The source load
already sets up Y for the store. This saves two bytes in the procedure
and two cycles on each of 52 × 12 elements.

## Baseline

The workspace includes pending NIR index-loop and MIR6502 home-selection
work. The [image comparison](images.csv) also covers both revisions
with clean sources and compiler. The four blitter timings and byte
savings match across trees. Clean Lander starts 81 bytes smaller in
standalone and 77 bytes smaller on cartridge. The pending edits also
include a change to the KALSCOPE source. Compare within each tree.

[Phase tracing](../../MIR6502_PHASE_TRACING.md) and listings at `$3000`
show these counts per element in the selected placement. Arrows compare
input to output of pointer retention. Pair copies exclude full additions.

| Routine | Runtime | Pointer homes | Full additions | Pair copies | Temporary stores | Y loads | Final indirect operands |
|---|---|---|---:|---:|---:|---:|---|
| Blit | cartridge | Both ZP | 2 → 2 | 0 → 0 | 0 → 0 | 2 | Load, store |
| Blit | standalone | Inline destination, ZP source | 2 → 2 | 0 → 0 | 0 → 0 | 2 | Load, store |
| BlitXor | cartridge | Both ZP | 0 → 0 | 2 → 0 | 2 → 1 | 1 | Load, XOR, store |
| BlitXor | standalone | Both ZP | 0 → 0 | 2 → 1 | 2 → 2 | 1 | Load, load, store |

The [VM controls](../../../tools/vm-runtime-tests/tests/address_generation.rs)
cover two rows of seven bytes at stride 23, a five-byte XOR in reverse
parameter order and a single copy at index 255. They compare the sequence
of memory accesses and bytes with an independent sequential reference,
including overlapping buffers, on both runtimes with raw and optimized NIR.
The inline destination test copies from `$54FE` to `$54FF` so each store
must change the next load, including across the page boundary.

## Ordered XOR

The neutral VM test sees `TAY`, the source load, an indexed XOR through the
destination and the store through that same pair on both runtimes. The
existing [direct selector](../../../src/mir6502/materialize/pointer_retention/direct.rs)
already combines the reads in this order. The new rewrite replaces the
adjacent Y reload. [Terminal cleanup](../../../src/mir6502/late_cleanup/scoped.rs)
can then remove the store when it proves the definition dead and private.

In Lander the transfer alone saves one byte in the procedure and one
cycle on each of 12 × 4 elements. The final placement still writes the
column temporary. On cartridge it overlaps homes in PixC, Num and Hud
at `$E2`. The standalone column and payload at `$E6/$E7` overlap SPix.
The cleanup trace reports `uncertified-invocation-home` at these addresses. Removing
the stores would require proof that the other routines cannot observe
these definitions.

The standalone SArgs routine also contributes an unresolved machine read
to the [scratch inventory](../../../src/mir6502/late_cleanup/mod.rs).
There is no complete independent overwrite of the final `$AC/$AD` copy
before a possible observation. The source copy can disappear because the
destination setup overwrites both lanes. Keep the final copy and its
payload spill. The inventory leaves the read unresolved. It does
not establish an actual read of either byte during the measured call.

## Reproduction and checks

The [image comparison](images.csv) lists sources, origins, runtimes,
sizes and SHA-256 digests. Build with `actionc --mode mir6502`, setting
`--runtime`, `--origin`, `--listing` and `-o` for each input. Add
`--module-path samples/mr-robot/practice` for the practice image.
Only the four blitter images changed in each tree. The other 23 matched
byte for byte, including the practice image at 13,092 bytes clean and
13,116 bytes in the workspace, so no additional live PAL replay was needed.

Use the [whole-call protocol](../6502-address-generation/README.md#reproduction-and-checks)
with source and destination at `$7000/$9000` and `$70FF/$90FE`. Advance
the destination by 40 bytes per row. Repeat with the destination one
byte before the source, equal to it and one byte after it at source
`$70FF`. Compare against a sequential reference that sees earlier writes.
The runs checked the buffers, padding, guards, stack and return to the
sentinel. TN Range stayed at 327 and 350 cycles on both runtimes.
Mr. Robot Compose stayed at 395, 372 and 378 cycles for the blank,
aligned and crossing paths in the workspace and 400, 377 and 383
cycles in the clean tree.

MADS reproduced the final neutral, Boing and Lander binaries at
`$3000` and after relocation to `$41C7`, with LF and CRLF listings on
both runtimes. The neutral source also compiled identically with both
line endings. All 12 unoptimized MIR6502 images matched the baseline
for these three sources with raw and optimized NIR on both runtimes.

Release qualification covered the MIR6502 library tests and 38
integration targets in the workspace, including the three MADS targets
(1,950 passed, 29 ignored). The clean compiler passed the full 6502 VM
crate with its default features (614 passed, 16 ignored). The final
overlap assertion also passed in the workspace and in a fresh run of
the clean `address_generation` target.
