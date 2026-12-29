# Generalized Boolean expression lowering in MIR6502

Implementation plan · 29 December 2026 · [Design](MIR6502_GENERALIZED_BOOLEAN_LOWERING_DESIGN.md)
· [Condition model](MIR6502_PSEUDO_MACHINE_CONTRACT.md#condition-model)
· [Existing return results](benchmarks/6502-boolean-returns/README.md)

All six slices are complete. The [focused measurements](benchmarks/6502-boolean-lowering/README.md)
separate the code savings from the cost of the new inline trials.
[Consolidated release qualification](#consolidated-release-qualification) remains open.

**Compute one byte for a complete comparison tree when a value is needed.
Branch directly when only the decision is needed.** The first production
target is the pair of adjacent `LET` bindings in
[AUDIO.Movement](../samples/mr-robot/audio.act#L64-L72). Then measure what
the same lowering buys inside an inline copy of `PLAY.Ladder`.

Work in six slices. Commit each with its tests. Keep the change local to
modern Atari MIR6502, under the existing `enable_peepholes` and
`enable_boolean_returns` switches. Preserve SemIR, NIR, the ABI, source
evaluation rules and the public options. Use the same legality checks for
cartridge and standalone at `-Os`, `-O2` and `-O3`. Add no linked trial
per expression, new selector family or second inlining pass.

Reuse build C from the [direct variant qualification](benchmarks/6502-direct-variants/README.md)
as **baseline A**. Its release compilers, 12 images and listings are in
`build/variant-direct/C`. Use the [recorded measurements](benchmarks/6502-direct-variants/images.csv)
and the same sources and options for builds B and C. Skip baseline
compilation and qualification.

## 1. Separate the tree proof from the return proof

In [Boolean analysis](../src/mir6502/analysis/boolean_returns.rs) split the
cheap search for a byte `And` or `Or` root from the exact store and
`Return` predicate. Keep the latter for the ABI fast path and the existing
inline estimate. Collect input facts before destructive routine lowering
even for routines with assignments only. Build the address inventory
lazily. Build a snapshot only if a block contains at least two plausible
comparisons followed by a logical root. A mask alone should cost a scan.

- Describe a match by its original block, half-open operation range,
  root temp, input identity, ordered tree and leaf count. Borrow one
  [analysis snapshot](../src/mir6502/analysis/prehome.rs) per candidate
  routine. Keep all sites tied to that generation.
- Parse backward from the defining operation. Require at least two
  unsigned byte comparisons against byte immediates, byte `And` or `Or`
  with no carry input and ignored output, and a depth limit of 64.
  Keep the existing adjacency and `exclusive_byte_temp_flow` proof for
  removed intermediates. Check every use of the root separately, including
  edge arguments. Require one dominating definition for all of them.
- Admit adjacent direct loads and folded `PointerCell` reads of one
  in-bounds scalar byte. Match exact IDs and offsets. Retain the parameter
  lane checks and use [address control](../src/mir6502/analysis/storage_ownership/source_objects.rs)
  for parameters and locals. For globals check typed width, extent,
  ordinary backing and any initializer's shape. Reject arrays, descriptors,
  aliases, absolute addresses and unknown facts. Avoid string-valued
  declaration kinds.
- Permit only the proved operations inside a bypassed range. Reject
  intervening writes, volatile reads or barriers, indexed and indirect
  accesses, calls, machine blocks, helpers and checked operations. Leave
  noncanonical inputs, signed or wider operands, mixed sources, shared
  intermediates and unsupported operations on the existing path.
- Extend the exact [prefix reuse comparison](../src/mir6502/materialize/prefix.rs)
  to the program facts consumed by this proof. Change local exposure
  through another object and change global backing with identical routine
  text. Require a miss and equality with a fresh run, including statistics.

**Exit** — Prove both `Movement` shapes in focused analysis tests. Keep
production selection limited to existing returns in this slice. Compare
return decisions, emitted bytes and inline estimates with A. For the
18-byte `Ladder` and 54-byte `ROOM.Known` controls, check the accumulator,
`$A0`, stack balance and cycles across all 256 inputs. Check stale
generations, depth boundaries, extra uses and mismatched input lanes.

## 2. Lower assignments and bindings to a single value

Extend [Boolean materialization](../src/mir6502/materialize/boolean_returns.rs)
at its [current position](../src/mir6502/materialize.rs) after branch
expansion and call predicates, before generic comparison value expansion.
Preserve the exact direct-return path, including its declared result slot.
Update the [switch description](../src/mir6502/passes.rs) to cover values.

1. Discover maximal disjoint regions from the unchanged routine. Prefer
   an eligible outer root to its children. Skip covered operations and
   retain independent matches when another proof fails. Use deterministic
   original block and operation order. Extend the existing peephole
   counters with candidates and blockers by consumer. Preserve the
   `boolean-return-*` series.
2. At the end of each removed range use the [rewrite context](../src/mir6502/rewrite/context.rs)
   to check liveness of changed A, X, Y and flags through the suffix and
   successors. Decline an unproved split. A terminator check alone misses
   uses in the suffix.
3. Rebuild each changed block once in a tentative routine. Keep the entry
   ID, parameters and prefix. Reuse `materialize_byte_compare_branch` and
   the existing AND/OR wiring in source order. For `n` leaves reserve
   `n-1` additional tests, two outcomes and one join with checked IDs.
   Pass `ConstU8(1)` or `ConstU8(0)` to a byte block parameter defining
   the original root, following [single comparison values](../src/mir6502/materialize/compare_branch.rs).
4. Resume at the next original operation. Keep address evaluation, the
   original store, intervening operations and final terminator exactly
   once. The join can start the next tree. Map surviving `FusedCompare`
   references to their new block **and** operation index. Decline any
   separation of a flag producer from its consumer.
5. Validate the rebuilt CFG, edge widths, root and live-through temp flow,
   dominance and machine state before publishing the batch. Roll back the
   entire tentative routine on ID exhaustion or failed validation. Record
   selections and leaves only on success. Run the existing
   [block argument lowering](../src/mir6502/materialize/block_args.rs)
   and verify the resulting moves and branches.

Extend [comparison VM tests](../tools/vm-runtime-tests/tests/comparison_values.rs)
with an independent eager byte calculation. Exercise all six unsigned
relations, 0 and 255, mixed grouping, repeated comparisons, adjacent
bindings, replacement of the input and later uses after the input changes.
Run all 256 bytes with the Boolean switch on and off. Feed runtime masks
of 2 and 255 to the comparisons' consumers. Expect zero for `2 AND 1`
and 255 for `255 OR 1`. Check read counts, visible calls, fault order and
destination writes. Use the [integration tests](../tests/mir6502_direct_comparisons.rs)
to isolate Boolean lowering with inlining disabled.

**Exit** — Each binding in `Movement` gets its own join. Check that four
leaf results disappear and both stores execute once. Measure join spills,
bytes and linked cycles against A. In the full standalone game at `$3000`,
`-O3`, each binding took 49 bytes. Treat 20 bytes per binding as an
estimate. Confirm no extra materialization or emission is needed to choose
the rewrite. Test two trees around a call, a later return tree, multiple
root uses, loops, live registers and flags, a surviving fused branch and
ID exhaustion on the second tree. Require an unchanged routine on rollback.

## 3. Route branch-only consumers to their successors

Keep the existing `try_expand_short_circuit_branch` and ordinary comparison
fusion first. Inspect the remaining mixed trees and both polarities of an
adjacent byte zero test. Require exclusive flow from the root to the test
and from the test to the branch. For `#0` send true to the original then
edge. For `=0` swap the targets. Reuse the leaf wiring with no outcome
loads, store or join. Check successor machine state on both edges.

Start with plain edges. Decline direct routing if arguments, flags or an
intervening operation would be lost. When a numeric use survives, keep
the branch and feed it the value from slice 2 if that proof succeeds.
Preserve specialized call predicates and the existing eager fallback.

**Exit** — Verify both targets over all 256 inputs, including a mixed
AND/OR tree, a backward edge and a distant target. Exercise nonempty
edge arguments, live flags, a second numeric consumer and already fused
controls. Verify no second transformation of an existing branch chain.

## 4. Prove captured inputs and inline result delivery

Use the actual [inline expansion](../src/mir6502/materialize/inlining.rs)
in tests. Inspect the routine after the first `lower_block_arguments`.
An automatic clone can already use moves for the capture and result.
Explicit `INLINE` can splice a single block and remap the root to a
caller temp.

- Extend the input proof to a repeated virtual byte lane with one
  definition dominating and available at every read. Permit adjacent
  exclusive byte moves from that capture. Keep the capture producer in
  the prefix even when it performs a call or volatile read. Never replace
  a capture with a fresh read of its source.
- Reuse the value continuation for every original root use. Retain the
  public `$A0` store and the caller result move or edge where present.
  Check result delivery before a later call can overwrite the slot.
  Recompute proofs for each clone and reject ambiguous reaching definitions.
- Exercise the new proof and builder directly on expanded callers before
  changing automatic selection. Save a benchmark build **B** with the
  full lowering and A's inline choices. Compare ordered decisions with A.
  If a measured group changes winner, replay A's choices in the benchmark
  harness for attribution. Keeping the old estimate alone cannot freeze
  `-O3` decisions. Keep forced choices out of the shipping compiler.

**Exit** — Check automatic and requested forms in [inline VM tests](../tools/vm-runtime-tests/tests/inline_scalar.rs).
Require one evaluation of the actual, both result channels where present,
one caller suffix and correct behavior with a reused argument or multiple
call sites. Measure the three `Ladder` proposals separately from B's
selected image. Enable the clone path and its estimate together in slice 5.

## 5. Price eligible clones and recheck the search budget

The [inline trial tests](../src/mir6502/materialize/inlining_trial_tests.rs)
use `Either(x)` returning `x=3 OR x=9` to force a budget rejection.
Keep that expression as a positive candidate. Give the search-window,
early-decline and later-winner tests a separate leaf that demonstrably
exceeds the budget even after sharing. Confirm its cost with the existing
full-trial reference. Preserve assertions on winners and work counts.

Update [growth estimation](../src/mir6502/materialize/inlining_cost.rs)
for the existing automatic groups with a dynamic byte argument. The
estimate runs **before** `expand_group`. Share the structural proof over
the template, capture mapping and result uses at every actual call site.
Recheck the real clone during lowering. If any site lacks proof, retain
the prior conservative estimate. Preserve existing handling of constants,
computed arguments, tail transfers and explicit requests.

Price argument capture, tests, branches, both outcomes, continuation
moves and retained ABI stores. Credit removed transport once. Preserve
the per-site margin, group order, trial slots, cumulative growth limits
and final linked size and cycle checks. Record estimated growth, allowance,
actual growth, cycles and outcome per measured group. Track newly attempted
and rejected groups as compiler work.

**Exit** — Save production build **C**. Compare optimized trial selection
with the full-trial reference on `Either`, the over-budget control,
mixed groups and the search-window boundary. Check disabled switches,
explicit requests, winner reuse and bounded materialization counts.
Report `TryClimb`, `Jump` and `Walk` independently. In A, the estimate
declined all three at `-O2`. Measured practice growth at `-O3` was 192,
55 and 48 bytes respectively. Only an accepted linked candidate counts
as an inlining win.

## 6. Verify Boolean lowering and compiler cost

Run the affected MIR6502 checks as each slice lands. Cover Boolean
analysis and materialization, compare branches, prefix reuse and inline
trials. Run the `mir6502_direct_comparisons` and `mir6502_leaf_inline_cli`
integration tests. Include `comparison_values`, `call_predicates`, `inline_scalar` and
`mr_robot` targets in the [VM crate](../tools/vm-runtime-tests/Cargo.toml).
Retain all 256 input values on both runtimes. Verify changed newline-sensitive
fixture paths on LF and CRLF. Broaden coverage if a failure or changed
behavior points beyond these targets. Substantial emission changes still
require the [full affected backend checks](../AGENTS.md#backend-test-scope).

Filter the [application jobs](benchmarks/6502-bounded-selection/matrix.py)
to the following cases. Run `-Os`, `-O2` and `-O3` for each case with
B and C only. That gives **24 new images**, 12 per build.
Compare A to B for lowering, B to C for inline decisions and A to C for
the combined result.

| Case | Focus |
|---|---|
| `robot-standalone` | Practice at `$3000`. Inspect both `Movement` bindings, retained Boolean returns and the three `Ladder` callers. |
| `robot-full` | Full standalone at `$3000`. Check linked size, those same routines and clearance below the work font at `$9800`. |
| `tn-cart` and `tn-standalone` | TN at `$2C00`. Compare image hashes and compiler work. Investigate any changed code or placement. |

- Count candidates, leaves, selected trees by consumer and rejection
  reasons in the selected materialization. Report trial work separately.
  Compare spills, routine bytes and linked path cycles for affected
  routines. Explain changes in image size or inline decisions.
- Check the longest path and individual inputs at `$3000` and `$41C7`
  for focused probes. Include branch relaxation and page crossings.
  Adopt common forms that improve size and execution speed. Apply the
  [goal policy](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#choosing-between-legal-candidates)
  to tradeoffs or keep the existing expansion when evidence is insufficient.
- Use [serial timing](benchmarks/6502-bounded-selection/measure.py) with
  `--builds BC --cases robot-standalone robot-full tn-cart tn-standalone`.
  Rotate builds after warm-up and report medians of three runs. Label A's
  times as historical and account for run-to-run variation. Collect traces
  separately. Report prefix reuse, materializations, emissions, layout probes
  and the remaining gap to 250–500 lines/s. Separate any replay overhead.
- Use the [game VM tests](../tools/vm-runtime-tests/tests/mr_robot.rs)
  to check motion, sound writes, footsteps during transport and arrival
  timing. Compare a short full-game replay with A.

**Exit** — Publish the input manifest, reproduction steps, paired results,
fallback cases and remaining costs. Preserve the A, B and C compilers
or reproducible build inputs, listings, decisions and counters for the
next audit. Record which forms passed focused checks and leave release
qualification open.

## Consolidated release qualification

After the next optimization changes land, compare the combined compiler
with A on the [62 release cases](benchmarks/6502-release-quality/cases.csv)
across all three goals. Include full standalone Mr. Robot. Run the broader
cycle and placement comparisons, listing and relocation checks, all routes
and [both 22-room PAL progressions](../samples/mr-robot/README.md#build-and-test).
Check scores, gameplay deadlines and work-font clearance. Use B and C to
isolate regressions where needed. Keep the historical controls intact.
These checks belong to the release audit and do not block slice 6.
