# Procedure compilation for MIR6502

30 December 2026 · Experimental · Modern Atari 6502 · Standalone only
· [Implementation plan](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md)
· [Whole-program planning](MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md)
· [Standalone results](benchmarks/6502-procedure-compilation/README.md)

**Plan calls and reserve mandatory storage early. Choose optional homes
from the instructions each procedure needs.** Keep those instructions
symbolic until the bindings are known. A caller should be able to change
a comparison without recompiling its callees. Moving a callee should
normally require patching its callers' operands. Reselect code only when
an assumption used to choose it changes.

The unit of compilation is a MIR6502 routine within one output request.
The compiler still sees the entire program. This proposal introduces
neither separate source compilation nor a persistent object format.
Keep the established search with planned measurement (B) as the default
and as an independent control. Preserve the Action! ABI, public options,
SemIR and verified NIR. All new decisions belong to MIR6502.

## Current boundary and default

**Keep the established search (B).** Both private policies complete
one materialization, form selection, layout solve and encoding on each
of the [nine standalone inputs](benchmarks/6502-procedure-compilation/README.md#standalone-results).
Strict exceeds the practice frame budget. Estimated passes those nine
checks. Both miss the distant inline and loop layout quality checks and
the two host time targets. The two policies require a private build setting.

The [procedure compiler](../src/mir6502/materialize/procedure.rs) can
reuse a lowered routine when its complete local inputs match. The
[regional linker](../src/mir6502/emit/plan/linked/regional.rs) can
share selected blocks and relink changes. These are separate guarantees.
A matching lowered body alone cannot authorize reuse of a call proof,
an incoming register value or a physical address.

The prototype still starts with ordinary placement, independently
prices edits against that layout and rechecks optional bindings. It
copies whole MIR programs and repeats interprocedural checks. The
[interface](../src/mir6502/selection/interface.rs) and
[dependency](../src/mir6502/selection/dependencies.rs) tables observe
changes. They cannot yet authorize skipping those checks. The order and
certificates below describe the target design. See the
[implementation status](MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md#implementation-status)
for the remaining evidence.

[Incremental callee analysis](#incremental-callee-analysis-across-trials)
is enabled within Strict and Estimated. The
[matched releases](benchmarks/6502-incremental-callee-analysis/README.md) preserved
selection, proofs, output and runtime observations. At `-O2`, TN took
7.2–8.5% less time and full Mr. Robot took 3.1–5.1% less time than the
same policies with fresh analysis. The
[implementation plan](MIR6502_INCREMENTAL_CALLEE_ANALYSIS_IMPLEMENTATION_PLAN.md#implementation-status)
records coverage. The remaining code quality and timing gates for
changing the compiler default still apply.

[Persistent analysis](MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_DESIGN.md#qualified-scope)
extends this boundary to historical rewrite inputs in Strict and
Estimated. Each validator still checks current physical observations.
The [standalone study](benchmarks/6502-persistent-procedure-analysis/README.md)
also evaluates source homes, lowerings and operand rebinding. Those
experiments remain disabled.

## What the experiment exposed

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

| Stage | Result | Decisions still open |
|---|---|---|
| Analyze verified pre-materialization MIR | Direct calls, possible indirect uses, components, effects, live values, address exposure, helper and storage requirements | Optional edits and placement |
| Plan calls and captures | Selected MIR per routine, retained evidence, updated edges and use counts | Physical bindings and conditional cost checks |
| Reserve storage | Mandatory assignments, lifetimes, interference, scratch bounds and legal alternatives | Optional register and zero-page homes |
| Compile procedures symbolically | Typed forms, storage uses, transfers, helper requests and costs by operand | Binding-dependent forms and widths |
| Choose homes and finalize procedures | Compatible bindings, verified bodies, certified effects, local branches and fixups | Code and data addresses, physical and timing checks |
| Link and check | Concrete addresses, resolved widths and transfers, replayed proofs and checked costs | At most one authorized competing evaluation |
| Emit | Checked bytes, relocations, ranges, map, listing and diagnostics for the winner | None |

### Keep planning separate from compilation

[Mad Pascal separates call discovery from optimized output](https://github.com/tebe6502/Mad-Pascal/blob/d66f569a36cf0bc32d10c14405ba2f47c6d852f0/src/Compiler.pas#L20755-L20809).
Give the actionc planner a narrow interface over verified MIR, the call
graph, summaries and resource queries. It returns decisions and pending
obligations. Only the request driver can start complete materialization,
form selection, layout or encoding. The planner has no access to those
entry points, a prepared executable or the writer.

An expansion-dependent query may inspect a bounded fragment through a
separate interface. Charge the work on entry and track cumulative
coverage. Stop before queries assemble a full pass. If a safe bound is
unavailable, keep the ordinary binding or decline the dependent edit.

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

For recursion, solve conservative summaries for the component and keep
ordinary bindings wherever re-entry is unresolved. Unknown call targets,
callbacks and interrupts require conservative effects and reachability.
Preserve call and machine ordering barriers. Compilation order alone
cannot establish preservation.

### Reserve early and bind optional homes late

**Before expansion**, derive [home requests](../src/mir6502/parameter_homes/inventory.rs)
from the selected graph. Reserve fixed addresses, ABI lanes, runtime,
machine and interrupt uses, and required scratch. Record whole-word
constraints, address exposure, lifetimes and interference. Keep a legal
ordinary assignment. Fix any choice that determines lowering, helper
membership or the call contract unless its alternatives and dependencies
can be represented explicitly.

**During procedure compilation**, select the common instructions once.
Represent each eligible use by a typed storage ID and the legal forms
for its operand. Record effects, width, transfers, spills and scratch
requirements that depend on the choice. A form valid only for a zero-page
pair must carry that requirement. Bind a form directly when its other
assumptions hold. Revisit only affected operations and their dependents
when a choice changes the sequence. Selecting every procedure again
would spend a second complete selection.

**Before layout**, choose compatible leaf, handoff and cross-call homes
together. Use [operation costs](#operation-costs) and the extra demand
on live call paths to rank candidates. Recompute affected demands after
each assignment. Check the actual prologue, spills, helper scratch and
displaced users against reservations. Replay [physical placement](../src/mir6502/parameter_homes/physical.rs)
on the final map. A later procedure cannot silently take another's slot.

### Zero-page pressure on call paths

[LLVM-MOS scores uses in machine code](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp#L478-L640)
and [tracks demand through the call graph](https://github.com/llvm-mos/llvm-mos/blob/5421e27274f30e0ec55924a832133dc0df6bc1ff/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp#L802-L892).
Track both directions of dependence. A caller's new reservation can
move a callee's slots. A callee's new demand can change the caller's
peak even when its register and memory guarantees remain identical.
For actionc, compare the peak simultaneous demand before and after each
proposed assignment. Count live caller bytes across a call. Allow private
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
| Symbolic procedure | Shared block bodies, entry and exit facts, typed home uses, permitted instruction forms, cost inputs and unresolved obligations |
| Compiled procedure | Verified post-materialization routine, prologue and selected instruction forms, block order, local labels and fixups, sizes, relative operation ranges, helper uses and exported guarantees |
| Decision evidence | Entering choice, affected sites, proof inputs, path correspondence, cost evidence, growth charges, outstanding address checks and ordered reporting data |

The [existing prefix reuse](../src/mir6502/materialize/prefix.rs) saves
work inside a materialization. A compiled procedure must survive into
layout. Its compiler receives one routine and read-only access to the
facts above. It returns code and resource requests to the driver. It
cannot invoke selection on another routine, modify shared reservations
or ask for an image to measure its own cost. Resolve dependencies through
typed IDs. Names and printed MIR remain diagnostic data.

### Certify each effect separately

Keep canonical arguments, additional machine entry requirements and
program memory observations separate. A global read adds no argument.
Publish conservative facts before selection. Record the scope, evidence,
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
record the particular preservation guarantee and its evidence. A later
helper or spill that clobbers X requires rechecking that caller even
when the source-level signature is unchanged.

Invalidate users of a broken promise before publishing the replacement.
More precise facts may help later callers without reopening earlier
decisions. Never justify a cycle of assumptions using the proposed
bodies themselves. Reuse the [existing compatibility rules](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#compatibility-between-old-and-new-guarantees)
and [known-callee analyses](../src/mir6502/analysis/known_callees.rs).

### Incremental callee analysis across trials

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
contracts, copied bodies, block entry state, bindings, helpers,
addresses and timing. Compare the whole relevant contract until the
query records precisely which facts it consumed.
Missing input dependencies prevent reuse. Treat unclassified effects of
an edit as invalidating the affected analyses. A routine ID or hash alone
cannot validate a result.

| Change | Minimum required work |
|---|---|
| Callee body changes, consumed facts are equal | Reanalyze the callee and revisit callers that copied its body. Relink affected references. |
| A callee may now write a previously preserved byte | Invalidate callers relying on that exclusion, including forwarded values and cleanup proofs. Propagate changed guarantees to their users. |
| A call disappears | Update edges, live-across-call values, body and helper users, reservations and affected callers. |
| An object moves within the same addressing class | Patch its references. Recheck physical overlap, timing and any decision depending on its exact address. |
| An object leaves zero page or a home changes register | Recompute affected instruction forms, liveness, widths, transfers and dependent proofs. |
| A procedure moves without changing its forms | Rebase relative ranges and fixups. Recheck PC-sensitive machine code, page costs and physical observations. |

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
repair, this path causes no further analysis of `Main`. Address and
timing checks follow their own dependencies.

### Recover a local edit within its procedure

[Mad Pascal retains the original sequence for local fallback](https://github.com/tebe6502/Mad-Pascal/blob/d66f569a36cf0bc32d10c14405ba2f47c6d852f0/src/Optimize.pas#L2596-L2675).
Keep the entering typed forms and their evidence shared. Stage replacements
privately. Follow affected edges until the facts used by the unchanged
suffix agree, including live registers, flags, memory, control flow and
selector state. Reuse unaffected blocks. If a dependency escapes this
boundary, classify the choice as global before spending a comparison.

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

The [current conflict score](../src/mir6502/parameter_homes/inventory.rs#L100-L123)
weights a register access twice as heavily as a zero-page access.
Following [vbcc's operand-specific cost interface](http://www.ibaug.de/vbcc/doc/vbcc.pdf#page=219),
price each legal operation, operand and candidate home in context.
Derive bytes and path cycles from the same forms used for selection.
Include addressing mode, transfers, register conflicts, spills, entry
and exit code, argument transport, branch growth and helper use. Charge
shared costs once. For example, keeping an argument in Y can force a
save and reload around indirect indexing. Count both before ranking it.

Keep impossible forms out of the inventory. Distinguish exact deltas,
proven bounds, estimates and unknowns. Keep zero saving distinct from
unknown timing. Compare equivalent paths and preserve deterministic order
when evidence is incomparable. Ranking alone cannot prove profitability.

### Profitability policies

* **Strict** asks whether the compiler can settle a choice more cheaply.
  Keep the [current goal rules](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#choosing-between-legal-candidates).
  An exact local delta suffices if all external contributions cancel.
  A proven bound suffices only where the selector permits it and every
  value in the bound passes. A strict linked saving still requires
  evidence for the entire image. Keep the entering choice on uncertainty
  or use the one global comparison.
* **Estimated** asks how estimates affect the initial choices and the
  final program. This private policy may select legal call shapes during
  planning and optional homes once symbolic forms are available. Record
  estimates before evaluation using only facts available at that stage.
  Identify decisions that give up an existing per-edit profitability
  guarantee. Preserve mandatory growth ceilings, path checks, resource
  limits and explicit goal requirements. If those cannot be established,
  decline the edit. Measure resulting losses as well as wins against B.

This distinction matters for placement. A single planned assignment
cannot claim a strict saving over an ordinary image that was never
priced. Either prove the difference from the affected forms, compare
the two layouts, or report a change in profitability policy. Isolate
that policy change from the measurement of procedure reuse.

For example, consider replacing an absolute reload into X with a transfer
from A. A two-byte saving at the edited instruction can become a tie
when the changed flags force a later load back into the sequence. With a
zero-page reload the edit can grow by one byte. Select both sequences
through the first point where the relevant machine states agree. If the
external costs cancel, the [three measured outcomes](benchmarks/6502-selection-and-layout/README.md#first-planned-measurement)
can be distinguished within the procedure. Otherwise carry the outstanding
cost to the linker or keep the entering choice.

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
Keep whole-image selectors that inspect patched bytes behind their
existing checks. A moved access can alias another object even when no
instruction changes width. Resolve historical accesses on the entering
map and replacement accesses on the new map. Replay earlier witnesses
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

On the [standalone initial zero-page path](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#decision-for-standalone-mir6502),
two or more eligible routines with a complete schedule share one
[comparison trial](benchmarks/6502-captured-comparison-batching/README.md).
Price all participants against the entering program. Accept the group
only when every routine passes its own code and storage limits, total
bytes stay level or decrease and the occupied zero-page set stays
within the original set. A failed trial restores the entering plan
and retries individual edits in schedule order. The request keeps the
cost of the failed trial.

Check per-routine non-growth, combined bytes and the occupied zero-page
subset under the selected bindings. Then verify that the comparison and
placement wins survive together. The measured directory workload took
638,758 cycles in B, 668,640 with placement first and 858,783 with
capture first. These are whole-program outcomes. Use a matched run
holding placement fixed to isolate the contribution of the comparisons.

### Mr. Robot — inline timing across placement

[TryClimb](../samples/mr-robot/play.act#L354-L364) calls `Ladder` at four
sites. B accepts the group. The experimental evaluator declines it.
There is a second obstacle even for groups it accepts. The current
[inliner](../src/mir6502/materialize/inlining.rs#L931-L945) guards the
placement checkpoint because relocation cannot yet replay the timing
proof.

Retain the original call sites, replacement paths, exits, bypasses,
helper sequence and cumulative growth charges. Update the call graph
before assigning homes. Re-evaluate the [path comparison](../src/mir6502/materialize/inlining_cost.rs)
on the affected procedures under the proposed bindings, using the
selector's existing timing convention. If a removed call made a home
available, the original call path may be illegal under the new assignment.
Use its own valid bindings and account for every displaced user. If that
comparison escapes the affected procedures, it needs the global allowance.
Preserve the public result and any remaining callable body. If the proof
fails, reject the dependent choice and restore its charges and reservations.
Keep the existing guard until that replay is demonstrably sufficient.

## Work limits and recovery

Keep the [request transaction](../src/mir6502/selection/transaction.rs).
Aim for one core materialization, one complete form selection and layout
solve, one encoding and no emitter sizing walks. Permit at most two of
each complete operation. A second encoding requires a comparison of
patched bytes. Count failed attempts at entry and layout iterations
separately. Rebuilding the program in pieces counts as a full pass.

Before entering the experimental path, establish coverage and reserve a
legal recovery path for decisions awaiting final checks. Retain the
entering plan, shared procedure versions, proof history, diagnostics and
charges. If recovery could require a complete build, reserve the optional
evaluation for it. Never spend the same allowance on another candidate.
An unsupported input can use the established path before work begins.
Record that separately.

Reject an invalid optional change as a unit. Restore all affected state,
including callers, helper counts, maps, ranges and trace ownership.
No retry through another selector or silent restart of B is allowed.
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
   copied bytes, relinks, proofs, complete passes and fallbacks. Reconcile
   pass productivity with the final decisions. Measure time by stage
   separately from paired untraced release medians,
   allocation volume, peak live bytes and RSS.
5. **Qualify standalone output.** Repeat the [nine workload checks](benchmarks/6502-whole-program-planning/README.md#reproduction)
   at unchanged origins for `-O2`, `-O3` and `-Os`. Check behavior, ABI,
   stack, frame limits, occupied memory, XEX size and cycles against B.
   Keep the M4 Pro `-O2` targets of 3.0 seconds for full Mr. Robot and
   0.8 seconds for TN. Report the fraction needing a second build.
   A one-build demonstration must include both substantial programs.

Keep B while any correctness or workload gate fails, timing goals are
missed or a quality regression remains unresolved. Decide the default
separately from implementing the procedure boundary.
