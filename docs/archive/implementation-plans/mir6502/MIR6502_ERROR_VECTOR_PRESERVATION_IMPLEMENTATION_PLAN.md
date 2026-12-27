# MIR6502 implementation plan for error-vector preservation

The [design](../../../MIR6502_ERROR_VECTOR_PRESERVATION_DESIGN.md) is implemented.
The three steps below leave the original CIRCLE demos unchanged. The
[qualification](#qualification) compares optimized MIR6502 at `$3000`
on ActionCart and standalone against the
[baseline at 52e8e122](../../../MIR6502_ERROR_VECTOR_PRESERVATION_DESIGN.md#acceptance)
and scratch copies declaring the default vector.

## 1. Preserve the inherited handler across bounded machine writes

Extend [ErrorVector::analyze](../../../../src/mir6502/runtime_contracts/error.rs).
Keep the existing single reachable-code walk, installation checks, runtime
addresses, origin limits and returning-loader override. No new compiler flag
or analysis pass is needed.

- Admit an exact one-byte store to COLOR (`$02FD`). Keep the exclusions
  for stack writes, interrupt hooks, wider writes and code patches.
- Admit a verified [SArgs capture](../../../../src/mir6502/runtime_contracts.rs)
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

Keep the [control-flow and summary consumers](../../../../src/mir6502/runtime_contracts/error.rs)
and [residence checks](../../../../src/mir6502/parameter_homes/calls.rs) on the same
proof. Preserve stronger checks that require an explicitly fixed vector.
Check each operation in isolation, then their composition. Exercise
unsupported arguments, altered bindings, dynamic handlers and returning
callbacks. Compare the selected and retained bodies when staging differs.

## 3. Qualify the unmodified demos

Test [DM1](../../../../corpora/toolkit/original/extracted/CIRCLE.DM1) and
[DM2](../../../../corpora/toolkit/original/extracted/CIRCLE.DM2) with the normal
loader, the declared-vector control and the returning-loader override.
Check the eight-byte parameter frame, private local homes and complete
image cost. The baseline opportunity is 70 XEX bytes per build.

Execute the original images in the VM. Compare all eight plot coordinates
per iteration with a host calculation, check the resulting pixels and
stack balance, and measure cycles inside `Circle`. Use all 16 DM1 radii
and a deterministic sequence of 16 DM2 circles. Keep the
[returning-error tests](../../../../tools/vm-runtime-tests/tests/action_error.rs)
as independent negative controls. Publish the measurements and update
the design status.

## Validation

Use focused runtime-contract unit tests during development. For final
qualification cover the affected MIR6502 runtime contracts, callee and
placement analyses, control flow, CIRCLE code quality, cross-call homes,
runtime errors and graphics execution. Exercise the affected LF and CRLF
fixture paths if adding source instrumentation. Verify links and compare
the tested compiler with the committed files. No shared IR change is planned.

## Qualification

Completed all three slices. Compared with a fresh release build of
`52e8e122` at the same origin and optimization settings. In both demos,
`Circle` now keeps 16 of its 18 named bytes in zero page, up from 2. That
includes all four parameters and the locals `x1`, `y1`, `Phi` and `Phiy`.
`Phixy` stays inline.

| Demo | Runtime | XEX bytes before → after | Cycles inside `Circle` before → after |
| --- | --- | ---: | ---: |
| DM1 | ActionCart | 587 → 517 | 673,610 → 651,760 |
| DM1 | Standalone | 1,039 → 969 | 649,194 → 627,344 |
| DM2 | ActionCart | 856 → 786 | 298,840 → 289,146 |
| DM2 | Standalone | 1,537 → 1,467 | 288,088 → 278,394 |

For each row, the unmodified XEX matched the control with
`;@actionc error-vector default` byte for byte. Compiling that control
with `--initial-error-handler-may-return` reproduced the original baseline
image byte for byte. Only `Phi` remained in zero page in those builds.

The [VM test](../../../../tools/vm-runtime-tests/tests/circle.rs) measures from
entry through return for 16 calls, including the cost of `Plot`. It
checks every input, stack balance, the ordered plot coordinates and the
final screen against a host calculation. Both compilers produced the
expected 3,488 points for DM1 and 1,536 for DM2. DM2 supplies a seeded
POKEY byte at each `Rand` entry so the comparison uses identical circles
even when execution times change. LF and CRLF inputs gave identical
measurements.

Run the current measurements from the repository root with

```sh
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml --test circle -- --nocapture
```
