# MIR6502 implementation plan for indirect byte stores with Y

Implemented · 27 December 2026 · Action! on Atari 8-bit · Cartridge and standalone
· [Design](../../../MIR6502_INDIRECT_BYTE_STORES_DESIGN.md)
· [Production results](../../../benchmarks/6502-displaced-stores/release/README.md)
· [62-image audit](../../../benchmarks/6502-displaced-stores/README.md)
· [Linked trials](../../../benchmarks/6502-displaced-stores/trials.csv)

**Keep the base capture and replace the full pointer addition and
zero-offset store together.** Prove the simpler scalar form first.
Then free Y for the destination by moving an absolute source index
to X. Extend the pointer evidence separately for screen addresses and
tables of addresses. Both use the same store rewrite.

The eight implementation slices below describe the initial `-Os`
qualification. The [current design](../../../MIR6502_INDIRECT_BYTE_STORES_DESIGN.md)
also enables the store rewrite under `-O2` and `-O3`. All goals require
peepholes and late private-store cleanup on cartridge and standalone.
Keep the public options, ABI, SemIR, NIR, zero-page placement and other
backends unchanged.

| Slice | Deliverable | Expected effect |
|---|---|---|
| 1 | Recognize the two windows and freeze controls | Test inventory only |
| 2 | Bind ordinary byte stores to their pointer origins | Evidence only |
| 3 | Check the physical pair, access order and live outputs | Proof only |
| 4 | Select and replay scalar stores | REAL and direct scalar fixtures |
| 5 | Move an independent source index to X | Indexed copy fixtures |
| 6 | Track global screen pointers through updates | QR_1D in two suites |
| 7 | Track pointer values loaded from tables | Corrected TN and TNDBG |
| 8 | Qualify the combined compiler | Production results for 62 images |

## 1. Identify the windows and establish the baseline

* Add a private `indirect_stores` module beside
  [byte cleanup](../../../../src/mir6502/late_cleanup/byte.rs). Start with a
  read-only matcher exercised by tests on the body **after** `byte::apply`.
  At this point TN's source index already has two `UpdateReg` steps.
  REAL's setup is still visible before outlining.
