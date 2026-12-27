# MIR6502 implementation plan for SArgs specialization

23 December 2026 · Implemented and qualified · [Capture design](../../../MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#specializing-sargs-capture)
· [Provider rules](../../../MIR6502_RUNTIME_PROVIDER_CONSISTENCY_DESIGN.md#sargs-and-the-destination-scratch-pair)

All eight slices are complete. [Qualification](../../../benchmarks/6502-sargs/README.md)
separates the unchanged 28 stock images from the declared-vector
practice run. Optimized MIR6502 enables all three generated forms.
Program-installed or unresolved callbacks keep generic capture.
The following steps record the implementation order.

**Make the fixed-count loop the first complete optimization.** Prove it
against the generic helper, including BREAK, then add direct stores and
unrolled copies to the same decision. Commit each numbered slice separately
with its tests and results. Keep selection off by default through slice 7.

Work in optimized MIR6502. Preserve caller argument evaluation, the Action!
ABI, the existing direct path through four bytes and every selected frame.
Keep SemIR, NIR, classic codegen, runtime sources, sample programs and ZP
placement policy unchanged. No general linker pruning or new user option.

## What counts as a win

Compare with the **same placed program using generic capture**. Require a
strictly smaller linked load file and fewer normal-return cycles at every
changed entry. Count each callee once when ranking alternatives. Use
dynamic call counts only for reporting. Keep the original program on a
tie, a missing proof or a failed optional trial.

The [earlier listing trials](../../../benchmarks/6502-sargs/listing-trials.csv)
at `b15d0a7e` give targets for the first implementation. Each trial
replaced the generic call and descriptor in a standalone listing with
a call to a generated copy, then reassembled the result with MADS.
The copies shared the original BREAK path. Remeasure against the current
compiler.

| Workload | Capture entries | Earlier loop result | What to verify |
|---|---:|---|---|
| Ten single-entry programs including TN and Boing | 1 each | 28 bytes smaller each | A removable helper pays for one generated entry |
| Mr. Robot practice | 2 | 11 bytes smaller and 22,752 cycles saved | One shared BREAK check for DrawRow and Compose |
| MUSIC and Lander | 4 and 6 | 23 and 57 bytes larger | Reject the losing loop layouts |
| Cartridge | Varies | Generic implementation in ROM | Never credit removal of a ROM body |

The earlier unrolled practice build saved 39,704 cycles but grew by 20
bytes. It fails the size gate. Direct stores have no measured target.
Site counts and historical deltas are test inputs, never selection rules.

## 1. Capture the controls and count real entries

* Pin the source revision, compiler settings, runtime, origin and input
  hashes. Keep clean and pending workspace measurements separate. Use the
  [28-image matrix](../../../benchmarks/6502-codegen-refresh/images.py) and the
  [practice driver](../../../../tools/vm-runtime-tests/tests/mr_robot.rs#L377).
  At `ba7c0afe` the [standalone control](../../../benchmarks/6502-row-products/compiler.md#linked-sizes-and-vm-cycles)
  at `$3000` is 12,584 bytes and takes 299,641 / 754,376 cycles over 64
  ticks with zero / four enemies. Preserve all five row-table loads.
* Add an internal, initially disabled switch to the [pass configuration](../../../../src/mir6502/passes.rs).
  In the [phase trace](../../../MIR6502_PHASE_TRACING.md) distinguish static capture
  entries from dynamic visits and speculative inputs from the selected
  image. Record owner ID, frame extent, homes, binding, first refusal,
  form, estimated and measured costs, helper retention and trial count.
  The matrix script counts calls by the old helper label. Use typed
  trace records to distinguish generated entries and retained generic calls.
  Avoid any layout request for programs without a plausible capture.
* Extend the [capture VM controls](../../../../tools/vm-runtime-tests/tests/cross_call_homes.rs)
  with distinct bytes for each lane, an unused formal, a live caller
  value, a nested call and an instruction immediately after capture.
  Record the generic frame, access order, registers, flags, stack and
  BREAK behavior on both providers at `$3000` and `$41C7`.

**Exit check** — With selection disabled, preserve object bytes,
relocations, maps, listings and compiler work counts. Reconcile the
practice control with 136 five-byte and 264 six-byte captures.

## 2. Represent the capture choice and verify its binding

* Keep one [typed entry operation](../../../../src/mir6502/ir.rs#L1073). Add a
  generic form and a generated form carrying the strategy and a typed
  entry binding. [Materialization](../../../../src/mir6502/materialize/abi.rs)
  creates generic captures. Only the late selector may introduce a
  generated binding. Keep generic MIR printing stable and show the
  strategy and target ID for selected entries.
* Factor the [capture contract](../../../../src/mir6502/runtime_contracts.rs)
  into common lane/frame validation and implementation-specific effects.
  Use the owning routine, first `ParamId`, full ABI extent and actual
  home of each byte. Require exactly one capture at entry, a contiguous
  frame and all 5–96 input bytes for specialization. Keep structural
  verification of existing generic descriptors and override diagnostics.
* Bind a generated entry to its owner, copy order, operands, shared
  tail and selected Break target. Check those dependencies in the
  [verifier](../../../../src/mir6502/verify.rs#L2352) after binding and before
  emission. A selected entry must remain verifiable after removing
  the last generic declaration. Never authenticate code by name or by
  the numeric address of the stock helper.
* Update [invocation facts](../../../../src/mir6502/runtime_contracts/invocation.rs),
  [observations](../../../../src/mir6502/runtime_contracts/observations.rs),
  [handler analysis](../../../../src/mir6502/runtime_contracts/error.rs) and
  callee and home verification together. Replace assumptions about
  one global capture body with coverage of each actual entry. Preserve
  the distinction between full effects and normal-return definitions.
  Document the operation in the [MIR contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md).

**Exit check** — Extend the [capture tests](../../../../src/mir6502/materialize/sargs_capture_tests.rs)
to reject a duplicate or displaced capture, a wrong owner, a missing
lane, a stale target, a modified tail and incorrect effects. Check the
four-byte control, LONG plus BYTE, split pointer lanes, 96-byte maximum
and over-limit refusal. Keep generic-only output identical.

## 3. Generate one fixed-count loop per selected frame

* Build proposals in tests from verified stock captures. Reuse
  [generated helper binding](../../../../src/mir6502/runtime.rs) and typed
  relocations. Resolve frame operands in the **callee's** storage
  context. The generated routine's own parameter table cannot resolve
  another routine's `ParamId`. Retain the owner and offset until layout.
* Emit a normal three-byte `JSR` with no payload. Save A/X/Y to
  `$A0–$A2`, load Y with `n − 1` and copy from `$00A0,Y` to
  `frame,Y` through zero using absolute indexed instructions. Both
  operands need the correct width even when the frame lives in ZP.
  Resolve the loop branch and every frame relocation at each origin.
* Use one BREAK check for the generated entries. Jump to it or fall
  through from the last entry. Test `$11` after the copy, return on
  nonzero and preserve `INC $11` and the transfer to the selected
  `Break` on zero. Keep the original stack depth at the handler. Use
  the provider's reviewed target and decline if unavailable.
* Give generated calls distinct map and trace identities. The
  [disassembler](../../../../src/compiler/artifacts.rs#L1113) currently treats
  a binding named SArgs as consuming three bytes after every call.
  Keep that rule for generic calls and valid overrides. Preserve
  [parameter names and storage](../../../../src/compiler/artifacts/sargs.rs)
  even when the descriptor that supplied them disappears.

**Exit check** — Exercise constructed proposals without enabling automatic
selection. Execute both the ZP and inline copies, including a frame
crossing a page. Reassemble plain and annotated listings. Check that the
first instruction after the generated call is decoded and executed,
that a generic neighbor retains its descriptor and that a wrong
relocation or stale binding fails verification.

## 4. Prove the loop equivalent at each entry

* Start with the resolved [stock provider](../../../../src/mir6502/runtime_contracts.rs#L121).
  Account for the generic descriptor, return-address adjustment, stack
  accesses and scratch. Decline custom, deferred or mismatched bindings.
  Use the same legality query on both runtimes, independently of cost.
* Prove the ordered reads and writes for the exact physical frame.
  The first three bytes arrive only in A/X/Y. Later bytes occupy
  `$A3` through `$A0 + n − 1`. Check pending reads against each write,
  including partial overlap. Check writable memory, incidental indexed
  reads, wrap, protected code, aliases and address exposure.
* For each removed `$82–$85` write, reuse the
  [scratch read analysis](../../../../src/mir6502/late_cleanup/row_reads.rs)
  where its reaching-definition proof applies. Include joins, loops,
  callees, fixed aliases, assembly and callbacks on stopping and
  returning paths. An unknown write cannot prove an overwrite.
  Keep reads of real arguments and unrelated live values visible.
* Preserve live registers and flags at the continuation and the handler.
  The generic helper adjusts a stacked address using addition. Do not
  assume fixed carry or overflow values from a single listing. Follow
  the [error-vector contract](../../../MIR6502_ERROR_VECTOR_PRESERVATION_DESIGN.md)
  and prove any reachable return through a custom handler. Otherwise
  keep the generic capture.

**Exit check** — Pair each positive probe with a blocking observation.
Include a last-byte overlap, an alias of one scratch byte, an independent
overwrite on only one predecessor, a fresh definition on every path and
a handler that reads changed state. Check both BREAK outcomes, the value
recorded at `$04C1`, the stack pointer and the resume address.

## 5. Select the complete loop proposal and retire unused SArgs

1. Add one [late selector](../../../../src/mir6502/mod.rs#L354) after row
   selection and before checked-range retention. Use the same path for
   initial and [resumed](../../../../src/mir6502/preparation.rs) materializations.
   Carry the selected [LateProgram](../../../../src/mir6502/pre_emission.rs) and
   its evidence forward. Never rerun home placement for capture.
2. Inventory every reference to the resolved generic implementation.
   Include captures, other calls, machine relocations, data references,
   escaped addresses, interior entries, fallthrough and adjacency.
   Reuse the [runtime dependency graph](../../../../src/mir6502/standalone.rs)
   and covered-entry analysis. Only remove the stock standalone body,
   its exclusive machine data and its declaration when the last use
   disappears. Keep the selected Break and Error closure. Unresolved
   reachability prevents removal. A resident body earns zero bytes.
3. Price the complete set of replacements. Charge each call, generated
   entry, transfer and shared tail exactly once. Include descriptor
   savings and only proven removable code. Compare cycles from entry
   `JSR` to the first body instruction on the normal path. Account for
   page penalties and the actual transfer to the common tail. Skip
   emission when no legal proposal can shrink the image.
4. Register a capture family in [preservation](../../../../src/mir6502/late_cleanup/preservation.rs).
   Its current positional comparison of routine lists cannot track a
   removed body and new entries. Match survivors by stable ID and account
   explicitly for the allowed additions and removal. Preserve every
   other body, frame, dependency and adjacency. Retain the original
   references needed by earlier proofs without making retired code live.
   Record the required history on initial and resumed paths even when
   terminal cleanup is off. Decline if required evidence is missing.
   Recheck any prior proof that relied on a generic scratch definition
   against the new effects. Replaying only the old code at new addresses
   cannot establish that the definition still exists.
5. Measure **at most one complete proposal per eligible selector input**.
   Verify the candidate with its own bindings and converged layout.
   Replay earlier decisions, capture legality and per-entry costs.
   Check callee entry and exit guarantees, caller homes, the linked
   dependency set and [physical placement](../../../../src/mir6502/parameter_homes/physical.rs).
   Require a strict improvement in packaged bytes. Replay the selected
   capture forms through later layout changes, including cleanup and
   spill pruning. Reject a later change that invalidates a selected proof.
   On capture rejection return the untouched generic input, including
   its bindings, diagnostics and trace selection.

**Exit check** — With the switch enabled, demonstrate a winning single
entry and a shared two-entry tail. Test an assembly reference that pins
the helper, a surviving generic capture, a size tie, a slower entry,
an invalidated earlier proof and a failed relocation. Verify byte-exact
rollback and unchanged work on ineligible images. Record the loop-only
results before extending selection.

## 6. Copy incoming registers directly to their final slots

* Add a direct form to the same generated-entry builder. For DrawRow,
  store A, X and Y at offsets 0, 1 and 2, then transfer the two remaining
  bytes from `$A3` and `$A4`. Derive the schedule from [ABI lanes](../../../../src/mir6502/abi.rs)
  and placed offsets for arbitrary eligible frames. Keep the shared
  BREAK path. Reuse the [direct capture builder](../../../../src/mir6502/abi/param_capture.rs)
  only where its order and effects satisfy this contract.
* Preserve A before any memory transfer that uses it. Track outstanding
  register and memory inputs after each instruction. Prove the changed
  store order and the removal of staging writes at `$A0–$A2` in addition
  to the loop's scratch proof. Include partial aliases and handler
  observations. Fall back to the staged loop when only this proof fails.
* Extend the cost decision to choose the form per entry. Use a bounded
  table of best cycle savings by estimated bytes, processing each
  entry once in stable ID order. Keep shared tail and generic-body costs
  at group scope. Account for the one possible fallthrough. Discard
  dominated choices and use fewer bytes then stable form order for ties.
  Keep the single linked trial and compare with the generic baseline.

**Exit check** — Exercise mixed BYTE, CARD, pointer and LONG arguments,
including an unused first byte, a pointer split between Y and `$A3`,
both destination placements and a later read of a staged byte. Check
that a direct refusal still allows a safe loop. Compare results and
costs with generic and loop-only controls.

## 7. Add descending unrolled copies

Keep the A/X/Y staging and descending order of the generic copy. Emit
one load and store per lane using the resolved ZP or absolute addressing
mode. Include any instructions required to restore live Y or flags.
Use the same binding, BREAK tail, scratch proof and cost decision. Drop
the form before emission when it cannot fit the remaining byte budget.

**Exit check** — Cover a short frame where direct stores are unsafe but
staging is legal, a large frame, mixed strategies sharing one tail and
the case where all-unrolled output grows. Compare the chooser with
exhaustive enumeration of small synthetic cost tables in tests only.
Confirm deterministic ties and unchanged trial bounds.

## 8. Qualify the selected forms and enable the optimized default

* Compare generic, loop-only, loop plus direct and full selection on
  identical inputs. Run the independent capture probes at both origins
  on both providers. Check frame contents and guards, live caller
  storage, flags, stack and handler behavior. Include local overrides,
  moved frames, a helper retained by another user and a removed last
  use. Preserve existing generic and classic listing coverage. Split
  [map assertions](../../../../tests/actionc_cli.rs#L999) and [descriptor checks](../../../../tests/mads_sargs_listing.rs)
  by actual binding where a default output intentionally changes.
  Assert the exact new dependency set and keep separate generic controls.
* Run standalone practice with zero and four enemies. Compare gameplay
  and display state each tick, play/draw totals, peak cycles, capture
  visits and linked bytes. Use cartridge practice for linked size only
  because the screen overlaps cartridge code at `$A000`. Use safe
  independent buffers for cartridge execution. Explain differences
  from the historical loop trial and any page-sensitive timing changes.
* Inspect every changed image in the matrix, including TN, Boing,
  MUSIC and Lander. Require no growth against disabled controls.
  Compare traced and untraced artifacts. Report baseline measurements,
  proposal emissions, inner probes, materializations, placement trials
  and end-to-end compile time separately. Verify that speculative
  compilations do not reuse another input's binding or layout.
* Publish the paired results and reproduction commands under
  `docs/benchmarks/6502-sargs/`. Update the design status, MIR contract
  and code generation priorities. Enable only forms with passing safety,
  size and cycle checks. Record any deferred forms and their blockers.

## Validation by slice

Run focused cases during development, then broaden as each consumer
changes. Use the following existing targets alongside new selector tests.

| Slices | Checks |
|---|---|
| 1–2 | `cargo test --lib sargs` and `cargo test --test mir6502_call_abi --test mir6502_parameter_homes --test mir6502_materialization_gap` |
| 3–4 | `cargo test --test mads_sargs_listing --test mads_listing` and the VM targets below |
| 5–7 | `cargo test --lib mir6502`, `cargo test --test mir6502_late_cleanup --test mir6502_phase_trace`, `cargo test --test actionc_cli sargs` and `cargo test --test compiler_api standalone_runtime_linking` |
| 8 | Full affected MIR6502 unit, integration, VM, runtime and ABI suites in their required modes, plus [MADS round trips](../../../../tools/check-mads-listings.sh) |

```sh
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test cross_call_homes --test wide_abi_homes --test action_error \
  --test runtime_library_contracts --test mr_robot --test reaction
```

Exercise LF and CRLF through changed extraction or instrumentation.
Rebuild embedded text fixtures in an isolated CRLF checkout. Preserve
exact XEX and ATASCII bytes. For changes to shared compiler contracts,
run the [required shared checks](../../../../AGENTS.md#shared-compiler-contract-checks)
and explain any intentional fixture changes.
