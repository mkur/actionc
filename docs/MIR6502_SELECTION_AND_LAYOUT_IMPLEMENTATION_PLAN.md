# MIR6502 selection and layout implementation plan

29 December 2026 · In progress · Standalone
· [Design](MIR6502_SELECTION_AND_LAYOUT_DESIGN.md)
· [Measured baseline](benchmarks/6502-compiler-performance/README.md)

Milestones 1 and 2 are complete. The [work audit](benchmarks/6502-selection-and-layout/README.md#where-the-work-went)
covers both development controls. The [first planned measurement](benchmarks/6502-selection-and-layout/README.md#first-planned-measurement)
removes a trial emission from standalone X forwarding in a private build.
The current compiler defaults and search policy are unchanged. Continue
with [slice 7a](#7-cover-the-remaining-forms-and-measurement-clients).

**First remove an emission from a real decision without changing the
winner. Then give the entire compilation one allowance for a competing
program.** Keep those changes independently measurable. A different
winner can hide a layout bug, and a faster emitter can hide a search
that still builds too many programs.

| Milestone | Slices | Evidence to advance |
|---|---|---|
| Account for the work | 1–2 | Attribute every full build, layout solve and encoding to its caller. Identify decisions that compete for the second build. |
| Prove one path | 3–6 | Argument forwarding in X makes the same decisions with fewer whole-program walks. |
| Replace the measurement mechanism | 7–9 | The current search can use plans, preserve artifacts and recover its winner. |
| Reduce the search | 10–14 | One compilation owns the budget, including rejected trials, resumes and final layout choices. |
| Qualify defaults | 15 | Publish work, time, memory, behavior and generated-code quality for both changes separately. |

Commit each slice with its focused tests and evidence. Where a slice
lists lettered steps, commit those separately. Keep the existing defaults
through qualification. Use private test or benchmark controls for the
experiments. Preserve the public optimization goals, current verifier
boundaries, ABI and diagnostic order. Keep the work in MIR6502 and its
measurement tools. SemIR and NIR contracts stay unchanged.

## 1. Freeze the reference and separate the comparisons

Start from the [nine standalone controls](benchmarks/6502-compiler-performance/controls.csv)
for build H, compiler source `b95bc4a2`. Build a fresh locked release
control before editing the compiler. Record the revision, local diff,
binary and input hashes, arguments, host, toolchain and allocator settings.
Check the source manifest before comparing with historical results.
Place the new comparison driver and published summaries under
`docs/benchmarks/6502-selection-and-layout/`. Keep binaries, full traces
and generated inputs in an ignored work directory. Use distinct build
labels for this study, defined in slice 15.

| Standalone `-O2` | Origin | XEX bytes | Core entries | Emissions | Inner probes | M4 Pro median |
|---|---|---:|---:|---:|---:|---:|
| Mr. Robot, full game | `$3000` | 25,170 | 10 | 44 | 376 | 5.478 s |
| TN | `$2C00` | 9,182 | 3 | 24 | 144 | 1.560 s |

Extend the [benchmark driver](benchmarks/6502-compiler-performance/workload.py)
and [reporter](benchmarks/6502-compiler-performance/report.py) with
separate comparisons. Keep the original strict check available.

| Comparison | Must agree | Record separately |
|---|---|---|
| Independent reference builds | Inputs, work, decisions, diagnostics and artifacts | Timing and memory variation |
| Same policy, new measurement | Ordered decisions, reasons, charged costs, diagnostics, XEX, listing, maps, relocations and proof results | Work removed or added, first differing plan item |
| Same measurement, new policy | Observable behavior, ABI, safety obligations and diagnostic behavior | Both outputs, changed winners, omitted edits, bytes, occupied end and cycles |

Retain complete selector events before the temporary trace is removed.
Compare semantic records in order, pairing by selector and occurrence.
Report attempt IDs and timings separately. A routine filter must leave
whole-program decisions observable. Reject incomplete traces.

**Exit check.** Reproduce the two rows above and the
[five reasons for emission](MIR6502_SELECTION_AND_LAYOUT_DESIGN.md#what-multiplies-the-work).
Inject a changed byte, missing decision, changed cost and a work-only
difference into disposable controls. Check that each comparison catches
the intended differences. Keep the historical measurements intact.

## 2. Locate every path that starts expensive work

**2a. Count at the work site.** Extend [phase tracing](MIR6502_PHASE_TRACING.md)
in [the collector](../src/mir6502/trace.rs), [core lowering](../src/mir6502/materialize.rs),
[preparation](../src/mir6502/preparation.rs) and [emission](../src/mir6502/emit.rs).
Record the immediate reason and enclosing selection separately. Count
core entries, routines lowered, prefix hits, whole-program form selection,
fixed-program layout solves, iterations, regions visited, sizing walks,
byte encodings, proof replays and fallback reasons. Charge attempts at
entry, including failures. A full pass over all routines to choose forms
counts as a build even when it produces no bytes. Distinguish that pass
from the core entry it belongs to so the same build is charged once.

**2b. Test the budget against real decisions.** Follow the existing order
from [output generation](../src/mir6502/mod.rs) through nested selectors.
In an observer, classify each request as local evidence, fixed-program
layout, required bytes or a competing program. Record the first proposal
that would take the shared slot and later requests that would be denied.
Flag decisions whose inputs would have changed after the first denial.
Only a real run of the new policy can establish the resulting winner.

**Exit check.** Reconcile each build with its immediate reason. For the
game expect one baseline, three inline groups, three other family entries,
two placement resumes and one product resume. TN has one baseline, one
family and one placement. Reconcile requests with actual work when a
measurement is reused. Exercise tracing off, filtered and truncated.
All three runs must produce the same program.

## 3. Select concrete forms for a small routine

**3a. Establish the boundary.** Start with a small standalone fixture
that exercises [argument forwarding in X](../src/mir6502/materialize/argument_staging/x_forwarding.rs).
Inventory its actual operations, storage, prologue, calls, transfers and
return. Add private typed records under [MIR6502 emission](../src/mir6502/emit.rs)
for this subset. Record the originating site, form, addressing mode,
operand or typed relocation, length, timing facts and processor-state
effect. Represent labels by identity. Retain source text only as metadata.
Use an explicit unsupported result for uncovered operations.

**3b. Share the instruction decisions.** Extract the affected choices
from `emit_op`, `emit_routine` and their helpers. Feed the chosen form to
measurement and to the existing writer. Ensure the writer cannot optimize
the form a second time. Compare against [tracked emission](../src/codegen/tracked_emitter.rs)
with the same incoming state. Cover an omitted load, an immediate Y load
that becomes an increment, an absolute access at the zero-page boundary,
an output-relative operand and a barrier. Preserve the distinction between
ordinary compiler storage and hardware accesses.

**Exit check.** Run the plan alongside ordinary emission in tests.
Compare positions, processor state at boundaries, encoded bytes, fixups
and source ranges. A missing entry fact must broaden the comparison or
decline it. Keep the ordinary path authoritative while coverage grows.

## 4. Resolve addresses and transfers on the plan

**4a. Fixed forms.** Use `MirObjectLayout` and the existing storage rules
to place inline objects, blocks, helper entries and deferred storage.
Compute positions from planned lengths. Keep payload offsets, absolute
addresses, occupied end and [packaged length](../src/codegen/output.rs)
distinct. Compare with the existing placement at two origins.

**4b. Branches.** Port the decisions in `emitted_size_for_layout_traced`
to planned positions. Handle fallthrough, long transfers, both branches
of a compound condition and a branch that fits only after its own
shortening. Evaluate displacement from the end of each branch. Test
−129, −128, 127 and 128, in both movement directions where applicable,
and taken branches crossing a page.

**4c. Coupled layout.** Revisit dependent regions when a branch, deferred
base, alignment or addressing form changes. Preserve the current iteration
guards and diagnostics. Validate the final widths, ranges, signed addends
and targets again. Exercise a moving object, an address crossing `$00FF`,
an overflowing relocation and non-convergence.

**Exit check.** Compare block and terminator positions, selected branches,
storage intervals, payload length and relocation checks with the ordinary
path. Instrument the solver to prove that none of its iterations invokes
`emit_routine` or `emission_probe_for_layout_traced`. Count all region
visits, including tentative short forms.

## 5. Supply physical evidence and check the writer

**5a. Resolve physical observations.** Populate the facts consumed by
[`MeasuredInput`](../src/mir6502/emit.rs) from the resolved plan. Include
data, machine and execution intervals, symbols, protected bytes and the
runtime high-water mark. Resolve each consumer's ordered historical
references against this placement, including removed reads and writes.
Exercise an alias that appears only after another routine shrinks.

**5b. Encode a resolved program.** Use the existing [writer and patcher](../src/codegen/emitter.rs)
to encode the supported forms in order. Compare actual addresses,
lengths and relocations with the plan before exposing the artifact.
Check labels, maps, listings, source ranges, execution ranges and
diagnostic locations against the reference. Inject a wrong length and
a wrong target. Both must prevent publication.

**Exit check.** A supported control can be measured with zero byte writes
and encoded once. A missing proof declines the optional edit. A writer
disagreement is an internal error. Preserve mandatory diagnostic ordering.

## 6. Remove the first real measurement request

Use the [X forwarding selector](../src/mir6502/materialize/argument_staging/x_forwarding.rs)
as the first consumer. Start by comparing both answers at the same
decision without changing which one controls the result.

1. Retain the call-site, entry flag, register, exit and memory proofs.
   Recompute changed instructions until the incoming state agrees at
   the next boundary. Widen to the routine on uncertainty.
2. Compare routine and home bytes separately using the
   [current cost rules](../src/mir6502/materialize/address_values.rs).
   Reject proved growth early. Preserve the strict XEX saving and all
   existing checks on the restored subset under the current policy.
3. Use the resolved placement for the final replay against the original
   references. Enable planned measurement on supported inputs and remove
   the corresponding ordinary emission request. Keep the current search.

**Exit check.** Cover a win, a tie, growth, a changed callee exit, partial
restoration and a newly observable alias. Compare accepted routine IDs
and decline reasons. Run the [integration](../tests/mir6502_argument_x_forwarding.rs)
and [VM](../tools/vm-runtime-tests/tests/argument_x_forwarding.rs) cases
in standalone mode. Show a decrease in actual full walks for at least one
accepted and one rejected proposal. Exclude comparison-only work from
release timing. Investigate any extra whole-program form selection before
expanding coverage.

## 7. Cover the remaining forms and measurement clients

Use the first inventory to order the remaining conversions. For each
letter, move one instruction family or consumer per commit. Compare each
new form with the old writer before a selector relies on it.

* **7a. Routine bodies.** Cover the remaining addressing modes, byte and
  word expansions, carry and flag dependencies, pointer pairs, stack
  traffic and indirect stores. Test overlap and read-before-write order
  with the [emitter unit cases](../src/mir6502/emit.rs).
* **7b. Boundaries.** Cover direct, indirect and tail calls, runtime
  helpers, argument capture, generated routines and inline data. Include
  barriers, machine blocks, symbolic operands, signed addends and low
  and high byte fixups. Use the [relocation tests](../src/mir6502/relocation_tests.rs).
* **7c. Cost and map requests.** Move [pre-emission measurement](../src/mir6502/pre_emission.rs)
  to the resolved plan. Convert record bases, register copies, pointer
  retention, argument staging and load sharing. Preserve verification
  and evidence ownership through moves. A new origin, changed program or
  mixed selection needs its own layout.
* **7d. Late cleanup.** Replace both measurements in
  [cleanup](../src/mir6502/late_cleanup/mod.rs) and retain
  [preservation replay](../src/mir6502/late_cleanup/preservation.rs).
  Check no-op, store removal, last-reader deletion, retained allocation
  and rejection after a moved address.

**Exit check.** Attribute every remaining emission by purpose. On covered
inputs there should be no byte encoding solely for a cost, a physical map
or a cleanup comparison. Report unsupported cases and their frequencies.
Keep the established path available at a boundary chosen before the work.
Never finish a failed new search by starting the old one.

## 8. Make the winner recoverable before encoding

**8a. Separate the plan from its artifact.** In
[preparation](../src/mir6502/preparation.rs), keep the exact core input,
checkpoint validity, verified program, configuration, origin, runtime,
bindings, reservations, resolved forms, cost inventory and proof history
together. Derive the facts now supplied by `LinkedLayout` and
`Executable::improves`. Keep the old executable alongside this state only
in the comparison build. Test that restoring the reference reproduces
its artifact without materializing it again.

**8b. Delay finalization.** Split [`finalize_image`](../src/mir6502/mod.rs)
into validation of a selected plan and production of the artifact.
Preserve preparation diagnostics, callable signatures, ranges and trace
identity. A consumer requiring patched bytes must ask explicitly. Record
the reason and retain those bytes if that program wins. Confirm that
failed optional finalization cannot publish a trial's map or diagnostics.

**8c. Audit callers that inspect code.** Convert the
[inline path evaluator](../src/mir6502/materialize/inlining_cost.rs)
only where the planned instructions reproduce exit paths, shared tests,
call boundaries and cycle charges. Keep exact byte evidence elsewhere.
Do the same for [outlining](../src/mir6502/outline.rs),
[branch sharing](../src/mir6502/branch_sharing.rs) and
[loop layout](../src/mir6502/loop_layout.rs). Preserve the distinction
between a pre-emission snapshot and the artifact selected for output.

**Exit check.** Force rejection after costs, physical replay, relocation
and optional encoding. Compare the next consumer's input and the eventual
artifact with the original selection. Inject a plan/writer mismatch and
require an error even if an older executable exists.

## 9. Qualify the mechanism under the current policy

Run the current search twice, once with ordinary measurement and once
with planned measurement. Disable the comparison observer during timing.
Check the full standalone matrix from slice 15. Record the first difference
at the instruction, layout or selector that produced it. Inspect the cost
of building plans and retaining two complete sets of evidence.

**Exit check.** Require identical decisions, proofs, diagnostics and
artifacts. Account for all fallback and byte-dependent consumers. On the
converted path require zero full emitter probes for sizing. The current
search can still request many layouts here. Report that number as the
baseline for the policy change. Keep the two implementations independently
selectable for differential tests.

## 10. Give one driver authority over complete alternatives

**10a. Define the transaction.** Create one owner at
[`generate_output_impl`](../src/mir6502/mod.rs), outside direct aggregate
selection. Extend [the selection driver](../src/mir6502/selection.rs)
so fixed evaluation has no route into search. Each proposal identifies
the edit, affected routines, dependencies, cost rule, required evidence
and deterministic priority. A selector may submit an edit or decline.
Only the owner can start another whole-program evaluation.

**10b. Arbitrate competing requests.** Preserve the current order of
decisions, including inline preferences and the order of pre-home
families. Record discovery separately from eligibility. An outer
selector that needs a finished reference to judge a batch cannot reserve
the slot merely by entering first. At each decision, settle locally
proved edits, discard illegal or dominated choices and identify the first
eligible request that still needs a complete comparison. Break otherwise
equal ties by typed ID. Combine edits only under an existing joint cost
rule or with independent proof of each obligation. An unrelated saving
cannot compensate for a failed local check.

**10c. Enforce the budget in a private policy.** Establish the reference,
freeze it, then admit at most one competing program. Reserve the slot
before work begins. An invalid, failed, equal or larger competitor still
consumes it. A layout-only competitor spends the slot even when it shares
the reference's core. Never create a new allowance inside a resume,
restoration, inline group, callee fallback or selector callback.

| Resource per converted output request | Hard limit to test |
|---|---:|
| Complete builds including the reference | 2 |
| Complete layout solves | 2, at most one per fixed program |
| Full encodings including byte comparisons and recovery | 2, normally 1 |
| Full emitter walks to size a program | 0 |

Count iterations inside a solve separately. A changed program or block
order starts a new solve. Reserve enough capacity to finish the reference.
If an optional comparison cannot fit, decline it before spending any of
its work. A production decision must give the same answer with tracing
disabled. An independent test observer checks actual work against charges.

**Exit check.** Exercise no competitor, an accepted competitor, rejection
followed by another request, and a layout-only edit followed by a core
request. Increase the site count and nesting depth. The bound must hold
in every case. Keep unconverted paths out of the reported coverage.

## 11. Decide local edits without building another program

**11a. Price a bounded region.** Return an exact delta, a conservative
interval or unknown for each required quantity. Track dependencies on
incoming processor state, effects, helper inventory, storage and control
flow. Stop at a proved matching boundary. If the region grows to the
whole program, refer the decision to the driver. Compare predictions with
actual old-path costs on the same input. A claimed bound that excludes
the actual value is a correctness failure.

For a strict size win require the candidate's maximum to beat the
reference's minimum. For non-growth allow equality. Preserve occupied
extent, per-routine limits, cumulative growth and
[goal-specific timing](../src/mir6502/goal.rs). An ambiguous comparison
can compete for the second slot. An unproved safety condition can never
authorize an edit.

**11b. Migrate the selectors.** Start with X forwarding. Then take each
pre-home family in [the driver's order](../src/mir6502/selection.rs),
including the [copy and scalar capture conflict](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#a-conflict-between-copy-forwarding-and-scalar-captures).
Preserve valid caller and callee facts when edits compose. Recheck a
dependent decision or reject the conflicting edit. Keep a legal reference
when proof depends on addresses that are still unknown.

**11c. Inline groups.** Keep the original census, eligibility, preferences,
deterministic ties and cumulative charges. Rank groups before expansion.
Admit locally certified groups together only when their obligations
remain independent. Submit any required full comparison through the
driver. A different group's gain cannot pay for an unproved path. Use
the [standalone group records](benchmarks/6502-inline-profitability/README.md)
to detect lost wins and changes between inline cost and final placement.

**Exit check.** Trace local acceptances, proved losses, unknowns, conflicts
and opportunities denied by the budget. Exercise changed descendants,
recursive calls, indirect targets, bypasses and the copy/capture conflict.
Verify that rejected local proposals do not invoke the global solver.

## 12. Coordinate homes and cleanup in one proposal

**12a. Plan reservations before expansion.** Build on
[placement consolidation](../src/mir6502/parameter_homes/consolidation.rs).
Use one inventory for fixed addresses, exposed objects, mandatory ABI
lanes, parameter and local homes, and scratch requirements. Preserve
whole word pairs, complete argument frames, captures and removed stores.
Resolve handoff, ABI-only and fixed-sharing conflicts before submitting a
proposal. Use deterministic choices and keep the conflict reason.

**12b. Validate after coloring.** Allocate eligible
[spills](../src/mir6502/parameter_homes/spills.rs) from the remaining
pool on this materialization. Reconstruct actual entry, helper and handler
facts. Check lifetimes and callees at each affected site. Preserve
checkpoint invalidation. An unknown write, volatile access, machine block
or pointer escape cannot acquire a narrower effect from the cost model.

**12c. Price the complete placement.** Use the reference's addresses
for discovery where required. Complete late rewrites and cleanup on the
proposed side. Recheck [physical relocation](../src/mir6502/parameter_homes/physical.rs)
against both layouts. Require unchanged routine inventory and a strict
packaged-size saving. Failure restores the reference, including its
original reservations and store removals. Never restart staged placement.

**Exit check.** Exercise a joint win, a leaf win lost by consolidation,
an equal or growing image, a recolored spill, a new machine alias and an
invalidated checkpoint. Retain the existing
[standalone rollback tests](../src/mir6502/parameter_homes.rs) for the
old policy. Add a new-policy test where a locally accepted edit survives
rejection of the only global competitor. Check the exact input, output,
memory, costs and selected trace snapshot.

## 13. Close the remaining routes into search

Convert each caller to submit its requirements before launching work.
Keep the old path as a differential control.

* **13a.** Charge [byte products](../src/mir6502/byte_products.rs)
  for the changed helper inventory and any required core resume. Include
  the guarded case that currently rebuilds from source.
* **13b.** Make [direct aggregate assignment](../src/mir6502/materialize/direct_aggregate.rs)
  share the output request's allowance. Preserve the affected path and
  storage proofs. A failed batch gets no automatic weaker retry.
* **13c.** Convert outlining, branch sharing and loop rotation one at a
  time. Distinguish branch relaxation within a fixed plan from edits to
  block order or control transfers. Recheck stack, reach, occupied extent
  and timing at final addresses.

**Exit check.** Construct a request in which an early alternative loses
and a later linked edit would win. Establish the missed win in a separate
control run on the identical reference. In the bounded run show the
declined opportunity, unchanged reference and absence of a third solve.
If the references differ, report the opportunity as unpriced. Also show
that a later edit can win if the early one was rejected locally. Check
every nested route with the independent observer.

## 14. Verify the complete transaction

Use the [trace tests](../tests/mir6502_phase_trace.rs) to check reporting,
final artifact identity and deterministic choices with filters, truncation,
disabled peepholes and disabled optimization families. Force failures at
each boundary. No rejected plan may leak a helper, reservation, proof,
cost charge, relocation, diagnostic or listing range into the winner.

Compare the independently observed totals with the bounds in slice 10
on each successful, rejected and recovery path. Include compile failures
and programs with no optional work. Explain every bypass. If a form needs
the old path, choose it before speculative evaluation and record why.
Keep its time and work in the end-to-end report. Do not claim the bound
for those runs.

## 15. Qualify and choose the defaults

Use the same inputs and compiler settings in three configurations.

| Build | Selection | Measurement | Comparison |
|---|---|---|---|
| A | Current bounded driver | Current emitter | Reproduce the reference |
| B | Same decisions as A | Resolved plans | A → B isolates the mechanism |
| C | Shared compilation budget | Same plans as B | B → C isolates policy, A → C shows the overall result |

Use the [paired timing procedure](benchmarks/6502-compiler-performance/README.md#reproduction).
Warm both release binaries, alternate order for three measured rounds and
repeat in reverse order for a spread above 5% of the minimum or a median
slowdown above 2%. Keep all samples. Run counters, traces and allocation
probes separately. For C, verify each timed output against C's own
independently qualified artifact. Keep A's artifact for comparison.

Publish one row per program and goal for full and practice Mr. Robot at
`$3000` and TN at `$2C00`, each at `-O2`, `-O3` and `-Os`. Include work
by reason, conversion coverage, time ranges, allocation and peak memory
figures, XEX length, occupied end, changed decisions and runtime cycles.
Report progress toward **3.0 s for full Mr. Robot and 0.8 s for TN** on
the M4 Pro at `-O2`. These are targets, not predicted savings.

Decide on B and C independently. Require exact agreement for B on
outputs and decisions, and a measured reduction in real work. For C,
require the measured work bounds on converted cases, equivalent behavior
and diagnostics, preserved proofs and compliance with each family's
[optimization rules](MIR6502_OPTIMIZATION_GOALS_DESIGN.md). Review every
size, memory and cycle regression individually. If C loses an important
optimization, retain the qualified policy while revisiting prioritization.
Publish the evidence and update the design status in a separate commit
before enabling any qualified change.

## Focused checks by slice

Only validate standalone output. Several targets below also contain
cartridge cases or select that runtime by default. Inspect each path.
Where needed, extract a runtime-parameterized helper, retain existing
cases for CI and run the standalone entry by exact name. Preserve binary
and ATASCII comparisons. For newline-sensitive host fixtures exercise
both LF and CRLF through the actual loader or instrumentation.

| Slices | Primary checks |
|---|---|
| 1–2 | Mismatched controls, counter accounting, [trace isolation](../tests/mir6502_phase_trace.rs) and [layout census](../tests/mir6502_layout_census.rs) |
| 3–6 | Emitter and relocation unit cases, branch limits, X forwarding integration and VM, two origins |
| 7–9 | [Late cleanup](../tests/mir6502_late_cleanup.rs), [call ABI](../tests/mir6502_call_abi.rs), [inline VM](../tools/vm-runtime-tests/tests/inline_scalar.rs), selected artifact and rollback |
| 10–12 | Driver and checkpoint tests, [parameter homes](../tests/mir6502_parameter_homes.rs), [cross-call VM](../tools/vm-runtime-tests/tests/cross_call_homes.rs), [home invalidation](../tests/mir6502_home_value_invalidation.rs) |
| 13–14 | Product and direct aggregate selectors, [branch sharing](../tools/vm-runtime-tests/tests/branch_sharing.rs), [linked loop layout](../tests/mir6502_loop_layout.rs), failed and skipped alternatives |
| 15 | All nine standalone comparisons, [Mr. Robot VM](../tools/vm-runtime-tests/tests/mr_robot.rs) including `practice_frame_cost`, and [TN dispatch](../tools/vm-runtime-tests/tests/tn_dispatch.rs) including `standalone_tn_toggles_tags_updates_panel_counts_and_copies_files` |

Use the two development cases from slice 1 for intermediate measurements.
Broaden to the affected MIR6502 standalone suite for substantial emission
changes and final qualification. For goal-specific cycle measurements,
factor out standalone runs from the TN directory, panel and copy harness
and supply each qualified image to the same workload. Record which game
variant each frame measurement covers. Keep the existing size and frame
limits in force.
