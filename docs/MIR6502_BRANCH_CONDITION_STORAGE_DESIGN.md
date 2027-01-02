# MIR6502 storage requirements before zero-page allocation

31 December 2026 · Modern Atari 6502 · Standalone `-O2`
· [Implementation plan](MIR6502_BRANCH_CONDITION_STORAGE_IMPLEMENTATION_PLAN.md)
· [Procedure compilation](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#what-a-procedure-publishes)
· [Callee-first measurements](benchmarks/6502-callee-first/README.md#standalone-qualification)

**Use the ABI and the branch's operands to plan storage before the
compiler selects the final instructions.** The callee-first compiler
can use these facts at two points.

| Decision | Fact available at that point | Use |
|---|---|---|
| Place a routine's own parameters | Its ABI specifies which bytes a generic `SArgs` entry will copy. | Find one contiguous destination for the whole frame. |
| Place a caller's variables | A branch can consume a comparison through the 6502 status flags. | Exclude the Boolean store when the result can stay in flags. |

The [callee-first default](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#current-boundary-and-default) implements both decisions. The
[standalone qualification](benchmarks/6502-branch-storage/README.md)
separates [capture placement](benchmarks/6502-sargs-placement/README.md)
from branch conditions. Both preserve the zero-page (ZP) pool, allocation
order, ABI and NIR.
[Runtime helper storage](#runtime-helper-storage) extends the same walk to
arithmetic calls and the installed SArgs prologue.

## SArgs capture

### Why the callee grows

At the [callee-first baseline](benchmarks/6502-callee-first/README.md),
TN's [`Range`](../samples/tn/modern/LIB.ACT#L779-L796) takes five
argument bytes. Release and the baseline both call the same generic
helper. Its descriptor gives a destination address and the last byte
index, four in this case. The [copy routine](../src/capture6502.rs)
places the incoming bytes at consecutive offsets from that address.

| Parameter | Incoming bytes in ABI order | Release | Callee-first baseline |
|---|---|---|---|
| `s` | A, X | `$EA–$EB` | `$2F44–$2F45` |
| `max` | Y | `$EC` | `$2F46` |
| `c` | `$A3–$A4` | `$ED–$EE` | `$2F47–$2F48` |

With the frame in ordinary memory, the 6502 must use a ZP copy of
each pointer for indirect addressing. Four copies to `$AC–$AD` add
40 bytes. An absolute comparison adds one byte and a branch that now
needs a jump adds three. [`Range` grows from 122 to 166 bytes](benchmarks/6502-callee-first/ranges.csv).
The [planned capture](benchmarks/6502-sargs-placement/listings.csv)
restores all 44 bytes. The XEX also loses the five bytes of ordinary
frame storage.

The original [admission check](../src/mir6502/parameter_homes/admission.rs#L55-L72)
expected a validated `SArgsCapture` at entry for frames wider than four
bytes. The [scheduled walk](../src/mir6502/parameter_homes/cross_call.rs#L464-L485)
chooses the frame before [generating that entry](../src/mir6502/materialize/bottom_up.rs#L29-L45).
Even then, the helper declaration can remain [deferred](../src/mir6502/materialize/runtime.rs#L16-L36)
until runtime resolution. Requiring a resolved capture during placement
rules out the very frames that need it.

### Plan the destination before generating the prologue

Share one read-only decision with the [ABI prologue builder](../src/mir6502/materialize/abi.rs#L55-L90).
Derive it from the routine's [typed signature and ordered parameter slots](../src/mir6502/abi.rs#L67-L111).
Use it in both [request collection](../src/mir6502/parameter_homes/inventory.rs#L93-L111)
and [candidate admission](../src/mir6502/parameter_homes/cross_call.rs#L139-L149).
Keep the existing rules for entries that skip capture and for direct
stores of up to four bytes.

For a wide entry, require the compiler-owned standalone
[copy-only default](../src/mir6502/runtime.rs#L263-L266). Accept a pending
request only when the compiler controls the eventual binding. A custom
target, inconsistent declaration or unknown implementation gives no
early permission. Share the structural checks and byte mapping with the
[capture contract](../src/mir6502/runtime_contracts.rs#L196-L284).
Keep the check for a current binding in the resolved contract.

1. Determine the first parameter, total byte count and ordered mapping
   from incoming lanes to parameter IDs and byte offsets. Check each
   slot against its ABI width. Include unused parameters and preserve
   low and high byte order. The descriptor size alone cannot establish
   that a signature is supported.
2. Model the reads of A, X, Y and the incoming bytes at `$A3` onward
   before the parameter definitions. Account separately for the generic
   helper's scratch writes at `$82–$85` and `$A0–$A2`. Protect incoming
   and scratch bytes from conflicting local placements. Retain the
   existing register, flag, stack and outgoing argument checks.
3. Use the [existing frame allocator](../src/mir6502/parameter_homes/zero_page.rs#L146-L178)
   for five through sixteen bytes. Find a single run in `$E0–$EF` that
   respects program reservations, address exposure, scratch and each
   parameter's live ranges across calls. Preserve every ABI offset.
   If any byte fails, or the frame is larger, keep the whole parameter
   frame in ordinary storage. Independent locals remain subject to
   their usual checks.

### Verify the capture after binding

Generate the prologue once using the chosen frame. Check for one
canonical entry capture with the expected first parameter, count,
effects and [contiguous layout](../src/mir6502/ir.rs#L566-L585).
After helper resolution, [independently check](../src/mir6502/parameter_homes/initial/capture.rs) the actual inputs,
destination bytes and scratch from `sargs_capture`. Compare those
bytes with the plan and repeat the [physical lifetime checks](../src/mir6502/parameter_homes/lifetimes.rs#L40-L54).
A missing or stale binding cannot validate the placement.

The early decision authorizes placement of the routine's own frame
only. While a helper is unresolved, keep the [caller checks](../src/mir6502/parameter_homes/calls.rs#L461-L486)
conservative. A caller relying on preservation still needs a complete
account of argument setup, capture writes, body and descendants.

Leave [helper specialization](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#specializing-sargs-capture)
at its existing later decision point. An optional replacement must
preserve the chosen frame and satisfy its own checks. The generic
helper suffices to test placement. The [TN assembly audit](BACKLOG.md#mir6502-tn-assembly-audit-for-sargs-specialization)
remains separate.

## Branch conditions

### Why the caller grows

In Mr. Robot, [`TakeItem`](../samples/mr-robot/play.act#L253-L276) scans
tiles and calls [`Covered`](../samples/mr-robot/play.act#L238-L250). Some
of the loop's locals must survive that call. When `Covered` publishes
its effects, block 2 still contains a comparison of A with zero. Its
destination is a temporary. The allocator cannot yet tell which byte
the callee might overwrite. The original callee-first build therefore
left the caller's locals in ordinary memory.

Compare the [full-game listings](benchmarks/6502-callee-first/README.md#reproduction)
for release and `callee-first`. `Covered` occupies 200 bytes in both
builds. [`TakeItem` grows from 217 to 246 bytes](benchmarks/6502-callee-first/ranges.csv).

| Change in `TakeItem` | Extra bytes |
|---|---:|
| 19 accesses use a two-byte address instead of a one-byte ZP address | 19 |
| Two loads and two stores copy the pointer `line` into `$AC–$AD` for indirect addressing | 10 |
| Total | 29 |

The call to `ROOM.Change` also depended on a comparison in `ROOM.Mark`.
The [scheduled write scan](../src/mir6502/analysis/known_callees.rs#L1159-L1170)
now handles both paths. This restores all five of `TakeItem`'s locals
to ZP. The [measured procedure](benchmarks/6502-branch-storage/ranges.csv)
returns to 217 bytes.

Across TN, full Mr. Robot and practice, the [first blocking operations](benchmarks/6502-callee-first/blockers.csv)
account for 83 queries about writes on normal return. In 53 queries A
is compared with a byte constant, in 29 with a directly addressed byte,
and in one the comparison uses indirect addressing. Repeated queries
reach the same operations. A later blocker may surface once the first
one clears. Count recovered placements and emitted bytes separately.

### Separate storage from instruction selection

The [local lowering pass](../src/mir6502/materialize/temps.rs#L970-L991)
reserves a possible spill for the result. The [branch handler](../src/mir6502/materialize/temps.rs#L1225-L1250)
deliberately leaves a comparison temporary for later selection.
[Write analysis](../src/mir6502/analysis/known_callees.rs#L1237-L1251)
therefore sees an unresolved definition. Only after another round of
[structural optimization](../src/mir6502/materialize.rs#L1858-L1874)
does the compiler normally convert the pair to a flags producer and a
branch. A reserved spill slot by itself tells us nothing about whether
the emitted routine stores a byte there.

Moving that conversion before publication changed instruction selection
in `PLAY.Contact` and `ARTWORK.Player` with identical bindings in the
[earlier experiment](benchmarks/6502-callee-first/README.md#placement-and-code-size).
Keep the original operations visible to those optimizations.

Borrow the [final-use check from Oscar64](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/NativeCodeGenerator.cpp#L77556-L77568).
Oscar64 can [inspect native writes](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/NativeCodeGenerator.cpp#L17663-L17714)
after making that choice. At actionc's earlier boundary, use one
read-only decision shared by the write analysis and the existing branch
selector. The selector still owns the rewrite.

### When a result can stay in flags

The [storage check](../src/mir6502/materialize/branch_storage.rs) uses
the [existing comparison selector](../src/mir6502/materialize/temps.rs#L1365-L1505).
It returns the flag test and any required operand adjustment. Use that
decision for early allocation only when all of the following hold.

1. The active configuration enables comparison fusion. The last
   operation is an unsigned byte `Compare` of A with a byte constant
   or an already selected direct byte operand.
2. The block ends in a branch on that exact temporary. The comparison
   is its unique definition and the branch its only use. Account for
   uses in successor blocks, byte operands and any already materialized
   reads of its result. Ambiguous spill identity disqualifies the pair.
3. The [existing branch plan](../src/mir6502/materialize/compare_branch.rs#L4802-L4828)
   accepts the operands and the selected form needs no extra storage.
   Rewriting `A > k` as `A >= k + 1` requires a representable successor.
   Never wrap 255 to zero.

Use typed MIR identities and collect use information at most once per
routine for this decision. Keep the result local to the current body.
An operation index ceases to identify the producer after a rewrite.
No new IR node, flag allocator or persistent per-site table is needed.

| Situation | What the allocator may assume |
|---|---|
| Eligible comparison consumed by its branch | The result requires no memory write. |
| A Boolean stored, returned, reused or carried past another instruction | Account for the actual destination once known. Until then keep the write unknown. |
| Indirect, indexed, signed, word or unsupported comparison | Keep the current analysis, including any scratch and pointer effects. |

### What the callee can promise

Take the `A != 0` test in `Covered`. If its only consumer is the next
branch, the selector can branch when the zero flag is clear. Leave the
comparison and its temporary in the block. Count zero stores for that
pair. A store elsewhere in `Covered` still counts even if it uses the
byte reserved for that temporary.

During [scheduled publication](../src/mir6502/analysis/known_callees.rs#L387-L410),
use the same decision for the normal-return write summary and its
forward analysis of pointer arguments. Follow a pending SArgs copy
only after the lowered entry matches the planned byte mapping.
Require both pointer bytes to survive every path through the loop.
Resolve the destination separately at each call and retain the checks
for overlap with the pointer itself. Numeric observations remain
independent of these provisional facts.

For a qualifying pair, examine the writes of the equivalent
`MirCondDest::Flags` form. Preserve all operand effects and keep the
original logical definition available to every other analysis.
Leave the generic rule for unresolved temporaries intact.

Continue scanning the routine. Include direct stores, address setup,
scratch, helpers and transitive calls. A later unknown write still
makes the answer incomplete. Keep entry reads, observations during
execution, register and flag clobbers, stack behavior and the
[caller's argument setup](../src/mir6502/parameter_homes/calls.rs#L383-L401)
independent. In particular, excluding a result store grants no
permission to reuse scratch or ignore a pointer write.

The same scan establishes two bounds for the scheduled routine.

* **Frame cells.** Exclude a flags-only result only when its slot occurs
  exactly once and has no separate physical access. A separate store can
  keep the slot even when the comparison itself uses flags.
* **Block-local scratch.** Start with the surviving frame count. A unique
  physical spill with a read and a definite write spanning multiple blocks
  cannot use the block-local allocator. Exclude it from this bound only.
  It keeps its frame storage and may still qualify for independent
  cross-block placement. A possible write alone proves no definition.

Keep the full count for open dependencies, machine summaries and
synthetic capture views. Add the first free bytes up to the scratch
bound to the inherited reservations. Keep every assigned scratch byte,
resident home and descendant reservation.

Record the exact additional bytes for each routine. During late local
allocation, intersect them with the current free bytes and bind the
selected addresses directly. Both attempts at callee cleanup use the
same limit. A newly eligible spill stays in RAM when no reserved byte
remains. See the [standalone example](benchmarks/6502-scheduled-spills/TN_FOR_LIMIT.md).

Publish through the existing exit summary used by
[`ResidenceCalls::compiled`](../src/mir6502/parameter_homes/calls.rs#L54-L64).
Changing only the diagnostic ZP mask would leave placement unchanged.
Keep this refinement out of ordinary optimization and final verification.

## Checking both decisions through cleanup

Treat each early answer as a condition on the chosen placement until
the physical check succeeds. Cleanup may remove a comparison, invert
its branch or select a different instruction sequence. For each
caller byte kept live across the call, the completed callee must still
preserve that byte on every normal return. If the result still has a
temporary destination, [the emitter stores the Boolean in a spill](../src/mir6502/emit.rs#L6610-L6640).
Include that write in the check.

Recheck installed homes from the lowered instructions and physical
layout without the early decision. Reject an [optional late edit](../src/mir6502/parameter_homes/initial.rs#L138-L178)
that breaks a binding. If mandatory lowering breaks one, discard the
candidate through the [existing recovery path](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#work-limits-and-recovery).
Check that the [encoded image fits](../src/mir6502/parameter_homes/initial.rs#L100-L111)
even when the last inline storage relocation disappears. Never retry
for a better placement. Require zero recovery in the qualification workloads.

## Evidence for adopting each change

### Capture checks

- Check a four-byte direct entry, a five-byte mixed frame, a sixteen-byte
  exact fit and a seventeen-byte frame. Exercise a fragmented pool, an
  unused argument, a live value across a nested call, a scratch collision
  and mismatched or stale capture facts. Verify the descriptor, byte
  order, stack and return to the instruction following the descriptor.
- Require the existing [standalone `CopyBytes.src` placement assertion](../tools/vm-runtime-tests/tests/parameter_pointer_homes.rs#L457-L487)
  to pass unchanged. Keep the disjoint, overlapping and
  empty copy checks. The [baseline results](benchmarks/6502-callee-first/focused.csv)
  distinguish the placement failure from correct execution.
- In TN, record the final frame and actual helper form for `Range`.
  With the generic helper held fixed, count pointer copies and compare
  procedure size, linked size and VM behavior. If admission succeeds
  but placement still fails, report the next conflict.

### Branch checks

- **Check the decision in isolation.** In a test copy only, apply
  ordinary branch lowering to the eligible pairs and recompute writes
  with the unmodified analysis. Compare with scheduled publication,
  including nested callees. Keep the [fresh summary check](../src/mir6502/selection/interface/compiled.rs)
  for the other facts. Exercise disabled fusion, another use, a real
  spill store, an intervening operation and an unresolved indirect write.
- **Check the caller.** Use a reduced live value across a direct call.
  Show that a safe ZP placement survives and that a real clobber in the
  callee, argument setup or a late rewrite invalidates it. Preserve
  [independent lowering with identical bindings](../src/mir6502/parameter_homes/initial.rs#L229-L250),
  including `PLAY.Contact` and `ARTWORK.Player`.
- Inspect both calls in `TakeItem` and its [four-enemy practice cost](benchmarks/6502-callee-first/README.md#execution).
  Count newly answered queries, subsequent blockers and final placements.

### Matched standalone measurements

Compare release, unchanged `callee-first`, capture planning alone and
both changes together on TN, full Mr. Robot and practice. Record final
homes, XEX sizes, VM cycles and compile time. Attribute each gain to
the change that produced it. Require a useful placement in a real
program before expanding either rule. Retain one pool scan, one binding
and lowering per routine, one layout solve and one encoding on the
successful path.

## Runtime helper storage

The [implementation plan](MIR6502_HELPER_STORAGE_IMPLEMENTATION_PLAN.md)
separates local placement from the facts published to callers.

**Let placement use the storage requirements of each helper call.** The
[release gap audit](benchmarks/6502-branch-storage/RELEASE_GAP.md#helper-families)
found the same lost placement for multiplication, shifts, division,
remainder and 32-bit arithmetic. A rule for `Mul` alone would miss two
other points where admission stops.

Use the [existing helper contracts](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#one-shared-description)
and [typed selection](../src/mir6502/materialize/runtime.rs#L71-L140).
The [scheduled plan](../src/mir6502/materialize/arithmetic_homes/scheduled.rs)
indexes source lifetimes by retained operation. Lowering matches a choice
by block, producer, typed inputs and operand widths. Fusion also requires
the second operation and a fresh check of the captured values and carry.
If earlier helper requests affect pricing, the same prefix must still
apply. A changed input sends the operation back to the ordinary selector.
An explicit wide operation already identifies its helper.

| Family | What placement must know |
|---|---|
| Multiply and shift | Distinguish native reductions from calls. Include the selected byte, word or shift/add variant and any count or operand staged in ZP. |
| Division and remainder | Include signedness, narrow operands and both outputs of fused `DivMod`. Preserve [error-path observations](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#program-stop-and-normal-return) even when the result is unused. |
| 32-bit arithmetic | Use the explicit helper operation and all physical input and result bytes, including both result words. |
| `SArgs` | Reuse the [frame plan](#plan-the-destination-before-generating-the-prologue). The destination depends on the frame. Caller preservation still needs an independently checked entry. |

Reserve argument setup writes even for values that die at the call.
For a value live across it, also exclude bytes the helper can change
on normal return. A fault with no continuation still has observable
effects. Keep unknown operations, unreviewed assembly and public library
calls under their existing rules.

Apply the same information when publishing a callee to its callers.
Check both the routine containing the helper (`Window`) and a caller
that needs the callee's entry (`SetWin` calling `DrawWinFrame`). Only an absent
or canonical deferred declaration can supply a provisional contract.
Check the actual setup and lowered calls before publication. At both
publication and helper resolution, [match calls by stable block ID](../src/mir6502/materialize/arithmetic_homes/scheduled.rs#L469-L492)
and preserve their order within each block. Layout can permute whole
blocks. A missing, extra or moved helper invalidates the plan.
The [pending contracts](../src/mir6502/runtime_contracts/invocation.rs)
belong to this walk and require a matched body. A callee can supply
facts even when it has no homes of its own.

After resolution, verify each relied-on implementation, signature,
result and normal-return contract before promoting spills. The
[existing checks](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#validation-after-helper-resolution)
still apply to the final physical code. Reject conflicting optional
edits locally. A mandatory mismatch discards the scheduled image and
uses the existing recovery path. The [standalone measurements](benchmarks/6502-helper-storage/README.md)
cover both local placement and caller effects.
