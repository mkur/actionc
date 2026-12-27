# MIR6502 byte-product selection cost

> **Historical evidence.** See the [selector measurements](../../benchmarks/6502-byte-products/README.md) and
> the [MIR6502 release assessment](../../benchmarks/6502-release-quality/README.md).

22 December 2026 · Baseline `15071d76` · Implemented in `f421e5ed` and `a8ea599d`

For standalone Mr. Robot, reusing the accepted placement cut median
compiler CPU time by **39%** and produced the same executable. Of the 54
images checked, 52 were identical and the two clean Lander images shrank.

## Original cost

The original [byte-product selector](../../../src/mir6502/byte_products.rs) ran
the backend twice for a possible widening win. The [paired CPU measurements](../../benchmarks/6502-byte-products/README.md#compile-time-tradeoff)
show 10.333 seconds becoming 20.034 seconds for the Mr. Robot practice
build. TN has no qualifying extension and already skips the trial.

A release trace of the workspace practice build at $3000 with standalone
runtime counted 24 core materializations, four parameter placement trials,
48 callee summary builds and 178 emission requests. The control spends
ten materializations selecting the initial program and two trying leaf
and cross-call placements. Repeating this search to choose a multiplier
accounts for the other twelve. A 4 ms process sample put 1,865 and 1,804
of 3,669 samples in the two alternatives. The trace's bounded detail
journal filled during the second search. Work counters continue after
that limit.

## Reuse boundary

Use the [selected checkpoint](../../../src/mir6502/preparation.rs) and the
**accepted input** from [placement](../../../src/mir6502/parameter_homes.rs).
They carry different information. The checkpoint supplies the selected
optimization settings, helpers and staging context. The accepted input
also contains the winning parameter and local homes, scratch reservations
and any approved capture removals. A failed trial must leave both the
previous input and its executable available.

Changing a multiplier can change the helper inventory, its scratch
contract, spill numbering, register use, callee summaries, branch distances
and final observation ranges. Splicing routines into the old executable
would need new proofs for all these dependencies. Recompute the core once
from the chosen input, rebind helpers, rediscover any selected cross-call
spill placement and replay the downstream verification and relocation
checks. Retain the strict final load-file comparison, even when adding or
removing a helper changes the number of runtime routines.

This fixes the placement for the comparison. A new search with different
helpers might find better homes. The selector accepts the alternative
only when its complete XEX is smaller than the verified control for this
compilation. A failed replay keeps that control. If a product survives
and the checkpoint is missing or guarded, the compiler still builds the
alternative independently from the original MIR.

## Delivery and acceptance

1. Return the winning placement input alongside the executable. Verify
   selection, rollback and the fixed-local comparison independently.
2. Resume one product alternative from that input. Use the same rule for
   materialized MIR inspection before placement. A guarded or missing
   checkpoint permits only independent reconstruction. Preserve the
   control on an invalid proposal, no new byte call, a tie or growth.
   Diagnostic reporting must replay the same choice.
3. Compare with the [existing corpus](../../benchmarks/6502-byte-products/images.csv)
   and the feature-off control. Count work for the eligible practice build
   and a no-candidate control. Check both runtimes, the address-selection
   interaction, VM behavior and final artifacts. Measure compiler CPU time
   separately from 6502 execution cycles.

## Compiler cost

The [release measurements](../../benchmarks/6502-byte-products/replay-timing.csv)
use the workspace with the same pending edits in all three builds.
The control predates widening (`5c21eead`). The previous compiler
(`15071d76`) performs the second search. Replay (`a8ea599d`) uses the
accepted placement. Each series excludes warm-up iteration zero and
reports the median of three runs in rotated order. Each run checked its
XEX against the corresponding reference. Concurrent qualification jobs
affected elapsed times, so the table reports process CPU seconds.

| Program | Control | Previous | Replay |
|---|---:|---:|---:|
| Mr. Robot practice, standalone | 10.763 | 20.594 | 12.601 |
| TN, cartridge | — | 4.601 | 4.568 |
| TN, standalone | — | 4.522 | 4.581 |

Mr. Robot saves 7.993 CPU seconds. That removes 81% of the cost added
by widening. The remaining 1.838 seconds pay for one more materialization
and downstream work. The workspace XEX stays at 13,024 bytes, 74 bytes
smaller than the control. TN skips the alternative in both versions.

The [standalone trace counters](../../benchmarks/6502-byte-products/replay-work.csv)
show where the saving comes from. TN's counters match throughout.

| Mr. Robot work | Previous | Replay |
|---|---:|---:|
| Core materializations | 24 | 13 |
| Parameter placement trials | 4 | 2 |
| Callee summary builds | 48 | 26 |
| Rewrite analysis builds | 118,470 | 64,385 |
| Emission requests | 178 | 112 |
| Inner emission probes | 1,424 | 896 |

For timing, follow the [image build instructions](../../benchmarks/6502-byte-products/README.md#reproduction-and-checks)
without requesting listings. For counters, use `actionc-emit` with
`--profile modern --backend mir6502 --emit-listing --runtime standalone`
and `--trace-routine r0 --trace-mir6502 <fresh-directory>` at the same
origin and module path. Read `work` from the generated `manifest.json`.

## Output checks

All 27 workspace builds and 25 of the 27 clean builds match the
[previous images](../../benchmarks/6502-byte-products/images.csv) and assembly
listings byte for byte. The [two changed XEX files](../../benchmarks/6502-byte-products/replay-changes.csv)
come from clean Lander. The original comparison lost a 71-byte saving
in MakeTables. Replay retains all 55 named zero-page assignments in each
runtime, so the product savings now reach the final image.

| Clean Lander | Cartridge | Standalone |
|---|---:|---:|
| Final XEX bytes | 7,831 → 7,776 | 8,627 → 8,576 |
| DrawDigit cycles | 13,254 → 12,769 | 12,847 → 12,769 |
| DrawLives cycles | 7,225 → 7,220 | 7,222 → 7,222 |

The [procedure checks](../../benchmarks/6502-byte-products/README.md#reproduction-and-checks)
verified the stack, pixels and guard bytes. The [120-frame VM replay](../../../tools/vm-runtime-tests/tests/reaction.rs)
passed in both runtimes. All six [small programs](../../benchmarks/6502-byte-products/cases.csv)
produced the same materialized MIR as before on both runtimes.

Release qualification passed 1,761 MIR6502 library tests and 206
MIR6502 and MADS integration tests in the workspace, with 29 ignored.
The [additional spill regression](../../../src/mir6502/byte_products.rs)
passed separately with both LF and CRLF copies of the fixture. It
checks rediscovery after placement, acceptance on standalone and
rollback to the exact control on cartridge. The clean release build
passed 618 tests across all 141 binaries in the 6502 VM crate, with
16 ignored.
