# MIR6502 implementation plan for direct SArgs parameter stores

Completed · 24 December 2026 · [Design](../../../MIR6502_SARGS_DIRECT_STORES_DESIGN.md)
· [Direct store audit](../../../benchmarks/6502-sargs-direct/README.md)
· [Scratch observations](../../../benchmarks/6502-sargs-observations/README.md)

**Extend the proof for omitting `$A0–$A2` at modern SArgs entries.**
Keep the existing fast path on cartridge and standalone. Use the extra
proof only when an ABI reservation or an overlapping private home stands
in the way. Decide once for the exact combination of direct and staged
entries chosen for a placed program.

[Production qualification](../../../benchmarks/6502-sargs-joint/README.md)
matched both experimental XEX hashes. `Compose` and `DrawRow` use direct
stores on both runtimes. Together they save eight bytes per image.
With four enemies the standalone run saved 11,724 cycles over 64 ticks.
The other 26 images, placement counts and emission counts stayed unchanged.
The selector binds the provisional forms before applying either direct
proof so that both proofs inspect the same candidate.

Commit each numbered slice with its tests. Keep production selection
unchanged through slice 4. Exercise the new proof on bound candidates in
unit tests until selection and replay can switch together. Reuse existing
MIR6502 analyses. Leave the ABI, placement policy, shared row address
proof, BREAK handling, provider coverage, emitter and cost model unchanged.

## 1. Pin controls and separate choosing from binding

* Record the compiler revision, pending compiler and sample changes,
  source hashes, origin and runtime for paired comparisons. Use the
  existing [configuration](../../../../src/mir6502/passes.rs) to distinguish
  generic capture (`enable_sargs_specialization = false`), staged copies
  (`enable_direct_sargs = false`) and normal optimized selection. Start
  each from `Mir6502Config::optimized()`. Save the pre-change optimized
  results separately.
* Split [`proposal`](../../../../src/mir6502/sargs/selector.rs) into preparation of
  eligible choices, deterministic [group selection](../../../../src/mir6502/sargs/cost.rs)
  and binding of a complete plan. Preserve the private helper check,
  canonical frames, live A and flag checks, group order and retirement of
  the helper only after all users have replacements.
* Derive the direct owner set from the bound [capture recipes](../../../../src/mir6502/sargs.rs).
  Check their actual [invocation effects](../../../../src/mir6502/runtime_contracts/invocation.rs).
  Direct entries omit the three scratch writes. Loop and unrolled entries
  retain them. Keep scratch writes separate from frame definitions.

**Exit check** — Extend the [selector tests](../../../../src/mir6502/sargs/selector.rs)
with two eligible entries and a mixed plan where one continuation needs A.
Check owner IDs after helper removal, exact forms and scratch effects.
Keep existing XEX bytes, trace decisions and trial counts unchanged.

## 2. Identify every caller of a direct entry

* In SArgs, analyze the immutable candidate. Build reverse
  edges from native `MirOp::Call` targets by `RoutineId` and walk from all
  direct owners together, including the roots. Use a visited set. Calls
  that become [tail jumps](../../../../src/mir6502/emit.rs) still have a MIR call
  edge. Include callers that resume after a chain of tail jumps.
* Reuse the [routine reference visitors](../../../../src/mir6502/standalone.rs)
  and [provider entry checks](../../../../src/mir6502/runtime_contracts/observations.rs).
  Keep ordinary native calls distinct from addresses taken as data.
  The provider closure treats an outside native call as an uncovered
  entrance, so its escape set cannot serve as the native call graph.
* Account for alternate entrances, machine references, fallthrough and
  callbacks. Decline the proof when an indirect target, handler or other
  unresolved edge could bypass the analysis. Keep cycles in the caller
  set even when an acyclic reader summary is unavailable.

**Exit check** — Cover two roots with a shared caller, a tail call through
a return block, a cycle and a sibling called by the same parent. The
sibling belongs outside the set unless it can reach a root. Add negative
controls for an escaped entry and an unresolved callback.

## 3. Account for physical reads and overlapping homes

* For each of the three bytes, collect possible observations with owner
  and site from [MIR effects](../../../../src/mir6502/analysis/effects.rs),
  [scratch aliases](../../../../src/mir6502/late_cleanup/mod.rs) and the current
  [physical map](../../../../src/mir6502/analysis/record_bases.rs). Expose a narrow
  read-only query where needed. Keep [`RowReads`](../../../../src/mir6502/late_cleanup/row_reads.rs)
  behavior unchanged for other consumers.
