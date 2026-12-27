# MIR6502 runtime provider consistency

22 December 2026 · Atari 6502 · [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_RUNTIME_PROVIDER_CONSISTENCY_IMPLEMENTATION_PLAN.md)

## Whole calls

**Both standalone blitters now match cartridge on both alignments.**
At `$3000` the compiler places the destination at `$A0/$A1` and the source
at `$A2/$A3` in both routines. Boing saves 1,419 aligned cycles and 1,420
when crossing a page. Lander saves 870 in either case.

The table compares the working tree at `c1174320` and `5a7bf2e9` with
the same pending changes to NIR, MIR6502 and KALSCOPE. Procedure sizes
include entry code. XEX sizes include the runtime. ZP counts distinct
bytes directly addressed in the procedure, including each pointer pair.

| Routine | Runtime | Procedure bytes | XEX bytes | ZP bytes | Aligned cycles | Crossing cycles |
|---|---|---:|---:|---:|---:|---:|
| Blit | cart | 90 | 6,305 | 8 | 42,388 | 42,396 |
| Blit | standalone | 101 → 90 | 7,106 → 7,036 | 7 → 8 | 43,807 → 42,388 | 43,816 → 42,396 |
| BlitXor | cart | 62 | 7,908 | 7 | 2,171 | 2,184 |
| BlitXor | standalone | 78 → 62 | 8,761 → 8,704 | 11 → 7 | 3,041 → 2,171 | 3,054 → 2,184 |

Boing previously had an inline destination and a source at `$AE`. Its
two address additions still run on every element. The existing pointer
page and bus checks continue to apply. Lander previously used `$E0` and
`$E2`. Its inner operation is now a source read, XOR through the destination
pointer and a store through the same pointer with one Y index.

## Paired decisions

The VM controls exercise an unrelated five-byte capture and an unrelated
MoveBlock with raw and optimized NIR on each runtime. They check XOR access
order, a live value across MoveBlock and a fixed ZP buffer.

### SArgs

After the capture change alone, standalone BlitXor was 66 bytes and
took 2,177 / 2,190 cycles. That removed the last destination copy and the payload
spill. The cartridge image stayed unchanged. Copying the fourth argument
on entry still cost six cycles.

### Block operations

The optimized neutral copy can reuse the argument window on both providers
when another routine calls MoveBlock. With raw NIR the unresolved count can
still cover all of ZP. The VM checks execution in both cases. A numeric
destination that can redirect a block pointer or count loses its range
bound. A second source buffer at `$A1` still protects `$A1` and `$A2`.

Neither blitter changes at this step. Boing still has CCIO, PutD, GrIO,
Graphics, Open, In, XIOstr and SetColor operands in that window. Lander
also needs the memory, sound and output routines reviewed.

### Graphics and CIO

The reviewed entry workspaces now cover the remaining Boing operands.
Standalone Blit uses the cartridge placement, with 90 procedure bytes
and 42,388 / 42,396 cycles. The complete standalone file shrinks by 62
bytes. Lander still has Sound at `$A2–$A3`, Poke at `$A0–$A1` and the shared
Peek/PeekC body at `$A0–$A3`.

The XIOstr control introduces an extra entrance via Open. The shared
descriptor becomes a physical restriction again even with a valid DrawTo
call. The independent character path through CCIO keeps its own proof.

### Sound

Voice 0–3 allows the distortion scratch and fourth argument to be checked
at the call. A second unsupported or unknown voice keeps the linked
operand visible because it can dispatch Error. The memory calls in Lander
still cover all four bytes independently of Sound.

### Memory

The observed PeekC and Poke operands no longer exclude unrelated homes.
The two-byte physical read for Peek and PeekC remains observable, as does
a PokeC that changes its own pointer during the first store. This step
removes the six remaining entry cycles in Lander. The phase traces show
no uncovered `$A0–$A3` runtime operands in either blitter program.

### Cross-call scratch

The first corpus run exposed a 632-byte regression in the clean practice
image. Moving a virtual scratch byte in Covered left `$E1` available to
TakeItem in the planner, but the expanded code wrote it while the caller's
local was live. Verification rejected the full cross-call trial. The
planner now includes the intermediate scratch slots that can receive
writes when a preceding slot moves. The same trial passes verification.
No retry, new cost preference or per-program rule was added.

## Image changes

In each 27-image comparison, five standalone files shrank, two changed
without growing and 20 stayed byte-identical. Every cartridge file was
unchanged. Clean and workspace blitter timings agree.

