# Whole-program planning for MIR6502

30 December 2026 · Experimental · Modern Atari 6502 · Standalone only
· [Implementation plan](MIR6502_WHOLE_PROGRAM_PLANNING_IMPLEMENTATION_PLAN.md)
· [Qualification and default decision](benchmarks/6502-whole-program-planning/README.md)

The [revised procedure design](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#order-of-decisions)
updates the decision order for standard standalone `-O2`. It settles
call choices before allocating homes and reserves a second build for
checked recovery. The comparison policy below describes the earlier
experiment.

**Plan calls and storage together, decide independent rewrites in the
affected routines, and normally build one program.** Reserve a second
complete build for a decision that genuinely needs two linked results.
Choose that decision after surveying the opportunities in the program.

This changes the selection policy proposed in
[Selection and layout before emission](MIR6502_SELECTION_AND_LAYOUT_DESIGN.md).
Keep its instruction forms, layout solver, checked writer and request-wide
work limits. Replace the rule that gives the first eligible request the
only comparison. The qualified standalone search remains the default
and the control for this experiment.

## Implementation and default decision

**Keep B, the established search with planned measurement.** Placement
priority passed the nine standalone workload checks. At `-O2` it missed
the TN host target and increased both size and directory time. Goal
ranking missed two practice gates at both `-O2` and `-O3`. Both policies
needed two builds on every substantial input. A private leaf parameter
and an independent forwarding win demonstrate the one-build case at
two origins. General one-build selection remains an objective.

The [request policy](../src/mir6502/selection/planning.rs) is private.
Leave `ACTIONC_MIR6502_SELECTION` unset for B. Build-time values
`observe`, `reserve`, `joint`, `local`, `priority` and `goal` select the
experiments. The earlier `budget` policy still supplies control C.
The [build records](benchmarks/6502-whole-program-planning/builds.csv)
identify the exact revisions for intermediate stages.

The following limits apply to the implementation of this design.

* The [call graph](../src/mir6502/selection/graph.rs) identifies direct
  users and callee components. A local pre-home change must reproduce
  the old expansion on the closed set of routines, including callees
  from both versions. Open calls, changed helper sets and escaping
  storage changes can prevent a decision. The compiler still recomputes
  whole-program contracts and copies MIR during these checks.
* [Joint assignment](../src/mir6502/parameter_homes/inventory.rs) uses
  access widths, capture and displaced scratch estimates to choose
  between competing bindings. Some configurations, including fixed
  sharing and ABI-only candidates, use the existing inventory. Only
  verified bindings and a strict packaged saving can win placement.
* [Regional selection](../src/mir6502/emit/plan/linked/regional.rs)
  reselects changed routines and affected deferred-data users. It
  relaxes changed transfers, rebinds addresses across the image and
  rebuilds physical observations. It returns an exact layout or declines
  the edit. There is no general interval cost model. The experiments
  excluded row addressing, SArgs and checked ranges from local pricing.
  The subsequent standalone path with initial zero-page placement supports
  [retiring the private SArgs helper](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#one-linked-decision).
  Row addressing can change storage or helper requirements. Checked
  ranges need an external range projection.
* [Deferred groups](../src/mir6502/selection/deferred.rs) require their
  own entering evidence. An earlier untracked change or missing
  checkpoint can leave a family ineligible. A linked offer can still
  fail its patched-byte check. The [ranking rule](../src/mir6502/selection/inventory.rs)
  keeps producer order for incomparable estimates. The measured
  candidates lacked comparable execution-path cycle estimates. This
  limits what the speed and balanced experiments can establish.

The first missing evidence in the game is a closed inline group for
caller 30 and callee 29. TN needs to preserve the captured comparisons
alongside placement. The [focused checks](benchmarks/6502-whole-program-planning/README.md#focused-checks-outside-the-workload-matrix)
also expose lost scalar, inline and loop wins. These results leave the
work limits and the public compiler interface unchanged.

The [procedure compilation proposal](MIR6502_PROCEDURE_COMPILATION_DESIGN.md)
plans calls and mandatory reservations early, prices optional homes
from symbolic instructions and tracks which facts each caller uses.

## What the two-build experiment taught us

The [standalone qualification](benchmarks/6502-selection-and-layout/README.md#standalone-qualification)
separates the cost of measuring a program from the cost of choosing one.
B uses planned measurement with the established search. The
[default build](benchmarks/6502-selection-and-layout/README.md#default-build-check)
reproduces B. C uses the same measurement with a shared two-build limit.
The times below use both medians from the [direct B–C pairing](benchmarks/6502-selection-and-layout/durations.csv).

| Standalone `-O2` on M4 Pro | Core builds B → C | Layout solves B → C | Median seconds B → C | XEX bytes B → C |
|---|---:|---:|---:|---:|
| Full Mr. Robot at `$3000` | 10 → 2 | 44 → 2 | 5.185 → 0.838 | 25,170 → 27,186 |
| TN at `$2C00` | 3 → 2 | 24 → 2 | 1.504 → 0.466 | 9,182 → 9,917 |

Two problems show up in the [work by caller](benchmarks/6502-selection-and-layout/by-caller.csv).
In B, leaf placement, cross-call placement and widened byte products
account for **25 of the game's 44 solves** (9, 8 and 8 respectively),
including work inside each trial. TN's cross-call placement alone accounts
for **10 of 24**. Limiting core builds leaves those inner comparisons.

In C, an inline group takes the comparison in the game. Captured
comparisons take it in TN. Both programs lose later independent choices.
The game's exclusive end moves from `$93AE` to `$9B8E`, 910 bytes past
the start of the [work font](../samples/mr-robot/machine.act) at `$9800`.
It fails in the VM. TN still works, but initializing a 64-file directory
takes 892,431 cycles instead of 638,758.

Placement is the first question to investigate. In the full game, B saved
257 bytes at leaf placement and another 693 at cross-call placement.
**The 950-byte saving depends on the earlier choices in B.** Changing
inlining changes calls, liveness, helpers and cleanup. Measure the effect
of placement again on each new reference.

## What to borrow from Oscar64

Oscar64's native 6502 compiler provides a useful division of work.

| Oscar64 source | Decision | Application to actionc |
|---|---|---|
| [Automatic inlining](https://github.com/drmortalwombat/oscar64/blob/f7bd3d5fccb34a0303fc542d67bb71c17069d1d8/oscar64/GlobalAnalyzer.cpp#L179-L281) | Walk the call graph from callees to callers. Estimate expansion from complexity, argument bytes and call count. Update caller facts when a call disappears. | Rank eligible inline groups and update their dependents before reserving storage. |
| [Fastcall placement](https://github.com/drmortalwombat/oscar64/blob/f7bd3d5fccb34a0303fc542d67bb71c17069d1d8/oscar64/GlobalAnalyzer.cpp#L431-L738) | Account for storage needed by callees and reuse a callee's parameter slot for an eligible forwarded argument. | Recognize handoffs and interference across an entire call chain. Preserve the Action! ABI. |
| [Automatic zero-page allocation](https://github.com/drmortalwombat/oscar64/blob/f7bd3d5fccb34a0303fc542d67bb71c17069d1d8/oscar64/GlobalAnalyzer.cpp#L61-L143) | Order eligible globals by weighted usage and fit them in the available space. | Prioritize competing private homes by the specific instructions and copies they affect. |
| [Procedure compilation](https://github.com/drmortalwombat/oscar64/blob/f7bd3d5fccb34a0303fc542d67bb71c17069d1d8/oscar64/Compiler.cpp#L519-L550) and [block placement](https://github.com/drmortalwombat/oscar64/blob/f7bd3d5fccb34a0303fc542d67bb71c17069d1d8/oscar64/NativeCodeGenerator.cpp#L74748-L74800) | Guard procedure compilation against re-entry and iterate over block positions inside assembly. | Concentrate repeated work in affected routines and in layout of a fixed program. |

Keep the scheduling ideas. Derive costs from actionc's own instructions,
ABI and optimization goals. In our [earlier study](benchmarks/6502-emission-study/PREDICTIONS.md),
weighted MIR operation counts missed eight winning late rewrites. A
zero-page density rule missed 22 placement wins. Neither score is a
safe reason to discard a candidate.

## One owner, three kinds of decision

The [MIR6502 driver](../src/mir6502/selection.rs) owns a plan for one
output request. SemIR continues to own language meaning. Verified NIR
supplies typed values, storage, control flow and conservative effects.
MIR6502 chooses target strategies. Emission binds addresses, relaxes
transfers and publishes the selected artifact. No new NIR form, lookup
into SemIR, public option or runtime convention is required.

```text
verified MIR6502 before home assignment
    ↓
summarize calls, uses, effects and storage constraints
    ↓
choose compatible inline groups, rewrites and home requirements
    ↓
expand and color routines, settle local choices and cleanup
    ↓
solve and verify the reference, retain its forms and proofs
    ↓
if needed, compare one unresolved alternative against that reference
    ↓
encode and check the winner
```

| Decision | Evidence needed | Work allowed |
|---|---|---|
| Which opportunities deserve analysis? | An estimate, known dependencies and conflicts | Walk typed summaries and rank candidates. |
| Can this edit enter the reference? | Every safety and profitability condition holds under all remaining choices. | Compare the affected forms and prove the boundary conditions. |
| Which unresolved proposal wins? | The family's complete comparison against the selected reference, with each side verified at its own addresses | One optional alternative for the entire request. |

A selector describes an edit and the evidence it needs. It cannot
resume the rest of the pipeline to find out what the edit costs. Keep
the [transaction](../src/mir6502/selection/transaction.rs) as the sole
authority to enter a complete evaluation. Separate registering a
proposal from spending the comparison.

### Information carried by the plan

* **Routine summary.** Keep typed routine, block, site and object IDs,
  call edges, argument lanes, effects, entry and exit requirements, live
  ranges, fixed observations, helpers and the facts each analysis used.
  Bind sites to the routine version that supplied them.
* **Proposed edit.** Identify the entering choice, changed sites,
  requirements, resources claimed or released, and affected consumers.
  Carry the family's existing proof and cost rules. Distinguish an
  estimate, a conservative bound, an exact delta and an unknown result.
* **Selected state.** Retain chosen edits, reservation owners, growth
  charges, and the inputs needed to replay each decision. Keep unresolved
  proposals as descriptions referencing shared input. Allocate a second
  complete program only for the chosen comparison.

Use the call graph in both directions. A changed callee invalidates
callers using its contract. A changed caller can remove the last use of
a body or helper. A changed home invalidates all users of that binding,
including unchanged instructions with a different physical meaning.
Index these dependencies when computing summaries. Where they cannot
be bounded, classify the decision as global. A routine ID, hash or equal
byte count alone cannot establish that a proof is current.

## Plan calls and storage together

### Decide which calls remain

Visit strongly connected components in callee-first order. Treat
recursion, unknown targets, callbacks, interrupts, opaque machine blocks
and indirect memory conservatively. Only structured contracts can narrow
their effects. Start with the [existing inline census and eligibility](../src/mir6502/materialize/inlining.rs).
Keep requested sites ahead of automatic ones, the existing group limits
and the per-site, caller and program growth allowances.

Estimate the cost of each group from argument setup, entry captures,
call and return sequences, duplicated body forms, extra temporaries and
possible helper changes. Credit removal of a body only when the last
required reference disappears. Distinguish static call counts from
execution frequency. An accepted expansion replaces its edges and
updates caller pressure, use counts and outstanding home requests.
Do this before allocating slots for the eliminated calls.

Use the [inline path evaluator](../src/mir6502/materialize/inlining_cost.rs)
on corresponding regions when forms and boundaries suffice. Check exits,
bypasses, helper order, kernel identity, timing and cumulative charges
under the [selected goal](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#scalar-leaf-inlining).
If allocation, relaxation or a retained body could reverse the result,
keep the call in the reference and register the expansion for comparison.
The reference must contain a complete placement for that call.

### Allocate from one inventory

Collect requirements before assigning optional homes. Give every byte
an owner and a lifetime. Reserve fixed source ranges, ABI lanes, runtime
and machine requirements first. Preserve the distinction between the
incoming ABI and where the callee keeps a value after entry. Use the
[private zero-page rules](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md) for
address control, exposure, word pairs and permitted overlap.

1. Establish which parameters need a cell, which can stay in registers,
   and which can hand their value to a descendant. Treat a whole argument
   frame, required captures and multi-byte lanes as a unit where the ABI
   requires it.
2. Record conflicts from simultaneous liveness, fixed uses, clobbers and
   [call-site facts](MIR6502_CALL_FACT_CONTRACT_DESIGN.md). A byte can
   serve unrelated lifetimes only with a proof for every intervening use.
   A free byte beside a reserved byte cannot satisfy a word request.
3. Rank competing legal uses by saved loads, stores and transfers,
   addressing widths and spill costs. Charge displaced users and any
   required preservation. Prefer the existing binding on a tie, then use
   stable IDs. Keep inline memory when a required fact is missing.
4. Bind actual scratch and spill identities after expansion and coloring.
   Discover [eligible spills](../src/mir6502/parameter_homes/spills.rs)
   on that coloring. Recompute affected call summaries and check the
   resulting instructions. A spill number from another build conveys
   no right to its old address.

For example, consider a word passed through two wrappers to a leaf.
If each wrapper ends by passing the same two bytes onward, the
[handoff analysis](../src/mir6502/parameter_homes/handoff.rs) can check
each edge. An eligible handoff may avoid a capture and reload. If one
wrapper reads the word again after the call, its call is no longer
terminal. The live word needs a preservation proof or separate storage.
An independent handoff further down the chain can still qualify.
Inlining the leaf removes its edge and requires fresh analysis of the
wrapper.

### Make one placement proposal

The [current inventory](../src/mir6502/parameter_homes/consolidation.rs)
can combine a cross-call plan that covers the leaf bindings exactly.
Otherwise it can choose the leaf proposal before considering the value
of a conflicting cross-call binding. Simply moving this selector earlier
would keep that limitation.

Construct a fresh assignment from the common input. Resolve incompatible
requests before coloring. Keep disjoint leaf and cross-call improvements
together when their proofs compose. For a conflict, choose one legal
binding and recompute its dependent captures, clobbers and reservations.
Never splice two separately colored frames. If feasibility depends on an
intermediate physical map that will not exist, omit that assignment.

Keep the [placement cost and rollback rules](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#one-cost-decision-and-one-fallback).
Use the reference's actual map to finish discovery. A placement requiring
two finalized images competes for the global comparison. Require matching
routine inventories, successful relocation and replay, and a strictly
smaller packaged image. A previously accepted leaf binding belongs to the
reference. An unmeasured leaf proposal provides no size credit. Record
displaced requests so qualification can detect a valuable leaf choice
lost by combining placements.

This leaves a concrete obstacle to one build. To move a placement into
the reference, show that unchanged regions retain their forms and
bindings, derive the exact packaged difference from the affected regions
and discharge every physical obligation for both placements. First
check that evidence against independently finalized images. Until those
checks qualify, a placement estimate can only influence priority.

## Make repeated work local

Extend [the existing suffix comparison](../src/mir6502/emit/plan/linked.rs)
to a region with known entry and exit conditions. It currently handles
only a few trailing single-block routines. The useful generalization is
to prove what happens **outside** a changed region.

1. Select both forms starting from the same incoming machine state.
   Include the prologue, captures, spills, flag-dependent omissions and
   transfers they affect. Continue through successors until the outgoing
   register, flag, memory and control-flow facts agree at every boundary.
2. Account for all users of changed lengths and addresses. Include
   branches spanning the edit, page penalties, deferred storage, machine
   expressions, width changes, padding, helpers and packaging. Use the
   [layout service](../src/mir6502/emit/plan/linked.rs) for these facts.
   A fixed instruction width alone says nothing about a moved observer.
3. Return an exact delta where effects outside the region cancel. A
   conservative interval can settle a threshold only if the entire
   interval gives the same answer and the family accepts a bound.
   Unknown effects or an obligation for two actual maps require the
   global comparison. An unknown alias with no possible proof excludes
   the edit outright.
4. Apply the family's own rule against the immediately preceding choice.
   Record its evidence and charge. If a later edit breaks that evidence,
   recheck the affected decisions or decline the later edit. Preserve
   [late store cleanup](MIR6502_LATE_CLEANUP_DESIGN.md) after the last
   consumer rewrite. A deleted store need not free a byte of storage.

For example, the [X forwarding controls](benchmarks/6502-selection-and-layout/README.md#first-planned-measurement)
replace an absolute reload with a transfer to X. The usual saving is two
bytes. A repeated load into Y can make the saving zero because the
transfer changed flags. With a zero-page reload the edit can even grow
by one byte. Select forms through the affected Y load before pricing it.
If the exact linked delta is zero, a strict saving fails even when a
different routine shrank. The call's input, exit and physical proofs
remain separate requirements.

The same principle applies to pre-home edits. For instance, copy
forwarding can destroy the read a scalar capture needs. Record that
conflict before committing either one. Two disjoint edits can share
analysis if their proofs remain valid in both orders. Two edits using
the same helper cannot both claim its removal.

Bound this work as well. Visit each eligible group once in stable
dependency order. Keep the existing family limits. Process changed
regions together when they overlap and stop reconsideration when a
dependency escapes the supported region. Count all routine expansions
and form selections, including rejected local choices. Repeatedly
visiting the whole program one routine at a time counts as a full pass.

## When to use the second build

Freeze a verified reference with every independently justified decision.
Use its map to complete discovery of placements and linked edits. A
deferred request must still match this reference. Discard stale requests
or update their summaries before ranking. No request has spent the
comparison yet.

For the first experiment, use the following deterministic priority.

1. Prefer a feasible placement that removes captures or shortens
   accesses across calls. This can cover several routines in a single
   decision with an established whole-image acceptance rule.
2. Otherwise rank unresolved proposals by the [optimization goal](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#choosing-between-legal-candidates).
   For size, prefer greater estimated packaged savings. For speed,
   prefer larger savings on comparable execution paths within the growth
   allowance. For balanced, prefer improvements in both dimensions.
   Keep the existing family order for incomparable estimates, then use
   stable routine and site IDs. Preserve inline preferences within their
   family.
3. Spend nothing if there is no eligible comparison. Reserve once,
   immediately before the chosen evaluation. A placement resume, helper
   rebuild, direct aggregate change, outline, branch sharing or loop
   rotation all draw on the same allowance.

Placement priority is a hypothesis to measure against goal-based ranking
alone. Ranking never supplies the required approval. Do not combine
unrelated unresolved proposals to spend the allowance once. A helper
choice that requires an independent comparison cannot use a placement
saving to pass its own test. If the alternative changes the call graph,
derive its homes and affected local choices again under the same rules.
It cannot nominate another alternative.

For example, suppose an inline group still needs a linked path check,
two independent register rewrites pass locally, and a cross-call
placement needs a new map. Keep both register rewrites in the reference.
Under placement priority the call remains, and only the placement
competes. Recheck both rewrites under the proposed bindings. If either
proof fails, keep the reference. The inline group stays deferred even
after a loss. Record why it missed the comparison.

| Work per standalone request | Target | Maximum on the experimental path |
|---|---:|---:|
| Complete core materializations | 1 | 2 |
| Complete instruction form selections and layout solves | 1 each | 2 each |
| Full encodings | 1 | 2 when comparison requires patched bytes |
| Emitter walks for sizing | 0 | 0 |

Relaxing branches within a fixed program is part of one solve. Changing
block order or extracting a new helper changes the program. Charge work
at entry, even on failure. Keep the counters independent of tracing,
cache hits and elapsed time. Report how often the second build is needed.
If every substantial input requires it, the one-build objective remains
open even when all limits hold.

## Verification and recovery

Keep the [selected input and its materialized result](../src/mir6502/preparation.rs)
together with the origin, goal, runtime, helper bindings, reservations,
forms, costs and ordered proof history. Never use an invalidated
checkpoint to enter placement. Before freezing the reference, leave
out any optional edit whose safety still depends on a speculative
layout. Such an edit can compete against the frozen reference.

* Verify the selected MIR and actual call contracts on each side.
  Check historical references against their own entering maps and
  replacements against their new maps. Rebuild physical observations
  and replay relocation, lifetime, stack and earlier preservation
  obligations. Check machine blocks at the final PC.
* Enforce known memory reservations, fixup ranges and occupied extent
  separately from XEX length. A program's use of a numeric address as
  a work area need not declare an exclusive region to the compiler.
  The font boundary is a workload check. Never infer a reservation
  from a sample name, symbol spelling or arbitrary integer literal.
* Reject a failed optional proof, unresolved cost or losing alternative
  as a unit. Retain the exact reference with its charges, diagnostics
  and artifact. There is no subset search, new allowance or restart
  through the established search. Mandatory failures keep their normal
  diagnostics. A plan and writer disagreement is a compiler error.
* Encode only the selected forms unless a linked comparison needs actual
  bytes. Reuse an already checked winning encoding. Verify all positions,
  lengths, relocations, ranges, listings and proof hooks before publication.

## What would justify changing the default?

First run planning as an observer alongside B. Capture estimates before
the existing decision and compare them only where the entering choice
matches. Require identical decisions, diagnostics, proofs and artifacts.
Check every claimed exact delta and bound against the full measurement.
Classify missing evidence separately from predicted losses. A single
unsound bound blocks that use of the model.

Then isolate each policy change in separate standalone builds.

| Comparison | What it establishes |
|---|---|
| C versus reserving the comparison for existing placement | How much the order alone costs, including cases where the leaf plan excludes cross-call choices |
| Existing placement versus a fresh joint assignment with the same priority | Savings, lost bindings and proof failures attributable to planning storage together |
| Joint planning before and after extending local comparisons | Which inline, capture, helper and cleanup wins survive without another complete build |
| Joint planning and local comparisons with and without placement priority | Whether placement merits priority over other unresolved choices |

Trace the selected baseline, producer, affected routines, dependencies,
conflicts, estimated and proven costs, rejection reason and first changed
decision. Count summary updates, routine visits, full passes, layout
iterations, encodings and replays. Compare allocations, peak live memory
and paired untraced release timings. Report unsupported coverage separately
and choose any existing fallback path before starting a new evaluation.

Use focused cases for a forwarded word live across a call, a reserved
byte splitting a pair, changed callee effects, a recolored spill, a
disappearing helper, conflicting captures, branch limits, page crossings,
an equal-size loss and rollback after encoding. Include independent
early and late winners plus a case where **no** second build is needed.

For qualification, repeat the [nine standalone controls](benchmarks/6502-selection-and-layout/README.md#reproduction)
at `-O2`, `-O3` and `-Os`. Compare to B at identical origins and settings.
Require equivalent observable behavior and diagnostics, all ABI and
verification checks, and review of each size, occupied memory or cycle
regression. Run the [full and practice game checks](../tools/vm-runtime-tests/tests/mr_robot.rs)
including initialization, state, pixels and frame limits, and the
[TN workloads](../tools/vm-runtime-tests/tests/tn_dispatch.rs) including
directory, panel and copy cycles. A fast compilation of an unusable
image fails qualification.

Keep the M4 Pro `-O2` targets of **3.0 seconds for full Mr. Robot** and
**0.8 seconds for TN**. Publish code quality and work alongside time.
If the remaining linked comparisons still crowd out important wins,
identify the missing local evidence before revisiting the work limit.
