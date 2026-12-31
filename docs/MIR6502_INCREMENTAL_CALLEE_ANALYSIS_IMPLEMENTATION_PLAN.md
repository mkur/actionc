# Incremental callee analysis for MIR6502

30 December 2026 · Implementation and qualification · Modern Atari 6502 · Standalone only
· [Design](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#incremental-callee-analysis-across-trials)
· [Call fact contract](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#summary-validity-across-transformations)
· [Previous qualification](benchmarks/6502-procedure-compilation/README.md)

**Compute the current winner's rewrite summaries once.** When several
proposals compete against that winner, each should pay only for its
own analysis. Then measure how much of a changed candidate can be
analyzed independently by revisiting the procedures whose inputs changed.
Hold selection policy, trial order, bindings and generated code fixed.

| Milestone | Slices | Evidence to advance |
|---|---|---|
| 1. Locate repeated analysis | 1–2 | Attribute each solve and detect a stale answer before it affects a decision. |
| 2. Reuse an identical input | 3–4 | Analyze a winner once across sibling proposals, including rejection and promotion. |
| 3. Recompute affected procedures | 5–7 | Match fresh results and demonstrate where propagation stops. |
| 4. Use the results safely | 8–10 | Preserve prior rewrites and rollback. Qualify each consumer separately. |
| 5. Measure and decide | 11–12 | Show what work disappeared, its net cost and which paths can retain reuse. |

Commit each numbered slice after its focused checks. Keep B as the
default and independent control. Work inside the standalone Strict and
Estimated policies. Keep the public options, ABI, runtime, SemIR, NIR,
profitability rules and [request limits](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md#comparisons-and-limits)
unchanged. Defer changes to instruction selection, placement policy and
linking. Do not retain analysis state across output requests.

## Implementation status

[Standalone results](benchmarks/6502-incremental-callee-analysis/README.md) qualify incremental analysis
inside Strict and Estimated. B remains the compiler default. The private
`ACTIONC_MIR6502_ANALYSIS` setting selects `fresh`, `identical` or
`incremental` for controlled comparisons. The last is the normal mode
for procedure trials. Tracing cannot select a mode.

| Slices | Result |
|---|---|
| 1–2 | [Request census](../src/mir6502/analysis/known_callees/census.rs) covers disabled regional traces. [Fixed replay](../src/mir6502/selection/fixed/workload.rs) checks the fresh oracle independently of the journal. |
| 3–4 | [Prepared revisions](../src/mir6502/selection/revisions.rs) bind one immutable winner to a request. Three distinct sibling proposals require four full solves in identical mode. |
| 5–7 | [Rewrite transfers](../src/mir6502/analysis/known_callees/incremental.rs) rebuild direct reads from both typed bodies, including blocked calls. Cycles or incomplete coverage use fresh rounds. |
| 8–9 | The captured comparison passed Fixed replay under both policies. Rejection following analysis, validation or linking preserves the winner for the next trial. |
| 10 | Extended the check to the core tail, rebinding, late selectors, cleanup and remaining regional trials. The direct dependency work was under 0.2% of visits. Defer a separate X-only scheduling index. |
| 11–12 | [Paired releases](benchmarks/6502-incremental-callee-analysis/README.md#paired-release-times) compare each policy with its own pre-change, fresh and identical controls. The [matrix](benchmarks/6502-incremental-callee-analysis/README.md#correctness-and-coverage) retains both known Strict practice failures. |

The numbered slices below describe the implementation and its acceptance
criteria. The production check uses complete direct read sets derived
from the actual candidate, including unknown answers. Recomputing both
graphs avoids maintaining a second mutable dependency index on rollback.
The current full-solve fallback covers **any** recursion in either graph.
The measurements include the cost of those scans.

## Milestone 1. Locate repeated analysis

### 1. Count analyses at their actual entry points

Start with full Mr. Robot at `$3000` and TN at `$2C00`, both at `-O2`.
Reproduce the Strict and Estimated [procedure builds](benchmarks/6502-procedure-compilation/README.md#procedure-builds)
in new directories. Use [capture and pair timing](benchmarks/6502-selection-and-layout/compare.py)
without `--final` for the [two development cases](benchmarks/6502-compiler-performance/workload.py).
Compare each policy with its own
[published results](benchmarks/6502-procedure-compilation/fixed.csv).

| Program | Policy | Core tail replays | Binding replays | Regional relinks |
|---|---|---:|---:|---:|
| TN | Strict and Estimated, each | 3 | 1 | 18 |
| Full game | Strict | 7 | 1 | 12 |
| Full game | Estimated | 5 | 1 | 15 |

These are visits to the surrounding pipeline. Measure actual summary
construction separately. The [exit solver](../src/mir6502/analysis/known_callees.rs#L465-L544)
already schedules callers within a solve. Count requests, complete
bundle builds, rounds and routine evaluations by policy, phase and
consumer. Distinguish the two sides of a [regional comparison](../src/mir6502/selection/region.rs#L221-L262),
[core refreshes](../src/mir6502/materialize/callee_scope.rs), placement
and late cleanup. Separate checks performed only for diagnostics.

Pass an explicit request context through [regional expansion and rebinding](../src/mir6502/materialize.rs#L1622-L1642).
Those paths disable the inner trace. Collect work even with no journal,
and keep charges for discarded proposals. Compare counts with a test
observer. Require identical decisions, work and output with tracing
off, enabled and truncated, excluding diagnostic-only work.

### 2. Add an independent comparison for every analysis request

Extend [Fixed replay](../src/mir6502/selection/fixed/workload.rs) to
cover rejected proposals and failed checks as well as successful
expansion, assignment and linking. Give a fresh analysis the exact
typed candidate and policy. Build its own storage evidence, call
inventory and summaries without access to the cache or its dependency
graph. Keep this check outside measured runs.

Compare every published field, including unavailable entry facts,
unknown footprints, precise flag evidence and the first reason for a
failed contract check. Identify the first differing trial, routine and
fact. Inject a wrong preservation bit and a missing entry fact. Both
must be detected even when final bytes happen to match. Retain the
[full-round tests](../src/mir6502/analysis/known_callees/contract_tests.rs)
as a separate check on the solver.

## Milestone 2. Reuse an identical input

### 3. Give each immutable analysis input a request-local identity

Let the [transaction](../src/mir6502/selection/transaction.rs) own
revision allocation and shared immutable summary bundles. Associate a
revision with the verified [prepared program](../src/mir6502/preparation.rs)
after helper resolution. Distinguish the output from its pre-expansion
source and from the transaction's layout generation. Invalidate the
association on mutable access or replacement, including refinements.
Untracked edits force a fresh solve. Never recycle a discarded revision.

Start with `analyze_for_rewriting` only. Scope identity to the phase,
effective settings, ABI, bindings, fixed backing, aliases, helper and
machine definitions and all shared inputs the policy reads. Keep
immutable return flags, residence, source homes and target-specific
entry queries separate. Test identical routine IDs with different
bindings, helper definitions, origins and policies. A lookup must
require neither a program clone nor a whole-program equality scan.

### 4. Cache the entering side of a regional comparison

Change [Driver::patch](../src/mir6502/selection/region.rs) first.
Compute the entering bundle on demand and share it across proposals.
Keep each proposed output's independently computed bundle attached to
that output. The selector promotes it only when the proposal wins.
A successful regional link alone cannot change the active winner.
Release speculative state with its owner.

Test a winner with three eligible proposals. Reject the first after
analysis, accept the second and compare the third against the new
winner. Require **four fresh builds instead of six** for those three
comparisons, assuming a cold initial winner and distinct proposals.
Check the sibling path where all three lose, a restored earlier winner
and a new request. Reconcile hits and misses on both controls before
extending the cache. Record any time spent cloning or comparing inputs.

## Milestone 3. Recompute affected procedures

### 5. Track dependencies while computing the answer

Build on [Calls](../src/mir6502/selection/graph.rs),
[Interfaces](../src/mir6502/selection/interface.rs) and
[Dependencies](../src/mir6502/selection/dependencies.rs). Today these
comparisons observe results after complete analysis. Move recording
to the reads that produce a summary. Keep deterministic reverse users
for direct contracts and copied bodies. Track the complete consumed
contract first. Include unknown answers, direct calls hidden by a
blocker, and negative queries such as absence from the call inventory.

Stage changes against the winner. Consider removed and added edges,
recompute affected components and coalesce repeated users. Replace
dependencies even when the answer is unchanged. Redirect a call from
A to an equivalent B, then edit A and B separately. Only B should
affect the redirected caller. Remove the last direct call to a copied
body and verify the copy dependency remains. Missing or stale records
must force fresh analysis.

### 6. Evaluate acyclic changes alongside the fresh solver

Start with a changed leaf, then a direct caller and a diamond. Derive
the changed set from the actual materialized bodies and shared inputs.
An edit list from before lowering can miss changed spills and implicit
helpers. Use independently reconstructed changes in tests to catch
omissions. Price any full comparisons required during migration.

Visit affected direct callees before callers. Recompute changed bodies
using the candidate's inputs and verified unchanged dependencies.
Keep body and published fact revisions independent. Propagate a changed
answer to its users, including a stronger answer. Stop at an equal
answer while retaining any independent reason to revisit a caller.
Require the fresh solver to determine all decisions during this slice.

| Change under test | Expected work or result |
|---|---|
| Leaf body changes with equal effects | Recompute the leaf. Keep ordinary callers and revisit copied bodies. |
| Leaf loses X preservation | Recompute consumers and stop beyond the first unchanged enclosing interface. |
| Unknown writes become finite | Refresh consumers even if earlier guarantees remain compatible. |
| Both arms of a diamond change | Visit the common caller once after both answers are current. |
| A disconnected routine keeps all inputs | No reevaluation of its body. |

### 7. Make incomplete coverage safe

Classify unsupported dependencies before serving a result. Use an
independent complete solve for a changed recursive component, a split
or merged cycle, incomplete shared dependencies or an unclassified edit.
Preserve [round semantics](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#scheduling-within-one-exit-solve)
and the iteration bound. Never seed a recursive proof with old exits.

Exercise self calls, mutual recursion, indirect calls, opaque machine
blocks, changed fixed backing and helpers. Check that unrelated open
edges cannot justify preservation. Keep descendant indexed writes,
handler discovery and its second solve on their existing paths.
Record the first reason for each conservative rebuild. A cache miss
can require analysis without authorizing another compilation or solve
of the image layout.

## Milestone 4. Use the results safely

### 8. Separate current facts from surviving caller decisions

Run [contract compatibility](../src/mir6502/analysis/known_callees/contracts.rs)
and entry checks on the complete candidate. Preserve all prior
obligations. An updated table cannot repair an earlier removal of an
X reload. If a new spill or helper destroys X, replay the dependent
rewrite from its checkpoint or reject the proposal. Retain every
existing physical, timing and relocation check.

Test narrower and wider writes, a newly observed entry flag and a
missing definition on one exit. Inject failures after analysis,
contract validation and relinking. With a subsequent sibling proposal,
require the exact entering program, summaries, reverse users, proofs
and diagnostics. Preserve the charges for failed work.

### 9. Qualify one regional consumer

Use the [captured comparison](../src/mir6502/materialize/captured_comparisons.rs)
as the first integration case. An edit confined to the caller must
leave unchanged callee bodies alone. Keep the conservative call
barrier. Compare both controls under Fixed, including the TN calls
to `Putchar`, and require the same acceptances and declines.

The [frozen batch contract](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#frozen-summaries-during-a-rewrite-batch)
currently requires fresh validation. Before any incremental candidate
result can replace that check, document and test how every retained
answer is independently justified on the new input. Update the contract
and its enforcement together for the qualified subset. Keep fresh
validation everywhere else. If independence cannot be established,
retain only the identical-input benefit and report the gap.

### 10. Extend coverage one boundary at a time

Use the counts from slice 1 to choose the next consumer. Make each
extension a separate commit and compare its benefit with slice 4.

* In the [core scope](../src/mir6502/materialize/callee_scope.rs),
  preserve delayed first publication, post-remap checks, loop bindings
  and the single conservative retry. Test rollback in both routine
  orders using the [scope cases](../src/mir6502/materialize/callee_scope/tests.rs).
* For [rebinding](../src/mir6502/preparation/leaf.rs), account for the
  complete callee checks inside lowering. Keep diagnostic comparisons
  separate. A moved home can change backing with identical operations.
* Where whole-contract comparisons cause measurable extra work, track
  a single X-preservation query separately. Demonstrate that a decision
  reading only unchanged memory facts survives an X change. Keep the
  broader summary and safety checks for all other consumers.

## Milestone 5. Measure and decide

### 11. Run paired standalone comparisons

For each private selection policy, compare fresh analysis, identical
input reuse and qualified incremental reuse at the same revision.
Select the analysis mode independently of tracing. Verify the fresh
configuration against the original captures to detect decision drift.
Also time it against the pre-change release to expose overhead common
to all modes. Record compiler hashes, settings and input manifests.

Use the two development cases for paired untraced release timings.
Compare identical-input reuse against fresh analysis, then incremental
reuse against each. Record the raw samples and medians. Run allocation
probes and profiling separately. Keep Fixed replay and independent
verification work out of timing.

Require identical ordered decisions, selected MIR, diagnostics, proof
outcomes, observations, XEX, occupied end, relocations, maps and listings.
Preserve one materialization, complete form selection, layout solve and
encoding on each control with zero sizing walks and no fallback to B.
Report complete analyses, cache hits, visits by cause, equal answers
that stopped propagation, rejected work and conservative rebuilds.
Separate analysis time from lowering, selection and linking. Include
allocation requests, peak live bytes and RSS.

### 12. Publish the evidence and decide coverage

Run the [standalone matrix](benchmarks/6502-procedure-compilation/README.md#standalone-results)
once for the final candidate and its matched controls. Use `--final`
for capture and [named pairs](benchmarks/6502-whole-program-planning/timing.py)
for timing. Cover full and practice Mr. Robot and TN at `-O2`, `-O3`
and `-Os`. Check the captured
images using the matching VM executables. Preserve Strict's two known
practice failures in the report. Investigate any changed outcome,
including an unexpected improvement. Estimated should still pass all
nine cases.

Publish results under `docs/benchmarks/6502-incremental-callee-analysis/`.
Keep reuse only where equivalence holds and paired measurements show
a repeatable net benefit. If fewer visits fail to save time, separate
the costs of revision tracking, copying, dependency maintenance and
fallback before widening coverage. Record the decision in the design
and documentation index. Changing the default remains subject to the
[original qualification criteria](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md#24-decide-the-default-in-a-separate-commit).

## Focused checks during implementation

Use only affected standalone cases during development. Follow the
[fixture rules](../AGENTS.md#cross-platform-test-fixtures) when reading
host text and preserve binary images exactly.

| Slices | Starting points |
|---|---|
| 1–4 | [Trace isolation](../tests/mir6502_phase_trace.rs), [transaction tests](../src/mir6502/selection/transaction_tests.rs) and [Fixed cases](../src/mir6502/selection/fixed.rs) |
| 5–7 | [Graph](../src/mir6502/selection/graph.rs), [reverse dependencies](../src/mir6502/selection/dependencies.rs) and [callee contracts](../src/mir6502/analysis/known_callees/contract_tests.rs) |
| 8–10 | [Home invalidation](../tests/mir6502_home_value_invalidation.rs), [X forwarding](../tools/vm-runtime-tests/tests/argument_x_forwarding.rs), [cross-call homes](../tools/vm-runtime-tests/tests/cross_call_homes.rs) and [Fixed workload replay](benchmarks/6502-procedure-compilation/README.md#procedure-builds) |
| 11–12 | [Report checks](benchmarks/6502-procedure-compilation/test_audit.py), [full game and practice](../tools/vm-runtime-tests/tests/mr_robot.rs) and [TN dispatch](../tools/vm-runtime-tests/tests/tn_dispatch.rs) |
