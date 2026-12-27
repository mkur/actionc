# MIR6502 implementation plan for private homes across indexed writes

**Completed 2026-12-20.** The [qualification](../../../benchmarks/6502-private-home-writes/README.md)
compares `9cf3cc3e` with `ab7ab9b9`. Both runtimes gained the focused
placements. All eight application images stayed identical. The audit
below describes the starting point.

Implement the [private-home amendment](../../../MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#ordinary-pointer-writes-across-calls)
in four slices. Commit each slice with its focused tests. The first useful
result is a live caller local in zero page across an ordinary array store
whose index has no useful upper bound. The value must survive the call and
the store must reach exactly the intended byte.

## Baseline and scope

Start from `56165023` or record the revision and local inputs actually used.
Collect before and after results with the same compiler options, origins,
samples and runtimes. The [admission audit](../../../benchmarks/6502-zp-admission/README.md)
provides the release driver and reference traces. Its comparison script
requires identical artifacts, so use it only for changes expected to preserve
output. Compare intentional placement changes by object, image and execution.

| Case | Baseline evidence | Decision to measure |
| --- | --- | --- |
| [Toolkit SORT DM1](../../../../samples/toolkit/modern/SORT.DM1), `$3000` | Six words in `Partition` rejected twice across `Swap`. Other retained conflicts leave `$E7–$EF` on both runtimes. | Can each store be classified and can a complete candidate survive? Count six objects once. |
| [Toolkit SORT DM2](../../../../samples/toolkit/modern/SORT.DM2), `$3000` | The [earlier qualification](MIR6502_CROSS_CALL_POINTER_WRITES_IMPLEMENTATION_PLAN.md#toolkit-sort-qualification) also lacked the reaching pointer values. | Collect a fresh baseline for the string path and both word stores. |
| [TN](../../../../samples/tn/modern/TN.ACT), `$2C00` | All 24 pool bytes already excluded for each of eight `Copy` scalars. | Preserve independent conflicts and the distinct `Bget` destination and `Bput` return failures. |
| [KALSCOPE](../../../../samples/toolkit/modern/KALSCOPE.DEM), `$5000` | The default formatter occupies the entire SArgs pool across the relevant calls. | Keep `GetParam`'s six-byte capture frame protected. |

Use verified MIR6502 identities, the existing source-home analysis and the
existing combined proposal. Keep the ABI, runtime and assembly contracts,
source ownership, persistence, slot selection, spill eligibility and cost
policy unchanged. No new language assumptions, whole-program pointer pass,
placement retries or sample-specific rules are required.

## Audit of the current decision

- [Within a routine](../../../../src/mir6502/parameter_homes/lifetimes.rs), ordinary
  pointee effects can coexist with private homes. Across calls,
  [known callee analysis](../../../../src/mir6502/analysis/known_callees.rs) can
  turn one failed destination proof into an unknown return footprint.
  Classify the access before that information is lost. Never turn an
  existing `Unknown` into a preservation guarantee.
- [Named arrays](../../../../src/mir6502/analysis/known_callees/native_writes.rs)
  use `FormalWrite.indexed_global` to project an incoming index and check
  the maximum byte against the image. [Mutable pointer cells](../../../../src/mir6502/analysis/known_callees/native_writes/indexed_cells.rs)
  use `IndexedWrites::project`, which asks for an index range before
  classifying both base bytes. These are separate reasons to lose precision.
- Use `MirKnownMemoryWrites::Pointee` to retain physical writes, numeric
  ranges, pending arguments and opaque preservation limits alongside an
  ordinary effect. The `ordinary` flag alone proves no destination safe.
  Only `preserves_private_fixed_byte` can apply the address-control exception.
  Keep general memory, fixed-byte preservation, definite definitions,
  rewriting and call ordering conservative.
- Check both `summarize_routine_writes` and `IndexedInvocation::body`.
  The former merges the result of `IndexedWrites::record` directly. The
  latter also calls `record_physical_writes`. Make sure each path accounts
  for all address preparation and store effects, including virtual slots
  resolved in the callee's frame. Compare their physical conflicts on the
  same resolved input before widening eligibility.

## Slice 1 — Admit a named array store with a runtime index

Use one native byte store to an ordinary image array. Exercise the same
operation in the caller, a direct callee and an acyclic wrapper. Keep a
private word live across it and disable inlining in the call controls.

1. Reuse [paged-Y setup and retained setup](../../../../src/mir6502/analysis/known_callees/native_writes/paged_index.rs)
   to prove the ordinary global identity, selected pointer pair and Y.
   Preserve the image-origin, fixed-backing, alias and intervening-write
   checks. Distinguish an ordinary subscript from explicit physical address
   arithmetic. Missing evidence leaves the existing conservative result.
2. In `native_writes::store`, record the ordinary effect and all physical
   writes without requiring the index to be an incoming ABI word or
   propagating a maximum solely for private residence. Keep stronger bounds
   wherever an actual address, subsequent use or other consumer needs them.
   Leave true pointer arguments, reviewed buffers and excluded bases intact.
3. If no independent consumer needs them, remove `indexed_global`,
   `has_indexed_formal_writes`, the index-only projection and its branch
   in selected-site matching together. Check all constructors and consumers.
   Keep `argument_upper_bound_with`
   for numeric pointer-cell ranges and keep the actual argument matching
   used for those calls. Avoid adding a second admission path.

**Acceptance.** Demonstrate a newly selected, profitable word home and
execute a valid runtime subscript with sentinels. An absolute or aliased
base, an explicit wrapped address, an overwritten pair or an unsupported
preparation must retain its physical checks. Confirm the same ordinary
write still invalidates general memory facts and cannot preserve arbitrary
fixed bytes.

Split the assertions in [the paged store regression](../../../../tests/mir6502_cross_call_homes.rs#L11).
It currently uses one expectation for private residence and address reuse
across `Plot`. Keep the original guard, changed argument, changed callee
index and extent controls for the proofs they exercise. A changed index
must still invalidate stale address reuse. Assert any intentional home change
separately, with an independent physical overlap control. Use valid indices
for VM oracles.

## Slice 2 — Preserve an ordinary base through a mutable cell and wrappers

Start with one indexed byte store through a cell assigned the address of an
ordinary array. Call the writer twice through the same wrapper with different
base origins. The routine in isolation may still have unknown writes. Keep
the existing checks on dependent reloads and multi-byte stores until their
controls pass in slice 3.

1. In `IndexedWrites::project` separate recognition of the preparation and
   coherent base from the optional range calculation. Preserve exact and
   bounded spans when available. For a runtime index, accept an ordinary
   origin only with positive evidence for both lanes of the same object.
   A named cell, an unresolved input or a failed range calculation supplies
   no such evidence. Route fixed globals and their aliases through the
   numeric path even if the pointer cell itself is ordinary.
2. Reuse [IndexedInvocation](../../../../src/mir6502/analysis/known_callees/native_writes/indexed_cells/calls.rs)
   and the existing lane and argument lookup. Resolve an input at its actual
   site and keep caller-specific results local to that invocation. Preserve
   all reachable alternatives. If one may supply a physical address, include
   its full possible range or decline. Keep ambiguity, cycles and missing
   calls conservative. Preserve the existing solver's descendant dependencies.
3. Keep the ordinary effect separate from a proven `Span`. An unbounded
   ordinary store must still invalidate a later lookup that depends on a
   potentially changed byte. Never fabricate a zero-length span or reuse
   the private-local exception to prove a pointer cell or scratch pair
   unchanged. Keep [numeric observations](../../../../src/mir6502/analysis/known_callees/native_writes/observations.rs)
   independent, including reads and other paths after an unresolved store.

**Acceptance.** Extend the [native write tests](../../../../src/mir6502/analysis/known_callees/native_writes/tests.rs#L109).
An ordinary array with an unbounded index can preserve a private byte.
A fixed `$E0` base with index three excludes `$E3`, a guarded index retains
its range, and an unconstrained numeric destination cannot silently pass.
Cover mixed lanes, a branch selecting a numeric base, two distinct call
sites and the same calls in reversed order. Preserve existing exact results,
including the constant-index ordinary array. Compare scheduled and full
[summary solves](../../../../src/mir6502/analysis/known_callees/contract_tests.rs#L131)
after changing a descendant.

## Slice 3 — Check repeated stores and verify complete placements

Extend the one-store case to byte swaps and scaled word stores. Use the
existing address preparation and `Span::may_change` checks. Distinguish a
second use of a still-valid prepared pair from a reload of a mutable cell.
Resolve the reload afresh if either lane, the index or a carrier can change.
Check both writes of a word, including possible redirection of the high
byte by the low byte. Preserve stack, bank-control and address-wrap guards.
If the evidence fails, retain the rejection and identify the failed
obligation in the existing call trace.

Use the same [home_writes_at](../../../../src/mir6502/parameter_homes/calls.rs)
query in [discovery](../../../../src/mir6502/parameter_homes/cross_call.rs),
[expanded conflicts](../../../../src/mir6502/parameter_homes/cross_call/expanded.rs)
and [verification](../../../../src/mir6502/parameter_homes/lifetimes.rs). Each body
has its own sites and liveness. Retain the unique selected-call match where
staged arguments matter. Check implicit inputs, outgoing lanes, return
slots, temporary scratch writes and the planned homes of descendants.
Review [spill hazards](../../../../src/mir6502/parameter_homes/spills/hazards.rs)
as another consumer of the same query. Exercise manual bindings as well as
automatic proposals.

**Acceptance.** Extend [home admission VM coverage](../../../../tools/vm-runtime-tests/tests/home_admission/indexed.rs)
on both runtimes. Pair a safe repeat with the existing `$0700` pointer that
retargets its second write to `$0721`. Include a high-byte-only overlap,
wrap through `$FFFF`, an exposed sibling, a known scratch write after an
ordinary store and an opaque descendant. Check that [layout replay](../../../../src/mir6502/parameter_homes/physical.rs)
still protects a numeric read of the original inline address. Verify a
rejected or unprofitable proposal restores the complete prior artifact.
Traced and untraced compilation must agree.

## Slice 4 — Qualify the result and record remaining blockers

Rebuild the baseline cases on ActionCart and standalone. Use optimized
policy D and the [release driver](../../../benchmarks/6502-zp-admission/README.md#reproduction).
Add DM2 to the measurement harness separately. The existing
[full-image VM test](../../../../tools/vm-runtime-tests/tests/placement_trials.rs)
covers DM1 only. Use the source and map for each build to exercise `SortB`
on 500 deterministic bytes in both directions and `SortS` on 40 counted
strings. Compare every result with a host sort, verify stack balance and
check buffer sentinels. Measure cycles inside the sort calls.

For each of the five `Partition` calls, follow `Swap` through all feasible
`BSwap`, `CSwap` and `ISwap` branches. Report where the base first becomes
unknown, whether a reload loses its proof, and any independent byte
conflicts. Distinguish those failures from later layout or cost rejections.
Require a current `SortKind` fact at the invocation to exclude a branch.
The current [origin lookup](../../../../src/mir6502/analysis/known_callees/native_writes.rs)
can stop at intervening calls or multiple predecessors. If that still
blocks SORT, document the smallest missing fact. Keep general dataflow
extensions and changes to runtime contracts outside this plan.

Publish the comparison beside the admission audit. Include the revision,
inputs, per-object homes and reasons, whole XEX sizes, sort cycles and
placement trial counts. Keep strict whole-image improvement and exact
rollback. Require at least one demonstrated new safe placement in a
focused program and executed negative controls. Report actual application
results even if all six SORT words remain inline. Update the design status
and link the qualification when the checks pass.

## Validation by slice

Use filtered tests while developing. Each change to admission must ship
with its positive case, a rejection control and a VM check in that slice.
Run affected targets once across the slices and repeat only when their
inputs or implementation change.

| Slice | Focused checks |
| --- | --- |
| 1 | Known-callee and parameter-home library tests, `mir6502_cross_call_homes`, `mir6502_bounded_call_pointer_retention`, VM `home_admission` and `bounded_call_pointer_retention` |
| 2 | Native write and solver tests, `mir6502_call_abi`, `mir6502_parameter_pointers`, VM `cross_call_homes` and `parameter_pointer_homes` |
| 3 | Parameter-home and spill tests, `mir6502_parameter_homes`, `mir6502_phase_trace`, VM `home_admission`, `home_value_invalidation` and `tn_dispatch` |
| 4 | Release measurements, SORT runtime fixture and measured images, relevant relocation checks and final MIR6502 qualification under [repository rules](../../../../AGENTS.md#backend-test-scope) |

Representative commands from the repository root follow. Set
`ACTIONC_PLACEMENT_IMAGES` to the candidate driver's `D` directory for the
last check. The relocation checks use MADS on `PATH` or `ACTIONC_MADS`.

```sh
cargo test --locked --lib -- mir6502::analysis::known_callees:: mir6502::parameter_homes::
cargo test --locked --test mir6502_cross_call_homes --test mir6502_bounded_call_pointer_retention
cargo test --locked --test mir6502_cross_call_homes --test mir6502_bounded_call_pointer_retention -- --ignored crlf
vm=tools/vm-runtime-tests/Cargo.toml
cargo test --locked --manifest-path "$vm" --test home_admission --test cross_call_homes
cargo test --locked --manifest-path "$vm" --lib -- sort_executes_through_the_vm_library
cargo test --locked --release --manifest-path "$vm" --test placement_trials -- --ignored --nocapture
```

For newline-sensitive fixture edits, normalize host text and exercise both
LF and CRLF through the actual instrumentation path. Preserve binary and
ATASCII bytes exactly.
