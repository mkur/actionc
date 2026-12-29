# MIR6502 bounded selection and routine reuse

Implementation plan · 28 December 2026 · [Design](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md) · [Compile-time audit](benchmarks/6502-mr-robot-compile-time/README.md)

Completed 29 December 2026. Both defaults are enabled. See the
[measurement and verification results](benchmarks/6502-bounded-selection/README.md)
and the [copy and scalar conflict rule](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#a-conflict-between-copy-forwarding-and-scalar-captures).
The throughput target remains open.

**Make routine reuse independently shippable. Then change how MIR6502
chooses between alternatives.** The current nested search gives us a
particularly demanding test for stale routine results. Keep it as the
reference until both changes have been measured separately.

Work in the numbered slices and commit each with its focused checks.
Keep the production defaults unchanged through qualification. Use private
test controls for the two independent choices. No public switch, new
optimization level, sample change, ABI change or shared IR change is
needed. Keep the existing callee rollback, effect representation, ZP
policy and final emitter throughout.

## 1. Freeze the inputs and account for the work

Capture a pre-change release compiler and source manifest, including
pending compiler and game edits. The [audited checkout](benchmarks/6502-mr-robot-compile-time/README.md#reproduction)
included an uncommitted motion variant. Verify that the input exercises
the eight direct assignments before using it as the large case. Record
the compiler, module and generated input hashes and use identical files
for every comparison. Keep the historical release data intact.

| Workload | Audit reference | What it protects |
|---|---|---|
| Mr. Robot practice, standalone at `$3000` | 1,908 lines, 30 / 102 core runs at `-O2` / `-O3`, 15,768-byte XEX | Nested choices, both aggregate sides and six resumes |
| Mr. Robot, 22 rooms with original graphics at `$3000` | 2,334 lines, 25,200-byte XEX at both goals | Final addresses, memory below the font and frame deadlines |
| TN at `$2C00`, both runtimes | 2,356 lines, three core runs per goal, about 3.4 s on cartridge at `-O2` | Low trial counts, placement wins and compilation overhead |
| Small release cases and requested inline kernels | Same-input controls from this run | Startup, retained helper order, timing wins and search limits |

Add a test observer at [core entry](../src/mir6502/materialize.rs) and
extend the existing [work counters](../src/mir6502/trace.rs). Give each
actual entry one immediate reason and record its enclosing aggregate
side, schedule and parent attempt separately. Count a widened rebuild
as a new schedule, a resume as a core entry and a callee fallback as
part of its existing entry. Separate diagnostic replay. Track emissions
and inner probes independently. Avoid serializing MIR for a counter run.

**Exit check.** Reconcile the sum of reasons with `materializations`
on normal, truncated and failed traces. Distinguish baseline work owned
by the inliner from real expansion trials. Confirm the same XEX with
tracing off, a full trace and a zero-byte detail budget. Use
[`mir6502_phase_trace`](../tests/mir6502_phase_trace.rs) and one small
input with no proposals. Record differences from the audit before
attributing savings.

## 2. Extract evaluation of a fixed input

Extract the body of
`materialize_resolved_program_without_captured_compare_costing_traced`
in [the backend driver](../src/mir6502/mod.rs) into one private evaluator.
Keep the nested selectors as its first caller. Preserve the existing
fresh preparation, both post-materialization checks around helper
resolution, diagnostics, trace ownership and [checkpoint construction](../src/mir6502/preparation.rs).
Keep `resume_core` a separate entry that consumes already prepared input.

Pass invocation-local state explicitly through the driver, inlining,
the costed families and their follow-ups, both aggregate sides, and
placement and product continuations. Keep dispatch policy separate
from the effective `Mir6502Config` saved in the checkpoint. The evaluator
accepts a fixed program and lowering settings. Give it no callback that
can start another search. Leave ordinary lowering and mandatory helper
discovery enabled.

**Exit check.** Compare decisions, prepared MIR, checkpoint input and
validity, helper order, errors and work counts with slice 1. Exercise
initial builds, resumes, a missing checkpoint and invalidation after
editing a prepared result. Run the `preparation`, `byte_products` and
`inlining` library tests and the phase trace integration target.

## 3. Isolate the reusable routine prefix

In `materialize_core`, extract exactly the interval beginning at
`select_aggregate_copies` and ending after
`runtime::expose_zero_extended_binary_inputs`. Leave
`runtime::fuse_adjacent_divmod` and all subsequent work in the caller.
Both fresh and resumed paths enter the function after establishing
scratch, ZP, ABI prologues, initial layout and private Boolean inputs.

Make the routine the only editable compiler input. Pass the current
layout, settings and Boolean facts explicitly. Collect the local
[statistics and ordered sites](../src/mir6502/materialize/stats.rs)
and merge them once at the original position. Keep the active trace
with the caller. Audit every external read and side effect before making
the function reusable. Exclude opaque machine dependencies. Keep reuse
disabled in this slice.

**Exit check.** Compare input and output routines, diagnostics and
statistics on successful and failing cases. Include block arguments,
compound Boolean returns, constant products, compare branches, aggregate
copies and a following helper request. Check that the helper sequence,
CFG diagnostics and selected reports are unchanged. Run the affected
materialization tests, `mir6502_call_abi` and `mir6502_layout_census`.

## 4. Reuse exact prefix results under the current search

Keep an immutable input/result pair per eligible routine and stage with
the selected state. A trial borrows matching entries, owns replacements
and returns them with its result. On rejection discard the replacements.
Publish only successful, complete results. Never retain a program history,
failed result, trace handle, checkpoint, verifier exemption or placement
proof. Skip retention when no sibling or continuation can consume it.

Compare the shared context once per pair of trials. Require identical
runtime, origin, goal, effective lowering settings, the entire
[`MaterializeLayout`](../src/mir6502/materialize/layout.rs) and the
enabled state and complete set of [private Boolean inputs](../src/mir6502/analysis/boolean_returns.rs).
Then check the stage, `RoutineId` and exact typed routine at prefix
entry. On a hit give the trial an independently editable output and
merge its local statistics once. Continue ordinary lowering and verification.

Instrument requests, eligible hits, actual executions, bypasses, misses
by dependency, retained bytes and time spent comparing and copying.
Provide a test mode that recomputes each hit and checks routine equality
and reporting data before continuing.

**Exit check.** Demonstrate a hit on an unchanged sibling and a miss
after independently changing a binding, frame, operand, helper setting,
descriptor, origin, runtime, goal or private parameter fact. Include a
caller edit that changes a callee's private inputs and an unrelated ZP
move that shifts another frame. Verify cold, disabled, evicted and
recomputed results, failed trials, sibling isolation and rollback.
Compare current search with reuse off and on before changing the schedule.

## 5. Build the bounded driver with one family

Start with [captured byte comparisons](../src/mir6502/materialize/captured_comparisons.rs).
Use a private test entry with only the migrated families enabled until
the schedule is complete. Share discovery, edits and acceptance predicates
with the reference driver. Keep the two drivers' control flow separate.

* Build one ordinary baseline. Retain the verified resolved source,
  effective settings, prepared result, checkpoint status, helper order,
  reporting data, outstanding proofs and routine results as one winner.
  Measure it lazily. Keep evidence attached to its exact owner.
* Discover on the winner. Verify and evaluate one proposed source batch.
  Preserve competing dual-indirect forms. Apply the existing per-routine
  byte and home checks, whole-image bound and occupied-ZP subset rule.
* For a partial win restore rejected routines in the source, discard all
  candidate layout evidence and evaluate the reduced batch once. Recheck
  the resulting whole program. If no participants remain, keep the
  untouched winner immediately. A second failure ends the transaction.
* Advance the entire state only on success. Never revive an invalidated
  checkpoint. Propagate mandatory errors as before. Preserve the baseline
  when an optional proposal cannot be measured or proved.

**Exit check.** Assert one core entry for no proposal, two for a single
decision and at most three with restoration, independent of site count.
Test a losing participant that shifts a surviving branch or home.
Exercise repeated queries of the same winner and rejection after a
successful edit. An evaluator must never dispatch a selector.

## 6. Move loops, call predicates and indexed addresses

Register these families **before** captured comparisons in the design's
order. Give each its original candidate discovery and acceptance rules.
Keep a separate record of which choices have been visited and which
instruction strategies are enabled in the current winner.

| Family | Obligations to retain |
|---|---|
| [Captured bound motion](../src/mir6502/materialize/loop_motion.rs) | Invariance and alias checks, routine and image bounds, subset restoration and checkpoint guard |
| [Comparison loops](../src/mir6502/materialize/comparison_loops.rs) | Pointer, fusion and Y choices, access order, cost and placement checks |
| [Call predicates](../src/mir6502/materialize/call_predicates.rs) | Change argument and ABI settings together. Preserve typed source and call witnesses and recheck the physical source after layout changes. |
| [Indexed addresses](../src/mir6502/materialize/address_values.rs) | Preserve scratch privacy, address provenance, lowering settings and costs, including candidates where only lowering changes. |

Carry earlier obligations forward with the winner. For each later
proposal, including a restored subset, revalidate assumptions that the
edit can invalidate against the proposed state. Reject the later edit
if a witness is stale or lacks a replay rule. A checkpoint guard still
applies even when all checks for this trial succeed.

**Exit check.** Combine independent candidates in different routines,
one edit that exposes another and two proposals that compete for a
location. Move the physical byte used by a call without editing the
caller. Check that the earlier winner survives an unsafe second proposal.
Run the matching library tests and the `captured_bounds`,
`comparison_loops`, `call_predicates` and `address_values` VM targets.

## 7. Move copy and scalar capture choices

Insert [copy forwarding](../src/mir6502/materialize/copy_values.rs) and
[scalar captures](../src/mir6502/materialize/scalar_captures.rs) between
indexed addresses and captured comparisons. Remove recursive calls to
the remaining selectors from the bounded paths, including callbacks in
the following refinements.

* Keep copy forwarding all-or-nothing. Require a strict saving, the
  participant bounds and no extra ZP. Forwarding while retaining the
  original stores can retain placement. Give [store removal and
  compaction](../src/mir6502/materialize/constructor_storage.rs) and
  [payload forwarding](../src/mir6502/materialize/constructor_storage/payloads.rs)
  separate slots and their existing eligibility conditions. Keep the
  placement guard after store removal even when compaction loses.
* Preserve scalar subset restoration, removed and retained cell checks
  in the appropriate layouts, alias barriers and checkpoint invalidation.
  Schedule [call observation](../src/mir6502/materialize/scalar_captures/observations.rs)
  and [bounded pointer](../src/mir6502/materialize/scalar_captures/pointers.rs)
  refinements on the actual winner, including where the main trial
  declines. Each refinement can consume only its own slot.

**Exit check.** Exercise retained stores, observable aliases on only
one side, compaction failure, invalidated checkpoints and reporting.
Combine motion, copies, scalar captures and comparisons. With four
nonempty batches and no retries or follow-ups, require five core runs
including the baseline. Check the same bound after adding sites. Run
`copy_values`, `constructor_storage`, `scalar_captures`, `variants` and
`placement_trials` in the VM suite.

## 8. Give the inliner a single evaluation per group

Put [inlining](../src/mir6502/materialize/inlining.rs) first. Preserve
the census taken before interface resolution, deterministic group order,
requested-first policy, both 16-slot limits, site limits and cumulative
growth charges. Use the existing automatic growth filter and its slot
accounting. Defer any new cycle filter until measured independently.

Expand a group on the winner's source, verify argument and helper
correspondence and evaluate once with later choices fixed at their
ordinary settings. Retain accepted helper moves exactly once. Keep the
[path comparison](../src/mir6502/materialize/inlining_cost.rs), page
penalties, retained bodies and requested helper placement alternatives.
Charge layout-only attempts to the existing policy limit without
restarting core evaluation. Run the following families once on the final
inline winner, including when every group loses.

**Exit check.** Test early rejection, uncertain timing, a winning
requested expansion, a later profitable automatic group, helper movement
and exhaustion of each budget. For every schedule assert
`core entries <= 1 + evaluated inline groups + submitted batches + permitted subset retries`.
Check actual counts against independent attempt events as well as the
manifest. Adding a group must never duplicate all later trials. Extend
the [inline trial tests](../src/mir6502/materialize/inlining_trial_tests.rs)
and run `mir6502_leaf_inline_cli`, `inline_scalar` and `fixed_q4_12`.

## 9. Integrate complete builds and reporting

Run the completed driver through materialized inspection and executable
generation with the same resolved goal. Preserve their existing placement
and finalization differences. Cover these boundaries explicitly.

| Boundary | Required integration check |
|---|---|
| [Parameter homes](../src/mir6502/parameter_homes.rs) | Resume from the winning input with all prior reservations. Check both winning and rejected placements. Recompute ABI, scratch, physical protection and relocation. Never reopen pre-home selection on a resume. |
| [Byte products](../src/mir6502/byte_products.rs) | Resume with only the allowed product settings changed. With no continuation, permit the existing single widened rebuild from source with the strategy fixed. Count its separate schedule and forbid recursion. Test specializations that require a continuation. |
| [Direct assignment](../src/mir6502/materialize/direct_aggregate.rs) | Give the control, proposal and at most one weaker retry the same budgets. Share only exact routine results. Verify both final layouts, placement availability, old and new storage observations and timing. Return the winning linked image. |
| [Late selection](MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md) | Start each new or mixed program with fresh evidence. Preserve checked-range and cleanup replay, branch layout, outlines, residence, fixups and physical proofs. Keep callee fallback inside its original core run. |

Check ordinary output, detailed reports, the environment override and
truncated traces. Never publish speculative statistics. A reuse event
belongs to the current attempt. If additional reporting requires replay,
use only the winning choices, once per output request, without searching
again. Preserve selected decisions, source mappings and diagnostics.
Adjust tests that encode the old nesting only after demonstrating the
new ownership and work bounds. Preserve the reference assertions on
the old driver.

**Exit check.** Reconcile each aggregate side's schedule, any widened
rebuild, all placement and product resumes and diagnostic replay against
actual entries. Run the `preparation`, `direct_aggregate`, `byte_products`
and `callee_scope` library tests, integration targets
`mir6502_phase_trace`, `mir6502_parameter_homes` and `mir6502_cross_call_homes`,
and VM targets `home_admission`, `placement_trials`, `mr_robot` and
`tn_codegen_reproducers`.

## 10. Measure the two changes independently

Produce four release builds from one source snapshot. Use a private
build-time selection in the qualification harness so the timed binaries
run the ordinary release paths. Compile the reference driver only where
needed. Verify the untouched defaults against slice 1.

| Build | Search | Routine reuse | Comparison |
|---|---|---|---|
| A | Current | Off | Reference |
| B | Current | On | B vs A isolates reuse under the original search |
| C | Bounded | Off | C vs A isolates changes in selection |
| D | Bounded | On | D vs C measures what reuse still saves. D vs A measures the total change. |

Use the [62 case definitions](benchmarks/6502-release-quality/cases.csv)
at `-Os`, `-O2` and `-O3` on the frozen inputs from slice 1. Adapt the
[matrix harness](benchmarks/6502-release-quality/matrix.py) in a new
results directory. The historical hashes and its pinned game revision
are unsuitable as controls for these sources. Include the current
practice variant and the full 22-room image explicitly. Generate the
input modules once outside the timed interval. Check default options
against explicit `-O2`.

* **B vs A and D vs C** must have identical decisions, helper order,
  checkpoint state, selected MIR, diagnostics, reports, XEX, listings,
  maps and relocations. Compare normalized decision records separately
  from execution counts and trace event IDs. Any mismatched hit blocks
  that reuse boundary until corrected.
* **C vs A** must retain byte identity on the primary Robot and TN
  builds. For every other difference identify the first changed choice,
  any interaction with a later pass, linked bytes, occupied end, ZP
  demand and affected path cycles. Reassemble changed listings with
  MADS at the same origin. Check runtime behavior and the selected
  [goal](MIR6502_OPTIMIZATION_GOALS_DESIGN.md). A lost required win or
  unexplained change blocks default adoption of the schedule.
* **Time** the primary workloads and representative small inputs with
  the prebuilt CLI, including loading through XEX writing. Use one
  warm-up per case and build, then at least three serial rounds rotating
  build order. Keep compilation of the compiler, reporting, tracing,
  listings and other jobs out of the interval. Verify every output
  outside timing. Record paired wall and CPU times, variation, peak RSS
  and physical application lines per wall second. Collect detailed work
  and memory counters in separate runs.

Use **7.63 / 3.82 seconds** for the practice build and **9.34 / 4.67
seconds** for the full build at 250 / 500 lines per second. Report all
three compiler goals for each input. Protect TN's measured speed
and check that small builds do not pay for unused machinery. Confirm
that comparisons and retained copies cost less than the work avoided.
Treat the design's illustrative 15 and 21 core runs as estimates.
The enforceable bound comes from the actual groups and permitted slots.

## 11. Select the defaults and publish the result

Make the two adoption decisions separately. Retain the selected
configuration only after its checks pass and repeat the primary output
and timing checks with the normal release binary.

| Finding | Action |
|---|---|
| Both changes qualify | Enable the bounded schedule and exact prefix reuse. Keep the nested reference available to differential tests. |
| Scheduling loses quality or fails a safety check | Keep the current search. Ship independently verified reuse if B improves on A. Record the first divergent proposal and the smallest reproducer. |
| Reuse loses its benefit after scheduling | Ship the qualified schedule alone. Remove unprofitable retention from the production path. |
| Neither qualifies | Retain the current defaults and publish the counterexamples and timings. |

If the selected build still falls below 250 lines/s, mark the throughput
goal open. Separate misses due to whole-layout changes from genuine
routine changes and profile placement, callee and cleanup work again.
Only extend reuse where that evidence identifies a saving. A narrower
layout view must cover every read, including failed lookups, or miss.
Keep changes to register preservation, allocator behavior and broader
helper or callee reuse outside this rollout.

Run the full affected MIR6502 library, integration and
[VM suite](../tools/vm-runtime-tests/Cargo.toml) for final qualification,
including both runtimes, ABI, relocation, optimized and unoptimized
controls, calls, helpers and rollback. Validate changed newline-sensitive
fixture paths with both LF and CRLF, including an isolated rebuild for
embedded inputs. Preserve binary and ATASCII bytes. Check Mr. Robot's
memory extent below `$9800`, existing gameplay and frame checks, and
TN's directory behavior and copy buffer.

Publish the source manifest, comparison tables, work counts, memory
measurements, changed decisions and any remaining gap beside the
[audit](benchmarks/6502-mr-robot-compile-time/README.md). Update the
[design](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md),
[machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md) and
[trace guide](MIR6502_PHASE_TRACING.md) to describe only the behavior
actually enabled.
