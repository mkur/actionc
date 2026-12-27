# MIR6502 runtime provider consistency

Implementation completed · 22 December 2026 · Atari 6502

See the [qualification report](../../../benchmarks/6502-provider-consistency/README.md)
for the final measurements, coverage and remaining limits.

Implement the [provider consistency design](../../../MIR6502_RUNTIME_PROVIDER_CONSISTENCY_DESIGN.md).
**Equal verified effects must give the same safety decision on cartridge
and standalone.** Start with the unresolved `SArgs` read in Lander. Then
address the program-wide exclusion of runtime work bytes in Boing.

Commit each numbered slice separately with its focused tests and measured
outcome. Compare adjacent revisions with the same pending edits, inputs and
options. Keep changes in MIR6502 and its tests. Preserve the ABI, runtime
sources, NIR, samples, placement order, trial count and cost rules.

## 0. Establish paired controls

Use the [shared-index report](../../../benchmarks/6502-shared-index/README.md#whole-calls)
at `c1174320` as the reference. Reproduce the four calls at `$3000` before
changing selection. Record the compiler revision, pending changes, runtime,
origin, image digest and selected placement. Keep clean and workspace
comparisons separate.

| Routine | Runtime | Procedure bytes | Aligned cycles | Crossing cycles | Evidence to capture |
|---|---|---:|---:|---:|---|
| BlitXor | cart | 62 | 2,171 | 2,184 | Direct indexed XOR |
| BlitXor | standalone | 78 | 3,041 | 3,054 | Final `$AC/$AD` copy and payload spill |
| Blit | cart | 90 | 42,388 | 42,396 | Both pointers in ZP |
| Blit | standalone | 101 | 43,807 | 43,816 | Destination outside ZP |

Add two small programs to the existing [address generation](../../../../tools/vm-runtime-tests/tests/address_generation.rs)
and [runtime library](../../../../tools/vm-runtime-tests/tests/runtime_library_contracts.rs)
controls. In each, call the measured leaf and a separate routine from
`Main`. Have the separate routine require either a five-byte capture or
`MoveBlock`. Compare with a version without that call. Confirm the runtime
entry survives linking. Add a caller with a value live across a real
clobber and a buffer explicitly overlapping a candidate byte.

Assert execution results and access order immediately. Record current
differences in the [phase trace](../../../MIR6502_PHASE_TRACING.md#reading-evidence).
Add assertions for the improved decisions in the slices that deliver them.

## 1. Identify covered entries and accesses

Add a small, read-only module under [runtime contracts](../../../../src/mir6502/runtime_contracts.rs).
Use `selected_helper` and the [current SYS binding](../../../../src/mir6502/runtime_contracts/library.rs)
with their existing ABI and review checks. Index relevant uses once per
immutable program snapshot. Keep the helper or interface identity, actual
target, owning routine, machine block, access direction and invocation site.

For each linked block that a review would cover, account for every entry
that can reach the access. Include relocations, shared code, fallthrough,
backward branches and direct assembly calls. Retain the raw observation
for an uncovered entry, an escaped address with unknown uses or a missing
binding. Use the existing implementation closure to check freshness.
Membership in that closure alone grants no permission to hide a dependency.
Require an explicit review of what the body does. Withdraw the affected
guarantee if the body contradicts the review. An override at the same
address or with the same signature still needs its own evidence.

Test a changed block, dependency and adjacency, a custom or deferred
binding, a call into a shared tail and the shared `Peek`/`PeekC` address.
Check both providers, including linked library code in cartridge mode.
Keep this slice observational. Emitted images must stay unchanged.

## 2. Resolve observations for each consumer

Give the module one query that takes the consumer, access direction and
current program evidence. For layout-sensitive facts include the current
physical map. Return the original observation when coverage is incomplete.
For a covered access return the remaining observable regions and the
obligations that must be enforced at the call. Preserve the reason for
each decision until the consumer has checked those obligations.

| Consumer | Evidence required before removing a global restriction |
|---|---|
| Named parameter or local placement | Every use is covered. Setup, incoming lanes, nested calls and returning clobbers are checked against the object's lifetime. |
| Scratch read analysis | Every path that can read the old value is accounted for, including callbacks and paths that stop. An independent definition must cover the entire affected lane before a private read. |
| Consumers that cannot check an obligation | Keep the original restriction. |

Reuse [buffer projection](../../../../src/mir6502/runtime_contracts/buffers.rs),
[call effects](../../../../src/mir6502/runtime_contracts/library/residence.rs)
and [handler contexts](../../../../src/mir6502/runtime_contracts/error.rs).
Keep entry reads, possible reads, possible writes and guaranteed return
definitions distinct. [InvocationSummary](../../../../src/mir6502/runtime_contracts/invocation.rs)
alone cannot prove a definition dead. Preserve reads of fixed state,
hardware, explicit aliases, ABI arguments, descriptors and caller buffers.
For an unknown cartridge effect, emit the same conservative restriction
that a missing proof would leave in linked code.

Test a private byte also reached by a caller buffer, two sites with
different bounds, a wrapper with unknown arguments, a partial overwrite
and returning, exiting and unknown handlers. A read review must leave
uncovered writes intact. Compare projected facts in tests before enabling
either optimization. Trace the binding, consumer, site, byte range and
first uncovered obligation using the existing trace infrastructure.

## 3. Use the capture contract for SArgs

Use `sargs_capture` for every canonical `MirOp::SArgsCapture`. Require the
current helper, exact frame, contiguous descriptor target and supported
byte count. Check all invocations of a shared helper. Keep the allocator's
existing protection of BREAK at `$11` and the separate Break and Error
routines. Reuse the same coverage decision for its linked-body exception.

For scratch reads, account for descriptor and stack accesses, `$82–$85`
work bytes, capture writes and the descending indexed copy. A, X and Y
define `$A0–$A2` first. The remaining incoming bytes start at `$A3`.
Check every argument even if the callee never uses the corresponding
parameter. If the machine decoder reports an unknown read for a whole
block, replace it only with complete read coverage for that block.

| Descriptor bytes | Last indexed read | Boundary to test |
|---:|---|---|
| 5, 8 | `$A4`, `$A7` | Lander-sized captures leave `$AC/$AD` outside the indexed read |
| 12, 13, 14 | `$AB`, `$AC`, `$AD` | First one lane, then both lanes become real inputs |
| 96 | `$FF` | Last representable byte without wrapping |

Wire this first through [`scratch_read_aliases`](../../../../src/mir6502/late_cleanup/mod.rs)
for [pointer retention](../../../../src/mir6502/materialize/pointer_retention.rs).
Use an explicit consumer at the shared read collector. Its existing
`scratch_lifetimes` flag also serves terminal cleanup. Preserve the raw
[machine inventory](../../../../src/mir6502/analysis/known_callees/observations.rs),
ordinary cleanup and [pruning](../../../../src/mir6502/late_cleanup/pruning.rs).
Test those two consumers directly so a narrower pointer-retention query
cannot silently authorize a store deletion or a spill relocation.

Require direct indexed XOR in the neutral eligible case on both providers.
Add a mixed 5/14-byte program, an explicit high-lane read, malformed counts
and a stale helper. Verify that every independent blocker survives. Measure
Lander's copy and spill separately. Keep the existing flags, liveness,
complete overwrite, replay and cost checks.

## 4. Apply the same rule to named ZP homes

Start with `MoveBlock`, `SetBlock` and the `Zero` fallthrough. Use the
[reviewed effects](../../../MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md#public-sys-implementations)
and validate the matching setup at each call. For `MoveBlock`, preserve
the inputs at `$A3–$A5`, possible writes to `$A0–$A3` and `$A5`, and the
ordered source and destination accesses. A buffer that can redirect a
pointer or count invalidates any bound that depends on it.

Integrate discovery and verification in the same commit.

* Feed the contextual observations to [leaf placement](../../../../src/mir6502/parameter_homes.rs)
  and [cross-call placement](../../../../src/mir6502/parameter_homes/cross_call.rs).
  Check retained and expanded call sites, including argument setup,
  nested calls, fixed inputs and values live across returning writes.
* In [physical verification](../../../../src/mir6502/parameter_homes/physical.rs),
  apply the same rule at `check_entering_homes`, `verify_relocation` and
  `verify`. Resolve each retained input and executable with its own map
  in both old and proposed placements. Keep prior inline addresses,
  explicit aliases and the full declaration inventory protected.
* Keep structural checks before helper resolution. Validate the selected
  binding after [resolution and replay](../../../../src/mir6502/preparation.rs).
  Reject stale or incomplete trials through the existing rollback path.
  Leave spill placement, persistent storage and fixed sharing on their
  conservative queries wherever the required lifetime proof is unavailable.

Require the neutral unrelated leaf to regain eligibility on both providers.
Keep the live-across-call and explicit-alias negatives. Exercise counts of
zero and multiple pages, overlapping copies, a layout that introduces a
physical overlap, and a call that loses its binding during replay.

## 5. Account for the remaining provider differences

Compare the [contract inventory](../../../MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md)
with actual observations for each supported provider. Group remaining
restrictions by their source. A valid entry contract can still lack a
read bound. Record such gaps explicitly.

Use Boing's trace to cover the other reviewed routines that touch
`$A0–$A3`, including graphics and CIO dependencies. Check shared entries,
device state, callbacks and handler continuations. Apply the shared query
to each supported family and add a paired positive and negative control
per distinct proof. Split independent families into separate commits.
After each family, list every remaining source of a restriction on the
same byte. One covered call cannot cancel a different observer.
Keep the floating-point workspace and Boing's pointer page and bus checks
independent of this change.

Check `MultI` as a genuine implementation difference. Preserve the existing
conservative union of the ROM and standalone work bytes. Keep user assembly,
unreviewed overrides and unresolved paths conservative. For any remaining
provider mismatch, identify the uncovered entry, effect or layout constraint
in the trace. A runtime-mode test alone cannot justify a difference.

## 6. Qualify and publish

Use filtered MIR6502 library tests and the affected targets below during
development. Exercise both runtimes and include raw and optimized NIR for
the paired controls.

| Area | Root integration targets | [6502 VM targets](../../../../tools/vm-runtime-tests/tests) |
|---|---|---|
| Capture and pointer use | `mir6502_call_abi`, `mads_sargs_listing`, `mir6502_pointer_retention` | `address_generation`, `pointer_retention`, `pointer_setup_bounds` |
| Placement and calls | `mir6502_parameter_homes`, `mir6502_cross_call_homes`, `mir6502_parameter_pointers` | `runtime_library_contracts`, `cross_call_homes`, `parameter_pointer_homes`, `action_error`, `runtime_error_wrappers` |
| Independent consumers | `mir6502_late_cleanup`, `mir6502_late_spill_pruning` | `late_private_store_cleanup`, `late_spill_pruning`, `reaction`, `mr_robot` |

Run the full affected MIR6502 suite and 6502 VM crate for final qualification.
Check listing assembly and relocation at `$3000` and `$41C7`. Exercise LF
and CRLF through changed text fixture paths. Compare the [27-image corpus](../../../benchmarks/6502-shared-index/images.csv)
and investigate every changed image. Repeat PAL replay if the practice
image changes. Check TN timing and placement trial counts for extra work.

Publish a report using the [whole-call protocol](../../../benchmarks/6502-shared-index/README.md#reproduction-and-checks).
Include the paired decisions, remaining blockers, selected pointer homes,
linked and procedure bytes, ZP and cycles on both alignments. Check ordered
accesses, overlapping buffers, guards, stack and return behavior. Update
the coverage inventory and design status. Accept only verified improvements
under existing selection rules. Explain any remaining cost difference
without requiring identical addresses, binaries or a fixed speedup.
