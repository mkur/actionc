# How six 6502 compilers allocate zero page

30 December 2026 · MIR6502 · Modern Action! · Atari standalone

**Try choosing private parameter storage once, before late optimization.**
Oscar64 gives the closest model for calls. KickC shows how to exclude
program-owned bytes up front. In actionc's Estimated policy we finish a
program with inline storage, move a group of parameters and finish the
revised program. This creates two extra obligations. We check what could
observe the old addresses and whether the revised image is smaller.

This review covers the allocation paths linked below and the February 2025
vbcc manual. The timings are from existing actionc experiments. They do
not compare compiler speeds.

## How the compilers spend their bytes

### Oscar64

On Atari the [default machine register map](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/Compiler.cpp#L58-L75)
gives fast parameters twelve bytes at `$8B–$96`. Temporaries start at
`$A5`. The [linker region for ZP variables](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/Compiler.cpp#L569-L582)
starts at `$E0`. These serve three different purposes.

* [Fast calls](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/GlobalAnalyzer.cpp#L431-L498) use the
  maximum space required by callees as the base for a caller's own
  parameters. Two sequential callees can reuse the same bytes. The
  [assignment code](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/GlobalAnalyzer.cpp#L609-L712)
  handles forwarded parameters, capacity and stack calls for recursion.
* [Temporary allocation](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/InterCode.cpp#L34171-L34241)
  accounts for which values survive a call and how much of the volatile
  area callees use. Indirect calls and dynamic stacks charge the full
  volatile area.
* [Optional global placement](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/GlobalAnalyzer.cpp#L61-L143)
  deducts explicit ZP objects, skips initialized candidates, weights use
  counts by type and size, then takes whole objects that fit. This is
  where Oscar64's preference for pointers enters the ranking.

For actionc, the useful rule is to compute a callee's footprint once.
A scalar maximum works for a contiguous area with a common base. Our
fixed addresses leave holes, so a set of occupied bytes is more useful.

### LLVM-MOS

The Atari DOS [linker symbols and assertion](https://github.com/llvm-mos/llvm-mos-sdk/blob/555253f65a0fa3b4bbe8a203fe21f160da27f931/mos-platform/atari8-dos/link.ld#L1-L31)
put 32 imaginary register bytes at `$80–$9F`. The
[Atari configuration](https://github.com/llvm-mos/llvm-mos-sdk/blob/555253f65a0fa3b4bbe8a203fe21f160da27f931/mos-platform/atari8-common/clang.cfg#L1)
offers the other 96 bytes to link-time optimization.
[The allocator](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp#L262-L344)
first deducts explicit ZP globals. It builds a graph of strongly connected
components and accounts separately for interrupt entry points.

[Candidate costs](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp#L480-L638)
use estimated savings per byte for globals and, in functions with static
stack storage, frame objects and saved registers.
[Assignment](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp#L802-L892)
can undo tentative byte allocations as space runs out. The calculation
tracks global bytes, peak regular call demand and interrupt demand.
Only fully allocated objects move. The trials update these counts and
offsets without finishing alternative executables.

### cc65

Within the [Atari linker range](https://github.com/cc65/cc65/blob/568b49d4794efd9e65b376452a2ea2883dde4363/cfg/atari.cfg#L12-L30) of
`$82–$FF`, the [runtime](https://github.com/cc65/cc65/blob/568b49d4794efd9e65b376452a2ea2883dde4363/asminc/zeropage.inc#L11-L39) uses 26
bytes including a six-byte register bank. With
[register variables enabled](https://github.com/cc65/cc65/blob/568b49d4794efd9e65b376452a2ea2883dde4363/doc/cc65.sgml#L546-L560),
[allocation](https://github.com/cc65/cc65/blob/568b49d4794efd9e65b376452a2ea2883dde4363/src/cc65/function.c#L324-L349) subtracts each eligible
outermost `register` local's size from the remaining space. Failure
[turns it into an automatic local](https://github.com/cc65/cc65/blob/568b49d4794efd9e65b376452a2ea2883dde4363/src/cc65/locals.c#L519-L535).
Generated code pays for saving and restoring the bank as needed.
The [address-taking restriction](https://github.com/cc65/cc65/blob/568b49d4794efd9e65b376452a2ea2883dde4363/doc/cc65.sgml#L1805-L1817)
matters because a callee can reuse those same addresses while it runs.

### vbcc

The [6502 calling convention](http://www.ibaug.de/vbcc/doc/vbcc.pdf#page=88)
gives the linker 32 named byte registers, with adjacent bytes for pairs.
`r0–r7` carry small integer and pointer arguments. Calls may destroy
`r0–r15` and `r28–r31` and must preserve `r16–r27`. A separate
[`__zpage` attribute](http://www.ibaug.de/vbcc/doc/vbcc.pdf#page=91)
requests ZP storage. The [Atari linker area](http://www.ibaug.de/vbcc/doc/vbcc.pdf#page=140)
defaults to `$82–$FF`. A fixed call contract makes the cost of keeping a
value across an unknown call predictable when the callee follows that ABI.

### Mad Pascal

The [Atari target](https://github.com/tebe6502/Mad-Pascal/blob/f428c7fd2d69eb80a83d90ea029182bccb782b25/src/Targets.pas#L38-L50) starts its
workspace at `$80`. The [command line](https://github.com/tebe6502/Mad-Pascal/blob/f428c7fd2d69eb80a83d90ea029182bccb782b25/src/mp.pas#L424-L437)
can move it. The [generated prologue](https://github.com/tebe6502/Mad-Pascal/blob/f428c7fd2d69eb80a83d90ea029182bccb782b25/src/targets/generate_target_prolog.inc#L36-L82)
lays out pointer pairs, arithmetic registers and temporary bytes in a
fixed order, with conditional slots for features such as allocation.
The [assembly report](https://github.com/tebe6502/Mad-Pascal/blob/f428c7fd2d69eb80a83d90ea029182bccb782b25/src/targets/generate_target_prolog.inc#L290-L298)
prints the resulting range. This approach suits scratch storage whose
users the compiler already controls.

### KickC

[`zp_reserve`](https://gitlab.com/camelot/kickc/-/blob/994ebcadd361189bf31f9f32361d261b39950060/manual/kickc.md#L1156-L1162) takes individual
addresses and ranges. The [allocator](https://gitlab.com/camelot/kickc/-/blob/994ebcadd361189bf31f9f32361d261b39950060/src/main/java/dk/camelot64/kickc/passes/Pass4RegistersFinalize.java#L23-L49)
combines program and procedure reservations with all bytes of fixed ZP
variables. [Final placement](https://gitlab.com/camelot/kickc/-/blob/994ebcadd361189bf31f9f32361d261b39950060/src/main/java/dk/camelot64/kickc/passes/Pass4RegistersFinalize.java#L158-L226)
orders groups of variables sharing storage by weight, skips reserved
addresses and moves overflow to main memory.

KickC also [generates and scores trial assembly](https://gitlab.com/camelot/kickc/-/blob/994ebcadd361189bf31f9f32361d261b39950060/src/main/java/dk/camelot64/kickc/passes/Pass4RegisterUpliftCombinations.java#L25-L68)
for CPU register choices. Its [pass order](https://gitlab.com/camelot/kickc/-/blob/994ebcadd361189bf31f9f32361d261b39950060/src/main/java/dk/camelot64/kickc/Compiler.java#L678-L744)
separates that search from final ZP packing and checking. We can borrow
the reservation rule independently.

## Why actionc still finishes two versions

I found no requirement in the reviewed allocation paths to compare two
finished executable layouts before assigning a ZP byte. The sources
also give no basis for assuming those compilers protect arbitrary numeric
accesses into compiler storage. Their calling conventions and rules for
exposing addresses matter as much as the packing algorithm.

We already [exclude declared bytes and direct physical uses](../src/mir6502/parameter_homes.rs#L597-L638),
[select whole objects from a small pool](../src/mir6502/parameter_homes/zero_page.rs#L93-L162)
and [estimate peak call demand](../src/mir6502/parameter_homes/pressure.rs#L73-L112).
The [standalone study](benchmarks/6502-standalone-cost/README.md#what-repeats)
found one accepted joint proposal in Estimated on each large input.

| Question | Example | When it can be answered |
|---|---|---|
| Who owns the bytes? | [A standalone regression test](../src/mir6502/selection/transaction_tests.rs#L24-L38) puts a `CARD` at `$E4`. Both `$E4` and `$E5` belong to it. | Reserve the pair before packing. |
| Can a value survive a call? | A caller needs a pointer after a callee uses the same pair as scratch. | Exclude clobbered bytes for live values. Give unknown calls no credit for preserving storage. |
| Can an indexed access hit ZP? | Absolute base `$FFF0` plus X of `$F4` wraps to `$00E4`. Bases in `$0100–$FEFF` cannot reach ZP with an 8-bit index and up to two bytes. | A guaranteed placement range suffices. Otherwise the [current check](../src/mir6502/parameter_homes/physical.rs#L531-L556) uses the resolved base. |
| Can removing an inline slot change a numeric read? | A numeric buffer overlaps the previous location of a moved object. | The [relocation check](../src/mir6502/parameter_homes/physical.rs#L196-L265) inspects retained and expanded MIR with both maps. Reserving ZP says nothing about the old address. |
| Did the change shrink the XEX? | Capture code, spills and branches can change along with data. | [Acceptance](../src/mir6502/preparation.rs#L206-L209) requires the same routine IDs and a strictly shorter packaged image. |

The [Action! storage contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
already allows hidden cells to move. Ordinary pointer use alone does
not expose them. Explicit physical observations still count. When the
[experiment removed the old map's storage records](benchmarks/6502-early-parameter-placement/README.md#decision-after-discovery),
TN needed old locations for buffer checks. Mr. Robot first lacked a
relocated global base. That failure shows missing information. It
does not show that the game actually wraps into ZP.

## What to try next

| Standalone `-O2` on M4 Pro | TN | Full Mr. Robot |
|---|---:|---:|
| Bytes saved by the joint proposal | 557 | 949 |
| Median time to discover it early | 29.2 ms | 38.3 ms |
| Median time saved with the winner supplied, two batches | 254–268 ms | 569–579 ms |
| Regional relinks, fixed late → fixed early | 18 → 11 | 15 → 9 |

[Early discovery](benchmarks/6502-early-parameter-placement/README.md#discovery-before-late-rewriting)
matched the winner on all six repetitions per program. The
[fixed replay](benchmarks/6502-early-parameter-placement/README.md#work)
skipped the ordinary late passes and checked relocation outside the
timed request. Each path encoded once. The savings cover repeated late
work as a whole.

The [separate checker](benchmarks/6502-early-parameter-placement/measure.rs#L128-L140)
took a median of 111.6 ms on TN and 280.2 ms on Mr. Robot across the
six early runs in the [raw data](benchmarks/6502-early-parameter-placement/raw.csv).
It [repeats discovery and checks both layouts](../src/mir6502/parameter_homes.rs#L65-L79),
then compares results including the listing. Those times include test
overhead and overlap with discovery. No measurement isolates the indexed
access check.

**Test one initial allocation in a private standalone experiment.**
Reuse the existing early discovery and ranking. Reserve known program,
runtime and machine uses first. For each eligible private parameter,
exclude live scratch and the bytes clobbered by calls it survives. Take
a complete free slot or keep inline storage. Leave exposed objects,
persistent locals and fixed storage alone. Freeze the choice before late
optimization and validate the resulting layout once.

The policy decision is whether an estimated size benefit can justify an
initial placement. A strict win over a finished alternative still needs
its size or a reliable bound. Keep that comparison in the evaluation
harness for this experiment. Keep the existing safety checks as an
independent reference. Where semantics still require an old address
and it is unavailable, count a fallback and charge its whole cost.
A one-image result that fails the reference checks is unusable.

Measure whole-request time including discovery, validation and fallbacks,
XEX size and standalone VM behavior. Include fixed ZP, wraparound,
numeric buffers and unknown calls alongside TN and Mr. Robot. If both
large cases still need the old path, stop there. A different ranking or
a faster set representation cannot remove that dependency. The default
compiler, ABI and existing acceptance rules remain unchanged.
