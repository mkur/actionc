# MIR6502 selection and layout before emission

30 December 2026 · Standalone qualification · Modern Atari 6502 · Standalone scope
· [Implementation plan](MIR6502_SELECTION_AND_LAYOUT_IMPLEMENTATION_PLAN.md)

**Choose a program before writing its bytes.** Build one complete program
and allow at most one competing version for the entire compilation. Let
most optimizations compare concrete instruction sequences in the affected
routines. Resolve address-dependent choices on a compact description of
the program. Encode the selected result once in the common case.

This replaces the proposed second round of technical speedups as the next
design priority. Keep the [existing analysis improvements](MIR6502_COMPILER_PERFORMANCE_REFACTOR.md)
and [bounded selection](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md)
as the reference. Defer further cross-trial caching until the new workload
is measurable.

## Qualification status

The [standalone comparisons](benchmarks/6502-selection-and-layout/README.md#standalone-qualification)
qualify form-based measurement with the established search. The shared
budget remains experimental. It meets the work limits but drops important
placement and cleanup wins. Full Mr. Robot fails in the VM with that policy.

The general recorder keeps selected addressing forms, symbolic fixups and
block-local ranges. Widths drive branch relaxation. Machine blocks are
selected at their final PC and a change in deferred storage invalidates
dependent selections. All fixups must check before publication. Inline
path costs read selected forms. Outlining, sharing and rotation still
inspect actual patched bytes. The emitter retains the last word on
relocations, byte counts and output metadata.

The experimental owner is created per standalone output request. Its
reservation state survives tracing being absent or truncated. Core entry,
solve and encoding check that state independently. Reuse requires an
identical verified program and origin. A new ordered layout, outline or
transfer plan spends a comparison. Physical observations are reconstructed
for the caller's own history. Final range events are attached to the
winning snapshot even when its plan was built for a cost query.

In the original budget experiment, local pricing covers X forwarding
within up to four trailing single-block routines of at most 64 operations
each. At least one earlier routine must remain unchanged. Frames, helper inventory and control flow
must match. Machine blocks, deferred data and uncertain extent prevent
this shortcut. A price never substitutes for the selector's exit,
physical-memory or per-routine proof. Pre-home edits and inline groups
requiring new allocation remain global requests. A pending scalar capture
can veto copy forwarding that would destroy its named-read evidence.

An inline or captured-comparison win can exclude all home changes. A
residence conflict keeps one eligible proposal, and a recolored spill
without evidence for its prior address must stay in memory. No subsequent
selector can reopen the allowance after a loss.

The [whole-program planning experiment](MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md)
keeps these work limits and revises how the comparison is assigned.
It extends local selection to interior routines and coordinates call
and storage choices before ranking unresolved decisions. Placement
priority now passes the workload checks. The [new qualification](benchmarks/6502-whole-program-planning/README.md)
keeps the established search because of remaining cost and quality losses.

## What multiplies the work

The [M4 Pro measurements](benchmarks/6502-compiler-performance/README.md)
show a 31.2% reduction in allocation requests for full Mr. Robot and 29.4%
for TN. Compile times fell by 10.7% and 10.1%. The search did the same work
in both compilers. Resuming candidate images still accounted for 46.9%
and 43.5% of worker samples respectively, including work inside the resumes.

| Standalone `-O2`, build H at `b95bc4a2` | Full Mr. Robot at `$3000` | TN at `$2C00` |
|---|---:|---:|
| Median wall time | 5.478 s | 1.560 s |
| Core materializations | 10 | 3 |
| Pipeline attempts | 75 | 44 |
| Whole-program emission invocations | 44 | 24 |
| Inner emission probes | 376 | 144 |

These are nested counts. A [pipeline attempt](../src/mir6502/trace.rs)
can return its input unchanged. A single [emission](../src/mir6502/emit.rs)
can revisit every routine several times while placing deferred storage
and relaxing branches. Only one XEX reaches the user.

The game enters the core once for the baseline, three times for inlining,
three for other optimization families, twice for placement and once for
byte products. TN has a baseline, one family and one placement. Each
[placement resume](../src/mir6502/preparation.rs) can run late selection,
cleanup and finalization again. This explains how TN can request 24
emissions from three materializations.

| Reason for entering the emitter | Game | TN | Evidence the caller needs |
|---|---:|---:|---|
| Cost comparison | 14 | 10 | Changed routine costs and any required image bound |
| Physical map | 12 | 6 | Object, access, machine and execution ranges |
| Late cleanup cost and layout | 8 | 4 | Final size and replay of earlier safety proofs |
| Inline image | 4 | 0 | Exact instructions, calls and exit paths |
| Candidate finalization | 6 | 4 | A recoverable selection and, for the winner, the artifact |
| **Total** | **44** | **24** | |

To reproduce the breakdown, use the two standalone `-O2` jobs in the
[benchmark driver](benchmarks/6502-compiler-performance/workload.py).
Keep `events.jsonl` before the temporary trace directory is removed.
In a complete [event stream](MIR6502_PHASE_TRACING.md), group each
`attempt-start` for `emission` by its immediate parent's purpose. The five
purposes in table order are `cost`, `physical-map`, `late-cleanup-cost-and-layout`,
`inline-image` and `final-artifact`. Check the sum against
`emission_invocations` in the manifest. The ratios depend on the input
and optimization goal.

Two [earlier experiments](MIR6502_EMISSION_MEASUREMENT_DESIGN.md#priority-and-decision)
constrain the design. Suppressing byte writes left the expensive instruction
walks in place. [Simple predictions](benchmarks/6502-emission-study/PREDICTIONS.md)
based on weighted MIR operations missed eight winning late rewrites.
We need fewer complete alternatives and one authoritative description of
how their instructions will execute.

## Who decides what

SemIR and NIR keep their existing contracts. MIR6502 owns target strategy,
including addressing forms, registers, ABI, helpers, homes and legal
rewrites. Layout is an emission service that binds the selected forms to
addresses. The writer owns the final instructions, data, patches, maps,
listings and proof hooks. All three consume typed IDs and facts. None
needs source names, printed operands or a second semantic lookup.

```text
verified MIR6502
    ↓
discover legal edits and storage requirements
    ↓
choose compatible edits and homes for one program
    ↓
materialize routines and select concrete instruction forms
    ↓
solve layout and check the complete selection
    ↓
encode the winner and publish its verified artifact
```

The [selection driver](../src/mir6502/selection.rs) already separates
search from fixed evaluation. Extend that rule through
[linked image selection](../src/mir6502/mod.rs). An optimization can
return an edit, its dependencies and a cost question. It cannot call a
continuation that compiles the rest of the program to answer the question.
Only the driver can authorize a complete alternative.

### A budget for one compilation

| Work | Proposed steady state | Bound on the converted path |
|---|---|---|
| Core materialization | One | Two including the reference |
| Complete layout solves | One | One per complete program, at most two |
| Whole-program encodings | One | Two including recovery or a required byte-level comparison |
| Full emitter walks to estimate layout | Zero | Zero |

The allowance belongs to the entire output request. Inline groups,
optimization families, placement, byte products, direct aggregates and
final layout edits all share it. A rejection consumes its slot. A nested
selector cannot obtain a fresh allowance. Use deterministic order and
typed IDs for ties. Elapsed time, trace settings and cache hits never
change the decision. A complete walk that reselects instruction forms
for every routine counts as a full build even if it writes no bytes.

1. Establish a legal reference using the ordinary mandatory lowering and
   locally justified choices. Retain the verified input and the evidence
   needed to finish it. A recoverable reference can be a resolved plan.
   Construct an executable only when a consumer genuinely requires bytes.
2. Admit local edits in dependency order before freezing the reference.
   Record the assumptions behind each acceptance. If a later edit
   invalidates one, recheck it or reject the conflicting edit. Reserve
   the second slot for one proposal needing an exact global comparison.
   A change to block order alone consumes another layout solve even if
   it needs no core lowering.
3. If several choices need independent comparisons, choose one in the
   existing deterministic priority order. Combine choices only when the
   family contract allows one joint comparison or each separate obligation
   can be established. Otherwise keep the reference choice for the rest.
4. Validate the complete proposal once. On a decline restore the reference.
   No subset search, new placement trial or restart from source follows.

This is a proposed change to optimization policy. A profitable combination
may disappear when intermediate candidates stop competing. The quality
checks below decide whether the budget is viable.

For example, suppose a cross-call placement needs the reference's actual
addresses and a new materialization. It consumes the second slot. A later
loop rotation requiring a fresh linked comparison must then decline, even
if placement lost. If no placement proposal qualifies, the rotation can
still compete. Record the opportunity that was passed over so its effect
on generated code can be measured.

## Price the affected code

Move form selection out of the byte-writing parts of
[`emit_op` and `emit_routine`](../src/mir6502/emit.rs). Each selected
routine describes ordered blocks of concrete operations, data and labels.
Keep the representation private to MIR6502 and emission. It needs no new
source or NIR form.

* Each operation records the instruction and addressing mode, typed
  operand or fixup, length, processor-state transition and timing facts.
  Keep the originating MIR site for diagnostics and debug ranges.
* Represent conditional transfers with their permitted encodings,
  fallthrough edges and target IDs. Record the conditions for zero-page
  forms, alignment, inline data, helper calls and machine relocations.
* Use one definition of each form for measurement and writing. Preserve
  the decisions currently made with [tracked processor state](../src/codegen/tracked_emitter.rs).
  Recompute through the next point where the incoming state is proved
  identical. If the affected region cannot be bounded, widen to the
  routine or decline the local comparison.

Keep three kinds of answers separate.

| Answer | Permitted decision |
|---|---|
| Exact local delta | Decide a routine-local rule when all affected forms and boundary facts are known. |
| Conservative range | Decide only if every possible result satisfies the rule or every result fails it. |
| Unknown or overlapping ranges | Request the shared comparison if available, otherwise leave the edit out. |

For a strict size win, the candidate's upper bound must be below the
reference's lower bound. Equal bounds can satisfy a non-growth rule.
Include frame storage, new helpers, newly occupied zero page and any
affected transfers in the relevant cost. Never infer a smaller XEX
from a smaller block alone. The [writer's length rule](../src/codegen/output.rs)
owns packaging. Keep occupied address space distinct from file length.

For cycles, compare the same execution paths. Account for taken branches,
page crossings, index ranges, calls, returns and bypasses. Keep the
[goal rules](../src/mir6502/goal.rs) and each family's stricter limits.
Check occupied extent as well as file size for size decisions. Preserve
balanced thresholds and charge growth for speed only with the required
cycle evidence. A local estimate cannot establish alias safety, stack
safety or a timing guarantee.
Keep the [inline evaluator](../src/mir6502/materialize/inlining_cost.rs)
on patched bytes until the planned forms reproduce its path evidence.

### A branch that only fits after shortening

Suppose a conditional transfer at address `P` uses an inverted branch
and an absolute jump, five bytes in total. There are 127 fixed bytes
between that sequence and a forward target. Testing a two-byte branch
against the old target gives a displacement of 130. In the short form
the target moves back three bytes and the displacement is 127, which
fits. One more intervening byte would require the long form.

The layout solver must evaluate the changed positions. A local size table
alone cannot settle this choice. Alignment, a second conditional branch
or a deferred object can change the answer again.

## Plan storage and rewrites together

The [current placement selector](../src/mir6502/parameter_homes.rs)
starts with a finished executable. Some leaf and cross-call decisions
already [share a trial](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#consolidating-leaf-and-cross-call-placement-trials).
Extend that idea to the point where reservations are chosen. Use the
same resource inventory for parameters, locals and compiler scratch.
Keep the separate legality rules for each kind of storage.

1. **Before materialization**, collect call edges, argument lanes, fixed
   addresses, source and machine observations, exposed objects, helper
   requirements and register constraints. Rank legal pre-home edits and
   inline groups using the information available at this stage. Account
   for cumulative growth and retain the original callee where required.
   An estimate can set priorities. It cannot certify an inline path.
2. **Choose homes** in deterministic order. Reserve mandatory ABI lanes
   first. Keep word pairs, complete argument frames and required captures
   intact. Coordinate callers and callees using per-site lifetimes and
   [call contracts](MIR6502_CALL_FACT_CONTRACT_DESIGN.md). A volatile
   access, unknown call, pointer write or opaque machine block keeps its
   conservative effects. Decline placement when disjointness is unknown.
3. **After expansion and coloring**, assign eligible
   [spills](../src/mir6502/parameter_homes/spills.rs) from the remaining
   pool. Discover them on this materialization. A spill ID from another
   coloring carries no authority. Resolve helpers and check actual entry
   requirements, changed descendants, handler effects and affected callers.
   An invalidated placement checkpoint stays invalid.
4. **Before binding addresses**, apply compatible late edits. Record which
   accesses were removed and what must still hold after movement. Keep
   [private-store cleanup](MIR6502_LATE_CLEANUP_DESIGN.md) after the
   transformations that can remove the last read. A deleted instruction
   need not free a storage byte.

Use the reference layout for discovery when an edit needs concrete
addresses. Check that edit again against the new layout. Decline any
edit that requires a third complete layout. Placement cannot restart
the inline search, and a widened product cannot trigger a fresh sequence
of placement trials.

### Example decision for forwarding an argument in X

The [X forwarding selector](../src/mir6502/materialize/argument_staging/x_forwarding.rs)
uses a physical map, routine costs, callee summaries and a final image
comparison. Treat those as four distinct questions.

* Check the original access, register and flag proofs at the call site.
* Select forms for the affected blocks. Reject a proved increase in
  routine bytes or home bytes immediately. Preserve the existing
  [separate non-growth checks and strict XEX saving](../src/mir6502/materialize/address_values.rs).
* If branch movement makes the image saving uncertain, the proposal
  competes for the one complete comparison. An unrelated saving from
  placement cannot satisfy the forwarding rule.
* At the selected addresses, replay the rewrite against the original
  references and verify the callee entry and exit obligations. A smaller
  candidate that now aliases an observed byte loses.

This is a useful first test of the boundary. It exercises local pricing,
physical evidence and a whole-image requirement in one existing selector.

## Solve layout without running the writer

For each fixed program, build an ordered description of storage, blocks,
inline data, helpers, machine code and any outlined sequences. Each region
has a size or a finite choice of sizes and dependencies on addresses.
The [current layout code](../src/mir6502/emit.rs) defines the reference
semantics for storage placement, branch choices and diagnostics.

1. Place fixed and inline storage. Start with conservative transfer forms.
   Compute block positions from lengths. Bind deferred storage from the
   resulting code extent and evaluate address-dependent forms.
2. Reconsider affected branches and address uses when a position changes.
   Include self-enabling branches, both tests of compound conditions,
   fallthrough, alignment, zero-page eligibility and signed relocation
   addends. Iterate over positions and alternatives. Never call
   `emit_routine` to discover a length.
3. Retain the current convergence guards during migration. Check the
   final assignment again, including displacement, operand width, address
   overflow, overlapping ranges and every fixup. Missing or unstable facts
   disqualify an optional proposal. A required failure retains its
   diagnostic. Count iterations and visited regions within each solve.
4. Produce the resolved forms, block and instruction positions, call
   sites, storage intervals, machine and execution ranges, symbols,
   occupied end, payload size and relocation obligations. Derive physical
   maps from this result. Resolve each consumer's ordered historical
   references afresh, as [current measurements](../src/mir6502/emit.rs)
   do. Recheck [relocation](../src/mir6502/parameter_homes/physical.rs)
   and [late preservation](../src/mir6502/late_cleanup/preservation.rs).

Branch shortening inside a fixed program belongs to layout. Changing
block order, extracting a shared sequence or introducing a jump target
is a selection decision. Charge [outlining](MIR6502_GENERALIZED_OUTLINING_DESIGN.md),
[branch sharing](MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md) and
[loop rotation](MIR6502_LOOP_LAYOUT_DESIGN.md) against the shared budget.
Retain their linked size, stack, reach and timing checks.

## Commit and recover

Keep the reference and at most one proposal. Each owns its input, verified
MIR, origin, runtime, configuration, helper bindings, reservations, resolved
forms, costs and proof history. Replace the eager executable in
[`SelectedPlacement`](../src/mir6502/preparation.rs) with that recoverable
state only after it can reproduce the artifact. A changed input invalidates
dependent evidence. No proof crosses an edit by matching a routine ID,
generation number, byte count or hash.

Before selection, check the candidate's actual obligations at its own
addresses. Keep the existing verifier boundaries. Where placement requires
strict improvement, compare packaged sizes with the same routine inventory.
On an invalid proposal, failed optional proof or unresolved comparison,
discard the proposal as a unit. The reference keeps its reservations,
removed stores, costs, physical facts and diagnostic order.

The writer consumes the resolved forms in order, binds labels, writes and
patches the payload and produces the public maps, listings, source ranges
and proof hooks. Check actual positions, lengths and relocations against
the plan before publication. A discrepancy is a compiler error. Never
publish bytes justified by a different layout. If a valid candidate was
already encoded for a mandatory comparison, retain its artifact on selection.

## How to qualify the change

Separate the mechanism from the policy so a different winner cannot hide
a measurement bug.

| Question | Required evidence |
|---|---|
| Can the plan describe today's program? | Run it alongside the current path with decisions fixed. Compare instruction forms, positions, paths, costs, physical ranges, relocations, diagnostics, listings, maps and XEX bytes. Any discrepancy blocks that conversion. |
| Can selectors consume the plan? | Replace one request kind at a time. Keep decisions and outputs identical. Check that real emitter walks disappear, including inside rejected proposals. |
| Can the compiler consider fewer programs? | Enable the shared budget separately for evaluation. Record every omitted opportunity, changed winner and reason. Compare runtime behavior, linked size, occupied memory and cycles against the current compiler for each goal. Review regressions individually. |

During migration, unsupported forms use the established path selected
before the affected work. Report that coverage separately. Running the
old search again after an unsuccessful new search would defeat the bound.
Keep the current policy as a differential control until the new policy
passes quality review. The [public optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#public-interface)
remain unchanged.

Use the [nine standalone controls](benchmarks/6502-compiler-performance/controls.csv)
and [paired timing procedure](benchmarks/6502-compiler-performance/README.md#reproduction).
The current benchmark checks identical output and work. Keep those
checks for the reference. For policy experiments record both artifacts
and decisions separately. Require equivalent observable behavior and
diagnostics, all ABI and safety proofs, and an explanation of every
size or cycle regression before changing the default.

Exercise both successful and losing placement choices, equal sizes,
invalid proposals, a successful edit followed by rollback, changed callees,
machine relocations, page crossings and the signed branch limits.
Include the [game VM checks](../tools/vm-runtime-tests/tests/mr_robot.rs)
and [TN panel and file-copy checks](../tools/vm-runtime-tests/tests/tn_dispatch.rs).
Compare frame costs and TN workload cycles as well as output size.

Publish materializations by reason, routines actually lowered, alternatives
considered, full layout solves and iterations, regions revisited, actual
encodings, whole-program instruction walks, proof replays and fallback
reasons. Record wall time, allocations and peak memory alongside those
counts. The M4 Pro intermediate goals remain **3.0 s for full Mr. Robot**
and **0.8 s for TN** at `-O2`. The work bounds are design targets. Their
effect on time and code quality still needs measurement.
