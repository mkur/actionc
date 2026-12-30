# MIR6502 whole-program planning implementation plan

30 December 2026 · Experimental implementation · Modern Atari 6502 · Standalone only
· [Design](MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md)
· [Standalone controls](benchmarks/6502-selection-and-layout/README.md#standalone-qualification)
· [Results](benchmarks/6502-whole-program-planning/README.md)

**Decision after qualification.** Retain B. The two ranked policies
used one encoding and two complete selections and solves for each of
the nine workloads. Placement priority passed the workload checks,
but TN missed its time target and generated slower directory code.
Goal ranking exceeded practice size and draw limits twice. The
[one-build case](../src/mir6502/selection/transaction_tests.rs) covers
one live register parameter plus local forwarding. Broader one-build
coverage, comparable path costs and the [remaining proof gaps](MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md#implementation-and-default-decision)
remain open. The numbered slices below describe the experiment and
its acceptance criteria.

**First measure what we recover by saving the second build for placement.**
Use the existing allocator for that experiment. Then change how calls and
homes are planned, move independent decisions into routine selection and
compare the remaining uses of a second build. Keep each effect measurable.

| Milestone | Slices | Evidence to advance |
|---|---|---|
| 1. Separate discovery from admission | 1–4 | Observe the default without changing it. Measure the effect of scheduling alone on full Mr. Robot and TN. |
| 2. Plan calls and homes together | 5–8 | Produce one verified placement from a common input, including a conflict the existing inventory cannot combine. |
| 3. Decide late rewrites locally | 9–12 | Preserve independent wins outside the current suffix pilot with no extra complete solve. |
| 4. Settle earlier choices | 13–15 | Recheck dependent calls, captures and homes after local choices. Demonstrate a complete one-build case. |
| 5. Choose the optional comparison | 16–18 | All producers share one decision. Measure placement priority against goal-based ranking. |
| 6. Qualify the policy | 19–20 | Publish standalone work, quality and timing evidence and decide the default separately. |

Commit each numbered slice separately. Where a slice migrates several
selectors, split it into one tested commit per conversion. Keep
the current default throughout development. No public options, ABI changes,
SemIR or NIR changes, or other backends are in scope.

## Controls and limits

Use separate release builds with identical source inputs, dependencies,
origins and goals. These labels identify experiments in the results.
Preserve the existing build-time controls in [request setup](../src/mir6502/trace.rs).
Use private settings for the experiments and record the resolved policy
in each manifest. Assert planned measurement is active for each build.
An unrecognized selection value currently selects the ordinary writer.
A trace option must never select a policy.

| Build | Change from its control | Compare with |
|---|---|---|
| B | Qualified planned measurement and established search, selection unset | [Published default](benchmarks/6502-selection-and-layout/README.md#default-build-check) |
| C | Existing private `ACTIONC_MIR6502_SELECTION=budget` policy | Published C, including its known failures |
| Observe | B with read-only planning and comparison records | B |
| Reserve | C with the comparison reserved for existing placement | C |
| Joint | Reserve with a fresh combined assignment | Reserve |
| Local | Joint with independently verified local decisions | Joint and the preceding conversion |
| Priority | Local with all remaining proposals eligible, placement preferred | Local |
| Goal | Same candidates as Priority, ordered by optimization goal alone | Priority |

Compare every potential default directly with B. Preserve the controls
as recorded revisions and build settings so intermediate variants need
no permanent branches in the compiler.

For Reserve and later policies, one output request may use **at most
two core materializations, two complete form selections, two complete
layout solves and two encodings**. Aim for one of each. A second encoding
requires a comparison that consumes patched bytes. Allow zero full
emitter walks for sizing. Count failed attempts at entry. A layout-only
edit spends the same comparison as a new core. Count internal relaxation
iterations separately. No selector may restart search after a rejection.

## Milestone 1. Separate discovery from admission

### 1. Reproduce the controls and make the measurements reusable

Start with full Mr. Robot at `$3000` and TN at `$2C00`, both at `-O2`.
Use the [benchmark setup](benchmarks/6502-compiler-performance/README.md#reproduction)
with Python 3.12 and the generated game inputs, followed by the
[capture and work audit](benchmarks/6502-selection-and-layout/README.md#reproduction).
Retain the input manifest, binary, diagnostics, listing, maps, relocations,
ordered decisions, proof results, work by caller and VM log for each case.

| Control | Core builds B / C | Solves B / C | XEX bytes B / C | Exclusive end B / C |
|---|---:|---:|---:|---:|
| Full game | 10 / 2 | 44 / 2 | 25,170 / 27,186 | `$93AE` / `$9B8E` |
| TN | 3 / 2 | 24 / 2 | 9,182 / 9,917 | `$5AB2` / `$5D91` |

Add a report under `docs/benchmarks/6502-whole-program-planning/`.
Reuse [capture and comparison](benchmarks/6502-selection-and-layout/compare.py)
and [work accounting](benchmarks/6502-selection-and-layout/work.py).
The [previous report](benchmarks/6502-selection-and-layout/qualify.py)
assumes a fixed set of builds and specific failure messages. Accept named
pairs, record any VM failure with its log and keep missing evidence distinct
from a measured zero. Test a mismatched input, a failed VM, a truncated
journal and a valid one-build result. Preserve the published tables.

### 2. Observe decisions where the work starts

Extend [proposal records](../src/mir6502/selection/transaction.rs) with
typed sites, entering choice, dependencies, conflicts, cost rule and the
reason a complete comparison might be needed. Observe actual candidates
as B encounters them. Record estimates before seeing the outcome. Keep
the decision data separate from bounded diagnostic events.

Count summary visits, changed regions, routine expansions and selected
forms alongside the existing core, solve, encode and replay counters.
Reconcile them with an independent test observer at the work sites.
Check Observe against B with tracing enabled, disabled and truncated.
Compare the ordered decisions and proofs in complete traces, keeping
observer records separate. Require identical diagnostics and artifacts
under every trace setting.
Report observer overhead separately.

### 3. Give the driver sole authority to spend the comparison

In the experimental path, split discovery, registration, reservation
and evaluation. Retain the verified input and a typed description of
each unresolved edit. Give [the driver](../src/mir6502/selection.rs)
one request owner spanning [output generation](../src/mir6502/mod.rs),
including the outer aggregate selector. Registration must never call
materialization or layout. Share the entering program across proposals
and construct only the selected alternative.

Today `Driver::bounded` freezes the initial core before inline selection.
[`link`](../src/mir6502/emit/plan/linked.rs) can admit an edit on a
cache miss. Separate having a usable layout from permission to compete.
Require a reservation for the specific edit and entering state before a
second complete evaluation. A mismatched cache lookup cannot grant it.
First reproduce C's order through this boundary. Verify its winners,
denials and work counts before changing priority.

### 4. Run the placement reservation experiment

In Reserve, defer competing inline, family, cleanup and linked edits.
Keep existing independently justified choices. At the normal placement
boundary call the existing [inventory](../src/mir6502/parameter_homes/consolidation.rs)
once with the reference's own checkpoint and map. Admit its one eligible
proposal through the ordinary [placement checks](../src/mir6502/parameter_homes.rs).
If there is none, leave the allowance unused. Record why. This deliberately
narrow experiment avoids adding a new fallback order.

**Exit check.** Report C and Reserve side by side for both controls.
Identify the first changed decision, proposed bindings, actual XEX and
extent deltas, lost earlier wins, frame or directory cycles and work.
Record whether the game reaches the first sample. Never infer a saving
from B's earlier 257-byte and 693-byte wins. A quality loss here is useful
evidence. A stale proof, incorrect attribution or excess work blocks
the next policy experiment.

## Milestone 2. Plan calls and homes together

### 5. Build the call graph and track dependencies

Compute direct edges, reverse users and callee-first strongly connected
components from verified MIR before home assignment. Reuse the
[leaf census](../src/mir6502/analysis/leaf_routines.rs),
[pre-home analyses](../src/mir6502/analysis/prehome.rs) and
[callee contracts](../src/mir6502/analysis/known_callees.rs).
Start with the argument lanes, effects, live-across-call values, fixed
observations and helper uses needed by placement.

Bind a site to its routine version and the facts actually consulted.
Invalidate users when a binding, callee, helper or backing object changes.
Check the result against full recomputation on a diamond, a recursive
component, an indirect call and a removed last caller. Unknown effects,
interrupts, pointer writes and opaque machine blocks remain conservative.

### 6. Collect one inventory before assigning optional homes

Extract requests from leaf placement, [handoffs](../src/mir6502/parameter_homes/handoff.rs)
and [cross-call placement](../src/mir6502/parameter_homes/cross_call.rs)
without installing bindings. Record owners, lane widths, captures,
lifetimes, clobbers and conflicting reservations. Keep the retained input
for storage identity and the expanded caller for actual call sites.
Reserve source, ABI, runtime and machine requirements first.

Replay the current inventory in observation mode. Explain every omitted
or incompatible request, including different captures at the same address.
Check a terminal word handoff, the same word live after a call, a reserved
byte splitting a pair and an exposed address. Preserve existing feature
gates for ABI-only captures, fixed sharing and unused cells.

### 7. Construct a fresh joint assignment

Start Joint with disjoint leaf and cross-call requests. Then resolve
conflicts using concrete loads, stores, transfers, addressing widths and
displaced spill costs. Prefer the existing binding on ties, then stable
IDs. Apply whole-frame and word constraints atomically. Recompute the
affected captures and descendant reservations after each choice.

Construct one proposal from the common input. Never merge independently
colored frames or assume an intermediate leaf layout. Omit a binding if
its proof requires such a layout. Test exact coverage, differing leaf
bindings, a retained disjoint win and a rejected conflicting handoff.
Record which alternative lost and why.

### 8. Verify the assignment on its actual program

Use [the placement resume](../src/mir6502/preparation.rs) once.
Rediscover [spills](../src/mir6502/parameter_homes/spills.rs) after
coloring. Rebuild callee facts, check all dependent callers and verify
lifetimes. Resolve old and new observations against their respective
maps. Replay [relocation](../src/mir6502/parameter_homes/physical.rs)
and [prior rewrites](../src/mir6502/late_cleanup/preservation.rs).
Require the same routine inventory and a strict packaged saving.

**Exit check.** Compare Reserve and Joint at identical priority. Cover a
joint win, a case where an unmeasured leaf choice would have won more,
a changed descendant, a recolored spill and exact rollback on equal,
larger or invalid output. Check that rollback restores reservations,
charges, proof history, diagnostics and the selected artifact without
retrying a subset.

## Milestone 3. Decide late rewrites locally

### 9. Verify regional costs against complete measurements

Generalize [suffix pricing](../src/mir6502/emit/plan/linked.rs) first
in Observe. Start with one interior single-block routine, unchanged
frame and helpers, and fixed-width external uses. Compare both sequences
from the same incoming processor state. Track the changed ranges and
the first matching register, flag, memory and control-flow boundary.

Index transfers crossing the change, users of moved addresses and
dependencies on deferred storage. Include width changes, padding,
occupied end, packaging and relevant page penalties. Return exact,
bounded or unknown for each cost. Check every answer against B's
complete measurements at the same entering state. Where B lacks a
matching trial, use a separate test evaluation. Never borrow the cost
of a similar edit on a different program.

**Exit check.** Exercise changed flags, forward and backward branch
limits, a page crossing, a moved machine block and a deferred address
crossing the zero-page boundary. An incorrect exact answer or a bound
excluding the measured value blocks that conversion. Count unknowns
and report which dependency prevented a decision.

### 10. Commit a local X forwarding decision

Use [X forwarding](../src/mir6502/materialize/argument_staging/x_forwarding.rs)
as the first Local conversion. Reuse unchanged forms and update affected
blocks, offsets, fixups, physical ranges and proof inputs together.
Replace the selected state only after the actual call, register, exit,
per-routine and strict image checks succeed. A rejected patch must leave
the entering plan intact and the global comparison available.

Distinguish the first solved layout from the reference that will enter
global comparison. A verified local update can advance that reference
without another complete solve. Never reuse an earlier checkpoint after
an untracked change. If the affected region cannot be closed, defer the
edit before starting whole-program work.

Reproduce the [−2, zero and +1 byte cases](benchmarks/6502-selection-and-layout/README.md#first-planned-measurement)
and add a winning interior routine. Verify unchanged surrounding code,
ordered accesses and checked writer output at two origins. Require one
complete solve for a local-only win and for a local-only loss.

### 11. Convert independent late families

Use [work by caller](benchmarks/6502-selection-and-layout/by-caller.csv)
to start with record bases, register copies, pointer retention and load
sharing. Convert one family per commit. Preserve the existing order and
each family's proof obligations. Classify every remaining
[late family](../src/mir6502/late_cleanup/preservation.rs) explicitly as
local, deferred for comparison or ineligible with a reason.

Merge overlapping analysis regions. Recheck earlier witnesses when a
later proposal changes a callee, home or physical observation. Exercise
two independent wins, a conflicting second edit and an accepted edit
followed by failed placement. Compare both the selected MIR and the
final writer against a separately measured version of the same choices.

### 12. Run cleanup after the final consumer

Move eligible [private-store cleanup](../src/mir6502/late_cleanup/mod.rs)
onto the same evidence. Distinguish a removed access from a remaining
semantic read that generates zero bytes. Keep storage reserved unless
separate pruning checks authorize removal. Require exact whole-image
profitability and replay for each applicable cleanup transaction.

**Exit check.** For Joint versus Local, attribute removed solves to
specific selectors, including work inside placement. Count regional
operations visited, copied program bytes and peak memory. A repeated
full selection assembled from small visits counts as a complete pass.
Show a real saving outside the original trailing-routine pilot before
extending this mechanism to earlier choices.

## Milestone 4. Settle earlier choices

### 13. Evaluate pre-home groups without entering the full core

Separate a family's discovery and edits from its continuation. Start
with [captured comparisons](../src/mir6502/materialize/captured_comparisons.rs)
on a single caller. Expand the affected routines under identical entry
requirements. Include frame, helper and coloring effects. If a changed
requirement escapes the region, defer the group. No speculative execution
of the entire [materializer](../src/mir6502/materialize.rs) is permitted.

Apply the same contract to motion, comparison loops, call predicates,
indexed addresses, copy forwarding and scalar captures in separate
conversions. Preserve [the copy and scalar conflict](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#a-conflict-between-copy-forwarding-and-scalar-captures).
Test a named read removed by forwarding, disjoint edits that both win
and a helper whose final reference disappears exactly once.

### 14. Decide inline groups before assigning optional homes

Use [existing groups and eligibility](../src/mir6502/materialize/inlining.rs).
Rank by saved transport, duplicated forms, pressure, helper use and
whether a body remains reachable. Keep requested groups first. Use
the [path evaluator](../src/mir6502/materialize/inlining_cost.rs) to
check each affected path, bypass, exit and helper sequence. Preserve
[growth limits and timing rules](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#scalar-leaf-inlining).

Commit only groups whose proofs hold for the remaining binding choices.
Update caller summaries, edges, use counts, cumulative charges and home
requests before planning the next group. Retain the call and its legal
frame on uncertainty. Check two callers sharing a callee, removal of
the last call, a changed bypass, recursion and a later placement that
would invalidate inline timing.

### 15. Prove a one-build placement case

Begin with a private scalar home in a leaf with fixed external uses.
Require unchanged bindings and forms outside the affected region,
exact packaged delta, identical routine inventory and all entering and
replacement physical proofs. Validate both sides against independently
finalized images in the test harness before enabling the shortcut. Add a
counterexample where a moved address invalidates an earlier observation.

**Exit check.** Demonstrate a legal local rewrite plus placement using
one core, one form pass, one solve and one encoding. When evidence is
insufficient, keep placement eligible for the global comparison. Report
the uncovered condition explicitly. Retain the two-image rule wherever
the shortcut has yet to qualify.

## Milestone 5. Choose the optional comparison

### 16. Register every remaining producer

Collect unresolved core and late groups, placement,
[byte products](../src/mir6502/byte_products.rs) and
[direct aggregates](../src/mir6502/materialize/direct_aggregate.rs).
Register [outlining](../src/mir6502/outline.rs),
[branch sharing](../src/mir6502/branch_sharing.rs) and
[rotation](../src/mir6502/loop_layout.rs) against their required linked
input. Preserve patched-byte checks. Register the need for bytes during
discovery and defer encoding until a chosen comparison requires it.
Retain and charge that encoding. Do not construct speculative intermediate
images to discover a later proposal.

Freeze the verified reference after local decisions. Refresh or discard
stale requests. Keep only the reference and the winning request's
complete alternative live. Verify that every enabled family either
registers, settles locally or supplies a reason for declining.

### 17. Compare priority rules on the same candidates

Run Priority and Goal from identical reference states. Require identical
candidate inventories and estimates before sorting. Apply the
[two priority rules](MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md#when-to-use-the-second-build)
with stable family and site ordering for ties. Keep uncertainty distinct
from a proved loss. Estimates rank requests. The chosen family still
applies its own acceptance rule against the frozen reference.

Test a small early inline win competing with a later placement, an
incomparable speed estimate, a size tie, a linked edit requiring only
another solve and an empty inventory. Record the first difference and
the opportunity forgone. Never add unrelated savings to satisfy a
strict family comparison.

### 18. Verify failure and recovery across the whole request

Inject rejection after reservation, allocation, relocation, replay and
encoding. Recheck the retained reference's input, charges, reservations,
map, listing, proof history, diagnostics and bytes. A rejected competitor
consumes the allowance. Required errors and writer disagreement must
remain visible. Repeat representative checks with tracing off and a
truncated journal. Select any unsupported fallback before entering the
new path and report its work separately.

**Exit check.** Cross-check actual work against reservations. Verify
that a resumed placement cannot restart inline selection, a helper
change cannot start a second placement and a rejected rotation cannot
trigger another solve. Keep the two-build ceiling even if neither
priority policy meets the quality goals.

## Milestone 6. Qualify the policy

### 19. Publish paired measurements and runtime results

Use the [standalone reproduction procedure](benchmarks/6502-selection-and-layout/README.md#reproduction)
for full and practice Mr. Robot and TN at `-O2`, `-O3` and `-Os`.
Keep origins and inputs fixed. Verify the VM runs each policy's own
captured XEX. Preserve failures and omit cycle claims for unreached
workloads. Compare the candidate policies with each other and B.

| Evidence | Required report |
|---|---|
| Correctness | Diagnostics, ABI and proofs, relocation and writer checks, VM state and pixels, stack and observable accesses |
| Image and runtime | XEX, occupied end, game initialization and frame limits, directory, panel and copy cycles, first changed decision behind each regression |
| Work | Local visits and full passes, builds, solves, iterations, encodings, replays, rejected requests, fallback coverage and fraction needing a second build |
| Host cost | Untraced paired release timings, allocation requests and bytes, peak live memory and RSS. Run allocation instrumentation separately. |

Keep the [paired timing procedure](benchmarks/6502-compiler-performance/README.md#reproduction)
and the M4 Pro `-O2` targets of **3.0 s for full Mr. Robot** and
**0.8 s for TN**. Enforce the game's work-font boundary in qualification
only. Retain practice size and frame checks. Explain each regression
against B independently of the aggregate timing.

### 20. Decide the default in a separate commit

Keep B if behavior, diagnostics, safety, work limits or workload gates
fail, timing goals are missed or a quality regression remains unresolved.
Document the first blocking decision and the missing evidence. If every
substantial input needs two builds, report the one-build objective as
open. Do not increase the allowance to qualify a policy.

If a policy qualifies, record the decision before enabling it. Build
with private controls unset and compare all nine cases with the chosen
experimental build, including ordered decisions, proofs, artifacts and
actual work. Update the design status and documentation index.

## Focused checks during implementation

Use filtered standalone cases only. Some targets also exercise other
runtimes. Add a standalone case when a mixed test cannot be isolated.
Run the relevant checks for each change and reserve the full matrix for
qualification. Normalize host fixture text where needed and check both
LF and CRLF through changed parsing paths. Preserve binary fixtures.

| Slices | Starting points |
|---|---|
| 1–4 | Report tests, [transaction tests](../src/mir6502/selection/transaction_tests.rs), [trace isolation](../tests/mir6502_phase_trace.rs) and the two `-O2` controls |
| 5–8 | [Placement coverage](../src/mir6502/parameter_homes/consolidation.rs), [home invalidation](../tests/mir6502_home_value_invalidation.rs), [cross-call VM](../tools/vm-runtime-tests/tests/cross_call_homes.rs) |
| 9–12 | [Form tests](../src/mir6502/emit/plan/tests.rs), [X forwarding VM](../tools/vm-runtime-tests/tests/argument_x_forwarding.rs), the converted family's own tests and [cleanup](../tests/mir6502_late_cleanup.rs) |
| 13–15 | [Driver conflicts](../src/mir6502/selection.rs), [capture VM](../tools/vm-runtime-tests/tests/scalar_captures.rs), [inline VM](../tools/vm-runtime-tests/tests/inline_scalar.rs), [parameter homes](../tests/mir6502_parameter_homes.rs) |
| 16–18 | Transaction fault injection, product and aggregate unit cases, [branch sharing VM](../tools/vm-runtime-tests/tests/branch_sharing.rs) and [loop layout](../tests/mir6502_loop_layout.rs) |
| 19–20 | [Full game and practice](../tools/vm-runtime-tests/tests/mr_robot.rs) and [TN dispatch](../tools/vm-runtime-tests/tests/tn_dispatch.rs) using the exact standalone capture tests |
