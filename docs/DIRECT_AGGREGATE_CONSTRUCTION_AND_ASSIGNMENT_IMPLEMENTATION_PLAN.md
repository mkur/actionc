# Direct aggregate construction and assignment

Implementation plan · 28 December 2026 · MIR6502 · Cartridge and standalone
· [Design](DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_DESIGN.md)
· [Motion variant audit](benchmarks/6502-mr-robot-motion/README.md)
· [Storage contract](VARIANT_STORAGE_CONTRACT.md)

This historical plan describes the MIR6502 path under the original clearing
rule. The [SemIR plan](DIRECT_VARIANT_CONSTRUCTION_IMPLEMENTATION_PLAN.md)
supersedes that rule for new construction. The transfer proofs below still
apply when lowering emits complete copies.

**Make a one-byte clear visible to copy forwarding, then let a complete
captured value reach its final address directly.** Evaluate the destination
once, evaluate every payload once in source order and keep the old value
intact until the original transfer. Preserve all checks and fault paths.

Work in the numbered slices below. Commit each separately with its focused
checks. Slices 2 and 3 build and test candidate MIR. Slice 4 can ship on
its own with the original private writes. Slice 5 removes unobservable
writes. Slice 6 reclaims unused storage. Qualify the selected result in
slice 7. Keep SemIR, NIR, the ABI, runtime, emitted instruction set and
sample sources unchanged.

## 1. Establish the controls

Capture the current compiler and input revisions, including pending edits.
The control includes the variant and the fix that keeps a placement
checkpoint after pure forwarding. Use the same compiler options, generated
modules, origin and input for each pair. The earlier enum is historical
context only.

| Standalone at `$3000`, Datamost artwork, `-O3` | Audit reference |
|---|---:|
| Variant XEX | 25,601 bytes |
| Four empty assignments | 4 × 73 code bytes |
| Two constant payloads, countdown and decrement | 2 × 37 + 40 + 42 code bytes |
| All eight assignments | 448 code bytes and 32 inline data bytes |
| Explicit-zero source control | 164 fewer linked bytes |
| Direct-store estimate | 84 code bytes across eight sites |

The estimated 364 code bytes and up to 32 data bytes already include
the single-byte opportunity. Do not add the 164 bytes or require a
particular linked saving. Use [phase traces](MIR6502_PHASE_TRACING.md)
and listings to identify each assignment from address capture to final
store. Record the first blocker for any unmatched site.

Extend the [tiny-fill](../tools/vm-runtime-tests/tests/tiny_fills.rs),
[copy](../tools/vm-runtime-tests/tests/copy_values.rs) and
[constructor](../tools/vm-runtime-tests/tests/constructor_storage.rs)
tests with small independent programs. Cover a whole global and an inline
field with guards, empty and populated variants, a record and a union.
Alternate values across calls with poisoned prior storage. Include a
payload reading the old destination, two lanes from one word, a computed
byte and a later call or fault. Compare every byte, ordered destination
writes and fault behavior. Confirm an unrelated routine still gets its
profitable ZP binding. Keep expected instruction shapes out of this slice.

**Exit** — Semantic controls pass before any rewrite. Retain the eight
ranges, placement evidence, image size, compiler work counts and VM cycles
for paired measurements.

## 2. Recognize a single constant byte

Add a straight-line matcher alongside the counted-loop matcher in
[`tiny_fills.rs`](../src/mir6502/materialize/tiny_fills.rs). Start at the
actual `MirAddr::ComputedIndex` byte store. Follow its base through
unique word moves to `LeaAddr` of an ordinary mutable local. Use checked
addition of base offset, constant index and displacement. Require scale
one, an in-bounds byte and a representable constant. A nearby store of the
same pointer can be entirely write-only.

Replace the indexed byte store with a direct local byte store at the
same position. Keep the saved pointer write, all other capture writes
and all homes. Remove a pure computation only if its complete use list,
including terminators, is empty. Verify pre-materialization MIR. A second
visit must be a no-op.

Exercise the identical rule before [copy costing](../src/mir6502/materialize/copy_values.rs)
and on the [ordinary materialization path](../src/mir6502/materialize.rs)
when forwarding is off or no copy qualifies. Keep the existing loop limits,
feature gate and selection statistics intact. Count each change once.

**Exit** — Prove zero and nonzero stores, no gap, a one-byte gap with
and without active fields, existing two- and eight-byte fills and the
larger fallback. Reject wrapping, one-past-end, wrong width or scale,
ambiguous definitions, volatile effects and a different base. Show the
empty constructor now has complete direct byte coverage, including its
later private tag store.

## 3. Forward a complete value to a fixed address

Discover eligible transfers before ordinary forwarding consumes
`CopyBytes`. Keep this matcher separate from the [terminal return
proof](../src/mir6502/materialize/constructor_storage.rs). Scan at most
64 preceding operations in the same basic block. Bind each plan to its
verified routine, block, operation range and input. Rebuild stale plans.

