# MIR6502 implementation plan for pointer scratch and native indexed copies

23 December 2026 · Implemented · [Results and reproduction](../../../benchmarks/6502-pointer-scratch/README.md) · Baseline `844cf2c6` · [Design and measurements](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)

**Generate one indexed load and one indexed store per byte of an
ordinary copy, even when both base addresses are unknown at entry.**
Read the current pointer pairs on every iteration. Let the existing
loop selector keep the index in Y when that is independently profitable.

Commit each of the seven slices with its tests. The first three
establish the controls and the access facts. The next three isolate
the savings from deleting scratch writes, allowing dynamic bases and
keeping the counter in Y. Enable the optimized default in slice 7.

Limit the new path to the existing five-operation byte copy with two
resident pairs. Keep the existing mixed-placement path, zero-index
fallback, XOR updates, masked loops and other pointer optimizations
within their current bounds. Leave allocation, the ABI, runtime code,
emission and sample sources unchanged. There is no page guard, second
loop, scratch write-back or pointer hoisting.

## 1. Establish independent controls

* Record the implementation baseline and any working-tree differences
  from the audited revision. Use release MIR6502, modern profile, origin
  $3000, cart and standalone. Run the [control harness](../../../benchmarks/6502-pointer-scratch/check.py)
  with py65 1.2.0. Save its reported sizes and call cycles. Capture
  listings separately since the harness discards its temporary files.
  Keep the original compiler available for comparison with `--compiler`.
* Split [the selector test](../../../../src/mir6502/materialize/pointer_retention_tests.rs)
  that currently rejects `COPY_BYTES` alongside explicit device addresses.
  Keep its moved-layout, stale-window, flag and disabled-pass checks.
  Add a neutral copy with two resident parameters and a second one
  with an exposed destination cell. Assert the actual placement.
* Use [phase tracing](../../../MIR6502_PHASE_TRACING.md) to record the matched
  sites, scratch readers, access restrictions and first failed proof
  separately. Count sites in the selected image once. Capture the
  original operations as well as the final listing.