* Check instruction and terminator reads, read-modify-write operands, pointer
  cells, outgoing lanes, implicit call inputs, result uses and ABI
  outputs. A verified void return consumes no result. Preserve the
  existing checks for temporary and spill reads, executable storage,
  explicit and volatile operands, nonordinary indexed ranges, machine
  code, opaque effects and the canonical FPP workspace.
* Resolve **every** overlapping source record, including partial overlaps.
  Match owner, slot, extent and binding to the current frame. Admit only
  compiler-controlled parameter and local ZP homes with verified
  [storage and residence](../../../../src/mir6502/parameter_homes.rs) and independent
  initialization. Reject persistent, exposed, stale or unidentified storage.
  [`InvocationHomes`](../../../../src/mir6502/parameter_homes/observations.rs)
  excludes ABI reservations by construction. Reuse its underlying checks
  and leave its public behavior intact.
* Check the bound provider and [project buffer reads](../../../../src/mir6502/runtime_contracts/buffers.rs)
  at the actual call site. For a possible overlap, require evidence that
  the selected implementation overwrites the byte before any such read
  on every relevant path, including early exits. Without that evidence
  refuse direct stores. For example, check the initial A/X/Y stores in
  the reviewed `MoveBlock` implementation before discounting a source
  read at `$A0`. Keep ordinary pointer rules intact. A library name, a
  possible write or a successful-return summary cannot prove order.

