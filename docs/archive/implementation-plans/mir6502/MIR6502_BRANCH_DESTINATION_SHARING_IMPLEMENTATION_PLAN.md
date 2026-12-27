# MIR6502 implementation plan for local branch destination sharing

Implemented · 26 December 2026 · Atari 6502 · Cartridge and standalone
· [Release results](../../../benchmarks/6502-branch-destinations/release/README.md)
· [Design](../../../MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md)
· [Audit](../../../benchmarks/6502-branch-destinations/README.md)
· [Linked sites](../../../benchmarks/6502-branch-destinations/sites.csv)

**Reuse an existing jump to remove three bytes from a conditional
terminator under `-Os`.** The first four slices exercised the implementation
through internal tests. Slice 5 enabled production selection after loop
layout could preserve the result. The steps below record the planned
checks. The [release report](../../../benchmarks/6502-branch-destinations/release/README.md)
records the measurements.

| Slice | Deliverable | Revision or evidence |
|---|---|---|
| 1 | Identify source branches and retained jumps | `b55e26c4` |
| 2 | Select compatible deletions | `095194ad` |
| 3 | Emit all three replacements | `f7d85257` |
| 4 | Verify one linked trial and rollback | `b9a2b0d2` |
| 5 | Integrate loop layout and enable `-Os` | `c769fd6e` |
| 6 | Qualify both runtimes | [62 images](../../../benchmarks/6502-branch-destinations/release/production.csv) |

