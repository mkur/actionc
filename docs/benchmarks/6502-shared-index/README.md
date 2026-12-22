# MIR6502 shared-index byte accesses

22 December 2026 · Atari 6502 · Optimized MIR6502

## Baseline

Built at `b15d0a7e` with the pending workspace changes including NIR
index-loop and MIR6502 home-selection work. Use the same checkout for both
sides of each comparison. The four whole-call timings match the clean
reference. The standalone and cartridge Lander images start 81 and 77
bytes larger respectively. These differences predate this work.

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
