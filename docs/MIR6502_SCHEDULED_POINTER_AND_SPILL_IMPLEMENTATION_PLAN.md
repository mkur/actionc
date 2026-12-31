# Implementation plan for scheduled pointer writes and spill reservations

31 December 2026 · Private `callee-first` selector · Standalone MIR6502 `-O2`
· [Results](benchmarks/6502-scheduled-spills/README.md)
· [PopUp audit](benchmarks/6502-direct-capture/POPUP.md)
· [Branch storage design](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md)
· [Control images](benchmarks/6502-direct-capture/images.csv)

Recover the four bytes in TN by sharing two facts that the scheduler
already checks. A matched SArgs capture tells us where the incoming
pointer went. A comparison consumed only by its branch can keep its
result in flags. Use the same decision wherever the allocator needs to
know whether that comparison writes memory.

| Checkpoint on TN | What the caller knows about `Range` | `PopUp.d` | Expected XEX |
|---|---|---|---:|
| Scheduled control | Indirect write has no known destination | Inline | 9,197 |
| After slice 1 | Pointer survives capture but is lost in the loop | Inline | 9,197 |
| After slice 2 | Both stores target `c`, all five scratch bytes reserved | Inline | 9,197 |
| After slice 3 | Four possible spills fit in `$E2–$E5` | `$EF` | 9,193 |

These are measurements to reproduce. No routine name, address or slot
number belongs in the compiler logic. Commit each slice after focused
checks. Keep the public selector, SArgs implementation, late branch
rewrite, allocation order and pool unchanged.

## 1. Follow a matched SArgs capture across blocks

In the [forward pointer analysis](../src/mir6502/analysis/known_callees/native_writes/formal_origins.rs),
use the routine's [pending capture query](../src/mir6502/runtime_contracts/invocation.rs)
for scheduled preservation, as the [backward walk](../src/mir6502/analysis/known_callees/native_writes.rs)
already does. Require the existing [match against the generated entry](../src/mir6502/parameter_homes/cross_call.rs).
Use the ordered input and destination bytes from that query. Keep resolved
analysis and numeric observations independent of pending assumptions.

Add a small five-byte entry that copies a pointer and writes through it
in a successor block, with no intervening comparison. Check both pointer
bytes and two calls with different destinations. Reject a mismatched
capture, an overwritten pointer byte and an unknown destination. Retain
the existing checks for a destination that aliases its own pointer.

## 2. Use the same comparison effects throughout the loop

Pass the [eligible sites](../src/mir6502/materialize/branch_storage.rs)
already computed by [scheduled publication](../src/mir6502/analysis/known_callees.rs)
to the forward preservation analysis. Share the existing classification
of a comparison with a flags destination. Keep the original operands,
register effects and logical definitions. Leave other comparisons and
unknown writes conservative. Update the [design's scope](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#what-the-callee-can-promise)
with this change.

Extend the reduced case with a loop, conditional increment and decrement.
Check that both stores trace to the same incoming pointer and resolve
at each call site. A second use of the Boolean, disabled fusion, a
clobber on one path or an opaque call must still block the affected
proof. In TN, expect the rejection to change from `unbounded indirect
write` to `no suitable contiguous pool bytes`. This is the independent
check for pointer tracking before changing allocation.

## 3. Bound the scratch needed for spills

During the same branch eligibility scan, identify distinct frame spill
IDs used exclusively for eligible results. A site can qualify for flags
while another operation still needs its slot. Retain slots with other
reads, writes, address uses or ambiguous ownership. Count each removable
slot once. Keep the full count when the body cannot be matched to the
installed frame or publication stops at an open dependency.

Return only the remaining spill count through
[`Published::publish`](../src/mir6502/selection/interface/compiled.rs)
to the [caller allocation walk](../src/mir6502/parameter_homes/cross_call.rs).
Use it to limit the existing [first-free reservation](../src/mir6502/materialize/zp.rs).
Keep site IDs local to the analyzed body. Do not edit the frame, release
actual scratch or subtract bytes inherited from descendants. Document
this limited use of the count in the branch storage design.

Compare the count against actual fusion and pruning on a test copy.
Cover shared slots, a physical access, a nested callee, disabled fusion
and a full pool. In `Range`, expect ten provisional slots, six eligible
results and four remaining reservations. Force a late write to a reused
byte and verify that the independent physical check catches it. Retain
the existing late-edit rejection and recovery paths.

## 4. Verify the final placement and execution

- Extend the [standalone placement tests](../src/mir6502/parameter_homes/initial/study/wide.rs)
  and [branch tests](../src/mir6502/parameter_homes/initial/study/branches.rs).
  Check `Range` keeps its generic five-byte frame. Confirm the three
  zero-page instructions, the missing data cell and a 245-byte `PopUp`.
- Add a standalone path to the [menu VM harness](../tools/vm-runtime-tests/tests/support/tn_menus.rs)
  that supplies keys at `Getchar` and executes the real `Range`. Replay
  the nine existing cases plus both limits and reversing direction.
  Verify selection, key, highlight sequence, stack, arena and position.
  Compare the 12 cases with the audit's 60,101 release cycles. Replay
  TN's directory, panel and copy checks on the same captured image.
- Compare release `a33860a2`, scheduled control `357e95d8` and the candidate
  using [the prior build settings](benchmarks/6502-direct-capture/README.md#reproduction).
  Build the private selector with `ACTIONC_MIR6502_SELECTION=callee-first`.
  Require 97 TN routines lowered once, one materialization, one layout
  solve, one encoding and zero fallback. A fallback also produced 9,193
  bytes in the audit. Compare procedure sizes and placements separately
  from hashes.
- Check standalone full Mr. Robot and practice against the scheduled
  control for unintended size, execution or work changes. Verify the
  unchanged default and unaffected optimization goals against their
  recorded hashes. Record results alongside the audit, including any
  regressions. Add no new lowering, trial or per-comparison scan.