| Control | Baseline | What the control isolates |
|---|---|---|
| Fixed row with the rest of Boing linked | 63 bytes, 712 cycles | Known RAM pages with overlapping scratch homes |
| Ordinary parameter copy with private scratch | Full addresses, Y zero | Unknown pages without the foreign homes |
| Original [Boing Blit](../../../../samples/reaction/boing.act#L170) | 84 bytes, 37,396 / 37,404 cycles | Both restrictions and the X counter |
| Fixed and numeric reads at $510A | Both return $BE | Supported alias of the last destination byte |

Keep the current output throughout discovery. The contents of $AA–$AF
after a copy are unspecified. Check the named objects that use those
bytes during their own lifetimes. Run these focused checks again when
their corresponding selector or VM expectations change.

```sh
cargo build --release --locked --bin actionc
python3 -B docs/benchmarks/6502-pointer-scratch/check.py
cargo test --lib shared_index
cargo test --test mir6502_pointer_retention --test mir6502_pointer_load_sharing
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test address_generation --test reaction -- --nocapture
```

## 2. Preserve volatility when forming an address

[NIR](../../../../src/nir/ir.rs) has volatile loads and stores. Neither the
global nor the local declaration currently carries the qualifier.
[`addr_of_place`](../../../../src/nir/lowerer.rs) can even turn a fixed array
address directly into a number. A routine that only passes an address
may therefore contain no volatile operation identifying the object.

* Keep [qualifier meaning](../../../Action_2027/VOLATILE_STORAGE_IMPLEMENTATION_PLAN.md#language-contract)
  in SemIR. Carry a typed fact on the existing NIR address producer
  recording whether the addressed storage is volatile. Use the resolved
  lvalue or symbol, including inherited aliases, explicit and implicit
  address taking and array decay. Preserve the storage ID where available.
  Keep a qualified fixed address as a typed address operation when
  folding it to a bare constant would lose the fact.
* Preserve the distinction through address simplification, expression
  equality, copying, inlining and argument preparation. Keep direct
  volatile operations and their [MIR barriers](../../../../src/mir6502/lower.rs#L1607).
  Taking an address performs no extra read. Loading a value from a
  volatile cell does not qualify the memory addressed by that value.
  Add no pointer syntax or target-specific rule to NIR.
* Compare two programs that only pass an array at $6000, one ordinary
  and one volatile. Inspect verified NIR before and after optimization.
  Repeat with a relocatable object, a local, an inherited alias and
  `@reg`. Check that a separate unqualified declaration at the same
  numeric address keeps its own qualifier.
* Update the [NIR contract](../../../NIR_TARGET_SHAPE.md#operations), verifier,
  printer and affected consumers together. Check malformed facts and
  document any intentional snapshot changes. Run the [volatile tests](../../../../tests/volatile.rs)
  and the required shared checks below. Keep code generation unchanged.

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
```

## 3. Classify each operand before its origin is lost

Build a read-only MIR6502 analysis from verified, typed input before
byte expansion or ABI moves erase argument identities. Follow the
[counter home precedent](../../../../src/mir6502/analysis/counted_loops/rotated.rs)
for retaining immutable facts by routine and storage ID. Check the
binding again at the actual copy. Never recover a qualifier from a
name, printed operand, final ZP address or a lookup into SemIR.

| Origin reaching either access | Decision |
|---|---|
| Ordinary array, ordinary pointer parameter or saved screen address | Permit native indexing without a page proof |
| Volatile object or alias, including an address passed to an ordinary parameter | Retain the original access |
| Explicit hardware or bank-switch address, even if unqualified | Keep the original bus sequence |
| Explicit numeric or absolute base | Check the physical range, including possible preliminary reads, carry, wrap, execution and device windows |
| Lost identity, unresolved physical range or opaque producer | Retain the original access |

* Propagate restrictions through pointer assignments, address arithmetic,
  argument captures, direct calls and forwarding wrappers. Join all
  reaching paths, including backedges and known callers of shared code.
  A restricted path blocks the affected use. A complete replacement
  of both lanes can end that dependency. A partial write cannot.
  Distinguish an offset added to a buffer from a literal used as a
  physical base. Use a bounded worklist and decline unresolved flows.
* An ordinary parameter with an unknown runtime value needs no caller
  census. Known calls can add restrictions. Never infer a fixed incoming
  address from the callers seen. Keep an unclassified explicit address
  restricted even after it passes through an ordinary cell.
* Test each side independently, two callers sharing one copy, a wrapper,
  a mixed branch, a loop and an inlined call. Check unqualified $D0FF
  plus one, bank switching, an address into volatile RAM and a failed
  physical proof. Check the selected instructions for device cases.
  A VM trace of effective addresses misses the preliminary read at $D000.
* In [Boing](../../../../samples/reaction/boing.act#L222), verify that reading
  [OS.SAVMSC](../../../../embedded/modules/atari/os.act#L38) retains its volatile
  access and that both computed buffer addresses qualify on both runtimes.
  Require unchanged images while the analysis is read-only.

## 4. Prove the removed scratch definitions are unobserved

Gate the new path with one initially disabled internal switch under
[`enable_peepholes` and `enable_pointer_loop_retention`](../../../../src/mir6502/passes.rs).
Use the restrictions from slice 3 on both operands before considering
any direct copy, including the old RAM path. Start with both existing
`safe_page` checks in place. Replace the
[selector's](../../../../src/mir6502/materialize/pointer_retention.rs) global
`private_pairs` veto for this copy with a proof at the captured window.
Leave the physical map and other consumers' disjointness rules intact.

1. Check both lanes of $AA/$AB and $AC/$AD. Require the exact reservations,
   [pointer scratch role](../../../../src/mir6502/analysis/storage_ownership.rs),
   complete producers and consumers, separation from resident operands,
   index, executable and protected ABI bytes, and `pointer_pair_dead_after`
   for each pair. A scratch role alone says nothing about a particular read.
2. Reuse the [read inventory](../../../../src/mir6502/late_cleanup/mod.rs) and
   [contextual checks](../../../../src/mir6502/late_cleanup/scoped.rs). Account
   for every overlapping declaration and read. Match a foreign local to
   its [invocation certificate](../../../../src/mir6502/parameter_homes/observations.rs)
   by owner, object, site and lane. Exclude the copy's own consumers only
   when replacing that exact window.
3. For each other generated pair read, prove both lanes have their own
   complete setup in the same block with no intervening clobber, alternate
   entry, call or machine barrier. Demonstrate this for the nine
   `PackedRealCopy` sites. Reject incoming or partial pairs, reentry,
   live compiler values, persistent objects and unresolved observations.
   Never exempt a routine or a whole address range by name.
4. Keep supported numeric aliases, physical writes, machine and ABI
   obligations in the inventory. A user read solely of scratch residue
   requires no restoration. Test each rejected case with a single changed
   lane or site, including a missing certificate and a stale layout.

Build contextual evidence lazily once per immutable input and layout.
Rematch changed routines by generation, block and exact operations.
Replay from the original windows against both layouts, including readers
absent from the proposal. Require identical replay, verified MIR,
unchanged frames and observable exits, no growth in any affected routine
and a strictly smaller image. Roll back on any failure. Test changed
bindings, missing sites and cost rejection through final selection.

With the switch on, account for [all scratch reads](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#boing-at-the-audited-revision)
in Blit's linked image, 15 at $AA and 14 at $AB. Require a smaller,
faster fixed row on both runtimes. Aim for 43 bytes and 386 cycles.
The original Blit should still use full addresses at this stage.

## 5. Select native indexing for ordinary dynamic bases

* In [`shared_index::copy_plan`](../../../../src/mir6502/materialize/pointer_retention/shared_index.rs),
  remove the blanket page requirement only for eligible ordinary accesses.
  Keep explicit physical checks and the RAM proofs used for ownership,
  stability or reuse across writes.
* Keep `capture`'s index agreement on entry and every backedge. Require
  scale one, offset zero and two [owned pairs](../../../../src/mir6502/materialize/pointer_retention/direct.rs).
  Emit the existing MIR forms for `TAY`, `LDA (src),Y`, `STA (dest),Y`.
  Prove the destination pair still equals its earlier captured value
  when the store reads it. Preserve unsigned addition modulo 65536,
  one source read before one destination write and all indirect effects.
  A store that redirects a pointer must affect the next iteration.
* Preserve live A, X, Y and flags on every successor. Keep the existing
  optional `LDY #0` repair for Y and N/Z. Reject remaining live changes,
  including C or V from the additions. On failure retain the original
  addresses and allow the independent `reuse_zero` optimization.
* Update the [VM opcode expectation](../../../../tools/vm-runtime-tests/tests/address_generation.rs)
  for ordinary parameters while keeping a full-address negative control.
  Check all 256 offsets, carry, wrapped address arithmetic, identical
  buffers, overlap in both directions, padding and a write to a pointer
  lane. Compare with a sequential byte copy. Verify the exposed and
  mixed-placement cases separately.

Measure the two indexed operands before changing counter selection.
Require direct indexing on the neutral case and original Blit with both
runtimes. Report any counter spill and its cost.

## 6. Keep the column in Y

The [rotated loop selector](../../../../src/mir6502/materialize/cfg/rotated.rs)
currently matches a temporary store before the transfer in `indexed_y`.
The resident copy begins with the transfer itself.

* Add a narrow straight-line match for the transfer, indexed load,
  indexed store and counter update. Prove A holds the induction value
  on entry and the backedge and that the transfer's flags are dead.
  Reuse counter ownership, alias, clobber, exit and cycle checks.
* Initialize Y per row, remove the transfer and use `INY` and `CPY`.
  Preserve the final counter store, row strides, live machine state and
  caller-visible summaries. Reject an observable counter, changed index,
  live Y or flags, intervening clobber or losing loop. Keep the indexed
  copy when only the counter proof fails. Keep X for full addresses.
* Inspect the linked loop and check `col=12` and `row=53` at Blit exit.
  Compare bytes and cycles against slice 5 on each runtime. Verify the
  existing Lander, Plasma and Bobs choices remain valid.

## 7. Qualify and enable

The [hand-assembled experiment](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#boing-selection-and-measured-alternatives)
saved 26 bytes in Blit and about 59% of update cycles. Measure unedited
compiler output independently. Keep the numbers out of selector logic.

| Generated result to measure at $3000 | Stock | Assembled target |
|---|---:|---:|
| Blit bytes | 84 | 58 |
| Aligned / crossing call cycles | 37,396 / 37,404 | 13,696 / 13,713 |
| Cart CPU cycles for 119 updates | 4,779,358 | 1,957,630 |
| Standalone CPU cycles for 119 updates | 4,780,072 | 1,958,348 |

1. Compare switch off and on with the [control harness](../../../benchmarks/6502-pointer-scratch/check.py)
   and [five call layouts](../../../benchmarks/6502-codegen-refresh/calls.py).
   Check stack, ordered accesses, row padding and live results. Run the
   [animation tests](../../../../tools/vm-runtime-tests/tests/reaction.rs) through
   120 frames and retain Boing's bitmap hash `b69c935a29564729`.
   Exclude the first frame from update timings. Require smaller images
   and faster aligned, crossing and animation runs on both runtimes.
   Explain differences from the assembled targets.
2. Compare the [28 images](../../../benchmarks/6502-codegen-refresh/images.py),
   available classic controls, seven kernels and [compiler work](../../../benchmarks/6502-loop-counters/README.md#regression-checks).
   Inspect every changed image. Only the two Boing images matched at
   baseline. Add no placement retries, materializations or trial emissions.
3. Enable the optimized default after qualification. Run the full affected
   MIR6502 library, integration, VM and ABI checks, including the disabled
   path. Compare direct output with [MADS](../../../../tools/check-mads-listings.sh)
   for plain and annotated listings at $3000 and $41C7. Exercise LF and
   CRLF through changed text instrumentation, rebuilding embedded fixtures
   as needed. Preserve exact binary and ATASCII bytes.
4. Publish commands, per-slice results, unchanged controls and remaining
   rejections beside the harness. Update the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md)
   and design status. Keep the switch off if a correctness, replay or
   performance regression remains unexplained.