Use the [selected image](../../../../src/mir6502/mod.rs#L732) after ordinary
relaxation and outlining, before loop rotation. Keep the MIR program,
ABI, placement decisions and public options unchanged. Exclude separate
jump blocks, outlined redirects and return shortcuts, including the
[extra six bytes in TN](../../../benchmarks/6502-branch-destinations/README.md#what-to-defer).

## 1. Identify safe transfers in the linked image

* Add a private `mir6502::branch_sharing` module. Join verified
  [terminators and edges](../../../../src/mir6502/ir.rs#L1702) to the winning
  [block ranges and terminator offsets](../../../../src/mir6502/preparation.rs#L95).
  Key a jump by routine, block and original outgoing edge. Record the
  destination block separately. Keep offsets local to this image.
* Match `FlagTest` and `FusedCompare` with empty edge arguments. Check
  the emitted predicate, unique `Relative8` skip of three bytes, exact
  five- or eight-byte span and both successors. Distinguish a skip to
  the next physical block from a skip to the second jump in this span.
* Index ordinary unconditional jumps and either surviving jump in a
  single-condition terminator. Require opcode `$4C` and a unique unbiased
  `Word16` relocation to the correct block entry in the same routine.
  Inspect incoming references, callable entries and address observations.
  Only the source's own skip may enter a deleted second jump.
* Exclude machine code, multi-flag branches, operation-internal branches,
  calls, indirect jumps, return substitutions, unresolved entries and
  [protected outline spans](../../../../src/mir6502/outline/sharing.rs#L372)
  at either end. Allow proven sites in a routine containing assembly
  elsewhere, provided its bytes and entry references remain valid.

**Check** matching on real emitted layouts. Reject coincident addresses
with different block identities, biased or duplicate fixups, entry into
an operand and a branch followed by a separate jump block. Include an
interior jump preceded by a store that a redirected branch must bypass.

## 2. Choose a deterministic group without emission

* Group jumps by routine and destination. Visit five-byte sources,
  second jumps of eight-byte sources, then remaining first jumps.
  Within each class use original instruction order.
* Project prior deletions and the proposed three-byte cut using checked
  arithmetic. Give [ordinary relaxation](../../../../src/mir6502/emit.rs#L611)
  priority if the successor itself fits. For a retained jump require
  `−128 ≤ projected_jump − (projected_branch + 2) ≤ 127`.
* Exclude the source terminator and deleted jumps. Prefer unconditional
  or already pinned jumps, then shortest absolute displacement, then
  original position. Pin the chosen edge immediately. Allow multiple
  users and deletion of its sibling. Delete at most one arm per source.
  Recheck every binding against the complete set of cuts.

**Check** forward displacements +130 and +131 before the cut, backward
−128 and −129, mutual candidates, ties, multiple users and a direct
branch enabled by shortening. Reproduce the [TN Handle dependency](../../../benchmarks/6502-branch-destinations/README.md#why-include-both-arms)
where the first jump survives and its sibling disappears. Include a
protected nearest jump with a farther eligible match as in MrRobot.

## 3. Emit the frozen choices

Pass the bindings through [layout and relaxation](../../../../src/mir6502/emit.rs#L341)
and [terminator emission](../../../../src/mir6502/emit.rs#L4624). Resolve original
edges on each probe and final write, including deferred storage layouts.
Bind one private label per pinned jump at its opcode, even when removing
its sibling moves it. Preserve emitter tracking and source ranges.

Use the [design's three encodings](../../../MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md#scope-and-machine-semantics).
Invert the emitted branch for the only or first jump and keep its
polarity for the second. Use the existing [opcode inverse](../../../../src/mir6502/emit.rs#L4876).
If a new direct relaxation conflicts with a binding or a label cannot
be resolved, fail the optional group. Never silently omit one rewrite.

**Check** all eight branch opcodes, both physical successor orders,
forward and backward references, label collisions and stale bindings.
Build a synthetic first-arm deletion with a pinned second arm. All eight
double-jump wins in the audit removed the second arm. Execute both
outcomes over 64 flag combinations and compare successor, A/X/Y, flags,
SP and memory guards. Verify taken page crossings separately.

## 4. Verify one grouped finalization

* Retain the winning placement and cleanup history on both the
  [initial](../../../../src/mir6502/mod.rs#L679) and [resumed](../../../../src/mir6502/preparation.rs#L237)
  paths for plausible size candidates. Reuse the [existing evidence](../../../../src/mir6502/outline.rs#L448)
  carried by an accepted outline or the unoutlined winner. Separate
  evidence retention from collecting outline operations. Branch sharing
  must work with outlining disabled, absent or rejected.
* Keep the control intact. An empty plan returns immediately. Otherwise
  invoke [normal finalization](../../../../src/mir6502/mod.rs#L819) once with
  the frozen bindings and any accepted outline. Preserve normal internal
  relaxation probes. Do not retry subsets, rematerialize or rerun placement.
* Reconstruct the expected changes from the control. Check both paths,
  exact final displacements, unique relative fixups to retained opcodes
  and absolute fixups to their successors. Account for all other bytes
  and fixups, including low/high relocations and addends. Reject any
  unexplained change. Verify maps, callable signatures, RUNAD identity,
  fixed homes and the [permitted deferred slide](../../../../src/mir6502/emit.rs#L954).
* Replay [physical relocation](../../../../src/mir6502/parameter_homes/physical.rs#L197),
  [late decisions and cleanup](../../../../src/mir6502/outline.rs#L502) and any
  [active outline](../../../../src/mir6502/outline.rs#L768). Require a strictly
  smaller formatted XEX and known, nonincreasing occupied end. On any
  failure keep the control output, diagnostics and artifact snapshot.

**Check** missing evidence, corrupt opcodes and fixups, changed entries,
invalid homes, lost outline redirects, unknown end, size ties and failed
finalization. Assert identical rollback and zero or one extra emission
invocation for the group, independent of site count.

## 5. Integrate loop layout and enable size builds

* Insert selection between [outlining and loop layout](../../../../src/mir6502/mod.rs#L734)
  for optimized MIR6502 with peepholes enabled and `OptimizationGoal::Size`.
  Pass the winning bindings and outline to the existing rotation trial.
* In [loop costing](../../../../src/mir6502/loop_layout/cost.rs) follow the real
  taken and untaken paths, including the retained jump and taken page
  penalty. Check moved sources, interior targets and edges crossing the
  region. Decline rotations with unpriceable effects. Keep independent
  profitable rotations available.
* Extend [permutation validation](../../../../src/mir6502/loop_layout/validation.rs)
  to rebind the same choices and recheck all transfers and outlines.
  A rejected rotation keeps the smaller pre-rotation image. Never
  select another group during rotation.
* Trace candidate and deletion counts by form, pinned targets, grouped
  trials, rejection reasons and linked savings. Keep rejected attempts
  separate from the selected artifact.

**Check** accepted and rejected rotations with and without outlines,
including an out-of-range jump after movement. Compare full, filtered,
truncated and disabled tracing. Require unchanged output for default,
`-O2`, `-O3` and disabled peepholes. Cover both runtimes.

## 6. Qualify the combined compiler

Use clean release builds of `70bc9fdb` and the implementation. The
[audit reproduction](../../../benchmarks/6502-branch-destinations/REPRODUCE.md)
uses the same control compiler at `2a4ab863`. Reuse the [32 release](../../../benchmarks/6502-address-across-calls/collect.py)
and [30 additional](../../../benchmarks/6502-address-across-calls/focused.py)
cases. Apply historical hash assertions only to the control. Compare
production XEX files against the **local** column of the [audit](../../../benchmarks/6502-branch-destinations/images.csv).

| Program | Control cart / standalone | Audit projection cart / standalone | Bytes saved per runtime |
|---|---:|---:|---:|
| TN | 8,882 / 8,896 | 8,864 / 8,878 | 18 |
| TNDBG | 11,521 / 11,535 | 11,506 / 11,520 | 15 |
| MrRobot | 11,602 / 11,896 | 11,590 / 11,884 | 12 |

* Reconcile 50 single-jump and eight double-jump deletions, 174 bytes
  across 16 images, and the 46 unchanged controls. Join each local
  [trial](../../../benchmarks/6502-branch-destinations/trials.csv) to the site
  records by case and artifact, since some reuse the simple trial.
  Explain differences by site, including changes due to selecting
  before rotation. Require no size regressions and byte identity where
  no change was accepted.
* Reassemble production listings with MADS at two origins using LF and
  CRLF input. Verify payload, relocations, RUNAD, maps and deferred data.
  Run the TN and TNDBG directory, panel, copy and dispatch workloads.
  Report cycle deltas, arena addresses and peak stack against the
  [control timings](../../../benchmarks/6502-branch-destinations/timings.csv).
* Report median compile times, emission invocations, internal probes,
  placement trials and grouped trials separately. Keep the zero-or-one
  trial bound for sharing. Publish the comparison and commands alongside
  the audit, link the results and update the design and plan status.

## Checks by slice

Run filtered `mir6502::branch_sharing::` library tests throughout. Add
emission and VM transfer tests in slice 3, outline and placement tests
in slice 4, then [loop layout](../../../../tests/mir6502_loop_layout.rs),
[phase trace](../../../../tests/mir6502_phase_trace.rs) and [VM rotation](../../../../tools/vm-runtime-tests/tests/loop_layout.rs)
coverage in slice 5. For slice 6 run the [MIR6502 backend checks](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks),
including the full 6502 VM suite and opt-in TN workload, plus
`cargo test --release --locked --lib compiler::artifacts::` and the
new MADS cases. Reuse passing checks from the same revision.
