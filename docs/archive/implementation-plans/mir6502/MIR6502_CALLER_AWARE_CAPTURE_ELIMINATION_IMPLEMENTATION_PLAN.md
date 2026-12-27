# MIR6502 implementation plan for caller-aware parameter captures

Implement the [combined design](../../../MIR6502_CALLER_AWARE_CAPTURE_ELIMINATION_DESIGN.md)
in four commits. Use the [audit at `cf55f112`](../../../benchmarks/6502-caller-aware-captures/README.md)
as the control. Keep the existing ABI, placement, SArgs ownership, shared
observation proofs and transaction budget.

## 1. Retain the evidence needed after forwarding

Keep eligible surviving register captures from direct parameter substitution
and the closed dispatcher edges from tail forwarding. Identify the original
parameter byte and operation, remap through deletions and verify the actual
operation before editing. Make the existing tail store, outgoing edge and
flag checks reusable on a combined candidate. Preserve current decisions.
Check direct substitution, fourth-byte fallback, tail forwarding and removed
capture dependencies with focused MIR6502 library tests.

## 2. Remove stores of equal incoming values

In late cleanup, after direct consumption and tail forwarding, filter
call-free leaves for ownership, exposure, remaining reads and complete
direct callers. Check the surviving caller capture and register at every
validated jump and check the prefix through the omitted store. Require no
new leaf input. Apply the set together, rechecking prior obligations,
with one subset retry. Include decisions and refusal reasons in tracing
and require identical replay at the final address map.

Exercise a second caller, missing or clobbered witness, physical alias,
alternate entry, stale layout and joint edits. Verify the four SORT images
against `y4`. Keep the two INT Y stores.

## 3. Prove deadness through the immediate returning caller

Reuse the same candidates and transaction. Follow zero or one certified
tail jump to every returning site. Require an actual caller result definition.
Build physical-byte transfers for the existing home liveness solver, with
live return boundaries. Include alias and ABI reads, actual entry facts,
and ordered buffer evidence tied to the selected implementation. Decline
unknown effects and unsupported control flow. Cache analyses only for the
current immutable candidate.

Cover loops, early returns, read-before-write, possible clobbers, result
copies, multiple sites, missing call facts and reversed buffer order.
Check X independently against `x6` and both proofs together against `both`.
Require the same decisions on cartridge and standalone.

## 4. Qualify the combined transaction

Run the affected MIR6502 library, integration and Atari VM tests, including
the SORT inventory, boundary probes, both orders and word sorts. Compare
traced and untraced output and reassemble LF and CRLF listings. Check the
[28-image matrix](../../../benchmarks/6502-capture-observation/matrix.csv) and
investigate every change beyond the expected ten stores in each SORT
image. Compare work counts and record measured results, remaining limits
and any differences from the audit. Update the late cleanup contract.

## Completed slices

1. `8787afa9` retains the eligible saves through index repair and makes
   the original tail obligations available after forwarding.
2. `9d8998a5` proves equality on every incoming edge and removes the four
   repeated Y saves in each SORT image.
3. `074db5bf` checks caller continuations and the selected string
   implementation. This removes six further X saves. One explicit read
   in any of the five continuations keeps all six.
4. [Production verification](../../../benchmarks/6502-caller-aware-captures/README.md#production-verification)
   reproduced the predicted sizes and clocks in both runtimes. Only the
   four SORT images changed in the matrix.
