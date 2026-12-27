# Implementation plan for Atari 6502 BREAK handling

24 December 2026 · Implemented · [Design and migration policy](../../../ATARI_BREAK_POLICY_DESIGN.md)
· [Measurements and reproduction](../../../benchmarks/6502-break/README.md)

**Make explicit polling available before changing the modern default.**
Switch modern classic and MIR6502 together, on cartridge and standalone.
Evaluate inline copies separately. Commit each numbered slice with its
tests. Slice 5 delivers the complete BREAK policy even if specialization
needs more work.

| Build | Ordinary parameter capture | How a program can handle BREAK |
|---|---|---|
| `compatibility` | Preserve the existing classic choice, including polling SArgs | Historical entry checks, explicit `Break` and CIO |
| `optimized` | Direct stores through four bytes, then a shared copy routine | `SYS.CheckBreak()`, explicit `SYS.Break()` and CIO |
| `mir6502` | Same modern baseline, with optional inline copies | Same as `optimized` |

Keep the public calling convention, supported widths, program entry rules
and explicit `SET $4EE` bindings. No new CLI flag, source annotation,
SemIR or NIR operation, ROM patch or edits to the archived runtime.

## Outcome

Both modern backends use the same 45-byte generic copy on both providers.
Optimized MIR6502 enables the loop, unroll and direct forms. No form was
deferred. Live C and V can cost one instruction each. A live V in an
image spanning `$8000` keeps the descriptor call.

Across 28 MIR6502 images, 26 matched the modern generic image exactly.
The two Mr. Robot images saved seven bytes each through inline capture.
Relative to polling, Mr. Robot standalone saved 40 bytes and cartridge
grew 38. The four-enemy VM run fell from 754,376 to 710,152 cycles with
identical state at all 64 ticks. See the [results](../../../benchmarks/6502-break/README.md)
for individual decisions, timing and the size cost of the new policy.

## 1. Pin the polling controls

* Record the compiler and input revisions, origins and build settings.
  Use the pre-change compiler at `e2e18774` as the polling control. Keep
  local sample edits separate. Save clean build hashes, linked sizes,
  capture counts and the standalone Mr. Robot practice results for slice 8.
* Extend the [entry probes](../../../../tools/vm-runtime-tests/tests/cross_call_homes.rs)
  across both providers and all three supported modes. Exercise zero,
  three, four and five argument bytes, including a mixed-width frame.
  Keep the entry present for these probes. Test inlining separately.
* Trace CPU accesses to `$11` from entry through the first user instruction,
  with initial values `0`, `1` and `$FF`. Exclude fixture setup and memory
  inspection. Distinguish the key test from the bus activity of `INC`.
  Record frame bytes, guard bytes, SP, resume PC, handler entry and count.
  Capture a returning handler as well as an exiting one.
* Pin [explicit overrides](../../../../tests/actionc_cli.rs), including a local
  routine, a cartridge `SET $4EE=$A0F5` and the standalone diagnostic for
  that absolute address. Keep independent checks for direct `Break` and
  [CIO status $80](../../../../tools/vm-runtime-tests/src/lib.rs).

**Exit check** — The probes describe today's emitted behavior without
changing it. The access trace distinguishes a read of a nonzero key from
an entry that leaves the address untouched.

## 2. Build the shared copy-only helper and preserve binding origin

* Put one target-owned 6502 instruction body beside the shared ABI code.
  Stage A/X/Y at `$A0–$A2`, decode the inline little-endian destination
  and last index using `$82–$85`, advance the stacked return address by
  three, copy downward and return. Account for the emitter's final `RTS`
  exactly once. No key access, handler relocation or embedded data tail.
* In [classic runtime selection](../../../../src/codegen/runtime.rs), retain whether
  the target came from a default or an explicit SET. Carry that fact into
  [call emission](../../../../src/codegen/arith.rs) and map generation. A target
  equal to a default address is still an override if the source set it.
* In [MIR helper resolution](../../../../src/mir6502/runtime.rs), bind only a
  deferred default before standalone dependency selection or cartridge
  address assignment. Reuse the generated helper path. Its current A/X
  read set needs Y for this helper. Keep the existing SArgs descriptor
  identity and give the implementation a distinct verified binding.
