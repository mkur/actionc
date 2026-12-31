# Persistent procedure analysis and incremental rebinding for MIR6502

30 December 2026 · Qualified · Modern Atari 6502 · Standalone only
· [Implementation plan](MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_IMPLEMENTATION_PLAN.md)
· [Procedure compilation](MIR6502_PROCEDURE_COMPILATION_DESIGN.md)
· [Call facts](MIR6502_CALL_FACT_CONTRACT_DESIGN.md)
· [Rewrite validation](MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md)

## Decision

**Analyze an immutable input once per policy within an output request.
When placement changes, repeat the work that consumed a changed fact.**
A procedure can keep its lowered operations while its operands move.
A validator can reuse callee summaries even when it must check every
physical access again.

Start with historical rewrite inputs and source-home analysis. Then
separate changes to a procedure's inputs from changes to the addresses
of its storage. Qualify local lowering and block selection independently.
The first experiment can pay off even if every moved frame still needs
fresh selection.

Keep the established search (B) as the default and independent control.
Develop under Strict and Estimated, comparing each with its own current
behavior. Hold candidate order, budgets, cost rules, chosen bindings,
ABI, runtime and public options fixed. This is a MIR6502 design. SemIR
and verified NIR supply the same facts. Emission retains ownership of
final addresses, fixups, maps, listings and bytes. All retained analysis
expires with the request.

## Qualified scope

The [standalone study](benchmarks/6502-persistent-procedure-analysis/README.md)
supports retaining plain rewrite summaries in Strict and Estimated.
The [branch](../src/mir6502/late_cleanup/preservation/summaries.rs)
owns the summaries. They stay separate from the frozen programs and
the records of successful physical checks. A successful ordered walk
may stage a bundle. Only adoption by the same request and snapshot
can publish it. No proof becomes valid merely because its summaries
are available.

Three experiments remain disabled. The resolved source-home borrow
saved one analysis per control. Exact layout observations covered
only two moved routines per control. The direct byte operand binder
avoided hundreds of selections in the full game, with very little
effect on total compile time. Each case still had to run the bound
tail and rebuild the final link. The existing policy and scope
boundaries remain in force.

## Baseline before persistent analysis

