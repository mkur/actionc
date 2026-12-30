# Incremental validation of late MIR6502 rewrites

30 December 2026 · Implementation and qualification · Modern Atari 6502 · Standalone only
· [Design](MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md)
· [Standalone results](benchmarks/6502-incremental-rewrite-validation/README.md)
· [Previous qualification](benchmarks/6502-incremental-callee-analysis/README.md)
· [Work limits](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#work-limits-and-recovery)

**Keep the ordered walk through earlier decisions. Skip a full family
replay only when a previous success still covers every input.** First
test a rewrite that depends only on frozen MIR. Then measure whether
the same approach pays for a rewrite that reads physical addresses.

| Milestone | Slices | Evidence to advance |
|---|---|---|
| 1. Measure the work | 1–2 | Count every logical check and detect the first disagreement with fresh validation. |
| 2. Establish ownership | 3–4 | A losing trial cannot change the winner's evidence. All families still replay. |
| 3. Reuse pointer proofs | 5–7 | Match fresh decisions, account for the six predicted TN hits and isolate the cost of copying history. |
| 4. Validate physical inputs | 8–10 | Measure exact map equality first. Attempt narrower checks only for costly, harmless misses. |
| 5. Qualify each change | 11–13 | Preserve independent checks and outputs, then decide which changes save time. |

Commit each numbered slice after its focused standalone checks. Keep
the established search (B) as the compiler default and independent
control. Work inside the private Strict and Estimated policies. Hold
selection, trial order, budgets, cost tests, bindings, ABI and runtime
fixed. Leave SemIR, NIR, the public options and emission policy
unchanged. No evidence survives an output request.

## Implementation status

All 13 slices ran. The [release comparisons](benchmarks/6502-incremental-rewrite-validation/README.md#paired-release-times)
qualify pointer validation and shared snapshots inside Strict and
Estimated. B remains the compiler default. For private comparisons,
set `ACTIONC_MIR6502_VALIDATION` to `fresh`, `shadow` or `reuse` at
build time. Fresh uses owned history by default. Override storage with
`ACTIONC_MIR6502_HISTORY=owned` or `shared`. The two experimental
`ACTIONC_MIR6502_MAPS` settings are `exact` and `reads`. Leave this
setting unset for the qualified path.

| Slices | Result |
|---|---|
| 1–2 | [Request accounting](../src/mir6502/late_cleanup/preservation/validation.rs) separates checks from applications. [Fixed replay](../src/mir6502/selection/fixed/workload.rs) compares independent requests and rejected trials. |
| 3–4 | [Late identities](../src/mir6502/selection/revisions.rs) bind immutable inputs to a branch. [Staged updates](../src/mir6502/late_cleanup/preservation/records.rs) publish only with an accepted result. |
| 5–6 | The TN prediction held under both policies at all three goals. Eight applications fell to two while all 36 checks remained. |
| 7 | [Shared snapshots](../src/mir6502/late_cleanup/preservation/snapshot.rs) reduced deep copies on TN from 29 to 13. |
| 8–10 | Both exact maps and [typed observations](../src/mir6502/materialize/register_copies/observations.rs) required fresh register-copy validation on every repeat. Leave both disabled. |
| 11–13 | [Standalone qualification](benchmarks/6502-incremental-rewrite-validation/README.md#standalone-qualification) matched the previous release, including the two known Strict practice failures. |

## Milestone 1. Measure the work

### 1. Separate checks from actual replays

Capture a pre-change release and repeat the [two development cases](benchmarks/6502-compiler-performance/workload.py)
in fresh directories. Build once per policy with `ACTIONC_MIR6502_SELECTION`
set to `strict` or `estimated`. Keep `ACTIONC_MIR6502_ANALYSIS=incremental`.
Reconcile each baseline with the [recorded histories](MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md#the-repeated-work)
and [work totals](benchmarks/6502-incremental-callee-analysis/work.csv).

| Standalone `-O2` input | Policy | Checks | PointerBytePlusOne | RegisterCopies | All replay categories |
|---|---|---:|---:|---:|---:|
| TN at `$2C00` | Strict and Estimated, each | 36 | 8 | 6 | 43 |
| Full Mr. Robot at `$3000` | Strict | 15 | 0 | 4 | 26 |
| Full Mr. Robot at `$3000` | Estimated | 25 | 0 | 7 | 34 |

Count at [Preservation::validate](../src/mir6502/late_cleanup/preservation.rs)
by caller, family, binding history and decision position. Preserve one
`preservation-family` event per visited decision. Charge
`late_cleanup_preservation_replays` only when entering the fresh
validator, including failed attempts. Separate first checks, unqualified
families, changed inputs and incomplete evidence. Avoid the `_replays`
suffix on new counters so the [work report](benchmarks/6502-selection-and-layout/work.py)
counts each replay once. Require **checks = hits + fresh validations**.
Count shadow predictions and independent comparisons separately.

Use the [request census](../src/mir6502/analysis/known_callees/census.rs)
as a model. Include discarded proposals and callers with disabled inner
traces. Compare with a test observer with the journal off, enabled and
truncated. Explain any baseline difference before measuring savings.

### 2. Compare each verdict independently

Add a dedicated [Fixed replay](../src/mir6502/selection/fixed/workload.rs)
comparison with the same incremental callee mode on both sides. Retain
the existing independent test of callee analysis. Introduce a private
validation setting independent of tracing. Start in fresh mode.

| Mode | Who decides | Evidence to collect |
|---|---|---|
| Fresh | Existing family replay on every visit | Ordered reference run without validation records |
| Shadow | Fresh replay on every visit | Predicted hits, dependency coverage and verdict differences |
| Reuse | Qualified hit or existing replay | Actual work saved and exact agreement with the reference |

Record typed inputs outside the journal. Compare histories by position,
family, both programs and participating routine IDs across requests.
Include context, attempted and rejected edits, every verdict up to the
first failing family, and the exact selected MIR. Require both runs to
consume the same sequence. Report the first differing trial and decision.

The independent checker must rebuild facts from the original inputs
without reading the candidate record or its query log. Inject a wrong
success on a rejected trial whose final bytes stay identical. Require
the checker to catch it. Exclude its work from production measurements.

## Milestone 2. Establish ownership

### 3. Identify the exact admitted rewrite

Extend the [request allocator](../src/mir6502/selection/revisions.rs)
with distinct late snapshot and decision identities. Keep the existing
owned programs for this slice. Bind a decision to its request, history,
family, entering and selected snapshots, exact routine set and effective
rewrite policy. Allocate it only for a changed result after all rejected
routines have been restored. Never recycle discarded identities.

Check continuity at `select_with_history`. Keep structural equality at
boundaries without trusted identity. Preserve `covers` and the untracked
state. Match routines by stable ID when SArgs retires a helper. Test
partial restoration, unchanged selection, an untracked edit, equal
routine IDs on distinct proposals and a [new binding history](../src/mir6502/preparation.rs).
None may inherit an unrelated success.

### 4. Stage evidence until the owning trial wins

Keep the closed `Family` dispatch exhaustive. Initially route every
family to fresh replay. Return proposed record updates alongside the
ordered validation result. Let the [transaction](../src/mir6502/selection/transaction.rs)
or the enclosing selector publish them with the accepted program and
history. Keep at most the latest successful record per decision on that
branch. A read-only check can discard its updates.

Extend the [rollback tests](../src/mir6502/selection/transaction_tests.rs).
Put two invalid decisions in one history. Separately, stage a successful
record and force rejection during verification, cost comparison,
relocation or final linking.
Require the same first failure, charges for attempted work, unchanged
winner and diagnostics, and no new record visible to a sibling. Check
that promotion replaces the old record and request teardown releases it.

## Milestone 3. Reuse pointer proofs

### 5. Prove layout independence in shadow mode

Give [PointerBytePlusOne](../src/mir6502/materialize/pointer_byte_plus_one.rs)
a typed validator taking only the frozen decision and observational
trace. Exclude layout, ranges and origin from its interface. Keep the
selector's subset, frame, exit, verification and image cost checks.
Seed a record only on the first successful post-admission
`replay_selected` that reproduces the entire selected program.

Move deferred data while holding the decision fixed. Predict a hit and
compare against fresh summary construction and full fixed-point replay.
Change either snapshot, the routine set or the policy and require a
miss. Corrupt the record and verify detection. Adding a semantic input
requires fresh replay until the contract covers it.

### 6. Skip qualified pointer replays

Enable the pointer family alone in explicit reuse mode. Retain coverage,
historical references, protected layout construction and the ordered
walk. A hit answers one check. A miss runs the existing validator once.
Stop at the same first failure, including when a later family fails
after a hit.

Run both Fixed controls in all three modes. For each TN policy expect
one cold replay and three hits in each of two histories. The following
predictions assume the [captured inputs and per-site work](benchmarks/6502-incremental-callee-analysis/phases.csv)
are unchanged.

| TN `-O2` per policy | Fresh | Pointer reuse |
|---|---:|---:|
| Logical preservation checks | 36 | 36 |
| Full preservation replays | 36 | 30 |
| Pointer full replays | 8 | 2 |
| Pointer hits | 0 | 6 |
| Routine evaluations at the pointer replay site | 1,128 | 282 |

Require zero pointer hits on the full game. Investigate discrepancies
by history and caller. Measure both programs before changing storage.
The predicted 846 fewer routine evaluations do not establish a time gain.

### 7. Measure immutable history sharing separately

Share an admitted output as the next input only after continuity is
proved. Let siblings share immutable prefixes and allocate their own
extensions. Preserve the order and contents of `references`, `selected`
and `range_input`. Keep [LateProgram](../src/mir6502/pre_emission.rs)
verification, layout and summaries bound to their exact input and origin.
[Restoring a subset](../src/mir6502/late_rewrite.rs) ends that evidence.

Compare owned and shared histories with fresh validation, then with
pointer reuse. Count program copies, retained snapshots, allocated and
peak live bytes, including losing branches. Require equal decisions
and logical checks. Keep sharing independently removable.

## Milestone 4. Validate physical inputs

### 8. Test RegisterCopies against the complete protected map

Require the same frozen decision, origin and exact equality of the
complete [MirPhysicalMemory](../src/mir6502/analysis/record_bases.rs)
after execution protection and any retirement evidence. Share one
immutable map per context and compare each pair once. Start with derived
equality. A layout generation alone cannot establish this result.
Keep the whole-program comparison in `replay_selected`. Reads outside
the selected routines can still expose a removed store.

Exercise [RegisterCopies](../src/mir6502/materialize/register_copies.rs)
in shadow, then explicit reuse. Cover identical maps, changed origin,
different execution ranges, a missing address becoming available and
a new alias in another routine. A change requires full replay. After a
harmless change wins, the next identical context must hit the replacement
record. After failure the old winner must still hit its own record.

Measure map retention, comparisons, hits and time in successful replays
caused by harmless changes. That time is an upper bound on the extra
savings from tracking individual reads. **Skip slices 9–10** if even
eliminating all of it would fall within the paired timing variation.
If exact comparison costs more than it saves, leave it disabled.

### 9. Optional — capture the family's complete physical reads

Restrict all physical access to a typed view. Record owner, operand,
offset, width where applicable and exact answers for address and memory
classification queries. Include absent answers, observable reads in
every routine, nested memory maps, rejected alternatives and every
round through termination. Record whole enumerations so additions are
visible. Any untracked access forces fresh validation.

In shadow mode independently observe reads at the underlying operations
during fresh replay. Remove a negative observation from a test record.
Detect missing coverage even before the answer changes. Then introduce
an alias and require the checker to expose the stale verdict. Keep
numeric addresses wherever the driver consumed their values.

### 10. Optional — recheck the observations on a new layout

Keep decision and origin checks. Reissue every recorded query against
the new protected map. Reuse only with complete coverage and matching
answers. On any mismatch run the whole validator and stage a replacement
only after success. Keep the existing decline when required evidence
is unavailable.

Test irrelevant movement, a new reader, a changed byte classification
at the same address, overlap with code and a changed competing fold.
Compare against both fresh and exact-map runs. Stop if checking and
retaining the observations consumes the savings. Keep every other
family on its existing validation path.

## Milestone 5. Qualify each change

### 11. Check every caller and rollback boundary

Exercise each owner with an earlier hit followed by a failing obligation.
Where a caller cannot publish evidence safely, retain fresh replay there.

| Owner | Independent check that must still run |
|---|---|
| [Late selection](../src/mir6502/late_cleanup/preservation.rs) | Preserve coverage and addresses of removed references without allocating storage for them. |
| [Row addressing](../src/mir6502/row_address.rs) and [SArgs](../src/mir6502/sargs/selector.rs) | Recheck the candidate layout and current captures after helper retirement. |
| [Cleanup](../src/mir6502/late_cleanup/mod.rs) and [pruning](../src/mir6502/late_cleanup/pruning.rs) | Replay deletions, verify current callee contracts and prove retirement before using proof-only identities. |
| [Whole-image validation](../src/mir6502/outline.rs) | Recheck relocation, projected ranges, execution protection, helpers and cleanup on the final image. |

Force a stale or missing checked-range projection, a changed counter
home and a lost X entry requirement. Verify first failure and sibling
recovery. Repeat Fixed replay with disabled, enabled and truncated
journals. Use focused standalone library, trace, integration and VM
cases for the affected paths. Preserve the [known control results](benchmarks/6502-incremental-callee-analysis/README.md#correctness-and-coverage)
separately for B and the private policies.

### 12. Measure the net cost of each option

Adapt the [paired release runner](benchmarks/6502-incremental-callee-analysis/pairs.py)
and [history audit](benchmarks/6502-incremental-callee-analysis/callee_report.py)
for a separate validation report. Within each policy compare the original
release with fresh on the new revision. Then vary one factor at a time
on that revision, covering history sharing, pointer reuse, exact maps
and any narrower checks. Include a RegisterCopies-only run if pointer
reuse is dropped. Hold incremental callee analysis fixed.

Warm the builds, alternate order and follow the [repeat rule](benchmarks/6502-whole-program-planning/timing.py)
for noisy or slower pairs. Check every timed XEX. Keep tracing, shadow
checks, allocation probes and profiling out of release timings. Report
raw pairs, medians, RSS, allocations, retained bytes, time capturing
and comparing inputs, and work by family, caller and rejection cause.
Require repeatable net savings and no repeatable regression on controls.

### 13. Publish the standalone decision

Repeat the [standalone matrix](benchmarks/6502-incremental-callee-analysis/README.md#standalone-matrix)
for TN, full Mr. Robot and practice at `-O2`, `-O3` and `-Os` under
both policies. Compare each with its own fresh reference. Require
identical ordered choices, selected MIR, proof outcomes, diagnostics,
observations, XEX, maps, relocations, listings, occupied end and VM
results. Preserve Strict's two practice failures at `-O2` and `-O3`,
where the four-actor draw takes 550,187 cycles against the 540,000
limit. Estimated must pass all nine cases.

Require one complete materialization, form selection, layout solve
and encoding, zero sizing walks and no selection fallback. Check that
admissions, binding trials and regional relinks have not increased.
Publish the inputs, builds, work counts, correctness comparisons and
timings under `docs/benchmarks/6502-incremental-rewrite-validation/`.
Update this plan and the design with a decision for each family and
for snapshot sharing. Enable only qualified changes within Strict and
Estimated. Leave fresh validation available as the reference.