* Exercise the new body directly in tests. Leave public defaults unchanged
  until slice 5. Check carry across a descriptor page, a destination page
  crossing, ZP and absolute frames, unused formals, a pointer split across
  Y and `$A3`, nested callers and the largest supported ABI frame.

**Exit check** — Both emitters can use the same body. The VM returns to the
instruction following the descriptor with the full frame and balanced
stack. Mutating the body, target or binding invalidates its guarantees.

## 3. Expose explicit polling on both runtimes

* Add an argumentless public `CheckBreak` procedure to [SYS](../../../../embedded/modules/sys.act)
  and the [qualified-only extension list](../../../../src/semantic.rs). Follow the
  existing modern module rules. Keep unqualified user names available.
  Test `USE SYS`, wrong arity, a local namesake and legacy source.
* Add a small compiler-owned runtime unit to [ACTIONC.ACT](../../../../embedded/runtime/ACTIONC.ACT).
  Bind the [cartridge](../../../../embedded/bindings/sys-cart.act) and
  [standalone](../../../../embedded/bindings/sys-standalone.act) entries to wrappers
  that test `$11` once, return on nonzero, otherwise `INC $11` and tail-jump
  to the corresponding `Break`. Verify the ROM target against its binding
  and use a relocatable standalone jump. Avoid an extra return address.
* Include the unit in [manifest fingerprints](../../../../src/runtime_link_manifest.rs).
  Regenerate the [link manifest](../../../../embedded/manifests/sys-link-v1.txt)
  with `cargo run --bin actionc-runtime-link-manifest -- embedded/manifests/sys-link-v1.txt`.
  Inspect new roots and edges. A mere `USE SYS` must pull in no wrapper.
  Preserve the archived SArgs dependency on `Break` for legacy users.
* Treat each call as observable and potentially returning from the start.
  Use conservative call effects until the conditional path is reviewed.

**Exit check** — On both modern backends and providers, one pending event
followed by two checks dispatches once. A new event between checks can
dispatch again. Verify acknowledgement before entry, A/Y = `$80`, `$04C1`,
stack balance and resumption. Direct `SYS.Break()` leaves `$11` alone.
CIO keeps its existing acknowledgement and continuation.

## 4. Model the conditional handler call

* Review the signature, wrapper bytes, jump target and selected provider
  in [SYS review](../../../../src/callee6502/sys_review.rs) and
  [error entries](../../../../src/callee6502/sys_error.rs). Model two paths.
  The nonzero path always returns. Only the zero path inherits `Break`'s
  handler behavior. Audit every caller of `ErrorEntry::exits`.
* In [vector analysis](../../../../src/mir6502/runtime_contracts/error.rs),
  [residence](../../../../src/mir6502/runtime_contracts/library/residence.rs) and
  [parameter homes](../../../../src/mir6502/parameter_homes/calls.rs), include the
  volatile read, conditional acknowledgement, stack record and handler
  inputs. Merge returning writes into the continuation. Keep unknown
  callbacks conservative and reject stale reviews.
* Exercise a live caller word across the check, an installed returning
  handler that reads and writes ZP, an unknown vector, the root default
  declaration and `--initial-error-handler-may-return`. Verify two checks
  survive optimization even if ordinary memory is unchanged.

**Exit check** — A proven exiting handler never makes the instruction after
`SYS.CheckBreak()` unreachable. A returning callback cannot corrupt a live
home. Unconditional `Break`, `Error`, `Panic` and CIO retain their contracts.

## 5. Switch both modern defaults to copy-only capture

* Use the [resolved profile](../../../../src/compiler/mod.rs) in classic. MIR6502
  already requires modern. Apply the same default to CLI, library, direct
  materialization and [resumed compilation](../../../../src/mir6502/preparation.rs).
  Keep the existing direct-store boundary. Optimization flags must never
  decide whether to poll. Retire the old polling specialization path from
  modern selection and keep the new selector off through slice 6.
* Wire [classic prologues](../../../../src/codegen/call.rs), helper sizing and
  [final output](../../../../src/codegen/output.rs) to slice 2. Account for the body
  before placing array backing storage. In MIR6502 retain `SArgsCapture`
  and bind the shared routine once per image with generic users. Suppress
  the old standalone root and ROM call only for the modern default.
  If the compiler cannot emit a valid modern copy, report a diagnostic.
  Falling back to a polling helper would change program behavior.
