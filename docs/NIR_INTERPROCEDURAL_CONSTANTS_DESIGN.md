# Scalar constants across calls and routine reachability

**Implemented for modern Atari MIR6502, 2026-12-24.**
[Production verification](benchmarks/6502-interprocedural-constants/README.md#production-verification)
covers the BYTE path on both runtimes. The string path still requires
provider evidence.

When every execution of a load sees the same
typed integer, verified NIR can replace that load and simplify the
branches it controls. The common linker can then remove routines whose
last dependency disappeared. Each decision needs its own proof.

Start with ordinary scalar globals written before a call in modern,
entry-reachable MIR6502 builds. Keep the analysis target independent.
The Atari build supplies the storage guarantees it can establish. Apply
the same rules to cartridge and standalone programs.
The [implementation plan](NIR_INTERPROCEDURAL_CONSTANTS_IMPLEMENTATION_PLAN.md)
defines eight slices and their acceptance checks.

## Why combine the two decisions?

In [Toolkit SORT](../samples/toolkit/modern/SORT.ACT#L173), the selected
entry sets `SortKind` before calling `QuickSort`. The inner loops
repeatedly test that global in `Compare` and `Swap`. `SortDescending`
is a separate choice that can change between calls. The
[audit](benchmarks/6502-interprocedural-constants/README.md) measured
the following changes to copies of verified NIR at `168b3498`.

| Demo | Kind set by the selected entry | XEX bytes saved by folding | Total saved after linking | Sort cycles saved |
|---|---|---:|---:|---:|
| DM1, cartridge / standalone | `SortB` writes 0 | 57 / 69 | 767 / 847 | 2.60% / 2.77% |
| DM2, cartridge / standalone | `SortS` writes 3 | 51 / 61 | 648 / 670 | 2.92% / 2.99% |

Folding accounts for the time savings. Removing unused bodies accounts
for 91–93% of the space savings. Across the [14-source census](benchmarks/6502-interprocedural-constants/census.csv)
only these two demos lost calls. Ten constant parameter candidates
eliminated no branches. Defer parameter specialization, routine cloning,
general dead data removal and bypassing forwarding wrappers.

## Ownership and scope

| Owner | Responsibility |
|---|---|
| SemIR and the [common linker](Action_2027/SELECTIVE_LINKING_IMPLEMENTATION_PLAN.md#ownership) | Resolve source identities and entry obligations. Select the program as today and retain the evidence for that selection. |
| Lowering and the compiler driver | Associate selected source routines with their final NIR IDs. Supply verified entry and storage facts for this compilation. |
| [NIR](NIR_TARGET_SHAPE.md#verified-backend-handoff) | Prove the value at a load, substitute it and simplify the control flow. Return the surviving direct call dependencies by ID. |
| Common linker | Recompute reachability using the changed calls and the original retention obligations. Authorize routine removal. |
| MIR6502 and emission | Select runtime implementations, allocate storage and emit the final verified program. Preserve the existing ABI, placement and physical checks. |

Run once after [ordinary NIR optimization](../src/nir.rs#L80) and before
MIR selection. Require an explicit `EntryReachable` selection, a closed
set of possible entries and the target's storage guarantees. Leave
`RetainAll`, classic compilation, other targets and the existing
`optimize_program` API without link evidence unchanged. No new source
syntax, executable NIR form or command-line switch is needed.

## Proving a value

### Find a candidate

Index the verified program once by `NirStorageId::Global` and `RoutineId`.
Look for an ordinary integer scalar with at least one full-width direct
store, a read in another routine and a use in a conditional branch.
Require all direct stores to supply the same `IntegerConst` with identical
type and bits. A different literal, dynamic store or partial access
disqualifies the object in this first version. Keep every store.

Use [storage facts](../src/nir/analysis/storage.rs) across all routines.
Exclude absolute or aliased backing, aliases into the object, address
exposure in code or data, volatile accesses, machine visibility and
inconsistent widths or types. Check initializers, relocations and
structured effects as well as ordinary loads and stores. An initializer
alone never establishes the value on entry.

This screen only identifies a question. Moving the sole store after
`QuickSort` leaves every count unchanged. The first call can then see a
previous value. The [audit probe](benchmarks/6502-interprocedural-constants/probe.rs)
verifies both versions of this negative control.

### Follow the value through calls and loops

Analyze one global and one candidate constant `C` at a time on the
unchanged program. Use a forward worklist with three states.

| State | Meaning |
|---|---|
| Unreached | No executable path has reached this point yet. |
| Known | Every path seen here establishes `C` and preserves it up to this point. |
| Unknown | At least one path provides no such guarantee. |

At a join ignore unreached inputs. Any unknown input wins. Use one
joined entry and one joined normal return per routine. Do not clone
routines or distinguish callers by argument values.

1. Seed program and top-level execution with Unknown. Seed independently
   callable entries the same way, including escaped routine addresses,
   possible indirect targets, callbacks, machine entries and runtime
   bindings. Reuse the [entry exposure checks](../src/nir/static_arguments.rs#L118).
   Module visibility and the `target-public` calling convention alone
   do not establish an independent entry. If hidden entries cannot be
   bounded, decline the proof.
2. A reached full-width store of `C` establishes Known. A possible
   clobber changes it to Unknown. Record the state **at** each load.
   A later store cannot change a value already loaded into a temporary.
3. At a direct call with a verified native body, join the incoming state
   into the callee. Register the continuation after that call and feed
   it the callee's current normal return state. Revisit all reached
   continuations when that state changes. A callee with no reached
   return yet supplies no continuation. A proven exit has no return
   edge. An unresolved call that might return supplies Unknown.
4. Evaluate a branch only when the existing [typed constant evaluator](../src/nir/optimizer.rs#L867)
   can decide it from a proven load and pure operations. Initially
   support comparisons within the block. Follow both successors on
   uncertainty. If a back edge or another caller weakens Known to
   Unknown, revisit the branch and admit the other successor. Previously
   reached edges stay reached.
5. Wait for convergence, including loop backs and returning calls.
   Require Known at every reached load of this candidate before
   committing any replacement. Leave unreached loads to ordinary
   unreachable-block cleanup. Decline unresolved recursion, unsupported
   control transfers or an incomplete analysis.

Each input can progress only from Unreached to Known to Unknown, or
directly to Unknown. Index callers and successors once. Charge candidate
and edge visits against a deterministic compilation budget. Discard an
unfinished proof on exhaustion. Skip the worklist and the second link
when the screen finds no candidates.
No target emission or placement trial participates in this analysis.

### Which writes preserve the value?

Follow native bodies even when a direct call advertises no writes.
The [current call barrier](../src/nir/storage_optimizer.rs#L351) explains
why those summaries alone cannot preserve a global. Keep that rule for
ordinary local optimization.

* A disjoint typed write preserves the fact. Check the full destination
  extent for indexed stores, copies, aggregate results and explicit
  memory regions. A possible overlap kills it.
* For an ordinary computed store, the Atari driver may establish that
  the candidate has an [unexposed compiler-chosen address](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract).
  This permits writes through ordinary array and pointer values while
  preserving their effects and order. The guarantee concerns this
  specific object's address. It makes no claim that two pointed-to
  buffers are disjoint. A mutable pointer must still have an ordinary
  origin on every reaching definition. An unresolved numeric destination,
  explicit physical overlap or dependence on a future layout kills the
  fact. Never infer this guarantee from `Ordinary` backing alone.
* Treat indirect calls, foreign code and opaque providers as possible
  writers unless a checked contract proves preservation. A callback
  also contributes an independent entry. If asynchronous code can
  change the object between operations, reject the candidate entirely.

### Why DM1 can qualify before DM2

In [DM1](../samples/toolkit/modern/SORT.DM1), `SortB` establishes 0
before every call into `QuickSort`. `AddList` writes the partition list
and `GetFirst` receives addresses of the local bounds. For `BSwap`,
trace the ordinary array `d` through `SortB.data` and the assignment to
`BArray`. Check that the pointer cell cannot be redirected by an
intervening write before relying on a reload. With those facts, the first
kind test in each dispatcher selects the BYTE path. Both directions remain
executable. The string comparator is never reached. Any later loss of the
fact must reopen that path **before** rewriting.

[DM2](../samples/toolkit/modern/SORT.DM2) reaches `SYS.SCompare` inside
the loop. Its opaque NIR effects allow a write to `SortKind` that could
reach the next comparison. **Keep DM2 generic initially.** The
[reviewed provider](MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md#public-sys-implementations)
reads the strings and writes result and scratch bytes. Admitting it later
requires evidence available before folding that the selected provider
preserves the candidate on every return and cannot re-enter the region
unexpectedly. Bind that evidence to the exact interface, signature and
implementation for each runtime. If selection can change later, defer
the optimization. Keep provider recognition and physical addresses out
of NIR. A routine's spelling supplies no evidence.

## Rewriting and linking

### Preserve the original selection evidence

Keep the [selection policy, roots and dependency graph](../src/linker.rs#L315)
for the selected entities in the driver. `LinkSelection.reasons` records
one explanation per node. A routine can be both called and referenced
by an initializer. The linker needs **all** edges, including different
reasons for the same pair of nodes.

During [lowering](../src/nir/lowerer.rs#L493), record a checked map from
source routine `SymbolId` to final NIR `RoutineId`. Account for the
synthetic top-level routine, which can shift the other IDs. Keep this
map and the graph outside executable NIR. Project only typed entry and
object facts into the analysis. Never join by spelling, vector index
or source location. Missing or ambiguous identity invalidates the
optimization for that compilation.

### Change only proven dependencies

1. Collect successful substitutions against one immutable NIR revision.
   Rewrite load results with typed constants in operations, terminators
   and edge arguments. Rebuild temporary definitions, verify, then run
   the existing [scalar and CFG cleanup](../src/nir/optimizer.rs#L44).
   Preserve argument evaluation, stores, signatures, entry metadata and
   surviving IDs. No second round of candidate discovery.
2. Compare the sets of direct `User` caller/callee ID pairs immediately
   before and after the rewrite and cleanup. If a pair disappears, the
   common linker may retire its matching `DirectCall` edge. Even one
   surviving site retains the edge. Preserve unmatched source edges and
   every other [dependency reason](../src/linker.rs#L12). Account for
   all surviving NIR calls, including generated calls. An unexplained
   new target invalidates the proposed reduction.
3. If any edge was retired, rerun [deterministic closure](../src/linker.rs#L107)
   from the original roots with the remaining dependencies. Preserve
   top-level effects, runtime bindings, external declarations, indirect
   and address-taken targets, initializer and machine relocations, entry
   aliases, fallthrough, required prefixes and opaque layout groups.
   Pin any group whose layout or entry requirements cannot be separated.
   Keep all selected storage and statics and every routine they reference.
4. Remove only newly unreachable native bodies. Preserve relative order
   and sparse IDs. Check that every retained reference still resolves,
   including those in data and bindings. Verify the resulting NIR before
   the backend handoff. Runtime selection can then omit an unused
   implementation such as standalone DM1's resident `SCompare`.

A retained routine can legitimately have no direct callers. Conversely,
an unreachable cycle can have several. Closure decides both cases.
Incomplete evidence leaves the original optimized program intact.
Verifier failures remain compiler errors.

The [compiler](../src/compiler/mod.rs#L316) and [inspection CLI](../src/cli.rs#L663)
must use the same linked optimization path for equivalent requests.
Preserve raw SemIR and NIR views. Optimized NIR, MIR, trace, map, listing
and executable output must agree on the selected input to MIR. Report
final retention reasons in the [link plan](../src/compiler/artifacts.rs#L18)
and keep its `RetainAll` comparison independent.

## Acceptance criteria

* **Value proof.** Use a small independent fixture with two agreeing
  callers, a loop and a nested dispatcher. Then bypass or delay the
  store, change one caller, add a second entry, introduce an alias or
  put a possible clobber on the loop back edge. Check that a late loss
  of Known restores both successors. Include an opaque call before a
  fresh defining store and one after it.
* **Link proof.** Cover two call sites to the same target, a surviving
  address reference after the last call disappears, machine and runtime
  roots, a synthetic top-level entry, an unreachable cycle, missing
  evidence and `RetainAll`. Verify IDs, reason chains and unchanged
  raw output.
* **SORT.** On both runtimes DM1 should keep `BAscend`, `BDescend`
  and `BSwap` and lose six comparators and two swaps. Keep direction
  and length dynamic. Exercise both orders and boundary lengths through
  the [entry tests](../tools/vm-runtime-tests/tests/branching_tail_calls.rs#L171). Test the other arms in a mixed-kind
  program that genuinely needs them. DM2 retains its dispatch until
  both provider proofs exist. Then expect `SAscend`, `SDescend` and
  `CSwap`. Use the [fold and prune measurements](benchmarks/6502-interprocedural-constants/images.csv)
  as comparisons, excluding the separate `direct` wrapper trial.
* **Scope and cost.** Compare all 28 images with the feature disabled
  and enabled, explain every change and measure compiler work on TN and
  MrRobot. Require identical traced and ordinary images, LF and CRLF
  listing reconstruction, VM checks and the repository's [shared
  compiler contract checks](../AGENTS.md#shared-compiler-contract-checks).
