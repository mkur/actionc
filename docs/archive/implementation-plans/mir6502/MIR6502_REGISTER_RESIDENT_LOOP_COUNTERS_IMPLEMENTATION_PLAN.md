# MIR6502 implementation plan for register-resident loop counters

23 December 2026 · [Implemented in six slices](../../../benchmarks/6502-loop-counters/README.md) · [Design](../../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md)
· [Code generation priorities](../../snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#current-order)
· [Mad Pascal comparison](../../../benchmarks/6502-loop-counters/calls.csv)

**Start with the inner XOR loop in Lander.** Keep the column in Y
through the reads, store and backedge. Then use X where the body needs
Y for something else. Keep direct pointer use independently selectable.
The source should stay readable with ordinary pointer parameters, local
bytes and named intermediate results.

Commit each slice with its focused tests and measurements. Keep SemIR,
NIR, the ABI, home selection, emission and sample defaults unchanged.
Defer simultaneous promotion of two induction variables, pointer hoisting
across rows and changes to hardware bus accesses.

## Baseline and pass order

Start from clean `f63c7a8a`. Save the MIR before and after pointer
retention, final listings, linked sizes, execution results and compiler
work counts. Compare each slice with its immediate predecessor and the
clean baseline. Keep the experimental demo inputs separate. The Action!
versions of the two demo kernels and their VM tests are workspace changes.
Use small, self-contained Action! fixtures in the regression suite so a
clean checkout can exercise the same cases.

| Workload | Standalone cycles / routine bytes | Comparison | What to measure |
|---|---:|---:|---|
| [Lander](../../../../samples/reaction/lander.act#L84) | 2,171 / 62 | 1,787 / 58 | Y with the scratch write retained |
| [Boing](../../../../samples/reaction/boing.act#L170) | 42,388 / 90 | 37,396 / 84 | X with both full address calculations retained |
| [Plasma](../../../../samples/demoscene/plasma.act) | 13,340 / 102 | — | Row in X, then direct use of the pointer at the join |
| [Unlimited Bobs](../../../../samples/demoscene/unlimited-bobs.act) | 4,036 / 99 | 3,172 / 87 | Direct pointer use, then the column in Y |

The [blitter comparisons](../../../benchmarks/6502-codegen-refresh/calls.csv)
are hand-edited counter trials on both runtimes. Bobs used an explicitly
placed pointer and a memory counter. Its 864-cycle saving measures a
different change. Report the two effects separately. Reproduce the
[measurement conditions](../../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#measurement-scope)
before interpreting small cycle differences.

The [core selector](../../../../src/mir6502/materialize/cfg.rs) sees head-tested
loops. [Materialization](../../../../src/mir6502/materialize.rs) then selects the
latch and may rotate the loop. In the [late pipeline](../../../../src/mir6502/mod.rs),
pointer retention exposes Lander's shared Y and Boing's shared zero
index. Both loops already jump from the preheader to the body and from
the increment to a separate test block. Inspect these boundaries with
`actionc-emit --trace-mir6502` and `--trace-routine` on each runtime.
Use the selected attempt's input and output, since speculative attempts
can have different homes and control flow.

## 1. Recognize rotated byte loops and prove counter ownership

1. Add a read-only query alongside [counted-loop analysis](../../../../src/mir6502/analysis/counted_loops.rs).
   Reuse the comparison, edge, initialization, latch and final-read
   helpers. A rotated test has just the latch as predecessor. The body
   entry has the preheader and continuing test edge. Keep these facts
   separate from the head-tested candidates consumed by core rotation.
2. Require an unsigned byte, a constant start below an exclusive bound
   of at most 255, one unit increment, one exit and an acyclic body after
   removing the backedge. Prove the same counter reaches the test and
   that every path updates it exactly once. Record typed sites, including
   the initialization, update, compare, branch producer and exit edge.
   Initially admit straight-line bodies. Add joins in slice 4.
3. Use [address control](../../../../src/mir6502/analysis/storage_ownership/source_objects.rs)
   on verified MIR before home rewriting. Retain the eligible routine,
   object and byte identities with the selected input. Carry the same
   evidence through [resumed compilation](../../../../src/mir6502/preparation.rs)
   and preservation replay. Reject missing or changed bindings, including
   ambiguous inlined copies. Avoid cloning the program for this query.
4. Resolve the exact byte against the [physical map](../../../../src/mir6502/analysis/record_bases.rs).
   Check reads and writes to both lanes of wider operands, pointer cells,
   fixed scratch, ABI slots, numeric references and shared live homes.
   Allow only ordinary pointee accesses to disregard a hidden counter.
   Keep the existing general alias checks intact. Calls, helpers,
   barriers, machine blocks and volatile effects remain disqualifying.

**Exit check.** Unit-test loops produced by the real rotation helper and
independently built CFGs. Include a nonzero start, one trip, bounds 254
and 255, an inner loop, skipped entry, 256 trips, descending and signed
loops, non-unit steps, a second entry, early exit and an extra write.
Test inline and ZP counters, address-taking, fixed placement, a physical
alias and changed placement on replay. Require byte-identical images.

## 2. Carry the column in Y through an indirect update

1. In [pointer retention](../../../../src/mir6502/materialize/pointer_retention.rs),
   run the new selection after direct and shared-index edits settle in
   `apply_with_bounded_calls_traced`. Use the optimized loop-retention
   path, excluding promotion and call-only mode. Check the program and
   routine filters so an eligible indirect loop can qualify even when
   no pointer edit succeeds. Use a cheap shape check before requesting
   physical facts. Share the existing carrier helpers in `materialize/cfg.rs`.
2. Build fresh [machine-value facts](../../../../src/mir6502/analysis/machine_values.rs)
   and liveness for the edited routine. Prove A equals the column on
   first entry and after the reload and compare. Account for every use
   before redefinition. For the [Lander sequence](../../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#choosing-the-register),
   initialize Y once, replace the scratch store with a store from Y and
   drop the transfer. Preserve the existing indexed load, XOR and store.
   Check implicit Y and flag effects as well as named operands.
3. Use `UpdateReg` and compare Y against the normalized bound. Keep
   the test block and repair fused producer indices. Start with one
   writeback on the sole exit before any read, including a later call.
   Require dead or exactly reproduced A, old Y and live flags on all
   edges. Reject extra consumers, a shared exit that would execute the
   writeback on another path, or a changing register on any body path.
4. Compare with the actual rotated memory form using
   `estimated_routine_layout_bytes` and [operation costs](../../../../src/mir6502/rewrite/posthome.rs).
   Count setup and writeback once, the body and test once per trip,
   the taken edge for all but the last trip and the final exit once.
   Include transfers, branch expansion and page penalties. The generic
   cost helper sees a logical local as absolute even when its selected
   home is in ZP. Resolve changed operands against the map for this
   comparison and test both placements. Cancel only identical costs.
   Reject unknown deltas or a failure to save both bytes and cycles.
   Unit-test a losing short loop and a crossing branch.
5. Apply the winning blocks atomically. Rebuild CFG and liveness before
   another choice. Keep the existing proposal verification, frame,
   callee and linked cost checks. Check caller-visible register and flag
   summaries as well as local liveness. Rerun selection on the proposed
   map and through [preservation replay](../../../../src/mir6502/late_cleanup/preservation.rs)
   after layout changes. A local rejection keeps pointer edits eligible.
   Failed final validation returns the input to the whole transaction.

**Exit check.** Verify the three ordered accesses, scratch value on each
iteration, final column and absence of per-byte column traffic. Test a
changed incoming A, live N/Z from the transfer, live exit registers,
overlap and a stale proof. Require smaller and faster Lander calls on
cartridge and standalone, both aligned and crossing. The crossing trial
went from 2,184 to 1,800 cycles.

## 3. Use X when Y belongs to the address calculation

Extend the same candidate builder to X. In Boing the first
`MaterializeIndexedAddress` consumes the incoming A and the second uses
a reload of the column. Supply both with `TXA` at their original use
sites. Keep the two 16-bit additions, carry chains, scratch pairs, zero
index and source-before-destination order. Use `INX`, `CPX` and `STX`.
Check each implicit clobber and any flag use between the transfer and
the addition. Never substitute X for the index of `(zp),Y`.

Try at most one candidate per register against the same input. Choose
the smallest qualifying form, breaking ties by cycles and then a stable
register order. If neither wins, keep the current body. Leave the
[shared-index bus checks](../../../benchmarks/6502-shared-index/README.md#why-boing-keeps-the-additions)
unchanged.

**Exit check.** Require a counter win with the pointer rewrite blocked.
Verify both additions and scratch writes, one source read and one
destination write per byte. Cover a live X, a clobber on the second
addition, an extra A use and a page carry. Require Boing to improve on
both runtimes and alignments. The crossing trial went from 42,396 to
37,404 cycles. Recheck that Lander still chooses Y.

## 4. Carry X across a branch and join

Extend the body proof to acyclic diamonds. Propagate the incoming
register value and flag requirements to each successor. Require
agreement at the join and compare the cycle delta on each path. Bound
the work with one merge per block in topological order.

For Plasma, remove the row reload into Y and retarget the absolute
wave-table load to X using the existing indexed-address rewrite.
Check the original Y and N/Z consumers before dropping the reload.
Remap the fused conditional producer. Keep Y available for offset 2
on each arm and offset 1 after the join. Keep the pointer increment
and its carry exactly once per row. Leave the joined pointer setup in
place for the first measurement.

**Exit check.** Exercise both arms, a one-arm X clobber, a live Y at
the join, a divergent counter write and a changed flag producer.
Check all 160 updates, both display lists, stray pointer bits, all
256 wave values and untouched surrounding bytes. Time only the update
routine. Record the row-counter saving separately from slice 5.

## 5. Use a resident pointer for a complete byte operation

Extend [direct pointer use](../../../../src/mir6502/materialize/pointer_retention/direct.rs)
independently of the counter choice. The current matcher handles a
single load and some short bitwise updates. A load-only substitution
cannot remove a setup whose pair is still needed by the store.

1. Recognize a bounded, single-block sequence from pair setup through
   the last dependent access. Cover a Y setup and payload calculation
   before a store, and a load followed by byte mask operations and a
   store to the same pair and index. Preserve operand reads in order.
   This covers Plasma's joined store and Bobs' masked merge.
2. Reuse `owned_pair`, the complete-pair proof and scratch liveness.
   Require both lanes initialized and unchanged from capture through
   each use. Reject nonadjacent or wrapping pairs, a possible write
   to either lane, changed Y, observable setup or live scratch outputs.
   Take the pointer at the original use on each iteration. In Plasma
   retain the capture after the join.
3. If setup removal exposes a staged column, use a direct Y load only
   when the temporary store and reload can disappear and A and flags
   agree or are dead. Otherwise retain the required scratch state. Test
   and measure this with the counter left in memory.

**Exit check.** Require direct pointer use with a blocked counter in
an independent fixture. Cover one missing lane, a pointer that can
overwrite its own cell, a live temporary, a later scratch read and a
changed physical mapping. Measure Bobs with matched table offsets and
named mask and pixel variables. Check 48 ordered merges and the first
eight-bob draw. Report any remaining gap to the fixed-pointer build
and the proof that prevented selection.

## 6. Free Y for the Bobs column and qualify the result

The sprite index and column both currently use Y. When a single load
feeds only absolute-indexed reads, try loading that index into a dead X
and retargeting the reads together. Preserve load order, addressing
width, flags and every following X use. This leaves Y available for the
three-byte column. The sprite index still increments in memory and
survives row transitions. Charge the register change to the Y candidate
and decline it if the combined edit loses. Preserve a safe pointer-only
improvement when the register choice fails.

**Exit check.** Exercise all four shifts, 16 row resets, both rejected
pages, the last allowed start and a crossing destination. Compare the
full bitmap, guards and ordered writes against the reference. Include
a second table consumer that needs the original Y and a live X after
the reads. Keep the assembly paths and demo timing defaults unchanged.

## Verification and reporting

* Run focused library tests for the changed analysis, CFG helpers,
  [pointer rewrites](../../../../src/mir6502/materialize/pointer_retention_tests.rs)
  and preservation. Exercise [loop consumers](../../../../tests/mir6502_loop_consumer.rs),
  [pointer retention](../../../../tests/mir6502_pointer_retention.rs) and
  [late cleanup](../../../../tests/mir6502_late_cleanup.rs) through their actual
  entry points. Cover disabled optimizations, call-only mode, both
  runtimes, relocation and selected versus rejected proposals.
* Use the VM targets [address_generation](../../../../tools/vm-runtime-tests/tests/address_generation.rs),
  [pointer_retention](../../../../tools/vm-runtime-tests/tests/pointer_retention.rs)
  and [reaction](../../../../tools/vm-runtime-tests/tests/reaction.rs). Compare
  ordered accesses, stack, final homes, live flags and register values.
  Run the [blitter harness](../../../benchmarks/6502-codegen-refresh/calls.py)
  with aligned, crossing and overlapping buffers at offsets −1, 0 and
  +1. Cover Plasma on both runtimes and Bobs standalone. Normalize host
  text before fixture instrumentation and test LF and CRLF.
* Before the last commit run the affected MIR6502 and 6502 VM suites,
  including ABI, MADS and reassembly at a second origin. Rebuild the
  [28 images](../../../benchmarks/6502-codegen-refresh/images.py) and run the
  [seven kernels](../../../benchmarks/6502-codegen-refresh/reproduce.md#cpu-measurements).
  Investigate any linked growth, timing regression or new ZP use.
  Compare [compiler work](../../../benchmarks/6502-multiplication-specializations/measure.py)
  for the suite, TN, Mr. Robot and both blitters. No per-register
  emissions, new placement trials or repeated global searches.
* Publish per-slice results beside the comparison CSV. Record routine
  and image bytes, cycles by alignment, selected register, pointer
  decision and first failed proof. Count each loop once in the selected
  attempt. Exclude replay and speculative attempts. Update the
  [counted-loop contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#counted-loop-facts-and-latch-selection)
  as each new form becomes available.
