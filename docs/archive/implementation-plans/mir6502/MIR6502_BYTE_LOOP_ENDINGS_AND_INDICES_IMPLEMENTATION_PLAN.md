# MIR6502 implementation plan for byte loop endings and displaced indices

Implemented · 26 December 2026 · Atari 6502 · Cartridge and standalone
· [Release measurements](../../../benchmarks/6502-loop-ends-and-offsets/release/README.md)
· [Design](../../../MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md)
· [Audit](../../../benchmarks/6502-loop-ends-and-offsets/README.md)
· [62 control images](../../../benchmarks/6502-loop-ends-and-offsets/images.csv)

**All seven slices are complete.** The [production matrix](../../../benchmarks/6502-loop-ends-and-offsets/release/production.csv)
shows 319 bytes saved across 27 images. Four proposed Y adjustments in
the TN family would have exposed the entry overflow flag to a call.
Preserving that guarantee leaves 18 bytes saved per TN or TNDBG image.
The MUSIC listing repair was committed separately.

## Implementation scope
Use optimized MIR6502 with peepholes enabled and `OptimizationGoal::Size`.
Keep the public options, ABI, SemIR, NIR and other backends unchanged.
Defer the paired pointer copy, register-based counter updates and Y
reuse across multiple stores.

| Slice | Deliverable | Production effect |
|---|---|---|
| 1 | Eliminate eligible comparisons with one | Enable in late cleanup |
| 2 | Adjust small byte indices in Y | Enable in the same transaction |
| 3 | Identify carry guards and safe update blocks | Internal tests only |
| 4 | Select and emit mixed branch edits | Internal tests only |
| 5 | Verify the linked group and rollback | Internal tests only |
| 6 | Preserve bindings through rotation | Enable carry branches under `-Os` |
| 7 | Qualify the combined compiler | Publish results for both runtimes |

Use the winning MIR after slices 1–2 as input to branch discovery.
The [22 overlapping sites](../../../benchmarks/6502-loop-ends-and-offsets/loops.csv)
are the main interaction to test. A successful zero test loses the
carry proof. A rejected cleanup leaves the original guard available.

## 1. Simplify unsigned byte comparisons against one

