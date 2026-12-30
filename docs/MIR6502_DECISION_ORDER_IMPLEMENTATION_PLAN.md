# MIR6502 decision order implementation plan

30 December 2026 · Private implementation · Modern standalone `-O2`
· [Design](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#order-of-decisions)
· [Current allocator](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#decision-for-standalone-mir6502)
· [Inline investigation](benchmarks/6502-leaf-eligibility/README.md)

**Release decision.** Keep the current standalone default. The
[qualification report](benchmarks/6502-decision-order/README.md#standalone-qualification)
records the host savings, output changes and remaining limits.
The private build uses `ACTIONC_MIR6502_SELECTION=order` at compile time.
`timing` isolates the earlier placement experiment. Both use the normal
standalone eligibility check.

## Implementation sequence

**First establish what happens when the compiler keeps both the inline
and the placement.** Then remove the need to build competing images to
choose calls. Finally, allocate from the transformed MIR and lower the
selected program once.

Commit after each checked slice. Where a step covers multiple families,
commit one family at a time. Keep the current release
available as an independent control. Develop behind a private selector
using the [existing eligibility check](../src/mir6502/parameter_homes/initial.rs#L16-L32).
Route the experiment through the same [initial ZP entry](../src/mir6502/mod.rs#L620-L630).
Changing the private policy alone can bypass that entry and would
compare different allocators. Test the effective policy with tracing
both on and off.
Keep the public CLI, ABI, runtime, NIR and other presets unchanged.
Use standalone validation throughout.

This replaces the [early rejection plan](MIR6502_EARLY_TRIAL_REJECTION_IMPLEMENTATION_PLAN.md)
as the next implementation sequence. Reuse its failure cases and controls.
The new planner can keep a call when the benefit is uncertain. After
commitment, only correctness and hard resource requirements carry forward.
Keep wider leaf eligibility, including stores to globals, separate.

## What to measure

Use `755e5e0c` as the starting revision. Rebuild matched controls for
each comparison. The [release audit](benchmarks/6502-standalone-profile/README.md)
and [VM results](benchmarks/6502-standalone-profile/combined-vm.csv) give
these reference points.

| Standalone program | CLI median | XEX | Selected VM cycles | Trial passes over the program |
|---|---:|---:|---|---:|
| TN at `$2C00` | 626 ms | 9,193 B | Panels 639,458, copies 35,791 / 234,339 | 1 |
| Full Mr. Robot at `$3000` | 1,436 ms | 25,200 B | Play 3,669, draw 9,206 | 4 |

Both already [encode once](benchmarks/6502-standalone-profile/work.csv).
Count early linked comparisons, entries into the whole-program callee
passes, routine visits, regional relinks, binding replays and recovery
reasons. The game's four trials visited 404 routines and spent 259.6 ms
after local lowering. The [261.8 ms saving](benchmarks/6502-standalone-profile/combined.csv)
from omitting three families includes downstream effects. Measure the
new path independently.

## Milestone 1. Separate placement safety from inline timing

### 1. Capture the failure and the successful controls

Turn the [disposable study](benchmarks/6502-leaf-eligibility/probe.py)
into a focused regression using the [selection tests](../src/mir6502/selection/transaction_tests.rs#L485).
Use a small caller with a path around a boolean leaf and a local byte
whose absolute address moves. In a study build, admit an otherwise
skipped group past the first estimate only. Select the group by typed
site in the harness. Keep sample names and IDs out of compiler policy.

Reproduce the following cases with the current compiler. Record the
first failing check, selected call edges, actual homes and final image.

| Full game | Expected observation on the control |
|---|---|
| Normal | Six calls to `Ladder`, no ZP fallback |
| Admit `Jump` alone | Timing replay succeeds, 25,206 B |
| Admit `Walk` alone | Timing becomes uncertain on the bypass, placement falls back, 26,158 B |
| Admit both | The same placement failure, 26,159 B |
| `TryClimb` | New reads and writes to spill 10 and `$E1/$E2` require a memory check before pricing |

Both configurations that admit `Walk` took 3,855 play and 9,403 draw
cycles in the [sampled frame](benchmarks/6502-leaf-eligibility/outcomes.csv).
The new combination has no measured price yet. Compare it with both
the normal control and the failed-placement run.

### 2. Split the checks with the current decisions held fixed

Inventory each rejection in [inline replay](../src/mir6502/materialize/inlining_replay.rs)
and the [cost walk](../src/mir6502/materialize/inlining_cost.rs#L704-L846).
Separate invalid expansion, unmet resource limit, unavailable evidence
and a failed cost prediction. A missing path or helper match must never
be converted to an uncertain cycle count.

Reuse the [typed expansion](../src/mir6502/materialize/inlining.rs#L230),
[result observation](../src/mir6502/materialize/inlining_observation.rs)
and [helper checks](../src/mir6502/materialize/inlining_helpers.rs).
Check argument order, ABI, live registers and flags, result lanes,
reachable exits, ordered helper calls and kernel identity independently
of cycle pairing. Preserve the staged program and origin checks. Retain
the current growth check until slice 4 can bound growth before expansion.

**Check** unchanged control decisions and artifacts. Inject a missing
exit, changed helper, changed ABI, observable result slot and stale
binding. Every invalid case must still fail with timing disabled.

### 3. Remove the timing veto in the private path

Keep the current initial inline selection for this experiment. Change
only the [binding decision](../src/mir6502/preparation/leaf.rs#L194-L210).
Once all independent checks pass, a smaller saving or uncertain timing
cannot reject placement. Keep the old comparison for study output only.
If a required check still depends on timing evidence, exclude that form
from the experiment until the check is independent.

**Milestone check** — Repeat slice 1. Show that the admitted `Walk` expansion
and the legal joint assignment survive together. Record actual XEX size,
occupied end, stack, state and cycles on paths that enter and bypass
`Ladder`. Add targeted inputs where the [sampled frame](../tools/vm-runtime-tests/tests/mr_robot.rs#L860)
misses those paths. Reject a real scratch collision. Keep the
`TryClimb` memory check intact. If another obligation fails, report it
before attributing any change to timing. Publish the result of this
milestone before changing the estimator.

## Milestone 2. Decide calls on typed MIR

### 4. Estimate benefit and bound growth separately

Start at the [original leaf census](../src/mir6502/mod.rs#L235-L244).
Keep its position before interface resolution. Check each group against
the current verified, resolved caller and callee. Extend the existing
[procedure plan](../src/mir6502/selection/procedure.rs) with two results.

- Estimate bytes and path cycles for keeping the call and expanding it.
  Include argument setup, entry captures, return transport, ordinary
  value versus direct boolean forms, temporary pressure, helper use,
  branches and bypasses. Use the existing balanced threshold. Credit
  removal only for bodies or helpers actually removed.
- Bound positive growth in both the caller and image across all permitted
  lowerings. Include wider operands, branch expansion, scratch, spills,
  helper additions and any affected transfers outside the caller. Only
  cancel costs proved common. If the bound is unavailable or exceeds a
  [remaining limit](../src/mir6502/materialize/inlining.rs#L23-L100),
  keep the call. Charge the bound once on commitment.

Start with simple byte leaves. Add direct predicates and requested wider
forms in separate commits as their checks become independent. Run the
estimator alongside the existing selector in a study build. Compare
against measured alternatives from identical inputs, including declined
groups. Test exact budget boundaries, cumulative exhaustion, retained
callees and a branch that grows. Any underestimated hard bound blocks
adoption. Report missed wins and false wins separately.

### 5. Transform the graph before the first materialization

Move the decision ahead of the [current baseline build](../src/mir6502/selection.rs#L270-L301).
Visit components from callees to callers, prioritizing requested groups
with stable ID ordering. Revalidate changed sites. Keep recursion,
escapes, unknown targets, machine blocks and ABI restrictions conservative.
On insufficient benefit, keep the call without starting a linked trial.

Commit each group atomically. Refresh the caller's effects, argument
lifetimes, copied-body dependencies, edges, use counts and helper demand.
Retain callable bodies and verify the transformed MIR. Pass only this
program into the existing allocator for now. Eliminate the saved linked
caller and [inline replay record](../src/mir6502/materialize/inlining.rs#L971-L986)
on the new path once all obligations have owners. Keep the old path
available for comparison.

**Check** zero inline baseline builds, linked inline comparisons and
timing replays on the new path. Exercise an accepted group, a rejected
group followed by a winner, a multi-site caller, an explicit request
and a removed call that changes storage sharing. Compare the updated
graph and facts with fresh analysis. Repeat the two game callers under
normal estimates as well as controlled admission.

## Milestone 3. Finish structural decisions on the same MIR

### 6. Move the measured families one at a time

Separate discovery and legality from the [costed family driver](../src/mir6502/selection.rs#L26-L116).
Keep its relative order when enabling each family. Use the existing
typed transformations. Estimate only the changed operations and their
storage requirements. Keep the entering MIR if a decision requires a
finished competitor. Commit each migration separately.

| First migrations | Decision to preserve | Regression and positive case |
|---|---|---|
| [Scalar captures](../src/mir6502/materialize/scalar_captures.rs) | Seek a net shrink. A remaining load with a different source can still cost as much. Preserve named reads needed for store removal. | `PlayTick` price tie and an actually removed capture |
| [Loop motion](../src/mir6502/materialize/loop_motion.rs) | Permit a tie where allowed. Account for longer live ranges and preserve zero-trip behavior. | `FlexSpring` changed writes and a profitable invariant bound |
| [Captured comparisons](../src/mir6502/materialize/captured_comparisons.rs) | Keep the original read, exclusive temporary flow and dead exit state. Assess independent routines separately. | TN through `Putchar` and the full game |

Preserve independent winners in mixed batches without rebuilding the
whole batch. The [omission study](benchmarks/6502-standalone-profile/families.csv)
found a 34-byte TN and 18-byte game benefit from captured comparisons.
Explain any loss of these gains. A changed scratch footprint still
requires valid caller facts, even if a candidate looks cheaper.

### 7. Close every path into early comparison

Migrate comparison-loop pointers, predicate arguments, indexed address
values and copy forwarding by the same rule. Resolve the copy versus
scalar conflict before either can erase a needed read. Preserve address,
alias and effect checks. Recompute any cached staging, capture and loop
facts invalidated by an edit. Check the [aggregate](../src/mir6502/materialize/direct_aggregate.rs#L396)
and [byte-product](../src/mir6502/byte_products.rs) selectors around the
driver too. Choose their safe ordinary forms when a second image would
be needed, recording the lost opportunity for qualification.

**Check** a winner and a decline for each migrated family, with a
focused helper, alias or control-flow boundary. The planner must run
from verified MIR without a prepared image, linker, writer or access to
the full materializer. Require zero linked comparisons for early edits
and zero whole-program callee passes for pricing those edits. Continue
to count the remaining initial lowering and placement work separately.

## Milestone 4. Allocate before selecting instructions

### 8. Replace the allocator's dependence on an already lowered program

The [current inventory](../src/mir6502/parameter_homes/inventory.rs)
uses a resolved core for admission and pricing. For each query, separate
mandatory constraints from ranking information. Derive the former from
the selected MIR, ABI, typed helper contracts and target forms. Estimate
the latter from use counts, argument transport and pressure. A missing
optional opportunity can keep ordinary storage. A missing mandatory
requirement must be resolved before committing the affected choice.

Collect explicit uses with the [existing pool](../src/mir6502/parameter_homes/zero_page.rs).
Reserve fixed bytes, argument and result lanes, mandatory contiguous
pairs, helper scratch and required spill capacity. Include lifetimes
across surviving calls. For [spills created during lowering](../src/mir6502/parameter_homes/spills.rs#L40),
use only capacity reserved for them or an ordinary legal form. Never
reopen the pool to reclaim an assigned byte.

**Check** the derived requirements against actual uses in a separate
study build. Include split pairs, numeric and wrapping accesses, opaque
machine blocks, recursion, callbacks, interrupts, shifted helper demand
and new spills. Every selected form must fit its reservation. Record
excess reservations and missed ZP opportunities to detect overestimation.

### 9. Bind once and run one instruction selection

Reuse [callee-first allocation](../src/mir6502/parameter_homes/cross_call/chains.rs).
Give sequential siblings the same bytes only when their lifetimes
permit it. Protect caller values live through descendants. Freeze the
chosen homes and lower directly with them. Bypass the initial unbound
core and [rebinding step](../src/mir6502/preparation/leaf.rs#L122)
on the new path. Resolve prologues, helpers, addressing modes and
register use against the assignment. Refresh callee facts from actual
instructions before callers rely on them.

**Check** one source inventory, one whole-program allocation and one
complete lowering and form selection. Compare the selected instructions
against fresh lowering given the same decisions and homes. Exercise
the no-op case, full pool, overlapping lifetimes and an inline that
removes the only intervening call. Verify the [actual physical map](../src/mir6502/parameter_homes/physical.rs)
including unresolved symbolic accesses and explicit program addresses.

## Milestone 5. Finish one program and qualify the change

### 10. Keep late work local and retain checked recovery

Run [late optimizations](../src/mir6502/mod.rs#L302-L450) within the
assigned resources. Keep record-base reuse, register forwarding,
pointer retention and private-store cleanup covered by positive tests.
Reject a late edit locally if it needs an unavailable byte or cannot
preserve the live state at the surrounding boundary. Carry address
fixups through one layout solve, including branch relaxation. Verify
the final instructions, protected ranges, helper order and writer output.

For a failed required binding or physical check, discard speculative
state and [retry once](../src/mir6502/mod.rs#L626-L641) from unchanged
verified NIR with the new route disabled. Retain all work counters.
Keep mandatory errors visible. A cost miss never enters recovery.

**Check** one late completion, one layout solve and one encoding on
success. Inject a bad binding, unresolved address and late conflict.
Compare fallback bytes, diagnostics, relocations, maps and listings with
the checked control. Verify that no stale choice, proof or charge leaks.

### 11. Qualify against the release

- **Fixed decisions.** Extend [fixed workload replay](../src/mir6502/selection/fixed/workload.rs)
  to compare against fresh compilation with identical edits and bindings.
  Require identical MIR, ordered observations, diagnostics, XEX, maps,
  relocations and listings. Test stale facts, a changed copied body and
  trace off, on and truncated. Run the independent oracle outside timings.
- **Policy comparison.** Repeat the [nine standalone cases](benchmarks/6502-whole-program-planning/README.md#reproduction)
  at unchanged origins for full Mr. Robot, practice and TN across
  `-O2`, `-O3` and `-Os`. Check behavior, ABI, stack, occupied memory,
  frame limits, XEX bytes and cycles. Require unchanged output on the
  unaffected presets. Explain changed choices at `-O2` and quantify any
  regressions. Use each build's [matching VM loader](../tools/vm-runtime-tests/tests/support/selection.rs).
- **Host measurements.** Warm each release build. Run six serial pairs
  in alternating order on the M4 Pro, including CLI startup, with the
  default allocator, `MallocNanoZone` unset and tracing disabled. Report
  paired differences, control noise and medians. Collect allocation
  counts, peak memory, stage times and work counters separately.

### 12. Decide the default in a separate commit

Publish the measurements and any unresolved losses. Require the two
main applications to finish in one build with zero early linked
comparisons, zero profitability retries and no fallback. Keep the
800 ms TN and 3,000 ms full game limits. Compare with the faster current
release as well. A target alone cannot justify a regression. If safety,
code quality or compilation cost remains unresolved, keep the current
default and identify the first failing slice. Otherwise enable the
qualified standalone path and retire redundant work only for that path.

### Outcome of slice 12

The [structural build](benchmarks/6502-decision-order/structural.csv)
preserves every measured cycle count. Slice 4 misses two profitable
groups because the reservations exceed the limit. The first size loss
is three bytes in slice 6. The first substantial regression is slice 9,
when the slice 8 inventory supplies homes without the expanded core.
TN grows from 9,193 to 9,590 bytes and full Mr. Robot grows from 25,200
to 25,489 bytes. The game spends 180 more cycles in play.

The [work checks](benchmarks/6502-decision-order/work.csv) and host
targets pass. Keep the path private until the planner can account for
entry inputs, helper and temporary writes before lowering, and establish
growth bounds across the supported layouts. Keep final residence checks
independent of estimates. Requalify all three standalone presets before
changing the default.

## Focused validation during development

| Slices | Standalone checks |
|---|---|
| 1–5 | [Inline selection and rollback](../src/mir6502/selection/transaction_tests.rs#L331), [scalar inline VM](../tools/vm-runtime-tests/tests/inline_scalar.rs#L314), targeted game paths |
| 6–7 | [Scalar captures](../tools/vm-runtime-tests/tests/scalar_captures.rs#L239), [TN directory and copy](../tools/vm-runtime-tests/tests/tn_dispatch.rs#L966), affected family tests. Extract a standalone case from [captured bounds](../tools/vm-runtime-tests/tests/captured_bounds.rs#L37) before running it |
| 8–10 | [Reservations and pressure](../src/mir6502/parameter_homes/pressure.rs#L55), [parameter homes](../tests/mir6502_parameter_homes.rs#L121), [alternating subtrees](../tools/vm-runtime-tests/tests/cross_call_homes.rs#L251), [clean recovery](../src/mir6502/selection/early.rs#L339), [trace independence](../tests/mir6502_phase_trace.rs#L99) |
| 11–12 | Standalone MIR6502 qualification, including [practice and full game](../tools/vm-runtime-tests/tests/mr_robot.rs#L854-L879) and TN. Repeat affected checks after the default switch |

Run the cases affected by each slice. Preserve existing CI coverage.
When changing source instrumentation, exercise LF and CRLF through the
same path and preserve exact binary and ATASCII comparisons.
