# MIR6502 mixed parameter frames implementation plan

Implement the [mixed parameter frames design](../../../MIR6502_MIXED_PARAMETER_FRAMES_DESIGN.md)
in three slices. Connect the leaf selector first, reuse its per-parameter
decision in the cross-call selector, then qualify the emitted code in both
Atari runtimes.

The starting point is `logo.act` at origin `$3000`. The selected builds use
zero compiler-assigned named ZP homes and emit 3,608 bytes for standalone
and 3,071 bytes for cartridge. In both traces the leaf and cross-call
trials reject the proposed home for `Plot7.y` because the baseline consumes
it in X and supplies no previous address. Use the same runtime, origin,
and optimization settings for the final comparison.
[Plot7](../../../../samples/logo.act#L99)

## Slice 1 for leaf selection

Add a shared query in the parameter-home selector that matches the retained
formal and the selected formal by `RoutineId` and `ParamId`. For direct
capture, derive the incoming lane from the canonical ABI byte offset. The
ABI width of every formal contributes to that offset, including a formal
without storage. Offer ZP only for an eligible formal with a selected
memory home.

Start with ordinary internal Action routines and read-only byte formals whose
addresses the compiler controls. A selected `ParamAbiOnly` declaration
establishes that its cell was elided. To propose a register binding, also
require a canonical A, X, or Y lane and a retained use that can be handled
by the existing register-availability and forwarding machinery. Preserve
the existing dead-parameter proof for `Absent`. A selected formal with
unavailable or unsupported evidence leaves that parameter frame on the
baseline path. Eligible candidates in other routines can still participate.
[Leaf selector and existing binding helpers](../../../../src/mir6502/parameter_homes.rs#L111) ·
[Availability analysis](../../../../src/mir6502/analysis/param_availability.rs)

Feed those decisions into leaf ZP placement. Keep one binding table for
the routine and represent the register-only formal as a normal `Param`
with a `Registers` binding in the trial. Install ZP reservations before
resuming materialization. Reuse the existing entry capture and forwarding
logic. Availability must block forwarding after a clobber, and verification
must reject any residual memory use of the register-bound formal. The
physical relocation check still requires both placements for a
memory-backed formal that moves.
[Direct capture](../../../../src/mir6502/abi/param_capture.rs) ·
[Physical verification](../../../../src/mir6502/parameter_homes/physical.rs#L149)

**Acceptance.** Through normal compilation, run a small leaf fixture with
the cross-call pass disabled in the test configuration. Use a byte from X
to index a row table, a sibling byte with two uses, and an indirect write.
Assert an accepted leaf trial, a published ZP home for the memory-backed
byte, and direct consumption in X with neither a capture store nor a
storage symbol for the register-only byte.

## Slice 2 for cross-call selection

Replace the routine-wide memory-home check as the admission criterion for
individual formals. Use the same decisions when building the joint
parameter and local candidates, while keeping the existing contiguous
SArgs capture path for wide frames. Reserve bytes only for the selected
memory bindings before propagating the callee's planned ZP writes and
replacement scratch to callers. The register-only formal remains a
canonical entry input.
[Cross-call selector](../../../../src/mir6502/parameter_homes/cross_call.rs#L273) ·
[Joint allocation](../../../../src/mir6502/parameter_homes/zero_page/contenders.rs#L70)

**Acceptance.** Exercise cross-call discovery from a selected executable
that still has an elided formal. Verify the mixed binding alongside a
live caller home, with that caller home disjoint from actual callee
writes. Include an eligible home in a second routine and check that the
whole batch can be accepted. Exercise a clobbered incoming register, an
address-taken parameter, and numeric observations of the old and proposed
homes. Check the valid fallback in each case. Run the affected
parameter-home unit tests, including the existing SArgs, mixed-lane, and
relocation cases.
[Cross-call tests](../../../../src/mir6502/parameter_homes/cross_call/tests.rs) ·
[Mixed-lane tests](../../../../src/mir6502/parameter_homes/mixed_tests.rs)

## Slice 3 for runtime and sample qualification

Add the focused runtime regression to the existing home-admission target.
Compile with placement enabled and disabled for both Atari runtimes.
Call the fixture with inputs that select different rows and pixel masks.
Check the selected byte values, unchanged neighboring bytes, and balanced
stack across the calls.
[VM home-admission tests](../../../../tools/vm-runtime-tests/tests/home_admission.rs)

Compile the original `logo.act` with the normal optimized MIR6502 pipeline
for each runtime. Check that `Plot7.x` has a ZP home, `Plot7.y` is still
consumed from X, and other accepted homes survive in the final image.
Record accepted named homes and XEX sizes against the matching baselines.
Inspect remaining rejection reasons separately from the missing-placement
failure so the measurements distinguish the fix from open SYS contracts.

**Acceptance.** The VM regression and both sample builds pass. The traced
leaf and cross-call trials produce valid candidates and use the existing
whole-image acceptance rule.

## Qualification results

Both optimized MIR6502 builds of `samples/logo.act` at `$3000` accepted the
leaf and cross-call trials. `Plot7.y` is consumed from X and has no capture
store or storage symbol.

| Atari runtime | Baseline XEX bytes | Mixed frame XEX bytes | Named ZP homes before | Named ZP homes after | `Plot7.x` |
| --- | ---: | ---: | ---: | ---: | --- |
| Standalone | 3,608 | 3,410 | 0 | 36 | `$E0` |
| Action cartridge | 3,071 | 2,898 | 0 | 36 | `$A0` |

The focused VM fixture checks the same bitmap writes and live caller word
with placement enabled and disabled, in both runtimes. Five calls to the
sample's `Plot7` preserved pixels and stack balance in both runtimes and
saved 15 cycles in each runtime. `LineX`, part of `LineY`, and `Logo.old`
still encounter open SYS error-handler or call-entry proofs in the sample
trace.
