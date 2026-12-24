# Implementation plan for scalar constants across calls and routine reachability

Implement the [design](NIR_INTERPROCEDURAL_CONSTANTS_DESIGN.md) in eight
slices. Commit each slice with its focused tests. The first release
should eliminate the unused dispatch in SORT DM1 on cartridge and
standalone. DM2 is a rejection test while `SYS.SCompare` has opaque NIR
effects. Keep length and direction dynamic in both demos.

Use the [audit](benchmarks/6502-interprocedural-constants/README.md) for
comparison. Its probe assumes the answer and names individual routines.
Production decisions must follow typed identities and verified facts.
Leave constant parameters, cloning, wrapper forwarding and dead data
removal outside this change. Exercise the new path through internal
tests until slice 7 enables it for production builds.

## 1. Carry link evidence through lowering

* Have the [common linker](../src/linker.rs#L315) return the effective
  policy, original roots, selection and complete graph for the selected
  entities from the same traversal. Keep all dependency reasons for each
  pair. `LinkSelection.reasons` alone loses alternatives.
* In [lowering](../src/nir/lowerer.rs#L493), record the source routine
  `SymbolId` alongside the assigned `RoutineId`. Finalize the map after
  synthetic top-level insertion and ID adjustments. Identify generated
  entries separately. Validate uniqueness, coverage and entry identity.
* Keep this evidence in the compilation that owns it. Introduce a shared
  preparation path for the [compiler](../src/compiler/mod.rs#L316) and
  [inspection CLI](../src/cli.rs#L663) that can return ordinary optimized
  NIR and its selection. Keep `nir::optimize_program` and the raw views
  unchanged. No optimization yet.

**Check** a synthetic top-level routine, imported names, a call and a
relocation to the same target, missing or duplicate mappings and both
link policies. Compare the existing CLI link plan, raw and optimized
snapshots and SORT images with the starting revision. Save the compiler
revision, source hashes and build settings for the comparison in slice 8.

## 2. Identify candidates and possible entries

Build a read-only index over verified, ordinarily optimized NIR. Reuse
[storage analysis](../src/nir/analysis/storage.rs), [use-def information](../src/nir/analysis/use_def.rs)
and the [static argument exposure checks](../src/nir/static_arguments.rs#L118).
Index direct calls and their continuations once. Pass only typed NIR
facts into the analysis. Keep linker policy and target details in the driver.

Require an ordinary global integer, at least one full-width store, the
same typed literal at every direct store, a cross-routine read and a
branch using a loaded value. Reject volatile or mismatched access,
aliasing, absolute backing, exposed addresses, machine visibility and
possible asynchronous modification. Record independent entries from
routine addresses, data, callbacks, machine references, indirect targets
and runtime bindings. Decline an unbounded set of hidden entries.

**Check** qualifying BYTE and CARD cases plus different bits or types,
partial writes, an initializer alone, an address in data and an indirect
entry. Both SORT demos should pass the initial screen. Moving the store
after the call must also pass this screen, so slice 3 tests the actual
proof. With no candidate, skip the solver, rewrite and second closure.

## 3. Prove the value at every reached load

Implement the [three-state worklist](NIR_INTERPROCEDURAL_CONSTANTS_DESIGN.md#follow-the-value-through-calls-and-loops)
for one object and constant at a time. Seed the program, top-level code
and independent entries with Unknown. All other inputs start Unreached.
Ignore Unreached inputs at joins. Unknown wins over Known. A reached
defining store establishes Known. Record the state at each load.

Initially preserve Known only through proven disjoint writes. Treat
unresolved pointer writes, foreign code, indirect calls and opaque
returning calls as clobbers. Leave the
[ordinary call barrier](../src/nir/storage_optimizer.rs#L351) unchanged.

* Analyze direct native bodies. Join all reached inputs at each callee
  and normal exits at its return. Register each continuation, feed it
  the current return state and revisit it when that state weakens. A
  pending return contributes no path. A proven exit never falls through.
* Reuse the [typed evaluator](../src/nir/optimizer.rs#L867) for pure
  comparisons within a block. Visit both successors on uncertainty.
  Reopen a previously excluded arm when a later caller or loop back edge
  weakens the fact. Keep the original CFG intact throughout analysis.
* Accept only after convergence with at least one reached load and Known
  at every reached load. Decline unsupported flow or unresolved recursion.
  Count candidates, operations and edge visits against a deterministic
  per-compilation budget. Discard incomplete proofs on exhaustion.

**Check** a neutral nested dispatcher with two callers and a loop. Vary
caller order, bypass or delay the store, add an independent entry and
put an opaque call before versus after the store. Include a late clobber
that reopens an arm, a non-returning branch, an already-computed return
when another caller arrives and a forced budget exhaustion. Require
identical decisions across worklist orders when the budget suffices.

## 4. Fold verified loads and report changed calls

Collect successful load sites by routine, block, operation and temporary
against one immutable revision. Apply them together to a copy. Reuse the
[operand rewriters](../src/nir/optimizer.rs#L1056) for operations,
terminators and edge arguments. Rebuild temporary definitions, verify,
run existing scalar and branch cleanup and verify again. Preserve stores,
argument evaluation, signatures, entry metadata and surviving identities.
Do not run a second candidate search.

Compare direct `User` caller/callee pairs before and after cleanup.
Report a lost pair only when its final site disappears. Keep every
routine in this slice. No accepted proof should require a MIR trial.

**Check** the neutral fixture before and after folding, including
an edge argument, two calls to one target with one surviving, a load
followed by a store and an unreachable arm containing effects. Verify
that rejected candidates leave the program unchanged and invalid NIR
still produces verifier diagnostics.

## 5. Recompute routine reachability in the linker

Translate lost pairs through the checked identity map. Remove only
matching `DirectCall` dependencies. Preserve all other reasons and
unmatched edges. Account for surviving and generated calls. Reuse
[deterministic closure](../src/linker.rs#L107) only when an edge changes.
Keep the original roots and protect runtime bindings, external
declarations, address references, retained data and statics, indirect
targets, machine dependencies and indivisible layout groups.

Filter only newly unreachable native bodies, retaining order and sparse
IDs. Validate all references, including data and bindings, and verify
the final program. Return the final selection with the optimized NIR.
On incomplete evidence or an unexplained target, keep the original
optimized program and selection together. Propagate verifier errors.

**Check** an unreachable cycle, a live callback, an initializer retaining
a formerly called routine, a required prefix or fallthrough, a generated
entry, missing evidence and `RetainAll`. Exercise sparse IDs through
MIR6502 generation. Confirm the neutral fixture loses only the intended
bodies and each surviving reason chain reaches a root.

## 6. Prove preservation across ordinary pointer writes

Supply the Atari [unexposed-object guarantee](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
for each eligible object. Check complete write extents and explicit
regions. Trace ordinary bases through addresses, direct actuals and
pointer cells whose reaching definitions all qualify. Recheck a mutable
cell after an intervening write. Preserve pointee operations in order.
Unresolved numeric bases, aliases, redirected cells and overlap requiring
future layout remain barriers. Never assume that two buffers are disjoint
because the candidate global has an unexposed address.

**Check** ordinary and numeric bases, a pointer changed by an earlier
write and a conflicting definition at a join in small independent tests.
Exercise the three DM1 paths through `List` indexing, pointer arguments
to `GetFirst` and the array passed through `SortB` to `BSwap`. Prove the
BYTE path without visiting the infeasible string call. In DM2 a reached
`SCompare` must weaken the value on return and reopen dispatch. Compare
DM1 with the audit's `fold` and `prune` controls separately.

## 7. Enable the linked path for modern MIR6502

Move the [word-arm checks](../tools/vm-runtime-tests/tests/branching_tail_calls.rs#L249)
to a mixed-kind fixture that calls the CARD and INT entries. Preserve
signed and unsigned coverage in both directions. Test the demos through
their public sort entries without forcing removed arms into DM1.

Enable the combined path once for modern Atari MIR6502 with explicit
`EntryReachable` evidence. Use the same result for optimized NIR and
statistics, MIR inspection, trace and normal emission. Feed the final
selection to the [link report](../src/compiler/artifacts.rs#L18).
Preserve classic and other targets, independent `RetainAll` builds and
calls without link evidence. Document the boundary in the
[NIR contract](NIR_TARGET_SHAPE.md). Add no public switch.

**Check** the [CLI link-plan tests](../tests/actionc_cli.rs#L1569),
[NIR inspection](../tests/nir_cli.rs) and [trace tests](../tests/mir6502_phase_trace.rs).
Confirm DM1 loses eight dispatch call sites, six comparators and two
swap routines. Keep `BAscend`, `BDescend` and `BSwap`. Standalone DM1 should
stop linking the resident `SCompare` body. Keep DM2 and mixed-kind
dispatch intact.

## 8. Qualify production output

* Run [placement trials](../tools/vm-runtime-tests/tests/placement_trials.rs)
  and [boundary tests](../tools/vm-runtime-tests/tests/branching_tail_calls.rs#L171)
  on both runtimes. Supply the measured images and entry addresses and
  explicitly run the ignored cases. Check the full random DM1 demo,
  both directions, boundary lengths, duplicates, stack and guards.
  Run the mixed-kind fixture on both runtimes as well.
* Build the [28 images](benchmarks/6502-caller-aware-captures/matrix.csv)
  with identical sources, origins and settings, comparing ordinary
  entry-reachable optimization against the new path. Use the starting
  revision or a test-only bypass as the control. `RetainAll` changes the
  initial selection and serves a different test. Explain every delta.
  Compare work counts and repeated release timings on TN and MrRobot.
  Check that programs without candidates perform no additional cleanup,
  closure, placement trials or emissions.
* Check traced and ordinary binaries for equality. Reassemble LF and
  CRLF listings with MADS. Exercise both newline forms through any
  changed host-text fixture reader. Keep binary and ATASCII checks exact.
  Run the affected MIR6502 suite and shared consumers, including the
  [required NIR checks](../AGENTS.md#shared-compiler-contract-checks)
  before submission.

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
```

Compare against the [audit controls](benchmarks/6502-interprocedural-constants/images.csv)
at `$3000`. Explain differences from these measurements using the
surviving call graph and final layout. DM1 timing sums both orders.
DM2 timing covers one ascending sort of 40 counted strings.

| Image | Control | XEX bytes | Timed cycles |
|---|---|---:|---:|
| DM1 cartridge | `prune` | 3,022 | 2,784,795 |
| DM1 standalone | `prune` | 3,739 | 2,841,939 |
| DM2 cartridge | `base` | 2,139 | 198,341 |
| DM2 standalone | `base` | 2,560 | 200,375 |

Record production hashes, clocks, work counts and remaining limitations
alongside the audit. Keep the `direct` wrapper trial separate. Revisit
DM2 only when both providers can supply the [preservation evidence](NIR_INTERPROCEDURAL_CONSTANTS_DESIGN.md#why-dm1-can-qualify-before-dm2)
before folding.

## Completed slices

1. `a998db51` carries the graph, roots and routine origins through
   shared compiler and inspection preparation.
2. `a52b8188` indexes eligible globals, branches and independent entries.
3. `f820c0ce` proves reaching values through calls, returns and loops.
4. `a62dad9b` rewrites verified loads and reports changes to call pairs.
5. `396b149a` recomputes reachability and verifies the surviving program.
6. `20660bd5` follows ordinary addresses through arguments and pointer cells.
7. `017ede8e` enables the linked path and exercises the public SORT entries.
8. [Production verification](benchmarks/6502-interprocedural-constants/README.md#production-verification)
   confirms the DM1 gains and unchanged DM2 behavior on both runtimes.