| Standalone image | Clean byte change | Workspace byte change | Listing evidence |
|---|---:|---:|---|
| Bench | −7 | −7 | StopTimer and YOSHPLUS.Run place their result indices in ZP. |
| Boing | −70 | −70 | Savings in Blit, MakeFrames, TruncateForFloor, Floor and Tan. The floating-point workspace remains reserved. |
| KALSCOPE | −32 | −32 | InitGr8 removes four pointer copies and still emits all 14 indirect stores. |
| Lander | −53 | −57 | BlitXor saves 16 procedure bytes. MakeGround and MakeTables account for the other code savings. |
| PMG.DM1 and PMG.DM2 | 0 each | 0 each | Nine placements change in each image across PMClear, PMColor and PMMove. Procedure sizes are unchanged. |
| Practice | −18 | −18 | Number and MoveEnemy save 4 and 12 code bytes respectively, with two more bytes saved in data. |

TN Range stayed at 327 and 350 cycles in both runtimes. The practice
Compose routine took 395, 372 and 378 cycles on the blank, aligned
and crossing paths in the workspace. Its clean results decreased from
400, 377 and 383 to 396, 373 and 379. The two practice builds ended at
13,098 bytes in the workspace and 13,074 bytes in the clean tree.

The [Atari800 PAL checks](../../../samples/mr-robot/README.md#build-and-test)
passed for practice, restart, pause, redraw, clipping, death and retry.
The [continuous replay](pal.csv) completed 22 rooms in 38,481 frames
with 393 redraw checks and no missed frames. The peak update took 138
of 156 VCOUNT units in room 6.

## Reproduction

The [image comparison](images.csv) records both trees separately, with
source paths, origins, runtime choices, XEX sizes and SHA-256 digests.
Every starting image matched its [shared-index digest](../6502-shared-index/images.csv).
Use the [whole-call protocol](../6502-shared-index/README.md#reproduction-and-checks)
for the builds and py65 checks. The aligned source and destination are
`$7000` and `$9000`. The crossing pair is `$70FF` and `$90FE`. The overlap cases
use source `$70FF` and destination offsets −1, 0 and +1. The sequential
reference sees previous writes. Checks include row padding, guards, stack
and sentinel return. The [VM tests](../../../tools/vm-runtime-tests/tests/address_generation.rs)
also record ordered reads and writes.

Use the [phase trace](../../MIR6502_PHASE_TRACING.md) to inspect
`runtime-observation` for the consumer, binding, invocation site and
eligible lanes. `runtime-operand` records the machine block, byte, direction
and whether the named-home analysis can enforce the restriction at the
call. The [coverage inventory](../../MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md#physical-observations)
describes the remaining restrictions.

## Qualification

The 60 ordered whole-call runs cover five buffer layouts for each
blitter and runtime on the workspace baseline, final workspace and clean
final build. The traces and final bytes matched the sequential reference.
MADS reproduced all 16 combinations of blitter, runtime, origin (`$3000`
or `$41C7`) and listing line endings (LF or CRLF).

The [block-operation VM controls](../../../tools/vm-runtime-tests/tests/runtime_library_contracts.rs)
also exercise zero-length and multi-page copies, overlap and live callers.
The [rollback test](../../../src/mir6502/parameter_homes/consolidation.rs)
starts with a smaller, valid proposal and removes the binding in turn
from the old input, old executable, proposed input and proposed executable.
All four trials retain the original output.

The workspace release run passed 1,755 MIR6502 library tests and 206
integration tests across the MIR6502 targets and MADS listing checks.
The clean export at `5a7bf2e9` passed 617 tests across all 141 binaries
in the 6502 VM crate. The harness reported 29 ignored host tests and 16
ignored VM tests. Two tests in `call_predicates` share a process-local
temporary path and raced in the first parallel run. That target ran
serially for qualification. Its source is unchanged.

## TN compilation cost

Both phase traces show a single trial covering parameter homes and cross-call
placement before and after the change. The release timing check compiled
TN at `$2C00` with one warm-up per compiler and five measured runs each,
alternating order. It checked the output against the baseline XEX every
time. These are local wall-clock medians. Part of the measurement overlapped
the VM run.

| Runtime | Before | After |
|---|---:|---:|
| Cartridge | 3.801 s | 3.810 s |
| Standalone | 3.675 s | 3.678 s |

The differences are smaller than the variation between runs. The
[timing records](timing.csv) include both elapsed and process CPU
seconds. Iteration zero is the warm-up.
