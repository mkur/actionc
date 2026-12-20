# MIR6502 implementation plan for error-vector preservation

Implement the [design](MIR6502_ERROR_VECTOR_PRESERVATION_DESIGN.md) in
three commits after this plan. Keep the two original CIRCLE demos unchanged.
Use optimized MIR6502 at `$3000` on ActionCart and standalone. Compare with
the [baseline at 52e8e122](MIR6502_ERROR_VECTOR_PRESERVATION_DESIGN.md#acceptance)
and with a scratch copy declaring the default vector. Compare complete
load files and check actual execution.

## 1. Preserve the inherited handler across bounded machine writes

Extend [ErrorVector::analyze](../src/mir6502/runtime_contracts/error.rs).
Keep the existing single reachable-code walk, installation checks, runtime
addresses, origin limits and returning-loader override. No new compiler flag
or analysis pass is needed.

- Admit an exact one-byte store to COLOR (`$02FD`). Keep the exclusions
  for stack writes, interrupt hooks, wider writes and code patches.
- Admit a verified [SArgs capture](../src/mir6502/runtime_contracts.rs)
  using its selected implementation, canonical frame, destination and
  workspace. Respect BREAK dispatch. Keep missing or stale bindings and
  unaccounted callbacks conservative.
- Exercise direct error continuations and private homes in both runtimes.
  Check partial and indirect vector writes, changed handlers, hook writes,
  and a returning loader. Check both inline and relocated captures.

## 2. Carry the proof through the reviewed runtime calls

Use the bound implementations and argument facts for `SetColor`, `Rand`
and `Graphics`. Retain the existing `Plot` and counted-output checks.
Verify the register index, helper workspaces, possible display writes and
error paths. Use facts that are available before assuming an exiting
handler. Leave unknown or stale calls unresolved.

Keep the [control-flow and summary consumers](../src/mir6502/runtime_contracts/error.rs)
and [residence checks](../src/mir6502/parameter_homes/calls.rs) on the same
proof. Preserve stronger checks that require an explicitly fixed vector.
Check each operation in isolation, then their composition. Exercise
unsupported arguments, altered bindings, dynamic handlers and returning
callbacks. Compare the selected and retained bodies when staging differs.

## 3. Qualify the unmodified demos

Test [DM1](../corpora/toolkit/original/extracted/CIRCLE.DM1) and
[DM2](../corpora/toolkit/original/extracted/CIRCLE.DM2) with the normal
loader, the declared-vector control and the returning-loader override.
Check the eight-byte parameter frame, private local homes and complete
image cost. The baseline opportunity is 70 XEX bytes per build.

Execute the original images in the VM. Compare all eight plot coordinates
per iteration with a host calculation, check the resulting pixels and
stack balance, and measure cycles inside `Circle`. Use all 16 DM1 radii
and a deterministic sequence of 16 DM2 circles. Keep the
[returning-error tests](../tools/vm-runtime-tests/tests/action_error.rs)
as independent negative controls. Publish the measurements and update
the design status.

## Validation

Use focused runtime-contract unit tests during development. For final
qualification cover the affected MIR6502 runtime contracts, callee and
placement analyses, control flow, CIRCLE code quality, cross-call homes,
runtime errors and graphics execution. Exercise the affected LF and CRLF
fixture paths if adding source instrumentation. Verify links and compare
the tested compiler with the committed files. No shared IR change is planned.
