# MIR6502 SYS call composition implementation plan

Make reviewed SYS contracts available to zero-page home analysis when the
call is nested in an Action! routine. A live caller value should get the same
SYS preservation guarantees as it would at a direct call, with the enclosing
routine's own entry requirements and writes added. Apply this to cartridge
and standalone through the existing MIR6502 binding and provider checks.
[SYS coverage inventory](../../../MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md)

Today `ResidenceCalls` evaluates several families at direct call sites.
Nested entry analysis and nested write summaries both have a dedicated
`Plot` case. They also consume the ordinary invocation contracts used by
routines such as `Position` and `SCompare`. Use the latter machinery where it
already supplies the needed facts.
[Direct home checks](../../../../src/mir6502/parameter_homes/calls.rs#L223) ·
[Nested entry transfer](../../../../src/mir6502/runtime_contracts/invocation.rs#L68) ·
[Nested write summary](../../../../src/mir6502/analysis/known_callees.rs#L941)

## 1. Share the Plot contract

Factor one source-home contract query for a verified SYS call, starting with
`Plot`. Identify the invocation by the selected routine, MIR site, and current
library binding. Use the actual image origin for footprint checks and resolve
staged arguments only for contracts that need them. Let direct residence
checks, acyclic entry analysis, and source-home write summaries use this query.
Keep facts scoped to the current program and layout. Re-evaluate the selected
call sites during final physical verification.

Use the existing entry transfer and write-footprint representations. Track
register and flag inputs, fixed entry bytes, definite result definitions, and
possible writes on normal return independently. Carry numeric buffer reads
and writes into the existing physical observation checks for both the old and
proposed homes. Keep terminal-path observations in full-effects consumers.
A call with a verified entry and an open write guard contributes its entry
requirements and reports an unknown write footprint.
The source-home query belongs in MIR6502 runtime contracts and consumes the
selected MIR and runtime evidence.
[Call fact design](../../../MIR6502_CALL_FACT_CONTRACT_DESIGN.md) ·
[Physical verification](../../../../src/mir6502/parameter_homes/physical.rs)

**Acceptance.** Keep `Plot` placement and existing fallback behavior in both
runtimes. Exercise direct calls and calls through one and two native wrappers.
Verify that outgoing setup, wrapper writes and fixed inputs participate in
placement. A stale implementation binding or an incompatible ABI must lose
the proof. Preserve the existing conservative handling of recursion and
indirect calls.
[Existing Plot regression](../../../../src/mir6502/runtime_contracts/library_tests.rs#L1061)

## 2. Add graphics and simple CIO

Use the shared query for `DrawTo`, `Fill`, `Locate`, `Graphics`, `Close`,
`Put`, `PutD`, `PutE`, `PutDE`, and `GetD`. Start with the fixed exiting
error vector. Reuse the reviewed wrapper scratch and CIO preservation rule.
Thread the origin guard through the graphics workspace checks, including the
standalone filename page. Preserve implicit inputs such as `DEVICE` for current
channel I/O and incoming AUX2 for `Graphics`. For `Locate` and `GetD`, expose
a result definition only when it holds on every returning path.
[Graphics footprints](../../../../src/mir6502/runtime_contracts/library/graphics.rs) ·
[CIO entry workspace](../../../../src/mir6502/runtime_contracts/library/cio.rs#L188)

**Acceptance.** A word live across a native wrapper around `DrawTo` or `Close`
can use a disjoint ZP pair. Reject a pair that overlaps scratch, an implicit
input, or the native wrapper's own writes. Test a caller that consumes
`GetD`'s result and a conditional invocation whose skipped edge preserves the
previous value. Exercise origin overlap and unresolved error-vector controls.

## 3. Carry argument and buffer evidence through wrappers

Feed the selected nested call site into the existing argument-value, buffer,
and layout checks. Cover counted output, `Open`, `XIO`, `Note`, `Point`,
record input, integer input and output, `PrintF` and `PrintH`, and LONGCARD,
LONGINT, and REAL I/O. Use the same query for guarded non-CIO contracts such as
`PokeC`, `SCopyS`, numeric conversions, and hardware calls with checked
operands. Keep each family's provider, argument and continuation guards.
[File and record proofs](../../../../src/mir6502/runtime_contracts/library/file_cio.rs) ·
[Format proofs](../../../../src/mir6502/runtime_contracts/library/formatted.rs) ·
[Native numeric proofs](../../../../src/mir6502/runtime_contracts/native_decimal.rs)

First handle evidence available in the callee body, such as a staged literal
or a fixed buffer. When a guard depends on a forwarded formal, bind the required
lanes at the outer call using the existing formal and buffer projection rules.
Keep the requirement attached to the invocation until the bound is established.
If the value changes along the path or the guard cannot be projected, keep
that part of the footprint unknown. Resolve callee-dependent evidence from
already available summaries. A proof must never depend on the guarantee it is
currently establishing.
[Buffer projection](../../../../src/mir6502/runtime_contracts/buffers.rs) ·
[Call-site write projection](../../../../src/mir6502/analysis/known_callees/native_writes.rs#L741)

**Acceptance.** Check a literal `PrintF` format, a bounded record destination,
and an argument forwarded through two wrappers. Include an unknown or
modified format pointer, a buffer overlapping the old or proposed home, and
an out-of-range destination. The legacy CARD formatter must still exclude
`$D4–$FF`, including the entire SArgs home pool. Exercise the compiler-owned
integer formatter separately.

## 4. Compose error continuations

Reuse vector selection for a provably exiting inherited handler and for a
bounded program-installed handler. For CIO wrappers with existing returning
handler support, check the supplied status registers and include the handler's
entry reads and possible writes on return. Retain the exiting-handler
requirement for wrappers whose review depends on it. Use the same distinction
for direct and nested `Error`, `Break`, and `Panic`. A terminal path can still
observe memory before leaving the program.

Evaluate handler dependencies within the current analysis snapshot. Keep
recursive handler dependencies, unknown vector replacements and unbounded
handler footprints conservative. Only publish result definitions supported on
every normal-return path, including any path that resumes after a handler.
[Vector analysis](../../../../src/mir6502/runtime_contracts/error.rs) ·
[Handler effects](../../../ATARI_RUNTIME_ERRORS.md#error-handlers-and-zero-page-homes)

**Acceptance.** Force CIO success and failure in the VM for both runtimes.
Cover a stock exiting handler, a returning handler that reads or writes a
candidate home byte, and a returning handler with a disjoint footprint.
Check the surviving value, result or terminal behavior, and neighboring bytes.
An unresolved launch vector must keep the same conservative placement in
direct and nested callers.
[Error VM target](../../../../tools/vm-runtime-tests/tests/action_error.rs)

## 5. Qualify public SYS coverage

Audit the 96 public interfaces for both providers against the existing SYS
inventory. Record where a direct and nested invocation share a proof, what
guards each proof needs, and how an open guard is diagnosed. Use representative
direct and nested fixtures for each distinct contract shape. Check that the
trace identifies the failing nested site and missing fact when a call stays
opaque. Keep the existing whole-image cost and rollback gates.
[Public interfaces](../../../../embedded/modules/sys.act)

Build `logo.act`, `KALSCOPE.DEM`, and `ALLOCATE.ACT` at the same origin and
settings before and after the change. Record named homes, XEX sizes, and the
remaining rejections in both runtimes. For `logo.act`, the starting point at
`$3000` is 42 named homes and XEX sizes of 2,876 bytes on cartridge and 3,388 on
standalone. The sample acceptance is that nested `DrawTo` qualifies and
`Draw`'s unresolved framebuffer stores still appear as the write blocker for
`Logo.old`. Use the focused wrapper fixture to verify actual placement across
`DrawTo`. Framebuffer destination proofs are a separate change.
[Logo](../../../../samples/logo.act#L323) ·
[KALSCOPE](../../../../samples/toolkit/modern/KALSCOPE.DEM) ·
[ALLOCATE](../../../../samples/toolkit/modern/ALLOCATE.ACT)

Run the relevant subset for each slice and the combined scope for qualification.

```sh
cargo test --lib mir6502::runtime_contracts::library_tests
cargo test --lib mir6502::analysis::known_callees
cargo test --lib every_public_sys_binding_has_a_mir6502_contract
cargo test --test mir6502_cross_call_homes --test mir6502_parameter_homes --test mir6502_callee_entry_flags
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test cross_call_homes --test home_admission --test action_error --test runtime_library_contracts
```

## Qualification

The optimized MIR6502 builds at `$3000` produced these counts and sizes
before and after composition was enabled.

| Workload | Cartridge XEX bytes | Standalone XEX bytes | Named ZP homes in each runtime |
| --- | ---: | ---: | ---: |
| `logo.act` | 2,876 → 2,876 | 3,388 → 3,388 | 42 → 42 |
| `KALSCOPE.DEM` | 3,046 → 3,046 | 3,823 → 3,823 | 8 → 8 |
| ALLOCATE driver | 827 → 827 | 1,313 → 1,313 | 8 → 8 |

All six XEX files matched their baselines byte for byte.
Both `Logo.old` traces now report the indirect framebuffer write in `Draw`.
The ALLOCATE driver retains the guarded `PrintF` call and still lacks a
proven error continuation for it under the driver's build settings. The
focused tests exercise nested graphics and file writes independently from
these sample conditions.
[ALLOCATE driver](../../../../fixtures/runtime/allocate_word_load_sharing.act)