1. Require one whole nonvolatile copy of one through eight bytes from
   offset zero of an ordinary `AggregateCapture`. Require full coverage
   by the latest reaching stores. Reuse `captured_bytes` with a one-block
   bound for this path. Its existing multi-block callers keep their limits.
2. Resolve a direct global or trace the `Deref` operand back through
   `LeaAddr` to a `MirGlobalBacking::Ordinary` object. Combine all
   constant offsets with checked arithmetic. Admit one saved local
   word only with a unique reaching definition and unchanged
   lanes through the reload. Check the full writable extent. Keep the
   symbolic global ID and offset through relocation.
3. For each byte require a constant or uniquely defined virtual temporary
   lane available at the copy. Keep the original load or subtraction.
   Reject partial coverage, mutable reloads, live machine registers,
   intervening writes that can alias, calls, helpers, traps, barriers,
   machine code and unknown effects. Preserve old-value reads.
4. Use [`copy_captured_values`](../src/mir6502/materialize/copies.rs)
   with the direct endpoint. Write ascending offsets at the copy, even
   when a private constructor wrote its tag last. Keep address saves and
   capture stores. Require any layout-dependent proof of the saved
   pointer to pass slice 5 before enabling that case.

Test sizes 1, 8 and 9, the 64-operation boundary, a join, a redefined
pointer lane, neighbors, padding and a partially written union. Leave
dynamic, absolute, aliased, descriptor-backed and hardware destinations,
overlapping copies and hidden result pointers on their existing paths.
Check that the original forwarding and staged copy still work independently.

**Exit** — An eligible constant pair produces two direct destination
stores with no indirect transfer. A computed payload is evaluated once.
Missing evidence keeps the previous legal strategy.

## 4. Select a bounded proposal against the current compiler

Today `copy_values::materialize_costed_traced` tries constructor cleanup
only after forwarding has won. A pointer save and a second copy can
conceal the benefit of removing both. Give the complete new proposal its
own comparison against the best existing result.

- In the [MIR6502 driver](../src/mir6502/mod.rs), screen the verified
  lowered program once, before nested inlining and materialization trials.
  Assemble one deterministic batch of disjoint sites on a private input.
  Apply the singleton rule first, then rematch transfers before expanding
  any copies. Both ordinary materialization and copy costing consume that
  same input. Keep the existing counted-fill and return selectors available
  on both sides. Avoid recursively entering the new selector. Skip
  already-direct cases where the existing selector would emit the
  identical stores and no private write or slot can be removed.
- Keep the ordinary result as the control. Give the proposal the same
  downstream optimizations, placement trials and final layout choices,
  including outlining, branch sharing and loop layout. Retain the winning
  executable with its input, map and proof history. Never emit again just
  to compare sizes. A program with no applicable change incurs no extra
  materialization or emission. Measure any repeated inlining or placement
  work on positive cases and reuse an unchanged prefix when its verified
  input is identical.
- Use [existing switches](../src/mir6502/passes.rs) for peepholes, tiny
  fills, copy forwarding, constructor stores and homes. Turning off copy
  forwarding still permits the one-byte fill. Provide a test-only way to
  isolate the new rules while leaving the older ones active. Keep partial
  MIR consumers on transformations they can verify and measure. Require
  final layout evidence before accepting physical removals.
- Report selected fills, direct transfers, stores and homes separately.
  Include rejection reasons and work counts in opt-in traces. Discard
  speculative statistics. A reporting replay must select the same input,
  bindings, diagnostics and bytes.

### Acceptance for this and later slices

Use [selector-local measurements](MIR6502_EMISSION_MEASUREMENT_DESIGN.md)
and [goal policy](../src/mir6502/goal.rs). Require a strictly smaller
formatted load image, no growth in each affected routine's code or inline
homes and no new occupied ZP bytes. Check the end of allocated memory
including deferred storage. Keep the control on a tie, missing required
evidence, verification failure or loss of a usable placement checkpoint.
Verify that differences in register, flag and scratch use cannot escape
the replacement sequence.

Compare equivalent changed paths in the final instruction ranges. Include
register saves, spills, address setup, stack traffic and page penalties.
Use conservative timing bounds for variable loads. Unmatched paths give
unknown timing. Offer smaller and faster code under all three goals.
Keep the existing balanced size gate, check occupied extent under `-Os`
and require proven no-worse timing under `-O3`.

**Exit** — Enable the independently safe forms. Exercise a losing batch,
an empty batch, a disabled selector and a case where forwarding alone ties
but the full proposal wins. Verify default and explicit `-O2` agree. Measure
work counts with one site and multiple sites to rule out per-site builds.

## 5. Remove unobservable writes without losing placement

First carry the required checks through every layout change and test
rollback. Then enable deletion of individual writes. Use the same
evidence for any saved-pointer substitution from slice 3 that needs
physical separation.

**Logical proof.** Check the capture, the destination pointer and the
single-byte fill pointer independently. Use [storage ownership](../src/mir6502/analysis/storage_ownership.rs)
and [private-cell checks](../src/mir6502/analysis/private_cells.rs).
Account for definitions, reads, terminators, aliases, structured effects,
data and machine relocations, entry paths and reentry across the lifetime
of a routine-static cell. Enumerate the exact internal address uses
removed by the batch. A generated name or `AggregateCapture` alone proves
nothing about observers. Delete only the matched stores and newly dead
pure producers. Retain allocated slots in this slice.

