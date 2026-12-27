# MIR6502 implementation plan for generalized outlining and tail merging

Implemented · 25 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Release qualification](../../../benchmarks/6502-generalized-outlining/README.md)
· [Design](../../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md)
· [Existing outliner](../../../MIR6502_ADDRESS_OUTLINING_DESIGN.md)
· [Current machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)
· [Release baseline](../../../benchmarks/6502-direct-zp-qualification/README.md)

## Delivered slices

The selector is enabled under the existing optimized size gates. The
[qualification report](../../../benchmarks/6502-generalized-outlining/README.md)
compares the release images and records the remaining limits.

| Slice | Commit | Result |
|---|---|---|
| 1 | `93f2fe8c` | Physical operation ranges and typed instruction evidence |
| 2 | `3c19c550` | Bounded matching and conflict selection |
| 3 | `b16be704` | Retained same-routine returns and jumps |
| 4 | `1d17caa7` | Compatible returns across routines |
| 5 | `f8948dc8` | Scalar leaves with original call witnesses |
| 6 | `f0ac8191` | Shared prefixes ending in a direct jump |
| 7 | `6215e366`, `df14fb4f`, `e9b8de67` | Combined execution, replay, tracing and admission checks |
| 8 | `c3130163` and this report | Release matrices, controls, relocation and VM measurements |

Implementation uses an ordered map keyed by the complete sequence.
There is no hash collision path. The priority queue holds upper bounds
on remaining savings. Recompute the disjoint set when a group could win.
This avoids a reverse index and retains deterministic tie breaking.
The selector still uses one linked decision. It does not retry subsets.

## Scope of the plan

