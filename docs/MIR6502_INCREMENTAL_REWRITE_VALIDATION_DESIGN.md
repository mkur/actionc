# Incremental validation of late MIR6502 rewrites

30 December 2026 · Modern Atari 6502 · Standalone only
· [Implementation plan](MIR6502_INCREMENTAL_REWRITE_VALIDATION_IMPLEMENTATION_PLAN.md)
· [Standalone qualification](benchmarks/6502-incremental-rewrite-validation/README.md)
· [Procedure compilation](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#dependencies-and-invalidation)
· [Late cleanup contract](MIR6502_LATE_CLEANUP_DESIGN.md#layout-and-earlier-proofs)
· [Callee analysis results](benchmarks/6502-incremental-callee-analysis/README.md)

## Decision

**Keep every earlier rewrite obligation. Reuse a successful validation
when the decision and every input to its validator still match.**
Strict and Estimated share immutable MIR and reuse successful
`PointerBytePlusOne` validations. One proof covers the same accepted
decision even as later edits move code and data. `RegisterCopies`
observes physical addresses and still replays on every visit in
the qualified configuration. The initial standalone placement path
also [defers pointer retention](benchmarks/6502-late-pointer-validation/README.md)
across a group of provisional late edits.

Keep the established search (B) independent. Hold discovery order, profitability,
bindings, ABI, runtime and the [work limits](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#work-limits-and-recovery)
fixed. This is a MIR6502 change. SemIR and NIR supply no new facts.
Emission still owns the converged layout and the final artifact.

## The repeated work

[Late selection](../src/mir6502/mod.rs#L277-L393) records a sequence of
accepted changes. For a changed regional trial, [`select_late`](../src/mir6502/late_cleanup/preservation.rs#L85-L139)
gets the proposed layout, protects execution ranges and validates the
earlier decisions in order. A failure restores the entering program.
Each [validator](../src/mir6502/late_cleanup/preservation.rs#L211-L345)
can run discovery and application again on historical MIR. Cleanup
and later whole-image changes can ask for the same checks again.

With four successive accepted changes A, B, C and D, the regional
checks visit A, then A and B, then A, B and C. Checking all four at
cleanup brings the total to ten. Even a single final encoding can
therefore involve repeated whole-program analyses and MIR copies.

The [incremental callee builds](benchmarks/6502-incremental-callee-analysis/builds.csv)
at `423f5294` give the following standalone `-O2` baseline. Count
`preservation-family` events by family in each captured journal and
reconcile their sum with `late_cleanup_preservation_replays` in the
manifest. The last column is the broader [work ledger](benchmarks/6502-incremental-callee-analysis/work.csv)
count. It includes other kinds of replay.

| Input and policy | Preservation checks | PointerBytePlusOne | RegisterCopies | All replays |
|---|---:|---:|---:|---:|
| TN, Strict | 36 | 8 | 6 | 43 |
| TN, Estimated | 36 | 8 | 6 | 43 |
| Full Mr. Robot, Strict | 15 | 0 | 4 | 26 |
| Full Mr. Robot, Estimated | 25 | 0 | 7 | 34 |

TN has two histories, one entering placement and one after rebinding.
Each accepts one pointer-byte rewrite decision. Each decision is checked
again after pointer load sharing, X forwarding and word load sharing,
then during cleanup. The [site counts](benchmarks/6502-incremental-callee-analysis/phases.csv)
charge eight fresh summary builds and 1,128 routine evaluations to
`pointer_byte_plus_one.rs` in each policy. **The first experiment
reduced eight full replays to two, with six validated hits.** The
game is a control for the cost of the new
machinery. Its pointer-byte selector retained no decision on this input.

## What a successful check means

An accepted decision freezes its family, entering program, selected
program and exact set of participating routine IDs. For partial selection
use the actual result after rejected routines have been restored. The
family validator must reproduce that selected result from the frozen
input under the supplied validation context. A family that checks the
whole program keeps doing so.

There are three distinct questions.

| Question | Authority |
|---|---|
| Did this transformation legally produce the recorded result? | The family validator acting on the two immutable snapshots. |
| Does that justification survive this candidate's placement? | The same validator with the candidate's protected physical map, ranges and any other inputs it consumes. |
| Can this candidate replace the winner? | The existing owner, after every earlier obligation, current-program check, verification and cost test succeeds. |

Reuse answers only the first two questions for one decision. A fresh
summary of the latest program cannot justify an earlier removed load.
Keep the [frozen batch guarantees](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#frozen-summaries-during-a-rewrite-batch)
and current entry and exit checks. A successful historical replay
cannot repair a later clobber, grant another trial or commit a layout.

## Ownership and rollback

Keep the closed [`Preservation` history](../src/mir6502/late_cleanup/preservation.rs#L13-L81)
as the owner. Use the [request's revision allocator](../src/mir6502/selection/revisions.rs)
for identity and lifetime. Give late snapshots their own phase and
type. A prepared output, a late snapshot and a layout generation have
different validity rules.

* **Snapshot.** Hold an immutable MIR program and a request-local identity.
  Let the selected snapshot of one step also serve as the next step's
  entering snapshot once continuity is established. Share immutable
  history prefixes across trials. Avoid cloning both programs for each
  edge. Keep [`LateProgram` evidence](../src/mir6502/pre_emission.rs)
  scoped to its exact input and origin. Taking MIR out for mutation or
  restoring a mixture of routines ends that evidence.
* **Decision.** Allocate a unique ID when a changed result is admitted.
  Bind it to both snapshot IDs, the family and the selected routine IDs.
  A rejected sibling cannot donate its ID. Match routines by stable ID,
  including when SArgs retires a helper. Keep the history's coverage
  check. A gap or untracked mutation still blocks dependent work.
* **Validation record.** Retain at most the last successful proof per
  decision on the winning branch. Store the family-specific inputs
  that justified it. Keep proposed replacements private until the
  owning transaction accepts. History clones may share immutable
  records. A trial must never update a shared mutable result in place.

Make the dependency choice explicit in the family dispatch. The
default is to replay. A qualified family can instead require the
frozen decision alone, an exact protected map and origin, or a
complete set of typed observations. Keep the validator and its input
type together so adding a family requires an explicit choice.

The [implementation](../src/mir6502/late_cleanup/preservation/records.rs)
attaches records to the decision on the accepting branch. Only a
changed regional selection publishes updates. Callers with read-only
access to the history may consume a hit and discard any new records.
[Sharing snapshots](../src/mir6502/late_cleanup/preservation/snapshot.rs)
is independent of the validation mode. Preserve the
existing structural equality check at boundaries without a trusted
identity. Never infer identity from a routine number, an address, a
hash match or an edit list.

## Validation protocol

1. Establish history coverage and obtain the same protected candidate
   map and range evidence the caller would supply today. Preserve the
   [historical references](../src/mir6502/late_cleanup/preservation.rs#L199-L208)
   even on hits. A removed access can still need an address for proof.
   It contributes no storage or executable operation.
2. Visit decisions in their original order. Check identity, family
   eligibility and the complete dependency record. Reuse only a
   successful answer whose recorded inputs still hold. Count the
   logical check even when application is skipped.
3. On a miss, run the existing family replay against the original
   snapshots and the new context. Record a replacement only after
   success and complete dependency capture. A changed input can
   still produce a valid answer. Replace its dependencies even when
   the verdict is unchanged.
4. On failure, return the same first failing family. If required
   evidence is unavailable, preserve the existing decline. Discard
   staged records on any later failure, including verification, cost,
   relocation or final linking. Preserve the winner, its history and
   diagnostics and charge the attempted work.
5. On acceptance, publish the selected program, history and staged
   validation records together. Begin an independent history on
   [rebinding](../src/mir6502/preparation.rs#L340-L380). Drop all records
   at request end.

Keep the ordered walk initially. The expensive part to remove is
repeated application. A reverse index over decisions is worthwhile
only if testing their dependencies becomes expensive.

## First family, PointerBytePlusOne

The [selector](../src/mir6502/materialize/pointer_byte_plus_one.rs#L206-L236)
already reconstructs the chosen subset, checks unchanged frames and
callee exits, verifies the candidate and compares image cost. Keep
those checks. Start the new record at the first successful
[`replay_selected`](../src/mir6502/materialize/pointer_byte_plus_one.rs#L266-L273)
after admission. This avoids assuming that an intermediate selection
proof covered the exact retained decision.

That replay builds plain rewrite summaries from the frozen entering
program, applies the fixed-point driver to the recorded subset and
compares the entire result with the frozen selected program. The
operands are fixed physical pairs. It reads no candidate address map,
range projection or origin. Given the same immutable decision and
rewrite policy, each input to this computation is identical. A
change in code size alone cannot change its answer.

Express this as a typed validator with **no layout argument**. Keep
the trace observational. If a future edit needs any new semantic input,
change the validator's contract and require fresh replay until the
new dependency is covered. An empty list of recorded queries from an
arbitrary validator does not qualify as a layout-independent proof.

## Physical proofs, starting with RegisterCopies

[`RegisterCopies`](../src/mir6502/materialize/register_copies.rs#L183-L278)
builds an origin-dependent layout, scans explicit reads in every routine,
constructs local memory maps and tests candidate folds against physical
storage. It can remove a private store only while no observable read
can alias the home. A different routine can invalidate that claim.

Start with exact equality of the complete, protected
[`MirPhysicalMemory`](../src/mir6502/analysis/record_bases.rs#L42-L56)
and the origin, in addition to the frozen decision. Share a single
immutable map per validation context. Compare a pair of maps once.
Measure how often that comparison saves replay and how much memory it
retains. A raw layout ID assigned before execution ranges or retired
homes were added cannot establish equality.

If benign movement defeats this check, let the family record the typed
queries it actually makes through a restricted view. For each query
retain its owner, storage identity, offsets, width where applicable,
and exact answer. Include negative answers, missing addresses and
queries that ruled out competing rewrites. Cover all rounds, nested
analysis and the full observable-read scan. A direct read of untracked
map state forces full replay.

The argument for reuse is deterministic execution. With the same
frozen inputs, the first query is the same. If its answer matches,
the next branch and query are the same. Continuing through the last
query reproduces the same selected program, including the point where
the driver stopped. This argument requires a closed query interface.
If the validator enumerates objects, the enumeration itself is an
input. Rechecking just the objects returned last time misses additions.

| Observation | Required comparison on a new map |
|---|---|
| Numeric address used by the driver | Re-resolve the same typed operand and require the same answer, including absence. |
| Ordinary memory or writable range | Recheck the exact property for every covered byte. An unchanged address can change classification. |
| No reader overlaps a removed store | Cover every potentially observing read, including other routines and unresolved accesses. A new alias invalidates the proof. |
| Separation from machine bytes, source storage or execution | Query the current protected ranges, including any newly introduced interval. |
| A relation that permits movement | Recheck the relation only when the family proves that no numeric address or other omitted property influenced its result. |

For example, a deferred array can move onto a scratch byte while the
rewritten routine stays identical. Its earlier non-alias result must
be recomputed. If the array moves elsewhere, a full replay can still
succeed and establish the next record. Never reject a candidate solely
because a dependency changed.

## Pointer retention across provisional edits

On the initial standalone zero-page path, a continuous Estimated history
can defer the replay of one identified `PointerRetention` decision.
[Pointer-byte fusion, pointer-load sharing, X forwarding and word-load sharing](../src/mir6502/mod.rs#L361)
still run in order. Each proposed edit keeps its verification, cost,
layout and other preservation checks. A deferred check creates no proof.
Only a changed winner replaces the pending map, including the addresses
of removed references and the protected execution ranges.

An accepted cleanup has already checked the pointer on its proposed
layout and passed the remaining capture and cost checks. Otherwise
[validate the retained map](../src/mir6502/late_cleanup/preservation/pointer.rs)
using the original before and selected programs, counter homes and
configuration. Settle first if another selector becomes active. No
pending decision may reach proof retention, relocation or emission.

The [transaction](../src/mir6502/selection/transaction.rs#L316)
holds the entering linked plan until validation succeeds. Failure,
missing placement or broken history discards provisional decisions
and proofs. Retry once from the entering program with immediate checks.
Work on the discarded branch remains charged. An intermediate alias
can cause immediate selection to decline an edit that would be legal
if a later layout removes the overlap. The surviving layout must pass
the complete pointer validator in either case.

## Boundaries that stay independent

Keep full replay for every unqualified family. The following checks
remain independent of the provisional group.

* [Pointer retention and promotion](../src/mir6502/materialize/pointer_retention.rs)
  consume configuration and counter-home evidence. X forwarding also
  has its own entry-flag requirements. Plain exit summaries cannot
  substitute for those inputs.
* [Row addressing](../src/mir6502/row_address.rs) and
  [SArgs](../src/mir6502/sargs/selector.rs) validate earlier history
  inside their own selectors. SArgs still checks captures against
  the current program. Checked ranges retain their original source
  and operation-indexed projection. A missing projection still fails.
* [Terminal cleanup](../src/mir6502/late_cleanup/mod.rs) must reproduce
  its deletions and recheck current callee contracts.
  [Spill pruning](../src/mir6502/late_cleanup/pruning.rs) must establish
  retirement before using proof-only identities. A missing address
  cannot establish retirement.
* [Whole-image rechecks](../src/mir6502/outline.rs#L493-L564) still
  establish relocation, range projection, protected execution, helper
  and cleanup evidence on the final image. Reusing an eligible history
  entry never waives any of these checks.

## Evidence required to enable reuse

The [standalone study](benchmarks/6502-incremental-rewrite-validation/README.md#work-removed)
confirmed six pointer hits per TN compilation and no register-copy
hits on either development case. Both physical strategies remain
experimental. The register-copy selector and its local placement
proof still run even when history reuse is enabled.

Extend the [Fixed workload replay](../src/mir6502/selection/fixed/workload.rs)
on standalone TN at `$2C00` and full Mr. Robot at `$3000`, both at
`-O2`. Keep incremental callee analysis enabled on both sides. Compare
fresh validation, a shadow mode where fresh validation decides, and
reuse. Select the mode independently of tracing. The fresh checker
must rebuild its facts from the exact inputs without access to the
proposed record or its query log.

Compare every decision in order, including rejected trials, the first
failure and the exact selected result. In shadow runs, independently
observe the fresh validator's reads and check that each is covered.
Inject a missing negative read, then change its answer on a later
layout. Both incomplete coverage and a wrong verdict must be visible.
Exercise disabled, enabled and
truncated journals. Keep one logical `preservation-family` event per
check so the [history audit](benchmarks/6502-incremental-callee-analysis/callee_report.py)
can compare order. Report actual applications and hits separately
from logical requests. Record misses by cause, work on discarded
trials, retained bytes, snapshot copies and time spent checking inputs.

| Focused case | Required result |
|---|---|
| Same immutable pointer decision, moved deferred data | One successful full replay, then a hit. |
| Changed participating set, restored routine or new binding history | No inherited success for the changed decision. |
| Unchanged edited routine, new alias or protected code overlap elsewhere | Fresh validator decides. Preserve its first failure and rollback. |
| Missing address becomes available, or a harmless move changes the recorded inputs | Replay and replace the old record after success. |
| Two invalid decisions, failed link, then a sibling trial | Same first failure, no speculative records visible to the sibling. |
| Corrupted proof, omitted negative read or stale range identity | The independent checker must expose the mismatch even when final bytes happen to match. |

Time untraced releases separately from shadow checks and allocation
probes. Keep a family enabled only with repeatable net savings after
recording, comparing and retaining its evidence. Repeat the
[standalone matrix](benchmarks/6502-incremental-callee-analysis/README.md#standalone-matrix)
at `-O2`, `-O3` and `-Os`. Require the same ordered choices, selected
MIR, proofs, diagnostics, observations, XEX, maps, relocations, listings
and VM outcomes, including the two known Strict practice failures.
Preserve one complete materialization, form selection, layout solve
and encoding. A miss can authorize only the replay already required
by the existing pipeline.