* Match the [two accepted forms](../../../MIR6502_INDIRECT_BYTE_STORES_DESIGN.md#two-accepted-forms)
  within a single block. Recover the complete base capture, the unsigned
  byte producer in A, `AdvanceAddress` at scale one, the value operations
  and `StoreIndirect` of A at offset zero through the same fixed pair.
  Keep the capture range separate from the range to replace.
* Record routine, block, [generation-scoped sites](../../../../src/mir6502/analysis/sites.rs),
  pair, operand identities, step direction and count or immediate mask.
  Discover using typed operands. Program names and linked PCs belong
  only in tests and reports.

**Check** exact matches and single-change refusals for a different pair,
nonzero offset, word index, scaled or paged consumer, missing capture,
extra effect, second indirect source and an intervening call. Inspect
the pre-outline MIR for all three families. Explain discrepancies with
the [linked address inventory](../../../benchmarks/6502-displaced-stores/addresses.csv)
before expanding the matcher.

Freeze clean release controls at `b53f8856`. For the four corrected TN
images use the `count` hashes in [tn.csv](../../../benchmarks/6502-displaced-stores/tn.csv).
For the other 58 check [images.csv](../../../benchmarks/6502-displaced-stores/images.csv).
Preserve the historical audit and its deliberately failing copy bounds.

## 2. Carry permission for each store from verified NIR

* Extend [MIR6502 lowering](../../../../src/mir6502/lower.rs#L950) with a
  store-specific collector alongside [indexed bases](../../../../src/mir6502/lower/indexed_bases.rs#L38).
  Collect a one-byte `NirOp::Store` to a stride-one indexed place
  independently of the value expression. Start with parameter and local
  pointer cells. Leave the existing two-pointer copy collector unchanged.
* Keep a separate typed fact on the [MIR frame](../../../../src/mir6502/ir.rs#L416).
  Identify the original store by owner, block and original operation
  identity, and retain the pointer storage identity, index definition,
  access width, origin restrictions and any explicit page obligations.
  Distinguish a missing fact from an ordinary pointer with no known
  numeric address.
* Bind the lowered store to its exact capture and consumer during
  expansion. Carry that association across index shifts, or re-establish
  it uniquely from the surviving typed definitions. Validate the current
  operands before use. Invalidate ambiguous, cloned or replaced sites
  without a proven mapping. An operation number alone cannot survive
  deletion, register reuse or index cleanup.
* Reuse the [origin checks](../../../../src/mir6502/lower/indexed_bases.rs#L200)
  for ordinary inputs and restrictions forwarded through arguments.
  Account for compatible indirect calls and aliases. Preserve the
  [ordinary buffer contract](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses)
  for an unknown runtime address. Decline a volatile destination,
  a device origin on any reaching path or a lost access identity.

**Check** two stores through the same cell with different reaching
assignments, a conditional device origin, an exposed lane, a stale
binding and an earlier deletion shifting a valid site. Verify the
[REAL destination](../../../../samples/toolkit/modern/REAL.ACT#L133) and its
[local buffer argument](../../../../samples/toolkit/modern/REAL.ACT#L238).
The first two slices must leave emitted bytes unchanged.

## 3. Prove the captured base can stay in scratch

Build proofs lazily for matched routines on the current immutable
post-home body. Share evidence across sites in that body. Rebuild it
when the body, generation or physical map changes.

* Check the [pointer scratch role](../../../../src/mir6502/analysis/storage_ownership.rs)
  and exact reservations for `$AA/$AB` or `$AC/$AD`. Both bytes must
  come from the same complete capture on every entry. Reject an
  interior target, partial setup, clobber, arithmetic using the old
  address result, machine block or barrier in the window.
* Check the changed pair contents against the [physical map](../../../../src/mir6502/analysis/record_bases.rs)
  and [scoped read observations](../../../../src/mir6502/late_cleanup/scoped.rs).
  Cover both lanes, ABI and execution storage, aliases and the whole
  reachable source range including wrap. A source load must not see the
  unadvanced base in place of the old effective address. Require
  [both lanes dead](../../../../src/mir6502/rewrite/context.rs#L882) after the store.
  Preserve every application read, the final write and the next
  iteration's recapture. Overlap between ordinary buffers is allowed.
* For explicitly addressed RAM prove the possible preliminary reads
  and final accesses safe at the actual adjusted base. Preserve known
  hardware restrictions. Keep ordinary dynamic buffers unguarded.
* Use [machine liveness](../../../../src/mir6502/analysis/machine_liveness.rs)
  with successor, return and known callee obligations. Require Y and
  C/V/N/Z dead at the original store exit, plus X for the indexed form.
  A must still hold the byte written. Check instruction legality in
  the current layout.

**Check** both pairs, either lane live, a source range touching only
the high lane, a changed index home, a live flag on one successor and
a protected return register. Use `$D0FF+1` to exercise a preliminary
device read. Test valid page crossings, overlap, a pointer changed by
the store before the next iteration and a missing layout proof.

## 4. Enable scalar stores in the existing cleanup transaction

* Preserve the producer of A and replace the advance with a byte move
  from A to Y. Keep the direct byte load into A and optional immediate
  byte `AND`. Replace the consumer with a byte `MirOp::Store` to
  `MirAddr::FixedIndirectIndexedY`. Verify the [effect summary](../../../../src/mir6502/analysis/effects.rs)
  still reads Y and both pointer lanes and records the indirect write.
  Test a live X. The scalar form leaves X alone.
* Invoke the rule in [`apply_traced`](../../../../src/mir6502/late_cleanup/mod.rs#L446)
  after byte cleanup and before direct parameter consumption. Add a
  cheap physical-candidate predicate to [logical discovery](../../../../src/mir6502/late_cleanup/mod.rs#L671).
  A program with just this opportunity must reach measurement. A program
  without a matching shape must incur no extra layout or liveness pass.
* Select disjoint edits on one snapshot and splice from the end of each
  block. Reject an interior producer reference and [repair later fused
  comparisons](../../../../src/mir6502/rewrite/driver.rs#L556). Recheck the
  [entry flag guarantee](../../../../src/mir6502/late_cleanup/byte.rs#L235)
  against the routine as it stood immediately before this rule. On
  failure roll back this routine's store edits and records together.
* Add deterministic edit records to `CleanupCandidate` separately
  from the deletion proof. Replay under the candidate layout and compare
  the body and edits. Require verifier success, preserved callee contracts,
  earlier placements and captures, and a strictly smaller packaged image
  for the joint transaction. A failed trial keeps the control.
* Use the same proof during [outlined replay](../../../../src/mir6502/late_cleanup/mod.rs#L650).
  Follow the existing layout-dependent cleanup precedent to skip optional
  spill pruning when these edits depend on homes it cannot replay.
  Keep normal outlining and branch selection. Add no per-site emissions.

**Check** a scalar-only win, masked and unmasked values, a rejected
entry C or V dependency before a call, a shifted fused compare, changed
homes on replay, a failed size check and a retained outline. Run
`StrR` with controlled floating-point conversion output. Check skipped
leading zeroes, final high-bit stripping, the length byte and surrounding
guards. Keep the index producer eligible for sharing.

## 5. Enable indexed sources with independent reads

* Reuse the transaction and pair proof. Retarget the direct destination
  index load from A to Y and the direct source index load from Y to X.
  Retarget zero to three same-direction `UpdateReg` steps to X and
  change `AbsoluteIndexedY` to `AbsoluteIndexedX` with the same base,
  offset and relocation. Preserve both reads in their original order,
  including when they use the same cell.
* Require the [address resolver](../../../../src/mir6502/emit.rs#L1365) to support
  each new mode in both layouts. Reject unsupported zero-page table
  bases, mixed steps, live X and sources requiring indirect Y. Retain
  byte wrap before adding the table base.

**Check** both signs, step counts 0–3 and rejection at four. Exercise
all 256 index values at aligned and crossing bases. Include independent
cells, a mutation between reads of the same cell and a source overlapping
the destination. Compare bus-visible application accesses, stored values,
live outputs and relocated operands against the control. Include a block
where byte cleanup first creates the steps and a later comparison moves.

## 6. Admit screen pointers in global cells

Extend the per-access origin walk to global cells keyed by `SymbolId`.
Use bounded reaching definitions, including loop entry and backedges.
An unconditional full assignment can replace older origins. A partial
write, unresolved alias, missing incoming edge or exhausted proof budget
cannot. A loop needs a proven incoming value and a supported update
on each returning path.

[QR_1D](../../../../samples/benchmarks/bench/qr_1d.act#L46) reads the
[volatile screen pointer](../../../../embedded/modules/atari/os.act#L38) and
advances the destination by five after every five bytes. Keep the
ordered word read, both index reads and the updates. Distinguish a
fixed address holding a pointer from a fixed target address. Reject a
forwarded device address, an overlapping partial writer or an adjusted
literal whose original page proof no longer applies.

**Check** a neutral screen-copy fixture and both suite builds on both
runtimes. For one iteration verify all 175 output bytes at
`screen + i + 5 * floor(i / 5)`, untouched gaps and a crossing screen
base. Include a loop whose backedge introduces a restricted origin.

## 7. Admit pointer tables with proven entries

Extend the same walk to an indexed word loaded from a table of addresses.
Resolve all reaching table bindings, including assignments in other
routines. Check possible entries, relocation addends and backing objects.
Account for mutations, escapes and aliases of each table. Require a
bound on the lookup or other proof covering every reachable element.
Keep a mixed, partially overwritten or unresolved table on the control.

For [TN](../../../../samples/tn/modern/TN.ACT#L1130), trace the assignment to
`s` at the current access through both [panel tables](../../../../samples/tn/modern/TN.ACT#L439).
The assignment before the copy must cover the loop entry. Check what
can reach the next iteration. Keep unrelated uses of the same global
independent. Use the same logic for TNDBG. No program, symbol or address
gets a special case.

**Check** a generic two-table selection, one restricted entry, a
conditional rebind, a one-byte table overwrite and missing index bounds.
Run the [last-level path regression](../../../../tools/vm-runtime-tests/tests/support/tn_directory.rs#L290)
and the [size and balanced workload](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L938)
for both programs and runtimes. Check name lengths 0–8, both panels,
all depths, guard bytes, the original CIO filename and the two reads
of the loop index. Keep the corrected copy bounds.

## 8. Qualify and publish the result

Build clean control and candidate compilers in release mode. Use the
[previous qualification workflow](../../../benchmarks/6502-loop-ends-and-offsets/release/REPRODUCE.md)
with the corrected sources and new control hashes from slice 1.
Use these hand-linked projections to explain differences in the final builds.

| Program | Control cart / standalone | Projected cart / standalone | Cycles saved per store |
|---|---:|---:|---:|
| REAL | 1,535 / 1,809 | 1,523 / 1,797 | 16 |
| Benchmark suite | 4,942 / 5,653 | 4,929 / 5,640 | 18 |
| Full suite | 6,746 / 7,457 | 6,733 / 7,444 | 18 |
| TN | 8,845 / 8,859 | 8,832 / 8,846 | 18 |
| TNDBG | 11,487 / 11,501 | 11,474 / 11,488 | 18 |

* Reconcile the projected **128 bytes across ten images** with actual
  XEX sizes, selected windows, rejections, outlines, branches and loop
  layout. Compare the other 52 images byte for byte. Investigate every
  regression or missing family. Keep an unproved site on its control
  and report the exact blocker.
* Check native and `+$0200` MADS assemblies from LF and CRLF listings,
  independent fixups, maps, entry points and page costs. Run the linked
  windows against controls, including the TN eight-character path
  projection of 1,316 → 1,172 cycles. Confirm unchanged default, `-O2`,
  `-O3` and disabled-peephole outputs against their own baselines.
* Record candidates, accepted edits by form and refusal reasons. Keep
  rejected estimates separate from selected savings. Compare trace modes,
  emission invocations, internal probes, placement trials and alternating
  untraced compile times. Publish results and reproduction commands under
  `docs/benchmarks/6502-displaced-stores/release/` and update status links.

## Test scope

Use focused MIR6502 library tests for each slice. Add a dedicated
`mir6502_indirect_byte_stores` integration target and a corresponding
`indirect_byte_stores` VM target. From slice 4 include [late cleanup](../../../../tests/mir6502_late_cleanup.rs),
[register reuse](../../../../tests/mir6502_register_value_reuse.rs), [spill pruning](../../../../tests/mir6502_late_spill_pruning.rs)
and [trace controls](../../../../tests/mir6502_phase_trace.rs). Finish with the
[full MIR6502 backend checks](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks),
the opt-in TN workload and the new MADS cases.

Leave Plasma's indirect source, static destination stores, read merging,
shared Y across stores and loop induction changes for separate work.
