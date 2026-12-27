# MIR6502 runtime contracts across cartridge and standalone

Implemented for the reviewed consumers · 22 December 2026 · Atari 6502

The [implementation plan](archive/implementation-plans/mir6502/MIR6502_RUNTIME_PROVIDER_CONSISTENCY_IMPLEMENTATION_PLAN.md)
covers pointer retention and named zero-page homes. The
[qualification report](benchmarks/6502-provider-consistency/README.md)
compares both providers. The [coverage inventory](MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md#physical-observations)
lists the operations each consumer can use.

## Decision

**Use one contract for each runtime operation. Use the selected implementation
to validate it and the invocation to determine its effects.** Given the same
verified effects, arguments, control flow and layout constraints, an optimizer
must reach the same safety decision whether the implementation lives in the
cartridge ROM or is linked into the executable.

Standalone gives the compiler additional evidence. Use the linked source to
check the contract, discover dependencies and justify tighter bounds. Once a
review accounts for a machine operand, a second scan of the linked body must
preserve the context of that review. Otherwise a private access inside a call
can become a program-wide restriction simply because the code is visible.

This refines the [runtime contract design](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#one-shared-description)
and the [storage access contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract).
MIR6502 owns the decision. The Action! interface, NIR, calling convention,
runtime sources, emitted descriptors and ZP allocation policy stay unchanged.

## Baseline at `c1174320`

The [shared-index measurements](benchmarks/6502-shared-index/README.md#whole-calls)
give the baseline at `c1174320`. Neither measured procedure calls a runtime
helper. Other procedures in the same executable bring in the relevant code.

| Aligned call | Cartridge | Standalone | Cause in the generated procedure |
|---|---:|---:|---|
| Boing `Blit` | 42,388 cycles | 43,807 cycles | The destination pointer is outside ZP in standalone. Two absolute `ADC` instructions per element cost 1,248 extra cycles across 624 bytes. |
| Lander `BlitXor` | 2,171 cycles | 3,041 cycles | Both pointers are in ZP. Copying the destination pair and staging the payload cost 18 extra cycles on each of 48 bytes. The other six cycles are parameter capture. |

At the baseline, the Boing [physical observation collector](../src/mir6502/parameter_homes/physical.rs)
includes literal operands from linked routines such as `MoveBlock` and
`SetBlock`. This excludes `$A0–$A3` from placement in an unrelated leaf.
The [block routines](../corpora/action-runtime/extracted/SYSBLK.ACT#L17)
match the bundled [cartridge](../roms/ACTION-ROM-NOTICE.md) byte for byte.
Both implementations need the same protection while they execute.

In the baseline Lander build, the allocator already uses the [selected SArgs contract](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#sargs-as-parameter-capture)
for both providers. The [scratch read inventory](../src/mir6502/late_cleanup/mod.rs)
independently scans the linked machine block. Its unresolved operand inventory
leaves a possible read of any scratch byte. Without a later complete overwrite,
[pointer retention](../src/mir6502/materialize/pointer_retention/direct.rs)
therefore keeps the last `$AC/$AD` copy. The cartridge build has no linked
body to trigger this second interpretation.

## What a contract must distinguish

Keep the existing typed helper and SYS interface identities. For each access,
retain its owner, direction, extent and the conditions under which it can
observe a value. The following distinctions apply to both providers.

| Access | Consequence for optimization |
|---|---|
| Fixed program state, hardware, a user-declared address or an exposed alias | Preserve the physical observation, including its access order and any layout obligations. |
| Incoming ABI byte or result | Require the byte at entry or establish it on every applicable return. An outgoing argument remains live even if the same address also serves as pointer scratch. |
| Private work byte initialized inside the implementation | Check interference throughout the invocation, including nested calls. A read after a guaranteed private definition cannot observe the caller's earlier value. A possible write can still destroy a live caller value. |
| Caller buffer, descriptor or explicit numeric operand | Resolve its actual range using the call site and layout. Preserve each read and write independently, including aliases with scratch and the previous location of a moved object. |
| Unclassified access or unsupported path | Keep the ordinary observation and conservative effects for the missing fact. |

An address alone never determines its role. For example, a call can use
`$A0` privately and also receive a buffer that points at `$A0`. Accounting
for the private use leaves the buffer access in force. A write that can
redirect the implementation's pointer or count can invalidate the bound.

Keep three questions separate.

1. **Placement** asks whether the proposed physical home can be observed
   or overwritten during its lifetime. A private runtime write conflicts
   with a value live across that call. An unrelated leaf may reuse the byte.
2. **Preservation** asks which caller values survive a normal return.
   Include every possible returning write. Only guaranteed definitions can
   kill an incoming value in a liveness proof.
3. **Removal of a definition** asks whether any execution can read the
   earlier value before an independent overwrite. Include reads on paths
   that stop, dispatch an error or invoke a callback. Check every affected
   lane. The [entry and return summary](../src/mir6502/runtime_contracts/invocation.rs)
   alone cannot answer this question.

## Authority for a linked body

The [observation query](../src/mir6502/runtime_contracts/observations.rs)
collects all uses of a selected binding in one immutable program view.
Use it from both the allocator and the scratch inventory. Keep the existing
raw [machine operand inventory](../src/mir6502/analysis/known_callees/observations.rs)
available for validation and for every access the query leaves unresolved.

* **Identify the operation** through the resolved helper declaration or
  [SYS call binding](../src/mir6502/runtime_contracts/library.rs), public
  signature and actual ABI lanes. `Peek` and `PeekC` share a cartridge
  address and have different result widths. Runtime mode, a name or an
  address cannot authorize a contract.
* **Validate the implementation** against the reviewed binding. For linked
  code, check the selected body, machine
  blocks, relocations, dependencies, adjacency and fallthrough against the
  review. Reuse `MirRuntimeImplementation::is_current` for freshness.
  An unchanged body establishes identity. The review must separately
  justify which accesses are private and which effects it covers.
* **Check all ways to enter the code** before replacing a global machine
  observation. Every use of that access must be covered.
  Account for shared tails, alternate entries, calls from assembly and
  address-taken routines. If another entry can reach the same instruction
  without the required setup, keep its raw observation. A dependency
  included in a binding's freshness check receives no automatic exemption.
* **Resolve each invocation** using the actual frame, arguments, target,
  buffer ranges and error continuation. Combine possible observations over
  all relevant invocations, including calls through native wrappers. If a
  wrapper cannot supply the needed argument bound, keep that effect open.
  Retain separately reachable BREAK, Error, OS and hardware effects.
* **Check completeness for the consumer** by accounting for all effects
  the contract replaces. When the generic decoder cannot
  separate operands, replacing an unknown read requires coverage of the
  entire relevant read behavior of that block. A partial write contract
  cannot supply this evidence. An unresolved cartridge effect must remain
  unknown even when there is no body to scan.

Keep the raw scan for ordinary source and assembly, and for checking the
runtime implementation itself. If a body contradicts its review, withdraw
that guarantee. A consumer that only has a list of global addresses must
retain a restriction until it can enforce the corresponding call-site
obligation. This also applies to [terminal cleanup](MIR6502_STORAGE_OBSERVATION_DESIGN.md#decision)
and allocation pruning, which share parts of the observation code.

Share these decisions within the existing immutable program snapshot.
Changes to a binding, body, dependency, entry path, invocation or handler
invalidate dependent facts. Recheck layout-dependent observations against
both the retained and proposed maps and replay the proof at final placement.
Missing or stale evidence leaves the ordinary conservative path in force.
No new allocation trial or persistent cache is needed.

## Applying the rule

### SArgs and the destination scratch pair

The [linked implementation](../corpora/action-runtime/extracted/SYSLIB.ACT#L92)
and cartridge entry at `$A0F5` implement the same capture loop. The
standalone branch skips extra inline data and the BREAK target is relocated.
The [typed capture](../src/mir6502/runtime_contracts.rs) already provides
the owning frame, ABI inputs, definitions, fixed scratch and BREAK state.

For a verified capture of `n` bytes, Y starts at `n − 1` and counts down
through zero. The indexed read spans `$A0` through `$A0 + n − 1`. The
helper first stores A, X and Y in `$A0–$A2`. Later input bytes arrive in
ZP starting at `$A3`. For generic capture, account for the descriptor
reads, contiguous destination frame writes, `$82–$85` scratch, stack
effects and BREAK state at `$11`. Use the existing capture validity
checks, including the 5–96 byte limit.

The [SArgs specialization contract](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#specializing-sargs-capture)
keeps the same incoming lanes, frame and BREAK behavior. A generated
copy must prove every changed observation against the selected provider.
Only the standalone link can recover bytes by removing the generic body.

Lander's six descriptors copy five to eight bytes, so their indexed reads
end at or below `$A7`. This removes one possible reason to protect
`$AC/$AD`. A 13-byte capture reaches `$AC` and a 14-byte capture also
reaches `$AD`. Any actual incoming argument there still needs its value.
The [selector](../src/mir6502/materialize/pointer_retention.rs) must still
prove scratch ownership, deadness, order, register and flag safety, and cost.

### SYS routines and caller homes

The [`MoveBlock` contract](MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md#public-sys-implementations)
illustrates why a blanket exemption for `$A0–$A3` would be wrong. The
callee initializes `$A0–$A2` from A, X and Y. It needs the source high
byte in `$A3` and the count in `$A4/$A5` on entry. It can write
`$A0–$A3` and `$A5`. Keep all of these obligations at the call, including
forward copy order, source and destination ranges and physical aliases.
A caller with a live value in a clobbered byte still has a conflict.
An unrelated leaf gains eligibility only after all other uses of the same
bytes have been checked, including the other linked SYS routines in Boing.

Use the same rule for genuine differences. For example, `MultI` uses
`$C0/$C1` in the ROM and [`$C6/$C7` in standalone](../corpora/action-runtime/extracted/SYSLIB.ACT#L78)
for corresponding work bytes. Keep the [shared conservative effects](../src/mir6502/runtime_contracts/signatures.rs)
unless stronger evidence supports a narrower set for the selected binding.
An identical public ABI alone cannot justify narrowing either set.

### Scratch displacement during placement

A new home can displace an existing virtual scratch slot. First-free
allocation then shifts subsequent slots into different physical bytes.
A byte whose previous writer was deleted can acquire a live write.
[Cross-call discovery](../src/mir6502/materialize/zp.rs) includes both
the reused slots after the first displacement and any new scratch bytes
in the callee footprint. The expanded program still has to pass residence
verification before the compiler accepts the trial.

## Acceptance

Compare **decisions for equal facts** before comparing emitted instructions.
Use existing phase tracing to identify the binding, invocation or uncovered
entry, affected bytes and the observation that allowed or blocked a change.

| Paired cartridge and standalone control | Required result |
|---|---|
| An unrelated routine brings in a reviewed helper or SYS call | Private scratch alone adds no global veto to the leaf. |
| A caller sets up `MoveBlock` and an unrelated leaf uses the same ZP lanes | Keep the caller's `$A3–$A5` inputs live and allow independent placement in the leaf. |
| The leaf becomes a caller with a value live across a clobber, or a buffer explicitly names the byte | Both providers retain the conflict. |
| Captures of 5, 8, 12, 13, 14 and 96 bytes, plus a malformed or unsupported descriptor | Preserve exact argument boundaries and all frame writes. Reject unsupported proofs. |
| A changed helper body, relocated dependency, uncovered branch into a shared tail, override or stale layout | Withdraw affected guarantees and retain independent observations. |
| A returning handler, an exiting handler and an unknown handler | Preserve possible reads on every path and use only justified normal-return facts. |
| A genuine provider difference or an ordinary user machine block | Retain the actual physical effects and existing conservative checks. |

Recheck the [measured workloads](benchmarks/6502-shared-index/README.md#reproduction-and-checks)
on both runtimes. Report Boing's destination placement, Lander's final pair
copy, linked size, ZP and aligned and crossing cycles. Keep the existing VM
checks for overlapping buffers, ordered accesses, stack and return behavior.
Record any remaining difference against the specific proof or layout that
causes it. Identical binaries and a fixed cycle saving are outside this contract.
