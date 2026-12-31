# Persistent procedure analysis and incremental rebinding

30 December 2026 · Modern Atari 6502 · Standalone
· [Design](MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_DESIGN.md)
· [Previous results](benchmarks/6502-incremental-rewrite-validation/README.md)

**Preserve the decisions and remove work inside them.** Keep Strict
and Estimated private. B remains the compiler default. Compare each
policy against its own qualified behavior, including the existing
pointer proof hits and shared histories. Keep public settings, ABI,
origins, runtime, NIR and selection order fixed. Commit each slice
after its focused standalone checks.

## Implementation status

All seven slices are complete. The [standalone report](benchmarks/6502-persistent-procedure-analysis/README.md)
records the work, elapsed time, memory and qualification of each option.
Only reuse of frozen rewrite summaries is enabled in the two private
procedure policies. B remains the compiler default.

| Slice | Result |
|---|---|
| 1 | The [input census](../src/mir6502/analysis/known_callees/census/homes.rs) separates consumers, full MIR, origin and entry stage. |
| 2 | [Branch-owned facts](../src/mir6502/late_cleanup/preservation/summaries.rs) reduce TN pointer-retention builds from ten to two. All ten physical checks still run. |
| 3 | [Source-home borrowing](../src/mir6502/parameter_homes/calls/bound.rs) saves one build per control. Keep it experimental. |
| 4 | [Frame observations](../src/mir6502/materialize/layout/reads.rs) permit two hits per control. Recompute the bound tail. Each had only one binding replay. |
| 5 | The [operand binder](../src/mir6502/emit/plan/linked/regional/operands.rs) rechecks byte forms and typed relocations. Keep ordinary selection enabled. |
| 6 | [Independent requests](../src/mir6502/selection/fixed/workload.rs) matched for both programs and policies across all journal settings. |
| 7 | The [audit](benchmarks/6502-persistent-procedure-analysis/persistence_report.py) checks reservations, actual work, images, physical checks and VM observations against the previous release. |

## 1. Establish independent controls

Extend the [Fixed workload driver](../src/mir6502/selection/fixed/workload.rs)
and request counters. Attribute source-home builds to consumers and
compare exact program contents, origin and entry stage in an untimed
census. Record the upper bound on identical inputs. Count physical
checks separately from summary demands. Use independent requests for
reference, shadow and reuse. Journal state cannot enable reuse.

## 2. Retain rewrite facts on the accepting branch

Use the request and immutable late snapshot IDs. Stage cold results
until the ordered walk succeeds and the owning proposal adopts them.
First target pointer retention, then register copies and pointer and
word load sharing. Preserve the selected versus entering distinction
and run physical checks on every visit. Leave experimental physical
proof strategies independent.

Check that a failed obligation, untracked history, foreign request,
changed counter or alias cannot borrow a verdict. Compare complete
facts with a fresh solver. Confirm that ten pointer-retention checks on
TN require two builds, and attribute the other hits to actual callers.

## 3. Share source-home analysis where ownership permits

Use the census to find repeated immutable source-home inputs. Start
with the narrowest shared borrow. Keep entry queries, handler reviews,
mutable caches and verifier checks local. Never substitute plain
rewrite facts. Test changed origin, backing and stage. If matching
owners are rare, stop after measuring the opportunity. Avoid copying
whole programs to manufacture identity.

## 4. Separate layout changes from lowering changes

Attribute misses in the [procedure store](../src/mir6502/materialize/procedure.rs)
to changed typed inputs and changed layout. Compare fresh local
outputs, helper requests and home bookkeeping. Preserve the original
work reservations. Pilot a second lookup with a closed set of layout
dependencies and fail closed for unknown reads. Require exact answers
where concrete bytes matter and preserve all bounds and classifications.
Keep the fast path for identical layouts.

Test an unrelated movement, a consumed address change, absence and
changed bindings. Recompute the bound tail and all entry and earlier
call obligations. Measure tail cost independently. Attempt checked
cross-scope updates only if repeated eligible stages justify them.
Keep the conservative retry and fresh fallback.

## 5. Separate block selection from operand binding

Observe fresh selection on the [regional path](../src/mir6502/emit/plan/linked/regional.rs).
Count reference selections and actual work separately. First reuse
unchanged blocks with complete evidence, then pilot rebinding of a
typed operand in a fixed form. Require exact entry and outgoing state.
Reselect on unsupported accesses, hidden decisions or changed forms.
Keep machine blocks, branch relaxation, deferred data, relocation,
execution protection, helper inventory and timing on their current paths.

Test a moved operand, zero-page boundary, changed entry, omitted
instruction and machine or deferred reference. Compare the regional
link against independent selection including ranges and relocations.
Keep the existing coverage and rejection rules on every hit.

## 6. Compare the complete request

Exercise both procedure policies on TN at `$2C00` and full Mr. Robot at
`$3000` with disabled, enabled and truncated journals. Require identical
typed choices, ordered checks, failures, selected MIR and outputs against
the independent reference. Cover rejected trials, stale inputs and
sibling recovery. Run the affected standalone library, integration and
VM checks. Record known control failures separately.

## 7. Measure and decide

Time warmed alternating untraced release runs. Compare one option at
a time, verify each XEX and apply the [repeat rule](benchmarks/6502-whole-program-planning/timing.py).
Measure work, allocations and peak live memory separately. Report
attempted and avoided operations by owner and reason. Disable options
that miss their work target, cost more than they save or regress a
control. Do not spend saved work on additional trials.

Qualify the selected settings against the reference on TN, full game
and practice at `-O2`, `-O3` and `-Os` under both policies. Compare
decisions, proofs, XEX, diagnostics, output metadata, images and VM
observations. Require one materialization, complete form selection,
layout solve and encoding, no sizing walks or fallback, and unchanged
admission, binding and relink counts. Publish measurements and update
the design and this plan. Keep the [default gates](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md#24-decide-the-default-in-a-separate-commit)
unchanged.
