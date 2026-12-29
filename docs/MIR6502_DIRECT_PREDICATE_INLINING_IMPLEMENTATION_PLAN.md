# MIR6502 direct branching on known return values

Implemented · 29 December 2026 · [Design](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md)
· [Inline contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining)
· [Boolean lowering](MIR6502_GENERALIZED_BOOLEAN_LOWERING_DESIGN.md)
· [Optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#scalar-leaf-inlining)

[Completed measurements](benchmarks/6502-direct-returns/README.md)
compare ordinary expansion, direct branches with all stores retained
and the bounded omission proof. The six slices below describe the
implementation and its acceptance checks.

**Evaluate the caller's comparison for each known return byte.** Cover
literal byte and enum returns as well as Boolean expressions. First
preserve the exact public result on every path. Measure that form before
proving any store unnecessary. The [`Pick`](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#a-byte-or-enum-example)
and [`Walk`](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#what-a-direct-branch-buys)
experiments use hand-assembled candidates. Only the linked selector can
establish a win for the complete caller.

Use six commits, each with its focused tests. Keep all changes within
modern Atari MIR6502 on both runtimes. Preserve the existing inlining,
peephole and Boolean switches, `INLINE` preference, ABI of callable
routines, group order and trial budgets. Add no public switch, IR form,
selector family, whole-program analysis pass or second linked trial.

Reuse the retained [loop register build B](benchmarks/6502-loop-registers/README.md)
as **A**, the ordinary expansion control. All 42 [input digests](benchmarks/6502-bounded-selection/inputs.csv)
and 12 B [image digests](benchmarks/6502-loop-registers/images.csv)
matched when this plan was prepared. Use a separate work directory
with A pointing to `build/loop-registers/B`, a copy of `inputs.csv` and
the four work-local Action! inputs. Preserve the controls and recheck
the inputs at collection. Keep unrelated workspace edits identical
across builds. Save release builds of `actionc` and `actionc-emit` as
**B** after slice 3 and **C** after slice 5.

## 1. Prove known returns and match the caller's test

Start from the [classified leaf](../src/mir6502/analysis/leaf_routines.rs).
Require the declared scalar byte result, exact ABI destination and
coverage of every reachable return. Produce one of two descriptions.

- **Constant exits.** Use `return_values` and verify the terminal store
  for each return block. Record its ID and exact byte. Accept only byte
  immediates or representable `ConstU16` operands in byte stores. Preserve
  the existing acyclic CFG and byte parameter limits. One dynamic exit
  disqualifies this form. Enum identities are already checked by SemIR
  and [lowered to U8](../src/nir/facts.rs#L162-L165).
- **Boolean exits.** Factor the single-parameter template proof out of
  [`clone_leaf_count`](../src/mir6502/analysis/boolean_returns.rs).
  Preserve the ordinary value estimator's capture and result checks.
  Use the complete comparison tree proof for virtual exits 0 and 1.
  Admit a single pure comparison under the same operand rules. Handle
  an exclusive byte move into the store, including an identity conversion
  on an enum result. Reject casts that change width or bits, extra uses
  and unaccounted operations.

After [leaf and caller eligibility](../src/mir6502/analysis/leaf_routines.rs),
inspect the current accepted caller once per candidate group. Use a
cheap call/compare/branch shape check before building a
[pre-home snapshot](../src/mir6502/analysis/prehome.rs). For each site
record the original block and operation, captured arguments, logical
result, comparison operator, operand order, literal, successors and
declared slot.

- Require byte arguments with the original capture order, one bound byte
  result at return offset zero, no additional results and an adjacent
  unsigned byte compare against a byte constant feeding `BoolValue`.
  Require distinct plain edges with no arguments.
- [Evaluate the test](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#route-a-known-byte)
  for each exit in the original operand order. Keep the byte and chosen
  target separately. Use the same evaluation for Boolean results. Leave
  all-to-one mappings on the existing path to preserve exit correspondence.
- Prove each captured input reaches the call and remains available to
  the new tests. Require exclusive result-to-compare and compare-to-branch
  flow, including edge uses. Check machine liveness at the split and exits.
- Require all sites in the group to qualify. Keep the existing expansion
  for a mixed group. Discard site evidence on a change of caller or
  generation. Do not retain references into a mutated block vector.

**Exit** — Unit-test the six unsigned comparisons in both operand orders
over all byte pairs. In the [inline trial tests](../src/mir6502/materialize/inlining_trial_tests.rs)
cover equivalent byte and enum functions, nested AND/OR, repeated return
bytes, several sites with different tests, and synthetic equivalents of
the [three game callers](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#why-a-single-site-grows).
Reject dynamic operands, partial coverage, mixed consumers, masks,
intervening operations, uncertain definitions, live flags and unsupported
ABI shapes. Existing estimates, trial counts and winners remain unchanged.

## 2. Expand and price direct branches with all stores retained

In [Boolean materialization](../src/mir6502/materialize/boolean_returns.rs),
separate `wire`'s tree traversal from the operation used to emit a leaf.
Preserve existing lowering for returns, assignments and ordinary branches.
The [inliner](../src/mir6502/materialize/inlining.rs) needs fresh byte
compare temps and `BoolValue` branches. Emitting flag tests or fused
compares here would make `caller_supported` reject later groups.

- Plan once against `current` before automatic estimation. Use the same
  plan for pricing and construction, including requested groups that
  bypass the automatic estimate. Work on the existing candidate copy.
- Retain the original block ID, parameters and evaluation prefix. Replace
  only the call, comparison and terminator. For literal exits reuse the
  cloning and parameter remapping in `expand_planned`. Keep internal edges,
  actual captures and terminal stores. Redirect cloned returns directly
  to the precomputed successors. Omit the result continuation and copies.
- For Boolean exits substitute the captured byte for each parameter
  read. Route OR on false and AND on true to the next test. End in two
  private blocks publishing 1 and 0, each jumping to its mapped successor.
- Distinct bytes that select one target must retain distinct writes.
  Keep unrelated predecessors out of the stores. Preserve fixed
  reservations, allocate checked IDs and remove only obsolete definitions.
  Record new block origins and one site per original call.
- Rebuild CFG and temp-flow evidence. Check live-ins, producer references
  and `verify_program` at `PreMaterialization`. A shape failure uses the
  existing value path before measurement. A failed trial leaves the
  winner intact. Preserve mandatory diagnostics.
- In [`Image::estimate_growth`](../src/mir6502/materialize/inlining_cost.rs)
  account for capture, the cloned CFG or comparison tree, transfers and
  all retained stores. Count shared blocks once per site. Credit only
  identifiable replaced work once. Keep the generic transport credit
  on the ordinary path. Preserve the existing unknown-cost behavior,
  per-site margin, requested priority and cumulative limits.

**Exit** — Inspect expanded MIR for one evaluation per argument, the
exact byte on each path and no result join or retest. Include a shared
successor, backedge, exhausted IDs and two eligible callees in one caller.
Compare `select::<true>` with the full-search `select::<false>` for decisions and
returned programs. Both use the new expansion. Use A to check ordinary
expansion. Retain the existing one-site `Either` value win, two-site
loss, later-winner and search-window controls.

## 3. Explain linked decisions and qualify the retained stores

Extend the [linked cost walk](../src/mir6502/materialize/inlining_cost.rs)
and [phase trace](MIR6502_PHASE_TRACING.md) without changing the decision.
Identify the expansion form, original site, exit, byte, target and
result write. Match these records to `inline-growth-estimate`,
`goal-comparison` and `inline-selection` by
attempt and group. Separate proposed and selected work, caller growth,
signed image delta, occupied extent and budget charge.

For a missed timing threshold record the first original region and exit,
site count, old minimum, new maximum, relocation penalty and required
saving. For lost correspondence, unmatched calls or incomplete walks
report the failing check and available IDs. Preserve the balanced early
exit. Keep detail lazy and verify tracing leaves the artifact unchanged.
A zero credited saving is inconclusive when the walk reports `Uncertain`.

In [`inline_scalar`](../tools/vm-runtime-tests/tests/inline_scalar.rs)
run all 256 inputs on both runtimes with automatic and requested calls.
Batch input values per compiled image. Compare with inlining disabled.
Check the byte and enum `Pick` probes, a single comparison, a nested
tree and side-effecting arguments. Use `INLINE` for the five-block case
where 3 and 9 select the same edge and 255 selects the other. Keep its
automatic counterpart as a body-limit control. Observe `$A0` on the
shared edge before another call. Verify the selected destination, exact
byte, stack balance and retained leaf. Confirm an actual inline win
for each source of known results. Keep volatile and machine
barrier controls on their existing paths. Exercise short, relaxed and
page-crossing branches. Verify the four-cycle balanced threshold per
site, size and occupied-extent rules, and speed limits.

**Exit** — Save B and collect its 12 images using the jobs in slice 6.
Trace practice and full `-O2` with the
[extended decision collector](benchmarks/6502-direct-returns/decisions.py).
Check `Jump` and `Walk` reach the
direct trial and `TryClimb` retains value expansion. Compare their linked
decisions with A, including unrelated regions of the same caller. Record
whether the remaining cost comes from the stores, control flow, placement
or a failed timing proof. Keep these records for slice 6. Do not weaken
the selector or try a second form after a loss.

## 4. Prove an independent overwrite inside the caller

Extend the [result-store contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining)
only for the [proved exception](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#when-may-a-result-write-disappear).
Start each return path with its store retained. Walk from its mapped
caller successor while the missing byte could still differ. Use a bounded
worklist over typed program points and [effects](../src/mir6502/analysis/effects.rs).
Require every path to reach an independent, unconditional definition
before any possible observation. At this stage stop conservatively at
calls and routine exits.

- Check reads before writes, including read-modify-write, implicit
  operands and overlapping byte ranges. Account for absolute aliases,
  high bytes, indexing and wrapping. Reject unknown pointer observations,
  volatile access, barriers, opaque effects and uncertain backing.
  A possible or conditional write cannot discharge the obligation.
- Treat all proposed omissions as absent. Credit only definitions that
  cannot themselves disappear through another expansion. Unresolved
  cycles, unknown transfers and exhausted work limits keep the store.
  Share evidence only within this immutable candidate.
- Record a decision and first blocker per exit. Reuse an identical
  successor query only for the same slot and context. Until omission
  succeeds, preserve each distinct value. Remove just the proved store
  and any empty transfer block, preserving earlier computations on
  that path. Adjust the estimate by exactly the work removed. Keep
  one candidate for the entire group and all ordinary ABI obligations.

**Exit** — Test all, some and no writes retained, including two distinct
bytes observed at one successor, another successor with an independent
overwrite, a missing overwrite at a merge, an overlapping word, a
loop-carried read and mutually dependent omissions. Compare
observable outputs with B. Require evidence in the selected code for
each omission. Check all byte inputs and both runtimes again for the
new forms.

## 5. Follow bounded call and return paths

Extend the same walk to closed native paths using the
[call facts](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#guaranteed-definitions-on-return)
available before materialization. Check entry observations before any
guaranteed result definition. Follow a transparent call to its continuation
when it can return with the old byte intact. Protect promised outputs on
return and follow all possible caller continuations, including forwarding
and tail calls. Keep call and return contexts distinct.

Use the current program's typed call edges. Build any reverse lookup
lazily, only for a qualifying group that reaches a return. Bound visited
states and depth, record work and stop on missing evidence. Retain stores
on open entries, unknown callers, recursion, callbacks, unproved handler
paths or unresolved memory effects. Never substitute planned home facts,
a previous image's physical summaries or a declaration for an actual
definition. If an independent proof cannot survive later selection, keep
the store. Recompute for subsequent groups after an accepted change.

**Exit** — In [callee VM tests](../tools/vm-runtime-tests/tests/callee_facts.rs)
and unit tests cover a caller read after return, multiple callers, tail
forwarding, a read before a callee's own result write, a transparent
callee, one escaping path and an exhausted walk. Check that later groups
cannot invalidate earlier omissions. Trace through `MoveAcross` and
`PlayTick` where possible and report the first blocker where coverage
ends. Keep the safe B form on unproved exits. Save C.

## 6. Measure gains and update the contracts

Run the focused MIR6502 unit tests as each slice lands. Include constant
returns, Boolean analysis and lowering, comparison branches, inlining, costs, callee
facts and replay. Run `mir6502_direct_comparisons`, `mir6502_leaf_inline_cli`
and [`mir6502_phase_trace`](../tests/mir6502_phase_trace.rs). In the
[VM crate](../tools/vm-runtime-tests/Cargo.toml) include `inline_scalar`,
`call_predicates`, `comparison_values`, `callee_facts` and `mr_robot`.
Verify LF and CRLF through changed fixture and listing paths. Broaden
the [backend checks](../AGENTS.md#backend-test-scope) if results warrant it.

Reuse the [four-case image collector](benchmarks/6502-boolean-lowering/images.py)
at `-O2`, `-O3` and `-Os` for B and C. Collect **24 new images** in total,
including the B measurements already made. Compare A → B for direct
branching and B → C for omitted stores. Separate trial results from
changes to selected images.

| Case | Required comparison |
|---|---|
| Practice and full standalone at `$3000` | Trace all three `Ladder` callers, check actual instructions and linked cycles by exit, preserve the `PublishSlot` X loop and zero retries, check glyphs, frame budgets and clearance below `$9800`. |
| TN cartridge and standalone at `$2C00` | Compare digests, occupied extent, work and throughput. Explain every changed image or new trial. |

At `-O2` A took 10.246 s for practice and 11.583 s for the full game.
Both used three inline trials, ten materializations and 44 emissions.
The [baseline trace](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#why-a-single-site-grows)
charged 9 bytes for `Jump` and 12 for `Walk`, with signed image changes
of +8 and +12 bytes. Compare those quantities separately.

Use [serial CLI timings](benchmarks/6502-bounded-selection/measure.py)
with `--builds ABC --cases robot-standalone robot-full tn-cart tn-standalone`.
Rotate order after warm-up, take three timed rounds and repeat noisy
pairs. Verify each XEX against its own listing build. Report medians,
ranges, lines/s and the gap to 250–500 lines/s. Separate code quality
from compile time. Making an existing trial win need not remove a
materialization. Compare inline trials, materializations, emissions,
layout probes, retries and proof work.

Report the byte and enum probes separately from the application matrix.
Compare their linked instructions and per-input cycles against A and
an ordinary call, including any growth outside the affected region.
Keep earlier value consumers and [enum typing](../tests/enum_routines.rs)
unchanged.

**Exit** — Publish inputs, reproduction steps and linked results. Update
the design, [Boolean note](MIR6502_GENERALIZED_BOOLEAN_LOWERING_DESIGN.md),
inline contract, trace reference and index. Require demonstrated wins
for constant and Boolean exits, no lost existing wins and no unexplained
code, timing or compiler-work regressions. If the additional proof yields no useful
omissions or costs more than it saves, retain the measured store-preserving
implementation and document the blockers. Keep the broader matrix and
both PAL progressions in [consolidated release qualification](MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification).
