# Callee-first compilation for MIR6502

31 December 2026 · Completed as a private experiment · Modern Atari 6502 · Standalone `-O2`
· [Procedure design](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#compile-callees-before-callers)
· [Previous experiment](MIR6502_DECISION_ORDER_IMPLEMENTATION_PLAN.md#outcome-of-slice-12)
· [Measurements](benchmarks/6502-callee-first/README.md#standalone-qualification)

**Decision.** Keep the release default. The [standalone results](benchmarks/6502-callee-first/README.md#standalone-qualification)
show lower compiler time than release and smaller images than `order`.
The remaining size, runtime and pointer-placement losses rule out a
default change. See the [outcome](#outcome-of-slice-12) for the limits
of the implementation.

**First find out which lost placements a compiled callee can recover.**
Then compile the same bindings in callee-first order. Once the results
agree, let each caller use the effects of its compiled callees to choose
its own storage.

Keep the call and structural decisions from slices 1–7 of the previous
experiment. Replace slices 8–9 behind a private selector. Keep the
release default, public options, ABI, runtime, NIR and other presets
unchanged. Commit each numbered slice after its focused standalone
checks. Split independent pass migrations into separate commits.

| Milestone | Slices | Evidence to advance |
|---|---|---|
| 1. Identify recoverable placements | 1–2 | A compiled callee makes a previously rejected caller placement safe and useful. |
| 2. Compile fixed bindings bottom-up | 3–6 | One lowering per routine, checked interfaces and identical artifacts for identical choices. |
| 3. Use compiled effects during allocation | 7–9 | Recover a useful placement, preserve genuine conflicts and measure named homes separately from spills. |
| 4. Qualify the complete path | 10–12 | Independent safety checks, bounded recovery and matched measurements support a release decision. |

## Comparisons

Start from `d7c09108`. Build the release and private `order` controls
from the same sources and toolchain as the candidate. Keep separate
build directories. The release measures user-visible quality and speed.
The `order` control isolates the effect of replacing early allocation.
Compare the verified MIR, call edges and structural edits at the input
to allocation before attributing a difference to placement.

These are [historical measurements](benchmarks/6502-decision-order/README.md#generated-code)
on the M4 Pro. Reproduce the controls before drawing conclusions.

| Standalone `-O2` | TN at `$2C00` | Full Mr. Robot at `$3000` |
|---|---:|---:|
| Release → `order` CLI median | 660.8 → 479.3 ms | 1,508.4 → 992.0 ms |
| XEX bytes | 9,193 → 9,590 | 25,200 → 25,489 |
| Unbounded normal-return dependencies | 1 → 48 | 3 → 27 |
| Extra entry-register rejections | 0 → 17 | 0 → 6 |
| Routines losing / gaining proposed homes | 18 / 10 | 10 / 5 |

Keep the original [driver](benchmarks/6502-decision-order/qualify.py)
and results reproducible. It pins older revisions and writes beside
itself. Put the new driver and results in a separate benchmark directory.
Record commits, selectors, toolchain, inputs, origins and flags.

## Milestone 1. Identify recoverable placements

### 1. Trace the first decision that differs

Extend the [fixed workload harness](../src/mir6502/selection/fixed/workload.rs#L472-L557)
in a study build. On `order`, capture the [typed input](../src/mir6502/parameter_homes/initial/ordered.rs)
and the first blocking query for each rejected home. After normal
lowering, ask the same entry or write question using the actual callee.
Match by routine ID, storage identity and typed call site. Record
removed or ambiguous sites separately. Keep the answers out of selection.

For TN and full Mr. Robot, report which answers became precise, which
still block the byte, and which rejections came from other causes.
Separate argument staging, callee entry, temporary writes, helpers,
pointers and pool exhaustion. Distinguish a proposal from a home present
in the final map. Compare with the [original counters](benchmarks/6502-decision-order/work.csv).

**Check** that observation leaves decisions and outputs unchanged.
Select the smallest real example of a recoverable conflict and one
genuine conflict. If the new facts cannot change placement, investigate
the first remaining blocker before restructuring the compiler.

### 2. Turn the finding into a focused regression

Reduce the example to a caller with a value live across a direct call
and a callee with a logical temporary or an extra entry requirement,
depending on the observed blocker. In the study harness, hold the
callee binding fixed and compare the candidate bytes allowed by the
early and expanded facts. Run the existing independent residence check
on the proposed binding. Include a variant where the callee really
overwrites the byte and one where the caller's argument setup does.

**Milestone check** — Install the legal binding in the study build only.
Compare the original and changed caller with all other choices fixed.
Check the returned value, stack, call arguments and observed memory
in the standalone VM. Report the final home, byte and cycle differences
for the reduced case and the original workload. Proceed if the original
workload saves bytes or cycles. Report any tradeoff between the two.
Keep application names and routine IDs in the study data only.

## Milestone 2. Compile fixed bindings bottom-up

### 3. Introduce the private route and schedule

Add a compile-time `ACTIONC_MIR6502_SELECTION=callee-first` route at
the [initial placement entry](../src/mir6502/mod.rs#L620-L647) and
[request setup](../src/mir6502/trace.rs#L220-L269). Share `order`'s
[early decisions](../src/mir6502/selection.rs#L280-L311) and
[structural preparation](../src/mir6502/selection/ordered.rs). Initially
use its unchanged bindings as the fixed input. Keep the private route
distinguishable in counters even with event recording disabled.

After structural edits, collect the [shared pool](../src/mir6502/parameter_homes/zero_page.rs)
once. Retain mandatory [reservations](../src/mir6502/parameter_homes/pressure.rs)
and caller constraints. Reuse the [component schedule](../src/mir6502/selection/graph.rs)
and preserve the [retained call dependencies](../src/mir6502/parameter_homes/cross_call/chains.rs).
Use stable IDs to write results back in program order. Keep shared
callees, isolated routines and routines with no home requests in the schedule.

**Check** a diamond, a removed edge, recursion, an indirect call and
a late explicit ZP use. Reverse sibling traversal with fixed tie order.
Verify one visit per retained routine, unchanged output and correct
eligibility with tracing off, on and truncated.

### 4. Make lowering independent of unassigned caller addresses

Audit [layout queries](../src/mir6502/materialize/layout/reads.rs)
under fixed bindings. The [current driver](../src/mir6502/materialize.rs#L1694-L1759)
sets up every prologue and builds a single layout before lowering.
Separate stable global and static facts from each routine's own frame.
Retain typed references and fixups for addresses that can move when
another frame changes. Decline an optional address-dependent form if
its required bounds are unavailable. Resolve mandatory uses explicitly.

Move prologue construction and [local lowering](../src/mir6502/materialize/procedure.rs)
into the scheduled visit. Preserve the shared boolean input facts,
machine block identities, helper declaration order and diagnostics.
Avoid a whole-program clone or layout construction per visit.

**Check** a callee that precedes its caller in compilation but follows
it in the image. Change the caller's frame size and verify the callee's
references at both aligned and unaligned origins. Compare MIR, helper
uses, relocations and listings against fresh compilation.

### 5. Finish one routine and publish its effects

Extract the routine-local parts of the [core tail](../src/mir6502/materialize.rs#L1810-L1959).
Start with leaves. Include entry and result cleanup, actual helper
selection, spill remapping and the rewrites that can change the final
register or ZP footprint. Keep genuinely global work in the driver.
Publish only facts that remain valid through that work.

Extend the [existing interface](../src/mir6502/selection/interface.rs)
with the [three ZP sets](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#what-a-caller-needs-to-know).
Record entry reads, bytes used during execution and possible changes on
normal return separately, with completeness for each. Derive register,
flag, stack and memory facts from the same checked body. Retain pointer
effects for evaluation with actual arguments. Publish the immutable
body and facts together under their revision.

**Check** a temporary held in a register, a spilled temporary, a helper
using an extra pair, a saved and restored byte and an opaque write.
Compare against independent [callee analysis](../src/mir6502/analysis/known_callees.rs)
after full lowering. Incomplete coverage cannot prove an empty write set.

### 6. Compose direct calls with bindings held fixed

Read published interfaces by routine ID. Include transitive effects,
actual helper calls and entry requirements, even through a routine
without local storage. Keep caller staging separate. Use conservative
facts inside recursive components and publish to outside callers only
after checking the component. Keep existing restrictions for open
targets, callbacks, interrupts and machine blocks.

Extend [fixed replay](../src/mir6502/parameter_homes/initial.rs#L195-L252)
to compare identical edits and bindings with a fresh compilation that
cannot read candidate summaries, prefixes or cached forms. Compare
entry and exit facts in the correct analysis domain, including unknowns.
Check the full selected MIR, observations, diagnostics, XEX, maps,
relocations and listings. Disable recovery in this comparison.

**Milestone check** — Pass the reduced case, shared-callee diamond and
the two application captures. Show one lowering per routine and no
per-routine whole-program summary solve. Resolve any difference before
allowing a published fact to change a binding.

## Milestone 3. Use compiled effects during allocation

### 7. Bind the caller immediately before lowering it

Replace the candidate's batch assignment with one routine decision.
Split [request collection](../src/mir6502/parameter_homes/inventory.rs)
into shared inputs and a local query. Adapt [residence queries](../src/mir6502/parameter_homes/calls.rs)
to borrow published facts. Constructing a fresh analyzer over the
entire program for every caller would undo the saving.

Start with the direct leaf and caller from slice 2. Copy the pool,
reserve mandatory scratch, then give eligible values the lowest legal
bytes. Use each call's live values, staging, entry requirements and
normal-return writes. Check execution-time use for exposed or re-entrant
storage. Keep ordinary homes when proof or capacity is missing. Freeze
the routine's bindings and compile it once. Accumulate the selected
frames for final verification without rerunning the batch allocator.
For each changed home, record the old rejection, call site, exact
guarantee consumed and final binding. In tests, replay the new bindings
through the independent compilation from slice 6, outside timed runs.

**Check** that the positive case recovers its home and both clobber
cases stay safe. Exercise a split pair, a wide call staging `$A0–$A2`
and an unknown pointer destination. Keep the independent final check.

### 8. Extend placement to nested calls and shared callees

Use the [per-call lifetime checks](../src/mir6502/parameter_homes/cross_call.rs#L202-L267)
through the full acyclic graph. Apply actual arguments to pointer and
buffer effects at each site. Keep pressure estimates for ranking only.
Leave completed callees fixed when later callers compete for space.
Keep cross-call spill promotion off for this comparison, as in `order`.

**Check** the [four-routine example](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#example-of-sharing-across-calls),
including a value defined between sibling calls. Compare TN and both
game builds with `order` at fixed structural choices. Report recovered
and lost homes, actual bytes, cycles and compiler work. Investigate
remaining losses before changing ranking or enabling another optimization.

### 9. Measure cross-call spill placement independently

Adapt [spill discovery and interference](../src/mir6502/parameter_homes/spills.rs)
to the compiled routine and its callees. Use remaining local capacity
after named homes and required scratch. Account for physical remapping
before publication. Keep the ordinary spill on insufficient evidence.

**Check** live and dead spills around the same call, overlapping word
lanes, loop back edges and the explicit assembly reservation in
[the spill fixture](../fixtures/runtime/block_local_spill_calls.act).
Compare with slice 8, recording displaced homes, spills, bytes and
cycles separately. Retain the safer ordinary choice on an unresolved
conflict.

## Milestone 4. Qualify the complete path

### 10. Guard late edits and check recovery

Carry the selected frames and consumed guarantees into
[final validation](../src/mir6502/parameter_homes/initial.rs#L86-L167).
Before accepting a late edit, check its effects against those guarantees.
Discard an incompatible optional edit locally. Keep final ABI, structural,
residence, alias, [physical address](../src/mir6502/parameter_homes/physical.rs)
and writer checks independent of planning. Verify actual instruction
forms after branch relaxation and helper installation.

**Check** a changed body with identical guarantees, then weaken a
guarantee that a caller used. Inject a stale interface, new helper
clobber, changed fixed byte, unresolved address and late spill collision.
Exercise page and branch boundaries with deferred data. If a required
safety check fails, use [checked recovery](../src/mir6502/mod.rs#L633-L648) at most once
from verified NIR. Preserve accounting and discard all candidate state.
Compare recovery with a clean control. A missed cost prediction gets
no retry. Keep mandatory diagnostics visible.

### 11. Run the matched standalone qualification

- **Work.** Require one shared scan, one binding decision and lowering
  per retained routine, one layout solve and one encoding on the
  successful path. Count helper work, summary visits, late regional
  relinks and rejected edits. Require zero early linked comparisons,
  profitability retries and recovery on the qualification programs.
- **Decision quality.** In separate study runs, measure missed and
  false wins at identical entering choices. Include the
  [inline admissions](benchmarks/6502-decision-order/admission.csv)
  and [four focused cases](benchmarks/6502-whole-program-planning/README.md#focused-checks-outside-the-workload-matrix).
  Keep the estimator fixed while attributing placement changes.
- **Output.** Run TN, full Mr. Robot and practice at the original origins
  under `-O2`, `-Os` and `-O3`. Require byte-identical unaffected presets.
  At `-O2` explain every material change in XEX size, occupied end and
  cycles. Use the matching [standalone loader](../tools/vm-runtime-tests/tests/support/selection.rs)
  for [TN panels, swaps and copies](../tools/vm-runtime-tests/tests/tn_dispatch.rs)
  and [gameplay, drawing, movement paths and practice budgets](../tools/vm-runtime-tests/tests/mr_robot.rs).
  Check state, stack, ABI and pixels where applicable.
- **Host.** Warm each release build. Run six serial pairs in alternating
  order per application and comparison on the M4 Pro. Include CLI startup,
  disable tracing and use the same allocator. Report medians, paired
  savings and noise. Collect allocations, peak memory and stage timings
  separately. Keep the 0.8 s TN and 3.0 s full-game limits and compare
  against the faster measured release as well.

### 12. Publish the results and decide the default

Publish the three-way comparison, the named-home and spill results,
remaining blockers and reproducible commands. Keep the selector private
if safety, code quality or host cost remains unresolved. A reduction in
unknown effects alone cannot qualify the path. Make any default change
in a separate commit after the evidence supports it.

## Focused checks during development

Use filtered library tests and standalone VM cases. Add standalone-only
cases alongside mixed-runtime tests where needed. For newline-sensitive
fixtures, exercise LF and CRLF through the actual input path.

| Slices | Existing checks to extend |
|---|---|
| 1–3 | [Fixed inputs and workloads](../src/mir6502/selection/fixed/workload.rs#L540-L557), [call graph](../src/mir6502/selection/graph.rs#L114), [pool and diamond](../src/mir6502/parameter_homes/cross_call/tests.rs) |
| 4–6 | [Procedure interfaces](../src/mir6502/selection/interface.rs#L100), [fixed lanes and spills](../src/mir6502/parameter_homes/initial/ordered.rs#L184), [scratch reservations](../src/mir6502/parameter_homes/pressure.rs#L55) |
| 7–9 | [Parameter handoff](../tools/vm-runtime-tests/tests/parameter_argument_handoff.rs), [call lifetimes](../tools/vm-runtime-tests/tests/cross_call_homes.rs), [pointer homes](../tools/vm-runtime-tests/tests/parameter_pointer_homes.rs) |
| 10–12 | [Recovery and eligibility](../src/mir6502/selection/early.rs#L338-L431), [trace independence](../tests/mir6502_phase_trace.rs#L99), [standalone qualification](benchmarks/6502-decision-order/README.md#reproduction) |

## Outcome of slice 12

The private `callee-first` build implements the scheduled route for
eligible standalone `-O2` requests. The [qualification report](benchmarks/6502-callee-first/README.md#standalone-qualification)
includes matched controls, the named-only comparison, independent VM
and timing runs, and the decision to keep the current release default.

- The [study](../src/mir6502/parameter_homes/initial/study.rs) reproduced
  a useful caller binding and real clobbers. [Fixed replay](../src/mir6502/selection/fixed/workload.rs#L472-L557)
  checked the two applications against independent lowering with identical choices.
- The [scheduled walk](../src/mir6502/materialize/bottom_up.rs) binds,
  lowers and publishes each retained routine once. Incomplete recursive
  dependencies remain conservative. The common tail still owns the
  transformations that need all frames or final layout.
- [Spill placement](../src/mir6502/parameter_homes/spills.rs) runs once
  after shared coloring and helper resolution. It recovered a loop-carried
  byte in the fixture and no additional bytes in the application set.
  [Late validation](../src/mir6502/parameter_homes/initial.rs#L129-L169)
  rechecks the proposal against live bindings. Final verification and
  checked recovery remain independent.
- For the next experiment, resolve the write footprint of a branch-only
  comparison without changing the instructions seen by the shared cleanup
  passes. Keep wide capture and indirect write checks intact.
