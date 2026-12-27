# MIR6502 implementation plan for bounded row addresses

23 December 2026 · Implemented · [Compiler results and limits](../../../benchmarks/6502-row-products/compiler.md) · [Audit and measurements](../../../benchmarks/6502-row-products/README.md) · [Code generation priorities](../../snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#current-order)

**Use Y for the column first. Remove a multiply only when its input
range and scratch effects are proved at that load.** Compare inline
arithmetic and shared table data against the same original access.
Commit each of the seven slices separately with its checks. Slice 3
is independently useful even if no multiply can be removed.

Limit the first implementation to ordinary byte loads of the form
`base + word_offset + unsigned_byte`, modulo 65,536. For a bounded
product the offset is a row times a positive constant stride. Reload
the current base at every original access. Leave stores, word loads,
loop hoisting, allocator policy, runtime bodies, the ABI and sample
sources unchanged. Defer broader [constant multiplier eligibility](../../../MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md#current-constant-eligibility).

## What counts as a win

The [linked trials](../../../benchmarks/6502-row-products/rows.csv) used clean
`1015da56`, release MIR6502, modern profile and origin $3000. These
are targets for compiler output. Only the control came from the stock
compiler. Cycles cover 64 standalone practice ticks including painting.

| Five load sites | Cart bytes | Standalone bytes | No enemies | Four enemies | Peak with four |
|---|---:|---:|---:|---:|---:|
| Original | 12,318 | 12,664 | 417,657 | 881,784 | 15,392 |
| Column in Y, original multiplies | 12,187 | 12,533 | 400,889 | 863,388 | 15,135 |
| Inline shift/add and Y | 12,242 | 12,588 | 307,385 | 763,112 | 13,669 |
| Shared table and Y | 12,218 | 12,564 | 296,633 | 751,160 | 13,501 |

**Make one decision for the family.** Installing the smallest version
first and then requiring another size reduction would exclude the table.
It costs 31 bytes more than indexing alone, saves 100 against the
original and removes another 112,228 cycles with four enemies.

Use the [masked loop precedent](../../../MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md)
for a local speed preference. Require a strictly smaller linked image
than the input to this selector and conservative cycle savings at each
changed site. Rank qualifying choices by cycles saved, then fewer bytes,
then stable rule order. Use instruction costs on equivalent paths,
including setup, carry, spills, page penalties, calls and return. Do
not use sample visit counts as weights. Keep other selectors' cost
rules intact. Recheck final packaged sizes in qualification.

## 1. Capture the controls and identify the actual MIR

* Record compiler revision, pending changes, runtime, origin and options.
  Keep the [audit reproduction](../../../benchmarks/6502-row-products/reproduce.md)
  on its pinned revision. Build new controls from unchanged sources at
  $3000 and $41C7. Compare a working tree with its own switch-off build.
* Add small independent probes for a word result plus a byte column,
  a signed guarded row, an outer guard with an inner loop, and neighboring
  rows. Include different strides, an unbounded row and a descriptor
  rebound between reads. Start from the [existing VM test](../../../../tools/vm-runtime-tests/tests/address_generation.rs#L398).
* Follow each expression through verified NIR, lowered MIR, helper
  selection, placement and final listing. Record which operations
  correspond to the product, column, descriptor and indirect load.
  Distinguish the generated MultB, bound MultI and private SYSLIB calls.
  Capture the surviving forms after cleanup on each runtime.
* Add cheap discovery and [phase tracing](../../../MIR6502_PHASE_TRACING.md).
  Count candidates, first refusals, chosen forms, table bytes, remaining
  calls, materializations, placement trials and emissions. Separate
  speculative counts from the selected output. Skip analysis for an
  image with no plausible sites.

**Exit check** — Keep the control images identical. Explain the five
loads and the excluded store in practice. With four enemies the targets
are 384 generated MultB calls in TakeItem, 128 MultI calls in Support
and 16 MultB calls at each of three MoveEnemy loads.

## 2. Carry typed access identity to the placed load

* Extend [indexed operand collection](../../../../src/mir6502/lower/indexed_bases.rs).
  It currently starts from a load feeding a store and binds local or
  parameter cells. Recognize standalone byte loads and mutable global
  array descriptors. Keep the owner, typed base identity, access
  restrictions and any explicit physical obligations. Include assignments,
  aliases, forwarded arguments, joins and backedges. A descriptor with
  ordinary backing can later point elsewhere.
* Capture the original offset width, extension order, column definition
  and, when present, typed multiply operands before expansion. Use
  [use/def and dominance](../../../../src/mir6502/analysis/prehome.rs) to require
  an unambiguous chain. Key facts by routine, block, definition and
  generation. Rebind the exact current operations and both physical
  lanes after inlining, helper choice and placement. Discard ambiguous
  matches. Names, instruction comments and ordinal position alone
  cannot authorize a rewrite.
* Apply the [indexed access contract](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses)
  to the load. Ordinary runtime pointers need no page guard. Preserve
  volatile reads and explicit device accesses. Check numeric addresses
  against the adjusted base, possible preliminary reads, carry and wrap.
  A proof about the descriptor cell's own page is insufficient.

**Exit check** — Cover changed bindings, partial writes, mixed ordinary
and volatile origins, an explicit $D0FF crossing, a mutable descriptor
and stale sites. Require unchanged output and no extra placement trials.

## 3. Use the existing word result and a live Y

Add a disabled internal row selector under [optimized peepholes](../../../../src/mir6502/passes.rs).
Run it on placed MIR in [finish_materialization](../../../../src/mir6502/mod.rs)
after the current late selectors. Register its decision and replay in
[preservation](../../../../src/mir6502/late_cleanup/preservation.rs). Exercise
ordinary materialization, final output and resumed placement paths.

1. Match one straight-line, single-use word result in A low and X high,
   an unsigned byte column and one offset-zero byte load. Preserve the
   complete call and argument setup. Require no bound on the word.
   Prove every deleted spill and reload redundant, including overlapping
   physical homes. Reject another consumer or an intervening clobber.
2. Put the column in Y, add the current descriptor to A/X with one
   low-to-high carry chain and read through the complete pair with Y.
   Preserve the evaluation order of observable reads. Keep one final
   pointee read. Check the pointer workspace, Y, X, A and live flags on
   all successors and caller-visible exits.
3. Use [LiveIndirectIndexedY](../../../../src/mir6502/ir.rs) for the read. The
   [live Y verifier](../../../../src/mir6502/analysis/live_y.rs) recognizes a
   complete address producer and an initialized Y. Prefer an existing
   complete producer if it preserves Y and consumes both lanes correctly.
   If a new producer is necessary, specify its typed inputs, pair writes,
   carry and clobbers in the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md).
   Update classification, verification, printing, sizing and emission
   together. Keep arbitrary byte stores insufficient to establish a pair.
4. Follow the [late selector checks](../../../../src/mir6502/materialize/constant_selection.rs)
   for generation, verification, frame and callee effects, measured
   layout and replay. Rematch the original operations on both maps.
   Roll back the complete proposal on failure.

**Exit check** — Verify rows 6 and 7 at stride 40, columns 15 and 16,
all 256 columns, negative word bit patterns, carry both ways and $FFFF
wrap. Check read order, unchanged helper calls, rebinding, dead and live
flags, pair aliasing and malformed producers. Measure the 131-byte
opportunity separately. Keep this option available when slices 4–6 decline.

## 4. Prove the effects of removing an arithmetic call

Introduce a site-specific query over the original setup, bound invocation,
return and proposed replacement. Start with a read-only decision trace.
Keep [scratch_private](../../../../src/mir6502/byte_products/factors.rs) unchanged
for whole-image constant-helper selection.

| Bound call | Required evidence |
|---|---|
| Compiler-generated MultB | Confirm the generated implementation. Account for $82–$84 and $86–$87. Its known body preserves $85. Check the replacement's writes too. |
| MultI | Check the selected cart or standalone [invocation](../../../../src/mir6502/runtime_contracts/invocation.rs), including argument stores at $84/$85 and the [declared footprint](../../../../src/mir6502/runtime_contracts/signatures.rs#L149) at $82–$87, $C0–$C2, $C6/$C7 and $D3. |
| Explicit override, unknown binding or additional observable effects | Keep the call. A matching address, name or matching arithmetic result is insufficient. |

* Track each changed lane from its first changed definition. Check reads
  before writes, union possible surviving differences at joins and iterate
  loops to a fixed point. Only a definite equivalent overwrite ends the
  dependency. A partial write kills only that byte. A possible indirect
  store proves no overwrite. Track the combined edits so a second
  removed call cannot serve as the first one's overwrite.
* Reuse [storage ownership](../../../../src/mir6502/analysis/storage_ownership.rs),
  [contextual observations](../../../../src/mir6502/late_cleanup/scoped.rs) and
  [callee facts](../../../../src/mir6502/analysis/known_callees.rs). Keep the
  [existing physical proof requirement](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#post-materialization-mir)
  for arithmetic scratch. The pointer workspace rule covers $AA–$AF.
  Protect live compiler values, named objects, physical aliases and ABI
  inputs. A reservation proves no value dead. Check entry reads, returns
  to callers, alternate entries and callbacks. Keep unresolved effects
  conservative and bound the walk.
* Rebuild affected summaries. Preserve entry requirements, observable
  memory, return state, stack and caller assumptions. Account explicitly
  for any summary difference attributable to proven private bytes.
  Keep [arithmetic home agreement](../../../../src/mir6502/materialize/arithmetic_homes.rs)
  and existing global exit checks intact.

**Exit check** — Pair a fresh $84 argument store with a missing-store
negative control. Add a read on one predecessor, a call reading before
writing, a live value after return, an opaque machine block, spill reuse
and changed physical addresses. Explain each of the five decisions on
both runtimes. Trace evidence alone cannot authorize removal.

## 5. Prove a bounded product and select inline arithmetic

Work from verified typed inputs. Reuse [NIR unsigned ranges](../../../../src/nir/analysis/ranges/mod.rs)
where they already prove the value at the multiply. The existing
[address projection](../../../../src/mir6502/analysis/address_ranges.rs) describes
calls. Bind a row fact to its own definition and use, independently of
that call projection. Collect facts once per immutable input. In the
MIR-only entry point accept only facts established in the current MIR.
For signed inputs, recognize the narrow case of
two dominating signed comparisons on the same unchanged value in MIR.
Keep target strategy in MIR6502. No shared IR change is planned.

| First examples to qualify, in order | Proof at the multiply | Refusal control |
|---|---|---|
| [Support](../../../../samples/mr-robot/play.act#L176) | Both signed guards have succeeded, leaving 0 through 19. Narrow on the accepted edge only. | Missing lower bound, overwritten parameter, negative or high-byte-only input |
| [TakeItem](../../../../samples/mr-robot/play.act#L201) | The outer check still bounds the same row on every inner backedge, including the path through Covered. | One iteration writes the row through an alias or unknown call |
| [MoveEnemy](../../../../samples/mr-robot/play.act#L96) | The byte shift and addition yield 2 through 129. The guard leaves 2 through 19. Check the additional bound before +1 and the lower bound before −1. | Missing neighbor guard, underflow, byte wrap before widening |

* Require a closed interval and a positive constant stride. Preserve
  source-width operations and the full word result. Reject an unknown
  predecessor, changed definition or ambiguous conversion. A declared
  dimension by itself supplies no range. Keep a plain Y candidate for
  unbounded offsets.
* Start with strides of the form `(1 + 2^p) << q`. Reuse the
  [factor decoder](../../../../src/mir6502/byte_products/factors.rs) for byte
  literals. Compute intermediate maxima in wider checked arithmetic.
  Drop a high-byte operation only where the bound proves no carry.
  For stride 40 and rows 0 through 19, form `5*r` and then shift three
  times. Only the last two shifts require high-byte rotates. Prove
  carry into the add or clear it explicitly. Preserve captures when
  reusing the row. Never duplicate a volatile or mutable source read.
* Remove only the proven setup and invocation. Use existing scratch
  and spill homes with proven lifetimes. Keep the helper inventory
  and charge any remaining body in full. Preserve existing widening
  and constant group checks against the actual surviving invocations.
  Skip replacement for unsupported bindings. Do not start a new
  multiplier search after changing the load.

**Exit check** — Compare generated inline and indexing-only builds.
Exercise all signed word inputs for the guarded probe, every admissible
row, neighbor and byte column, both incoming carries and at least one
other stride. Include non-address products, powers of two, a result used
twice and unguarded byte row 255. Target 763,112 four-enemy cycles with
five eligible sites. Record any retained multiply and its first blocker.

## 6. Share a bounded table and choose the linked result

* Group proven sites across routines by stride and product width.
  For a byte index use a common zero-based prefix through the largest
  required row. Charge two bytes per entry, including unused rows.
  Build one low-byte array and one high-byte array. For the audited
  group this gives two 20-byte arrays with products 0 through 760.
  X selects the row and Y retains the column. Use absolute indexed
  reads, with no truncation of the high byte or zero-page wrapping.
* Prefer existing [MirStatic and MirDataImage](../../../../src/mir6502/ir.rs)
  and relocatable [static placement](../../../../src/mir6502/emit.rs). Allocate
  deterministic, collision-free identities, prevent source or machine
  name capture and check both arrays' bounds and contents. Keep the
  base pointer out of the table. Validate stable, readable storage on
  both layouts, including indexed preliminary reads, address wrap,
  explicit aliases, writes, device ranges and cartridge banking.
  An immutable flag alone cannot protect bytes in writable RAM.
* Score the original, Y-only, inline and table forms from the same
  immutable input. Include all eligible uses in a deterministic group.
  Compare shared bytes once with the best legal alternatives for those
  sites. Keep Y-only uses where the row proof fails. Use local estimates
  to nominate one grouped proposal. Avoid a fixed site threshold,
  enumeration of subsets and per-site linking.
* Measure the complete proposal once using the existing
  [pre-emission view](../../../../src/mir6502/pre_emission.rs). Count table data,
  helper bodies, branches, alignment and placement. Replay earlier
  decisions on the changed map and the row decision on subsequent
  cleanup layouts. Check the exact selected sites, table identities,
  data and addresses. Include removed reads in the original evidence.
  Invalidate stale facts on any mutation. A missing proof, changed
  binding, failed verification or losing link discards the proposal
  and all its data. Allow at most one independently checked Y-only
  fallback if the grouped proposal fails. Never rerun placement search.

**Exit check** — Test one site, two routines sharing a prefix, mixed
strides, a larger bound, a page-crossing table, an address collision,
a surviving helper caller and a rejected group. Verify the table is
emitted once, disappears on rollback and relocates correctly. Require
no added trial for an ineligible image. Trace work per selector input,
including resumed compilations, and report end-to-end counts separately.

## 7. Qualify compiler output and enable the optimized default

1. Compare disabled, Y-only, inline and full builds at both origins.
   Adapt the [arithmetic checks](../../../benchmarks/6502-row-products/arithmetic.py)
   and [independent replay](../../../benchmarks/6502-row-products/check.py) to
   compiler-generated symbols. The audit's hand-inserted labels and
   replacement windows belong to the old experiments. Check effective
   addresses before the read, table bounds, ordered memory effects,
   guard bytes, stack, registers and live flags.
2. Run [practice](../../../../tools/vm-runtime-tests/tests/mr_robot.rs) with zero
   and four enemies. Compare room state, display, player, score and
   remaining items each tick. Report play, draw, total and peak costs,
   including a page-sensitive replay. Cartridge MultI overlaps the
   sample's screen at $A000. Use cart for linked sizes and both runtimes
   for independent VM probes with safe storage. Keep full-game timing
   standalone.
3. Require a smaller practice image on both runtimes and faster totals
   in both workloads against the switch-off build. For the bounded
   version also require a speed improvement over Y-only. Explain any
   gap to the 14.81% target, peak regression or change in helper choice.
   Compare the [28 images](../../../benchmarks/6502-codegen-refresh/images.py),
   integer kernels and existing indexed-copy and masked-loop workloads.
   Inspect every changed image. Check identical normal, traced and
   reported output. Compare compile work and verify the trial bounds.
4. Publish results, commands and remaining refusals beside the audit.
   Enable only qualified forms in optimized MIR6502. Keep the disabled
   path byte-identical and update the contract and priorities. Leave
   a failing extension off while retaining independently qualified work.

### Checks for the implementation slices

Run the relevant checks as each consumer changes. Add focused row
selector tests for successful selection, refusal and replay.

```sh
cargo test --lib row_address
cargo test --lib byte_products
cargo test --lib shared_index
cargo test --test mir6502_pointer_setup --test mir6502_pointer_retention --test mir6502_late_cleanup --test mir6502_phase_trace
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test address_generation --test modern_arithmetic --test mr_robot --test reaction
```

Final qualification includes the full MIR6502 library, integration,
runtime and ABI suites in their required modes. Check [MADS round trips](../../../../tools/check-mads-listings.sh)
for plain and annotated output, including the new tables at both origins.
Exercise LF and CRLF through changed instrumentation and rebuild embedded
fixtures in a CRLF checkout. Preserve binary and ATASCII bytes. If a
shared NIR, semantic, verifier or printer contract changes, run the
[required shared checks](../../../../AGENTS.md#shared-compiler-contract-checks)
and document the contract change before submitting that slice.
