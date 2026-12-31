# MIR6502 procedure compilation implementation plan

30 December 2026 · Experimental · Modern Atari 6502 · Standalone only
· [Design](MIR6502_PROCEDURE_COMPILATION_DESIGN.md)
· [Standalone results](benchmarks/6502-procedure-compilation/README.md)
· [Previous qualification](benchmarks/6502-whole-program-planning/README.md)

**First compile the same choices more cheaply. Then change when the
compiler makes those choices.** The first useful result is a change to
one caller that leaves its unchanged callees compiled, produces the
same checked image as fresh compilation and takes no extra complete
layout solve.

| Milestone | Slices | Evidence to advance |
|---|---|---|
| 1. Establish controls | 1–3 | Reproduce the controls, replay fixed choices and account for productive and discarded work. |
| 2. Compile against an interface | 4–6 | Track completeness per effect and rebuild precisely the consumers of a changed fact. |
| 3. Retain procedures through layout | 7–10 | Reproduce identical artifacts and roll back a local failure while retaining independent edits. |
| 4. Plan calls and captures | 11–14 | Plan without a reference build, price TN comparisons independently and retain inline evidence across placement. |
| 5. Reserve storage and bind optional homes | 15–18 | Choose homes using symbolic forms and call-path demand. Compose the choices and recover within budget. |
| 6. Measure policy separately | 19–21 | Calibrate operation costs, compare policies and isolate the effect of register reuse across blocks. |
| 7. Qualify and decide | 22–24 | Demonstrate one build on both substantial programs, publish all nine results and decide the default separately. |

Commit each numbered slice after its focused checks. Split family
conversions into separate tested commits. Keep the existing default
throughout development. Limit changes to standalone MIR6502, its tests
and measurement tools. Preserve the ABI, runtime conventions, public
options and upstream IR contracts. Use typed IDs within one request.
No persistent cache or source-level separate compilation is required.

