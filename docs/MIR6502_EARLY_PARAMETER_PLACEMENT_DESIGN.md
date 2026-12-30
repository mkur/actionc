# Early parameter placement for MIR6502

30 December 2026 · Private experiment · Modern Atari 6502 · Standalone only
· [Implementation plan](MIR6502_EARLY_PARAMETER_PLACEMENT_IMPLEMENTATION_PLAN.md)
· [Compiler costs](benchmarks/6502-standalone-cost/README.md)
· [Procedure compilation](MIR6502_PROCEDURE_COMPILATION_DESIGN.md)
· [Parameter homes](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md)

## Decision

**Keep ordinary Estimated placement.** The
[fixed replay study](benchmarks/6502-early-parameter-placement/README.md#timing-decision)
measured 254–268 ms of avoided work on TN and 569–579 ms on full Mr. Robot.
The [independent predictions](benchmarks/6502-early-parameter-placement/README.md#decision-after-discovery)
matched both joint assignments. TN still needs old storage locations for
numeric observations. The game's first unresolved check asks whether an
indexed global access can reach zero page, including through address
wraparound. Both requests failed the existing relocation check when the
ordinary storage inventory was removed.

The experiment stops at the second milestone. Reconsider early placement
when a useful class can prove those exclusions without ordinary completion.
The remaining cost and recovery requirements below still apply.

Keep the established search (B) as the default.
Estimated supplies the experimental control. Strict, the public CLI,
the ABI and the runtime remain unchanged. The decision belongs to
MIR6502. It uses verified NIR and typed MIR facts. Emission still owns
final layout, addresses, patching, maps, listings and bytes.

## What we could save

The [standalone study](benchmarks/6502-standalone-cost/README.md#what-repeats)
at `f754d871` measured one full materialization, form selection, layout
solve and encoding per program. The duplication occurs between the
selected core and the finished images.

| Estimated on Apple M4 Pro | TN at `$2C00` | Full Mr. Robot at `$3000` |
|---|---:|---:|
| Median compile time | 1.387 s | 2.637 s |
| XEX bytes before → after placement | 9,750 → 9,193 | 26,149 → 25,200 |
| First late optimization and cleanup | 15.5% | 18.9% |
| Rebinding procedures | 13.7% | 9.8% |
| Finishing the rebound program | 34.0% | 22.2% |

The percentages are [worker sample shares](benchmarks/6502-standalone-cost/profiles.csv).
The first percentage combines `late` and `cleanup`. The last covers
`finish_resume`, including finalization. **The first pass over the
unplaced program is the work we hope to remove.** The winning program
still needs its own late passes. Neither the entire placement share
nor the time inside `finish_resume` predicts the saving. TN still needs
about 587 ms to reach 0.8 s. Measure the remaining gap separately.

## Where to split preparation

[Core selection](../src/mir6502/selection.rs#L261) already freezes forms
and can revise them as inlining and other core edits win. At the
[last checkpoint before late optimization](../src/mir6502/mod.rs#L282),
keep the selected input and its resolved output together. The checkpoint
must still match the selected program and carry the original helpers
and configuration. Preserve the prefix, staging routines, counter homes,
inline obligations and the range source owned by
[emission preparation](../src/mir6502/mod.rs#L506).

Today [selection](../src/mir6502/mod.rs#L673) finishes the ordinary
program and builds its physical map. [Home selection](../src/mir6502/parameter_homes.rs#L82)
uses that result to propose an assignment to the retained input.
[Procedure placement](../src/mir6502/preparation/leaf.rs#L110) rebinds
that input and [runs the late passes again](../src/mir6502/preparation.rs#L348).
Planned emission defers byte encoding until selection.

| Path from the same selected core | Work before rebinding | Work after rebinding |
|---|---|---|
| Estimated | Finish ordinary image, discover and check proposal | Finish candidate, check both layouts and compare |
| Fixed late replay | Finish ordinary image, apply recorded assignment | Finish candidate |
| Fixed early replay | Apply recorded assignment | Finish candidate |

Both replay paths are private experiments. A separate checker compares
each candidate against the ordinary image. The compiler must never
publish an unchecked replay result.

## Milestone one — replay a known winner

### Capture the decision

Use the typed input checks in [Fixed replay](../src/mir6502/selection/fixed/workload.rs)
as a starting point. Its `fixed_assignment` hook sees a **trial** before
final validation. Stage that input, then retain it only when
[the selector accepts it](../src/mir6502/parameter_homes.rs#L530) and
its branch survives the outer choices. Report rejected trials, absent
proposals, guarded checkpoints and ambiguous final winners separately.
None supplies a winning assignment.

Record the exact entering core input, resolved core identity, origin,
runtime, goal, policy, helper list and configuration for matching. Key
the edits by routine and storage IDs. Include parameter and local homes,
register and zero-page lanes, handoffs and named reservations as one
assignment. Retain the typed proposed input for an equality check. Reject
an edit outside the supported changes. Never reconstruct choices from
diagnostic names, trace events, addresses in a listing or XEX differences.

The two replays intentionally have different late histories. Give the
assignment its own check at the common boundary. Keep the existing
ordered Fixed test intact for runs with identical schedules.

### Rebuild the candidate

Each arm starts a fresh request and independently selects its core.
Require identical entering choices, a valid checkpoint and an exact
match of the recorded inputs. Apply the assignment to that request's
own checkpoint input and compare the complete result with the proposal.
Only the choice crosses requests. The control supplies no ready-made
lowering, plan, executable, map, proof or acceptance flag to the builder.

1. Check reservations, storage ownership and the current placement
   allowance. Rebind the complete assignment through
   [procedure expansion](../src/mir6502/materialize.rs#L1622).
   Refresh callee facts, resolve helpers and verify the resolved core.
2. Revise this arm's current [frozen forms](../src/mir6502/emit/plan/linked.rs#L383)
   for the bound core. The early arm starts from the selected core's
   forms. The late arm starts from the finished ordinary reference.
   Check input identity and origin before revision. Count failure to
   revise as a miss. A fresh full solve would hide the cost under study.
3. Replay [inline path checks](../src/mir6502/materialize/inlining_replay.rs)
   and run the existing late optimization, cleanup, preservation and
   finalization sequence on the bound program with fresh history.
   Verify [installation](../src/mir6502/parameter_homes/inventory.rs#L269)
   and physical residence. Preserve the pairing of the placed input and
   executable through products, outlining, branch sharing and rotation.
   Do not submit placement again.

Check the bound core against a fresh expansion, and revised forms against
an independent full link, in untimed tests. Compare each arm with the
control at the common core, bound core, finished placement and final
artifact. Keep the ordering of shared decisions observable. The early
arm should have no ordinary late history.

### Validate the omitted reference independently

The checker keeps the ordinary input and its finished executable from
the independent Estimated run. For each replay, require that normal
discovery on this reference yields the same typed proposal. Run
[entering-home and relocation checks](../src/mir6502/parameter_homes/physical.rs#L176)
against that reference **and the actual replay candidate**. Resolve
each input and expanded program against its own map. Check fixed sharing,
numeric and machine observations, indirect writes, displaced storage,
helper scratch, lifetime and prior preservation obligations.

Require [the existing acceptance rule](../src/mir6502/preparation.rs#L206)
at the placement boundary. The routine inventories must match and the
packaged candidate must be strictly smaller than the ordinary image.
The comparison precedes subsequent whole-image choices. A tie, unknown
cost, failed proof or mismatch invalidates the experiment for that input.
Keep failures visible even if the final bytes happen to match.

### Measure the difference

Use one private release harness for all three paths. Capture the typed
choice in memory before timing. Give each measured request fresh
compiler state, alternate the order and reverse it in a second batch.
Include matching and installation in both replay arms. Measure from
the selected core through candidate finalization and separately time
the complete request. Report capture and independent validation separately.
Retain an ordinary CLI measurement for comparison with the
[six-run baseline](benchmarks/6502-standalone-cost/README.md#method-and-reproduction).

**Fixed late minus fixed early** estimates the benefit of omitting
ordinary completion, including any change in the cost of revising the
forms. **Estimated minus fixed early** also omits discovery and checks
performed by the independent harness. Report this as an optimistic
experiment. A deployable path must pay for its own decision and proofs.

Record wall and CPU time, allocation requests, peak live bytes and
the number of times each path enters late optimization and cleanup.
Separate ordinary work, rebinding, candidate work and final output.
Count regional expansions, selected blocks, relinks, callee visits,
proof replays and failures. Collect counters and allocation data outside
timed runs. Report every miss with its reason and the cost already paid.

Proceed to early discovery only if both controls reproduce their winners
and the paired saving survives reversed run order and exceeds variation
between identical runs. If revision from the earlier forms consumes
the saving, stop here and investigate the measured cost before changing
placement policy.

## Can the compiler make the decision early?

First compute a proposal in observation mode at the selected core.
Let ordinary Estimated finish and decide as usual. Compare the proposed
assignment, the reasons for exclusion, and the final verdict. Distinguish
no opportunity, missing evidence, a different assignment, a correct
prediction and a predicted win that lost. Track how much time and how
many saved bytes each case represents.

| Question | Evidence available early | Evidence still needed |
|---|---|---|
| Which objects may move? | Typed storage, ABI, address exposure, reservations, surviving calls and helper uses | Effects of late edits on actual accesses and displaced scratch |
| Which homes can coexist? | Selected core lifetimes, handoffs, call graph and candidate lanes | Preservation across actual calls, spills and all paths, including inline timing |
| Can moving storage change an observation? | Known absolute accesses, mandatory reservations and explicit machine effects | Observations of the old inline addresses and the new homes in their respective layouts |
| Will the assignment win? | Estimated access savings and pressure | Compatible routine inventory and proof of a strict packaged saving |

Use the [joint inventory](../src/mir6502/parameter_homes/inventory.rs#L208)
and [cross-call analysis](../src/mir6502/parameter_homes/cross_call.rs#L95)
to identify precisely which queries consume the finished program or
map. For example, a store removed by late cleanup can reappear when
rebinding restores canonical captures. Its destination must remain
unavailable to a caller whose value survives the call. A provisional
core map cannot stand in for the missing ordinary layout.

To omit that layout in a real compilation, prove that all relevant old
observations are invariant or conservatively excluded. Prove the cost
decision with an exact delta or bounds that guarantee the candidate
is smaller even after branch growth, helper changes, storage movement
and late cleanup. Check these proofs against independently completed
pairs before allowing them to decide. A local score or a history of
successful predictions grants no permission to move storage. If exact
evidence proves too expensive, keep the
[current comparison](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#one-cost-decision-and-one-fallback).

## Failure and work limits

Only the replay harness may carry a recorded choice between requests.
Before attempting an independent early decision, establish coverage
and reserve a legal way to
complete the ordinary path within the [existing work limits](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#work-limits-and-recovery).
If a proof is missing or recovery would exceed the allowance, continue
with normal Estimated from the untouched core. Count that case separately
from a failed early attempt.

An uncommitted candidate owns its plans, helper decisions, preservation
history, diagnostics and trace identity. On failure discard them together.
Restore the entering state and retain all work charges. Use only the
reserved continuation. Never retry a subset, replenish the comparison
budget or restart through B. Mandatory errors and writer disagreements
remain visible. If safe recovery cannot be established, the experiment
stays observational.

Keep [request-wide coverage](../src/mir6502/selection/work.rs) across
attempts. Do not spend work omitted from the first late pass on extra
candidates. Report changes to admission or ordering of surviving edits
as divergences. A successful early run on either control must keep one
full materialization, form selection, layout solve and encoding, with
no sizing walk, hidden full pass or fallback.

## Evidence required

Compare selected MIR, helper and ABI decisions, proof outcomes,
diagnostics, XEX bytes, occupied end, relocations, maps and listings.
Use the [standalone VM checks](benchmarks/6502-standalone-cost/vm.csv)
at the original origins. Require fresh captures from the same revision.
The measured controls give concrete regression checks.

| Control | Expected result |
|---|---|
| TN at `$2C00` | 9,193 bytes. Directory, panels, copy and menus pass. Initializing 64 files takes 639,458 cycles. |
| Full Mr. Robot at `$3000` | 25,200 bytes. First segment ends at `$9263`, below WorkFont. The first frame takes 3,669 play and 9,206 draw cycles. |

Exercise stale inputs, guarded checkpoints, overlapping reservations,
an observed old address, changed callee effects, invalid inline paths,
a branch crossing its short range and a size tie. Include a declined
proposal and a request without placement. Check identical behavior with
tracing disabled, truncated and complete. Keep sample-specific memory
boundaries in the tests.

Before enabling an independently chosen early assignment, repeat the
[standalone Estimated matrix](benchmarks/6502-persistent-procedure-analysis/README.md#standalone-timing-matrix)
for TN, full and practice Mr. Robot under `-O2`, `-O3` and `-Os`.
Include discovery, proofs and all fallback costs in end-to-end timings.
Require unchanged outputs and VM behavior, repeatable net improvement
and no repeatable slowdown on either control. Report progress against
0.8 s for TN and 3.0 s for the full game. Changing the default policy
remains a separate decision.