* Add a private byte rewrite module to [late cleanup](../../../../src/mir6502/late_cleanup/mod.rs#L433).
  Invoke it after register reuse and before direct parameter consumption.
  Scan for candidate shapes before building CFG and [machine liveness](../../../../src/mir6502/analysis/machine_liveness.rs)
  facts. Include known callees and required return registers. Decline
  unresolved effects, barriers and alternate entries.
* Match a direct byte load into A and a final unsigned flags-producing
  `Compare` of A with one for `Lt` or `Ge`. Require a branch on that
  carry result. For a fused comparison verify the exact block and
  operation index. Require C, N and Z dead on entry to both successors.
  Testing liveness before the branch would include its own use of carry.
* Remove the comparison and replace the logical condition atomically
  with `FlagTest`. Map `CClear` to `ZSet` and `CSet` to `ZClear`.
  Retain both edges and their order. Follow the [zero comparison precedent](../../../../src/mir6502/materialize/ssa_lite.rs#L3893).
  Keep the existing producer verifier strict.
* Record deterministic edits separately from store deletions. Include
  them in discovery, selection at physical homes, final placement replay
  and [outlined replay](../../../../src/mir6502/late_cleanup/mod.rs#L633).
  Check the combined program, edit identities, callee contracts, earlier
  decisions and strict XEX saving. Retain the control on failure.

**Check** all 256 values for both tests, fused and plain conditions,
inverted physical fallthrough and a branch around a jump. Reject signed
or word comparisons, stale producers, intervening flag writes and each
live flag on either edge. Exercise a program with no other cleanup and
one with an earlier deletion shifting the producer. Compare the selected
sites with the [comparison inventory](../../../benchmarks/6502-loop-ends-and-offsets/compares.csv).

## 2. Lower small byte offsets to Y steps

* Extend the same discovery and replay path. Match a byte `Binary`
  in A with explicit clear carry for addition or set carry for
  subtraction, ignored carry output and an immediate magnitude.
  Require a byte move to Y followed by an absolute or indirect byte
  access through Y. Permit one intervening direct load into A for
  a store. Leave the actual access and pointer setup intact.
* Prefer a direct load into Y from the same byte when the resolved
  addressing mode allows it at equal length. Otherwise retain the
  existing A producer and transfer A to Y. Use `UpdateReg` for one
  to three steps after a direct load or one to two after a transfer.
  Check the actual encoded saving. Preserve the byte's wrap before
  base addition and require A, C and V dead after the original move.
* Apply nonoverlapping edits deterministically using current facts.
  Repair surviving compare references with the [splice helper](../../../../src/mir6502/rewrite/driver.rs#L556).
  Invalidate stale operation positions and liveness before further
  discovery. Allow a Y rewrite and a later zero test in the same block.
  Keep both rules in one cleanup measurement and replay.

**Check** both signs and input forms across all byte values, absolute
and zero-page index homes, page crossings and the first break-even
magnitude. Verify access order, Y, N, Z and written bytes. Reject live
A, C or V, carry chains, unsupported addressing modes, volatile
boundaries, scaled indices and full pointer advances. Cover an index
already in A at block entry. Reconcile [TN, Boing and MrRobot](../../../benchmarks/6502-loop-ends-and-offsets/indices.csv)
on both runtimes.

## 3. Prove carry on entry to the update

Extend the [branch inventory](../../../../src/mir6502/branch_sharing.rs) on the
selected image after outlining and ordinary relaxation. Keep candidate
discovery callable from tests until slice 6.

* Join a two-byte `BCC` or `BCS` to its actual taken and fallthrough
  edges. Verify the unbiased relative fixup, branch polarity and
  adjacency to the next physical block. Count incoming MIR **edges**
  and inspect linked references, callable entries and address
  observations separately.
* Require the fallthrough as the sole entry to a block containing one
  byte increment or decrement of direct memory, X or Y and a backward
  unconditional jump. Check the exact native update, unchanged carry,
  empty edge arguments and a unique unbiased `Word16` relocation to
  the original block in the same routine. Exclude protected spans,
  machine code, internal entries, implicit returns and ambiguous edges.
* Retain the guard, update block, destination and polarity by stable
  identities. Use control offsets only for measurement. Carry is clear
  after a fallthrough from `BCS` and set after one from `BCC`.

**Check** all six update instructions, a guard testing a different
byte, reversed logical arms and an owner with assembly elsewhere.
Reject both paths entering the update, an entry at the jump opcode
or operand, a word update, a changed carry and a mismatched target
with a coincident address. Reproduce the [Sieve rejection](../../../benchmarks/6502-loop-ends-and-offsets/loops.csv)
and accept the independent register update in Plasma.

## 4. Select and emit both branch edit lengths

* Keep existing [sharing selection](../../../../src/mir6502/branch_sharing.rs#L245)
  first. Add distinct bindings for carry branches. Skip redirected
  guards, pinned jumps and overlapping edits. Consider remaining sites
  in control instruction order. Permit a plan containing only carry
  branches.
* Replace the fixed three-byte projection in `Cuts` with checked
  positions and lengths. A shared jump disappears entirely. A carry
  replacement retains its opcode position, changes the opcode and
  operand, and shortens the instruction by one byte. Recheck all
  displacements against the complete group from each new branch end.
* Resolve the same bindings in [layout probes](../../../../src/mir6502/emit.rs#L341)
  and [terminator emission](../../../../src/mir6502/emit.rs#L4624). Keep the
  unconditional MIR successor. Emit the inverse of the actual guard
  to the original destination with a `Relative8` fixup. Reject the
  optional group if relaxation changes the required shape or reach.

**Check** −128 and −129, a jump brought into range by an earlier cut,
mixed lengths on either side of a destination, a shared jump that
must remain absolute and a carry-only plan. Force the binding in
internal emission tests and compare the probe and final fixups.

## 5. Verify the complete linked trial

Extend [branch validation](../../../../src/mir6502/branch_sharing/validation.rs)
to reconstruct the expected image from control bytes and bindings.
Replace each shortened jump's `Word16` relocation with exactly one
`Relative8` to the projected original destination. Reconstruct sharing
deletions independently. Check both guard paths, unchanged update bytes,
all other relocation kinds and addends, maps, RUNAD and storage.

Replay the retained [placement and outline proofs](../../../../src/mir6502/outline.rs#L502).
Require a smaller packaged XEX and known, nonincreasing occupied end.
Use one grouped finalization for any nonempty plan and none for an empty
one. On failure retain the complete pre-trial artifact, diagnostics and
trace selection. Avoid subset retries and fresh placement searches.

**Check** corrupt polarity, a stale entry, a shifted operand, wrong
relocation kind or target, missing history, lost outline binding,
unknown occupied end and size tie. Assert exact rollback and the same
trial bound for a single site and a mixed group.

## 6. Integrate rotation and enable carry selection

* Extend the [early eligibility check](../../../../src/mir6502/branch_sharing.rs#L423)
  used by [proof retention](../../../../src/mir6502/outline.rs#L459) so a
  carry-only candidate retains evidence even without repeated jump
  destinations or a profitable outline. Enable discovery in the
  [existing selector](../../../../src/mir6502/mod.rs#L735) under the size gate.
* Protect the guard and update from separation. In [loop costing](../../../../src/mir6502/loop_layout/cost.rs#L256)
  account for the always-taken branch and page penalty, including
  edges across a rotated region. Reject unpriceable rotations.
  [Revalidate](../../../../src/mir6502/loop_layout.rs#L313) the original bindings
  at their new positions. A failed rotation keeps the pre-rotation winner.
* Distinguish candidates, accepted edits, bytes and refusal reasons
  by rule. Keep grouped trials separate from internal emission probes.
  Do not attribute rejected edits to the selected artifact.

**Check** both outcomes of the descending-loop conflict, a rotation
that would break a guard, an unrelated profitable rotation, page
crossings and a target moved out of range. Extend the [linked transfer
tests](../../../../tools/vm-runtime-tests/tests/branch_sharing.rs) to exercise
both guard paths. Change the counter to `$FF` after the guard and
before `INC`. The wrapped zero must still take the back edge.
Verify unchanged XEX output with tracing off, full, filtered and
truncated. Compare default, `-O2`, `-O3` and disabled-peephole builds
against their own controls.

## 7. Qualify the combined compiler

Compare clean release builds of `c8144470` and the implementation.
Use the [audit matrix and workload](../../../benchmarks/6502-loop-ends-and-offsets/REPRODUCE.md)
and check control hashes against the [previous release](../../../benchmarks/6502-branch-destinations/release/production.csv).
Use the **general** column for projections. The audit's `combined`
column includes the deferred filename copy.

| Program | Control cart / standalone | Projected cart / standalone |
|---|---:|---:|
| TN | 8,864 / 8,878 | 8,844 / 8,858 |
| TNDBG | 11,506 / 11,520 | 11,486 / 11,500 |
| MrRobot | 11,590 / 11,884 | 11,579 / 11,873 |
| Full suite | 6,786 / 7,497 | 6,746 / 7,457 |

* Reconcile 88 comparisons, 38 Y adjustments and 61 remaining carry
  branches against production choices. Explain deviations from 327
  bytes across 27 images, including changes to cleanup, sharing and
  rotation. Check the other 35 controls for byte identity and investigate
  any size regression. Preserve the historical audit files.
* Reassemble LF and CRLF listings at the native origin and `+$0200`.
  Check independently relocated bytes, maps and deferred data. Report
  the [MUSIC listing issue](../../../benchmarks/6502-loop-ends-and-offsets/REPRODUCE.md#music-listing)
  separately and check both fresh shifted compiler builds.
* Exercise changed production instructions against controls, including
  page penalties with py65. Run TN and TNDBG directory, menu, dispatch,
  panel and copy checks on both runtimes. Report arena addresses, peak
  stack and cycles against [baseline runs](../../../benchmarks/6502-loop-ends-and-offsets/timings.csv).
* Record median compile times for alternating untraced release builds,
  analysis passes, placement trials, emission invocations, internal
  probes and grouped branch trials. Publish the measurements and
  reproduction commands next to the audit. Update design and plan status.

## Test scope

Run focused MIR6502 library tests as each rule lands. For slices 1–2
include [register reuse](../../../../tests/mir6502_register_value_reuse.rs),
verifier, placement replay and corresponding VM cases. For slices 3–6
include branch sharing, emission, outline, [loop layout](../../../../tests/mir6502_loop_layout.rs),
[phase trace](../../../../tests/mir6502_phase_trace.rs) and [VM rotation](../../../../tools/vm-runtime-tests/tests/loop_layout.rs)
as their consumers change. Finish with the [full MIR6502 backend checks](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks),
the opt-in TN workload, new MADS cases and
`cargo test --release --locked --lib compiler::artifacts::`.