* Derive [capture summaries](../../../../src/mir6502/runtime_contracts.rs) and
  [observations](../../../../src/mir6502/runtime_contracts/observations.rs) from the
  binding. Replace unconditional `SARGS_STATE` uses in [physical placement](../../../../src/mir6502/parameter_homes/physical.rs)
  and [late cleanup](../../../../src/mir6502/late_cleanup/mod.rs). Remove the
  callback assumption in vector analysis for verified copies. Still check
  frame and scratch writes against the vector. Reserve OS byte `$11` and
  preserve real readers, including explicit checks and CIO.
* Update maps, dependency summaries, [descriptor decoding](../../../../src/compiler/artifacts.rs)
  and [listing tests](../../../../tests/mads_sargs_listing.rs). A descriptor call
  still owns three data bytes and its frame relocation. Keep the historical
  data annotation confined to the original body. Check that a capture-only
  image links neither `Break` nor `Error`. Retain each when independently
  required. Move old polling assertions to the legacy controls.
* Update [profile guidance](../../../CODEGEN_PROFILES.md) and [runtime errors](../../../ATARI_RUNTIME_ERRORS.md).
  Warn that a compute loop can leave BREAK pending indefinitely. Suggest
  polling once per frame or batch, or using compatibility mode.

**Exit check** — Rerun slice 1. Legacy captures and explicit overrides
retain their behavior. Ordinary modern entries perform zero accesses to
`$11` even on indirect calls, with a returning handler or with optimization
disabled. An unused helper costs zero bytes. Pin this revision as the
modern generic control.

## 6. Emit verified inline copies

* Remove the handler dependency from the [generated capture recipe](../../../../src/mir6502/sargs.rs).
  Retain the owning entry, frame, homes, form and required effects.
  Check the original copy-only binding before replacement and
  verify the recipe after helper removal. Reject changed owners, extents,
  order, homes or overrides. Preserve existing malformed-MIR diagnostics.
* In [emission](../../../../src/mir6502/emit/sargs.rs) write the staged loop,
  descending unroll or direct stores at the callee entry. Fall through to
  the body. Remove synthetic copy calls, the shared poll tail and their
  [map entries](../../../../src/mir6502/mod.rs). Retain per-operand relocations,
  source ranges and trace attribution. Only generic calls own descriptors.
* Rework [proofs](../../../../src/mir6502/sargs/proof.rs) around the new baseline.
  Drop the handler-exit condition. Check live A/X/Y and flags against the
  actual copy, including effects of descriptor arithmetic and the missing
  final key load. Preserve required values or refuse the form. Recheck
  writable ranges, indexed dummy reads, aliases, outstanding argument reads
  and observation of removed stack or scratch writes. Direct stores also
  need proof that staging at `$A0–$A2` can disappear.

**Exit check** — Force each candidate in tests at two origins on both
providers. Compare frame, guards, meaningful register and flag state,
caller values and first user instruction with generic capture. Use the
actual continuation in each layout. Pair each success with a blocking
alias, live value or stale proof. No generated entry may touch `$11`.

## 7. Select against the linked modern baseline

* Remove the standalone gate in [pass scheduling](../../../../src/mir6502/mod.rs)
  and the hard-coded standalone assumption in [selection and replay](../../../../src/mir6502/sargs/selector.rs).
  Qualify the actual binding on both runtimes. Reject pinned, shared or
  unverified bodies. Charge a retained helper in full and credit removal
  only after its last dependency disappears.
* Replace the [old cost constants](../../../../src/mir6502/sargs/cost.rs) with the
  emitted body length, six bytes per removed call and descriptor, and the
  actual inline instructions. For example, a 45-byte helper plus four calls
  costs 69 bytes. Four 17-byte loops cost 68. Verify this one-byte margin
  in the linked image. Test ties, five entries, ZP versus absolute stores
  and branches crossing pages. Check the bounded chooser against exhaustive
  enumeration on small inputs.
