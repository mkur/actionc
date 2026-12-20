# PMMove buffer reads and caller placement

20 December 2026 · MIR6502 at `fd910253` · origin `$3000`

**PMMove takes three register inputs and no fixed ZP inputs.** In both
runtimes the caller must still protect 252 potentially observable ZP bytes
before home selection. An unresolved graphics pointer causes that restriction.
The [entry test](../../../src/mir6502/analysis/known_callees/block_reviews.rs)
checks the distinction using the maintained DM2 source.

The [copy and merge loops](../../../samples/toolkit/modern/PMG.ACT#L202-L254)
both read through `PlPtr`. Their reviews establish relative offsets from 0
through 255. Before either loop, the call to `PMAdr` defines `$A0/$A1` and
the size lookup defines `$AC/$AD`. The old values of those four bytes cannot
reach the reads. The other 252 bytes remain possible physical observations.
The [placement query](../../../src/mir6502/parameter_homes/handoff.rs)
also accounts for direct inputs and outgoing arguments. The program's
other physical observations exclude `$A0/$A1` and the allocator reserves
`$AC/$AD` for pointer scratch.

## What would justify reducing the guard

An exact value of `HiMem` is unnecessary for excluding the current
[home pool](../../../src/mir6502/parameter_homes/zero_page.rs#L127-L151).
The following calculation assumes the mode and aligned base established
by [PMGraphics](../../../samples/toolkit/modern/PMG.ACT#L35-L87) remain
paired and the size and waste tables retain their initial values.
[PMAdr](../../../samples/toolkit/modern/PMG.ACT#L107-L121) adds the waste
and a bank index from 0 through 4 times the bank size.

| Mode | Base alignment | Five offsets from base | ZP reached by the full reviewed span |
|---|---:|---|---|
| 1 | `$0800` | `$0300` to `$0700` in steps of `$0100` | None |
| 2 | `$0400` | `$0180` to `$0380` in steps of `$0080` | At most `$00–$7F` |

Enumerating every aligned 16-bit base, all five banks and all 256
offsets gives 160 starts in mode 1 and 320 in mode 2. Only the last
mode 2 window, starting at `$FF80`, can wrap into ZP. The lowest pool
address is `$A0`. The wider review span therefore suffices even without
proving a tighter loop bound for the 128-byte banks.

This is a conditional calculation. A compiler proof must cover every
reaching assignment, including failed setup and mode changes. It must
connect the returned address to both bytes of `PlPtr` and rule out
redirection through the pointer cell or its carrier between accesses.
It must also account for hardware and bank controls and protect the old
inline locations in the actual layouts. Alignment alone cannot establish
all of those facts. The current local origin analysis stops at the call
that produces the pointer. Neither the block fingerprint nor a single
successful VM run establishes the missing producer guarantee.

## Qualification

The six optimized images matched the earlier `c8d6da5c` measurements
byte for byte. The changes preserve the existing placements.

| Input | ActionCart XEX bytes | Standalone XEX bytes |
|---|---:|---:|
| [PMG.DM1](../../../samples/toolkit/modern/PMG.DM1) | 1,620 | 2,172 |
| [PMG.DM2](../../../samples/toolkit/modern/PMG.DM2) | 1,675 | 2,361 |
| [MUSIC.DEM](../../../samples/toolkit/modern/MUSIC.DEM) | 3,117 | 3,829 |

Removing the unresolved-read guard in an isolated experiment saved ten
bytes per DM2 image by moving `x`, `y` and `CTR1`. The same relaxation
corrupted a numeric pointer read in 255 of 256 inputs on a cartridge
control. The [VM regressions](../../../tools/vm-runtime-tests/tests/home_admission/indexed.rs)
cover a literal pointer read and the same reviewed copy with either a
mutable raw pointer or an ordinary array. For the native reproducer,
all 256 inputs now return the expected byte on both runtimes.
The independent write checks for `ctr` across `PMClear` and `PMMove`
still apply.
