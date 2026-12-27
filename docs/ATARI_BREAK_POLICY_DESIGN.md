# Atari 6502 BREAK handling at routine entry

**Implemented · 24 December 2026.** In the modern profile, copying arguments
into a routine's parameters must leave a pending BREAK alone. Give programs
an explicit `SYS.CheckBreak()` to handle it at a predictable point. Keep the
original entry behavior in the legacy profile.

[Implementation plan](archive/implementation-plans/mir6502/ATARI_BREAK_POLICY_IMPLEMENTATION_PLAN.md) · [Results](benchmarks/6502-break/README.md)

## Why change it

Previously a modern routine taking four BYTEs could start with direct
stores. Adding a fifth BYTE selected [SArgs](../corpora/action-runtime/extracted/SYSLIB.ACT#L92),
which copied the frame, tested the OS flag `BRKKEY` at `$11` and, on zero,
incremented it and jumped to `Break`. Changing a parameter list could make a
program enter its error handler before executing the first statement.
Inlining could remove that opportunity again.

This made every such copy a potential callback. In the
[28-image study](benchmarks/6502-sargs/README.md#selection-results), nine
of fourteen standalone programs first failed specialization because the
compiler could not prove the error vector stayed unchanged. None of the
28 stock images changed. Removing this dependency still leaves the frame,
scratch and size checks to pass.

## Profile and runtime contract

Use the [resolved profile](../src/compiler/mod.rs#L498) for both cartridge
and standalone builds. Keep the existing supported backend combinations.

| Mode | Profile and backend | Compiler-selected parameter capture |
|---|---|---|
| `compatibility` | Legacy classic | Preserve the [existing choice](../src/codegen/call.rs#L1947) of direct stores or polling SArgs, including eligible three- and four-byte frames. |
| `optimized` | Modern classic | Copy only, at every supported width. |
| `mir6502` | Modern MIR6502 | Copy only, even when specialization is disabled or declined. |

This is an intentional behavior change for modern programs. It applies to
ordinary compiled entries reached by direct or indirect calls. No pass may
insert substitute polls at calls, loop edges or inlined bodies. There is no
new compiler switch. The OS keyboard interrupt, CIO, external routines and
user machine code retain their own behavior.

Honor an explicit `SET $4EE=...` wherever the existing ABI uses that binding.
Keep its descriptor, effects and existing override diagnostics. The chosen
routine can poll. Distinguish an explicit override from the compiler's
default binding, even when both resolve to the same address. Never rewrite
an explicit call into ROM.

## Choosing where to handle BREAK

A modern compute loop that relied on SArgs to stop may now run indefinitely
with BREAK pending. Use `SYS.CheckBreak()` through [SYS](../embedded/modules/sys.act)
as a qualified, argumentless modern Atari procedure. With `USE SYS`, a game
can call it once per frame after updating shared state. A long computation
can call it once per completed batch. Programs that need the historical
polling points can continue to use `compatibility`.

| Operation | Effect on `BRKKEY` | Dispatch |
|---|---|---|
| `SYS.CheckBreak()` | Test once. Leave any nonzero value untouched. On zero, acknowledge with `INC $11`. | Only on zero, after acknowledgement. |
| `SYS.Break()` | No test or acknowledgement. | Always enter the existing `Break` path. |
| [CIO status `$80`](../corpora/action-runtime/extracted/SYSIO.ACT#L19) | Keep the existing write of 1. | Keep the existing status wrapper and continuation. |

Treat the test as volatile. Two calls must perform two tests even when
ordinary memory appears unchanged. Supply a compiler-owned routine on both
runtimes. Return immediately on a nonzero sample. On zero, tail-jump to the
bound [Break entry](ATARI_RUNTIME_ERRORS.md#error-handlers-and-zero-page-homes)
with the caller's return address intact. An extra `JSR` would change the
stack pointer recorded at `$04C1`. The handler receives `$80` in A and Y.
A returning handler resumes after `CheckBreak()` with the flag already
acknowledged, barring a new event or a write by the handler.

The no-event path always returns. Apply the existing
[error-vector analysis](MIR6502_ERROR_VECTOR_PRESERVATION_DESIGN.md)
to the dispatch path, including callback inputs, writes and possible return.
Neither `--initial-error-handler-may-return` nor the root declaration
`;@actionc error-vector default` selects when to poll. Even a proven
exiting handler leaves the no-event continuation reachable.

## Implementing modern capture

The [shared helper](../src/capture6502.rs) occupies 45 bytes including
the final `RTS`. Classic and MIR6502 use the same body on both runtimes. Keep the three-byte descriptor
(frame address and byte count minus one), stacked return-address adjustment,
staging at `$A0–$A2`, scratch at `$82–$85` and descending copy. Return
directly after the copy. The cartridge's `$A0F5` and the archived standalone
SArgs both poll and cannot serve as this fallback. Leave both intact.

* Receive the first three bytes in A, X and Y, then read from `$A3` onward.
  Keep the contiguous frame, ABI offsets, little-endian order, unused slots
  and existing width limits. Keep the direct path through four bytes.
* Carry the profile decision through binding, placement and final emission.
  Keep the typed [SArgsCapture](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#sargs-as-parameter-capture)
  operation. Identify polling, copy-only and custom implementations by
  verified bindings. No new SemIR or NIR operation is needed.
* Derive effects from the selected code. Copy-only capture has no `$11`
  access, handler edge or dependency on `Break` or `Error`. Retain those
  dependencies for actual users. The [copy proof](../src/mir6502/sargs/proof.rs)
  is independent of the error vector. Keep `$11` reserved for the OS. Account
  for register and flag clobbers, including the loss of the final `LDA $11`.
  Check live values at the continuation. Charge `CLC` and `CLV` when needed.
  Keep a generic call if V is live and the image spans `$8000`, where
  advancing the return address can set overflow.
* MIR6502 may place a fixed-count loop, unrolled copy or direct stores
  inline at the callee entry. Keep the existing checks for outstanding
  reads, physical overlap, writable memory, page boundaries and observable
  scratch writes. Verify each form against the final placement. Only
  descriptor calls carry descriptor relocations and listing annotations.

Compare optional specializations with the **linked modern copy-only
baseline**. Count actual helper retention, call and descriptor bytes,
fallthrough, and page penalties. Require a smaller image and fewer cycles
at every changed entry. If a trial fails, retain copy-only capture. Report
cartridge growth against the previous ROM call separately. A smaller ROM call
cannot justify restoring implicit polling.

## Acceptance

* Run both runtimes for every row of the profile table. Trace reads and
  writes of `$11` for values `0`, `1` and `$FF` across the three-, four-
  and five-byte boundaries. Check legacy dispatch after a complete frame,
  modern capture with and without specialization, and explicit overrides.
* Exercise two successive checks, a new event between checks, unconditional
  `Break` and CIO `$80`. Verify acknowledgement order, handler count, A/Y,
  `$04C1`, stack balance and continuation with exiting and returning handlers.
* Check mixed-width and page-crossing frames, live caller values, scratch
  conflicts, indirect calls and relocated MADS listings. A capture-only
  image must have no linked BREAK path solely for argument copying.
* Repeat the [stock matrix and Mr. Robot practice run](benchmarks/6502-sargs/README.md#isolating-the-break-vector-condition)
  without a vector declaration. Compare old polling, modern generic and
  modern selected builds for linked bytes, cycles, per-tick state and display
  RAM. The earlier standalone run with four enemies over 64 ticks fell from
  754,376 to 719,296 cycles with a vector declaration and polling still
  enabled. Measure the new policy independently.