* Require fewer cycles at every changed entry and a strictly smaller load
  file overall. Count `JSR`, descriptor handling and `RTS` on the generic
  side. Include page penalties and any state restoration. Rank each static
  entry once. Reuse the baseline measurement, emit at most one proposal
  per eligible input and [replay earlier proofs](../../../../src/mir6502/late_cleanup/preservation.rs)
  against the final placement. Retain the generic image on any failure.

**Exit check** — Exercise the optimized selection path on both providers
with the existing internal controls. Trace the binding, form, refusal,
helper retention, cycle bounds and linked byte delta. Verify a winning
entry and an unchanged losing image on each provider. A changed vector
alone cannot block a copy.

## 8. Qualify, publish and enable

* Compare three builds on identical inputs. Compare old polling with
  modern generic to measure the policy change. Compare modern generic
  with modern selected to measure specialization. Keep the existing
  [28-image results](../../../benchmarks/6502-sargs/README.md)
  intact and publish new results and commands under `docs/benchmarks/6502-break/`.
  Use [images.py](../../../benchmarks/6502-codegen-refresh/images.py) and
  [measure.py](../../../benchmarks/6502-sargs/measure.py). Validate each build
  against its own hashes. The old timing script assumes identical outputs.
* Report linked bytes, helper retention, selected forms, first refusals,
  materializations, placement trials, emissions, probes and untraced build
  times. Account separately for cartridge growth from replacing a ROM call.
  Inspect all changed images, including TN, Boing, MUSIC and Lander.
* Run [Mr. Robot practice](../../../benchmarks/6502-codegen-refresh/practice.py)
  at `$3000` for 64 ticks with zero and four enemies, without adding a
  vector declaration. Compare player, enemies, room cells and display RAM
  each tick, play/draw totals, peak cycles and capture visits. Attribute
  inline costs by owner. Use cartridge practice for size only because
  screen RAM overlaps ROM. Execute separate cartridge probes in safe RAM.
* Enable passing forms in [optimized MIR6502](../../../../src/mir6502/passes.rs).
  Keep generic capture available and qualify the shipping configuration.
  Update the [design](../../../ATARI_BREAK_POLICY_DESIGN.md), [helper contract](../../../MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#specializing-sargs-capture)
  and this plan with the measured outcome and any deferred forms.

**Exit check** — All semantic controls pass. Selection never grows an image
against modern generic. Report the measured policy cost even when a
cartridge image grows against the old compiler.

## Validation by slice

Use focused tests while developing. Run each relevant group after its
last affected change. The VM targets use `--manifest-path tools/vm-runtime-tests/Cargo.toml`.

| Slices | Compiler checks | Atari VM targets |
|---|---|---|
| 1–2 | `cargo test --lib sargs`, `cargo test --test actionc_cli sargs`, `cargo test --test mir6502_call_abi` | `cross_call_homes`, `wide_abi_homes` |
| 3–4 | `cargo test --test embedded_modules`, `cargo test --lib generated_sys_link_manifest_matches_the_embedded_artifact`, `cargo test --lib runtime_contracts` | `action_error`, `runtime_error_wrappers`, `runtime_library_contracts` and the VM library CIO BREAK test |
| 5–6 | `cargo test --test compiler_api --test actionc_cli --test mads_sargs_listing --test mads_listing`, `cargo test --test mir6502_parameter_homes --test mir6502_callee_entry_flags` | Entry and handler controls, `parameter_homes`, `wide_abi_homes` |
| 7–8 | `cargo test --lib mir6502`, `cargo test --test mir6502_phase_trace --test mir6502_late_cleanup`, then full affected classic and MIR6502 suites and [MADS round trips](../../../../tools/check-mads-listings.sh) | Full Atari VM suite, including `mr_robot` and `reaction` |

For the shared semantic changes run the [required checks](../../../../AGENTS.md#shared-compiler-contract-checks)
before submitting the slice. Run `cargo test nir_fixtures_match_snapshots`,
`cargo run --bin actionc-nir-sweep -- fixtures/nir` and `cargo test`.
Explain any fixture change. Verify changed text extraction and instrumented
fixtures with LF and CRLF, including an isolated CRLF rebuild for embedded
inputs. Compare generated XEX and ATASCII as exact bytes.
