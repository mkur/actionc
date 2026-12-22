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

## Ordered XOR

The neutral VM test sees `TAY`, the source load, an indexed XOR through the
destination and the store through that same pair on both runtimes. The
existing [direct selector](../../../src/mir6502/materialize/pointer_retention/direct.rs)
already combines the reads in this order. The new rewrite replaces the
adjacent Y reload. [Terminal cleanup](../../../src/mir6502/late_cleanup/scoped.rs)
can then remove the store when it proves the definition dead and private.

In Lander the transfer alone saves one byte and one cycle for each of the
48 elements. The final placement still writes the column temporary.
The cartridge temporary at `$E2` overlaps homes in PixC, Num and Hud.
The standalone column and payload at `$E6/$E7` overlap SPix. The cleanup
trace reports `uncertified-invocation-home` at these addresses. Removing
the stores would require proof that the other routines cannot observe
these definitions.

The standalone SArgs routine also contributes an unresolved machine read
to the [scratch inventory](../../../src/mir6502/late_cleanup/mod.rs).
There is no complete independent overwrite of the final `$AC/$AD` copy
before a possible observation. The source copy can disappear because the
destination setup overwrites both lanes. Keep the final copy and its
payload spill. The inventory leaves the read unresolved. It does
not establish an actual read of either byte during the measured call.