The milestones describe development order. In the [finished pipeline](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#order-of-decisions),
plan calls and reserve storage before symbolic procedure compilation.
Bind optional homes before branch relaxation and final layout. Use fixed
bindings in milestones 2–4 to establish parity before changing placement.

## Implementation status

The [standalone experiment](benchmarks/6502-procedure-compilation/README.md)
reached the default decision with several design requirements still
open. The numbered slices below retain their original acceptance criteria.

| Milestone | Implemented and checked | Remaining evidence or work |
|---|---|---|
| 1. Controls | Reproduced B and Priority. Replayed typed inputs on both `-O2` controls. Tracked repeated visits and surviving edits. | Exercise arbitrary B choices across all families. Measure full copying costs and costs of superseded edits. |
| 2. Interfaces | Separated body and contract changes. Reused matching local expansions including callees of edited callers. | Certify effects on selected instructions and use complete dependencies to avoid repeated interprocedural checks. |
| 3. Layout | Shared selected blocks, tracked incoming state, checked regional links against fresh selection and exercised rollback. | Replace whole-program MIR copies and repeated image scans. Prove when a cleanup scan can be skipped. |
| 4. Calls | Collected the call graph before lowering, updated copies and uses, selected TN captures individually and replayed inline paths. | Settle choices before the ordinary reference build and prove timing through more binding changes. The game still has an unresolved inline path. |
| 5. Homes | Separated reservations, estimated peak demand and lane costs, staged a verified assignment and exercised failure recovery. | Keep optional operands symbolic through placement. Resolve incomplete pressure and cost facts. Global comparisons without a reserved recovery path remain disabled. |
| 6. Policies | Calibrated 582 pairs, separated workload semantics from quality checks and measured constant Y in the VM. | Resolve the two quality losses. Only 118 pairs had comparable costs. The Y experiment made no compiler change. |
| 7. Qualification | Both policies used one complete build on all nine cases. Reproduced B and retained the failures. | Neither policy qualifies for the default. |

## Comparisons and limits

These are report labels. Record the revision, effective build settings,
input manifest and compiler hashes for each. Use the existing private
[request setup](../src/mir6502/trace.rs). Check the resolved policy
and planned measurement in the manifest. Tracing cannot select a policy.

| Label | Question | Control |
|---|---|---|
| B | What does the established search produce? | Selection unset, checked against the [published control](benchmarks/6502-whole-program-planning/builds.csv) |
| Priority | What does placement first recover within two builds? | Existing private `priority` build |
| Fixed | Can independently compiled procedures reproduce a specified set of decisions? | Fresh complete compilation of those exact decisions |
| Strict | Can the new order settle choices under the existing [profitability rules](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#profitability-policies)? | B for quality, Priority for work and the previous slice for attribution |
| Estimated | What changes when estimates determine the initial plan? | Strict at the same revision, plus B for qualification |

Fixed is a test harness. Never call the control inside a timed compiler
request. Run the new path only on inputs it covers. Classify unsupported
requests before entering it and report any use of B separately.

Keep the [request transaction](../src/mir6502/selection/transaction.rs)
across the entire output request, including direct aggregates. Aim for
one core materialization, complete form selection, complete layout solve
and encoding. Allow at most two of each, with a second encoding only
for a comparison requiring patched bytes. Allow zero emitter sizing
walks. Charge attempts on entry, including failures. Count relaxation
iterations separately. A full pass assembled from smaller visits still
consumes a complete pass. These limits apply to the experimental path.
Measure B's actual work independently.

## Milestone 1. Establish controls

### 1. Reproduce B and Priority and profile the remaining work

Follow the [standalone reproduction procedure](benchmarks/6502-whole-program-planning/README.md#reproduction).
Start with full Mr. Robot at `$3000` and TN at `$2C00`, both at `-O2`.
Use fresh labels and locked release builds. Preserve the old reports.

| Previous result, B / Priority | Core builds | Complete solves | XEX bytes | VM cycles |
|---|---:|---:|---:|---|
| Full game | 10 / 2 | 44 / 2 | 25,170 / 25,218 | Play 3,652 / 3,669 and draw 9,192 / 9,206 |
| TN | 3 / 2 | 24 / 2 | 9,182 / 9,308 | Directory 638,758 / 668,640 |

Reconcile inputs, decisions, diagnostics, hashes and VM results before
using the controls. Attribute time separately to planning, expansion,
callee analysis, form selection, relinking, verification, proof replay
and writing. Avoid double charging nested work. Measure allocations
separately from untraced timing. The previous counts of MIR copies are
lower bounds. Establish their share of cost before optimizing copying.

### 2. Build the fixed-choice comparison harness

At the [selection](../src/mir6502/selection.rs) and
[preparation](../src/mir6502/preparation.rs) boundaries, retain typed
edit inputs, group order, entering revisions, bindings, reservations,
helper choices, origin and settings in a test-only request. Start with
an unchanged program and a single forwarding edit. Extend the harness
as each family enters scope. First replay through two fresh invocations
of the existing compiler and inject a discrepancy to test detection.
Substitute the new procedure path on one side as it becomes available.

Give two independent runs the same decisions. Recompute lowering,
forms, proofs and relocation in each. Never feed one run the other's
selected code, summaries, offsets or verdicts. Compare verified MIR,
ordered observations and decisions, diagnostics, proof outcomes,
bytes, map, listing and relocations. Report the first difference.
Reject a stale site, missing binding and wrong origin. A truncated
journal must never supply executable choices.

### 3. Account for work and reserve recovery

Instrument actual entry to compilation, selection, layout and encoding.
Count unique routine versions, recompilations by reason, summaries
visited, operations selected, copied bytes, fixups, relinks, proofs
and fallback requests. Compare counters with a test observer at those
sites. Record unsupported cases and the first unmet dependency. Track
the set of procedures covered by each evaluation alongside total visits.
Test a split pass that covers every routine and repeated edits to a
single routine. Account for both without conflating them.

Add [pass productivity](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#measure-optimizer-productivity)
to the observer. Track visits with no change, proposals, rejections,
accepted edits later undone or superseded, and edits retained by the
winner. Use typed site and revision identities to connect an edit to
invalidations and reselections. Attribute unchanged and discarded work
in a separate profiling run. Test a no-op scan, a rejected proposal,
a local win lost on rollback and a surviving edit. Preserve counts even
when rollback discards the candidate's diagnostics.

Exercise [transaction tests](../src/mir6502/selection/transaction_tests.rs)
with tracing disabled, complete and truncated. Require identical output
and work. Reserve the optional evaluation for recovery whenever a
tentative decision may need a full rebuild. Reject a second reservation,
an unreserved solve and a full pass disguised as separate routine visits.

## Milestone 2. Compile against an interface

### 4. Publish conservative interfaces and certify effects

Build a request-local table keyed by routine ID with separate body and
interface revisions. Project the [existing call facts](MIR6502_CALL_FACT_CONTRACT_DESIGN.md)
and [known-callee summaries](../src/mir6502/analysis/known_callees.rs).
Separate canonical arguments, extra machine entry requirements, result
definitions, register and flag guarantees, stack behavior, memory effects
and resource requirements. Record phase, bindings, provenance and
[completeness per effect](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#certify-each-effect-separately).
Separate possible clobbers, preserved values and definite definitions.

Start in observation mode. Compute conservative facts before lowering
and check promises against the existing post-materialization results.
Cover a global read sharing an ABI address, an additional entry flag,
an opaque call, recursion and a result defined on only one return path.
Test a callee that preserves X but has unknown memory effects, then
an incomplete register analysis with no observed writes. Only the first
may justify retaining X. Keep both memory barriers.

### 5. Track dependencies and invalidate consumers

Extend the [call graph](../src/mir6502/selection/graph.rs) with reverse
users of interfaces, copied bodies, bindings, helper membership, address
classes and timing. Begin with equality of the complete relevant
contract. Narrow a dependency only when the query records exactly what
it used. Coalesce invalidations and propagate weakened guarantees through
callers. Solve recursive components conservatively. Require each
optimization to declare its reads and which facts it preserves or
invalidates, including values and live flags at block boundaries.
Invalidate the affected analyses conservatively for an unclassified edit.

Compare incremental facts with independent recomputation on a diamond,
a recursive pair and an indirect call. Change a callee body while its
contract holds. Check that the invalidation set excludes callers that
only use the stable interface and includes callers that copied its body.
Then widen the callee's write set and invalidate the caller relying on
preservation. Remove a dependency record and require reuse to fail closed.
Change one incoming register value at a join and one live flag on a
back edge. Compare invalidations with fresh dataflow in both cases.

### 6. Extract the procedure compiler

Extract the per-routine loop in [expand_routines](../src/mir6502/materialize.rs)
from prefix lowering through temp and spill assignment and post-home
cleanup. Supply read-only settings, layout facts, private inputs,
reservations and callee interfaces. Return a verified body, actual
resource uses, helper requests, dependencies and ordered reporting.
Keep changes to shared inventories in the driver.

Start with a leaf, then a direct caller. Retain the current
[callee checks](../src/mir6502/materialize/callee_scope.rs) over the
assembled program as an independent guard while moving supported
queries to the interface. Check fresh and resumed inputs. Verify that
a caller edit does not expand an unchanged callee or clone the full
program. A broken promise must invalidate its consumers before use.

## Milestone 3. Retain procedures through layout

### 7. Select symbolic forms and finalize one procedure

Retain [selected bodies](../src/mir6502/emit/plan/linked.rs) with their
owner, prologue, local block order, symbolic fixups, relative operation
ranges, transfers and proof inputs. Make incoming selector state explicit,
including indirect-call labels and scaled addressing. Preserve tail calls,
fallthrough and redirects. Give eligible operands typed storage IDs and
legal forms with width, effects, required registers and scratch. Bind
the supplied choice directly. With one fixed choice this must select
each operation once. Use the [branch solver](../src/mir6502/emit/plan/branch.rs)
after widths are known.

Check slice 4's promises against the selected instructions, including
argument transfers, prologues, every exit, nested calls, machine blocks
and implicit helpers. Inject a helper that clobbers a promised register
and a restore missing on one exit. In both tests reject the broken
guarantee and invalidate any decisions that relied on it.

Check forward and backward limits, self-shortening, flag-dependent
omissions and a routine shifted across a page. Compare at two origins.
A uniform move preserves local displacements. Recheck page-sensitive
costs wherever the selector requires them.

### 8. Link shared procedure versions

Replace whole-program copies in the experimental
[regional evaluator](../src/mir6502/selection/region.rs) with shared
procedure versions and replacements keyed by ID. Assign final code,
data and helper addresses in the driver. Index external references and
users of deferred data. Patch a moved target without selecting the
caller again when all consumed assumptions hold.

Revisit users of a changed addressing width. Resolve machine expressions
at the final PC. Replay physical observations against the appropriate
old and new maps. Test a deferred object crossing zero page, a moved
machine block, an equal-width alias change, a bad fixup and an occupied
extent overflow. Require agreement with independent emission.

### 9. Measure and roll back one local edit

Use [X forwarding](../src/mir6502/materialize/argument_staging/x_forwarding.rs)
in an interior procedure. Select both sequences through the first
matching register, flag, memory and control-flow boundary. Include the
effects of moved addresses. Preserve the original proofs and strict
image rule. Return exact, bounded or unknown evidence explicitly.

Stage a [local replacement](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#recover-a-local-edit-within-its-procedure)
against shared entering blocks. Record changed forms, fixups, entry
facts, costs, proofs and diagnostics together. Stop propagation when
all consulted facts agree. Reuse unchanged blocks and discard only
the staged changes on failure. Escalate an unbounded dependency to the
driver or decline the edit before requesting any global work.

Reproduce the [−2, zero and +1 byte cases](benchmarks/6502-selection-and-layout/README.md#first-planned-measurement).
Only the first may win. Assert one complete solve, no unrelated
procedure selection and an unspent comparison in all three cases.
Force a failed proof after a successful independent edit in the same
routine. Require the first edit to survive and unchanged blocks to see
zero reselections. Compare with fresh compilation of the surviving choice.

### 10. Extend local measurement and verify parity

Convert record bases, register copies, pointer and word loads,
argument staging and the remaining supported late families individually.
Preserve [prior decisions](../src/mir6502/late_cleanup/preservation.rs)
and run [private-store cleanup](../src/mir6502/late_cleanup/mod.rs)
after the last consumer. Record unsupported storage, helper and range
dependencies explicitly. Retain the old checks for those cases.

Use declared invalidations to schedule bounded follow-up work. Skip a
scan only when all its inputs are known unchanged. Compare against
unconditional scheduling under Fixed, including a change exposed by
an earlier cleanup and a pass with incomplete dependencies. Reconcile
the actual visits and retained edits with slice 3's counters.

**Exit check.** Run Fixed on the selected inputs of both workloads.
Supply the earlier decisions and bindings to both sides, including
choices the new planner cannot yet make. Report exact parity, coverage,
avoided selections and remaining global work. Exercise two independent
wins followed by a failed placement. Resolve any mismatch before
changing decision order.

## Milestone 4. Plan calls and captures

### 11. Enforce a separate planning interface

Add a private entry in the [driver](../src/mir6502/selection.rs) that
starts with verified pre-materialization MIR. Collect eligible edits
and resource requirements without calling `fixed`, freezing a layout
or preparing a reference executable. Initially keep ordinary bindings.
Retain the entering source revision for each group. Apply edits to
shared procedure versions in stable callee-first order.

Expose [planning queries](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#keep-planning-separate-from-compilation)
for graph facts, conservative summaries, reservations and bounded
fragment costs. Keep complete compilation, layout, encoding and the
writer private to the request driver. Return decisions and outstanding
obligations to that driver. Test with only the query interface supplied.

Trap any complete materialization, selection, solve, sizing walk or
encoding during planning. Count fragments on entry and reject a query
that would complete a full pass. Keep an unchanged program identical to
the control. Verify that an opaque call blocks only edits relying on a
missing fact, including two independent edits in the same routine.

### 12. Settle captured comparisons independently

Separate the logical proof in [captured comparisons](../src/mir6502/materialize/captured_comparisons.rs)
from expansion and group costing. Start with a leaf like `Instr`.
Then handle a caller like `Print` or `PrintFname` that preserves its
call to `Putchar`. Consume the conservative interface. Keep all source
reads and ordering barriers. Do not follow the call into assembly to
price a change confined to its caller.

With bindings fixed, compare each changed procedure to fresh lowering,
then verify non-growth per accepted routine, total bytes and the occupied
zero-page subset. Keep an independent winner when a sibling fails.
Reproduce the [TN decision](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#tn--comparison-selection-through-a-call-boundary)
including the unchanged `Fnamecmp`. Report any remaining blocker by
fact and site. Require no expansion of an unchanged transitive callee.

### 13. Update the graph after each inline group

Reuse [eligibility and group selection](../src/mir6502/materialize/inlining.rs).
Keep requested groups first. Replace edges at the selected sites, add
copied calls, update liveness, helper requirements and body use counts
before the next group. Record the callee body revision at every copy.
Charge a disappearing body or helper only on removal of its last real
use. Preserve address-taken routines, external entries and callbacks.

Test two callers sharing one callee, removal of the last direct call,
a surviving machine reference and recursion. Check the incremental
graph and reservations against fresh analysis of the edited MIR.

### 14. Preserve inline evidence across a new assignment

Retain original calls, replacement paths, bypasses, exits, public result
uses, ordered helpers and cumulative charges. Replay the existing
[path checks](../src/mir6502/materialize/inlining_cost.rs) with each
side's legal bindings. If inlining freed storage used by the proposed
caller, the original call cannot assume that storage is free. Include
the displaced users or classify the comparison as global.

Exercise [TryClimb's four calls](../samples/mr-robot/play.act#L354-L364)
at fixed bindings, then supply a changed home through Fixed. Force a
losing bypass and a changed helper sequence. Keep the checkpoint guard
until replay is sufficient. Restore the original graph and charges on
failure. A successful replay must leave placement available.

## Milestone 5. Reserve storage and bind optional homes

### 15. Reserve mandatory storage before symbolic compilation

Separate discovery in the [placement inventory](../src/mir6502/parameter_homes/inventory.rs)
from checks that require a physical map. Derive requests from the
selected calls and captures. Reserve fixed, ABI, runtime, interrupt
and machine uses first. For expansion-dependent scratch, prologues
and spill demands use a conservative bound or a counted local expansion.
Record lifetimes, interference, word pairs, exposed addresses and
permitted alternatives by storage ID. Keep the ordinary assignment
available. Fix a binding early when changing it would require unmodeled
changes to lowering, callees, helper membership or entry guarantees.

Run discovery alongside the current allocator in a separate test.
Compare demands with actual lowering. Exercise a reserved byte splitting
a pair, an exposed address, a helper introduced by legalization and
scratch displaced by a spill. A missed mandatory requirement blocks use.
Assert that an eligible optional home remains open until the procedure
reports its uses and that reservations survive every permitted choice.

### 16. Bind optional homes from symbolic forms under Strict

Implement the following steps in separate focused commits.

1. **Price legal forms.** Use slice 7's symbolic operands to derive
   [operation costs](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#operation-costs).
   Include loads, stores, transfers, prologue and exit work, helper use,
   spills and displaced scratch. Report bytes and path cycles separately.
   Test the same operand in A, X, Y, zero page and ordinary memory,
   including a Y conflict with indirect indexing and an illegal form.
2. **Track peak demand.** Compute the [change in call-path pressure](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#zero-page-pressure-on-call-paths)
   over the selected graph. Keep two caller bytes live across sequential
   calls requiring four and two private bytes. Adding two bytes to the
   smaller callee keeps the peak at six. Adding them to the larger
   raises it to eight.
   Repeat with a live overlap, a split pair, an interrupt and unresolved
   re-entry. Require an independent lifetime and physical placement proof.
3. **Install the assignment.** Rank compatible requests using the
   costs and extra pressure, with stable tie breaking. Finalize only
   the uses affected by binding. Count any reselection and compare to
   fresh lowering of the same assignment through Fixed. Test a width
   change that moves a branch out of range, an unchanged block and a
   candidate that would require selecting the entire program twice.
   Charge a complete pass if that work is admitted.

Start with the [existing leaf case](../src/mir6502/preparation/leaf.rs).
Then combine [handoff](../src/mir6502/parameter_homes/handoff.rs) and
[cross-call requests](../src/mir6502/parameter_homes/cross_call.rs)
against one inventory. Preserve whole words, live-across-call exclusions,
re-entry restrictions and descendant reservations. Recompute affected
demands after a change. Verify installed bindings, lifetimes and
[relocation](../src/mir6502/parameter_homes/physical.rs) on the real map.

For Strict, prove the required packaged saving including displacement,
deferred storage and helpers, or use the reserved comparison. Keep the
ordinary assignment on insufficient evidence. Test a terminal handoff
and the same value live after the call, a tie and a recolored spill.
No call to the existing complete placement resume may be hidden in
discovery. A high score or unchanged peak alone cannot accept a choice.

### 17. Compose the choices on the two workloads

Run matched `-O2` experiments. For TN vary captured comparisons and
placement. For the game vary inlining and placement. First measure a
baseline with both disabled, then each change alone and both together.
Use separate requests on the same input. Hold unrelated
choices fixed where legal. Record any impossible pairing and its
dependency. Never force a binding after its proof has expired.

Check the full game reaches its first frame, then compare play and draw
cycles. For TN check the 64-file directory, stack, panel swap and copy
cycles. Track XEX and occupied end separately. Explain the first changed
decision and the net result. Keep workload names and addresses confined
to tests and reports.

### 18. Prove bounded recovery across every producer

Route [products](../src/mir6502/byte_products.rs),
[aggregates](../src/mir6502/materialize/direct_aggregate.rs),
[outlining](../src/mir6502/outline.rs),
[sharing](../src/mir6502/branch_sharing.rs) and
[rotation](../src/mir6502/loop_layout.rs) through the same owner.
Preserve patched-byte checks. Reuse an already checked winning encoding.
Block any optional comparison that would consume reserved recovery work.

Inject failure after reservation, symbolic compilation, assignment,
relocation, timing replay and encoding. Check exact restoration of the
entering procedures, certified effects, call-path demand, graph,
reservations, helper counts, costs, proofs, diagnostics, map and output.
Repeat representative cases with tracing absent and truncated. Require
no subset retry, silent restart of B or third build. A mandatory error
or writer disagreement must remain visible.

## Milestone 6. Measure policy separately

### 19. Calibrate operation costs against matching decisions

Record estimates before evaluation. Include argument transport, copied
forms, branch growth, entry and exit costs, spill pressure, helper use
and displaced storage. Compare equivalent execution paths. Distinguish
an estimate from a proven bound, an exact delta, a tie and unknown cost.

Run slice 16's model alongside the [existing placement score](../src/mir6502/parameter_homes/inventory.rs#L100-L123)
without changing the winner. Compare rankings and predicted deltas with
selected forms and final layout. Separate errors in instruction costs
from errors caused by changed branch widths, helper sharing, displaced
homes or unexpected peak demand. Exercise a transfer that restores a
load elsewhere and two sites sharing one helper.

In the harness measure the same alternative at the same entering revision,
goal, origin and bindings. Count false wins, missed wins, incomparable
paths and errors in bytes and cycles by family. An incorrect bound
blocks its use. A prediction error stays in the report. Never substitute
benchmark frequencies for program facts.

### 20. Evaluate estimate-based initial choices

Enable Estimated independently of Strict. Start with optional bindings
at the symbolic stage, then call shapes during planning, in separate
commits. Use only evidence available at each stage. Compare identical
inventories before the first choice differs. Record every profitability
guarantee the policy relaxes. Keep the [goal requirements](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#choosing-between-legal-candidates),
growth ceilings, path correspondence, safety proofs and verification
identical. Report the resulting image without claiming an unmeasured
saving.

Check that disabling prediction reproduces Strict. Compare B, Priority,
Strict and Estimated on the two controls. Identify whether any reduction
in work came from reuse, changed choices or skipped opportunities.

### 21. Close coverage gaps and evaluate register reuse separately

Migrate remaining enabled pre-home families individually, including
motion, comparison loops, call predicates, indexed addressing, copy
forwarding and scalar captures. Preserve the [copy and scalar conflict](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#a-conflict-between-copy-forwarding-and-scalar-captures).
Classify every remaining selector as local, globally priced or declined
with a reason. Account for work on rejected requests too.

Make the [four earlier misses](benchmarks/6502-whole-program-planning/README.md#focused-checks-outside-the-workload-matrix)
repeatable with standalone filters. Retain the original quality
assertions for address capture, argument order, distant inline paths
and loop rotation. Check VM behavior independently so a missed size
or cycle win cannot obscure a semantic failure.

In a separate commit, evaluate [constant Y across blocks](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#carry-register-values-across-blocks)
with bindings and other choices held fixed. Begin in observation mode.
Require all incoming paths to agree, including the first iteration and
every back edge. Check that N and Z are dead or unchanged. Preserve
pointer reads, store order and call barriers. Keep the existing emitter
guard and verifier rejection of unsupported store forms. If a new form
is needed, specify its MIR6502 effects and verification before enabling it.

Use synthetic standalone cases for a matching loop, a conflicting
predecessor, a zero-trip exit, a live flag, a Y clobber and an opaque
call. In TN's [Window](../samples/tn/modern/LIB.ACT#L728-L754) account
for all eight baseline loads and explain each retained load. Compare
screen writes, final state, bytes and cycles in a focused VM run.
Report the seven possible omissions separately from measured savings.
Keep this experiment independent of Fixed parity and the one-build gate.

## Milestone 7. Qualify and decide

### 22. Demonstrate one complete build on both controls

Require full Mr. Robot and TN at `-O2` to take one core, one complete
form selection, one complete solve and one encoding on the same candidate
policy. Require zero sizing walks and no fallback. Reconcile work
with unique procedure coverage and the independent observer. Include
fragment queries, symbolic selection and binding-dependent reselection.
Reject a run that repeats complete selection under finalization. Replay
the selected decisions through Fixed to check the exact output.

If either needs a second build, record the first dependency, the
consumer and the missing evidence. Keep the one-build objective open.
Continue measuring the best safe candidates so the cost of the gap
remains visible.

### 23. Publish the standalone matrix

Use a new report under `docs/benchmarks/6502-procedure-compilation/`.
Reuse [capture](benchmarks/6502-selection-and-layout/compare.py),
[work accounting](benchmarks/6502-selection-and-layout/work.py) and
[pair reporting](benchmarks/6502-whole-program-planning/report.py).
Adapt the [timing procedure](benchmarks/6502-whole-program-planning/timing.py)
to named pairs. Test mismatched inputs, missing VM runs, a failed
workload, truncated records and a falsely reported one-build result.

Run full and practice Mr. Robot and TN at `-O2`, `-O3` and `-Os`.
Compare each potential default directly with B and compare Strict with
Estimated. Run the exact VM tests against each build's captured image.
Preserve failures and omit cycle claims for unreached samples.

Publish paired untraced release medians, stage profiles, allocations,
peak live bytes, RSS, recompilations by cause, complete passes and the
fraction using a second build. Report unchanged scan time, discarded
work, retained edits and downstream invalidations by pass. Include
diagnostics, ABI, observable accesses, stack, state, pixels, frame
limits, XEX, occupied end and cycles. Explain each regression
individually. Keep the work-font boundary in qualification only.

### 24. Decide the default in a separate commit

Keep B if correctness, coverage, work limits, the one-build demonstration
or workload checks fail, a quality regression remains unresolved, or
the M4 Pro `-O2` medians exceed **3.0 seconds for full Mr. Robot** or
**0.8 seconds for TN**. Document the first blocker and the missing
evidence. Do not raise the allowance to qualify a build.

If a policy qualifies, record the decision before enabling it. Check
a clean release with private settings unset against the qualified
candidate on all nine cases, including decisions, proofs, work and
artifacts. Update the design status and documentation index.

**Decision on 30 December 2026.** Keep B. Strict takes 550,187
cycles to draw four actors in practice at `-O2` and `-O3`, above the
540,000 cycle limit. Estimated passes
all nine workload checks, but both policies miss the distant inline
and loop rotation quality assertions. At `-O2` the paired medians for
full Mr. Robot and TN were 3.109 s and 1.951 s for Strict, 3.523 s
and 1.957 s for Estimated. Neither policy reached either time target.
The experimental work limits remain unchanged.

The [work measurements](benchmarks/6502-procedure-compilation/README.md#what-counts-as-one-build)
motivate the [incremental callee analysis plan](MIR6502_INCREMENTAL_CALLEE_ANALYSIS_IMPLEMENTATION_PLAN.md).
Hold choices fixed. Reuse interprocedural analysis only where all
consumed facts still match.
Check changed calls, bindings and helper effects against fresh analysis.
Measure that saving separately from changes to placement policy.

## Focused checks during implementation

Run the cases affected by each slice. Keep local validation standalone
only. Where a test mixes runtimes, extract a shared helper and expose
a standalone case without weakening the original assertions. Follow
the [repository fixture rules](../AGENTS.md#cross-platform-test-fixtures)
for LF and CRLF. Preserve binary and ATASCII bytes exactly.

| Slices | Starting points |
|---|---|
| 1–3 | [Trace isolation](../tests/mir6502_phase_trace.rs), [transaction tests](../src/mir6502/selection/transaction_tests.rs) and report unit tests |
| 4–6 | [Call dependencies](../src/mir6502/selection/graph.rs), [callee scope](../src/mir6502/materialize/callee_scope/tests.rs) and [home invalidation](../tests/mir6502_home_value_invalidation.rs) |
| 7–10 | [Form and relocation tests](../src/mir6502/emit/plan/tests.rs), [forwarding VM](../tools/vm-runtime-tests/tests/argument_x_forwarding.rs) and [cleanup](../tests/mir6502_late_cleanup.rs) |
| 11–14 | [Comparison tests](../src/mir6502/materialize/captured_compare_tests.rs), [scalar captures](../tools/vm-runtime-tests/tests/scalar_captures.rs) and [inline VM](../tools/vm-runtime-tests/tests/inline_scalar.rs) |
| 15–18 | [Parameter homes](../tests/mir6502_parameter_homes.rs), [cross-call VM](../tools/vm-runtime-tests/tests/cross_call_homes.rs), [sharing VM](../tools/vm-runtime-tests/tests/branch_sharing.rs) and [loop layout](../tests/mir6502_loop_layout.rs) |
| 19–21 | [Register reuse](../tests/mir6502_late_register_reuse.rs), [indirect store VM](../tools/vm-runtime-tests/tests/indirect_byte_stores.rs), [TN reproducers](../tools/vm-runtime-tests/tests/tn_codegen_reproducers.rs) and matched cost reports |
| 22–24 | [Full game and practice](../tools/vm-runtime-tests/tests/mr_robot.rs) and [TN dispatch](../tools/vm-runtime-tests/tests/tn_dispatch.rs) using the exact standalone capture tests |
