# Procedure compilation for MIR6502

31 December 2026 · Modern Atari 6502 · Standalone
· [Callee-first implementation plan](MIR6502_CALLEE_FIRST_COMPILATION_IMPLEMENTATION_PLAN.md)
· [Previous decision-order experiment](MIR6502_DECISION_ORDER_IMPLEMENTATION_PLAN.md#outcome-of-slice-12)
· [Current allocator](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#decision-for-standalone-mir6502)
· [Compile-time audit](benchmarks/6502-standalone-profile/README.md)
· [Inline investigation](benchmarks/6502-leaf-eligibility/README.md)

**Plan calls for the whole program. Compile callees before callers.**
Scan once for zero-page (ZP) bytes the program already owns. For each
routine, choose its private homes, lower it once and publish what its
instructions actually use. A caller can then choose where to keep a
value across a call. Final addresses and branch distances can wait.

## Current boundary and default

**Standalone MIR6502 uses callee-first compilation for eligible `-O2`
requests**, including an omitted optimization goal. The
[eligibility check](../src/mir6502/parameter_homes/initial.rs) requires the
standard optimized configuration and at least one parameter, local or call.
Other requests keep their previous selection policy. The public options,
Action! ABI, SemIR and verified NIR are unchanged.

The [matched release comparison](benchmarks/6502-standalone-release/README.md)
qualified the balanced preset. The compiler plans calls before allocating
storage. It lowers each retained routine once and publishes its effects
before assigning the caller's homes. It uses the typed ABI to
[place complete SArgs frames](benchmarks/6502-sargs-placement/README.md)
and [branch operands](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#branch-conditions)
to identify comparisons that can use flags directly. Final verification
checks installed bindings independently of the published facts. A failed
placement restarts from verified NIR without the scheduled decisions.

For a three- or four-byte direct Action! frame that still uses ordinary
parameter storage, [check for unused arguments](../src/mir6502/parameter_homes/unused.rs)
after choosing live homes and before building the prologue. A private cell
with no uses can become `ParamAbiOnly`. Its width still counts when locating
later arguments. Keep the capture if the address escapes, the inventory is
incomplete or an explicit access or fixed declaration might overlap the
inline storage region. This decision uses the existing program scan and
requires no trial image. [Lipsum measurements](benchmarks/6502-lipsum-capture/README.md)

The build-time setting `ACTIONC_MIR6502_SELECTION=pool` selects the
[previous allocator](MIR6502_ZERO_PAGE_ALLOCATION_IMPLEMENTATION_PLAN.md)
for comparison. It [prices inline groups](../src/mir6502/materialize/inlining.rs#L931-L983)
on a materialized program and [rechecks them](../src/mir6502/materialize/inlining_replay.rs)
when binding homes. The private `order` setting keeps early call decisions
without scheduling callees first. Explicit `callee-first` also enables
[scheduled size selection](#standalone-size-selection). The regular
`-Os` and `-O3` presets retain the established search.

One final encoding can hide repeated work. In the [standalone audit](benchmarks/6502-standalone-profile/README.md),
four core trials in Mr. Robot spent 12.7 ms lowering procedures and
259.6 ms on subsequent work across 404 routine visits. The
[earlier rejection plan](MIR6502_EARLY_TRIAL_REJECTION_IMPLEMENTATION_PLAN.md)
aimed to make the search cheaper while preserving its decisions. The
[decision-order experiment](MIR6502_DECISION_ORDER_IMPLEMENTATION_PLAN.md)
changed the policy itself, starting with inline timing during placement.

The [original procedure study](benchmarks/6502-procedure-compilation/README.md)
kept the established search (B) over Strict and Estimated. Those results
and the [original implementation plan](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md)
describe earlier experiments. Use the current standalone release as the
control for this revision.

The [procedure compiler](../src/mir6502/materialize/procedure.rs) can
reuse a lowered routine when its complete local inputs match. The
[regional linker](../src/mir6502/emit/plan/linked/regional.rs) can
share selected blocks and relink changes. These are separate guarantees.
A matching lowered body alone cannot authorize reuse of a call proof,
an incoming register value or a physical address.

The [interface](../src/mir6502/selection/interface.rs) and
[dependency](../src/mir6502/selection/dependencies.rs) tables observe
changes. Observation alone cannot authorize skipping a safety check.
The order below is a design target. Production still runs the existing
checks, including placement replay.

[Incremental callee analysis](#incremental-callee-analysis-across-trials)
is enabled within Strict and Estimated. The
[matched releases](benchmarks/6502-incremental-callee-analysis/README.md) preserved
selection, proofs, output and runtime observations. At `-O2`, TN took
7.2–8.5% less time and full Mr. Robot took 3.1–5.1% less time than the
same policies with fresh analysis. The
[implementation plan](MIR6502_INCREMENTAL_CALLEE_ANALYSIS_IMPLEMENTATION_PLAN.md#implementation-status)
records coverage for those policies.

[Persistent analysis](MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_DESIGN.md#qualified-scope)
extends this boundary to historical rewrite inputs in Strict and
Estimated. Each validator still checks current physical observations.
The [standalone study](benchmarks/6502-persistent-procedure-analysis/README.md)
also evaluates source homes, lowerings and operand rebinding. Those
experiments remain disabled.

## What the experiment exposed

### Where the early allocator lost information

The [standalone comparison](benchmarks/6502-decision-order/README.md#standalone-qualification)
isolates the cost of choosing every home before lowering any procedure.
The intermediate build kept the structural changes and matched all
sampled release cycle counts. The complete `order` build saved host
time but lost placements and slowed several workloads.

| Standalone `-O2` | TN | Full Mr. Robot |
|---|---:|---:|
| Paired compile time saving, release → `order` | 27.4% | 34.1% |
| XEX bytes, release → structural → `order` | 9,193 → 9,193 → 9,590 | 25,200 → 25,203 → 25,489 |
| Unbounded normal-return dependencies, release → `order` | 1 → 48 | 3 → 27 |
| Extra entry-register rejections, release → `order` | 0 → 17 | 0 → 6 |
| Routines with proposed homes, release → `order` | 31 → 23 | 34 → 29 |

The [cross-call allocator](../src/mir6502/parameter_homes/cross_call.rs#L186-L216)
already visits callees first. In the [early experiment](../src/mir6502/parameter_homes/initial/ordered.rs#L83-L99)
both inputs to that walk still contain typed operations. A temporary
could become a register, ordinary spill or ZP write. The
[write analysis](../src/mir6502/analysis/known_callees.rs#L1178-L1192)
correctly leaves that footprint unknown. The missing step is to finish
the callee before its caller asks for the footprint. A proposal count
alone cannot tell us how many bytes or cycles this will recover.

### Why a whole-program trial is expensive

In the [earlier placement-first experiment](benchmarks/6502-whole-program-planning/README.md),
the [bounded driver](../src/mir6502/selection.rs) materializes a reference
and freezes its layout before trying inline groups. The
[regional evaluator](../src/mir6502/selection/region.rs) closes a change
over callees from both versions, reproduces the old expansion, expands
the replacement and checks whole-program facts. Even a successful
[regional relink](../src/mir6502/emit/plan/linked/regional.rs) walks the
program to reconstruct ranges and physical observations.

| Standalone `-O2`, placement first | Full Mr. Robot | TN |
|---|---:|---:|
| Complete layout solves, B → experiment | 44 → 2 | 24 → 2 |
| Regional relinks | 11 | 12 |
| Operations in reselected blocks | 25,355 | 4,917 |
| Regional pre-home groups successfully measured | 0 | 0 |
| Host seconds, B → experiment | 6.628 → 2.989 | 1.901 → 1.581 |
| XEX bytes, B → experiment | 25,170 → 25,218 | 9,182 → 9,308 |

The [work counters](benchmarks/6502-whole-program-planning/visits.csv)
show real late wins. They also show that all substantial inputs needed
the second build. The [candidate records](benchmarks/6502-whole-program-planning/estimates.csv)
lack comparable path costs across families. Reordering candidates can
change which optimization survives while leaving the conflict intact.

## Order of decisions

Each stage consumes the preceding stage's choices. Safety and resource
requirements travel forward with the transformed MIR. Earlier cost
estimates remain available for diagnostics and offline comparison only.

| Stage | Decision | Output |
|---|---|---|
| 1. Construct and verify MIR6502 | Identify calls, effects, exposed storage and machine boundaries from optimized NIR | Typed routines and conservative facts |
| 2. Inline and simplify | Choose legal call groups, captures and structural rewrites with local estimates | Transformed MIR with updated edges, effects, lifetimes and helper demand |
| 3. Prepare the program | Scan explicit uses, reserve shared resources and order the remaining calls | Immutable pool, caller constraints and callee-first schedule |
| 4. Compile one procedure at a time | Assign homes using compiled callees, lower, place spills, optimize locally and verify | One retained body and a checked interface for its callers |
| 5. Lay out, verify and emit | Resolve addresses, relax branches, verify physical accesses and write the selected image | Bytes, maps, listings and diagnostics |

For an acyclic call, finish stage 4 for the callee before starting it
for the caller. The driver retains the compiled bodies for stage 5.
The call graph determines the schedule. The linker still controls
where each routine appears in the image.

### Keep planning separate from compilation

[Mad Pascal separates call discovery from optimized output](https://github.com/tebe6502/Mad-Pascal/blob/d66f569a36cf0bc32d10c14405ba2f47c6d852f0/src/Compiler.pas#L20755-L20809).
Give the actionc planner a narrow interface over verified MIR, the call
graph, summaries and resource queries. It returns decisions and pending
obligations. Only the request driver can start complete materialization,
form selection, layout or encoding. The planner has no access to those
entry points, a prepared executable or the writer.

Use local target costs or bounds for a proposed transformation. Do not
materialize, link or encode competing programs to choose an early edit.
If the planner lacks the facts to admit an optional edit, retain the
ordinary operation and proceed to the next group.

### Plan calls before assigning homes

Borrow [Oscar64's order of decisions](MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md#what-to-borrow-from-oscar64).
Visit [call graph](../src/mir6502/selection/graph.rs) components from
callees to callers. Preserve actionc's inline preferences, eligibility,
recursion exclusions and growth limits. Give every candidate a stable
owner, body revision and typed site. Visit a group once in deterministic
order.

When an inline group enters the plan, replace the call edges at its
actual sites, incorporate the copied calls and effects, update argument
lifetimes and revise helper and body use counts. Keep an address-taken,
exported or otherwise reachable body even after its last direct call
disappears. Charge a removed helper or body once, only on actual removal.
Keep the [copy and scalar capture conflict](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#a-conflict-between-copy-forwarding-and-scalar-captures)
explicit. A proposed edit cannot erase the evidence for an earlier one.

Follow [Oscar64's caller updates](https://github.com/drmortalwombat/oscar64/blob/f7bd3d5fccb34a0303fc542d67bb71c17069d1d8/oscar64/GlobalAnalyzer.cpp#L243-L281)
and [GCC's summary updates after inlining](https://codebrowser.dev/gcc/gcc/ipa-fnsummary.cc.html#47).
The caller now owns the copied operations. Recompute its effects with
the actual arguments and bindings. Retain the dependency on the copied
body even when the last direct edge disappears.

### Prepare the shared pool and call graph

After inlining, refresh call sites, reachable routines and the values
live across each call. Build the [shared pool](../src/mir6502/parameter_homes/zero_page.rs)
once from the selected program. Apply the [existing exclusions](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#decision-for-standalone-mir6502)
for declarations, numeric accesses, machine operands, persistent storage
and target reservations. Account for ABI, runtime, callback and
interrupt constraints. An unresolved observation still excludes any
choice requiring complete coverage. An uncompiled caller's explicit
use already counts here.

For local spills, the scheduled allocator records which routines make
[canonical Atari floating-point calls](../src/mir6502/ir.rs#L1521-L1524).
Each such routine reserves the entire `$D4–$FF` workspace, including
between calls. Other routines can use otherwise free bytes in `$E0–$EF`
under the usual spill lifetime rules. The scan records explicit accesses
independently, even when they overlap the workspace. Named homes and
cross-call spill placement retain the program-wide exclusion. The
[final check](../src/mir6502/parameter_homes/physical.rs#L172-L211)
accounts for floating-point calls in both the retained and emitted bodies.

Collect each routine's mandatory scratch requirements and any constraints
shared with callers, including fixed argument lanes. Leave private homes
and spill locations open. The planner needs enough information to provide
a legal lowering for each operation. It can leave the exact temporary
writes to the routine compiler.

### Compile callees before callers

[Oscar64 compiles direct callees before mapping the caller's temporaries](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/Compiler.cpp#L519-L549).
Its native backend [collects writes from instructions and calls](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/NativeCodeGenerator.cpp#L17663-L17746)
and [publishes a ZP set and register guarantees](https://github.com/drmortalwombat/oscar64/blob/1d611cde20db904e99dd821cec145096e6696eba/oscar64/NativeCodeGenerator.cpp#L74597-L74614).
Use that order with actionc's own calling convention and memory rules.

The request driver visits the [call graph components](../src/mir6502/selection/graph.rs)
in deterministic callee-first order. Compile a shared callee once, even
when several callers use it. For each ordinary acyclic routine, the
driver performs the following work.

1. **Choose named homes.** Start with a fresh copy of the shared pool.
   Reserve mandatory scratch, including contiguous pointer pairs. At
   each call combine the caller's argument setup, the callee's published
   effects and the actual arguments. Exclude conflicting bytes for the
   relevant lifetimes. Give eligible parameters and locals the lowest
   suitable free bytes. Keep ordinary storage if a value cannot fit.
2. **Lower once.** Give the [procedure compiler](../src/mir6502/materialize/procedure.rs)
   those bindings. Select entry captures, operations, calls, helpers and
   exits. Assign registers and spills using the remaining local capacity.
   A spill live across a call obeys the same exclusions as a named value.
   If optional scratch cannot fit, use an ordinary spill or a legal
   alternative within the reservation.
3. **Reserve spills and publish effects.** Record the body's spill
   requirement immediately so callers reserve enough space. The
   [scheduled analysis](../src/mir6502/selection/interface/compiled.rs)
   computes [caller-visible effects](#what-a-procedure-publishes) when
   the first caller with storage candidates needs them. It visits
   dependencies first, including routines with no private homes, and
   completes any remaining summaries at the end of the walk.

This timing gives independent producers of shared data a chance to
finish lowering. For example, a drawing routine can fetch the low and
high bytes of a screen address from [separate tables](../src/mir6502/analysis/known_callees/native_writes/split_tables.rs).
Before loop cleanup, the producer may reload the same zero-page index
before each store. An ordinary table store cannot change that index.
If the producer is still unavailable or the indexes differ, the caller
must assume the indirect write can reach its private bytes.

Include calls introduced during lowering. [LLVM-MOS adds library calls
found in machine instructions to its graph](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSCallGraphUtils.cpp#L30-L54).
For actionc, use the [runtime contracts](../src/mir6502/parameter_homes/calls.rs#L424-L440)
for known helpers. Check that the selected helper fits the routine's
reservations and live values before publishing. An unexpected call
cannot silently acquire a preservation guarantee.

Treat a recursive component as a unit. Inside it, use conservative
contracts and ordinary storage wherever re-entry can overlap a live
value. Publish the component to outside callers only after checking
all members. For an indirect call or opaque machine block, grant only
the guarantees established by the ABI or a verified contract. A
missing effect blocks the choices that depend on it. Calls and machine
blocks remain ordering barriers unless structured effects permit a
narrower rule.

### Example of sharing across calls

Suppose `Main` calls `Draw` and `Update` in sequence, and `Draw` calls
`Plot`. The following bytes are available for private allocation after
the whole-program scan. Assume ordinary direct calls with no other
conflicts, and that each scratch write can leave the byte changed.

| Compilation order | Decision | ZP bytes the caller must treat as clobbered |
|---|---|---|
| `Plot` | Lowering uses the pair `$E0–$E1`. | `$E0–$E1` |
| `Draw` | A byte live across `Plot` goes in `$E2`. Include the nested call's writes. | `$E0–$E2` |
| `Update` | Its lifetime is disjoint from `Draw`, so it can use `$E0`. | `$E0` |
| `Main` | A byte live across both calls goes in `$E3`. | `$E0–$E3` |

A value in `Main` defined after `Draw` and needed across `Update` could
use `$E1`. Taking the union of every callee's writes for every local
would lose that opportunity.

### Zero-page pressure on call paths

[LLVM-MOS scores uses in machine code](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp#L478-L640)
and [tracks demand through the call graph](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp#L802-L892).
Collect caller constraints before binding callees. A callee's demand
can change the caller's peak even when its register and memory
guarantees remain identical.
For actionc, use estimates of caller demand to rank optional homes.
Once a callee is published, use its actual byte sets and leave its
assignment fixed. Count live caller bytes across a call. Allow private
bytes of sequential sibling calls to overlap only with a lifetime proof.

Suppose a caller keeps two bytes live while calling A and B in sequence.
A needs four private bytes and B needs two. With proven reuse the peak
is `2 + max(4, 2) = 6`. Giving B two more bytes leaves the peak at six.
Giving A two more raises it to eight. This difference helps rank choices.
The allocator must still find actual slots. A reserved byte can split
a pair. Persistent or exposed storage, recursion, callbacks, interrupts
and unknown targets can prevent reuse even when the count fits.

## What a procedure publishes

Use the existing MIR identities and [call facts](MIR6502_CALL_FACT_CONTRACT_DESIGN.md).
The following are logical records. They can borrow shared immutable
tables. No record needs to own a complete `MirProgram`.

| Record | Contents |
|---|---|
| Procedure interface | Typed argument and result lanes, additional machine entry requirements, exits, register and flag guarantees, stack behavior, may-read and may-write effects, fixed observations and private storage requirements |
| Compilation inputs | Routine ID and body revision, MIR phase, effective settings, target and runtime, selected edits and bindings, consulted interface facts, helper contracts and address assumptions |
| Planned procedure | Selected MIR, call edges, conservative entry and exit facts, typed home uses, helper requirements and scratch constraints |
| Compiled procedure | Verified post-materialization routine, prologue and selected instruction forms, block order, local labels and fixups, sizes, relative operation ranges, helper uses and exported guarantees |
| Verification obligations | Affected sites, consumed facts, required exits and effects, outstanding address checks and resource limits |
| Optional reporting data | Decision reason, estimated bytes and cycles, growth charged at selection and site identity |

The [existing prefix reuse](../src/mir6502/materialize/prefix.rs) saves
work inside a materialization. Retain the compiled procedure through
layout. Its compiler receives one routine and read-only access to the
facts above. It returns code, helper requests and checked effects to the
driver. It cannot invoke selection on another routine, modify shared
reservations or ask for an image to measure its own cost. Resolve
dependencies through typed IDs. Names and printed MIR remain diagnostic
data.

### What a caller needs to know

Extend the [procedure interface](../src/mir6502/selection/interface.rs)
with separate answers to three ZP questions. Each byte set fits in a
256-bit mask. Keep coverage explicit for each answer.

| Question | How the caller uses the answer |
|---|---|
| Which incoming bytes does the callee read before defining them? | Supply the required arguments and any extra inputs. Protect them during argument setup. |
| Which bytes can the callee use during execution, including descendants? | Check overlapping lifetimes, exposed storage, callbacks and interrupt access. |
| Which bytes may be changed on normal return? | Exclude them for private values that must survive the call. A verified save and restore can remove a byte from this set while it remains in the execution set. |

Derive these sets after entry capture, helper selection, scratch assignment
and local rewrites. Include implicit machine accesses and transitive
effects. Keep the caller's own staging writes at the call site. A callee
that preserves a byte cannot protect a value overwritten during setup.

For wide Action calls, [reserve the fixed arguments from `$A3` onward](../src/mir6502/parameter_homes/cross_call.rs#L293-L303).
The scheduled allocator can reuse `$A0–$A2` when the
[argument producers](../src/mir6502/materialize/calls.rs#L3378-L3406)
show that the caller loads A, X and Y directly. Keep all three reserved
when setup is uncertain or stages an expression in memory. Callee
captures, result homes and live values still constrain each byte.

Keep pointer effects parameterized until the caller supplies the actual
arguments. A known scratch mask says nothing about where an arbitrary
pointer can write. Apply the [call-site memory checks](../src/mir6502/parameter_homes/calls.rs#L468-L500)
independently. Where an address depends on layout, retain the symbolic
access and its final check. Withhold any guarantee that needs the
unresolved address.

### Certify each effect separately

Keep canonical arguments, additional machine entry requirements and
program memory observations separate. A global read adds no argument.
Use conservative facts during planning. Publish stronger guarantees
only from the checked procedure. Record the scope, evidence,
revision and completeness of each register, flag, stack and memory fact.
An empty set of observed writes proves preservation only when coverage
is complete for the resource in question. Keep possible clobbers,
preservation on return and [guaranteed definitions](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#guaranteed-register-and-flag-definitions)
distinct. A guaranteed definition requires evidence on every relevant
return path.

The [vbcc backend interface](http://www.ibaug.de/vbcc/doc/vbcc.pdf#page=220)
records when the modified-register set is complete.
[GCC's interprocedural register allocation](https://gcc.gnu.org/onlinedocs/gcc/Optimize-Options.html#index-fipa-ra)
depends on knowing the generated code. For actionc, check promises
against the selected body, argument setup, prologue, epilogues, nested
calls, implicit helpers and machine blocks. A caller may keep X across
a call if the ABI permits it and preservation is certified. The same
call can still be a memory barrier.

[LLVM's register usage propagation](https://llvm.org/doxygen/RegUsageInfoPropagate_8cpp_source.html#l00012)
uses a callee's register mask from actual allocation at the caller's
call site. For MIR6502, a consumer that keeps X live across a call must
record the particular preservation guarantee and its evidence. Once a
caller relies on X, reject an optional late edit that introduces a
clobber. Keep the previously checked forms.

Invalidate users of a broken promise before publishing the replacement.
More precise facts may help later callers without reopening earlier
decisions. Never justify a cycle of assumptions using the proposed
bodies themselves. Reuse the [existing compatibility rules](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#compatibility-between-old-and-new-guarantees)
and [known-callee analyses](../src/mir6502/analysis/known_callees.rs).

### Incremental callee analysis across trials

These rules govern the existing trial paths and independent verification.
The ordinary bottom-up pass reads the published interfaces directly.
It must not run a whole-program summary solve for each procedure.

The [exit solver](../src/mir6502/analysis/known_callees.rs#L465-L544)
schedules affected callers within a complete solve. For standalone
procedure trials, [prepared revisions](../src/mir6502/selection/revisions.rs)
share an immutable winner's plain rewrite summaries across proposals.
A replacement gets a distinct identity. Mutable access retires that
identity. A successful link can stage facts on a candidate. Only
selection promotes them. A dropped candidate cannot change the winner.

The [regional evaluator](../src/mir6502/selection/region.rs#L221-L262)
uses the helper-resolved output. The [core scope](../src/mir6502/materialize/callee_scope.rs)
and [late selectors](../src/mir6502/late_rewrite.rs) borrow their own
immutable inputs. A moved home changes the typed frame even if the
operations still compare equal. Rebinding starts a new scope. Preserve
delayed publication after remapping, the existing conservative retry,
and physical replay against the actual candidate layout.

**Reuse a result only when its input revision and policy match.** Use
typed routine and revision IDs backed by immutable inputs. Allocate
distinct revisions to sibling trials even after rollback. A lookup
should require no whole-program clone or scan. Track the MIR phase,
effective settings, ABI, bindings, fixed storage and aliases, machine
and helper definitions, call inventory and any origin or handler
context the analysis reads.
Keep [rewriting, immutable exits, residence and source homes](../src/mir6502/analysis/known_callees.rs#L344-L363)
separate. For example, a successful-return footprint cannot answer a
rewrite query that includes terminal paths. Cache the complete bundle,
including entry evidence and shared facts. A matching exit table alone
is insufficient.

**For a changed candidate**, the [acyclic solver](../src/mir6502/analysis/known_callees/incremental.rs)
follows the [frozen batch contract](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#frozen-summaries-during-a-rewrite-batch).
The independent solver remains active during Fixed verification.

1. Reconstruct both call graphs and the new inventory. Check the
   materialized bodies, frames, shared definitions and copied inputs.
   A removed call changes its caller's body. A redirected call replaces
   its edge even if the new callee currently returns identical facts.
   Include direct calls hidden by a blocker. Rebuild machine summaries
   on the candidate and keep unclassified calls conservative.
2. Reanalyze each changed producer from its new inputs. Visit callees
   before callers and coalesce repeated requests. Track dependencies
   even when a query returns unknown. Replace the producer's dependency
   records on every recomputation. For example, redirecting a call to
   an equivalent callee changes which future edits matter.
3. Compare the staged facts with the previous answers in the
   same domain. Follow [rustc's red-green principle](https://rustc-dev-guide.rust-lang.org/queries/incremental-compilation-in-detail.html#improving-accuracy-the-red-green-algorithm).
   An unchanged answer stops propagation along that dependency. A
   changed answer schedules its consumers, even when a stronger fact
   still satisfies a prior guarantee. Independent changes to a caller's
   own inputs still require work.
4. Check the [prior guarantees](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#compatibility-between-old-and-new-guarantees)
   and entry requirements before accepting the candidate. A current
   summary can still break an earlier caller rewrite. Replay that
   decision or reject the change. Commit the program and summaries
   together. Derive reverse users from that immutable input on the next
   change. Discard a rejected trial's changes
   while retaining the winner and charging all work.

For any recursive component in either input, use the existing fresh solve
until component-local solving reproduces its initial conditions,
simultaneous rounds and iteration limit. Never seed a cycle with its
old guarantees. Use fresh analysis for incomplete dependencies or
untracked changes to shared facts. Preserve the existing conservative
rules for opaque calls, machine blocks, indexed writes through
descendants and the second solve after handler discovery. A fresh
analysis cannot authorize an extra materialization or layout solve.

### Dependencies and invalidation

[LLVM's analysis manager](https://blog.llvm.org/posts/2021-03-26-the-new-pass-manager/)
lets transformations declare which analyses they preserve.
[LLVM's Attributor](https://llvm.org/doxygen/Attributor_8h_source.html#l00028)
records dependencies as one property queries another. Apply both ideas
to MIR6502. Each edit declares what it preserves. Analysis queries
record what they read independently of tracing. Track reverse users of
contracts, copied bodies, block entry state, bindings, helpers and
addresses. Exclude predictions about the cost of earlier edits. Compare
the whole relevant contract until the query records precisely which
facts it consumed.
Missing input dependencies prevent reuse. Treat unclassified effects of
an edit as invalidating the affected analyses. A routine ID or hash alone
cannot validate a result.

| Change | Minimum required work |
|---|---|
| Callee body changes, consumed facts are equal | Reanalyze the callee and revisit callers that copied its body. Relink affected references. |
| A callee may now write a previously preserved byte | Invalidate callers relying on that exclusion, including forwarded values and cleanup proofs. Propagate changed guarantees to their users. |
| A call disappears | Update edges, live-across-call values, body and helper users, reservations and affected callers. |
| An object moves within the same addressing class | Patch its references. Recheck physical overlap and any required address-dependent behavior. |
| An object leaves zero page or a home changes register | Recompute affected instruction forms, liveness, widths, transfers and dependent proofs. |
| A procedure moves without changing its forms | Rebase relative ranges and fixups. Recheck PC-sensitive machine code, branch reach and physical observations. |

Use independent revisions for a body and its published facts. Keep
unchanged procedures shared and store replacements by ID. Coalesce
overlapping invalidations before compiling. If a dependency cannot be
bounded, classify the affected decision as global or decline it. Never
assume an opaque callee preserves state because its body stayed unchanged.

For example, suppose `Main` calls `Print` and `Draw`, and both call
`Putchar`. An edit to `Putchar` with identical published facts stops
there for ordinary calls. An inlined copy still needs review. Once
individual queries are tracked, loss of X preservation revisits `Print`
if it relied on X. A `Draw` decision that consumed only unchanged memory
facts survives. If `Print` still publishes the same interface after
repair, this path causes no further analysis of `Main`. Address checks
follow their own dependencies.

### Recover a local edit within its procedure

[Mad Pascal retains the original sequence for local fallback](https://github.com/tebe6502/Mad-Pascal/blob/d66f569a36cf0bc32d10c14405ba2f47c6d852f0/src/Optimize.pas#L2596-L2675).
Keep the entering typed forms and their evidence shared. Stage replacements
privately. Follow affected edges until the facts used by the unchanged
suffix agree, including live registers, flags, memory, control flow and
selector state. Reuse unaffected blocks. Decline an optional local
rewrite if its effects escape the checked boundary.

On local failure discard the staged forms, fixups, cost changes and
diagnostics. Retain the work counters, the rejection reason and independent
winners. A failed local edit cannot trigger an unrelated procedure build.
If an accepted choice later fails a physical check, restore its dependents
with it under the [request budget](#work-limits-and-recovery).

## Correctness and profitability

**Safety requires proof.** Preserve evaluation order, observable reads
and writes, live flags, stack, results, ABI, aliases, lifetimes, reserved
ranges, helper bindings and machine behavior. Verify the assembled MIR
at the existing boundaries and check physical obligations at their actual
addresses. A favorable estimate cannot authorize an uncertain rewrite.

### Operation costs

Following [vbcc's operand-specific cost interface](http://www.ibaug.de/vbcc/doc/vbcc.pdf#page=219),
use the [target's legal forms](../src/mir6502/emit/plan/linked.rs)
to estimate bytes and cycles before selection. Price argument setup,
entry captures, call and return, duplicated operations, result delivery,
branches, live temporaries, spills and helper use. Count shared costs
once. A static call count gives no execution frequency. An unknown
benefit remains unknown.

A different binding can change the best instruction. For example, an
absolute reload into X might be worth replacing with a transfer from A.
A ZP reload is cheaper, and live flags may require an extra instruction.
Settle such a choice in the machine pass, where the actual home is known.
Check both sequences up to matching live state, including flags. Keep the
entering sequence if a local improvement cannot be established.

### Profitability policies

For the proposed standalone balanced path, make one decision per
eligible inline group. Keep requested groups first. `INLINE` remains a
preference subject to the same legality and resource checks. Estimate
the benefit against the current call sequence, accounting for paths
that bypass the site. Keep the call on insufficient evidence. Never
schedule a full trial to resolve a close estimate.

Separate three questions that the [current cost walk](../src/mir6502/materialize/inlining_cost.rs#L695-L846)
partly answers together.

| Question | When to settle it | If evidence is missing |
|---|---|---|
| Does the expansion preserve behavior? | Prove argument evaluation, results, reachable exits, helper order and kernel identity from the typed rewrite. Verify the resulting code and address-dependent obligations later. | Decline an unproved rewrite. Recover or diagnose a failed required check. |
| Does it fit? | Keep the [group, caller and program limits](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#scalar-leaf-inlining). Reserve a conservative growth bound for legal lowerings and charge a committed group once. | If the bound cannot fit, keep the call. Exact branch reach, image capacity and physical limits still apply at layout. |
| Is the predicted saving worth the cost? | Use the balanced thresholds on estimates at the decision point. | Keep an uncertain call during planning. After commitment, record prediction errors only in qualification runs. |

A bound on growth and a prediction of likely growth serve different
purposes. A favorable prediction cannot satisfy a hard limit. Avoid
retaining the original linked caller for a later timing comparison.
The allocator takes the selected graph, storage requirements and live
values. It has no input for the expected cycle saving of a removed call.

Before retiring the [current replay](../src/mir6502/materialize/inlining_replay.rs#L40-L83),
account for each check it performs. Keep ABI and control-flow validation
on the transformed program. Check helper identity and order even when
no timing data is collected. If a form cannot establish those facts
independently of the timing walk, keep the call. A failed safety check
must never be reported as a bad prediction.

The [existing goal rules](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#scalar-leaf-inlining)
describe the measured inliner. Eligible standalone `-O2` builds estimate
profitability before lowering. Custom configurations and `-O3` keep
the existing rules.

## Standalone size selection

With `ACTIONC_MIR6502_SELECTION=callee-first` set at build time, the
standard standalone `-Os` preset lowers each retained routine once.
Two decisions depend on when the compiler has enough information.

1. **Before storage planning**, inspect [word products](../src/mir6502/materialize/runtime/products.rs).
   Expose proven unsigned byte operands when several sites can share
   `MultB`, another product already needs it, or it can replace the last
   `MultI` call. A single widened site usually saves less than the cost
   of adding `MultB` beside `MultI`. This is a size estimate. Lowering
   still verifies the actual operands and helper contract.
2. **After the first encoding**, allow one grouped trial each for
   outlining, branch sharing and loop layout, in that order. Each group
   prices the current linked image using the ordinary size rules.
   The groups can relink the program without repeating storage selection
   or lowering. The original assignment remains available for the
   [final physical checks](../src/mir6502/parameter_homes/initial.rs).

If the scheduled request fails, restart from verified NIR with the
ordinary standalone `-Os` policy. The retry inherits no decisions or
layout budget from the failed request. The [focused tests](../src/mir6502/parameter_homes/initial/study/size.rs)
cover the grouped trials, late failure and shared multiplier decisions.

## Procedure layout and final linking

Build on [selected block bodies](../src/mir6502/emit/plan/linked.rs)
and the [transfer solver](../src/mir6502/emit/plan/branch.rs). Give
internal labels procedure-local identities. Make incoming selector state
explicit, including any shared counters or addressing state. Keep offsets
relative to the procedure. Include prologues, fallthroughs, tail calls
and redirects in the recorded form sequence.

Relax local branches after widths are fixed. A uniform move preserves
internal displacements. Timing or a PC-dependent operand can still
change. Keep external references symbolic until the program layout
assigns addresses. Index users of deferred data, addressing widths,
page-sensitive paths and machine expressions. Reselect only affected
forms when those assumptions change. Resolve machine bytes at their
final PC and rebuild their physical observations.

The program linker owns code and data order, alignment, shared helpers,
outlining, cross-procedure transfers, occupied extent and XEX packaging.
A layout-dependent rewrite must preserve the frozen homes and every
published guarantee its callers consumed. Check the actual prologues,
spills, helper scratch and [physical placement](../src/mir6502/parameter_homes/physical.rs)
on the final map. Decline an optional rewrite if it would introduce an
uncovered call, require another live byte or need a competing complete
image to establish a benefit.

A moved access can alias another object even when no instruction changes
width. For actual relocations, check historical accesses on the entering
map and replacement accesses on the new map. An initial assignment has
no previous private address to check. Replay the required safety checks
and run [private-store cleanup](MIR6502_LATE_CLEANUP_DESIGN.md) after the
last consumer. The [incremental validation contract](MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md)
defines when a prior replay can establish the same obligation on a
later layout. The checked writer must agree with the selected forms.

### Carry register values across blocks

[Mad Pascal moves repeated immediate Y loads out of some loops](https://github.com/tebe6502/Mad-Pascal/blob/d66f569a36cf0bc32d10c14405ba2f47c6d852f0/src/include/opt6502/opt_TEMP_FOR_REGY.inc#L11-L45).
Start with the simpler case where the required value is already present.
Propagate a constant only when all reachable predecessors agree, including
loop entries and back edges. Kill the fact on a possible clobber or an
uncertified call. Record the incoming fact as a dependency of any omission.
Keep the load if its N or Z result is live and equivalence is unproven.

In the [standalone TN control](benchmarks/6502-whole-program-planning/controls.csv)
at `-O2`, [Window](../samples/tn/modern/LIB.ACT#L728-L754) sets Y to zero
at eight stores between `$344D` and `$34FC`. No intervening instruction
changes Y. After each store a load or increment overwrites N and Z before
use. Seven omitted loads could save 14 instruction bytes locally.
This is a candidate for measurement. Final layout and VM effects are open.

The [emitter guard](../src/codegen/native_state.rs#L157-L160) requires
matching flags. Keep that guard. Express a proven omission in MIR6502
selection with explicit effects and proof replay. The existing
[live-Y form](../src/mir6502/ir.rs#L1306-L1311) covers loads and compares.
The [verifier rejects its use for stores](../src/mir6502/verify.rs#L2285-L2295).
Any store extension needs its own verification of the index and flags.
Preserve the pointer reads and each store in order.

## Two decisions that should compose

### TN — comparison selection through a call boundary

At `-O2`, B accepts captured comparisons in `Print`, `Instr` and
`PrintFname`. It keeps `Fnamecmp` unchanged. [Print](../samples/tn/modern/LIB.ACT#L288-L304)
and [PrintFname](../samples/tn/modern/TN.ACT#L94-L109) call `Putchar`,
which reaches machine code in `CalcAdr` and `Internal`. `Instr` has no such
call. Closing the entire group over its callees encounters an open
dependency before regional expansion.

The [comparison proof](../src/mir6502/materialize/captured_comparisons.rs)
preserves the source read and capture. It uses reaching definitions,
exclusive temporary flow and dead exit state. Check those obligations
per routine. Keep `Putchar` as a call with its conservative effects.
Do not move a read across it or rely on undocumented preservation.
Where a proof does need a missing fact, decline that dependent edit.
Keep independent candidates eligible.

On the current [standalone initial zero-page path](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#decision-for-standalone-mir6502),
two or more eligible routines with a complete schedule share one
[comparison trial](benchmarks/6502-captured-comparison-batching/README.md).
Price all participants against the entering program. Accept the group
only when every routine passes its own code and storage limits, total
bytes stay level or decrease and the occupied zero-page set stays
within the original set. A failed trial restores the entering plan
and retries individual edits in schedule order. The request keeps the
cost of the failed trial.

In the proposed pipeline, prove capture legality and choose the
structural edit before placement. Select its operands after allocation.
Use the present batch trial as an offline comparison for code size,
storage and execution time. Check that the comparison and placement
wins survive together. The measured directory workload took
638,758 cycles in B, 668,640 with placement first and 858,783 with
capture first. These are whole-program outcomes. Use a matched run
holding placement fixed to isolate the contribution of the comparisons.

### Mr. Robot — inline timing across placement

The [standalone investigation](benchmarks/6502-leaf-eligibility/README.md)
separates three cases. The stock estimate skips both `Jump` and `Walk`.
The four calls to `Ladder` in `TryClimb` reach expansion and fail the
[callee memory contract](../src/mir6502/analysis/known_callees/contracts.rs#L51-L58).
The new code reads and writes spill 10 and ZP bytes `$E1` and `$E2`.
Changing the timing policy cannot authorize those accesses. Preserve
the caller guarantees or establish that the affected bytes are private
and safe through placement.

In the [Walk-only experiment](benchmarks/6502-leaf-eligibility/outcomes.csv)
the first estimate was bypassed. The current selector accepted a
nine-byte expansion with a predicted 13-cycle saving. Placement then
moved `input.fire` from `$56D9` to `$569E`. Both loads use absolute
addressing. On a path that skips `Ladder`, the [operand comparison](../src/mir6502/materialize/inlining_pairs.rs#L271)
could no longer pair the loads. Both ranges were 61–63 cycles. Comparing
the old minimum with the new maximum yielded a bound of −2 cycles.

[Binding](../src/mir6502/preparation/leaf.rs#L204-L208) treats the
uncertain timing as a failed placement. The [checked retry](../src/mir6502/mod.rs#L629-L640)
repeats the expansion and rejects the joint assignment again. The XEX
grows from 25,200 to 26,158 bytes. One sampled frame takes 13,258
cycles instead of 12,875. The [independent placement experiment](benchmarks/6502-decision-order/README.md#isolate-timing-during-placement)
retained the Walk expansion and its placement in 25,209 bytes. Sampled
play fell from 3,669 to 3,652 cycles and draw remained at 9,206.

**Acceptance case.** Exercise the normal decision and an independently
admitted legal expansion. If the planner keeps the call, allocate with
that edge. If it expands the call, allocate without that edge. In both
cases verify the actual accesses. A different operand address, uncertain
path pairing or a missed speed prediction alone must cause zero placement
retries. A conflicting fixed address or live scratch byte must still
fail the applicable safety check. Use `Jump` as a second case where the
current timing replay succeeds.

## Work limits and recovery

Keep the [request transaction](../src/mir6502/selection/transaction.rs).
The successful path has one transformed graph, one shared pool scan,
one allocation and lowering per retained procedure, one layout solve
and one encoding. Reuse shared callees across callers. Branch relaxation
can iterate within the solve. Count actual work, including repeated
regional visits that together cover the program.

Reject an unsafe optional edit locally while its entering state is
available. If a required binding or final physical check fails, discard
the invalid transaction and allow the existing checked recovery once
from verified NIR. Preserve accounting across attempts. No second build
is available to improve an estimate or compare complete images.
Mandatory errors, failed verification of required code and writer
disagreement remain visible. Tracing must have no effect on selection.

### Measure optimizer productivity

Extend the [cc65 practice of counting optimizer runs and changes](https://github.com/cc65/cc65/blob/568b49d4794efd9e65b376452a2ea2883dde4363/src/cc65/codeopt.c#L619-L690).
For each pass count visits, unchanged scans, proposed edits, rejected
edits, reversals and edits retained in the final procedure. Track
downstream invalidations and reselections by cause. Attribute time spent
on unchanged scans and discarded candidates in profiling runs. Keep
unattributable work visible. A surviving edit alone proves no byte or
cycle saving. Schedule a follow-up only when its input facts can have
changed, with a conservative fallback for incomplete dependencies.

## Evidence required before changing the default

### Isolate the effect of callee-first compilation

Hold the selected graph and structural edits fixed. Compare the private
`order` allocator with the proposed procedure order. For each changed
home, record the call, the old rejection reason, the published fact
used and the final binding. Check each consumed fact independently
against the fully lowered program. Include a shared callee, a nested
helper, a restored scratch byte, an unresolved pointer and a recursive
component. Reverse the traversal input for independent siblings and
confirm that they can still reuse the same bytes. This check leaves
source layout and tie-breaking unchanged.

Use the [recorded work counts](benchmarks/6502-decision-order/work.csv)
to compare unknown writes, rejected entry inputs and lost or gained
placements. Measure XEX bytes and VM cycles separately. Attribute changes
in cross-call spill promotion separately from named homes. The private
build disabled that promotion. Repeat the paired host measurements
against the current release to establish how much speedup survives.

### Qualify reuse with fixed choices

Qualify reuse independently of selection policy. Extend the
[Fixed workload replay](../src/mir6502/selection/fixed/workload.rs)
on both standalone `-O2` controls. Compare each incremental result
against a fresh analysis of the same candidate and policy, including
unknowns, entry requirements, preservation verdicts and rejected
trials. The fresh run must have no access to the cache. Inject a stale
dependency, change a copied body, remove a call, create and break a
cycle, and reject a trial before a sibling uses the same winner.
Require identical decisions and artifacts. Keep the independent guard
until the covered cases qualify under the call fact contract.

Count complete analyses, identical-input hits, routines revisited by
cause, propagation stopped on equal answers and conservative rebuilds.
Measure time and allocations with the same choices, outside the
differential run. Report lowering, analysis, selection and linking
separately so fewer summary visits cannot hide more work elsewhere.

### Qualify the complete pipeline

1. **Hold choices fixed.** Feed identical decisions and bindings to
   independent complete compilation and procedure compilation. Require
   identical selected MIR, ordered observations, diagnostics, bytes,
   relocations, maps, listings and proof outcomes. Exercise tracing on,
   off and truncated. Keep the control outside the timed request.
2. **Challenge the interface.** Change a callee body with a stable
   interface, then weaken a relied-on guarantee. Check both the result
   and which procedures recompile. Cover copied bodies, recursion,
   indirect calls, machine barriers, disappearing helpers, branch limits,
   page and zero-page crossings, deferred data and failed final replay.
3. **Measure decisions separately.** Compare estimates with complete
   measurements at identical entering choices. Record false wins,
   missed wins, growth and cycle errors. Include the two composition
   cases above and the [four missed optimizations](benchmarks/6502-whole-program-planning/README.md#focused-checks-outside-the-workload-matrix).
4. **Account for all work.** Count procedures compiled and recompiled
   by reason, unique bodies, summaries revisited, operations selected,
   copied bytes, relinks, proofs, complete passes and fallbacks. Require
   one lowering per retained procedure, zero linked comparisons for
   early edits and zero placement retries caused by profitability.
   Compare callee analysis visits and whole-program passes with the
   [release counters](benchmarks/6502-decision-order/work.csv).
   Measure stage times, allocation volume and peak memory separately
   from paired untraced CLI runs.
5. **Qualify standalone output.** Repeat the [nine standalone cases](benchmarks/6502-decision-order/README.md#generated-code)
   against a fresh release build. Use TN at `$2C00` and both full and
   practice Mr. Robot at `$3000`. Require byte-identical `-O3` output
   and unchanged default builds. At `-O2` and `-Os` compare XEX size,
   ABI, stack, occupied memory, VM behavior and cycles. Exercise jump,
   climb, walk, bypasses and the practice frame budgets. Keep the `-O2`
   M4 Pro limits of 0.8 seconds for TN and 3.0 seconds for the full game.
   Both must finish without recovery.

Apply these checks separately to each preset. The
[standalone results](benchmarks/6502-standalone-release/README.md#recommendation)
support the `-O2` switch. Size increases on individual programs and
the cost of three jump paths remain open for `-Os`.