**Layout proof.** Carry typed obligations with the exact selected
[prepared input](../src/mir6502/preparation.rs). Use routine-qualified
object identity, offset and extent. Check each range in its own layout
against explicit numeric and symbolic observations, aliases, machine
references, ABI traffic, scratch and live ZP bindings. Cover both the
verified control and proposed images. Reuse [relocation checks](../src/mir6502/parameter_homes/physical.rs)
and [late layout validation](../src/mir6502/late_cleanup/preservation.rs)
where they establish the required facts. A pre-home address or a spill
ID from another materialization is insufficient. If inlining or another
rewrite changes an object's identity, remap and recheck it or reject the
proposal.

**Replay.** Revalidate after a placement, product, spill or late layout
change before accepting the new image. A failed trial restores the last
verified input and executable together. Keep the [checkpoint guard](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#selection-boundary-and-lifetime-rules)
for untracked proofs. Never restore an invalidated checkpoint or disable
placement across the program to retain the local saving. Where a physical
check cannot travel, keep the write or the original indirect transfer.

**Exit** — Exercise an alias on only one side, a pointer saved but never
reloaded, a surviving address use, a machine observer, repeated entry,
a rejected placement and diagnostic replay. Confirm unrelated parameters
still reach ZP. Rerun terminal-return tests, including their existing
untracked-proof guard. Measure code savings with homes held fixed.

## 6. Reclaim unused slots

After rewriting the whole batch, rescan all uses. Treat each capture and
each saved word separately. Require a removable ordinary local with no
initializer, surviving reference, alias view, address exposure, ABI role
or physical observer. Check the removed bytes in the control layout.
Recompute the frame and validate every surviving or relocated object
affected by compaction in the new layout. Keep a required home even when
its writes are dead.

Combine all proven removals in the same proposal. Do not require a
standalone win for forwarding or store deletion. Allow at most one retry
for the entire batch after a failed physical check. Keep affected homes
when compaction fails, or the corresponding writes when privacy fails.
Reuse a previously verified weaker result if available. If no proposal
passes, keep the control. Never search combinations of assignments.

**Exit** — Demonstrate a removed capture, a removed pointer cell and a
retained slot with dead writes. Test a reference to a neighboring object
that would become observable only after compaction. Compare occupied
memory, inline bytes, ZP and cycles independently of instruction savings.

## 7. Qualify and publish the result

Run focused checks after each slice. At final qualification run the full
affected MIR6502 suite, including ABI, runtime and relocation coverage.
Use the following targets for the focused checks.

| Area | Targets and evidence |
|---|---|
| MIR6502 library | Filter for `tiny_fills`, `copy_values`, `copies`, `constructor_storage`, the new matcher, `preparation` and `parameter_homes`. Verify pre-materialization, expanded MIR at origin and emission. |
| Integration | `mir6502_parameter_homes`, `mir6502_cross_call_homes`, `mir6502_phase_trace` and `mir6502_call_abi`. Include placement on and off, a failed trial and reporting on and off. |
| [VM tests](../tools/vm-runtime-tests/tests) | `tiny_fills`, `copy_values`, `constructor_storage`, `variants`, `variant_case_validation`, `aggregate_values`, `aggregate_indirect`, `placement_trials`, `home_admission` and `mr_robot`. Check invalid nested tags, checked self-copy, faults before writes and both overlap directions. |
| Builds | Exercise raw and optimized NIR, peepholes off and on, cartridge and standalone. Run the positive and fallback probes under `-Os`, `-O2` and `-O3`. Reassemble changed listings with MADS at the build origin and check relocation. Exercise LF and CRLF through changed text fixture paths. |

Compare the [62 release cases](benchmarks/6502-release-quality/REPRODUCE.md#using-the-cases)
with paired builds of the same inputs under all three goals. Investigate
unrelated changes and confirm no added emissions on nonmatches. Report
materializations, full emissions and median release compile time for
Mr. Robot and TN. Keep the historical release measurements intact.

For [Mr. Robot](../samples/mr-robot/README.md#build-and-test), use the
unchanged variant. Require the empty states to lose the indirect clear
and demonstrate two direct stores for an eligible constant pair. Report
all eight sites, including retained work and reasons. Separate instruction,
temporary, placement and unrelated layout changes from the linked delta.
Check the full memory extent against the work font at `$9800`.

Run the practice VM tests, sound and route checks and both 22-room PAL
progressions at `$3000`. Compare each artwork mode against its own
control. Preserve outcomes, scores, reserves, redraws, overlaps and the
two fuse updates on arrival. Require zero missed gameplay deadlines.
Record peak VCOUNT and remaining memory alongside the linked size.

Publish the paired results beside the [audit](benchmarks/6502-mr-robot-motion/README.md).
Update the [copy contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#whole-record-copies)
and placement documentation with the implemented proof boundaries,
remaining fallbacks and measured costs.
