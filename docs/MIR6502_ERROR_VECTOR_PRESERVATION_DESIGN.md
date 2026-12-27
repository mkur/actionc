# MIR6502 error-vector preservation

**Implemented.** MIR6502 keeps the launch handler's exit guarantee unless
reachable code can change the dispatch or introduce an unaccounted path
to it. Both Toolkit CIRCLE demos now receive the same placement as their
declared-vector controls without a source declaration. See the
[implementation plan and measurements](archive/implementation-plans/mir6502/MIR6502_ERROR_VECTOR_PRESERVATION_IMPLEMENTATION_PLAN.md#qualification).

## What the compiler can assume

Atari MIR6502 already assumes that the initial handler exits. The
[launch settings](../src/compiler/settings.rs) and
[runtime contract](ATARI_RUNTIME_ERRORS.md#error-handlers-and-zero-page-homes)
remain authoritative.

- `InitiallyExits` gives a fact at launch. Carry it across operations that
  preserve the dispatch. The compiler needs to know whether the handler
  can return, even when it does not know the handler's address.
- `FixedDefault` is the stronger root-source promise supplied by
  `;@actionc error-vector default`. It covers opaque paths under the existing
  rules. A visible installation still takes precedence.
- `Dynamic` applies with `--initial-error-handler-may-return` or
  `with_initial_error_handler_exits(false)`. This overrides the root
  declaration. A known program-installed handler can still be analyzed.

The cartridge dispatch includes the JMP opcode and operand at
`$04CB–$04CD`. Standalone uses DOSVEC at `$000A–$000B`. A write to even
one byte matters. An indirect store can install a handler without naming
the vector in the source.

## One invalidation rule

The MIR6502 [reachable-code walk](../src/mir6502/runtime_contracts/error.rs)
follows native calls and checks the selected runtime, verified storage
identities, physical byte ranges and reviewed machine effects.
One unresolved reachable effect can invalidate the inherited guarantee for
the whole reachable program. This keeps the decision independent of call
order and avoids a new dataflow pass.

| Reachable operation | Decision |
| --- | --- |
| Ordinary assignments, register operations and compiler temporaries | Preserve the guarantee when their storage and effects are accounted for. |
| Direct store to Atari COLOR at `$02FD` | Allow the exact byte. Keep stack and interrupt-vector checks for other addresses. Check the full width of wider stores. |
| [SArgs capture](../src/mir6502/runtime_contracts.rs) | Check the selected helper, destination frame and scratch against the existing capture contract, including after relocation. A possible BREAK prevents this rule from covering a program-installed callback. |
| `Graphics` | Require the reviewed screen and editor calls and their workspace below the image. A program-installed handler could return from a failed open, so this rule only carries the inherited guarantee. |
| `SetColor` and `Rand` | Check the bound implementation's writes. Require a proven color index from 0 to 4. Include multiplier scratch for an unknown random bound. |
| `Plot` and other reviewed CIO transfers | Check the wrapper workspace, buffer and status dispatch, including reachable handlers. |
| Direct, aliased or computed write that may touch the vector | Use the existing installation analysis. If the target or its subsequent stability is unknown, allow for a returning handler. |
| Unresolved physical write, unreviewed machine block, unknown call, interrupt hook or possible code patch | Drop the inherited guarantee unless an independent contract covers the effect. |

Two details prevent circular reasoning. A runtime review must establish
vector preservation independently of any optimization that assumes an
exiting handler. A [private ZP home](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#ordinary-pointer-writes-across-calls)
can survive an ordinary pointer write, but the error vector has a public
physical address. That private-home exception cannot protect it.

## Consumers

Use the same decision for direct `Error` and `Break` control flow,
callee summaries and [home verification](../src/mir6502/parameter_homes/calls.rs).
Only discard a continuation when exit is established. An exiting handler
adds no writes on return. The successful `Plot` path still returns and
retains all its argument, scratch and memory effects. A known returning
handler contributes its inputs and possible writes. Keep the existing
conservative fallback when those effects are unknown.

Recheck the decision against the selected body and layout before relying
on changed physical addresses. Preserve the existing checks for runtime
contracts that specifically require the stock handler's identity.

## Acceptance

At `52e8e122`, optimized MIR6502 at `$3000` keeps only `Circle.Phi` in
ZP. All eight [Plot sites](../corpora/toolkit/original/extracted/CIRCLE.ACT#L37-L44)
report an unresolved handler. Adding the root declaration to scratch
copies raised ZP placement from 2 to 16 of 18 named bytes, including
the eight-byte parameter frame. `Phixy` stayed inline. The routine shrank
from 465 to 405 bytes. Four new spill bytes offset part of the 14 bytes
of inline data saved, for a net saving of 70 bytes per XEX.

| Demo | ActionCart XEX bytes, original → declared | Standalone XEX bytes, original → declared |
| --- | ---: | ---: |
| [CIRCLE.DM1](../corpora/toolkit/original/extracted/CIRCLE.DM1) | 587 → 517 | 1,039 → 969 |
| [CIRCLE.DM2](../corpora/toolkit/original/extracted/CIRCLE.DM2) | 856 → 786 | 1,537 → 1,467 |

Use the declared builds as controls. Require the original demos to recover
the placements on both runtimes. Compare plot coordinates, pixels and stack
balance for all 16 DM1 circles and the first 16 DM2 circles with deterministic
random input. Keep whole-image costing and rollback intact.

Pair these with [compiler](../src/mir6502/runtime_contracts/library_tests/error_vector.rs)
and [VM](../tools/vm-runtime-tests/tests/action_error.rs) controls for a
loader with a returning handler, an installed handler that writes a live
ZP byte, partial vector writes, an unknown pointer and an interrupt hook.
Check both the value after a returning error and the reachability of the
code that consumes it.