**Exit check** — Pair a private home with a second conflicting record at
the same byte. Cover an indexed overlap, live caller temporary, explicit
buffer crossing a lane boundary, unknown extent, changed provider and
read before overwrite. Keep the [descriptor and stack buffer issue](../../../benchmarks/6502-sargs-observations/README.md#the-existing-buffer-exception)
separate. This work grants no exception for `$82–$85` or stack storage.

## 4. Prove independence for the combined candidate

* Reject a potentially observing read in a direct owner or any transitive
  caller, even before a call. This first version deliberately avoids
  proving order through loops and repeated calls. A routine with complete
  effect coverage and no relevant read needs no entry summary.
* For other native readers, share one [`MirAcyclicEntryAnalysis::new`](../../../../src/mir6502/analysis/known_callees/entry_inputs/acyclic.rs)
  per candidate. Request `ActualEntry` facts lazily. Verify that each
  read is covered and its byte is absent from [`observed_zp()`](../../../../src/mir6502/analysis/known_callees/entry_inputs.rs).
  Typed global reads have separate storage checks in slice 3.
  Decline missing or incomplete facts. Keep placement-only `at_origin`
  assumptions out of this proof.
* Use existing entry transfers for local definitions, joins and calls.
  Check incoming observations before crediting a result. Require
  `defined_results` to cover each ABI result byte credited as a
  definition on every normal return. A clobber or a definition on just one
  branch cannot justify the read. Never use a removed staging store.

**Exit check** — Accept an independent reader initialized on both branches
and a reader of a guaranteed function result. Remove one definition,
introduce an incoming read or move the read into a returning caller and
require refusal. Test two direct entries where the second staging copy
was the only intervening overwrite. Check a mixed candidate separately.
Run the proof in a test on the bound practice candidate. Compare the
caller set and covered reads against the [audit inventory](../../../benchmarks/6502-sargs-direct/native.csv)
and investigate discrepancies before enabling selection.

## 5. Integrate selection, fallback and replay together

1. Keep [common capture checks](../../../../src/mir6502/sargs/proof.rs) and the
   existing whole-image direct proof first. On a relevant broad refusal,
   provisionally allow direct forms only at individually eligible entries.
   Establish the actual reservation or home overlap from typed facts.
   Never authorize a change from the first refusal string.
2. Bind the winning plan without emission. Skip the additional analysis
   for an empty direct set. Otherwise validate the candidate with the
   existing proof or the complete joint proof. If the latter fails,
   rerun the chooser once with direct disabled. Keep generic capture if
   no staged plan wins. Never search subsets or emit a rejected plan.
3. Measure at most one proposal against the measured generic input.
   Require fewer than `45 + 6 × entries` copy bytes, a worst-case cycle
   count below `79 + 15 × argument bytes` at each entry and a strictly
   smaller linked load file. Preserve the current ranking and tie breaks.
4. Use the same candidate check in `proof::check`, `current` and `replay`.
   Reconstruct the exact winning forms under the final protected map.
   Recompute caller and reader facts for that program. Revalidate
   [physical homes](../../../../src/mir6502/parameter_homes/physical.rs),
   [prior decisions](../../../../src/mir6502/late_cleanup/preservation.rs) and
   remaining callee contracts. A failed trial retains the generic input
   without a second emission. Reject a later rewrite that breaks the proof.
5. In the [existing trace](../../../MIR6502_PHASE_TRACING.md#wide-argument-capture),
   distinguish fast acceptance, joint acceptance and staged fallback.
   Report a refusal reason, owner, site and byte when known. Emit
   `sargs-entry` only for the chosen proposal. Count only actual trials.

**Exit check** — Compare early fallback byte for byte with direct disabled
and late rollback with the measured generic input.
Invalidate a binding, a caller edge and a final layout independently.
Check rejection of a later rewrite, exact replay, no extra trials and
identical output with tracing on and off.

## 6. Qualify both runtimes and publish the results

* Extend the [VM capture controls](../../../../tools/vm-runtime-tests/tests/cross_call_homes.rs)
  to require the new proof for a successful two-entry case. Compare
  generic, staged and optimized builds on both runtimes in safe RAM.
  Check full ZP and absolute frames, unused and split arguments, guards,
  live caller storage, stack balance, resumed execution, X, Y, live
  flags and absence of implicit BREAK polling. Include a blocking read.
* Reuse the [28-image inputs](../../../benchmarks/6502-break/README.md#reproduction)
  with identical sources and options before and after the change. Label
  the new runs using the controls from slice 1. Track
  forms, refusals, linked bytes, emissions, placement trials and untraced
  compile times. Explain every changed image. Preserve the historical
  audits and publish the new commands and results separately.
* Run [Mr. Robot practice](../../../benchmarks/6502-codegen-refresh/practice.py)
  at `$3000` with `--state`. Compare all 64 ticks with zero and four
  enemies against staged copies. Check stack balance and exact player,
  enemy, room and display bytes. Report visits, play, draw, total and
  peak cycles. The screen overlaps cartridge ROM, so use linked evidence
  for that sample on cartridge.

| Audit reference | Staged pair | Both direct |
| --- | ---: | ---: |
| [Cartridge bytes](../../../benchmarks/6502-sargs-direct/images.csv) | 12,276 | 12,268 |
| Standalone bytes | 12,544 | 12,536 |
| [Standalone cycles, zero enemies](../../../benchmarks/6502-sargs-direct/ticks.csv) | 299,641 | 299,641 |
| Standalone cycles, four enemies | 710,152 | 698,428 |

**Exit check** — Confirm `Compose` and `DrawRow` both select direct
stores through the production selector on each runtime. If either stays
staged, trace the missing proof and keep the fallback until resolved.
Treat the experimental numbers as comparison points. Explain layout
differences and update the design and this plan with measured results.

## Validation by slice

Run focused checks after the corresponding changes. VM targets use
`cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml` with
`--test` for each target.

| Slices | Compiler checks | VM targets |
| --- | --- | --- |
| 1–2 | `cargo test --lib sargs`, `cargo test --test mir6502_phase_trace` | Existing `cross_call_homes` SArgs controls |
| 3–4 | Focused `--lib` tests for SArgs, entry inputs, runtime contracts and row addresses, plus `mir6502_parameter_homes` and `mir6502_callee_entry_flags` | `runtime_library_contracts`, `parameter_homes` |
| 5 | `mir6502_phase_trace`, `mir6502_late_cleanup`, `mir6502_call_abi`, `mads_sargs_listing` | `cross_call_homes`, `wide_abi_homes`, `break_policy` |
| 6 | Full affected MIR6502 library and integration suites, both optimization modes and [MADS round trips](../../../../tools/check-mads-listings.sh) | Full affected Atari VM suite including `mr_robot` and `address_generation` |

Follow the [repository checks](../../../../AGENTS.md#required-checks). Batch related
cases and avoid repeating unchanged suites. For new or modified text
instrumentation exercise LF and CRLF through the actual path. Compare
XEX, VM state and ATASCII as exact bytes.