**Keep one linked decision for all sharing.** Extend the existing
[`-Os` selector](../../../../src/mir6502/mod.rs#L733) after placement and product
selection, before loop layout. Reserve the existing address groups first.
Commit each slice separately. Keep the two preparation slices output-neutral.

| Slice | Deliverable | Production checkpoint |
|---|---|---|
| 1 | Typed operations and physical instruction ranges | Existing address decisions and work counts |
| 2 | Bounded matching and conflict resolution | New groups exercised by tests only |
| 3 | Common endings within one routine | A tail-only program shrinks without an appended helper |
| 4 | Common returns across routines | Same return ABI and distinct callable entries |
| 5 | Straight-line leaves | Every new call has a surviving original stack witness |
| 6 | Helpers ending in a direct jump to the original callee | Same callee depth and original continuation |
| 7 | Combined execution, relocation and failure tests | All forms coexist in one plan and survive layout replay |
| 8 | Release qualification and documentation | Publish the measured gains, refusals and costs |

Use the [existing gates](../../../../src/mir6502/outline.rs#L430) for every new
form. Preserve the source programs, verified MIR, ABI, runtime providers
and public options. Keep indirect and indexed memory operations, volatile
and hardware accesses, machine blocks, stack instructions and memory
read-modify-write instructions out of generic matches. The existing
address recipes retain their own rules. Defer call-containing tails,
nested calls, helper-to-helper calls and sequences spanning blocks.

## Baseline and acceptance

Use clean release binaries from `1439b743` and matching inputs for the
[32 cases](../../../benchmarks/6502-direct-zp-qualification/images.csv). Keep the
address-only compiler as the external comparison throughout. Inside the
compiler reuse the image entering outlining. An empty plan takes zero
trials. A nonempty plan gets at most one combined finalization.

For slices 3–6, compare each new form with its predecessor, both alone
and alongside the original address groups. Run the focused execution,
relocation and trace checks from slice 7 as each form becomes available.
Keep an unproved form confined to tests. Reserve the full mixed-program
exercise and release comparison for slices 7 and 8.

| `-Os` at `$2C00` | XEX cart / standalone | Copy buffer cart / standalone | Existing address helpers / sites |
|---|---:|---:|---:|
| TN | 9,135 / 9,149 | `$5A83` / `$5A91` | 4 / 33 |
| TNDBG | 11,981 / 11,995 | `$65A1` / `$65AF` | 5 / 46 |

In the [TN experiment](../../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#what-tn-establishes)
the three proposed forms contributed 39, 168 and 79 cartridge bytes.
Some sites lack the required proof. Another 197 bytes came from deferred
forms. Use these figures to explain misses and overlap. Require independent
positive fixtures for each form and never use a sample name, size or
frequency in selection.

## 1. Retain the evidence needed by a generic site

* Use one cheap typed prefilter for [`Proof::retain`](../../../../src/mir6502/outline.rs#L446),
  direct-call recording in [`emit_routine`](../../../../src/mir6502/emit.rs#L2375)
  and discovery. Remove the dependency on finding two existing address
  recipes for generic evidence. Cover both [initial preparation](../../../../src/mir6502/mod.rs#L696)
  and [resumed product trials](../../../../src/mir6502/preparation.rs#L259).
  Retain the winning placement and preservation history only.
* Extend `MirEmissionSummary` and [`LinkedLayout`](../../../../src/mir6502/preparation.rs#L95)
  with compact operation ranges, real terminator kind and extent, and
  instruction boundaries for potentially eligible blocks. Use routine
  ID, block ID, operation index, count and terminator participation as
  the stable key. Keep offsets local to each converged layout. Collect
  evidence independently of phase tracing, without an extra emission.
* Bind complete typed operations to exact instruction descriptions.
  Start with reviewed register operations, immediates and direct ordinary
  byte loads and stores. Record input requirements, register and flag
  effects, ordered memory effects and scratch definitions. Include the
  logical object, owner where applicable, lane, addressing mode and
  physical home. Index fixups by operand and normalize the relative
  position, kind, typed target and signed addend. Derive identities from
  MIR and the selected layout. Keep names and listing syntax diagnostic.
* Stop at missing evidence, zero-byte operations, partial expansions,
  internal control flow, split fused comparisons or a dependency on
  unproved emitter state. Preserve the specialized indexed recipe's
  existing zero-byte producer handling.

**Exit check** — Exercise a tail-only routine, a no-address caller, a
resumed placement and a program with no candidates. Distinguish a real
`RTS`, an omitted fallthrough, a jump shortened to a return and a call
already emitted as a tail jump. Check ranges and relocation coverage
with tracing off and on. Match existing XEX files, listings, maps,
address bindings and finalization counts.

## 2. Build the combined plan under test

* Extend [`Plan`, `Body` and `Site`](../../../../src/mir6502/outline.rs#L87) with
  explicit retained-tail, returning-leaf and final-call bindings.
  Keep the retained site and its private label separate from appended
  bodies. Distinguish a surviving witness, a replaced final call and
  a jump requiring no additional stack. Preserve the old address-only
  plan builder's ordering, label names and estimates.
* In [discovery](../../../../src/mir6502/outline.rs#L285), intern the reviewed
  instruction records and index windows up to 16 whole operations per
  start, counting a terminator as one. Stop at block and unsupported
  boundaries. Require reachability, a single entry at the start, an
  exact exit and no interior branch, callable or data reference. Confirm
  full equality after lookup, including live inputs, flags and fixups.
  Build control-flow, dominance, entry and call information once per owner.
* Reserve the complete selected address spans, including producers,
  witnesses and required paths. Reject inconsistent physical records.
  For ordinary overlapping alternatives maintain a reverse index from
  occupied operations and byte intervals to affected candidates. Exclude
  unproved occurrences before pricing and take disjoint occurrences in
  stable site order. Reserve the first eligible copy of a common ending.
* Use the [three cost formulas](../../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#three-ways-to-share-code)
  with checked arithmetic. Require two or more sites and positive savings.
  Select by decreasing saving, then common ending, leaf, final call,
  instruction key and site keys. Reprice affected groups as conflicts
  remove sites. Freeze the result once. Avoid all-pairs matching, per-group
  emission and subset retries.

**Exit check** — Test the builder independently of the production
selection switch. For two occurrences reject lengths 3, 7 and 6 and
accept 4, 8 and 7 respectively. Cover the 16-operation boundary, a
forced hash collision, shuffled input, competing suffixes, changed
anchor, lost second site, protected calls and numerical overflow. Reject
equal operand bytes with different owners, lanes, effects or fixups.
Use a long repetitive block to check the bounded window count. Production
output and trial counts must still match slice 1.

## 3. Merge common endings in one routine

* Start with ordinary Action returns and explicit absolute jumps to the
  same block of the same routine with empty edge arguments. Check the
  typed terminator and [actual transfer](../../../../src/mir6502/emit.rs#L4592).
  Exclude `Exit`, existing tail calls, conditional edges and fallthrough.
  Require compatible incoming stack state and completed frame obligations.
  Keep the [owner restrictions](../../../../src/mir6502/outline/stack.rs) separate
  from the extra stack-space check for a new `JSR`.
* Bind a private label immediately before the retained suffix in every
  relaxation pass and final writing. Preserve all original start labels.
  Recheck the retained instructions after binding clears fallthrough
  knowledge. Replace the other occurrences and their terminators with
  one absolute `JMP` each. Consume the original span once. Keep the
  original MIR exit identity and the final transfer in the proof.
* Teach `Plan::realized` and [`check_image`](../../../../src/mir6502/outline.rs#L753)
  to accept a nonempty plan with zero appended bodies. Apply the stack
  page exclusion to forms adding calls. Verify one unbiased `Word16`
  fixup per redirect, the exact retained destination and its exit.
  Reject extra entries, interior targets, redirect chains and cycles.
  Check all unaffected routine entries, source mappings and references.
* Put the [shared acceptance checks](#shared-acceptance-checks) and
  trace ranges in place with this first producing slice. Reserve private
  labels in both linker and listing namespaces. Keep the current
  closed-end requirement for appended bodies.

**Exit check** — Execute a tail-only case with no spare stack pair or
original call. Check every incoming path, return value, live flags,
unchanged SP and zero added stack writes. Exercise a jump ending and
four five-byte returns saving six bytes. Reject two different successors,
an alternate interior entry, label collision and stale Y assumptions.
Test a changed branch distance and exact rollback of a corrupt redirect.

## 4. Share compatible returns across routines

* Extend only the `RTS` case across ordinary Action routines. Compare
  the verified return convention, result lanes, register and flag
  requirements, frame obligations and stack behavior. Keep the logical
  owner in every local, parameter and spill operand. Equal ZP addresses
  in different routines cannot establish storage identity.
* Keep each original entry, signature, routine range and callable table
  binding. The anchor stays inside its owning routine and adds no map
  routine or public symbol. Account for each incoming cross-routine jump
  explicitly. Preserve [observable entry validation](../../../../src/mir6502/outline/entry.rs),
  including paired low/high references. Reject any unproved interior
  destination. Never turn an ordinary jump into a cross-routine edge
  merely because two block IDs have the same number.

**Exit check** — Execute two independent callers through the retained
and redirected exits with different input states. Include matching fixed
ABI result bytes, mismatched byte and word returns, different objects
reusing `$E3`, a live frame obligation and a split command table.
Corrupt an incoming jump and its relocation together. Confirm that
the validator checks the assigned anchor even when both targets are legal.

## 5. Extract straight-line leaves

* Extend [stack analysis](../../../../src/mir6502/outline/stack.rs) from an
  address recipe to an arbitrary admitted span. Prefer a dominating
  original direct non-tail call. Otherwise check the first qualifying
  call boundary later in the same reachable block. Start the fallthrough
  proof at the **end** of the whole span in the control and after its
  replacement in the trial. Preserve the witness key, target and fixup.
* Require [unobserved page one](../../../../src/mir6502/parameter_homes.rs#L34)
  before and after relocation. Check that the span cannot observe or
  modify the two transient stack bytes, including values left after
  return. Never infer capacity from an optional call, a tail jump or
  another new helper.
* Emit a three-byte `JSR` and append one body per selected group through
  [`emit_outline`](../../../../src/mir6502/emit.rs#L5253). Recreate the reviewed
  instructions from typed operands and fresh symbolic fixups, followed
  by exactly one `RTS`. Clear stale scaled-Y and register knowledge at
  the call. Verify the whole ordered body region and every site-to-body
  binding before allowing a balanced sibling on a later-call path.
* Keep original witness calls and paths reserved against other selections.
  Preserve the ordered access effects and all outgoing register and flag
  values, even when the caller's next instruction uses carry or Z.

**Exit check** — Exercise the eight six-byte copies from the design in
a neutral fixture and account for the seven-byte body. Cover singleton
and disjoint groups, original calls before and after a site, shared
witnesses, low stack space, live page-one guards, post-call flags and
stale index tracking. Reject numeric stack observations, unsupported
addressing modes, a missing original call and two swapped helper targets
with matching but incorrect relocations.

## 6. End a helper with one direct jump

* Accept a reviewed prefix and exactly one final [direct routine call](../../../../src/mir6502/emit.rs#L4369)
  emitted as `JSR`. The next original instruction is the continuation.
  Check the selected routine ID, argument and result contracts, balanced
  returning ABI and independence from the return PC. Start with generated
  Action callees whose body and effects prove those properties. Reject
  unknown effects, indirect targets, runtime calls, machine code, capture
  helpers, existing tail calls and unresolved stack behavior.
* Prove it is safe to push the return address **before** the prefix.
  Use the original final call's two bytes at the same depth and apply
  the page-one checks from slice 5. The moved call cannot also witness
  another selected site. Check conflicts in both selection orders.
* Emit the prefix and `JMP callee` in the helper. Record the original
  call, new site `JSR`, body-ending `JMP` and original continuation as
  one mapping. Verify all three transfers in their respective layouts,
  including unique unbiased entry fixups. Never treat this helper as a
  returning leaf on a path to a later witness.

**Exit check** — Compare the callee's entry SP, argument bytes, registers,
flags and subsequent caller execution with the unmodified program. Exercise
the last available stack pair. Reject the complete `Window` / `Relpos`
sequence, an observed return PC, a call also needed by an address group,
a wrong callee with the same signature and a missing continuation. A
smaller independently valid suffix may still qualify.

## Shared acceptance checks

Apply these in slice 3 and extend their tests with every new form.

1. Recheck each binding against the selected MIR in every emission pass.
   Preserve the first address helper names. Reject label conflicts,
   arithmetic overflow, missing ranges or inconsistent ownership.
   [Tracked emission](../../../../src/codegen/tracked_emitter.rs) may change nearby
   instruction choices. Price the complete converged image.
2. Verify each relocated operand against its typed target and each
   original edge against its retained or explicitly redirected successor.
   Account for the exact references consolidated into a body. Preserve
   the existing ordered checks for unaffected deferred references and
   the distinction between biased data operands and code references.
   Reject any relocation touching an unexpected instruction or label.
3. In [`try_plan`](../../../../src/mir6502/outline.rs#L931), keep the immutable
   input and its trace snapshot. Replay placement, products, captures,
   late rewrites and cleanup. Preserve startup, ABI, runtime binding,
   skipped ranges and physical homes. Permit only the existing uniform
   slide of deferred storage. Compare both linked payload length and
   `format_load_file` length. Require both to shrink and the known
   occupied end to stay fixed or move earlier. Any failure retains the
   input. Never retry address-only, rerun placement or reselect a subset.
4. In [loop layout](../../../../src/mir6502/loop_layout.rs#L264) exclude rotations
   whose transfers or costs cannot be checked with the selected plan.
   Keep the physical jump position distinct from a consumed terminator's
   empty trace range. Rebind sites, anchors, calls and witnesses after
   rotation and run the [permutation checks](../../../../src/mir6502/loop_layout/validation.rs).
   A failed rotation retains the accepted sharing image and snapshot.
5. Extend [discovery tracing](../../../MIR6502_PHASE_TRACING.md#optimization-goals)
   with per-form candidates, rejected reasons, conflicts, anchors, bodies,
   bindings, witnesses and estimates. Distinguish retained occurrences
   from redirects. Preserve one actual linked decision and count attempted
   finalizations in `outline_trials`. Attribute a transfer to the first
   consumed operation and give the rest and any consumed terminator empty
   ranges at its end. Preserve the anchor's original operation ranges.

## 7. Exercise mixed plans on both runtimes

* In the [selector tests](../../../../src/mir6502/outline/tests.rs) and
  [VM tests](../../../../tools/vm-runtime-tests/tests/address_outlining.rs), build
  an independent program with both address recipes, shared exits, a leaf
  and a final direct call. Execute every path with sharing on and off.
  Check ordered memory events, register values and flags, callable
  tables, peak depth, live stack sentinels, SP restoration and guards.
  Include branch relaxation, one accepted rotation and both rollback paths.
* In the [trace tests](../../../../tests/mir6502_phase_trace.rs), compare full,
  filtered, truncated and untraced artifacts. Check selected snapshots,
  exactly one range per operation and terminator in full traces, and
  equal work across trace settings. Corrupt labels, instructions,
  addends, destinations and proof records independently.
* Extend the existing ignored `outlined_mads` test. Reassemble with LF
  and CRLF listings at `$2C00` and `$2E00`. Compare with independent
  compiles at both origins, including deferred-storage and branch-range
  boundaries. Normalize host text before newline-sensitive parsing.
  Exercise both newline conventions through the actual matcher or
  instrumentation, including an isolated CRLF build for embedded inputs
  when needed. Preserve XEX and ATASCII bytes exactly.

**Exit check** — The mixed program must cover all three new forms in
one finalization. A late failure in any group must leave no helper,
private label, changed map or selected snapshot from the failed attempt.

## 8. Qualify and publish the decision

* Run the [matrix driver](../../../benchmarks/6502-optimization-goals/measure.py)
  with matching release `actionc` and `actionc-emit` builds in isolated
  trees. Compare the baseline, each producing slice and the combined
  compiler. Use isolated test builds to measure each new form alone
  beside the original address groups. Keep experimental switches out
  of the production compiler. Record commands, revisions, sources,
  origins, runtime and goal under `docs/benchmarks/6502-generalized-outlining/`.
* Report per-image sizes, hashes, copy-buffer or occupied end, groups,
  redirects, rejected opportunities, relocation counts and linked
  versus estimated savings. Investigate every regression against the
  previous slice and any lost address saving. Narrow admission if a
  late rejection sacrifices an existing gain. Require unchanged output
  and work for default, `-O2`, `-O3` and disabled outlining. Compare
  [disabled peephole controls](../../../benchmarks/6502-address-outlining/README.md#controls-and-backend-checks)
  including the baseline diagnostics for 26 pre-emission failures.
* Follow the [relocation procedure](../../../benchmarks/6502-direct-zp-qualification/relocate.py)
  for all changed listings. Derive the changed set from this matrix.
  The earlier script asserts its own historical count. Record wall and
  CPU time separately from counters and peak retained evidence. Compare
  TN, TNDBG and Mr. Robot with [current work](../../../benchmarks/6502-direct-zp-qualification/README.md#compile-cost).
  Account for the single allowed trial on newly eligible programs.
  Investigate any extra materialization, probe or full emission.
* Run the [TN workloads](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
  for TN and TNDBG on both runtimes. Report two 64-entry panels,
  sorting, selection, tags, swaps, menus, copies at 256 and 512 bytes,
  guard checks, cycles and peak stack. Measure independent examples
  outside TN, including misses. Report stubbed CPU measurements
  separately from any MyDOS disk replay.

**Release check** — Run the [MIR6502 backend checks](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks)
and the `compiler::artifacts::` library tests. Cover MIR6502, code
generation, integration and MADS targets, the full 6502 VM suite and
the opt-in TN workload. For development, filter library tests to
`mir6502::outline::` and affected consumers, then run the phase trace,
address outlining VM and ignored MADS targets as their paths change.
Batch related checks and retain results from unchanged slices.

Enable only qualified forms under the design's existing gates. Update
the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing),
[goal policy](../../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md#repeated-address-calculations)
and trace guide as each form lands. Link the final qualification report
and record the delivered commits and any remaining exclusions here.