The [previous standalone measurements](benchmarks/6502-incremental-rewrite-validation/README.md#standalone-timing-matrix)
put Estimated at 1.739 s for TN and 3.320 s for full Mr. Robot at
`-O2` on the M4 Pro. Both already use one complete materialization,
form selection, layout solve and encoding. Repeated work remains
inside those limits.

| Estimated, standalone `-O2` | TN at `$2C00` | Full Mr. Robot at `$3000` |
|---|---:|---:|
| Plain rewrite summary builds in `RewriteInput` without shared storage | 28 | 17 |
| Routine evaluations in those builds | 3,948 | 2,771 |
| Source-home summary builds through `ResidenceCalls` | 18 | 12 |
| Routine evaluations in those builds | 3,942 | 2,544 |
| All non-diagnostic callee evaluations | 11,040 | 8,972 |
| Routine layout mismatches across regional trials | 53 | 70 |
| Regional block selections across all trials | 589 | 1,689 |
| Distinct selected block IDs | 398 | 890 |

The two analysis sites account for **71% and 59% of callee evaluations**.
Measure time and repeat inputs separately before estimating potential
savings. The [site breakdown](benchmarks/6502-incremental-callee-analysis/phases.csv)
uses `EDelta`, `request/other`, `late_rewrite.rs#54` and
`parameter_homes/calls.rs#29`. Both counts persist in the earlier
`EBoth` traces. The [current totals](benchmarks/6502-incremental-rewrite-validation/work.csv)
exclude diagnostic comparisons and already reflect the six pointer
proof hits on TN.

The [procedure counts](benchmarks/6502-procedure-compilation/work.csv)
cover the entire request, including rejected proposals. Each program
had one binding replay. The 53 and 70 mismatches count failures of the
local lowering guard. Separately, the regional linker expanded its set
of changed routines 8 and 25 times because frames moved. These counts
can overlap. Attribute each miss to its trial and compare fresh outputs
before deciding which work was redundant.

## What may survive a change

Each owner can reuse only the result it has validated.

| Owner | Result it can retain | Work still owed |
|---|---|---|
| Immutable MIR revision | The complete callee facts for one analysis policy | Check current entry requirements, physical observations and prior guarantees. |
| Procedure store | Lowered routine, requested helpers and home bookkeeping | Compose the current program, allocate storage and validate interprocedural effects. |
| Block selector | Chosen forms and their typed references | Bind current operands, relax transfers and check entry, exit and timing assumptions. |
| Preservation history | A successful validation under the [existing family contract](MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md#validation-protocol) | Visit every decision in order and run all checks outside that contract. |

Extend the [existing revision owners](../src/mir6502/selection/revisions.rs).
A prepared output, a frozen late snapshot and an input to local lowering
belong to distinct phases. Use the actual immutable owner and typed
identity within that phase. A routine ID locates a procedure across
versions. It cannot identify its contents. Keep hashes, display names,
trace positions and source locations out of the proof.

A trial borrows the winner's published results and stages new entries
privately. Publish them with the winning version. A read-only check can
consume an entry without publishing one. Restoring even one rejected
routine creates a new input. On failure discard trial facts, replacement
bodies and forms together. Preserve the winner's history, plan and
diagnostics, and charge all work. Release results with their last live
owner. Avoid a request-wide table that keeps every losing program alive.

## Persistent analysis

### Start with the exact input to each replay

[Late selectors](../src/mir6502/late_rewrite.rs) already share a lazy
rewrite bundle through a live `LateProgram`. The [history](../src/mir6502/late_cleanup/preservation/snapshot.rs)
retains frozen MIR. Several validators reconstruct a fresh `RewriteInput`
on every visit. Let a replay borrow the plain rewrite bundle associated
with its exact snapshot. Materialize the bundle on first demand. Keep
the saved program immutable and the analysis separate from verification,
layout measurements and successful proof records.

Use the request owner and `LateSnapshotId` to find the bundle in the
current branch. Adjacent decisions can share it where the selected
snapshot of one is the entering snapshot of the next. Stage a first
result with the [pending updates](../src/mir6502/late_cleanup/preservation/records.rs).
Writing a lazy cell inside the shared snapshot during a trial would
also populate its siblings. A missing identity, a gap in history or
a foreign owner requires fresh analysis.

| Replay | Program supplying plain callee summaries | Inputs to check again |
|---|---|---|
| [Pointer retention](../src/mir6502/materialize/pointer_retention.rs) | **Selected** program, while applying the rewrite to the entering program | Current map, call writes, counter homes, settings and the complete reproduced program |
| [Register copies](../src/mir6502/materialize/register_copies.rs) | **Entering** program | Origin, protected memory, all potential readers and the complete reproduced program |
| [Pointer](../src/mir6502/materialize/pointer_load_sharing.rs) and [word load sharing](../src/mir6502/materialize/word_load_sharing.rs) | **Entering** program | Current memory, eligible routines and the replay result |

For example, TN rechecks each of two pointer-retention decisions five
times. In the first pilot, aim for **two summary builds and ten physical
replays**. A counter that loses its home on the fifth check must still
invalidate the decision. Passing the entering program's summaries to
pointer retention would change the proof even if both programs have
the same routine IDs.

Across these four families the [ordered checks](benchmarks/6502-incremental-rewrite-validation/checks.csv)
show 24 visits to seven decision positions on TN and 13 to five on
the full game under Estimated. That suggests up to 17 and eight repeat
builds to investigate within individual decisions. Count actual demands
by snapshot and caller before claiming savings. Separate cold calls,
repeated calls on the same input and requests from outside replay.

Keep `PointerBytePlusOne` on its qualified path. Exact maps and recorded
physical reads produced [zero register-copy hits](benchmarks/6502-incremental-rewrite-validation/README.md#register-copies).
Leave both experimental. Reusing the inputs to a proof can still help
when its physical answers change on every trial.

### Give source-home analysis its own lifetime

[ResidenceCalls](../src/mir6502/parameter_homes/calls.rs) constructs
an origin-sensitive bundle for source homes. First distinguish requests
from [cross-call planning](../src/mir6502/parameter_homes/cross_call.rs),
[spills](../src/mir6502/parameter_homes/spills.rs), [storage observations](../src/mir6502/parameter_homes/observations.rs)
and [verification](../src/mir6502/verify.rs). Account for other callers
separately. Group the 18 TN requests by immutable input, origin and
entry stage to find the actual opportunities.

Share only the immutable result of `analyze_for_source_homes` within
a matching scope. Keep the borrowed program, entry queries, handler
reviews, error vectors and proposed writes local to the consumer.
Start by passing one borrowed bundle to consumers of the same frozen
program. Require the same helper resolution state, origin, runtime,
stage and binding revision. A mutable program without a proven revision
gets a fresh solve. Run structural checks before residence validation.
Every verifier invocation still checks the supplied bindings and
current addresses. The independent verifier used for comparison always
builds fresh facts.

Keep [analysis policies](../src/mir6502/analysis/known_callees.rs)
distinct. A successful-return footprint can omit terminal paths that
matter to a rewrite. A source-home query can depend on fixed backing,
the origin and reviewed handlers. Neither a plain rewrite summary nor
a planned capture justifies an actual entry. If identical inputs are
rare, measure the remaining cost before designing an incremental
source-home solver. The existing [acyclic update](../src/mir6502/analysis/known_callees/incremental.rs)
covers plain rewrites only.

## Incremental rebinding

### Classify changes at the point of use

[Rebinding](../src/mir6502/preparation/leaf.rs) resumes from a core
checkpoint. It reruns allocation and prologue generation, looks up
local lowering, runs the interprocedural tail, resolves helpers and
revises the layout. There are two separate decisions about movement.

* The [procedure store](../src/mir6502/materialize/procedure.rs)
  skips its stored versions when [`matches_for`](../src/mir6502/materialize/layout.rs)
  finds a difference in origin, globals, statics, the routine's planning
  storage or ordinary storage bounds. This happens even when a specific
  lowering never used the changed address.
* The [regional linker](../src/mir6502/emit/plan/linked/regional.rs)
  adds owners of moved frames to the changed routines. Once a frame
  changes, `rebound` prevents block sharing inside that set. An unchanged
  block may still contain a concrete address chosen for its old frame.

First record the original reason for each miss. Independently lower the
replacement and classify what actually changed in the routine, helper
requests and home bookkeeping. At selection, distinguish unchanged
forms, changed operand bytes, changed instructions and changed control
flow. Include time spent in the interprocedural tail and final link.
Observe these comparisons outside timed builds.
Equal outputs from two sampled layouts establish an opportunity, never
a rule for future layouts.

### Reuse local lowering under explicit conditions

Keep the existing exact lookup as the fast path. For a planning-layout
miss, first require the same typed input routine **after** allocation
and prologue insertion, effective config, private boolean facts, source
zero-page reservations, origin and shared object definitions. A changed
register binding or prologue takes the existing lowering path. Begin
with a routine whose planning addresses shifted when a preceding
routine's frame shrank. Its own typed frame and code can remain equal.

Allow a second lookup only for routines whose layout reads pass through
a closed, typed interface. Record the owner, storage kind and ID, byte
offset and width, query and answer. Cover failed alternatives, negative
answers, terminating rounds and enumeration membership. An unclassified
read disables the second lookup. The [layout census](benchmarks/6502-core-layout-census/README.md)
can locate consumers, but tracing is optional and its coverage is partial.

| Use by the lowering code | Required evidence after movement |
|---|---|
| A concrete address participates in arithmetic, equality, ordering or generated MIR | Require the exact value, including absence. |
| A decision consumes only a disjointness or bounds predicate | Reissue the typed predicate on the new layout. Preserve every premise, including width and wrap checks. |
| An operation carries an unchanged symbolic storage reference | Preserve its owner, storage semantics, byte range and representation. Resolve it in the new layout. |
| A decision inspects aliases, absolute memory, machine expressions or other uncovered state | Run the existing lowering unless all observations have explicit coverage. |

For example, moving an ordinary two-byte local from `$4100` to `$4120`
can preserve the answer to “does either byte overlap `$A0/$A1`?”
Use the [ordinary storage bounds](../src/mir6502/materialize/layout/ordinary.rs)
only for covered roots. If the driver also took the low byte of
`$4100`, that answer changed. For a separate boundary test, a fixed
two-byte object at `$00FF` has only one byte in zero page.

Return the whole stored result on a hit. Install helpers in the same
program order and keep the original home tracking. On a miss compile
the routine once against the candidate layout. Associate each new
version with the layout or observations that produced it. Never install
a result obtained under a moved frame as an unconditional match for the
store's original layout.

### Recompute the contracts of the bound program

Start a new [callee scope](../src/mir6502/materialize/callee_scope.rs)
after rebinding. Initially run the full existing tail, including delayed
publication after remapping and the bounded conservative retry. Count
that work separately. A locally reusable routine can call another
routine whose new home now clobbers one of its live bytes.

If the tail remains costly, compare corresponding immutable stages
across the two scopes. Use a prior plain rewrite bundle only as input
to a checked update. Rebuild the candidate inventory and dependencies,
including removed calls, copied bodies and changed frames. Recompute
changed producers before callers. Stop propagation at equal answers
while replacing dependencies even on an equal result. Rebuild from
scratch on a cycle, unknown dependency or unsupported shared change.
Keep the candidate's first publication and subsequent
[contract checks](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#compatibility-between-old-and-new-guarantees)
local to its scope. The previous scope cannot confer a guarantee on
the new binding.

### Rebind operands before reselecting blocks

Start with an unchanged, non-machine block in a moved routine. Require
matching temps, operations, terminator and [block entry state](../src/mir6502/emit/plan/linked.rs),
including tail eligibility, indirect-call numbering, scaled offsets
and outlining context. The first eligible blocks have no references
to changed storage and no decisions that observed it. Keep the existing
block selection path for any block without complete evidence, including
trials that inspected an address and then omitted the instruction.

For a moved operand, retain a typed reference to its owner, object,
offset, width and use in the selected form. Distinguish references
already carried by the emitter from embedded numeric operands. Only
the former, or operands explicitly converted to such references, can
be rebound. Resolve them on a private candidate stream. Never search
for matching literal bytes. A reference records how to patch an operand.
It also needs evidence for every choice that could change the form.

| Change | Required action |
|---|---|
| An absolute load still uses the same form and only its address changes | Rebind the operand and check current aliases and any page-sensitive timing. |
| Zero-page eligibility, omission, addressing mode, helper sequence or outgoing state changes | Reselect the block and revisit dependent entries. Keep the existing decline for an open dependency. |
| A transfer moves across the relative branch limit | Recompute affected branch decisions and ranges through the regional solver. |
| Deferred data moves after code size settles | Revisit its users. Preserve the existing rejection on unsupported width, redirect or state changes. |
| Machine code depends on the current PC | Resolve it at the final address and rebuild observations. |

Retain outside-storage, helper, initializer and inventory checks.
Relink all references, rebuild protected memory, replay inline timing
and earlier decisions in order, and validate cleanup on the resulting
image. Removed accesses still need proof addresses without allocating
storage. A successful patch cannot authorize a different placement.

## Work limits and failure

Preserve the [request-wide limits](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#work-limits-and-recovery).
Keep the original [coverage checks](../src/mir6502/selection/work.rs)
for the routines and blocks the current policy would charge, even on a
new hit. Count actual compilations, selections and operand patches
separately. Otherwise an optimization could silently admit a trial
that the reference would decline. Include failed proposals and keep
the guard against assembling a second complete pass from partial ones.

Missing evidence takes the existing fresh path within the reserved
work. If the existing path cannot establish a legal result, decline
the optional proposal and restore the winner. Keep mandatory diagnostics
and writer disagreement visible. No retry through B or extra layout
solve follows from a miss.

## Evidence for adoption

Use the [Fixed workload comparison](../src/mir6502/selection/fixed/workload.rs)
with independent requests. First observe opportunities, then compare
each proposed hit with a fresh computation that cannot see retained
answers. Fresh results decide in shadow runs. Compare rejected trials,
the first failure and the next sibling as well as the final winner.
Run with journals disabled, enabled and truncated.

| Experiment | Evidence to advance |
|---|---|
| Frozen rewrite inputs | Demonstrate fewer builds on repeated decisions with identical summaries, check order and physical verdicts. Swap entering and selected inputs in a negative test. |
| Source-home inputs | Attribute builds to actual callers. Change origin, backing, handlers, entry stage and helper resolution independently. Verify unknown answers and terminal paths. |
| Local lowering | Move an unused frame slot, then change a consumed address or introduce an alias. Match fresh MIR, helpers and home tracking. Force a missing negative observation. |
| Bound contracts | Change a callee's writes, redirect an equal-exit call and introduce recursion. Match fresh propagation and rejection of broken guarantees. |
| Block selection | Compare fresh forms, ranges and relocations for an operand move, a zero-page crossing, both branch limits, deferred data and a PC-sensitive machine block. |

Measure each change independently against the preceding qualified
configuration. Use paired, warmed, untraced release runs, verify every
timed XEX and [repeat noisy or slower pairs](benchmarks/6502-whole-program-planning/timing.py).
Report lookup and reconstruction time, allocations, retained and peak
live bytes, RSS, work by reason and discarded work. If identical inputs
are rare or retaining facts costs more than recomputing them, stop that
experiment. Enable only changes with repeatable net savings and no
repeatable regression on the controls.

Repeat the [standalone matrix](benchmarks/6502-incremental-rewrite-validation/README.md#standalone-qualification)
for TN, full Mr. Robot and practice under both policies at `-O2`,
`-O3` and `-Os`. Require unchanged ordered choices, selected MIR,
proofs, diagnostics, observations, XEX, occupied end, relocations,
maps, listings and VM results. Require one materialization, complete
form selection, layout solve and encoding, with zero sizing walks and
selection fallbacks. Estimated must pass all nine cases. Track Strict's
two practice failures and three focused integration failures separately.

The [default decision](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md#24-decide-the-default-in-a-separate-commit)
remains separate. Keep the 0.8 s TN and 3.0 s full-game targets.
Distant inlining, loop rotation and size-oriented outlining require
their own code-quality work.
