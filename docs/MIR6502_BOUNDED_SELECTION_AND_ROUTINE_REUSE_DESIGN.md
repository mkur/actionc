# MIR6502 bounded selection and reuse of unchanged routines

29 December 2026 · Enabled · Atari 6502 · Cartridge and standalone

Both changes are on in the common pipeline. The [qualification](benchmarks/6502-bounded-selection/README.md)
found identical XEX files across 189 cases. The full game fell from
93.44 to 26.63 seconds at `-O3` on the qualification host. The 250
lines/s floor remains open. The nested search is a differential control.

**Choose one change at a time against the current winner. Compile only
the parts of each trial whose inputs have changed.** The first rule
limits how many alternatives we build. The second limits what we repeat
inside each build. Both belong in MIR6502.

The two changes have separate qualification criteria. Routine reuse
must preserve every decision. The search changes which alternatives
compete and needs an independent code-quality review.

## Baseline before implementation

The [Mr. Robot audit](benchmarks/6502-mr-robot-compile-time/README.md)
found a large difference between two programs of similar length. These
are release CLI wall times on an Apple M1 Pro, including input and XEX
writing. Lines include the application's included files.

| Program | Lines | O2 seconds | O3 seconds | Core runs O2 / O3 | Time at 250 / 500 lines per second |
|---|---:|---:|---:|---:|---:|
| Mr. Robot practice, standalone | 1,908 | 32.28 | 83.17 | 30 / 102 | 7.63 / 3.82 s |
| Mr. Robot with 22 rooms, standalone | 2,334 | 37.25 | 98.42 | 30 / 102 | 9.34 / 4.67 s |
| TN, cartridge | 2,356 | 3.41 | 3.40 | 3 / 3 | 9.42 / 4.71 s |

Use **250 lines/s as the floor and 500 as the target**. The full game
includes 390 lines of generated data. Keep practice as the primary
throughput check. TN already exceeds the target, including at `-Os`
(3.74 s). Protect its actual compile time and output quality. Use the
current [TN source](../samples/tn/modern/TN.ACT) and its included
`LIB.ACT` at `$2C00`. The two Robot builds use `$3000`.

A core run lowers the program through ABI setup, homes and callee-aware
rewrites. One run can cause several measurements and many branch layout
probes. On Mr. Robot the nested selectors
measured both sides of each change by asking the next selector to choose
again. Four binary decisions produced 16 core runs on the original input.
Direct assignment subsumes one of the decisions, leaving eight runs on
the other input. At `-O3` each side also tries three expansions of the
same leaf in different callers. All lose. The total is
`(1 + 3) × (16 + 8) + 6 = 102`.

The last six runs resume placement or multiplication choices. Together
they cost about 12 seconds even after skipping the rejected early trials.
Both parameter trials on each side save space. We need to make successful
trials cheaper too.

## One owner for selection

Start from verified NIR. Keep the current verification, interface resolution, runtime contracts,
pre-resolution leaf census and staging information. After resolution,
give one driver ownership of the pre-home choices for this input. Separate
two operations that today call each other.

* **Propose** reads the current verified source MIR and produces an
  optional typed edit, the affected IDs, any lowering settings it changes,
  and the family's proof and cost requirements.
* **Evaluate** lowers one fixed choice through the existing
  [core and helper resolution](../src/mir6502/mod.rs), including the
  checks before and after resolution. It can measure that result at the
  requested origin. It has no entry point into proposal discovery.

The selected state owns the resolved pre-home MIR, the exact settings
for core lowering, the resulting [prepared program](../src/mir6502/preparation.rs),
its checkpoint if still valid, and any measurement of that exact result.
Keep resource charges, outstanding safety checks and report data with
this state. The original source, the checkpoint
after preparation and the lowered program serve different consumers.
Never reconstruct one by reversing transformations on another.

Build the ordinary baseline once. Use the existing off settings for each
unselected costed strategy. Preserve mandatory lowering and all unrelated
passes. For example, the call predicate trial changes its argument and
ABI settings together. Indexed address selection can change lowering even
when the source operations look identical. Dispatching a selector and
enabling the selected instruction strategy must be separate decisions.

### A single pass through the choices

Visit families in the original outer-to-inner order. Start with scalar leaf
inlining, then captured bound motion, comparison loops, call predicates,
indexed addresses, copy forwarding, scalar captures and captured byte
comparisons. A family discovers opportunities on the selected source at
its turn. Later families can see wins exposed by earlier ones. No later
decision reopens an earlier search.

1. Skip an empty family without measuring anything. Otherwise retain
   the current winner and form a proposal from that winner. Batch the
   family's independent sites or routines where its rules permit.
2. Verify the edited input, evaluate it once and apply the existing
   family checks against the retained winner. Measure the winner lazily
   and reuse its measurement while it remains intact.
3. If the family already allows partial acceptance, restore rejected
   routines in the **source** proposal and evaluate the reduced batch
   once. Check the entire resulting layout. A second failure keeps
   the winner. All-or-nothing families keep their existing rule.
4. On acceptance move the entire candidate into the selected state.
   Otherwise discard it. No reconstruction of the winner is needed.
   Preserve mandatory errors and their order. A failed optional
   measurement cannot authorize a change.

For example, captured comparisons may retain only participants whose
code and homes satisfy their bounds, with the whole-image and occupied
ZP checks repeated after restoration. Copy forwarding requires a strict
image saving and checks every participant. Do not combine those two
changes into one price that lets a large saving hide a losing rewrite.
Constructor store removal, compaction, payload forwarding and scalar
call or pointer elision each keep their own checks and a named place
in the schedule. They may submit a fixed trial through the same driver.

**This changes the profitability comparison.** In nested search an early decision
can win because of a later rewrite performed only on its proposed side.
The new comparison sees the immediate result of the edit with earlier
choices fixed. It can miss that combination or select a different winner.
Do not silently treat this as an output-preserving refactor. If a
valuable pair needs joint pricing, establish it on the corpus and define
one explicit combined proposal with its own limit and checks. Keep
the current search available for differential testing only. Falling
back to it on a rejected trial would remove the bound.

### A conflict between copy forwarding and scalar captures

A guarded copy freezes the bodies it changes. Check whether any of those
routines contains an enabled scalar capture. A pointer store can also
invalidate the proof that all reads are named, even in a different routine.
Check for pending scalar stores whose removal needs that proof. In either
case retain the qualified copy result while evaluating the scalar batch
against the same input.
Keep the smaller measured image. A tie favors the earlier copy. Each
proposal still has to pass its own gates. Discard the losing report,
witnesses and routine entries. No extra core evaluation or retry is
allowed. This is the only competing pair in this schedule.

### Inlining

Retain the [leaf eligibility, ordering, growth limits and trial counts](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining).
Keep requested groups first. Each policy has 16 slots, including
estimated declines. A rejected expansion charges no growth.

The baseline already belongs to the driver. Expand one caller group,
verify the typed arguments, results and helper correspondence and send
the edited input to **one** evaluation. Use the existing emitted path
comparison, including retained leaf bodies, other routines and helper
correspondence. Charge two or three cycles by relative branch direction.
Preserve the routine order and price the linked proposal once.

Keep the existing automatic growth filter. A further cheap rejection is
worth testing only where an optimistic bound on removable work, including
call and result transport, proves the group cannot meet its goal. Unknown
or close estimates and explicit requests retain the measured trial within
budget. A negative lower bound on cycles saved means uncertainty. It
cannot prove a loss. The six `PLAY.Ladder` results establish the cost
of trying those groups. Boolean leaves remain eligible.

### Work bound

For one resolved input the core count is at most `1 + I + F + R`.
`I` counts inline groups sent to core lowering, `F` counts nonempty
family batches including named follow-ups, and `R` counts their permitted
subset retries. Give each non-inline batch one proposal slot and at most
one restoration slot. Establish the list before selection. A helper,
site, rejected routine or nested callback cannot create a fresh allowance.
Use deterministic counts, never elapsed time or cache hits, to decide
which opportunities get considered.

For the audited game, **if the same groups arise** with no subset retries,
the original side would need one baseline and four family trials, and the
direct side one baseline and three trials. Including the six resumes gives
15 runs at `-O2` and 21 at `-O3` if all six expansions still reach
evaluation. These counts illustrate the bound. Measure elapsed time
separately. Even the audit's 12-run experiment with identical output
took 17.70 s, more than twice the practice budget at 250 lines/s.

## What still needs the whole program

Separate the moment a selector prices an edit from the lifetime of its
safety proof. Charge growth and compare costs at the family's specified
boundary. Keep any required linked-image cost check after final layout.
Before committing another edit, recheck earlier dependencies that the
edit can invalidate. For example, a call predicate rewrite can depend
on the location of a source byte at a particular call. A later change
to another frame can move that byte without changing the caller's MIR.
Re-establish that fact at the new location even within pre-home selection.
If a proof cannot be replayed, reject the conflicting proposal and keep
the valid winner. A new successful verifier run alone cannot establish
an earlier alias or machine-state assumption.

| Boundary | Required behavior |
|---|---|
| [Parameter homes](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#selection-boundary-and-lifetime-rules) | Resume only the winning checkpoint. Preserve every invalidation from an accepted edit, including removal of private stores. Checkpoint loss is permanent for that selection unless a new proof explicitly authorizes placement. Recompute scratch, ABI placement, relocation and physical protection. |
| [Byte products](../src/mir6502/byte_products.rs) | Change only the permitted product settings on the selected placement. A guarded input without a continuation can still require the existing single widened-product rebuild from source. Run a separate bounded schedule with the widened strategy fixed. It cannot start another product search. Specializations requiring a continuation still decline without one. |
| [Direct assignment](MIR6502_PSEUDO_MACHINE_CONTRACT.md#direct-aggregate-assignment) | Keep the control, the proposed batch and at most one weaker retry. Give each the same opportunities and limits. Compare both fully placed, linked images, including old and new storage observations, retained placement and affected path timing. The control cannot donate its decisions to the proposal. |
| [Late selection and emission](MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md) | Keep verification and finalized layout attached to the exact immutable owner. Preserve ordered historical references, late cleanup replay, outlining, branch sharing, rotation, fixups, residence and final layout checks. A fresh or mixed program starts without that evidence. |

Count placement and product resumes separately and add them to the
scheduled core runs. A resume enters [core lowering](../src/mir6502/materialize.rs)
directly. The exceptional widened rebuild adds at most one further
schedule and its placement work per aggregate side. There are at most
three sides including the control. Keep the existing bounded
[callee fallback](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#initial-hardening-boundary)
inside a core run. It cannot reenter selection.

## Reuse a routine only at a defined boundary

The [routine comparison](benchmarks/6502-mr-robot-compile-time/README.md#most-routines-are-structurally-identical-across-alternatives)
found 165 distinct inputs in 10,098 routine visits at `-O3`. Yet 100 of
102 whole input routine lists differed. Of 99 routines, 87 never changed
at entry to the initial trials. These figures bound the opportunity.
The relevant equality test happens **at the point of reuse**, after
earlier transformations have run and all external inputs are known.

### First reusable work

Start with the per-routine prefix in [`materialize_core`](../src/mir6502/materialize.rs).
Both fresh and resumed builds must first establish the current helper
inventory, scratch reservation, ZP assignments, ABI prologues, initial
planning layout and [private Boolean inputs](../src/mir6502/analysis/boolean_returns.rs).
Honor the different preparation already done for a resume. Keep all of
these whole-program decisions outside the reusable step.

Take the routine just before `select_aggregate_copies`. Run through CFG
normalization, arithmetic narrowing, constant selection, pre-home
canonicalization and exposure of zero-extended inputs. Stop before
`fuse_adjacent_divmod` can change the shared helper list. The step accepts
only the following explicit inputs and returns a transformed routine
with its ordered reporting data.

| Input | Equality required for reuse |
|---|---|
| Stage and routine | Same boundary and `RoutineId`, then exact typed `MirRoutine` equality including blocks, operands, effects, frame, bindings and machine references |
| Target settings | Same runtime, origin, goal and effective lowering configuration, including selected ABI and product settings |
| [Planning layout](../src/mir6502/materialize/layout.rs) | Exact `MaterializeLayout` equality, including globals, statics, widths, descriptors, backing, all routine storage and ordinary-storage bounds |
| Private input analysis | Same enabled state and exact set of private input facts consulted by the step. Start with the entire set. |

Compare shared immutable context once per pair of trials. Check each
routine against that context. Begin with ordinary structured routines.
Bypass any step that consults additional state until that dependency is
an explicit input. In particular a machine block ID does not describe
the referenced block. Exclude opaque machine dependencies from the first
scope. A digest may accelerate a miss. Only typed equality authorizes
a hit. Never use printed MIR, routine names, trace IDs or source text.

On a hit, supply an independently editable copy of the successful result
and reproduce its selected statistics in normal routine order. Continue
with helper collection, instruction selection and home assignment.
On a miss, run the same function and retain only a complete success.
Do not cache errors, verifier success, missing measurements or decisions.
The assembled program still passes every required phase check.

### Reuse across edits and placement

Consider a proposal changing one caller. An unchanged sibling with the
same prologue, layout and private inputs can reuse that prefix. An
unchanged callee that loses a private parameter because an address now
escapes must miss. Moving an unrelated parameter to ZP can shift every
later frame. Exact layout comparison will conservatively miss even when
the saved routine never reads the shifted object.

Measure these misses separately on initial runs and on the six resumes.
If whole-layout differences dominate, narrow the input at the **consumer**.
For example, isolate temp liveness on an immutable routine before home
assignment, or give one lowering step a typed view of just the storage
facts it can query. A narrower view must cover every possible read,
including failed lookups, absence, overlapping ranges and ordering.
Recompute the view for the new trial. Incomplete coverage requires a
miss. The [layout census](benchmarks/6502-core-layout-census/README.md)
can identify promising steps but omits some queries and cannot certify
reuse.

Extend the reusable work only where measurements justify it.

* **Helper-producing lowering** must preserve ordered helper requests,
  configuration, fresh IDs and all side effects. Include any incoming
  helper state the step reads and replay its exact changes in routine
  order. Rebuild the program-wide declarations and resolve them normally.
* **Home analysis and local rewrites** require the exact MIR at that
  stage. Keep liveness, widths, CFG and use-def information with that
  input. A changed terminator, spill remap or binding can invalidate it
  even when the source-level computation is unchanged.
* **Callee-dependent work** stays fresh initially. Rebuild summaries
  and perform the existing compatibility checks. A future step using
  summaries would need all current entry, exit, memory, machine and
  physical facts it observes, including unknowns and transitive effects.
  A changed callee can invalidate an unchanged caller. A changed caller
  can invalidate callee entry facts. Keep checked and conservative
  attempts separate.

No routine result carries physical authorization, a placement checkpoint,
an emission, branch distances or a proof that a previous winner remains
profitable. A new origin or layout requires fresh evidence at the
existing owner. [Early leaf loop selection](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md)
eliminates the `PublishSlot` fallback separately. The
[compiler performance refactor](MIR6502_COMPILER_PERFORMANCE_REFACTOR.md)
covers allocation inside effect classification and reuse of analysis facts.

### Ownership and memory

Scope reuse to one compiler invocation. Keep at most one successful
input/result pair per participating routine and stage in the selected
state. A proposal borrows unchanged entries and owns only replacements.
Commit replacements with the winner or discard them on rejection. While
comparing aggregate images the proposal may read the control's immutable
entries through the same equality checks. Never transfer its policy or
proofs. Drop unused entries when their owner can no longer be consulted.

Avoid a copy of the whole program per cache entry or per trial in the
history. Skip retention when no sibling trial or continuation can use
the result. Count retained bytes, comparison and copy costs, and process
peak memory. Eviction or disabling reuse must affect only compilation
work. Benchmark this against the [previous decision to defer longer-lived
caches](benchmarks/6502-post-layout/README.md#priorities).

## Observability and qualification

Use the same driver for the applicable stages of executable generation
and materialized inspection. Preserve their existing differences in
placement and finalization. Keep all three [optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md)
and the same limits on both runtimes. Improvements in both size and
speed stay in the common pipeline. No new optimization level or
compilation-effort flag is needed.

Count actual core evaluations by reason, including baseline, family,
inline, subset retry, placement, product resume and product rebuild.
Count checked-tail retries, emissions and layout probes independently.
Record routine requests, actual executions, hits, misses by dependency
and skipped work by stage. Keep aggregate counters working when the
[trace](MIR6502_PHASE_TRACING.md) truncates. Report the reason for an
estimated decline separately from a measured rejection.

Do not publish speculative statistics. A hit can emit a reuse event
with the current attempt's identity. It cannot claim an analysis ran.
If a detailed report needs information that was not retained, replay the
fixed winning choices with fresh diagnostics, without opening selection
again. Permit at most one such replay of the selected path per output
request and count its work separately. Trace limits, reporting and
cache state cannot select different code.

### Separate the two decisions

Keep the current nested driver as a test reference during qualification.
Compare four configurations on identical inputs.

| Search | Reuse | Question |
|---|---|---|
| Current | Off | What is the reference cost and selected program? |
| Current | On | Is reuse transparent even with the original nesting? |
| Bounded | Off | Which choices, costs and outputs change because of scheduling? |
| Bounded | On | What is the independent saving after removing nested work? |

**Reuse must be exact within either schedule.** Compare selected MIR,
helper order, checkpoints and invalidations, decisions, diagnostics,
XEX, listings, maps and relocations. In differential tests recompute
hits and compare intermediate results and reporting data. Force misses
by changing one dependency at a time, including a different caller,
an absent binding, a moved descriptor, a helper, origin, runtime, goal
and product policy. Exercise rejected proposals, partial restoration,
failed verification, conservative replay and truncated traces.

**Scheduling needs a separate quality decision.** Use synthetic inputs
with several independent binary choices to demonstrate additive work.
Include a pair where one edit exposes another, a batch with a losing
participant, both inline policies, successful and rejected placements,
a guarded product rebuild and the weaker aggregate retry. Prove that
no evaluator can start another search. Compare the same revision's
[62 benchmark images](benchmarks/6502-release-quality/cases.csv) under
all three goals. Add the current variant game and the full 22-room
build explicitly. The historical corpus alone misses the regression.

Require byte identity on the primary Robot and TN builds for the first
adoption. Investigate every other difference by selector, linked bytes,
occupied end, ZP, affected path cycles and runtime behavior. Preserve
requested inline wins and existing size and speed contracts. Block
default adoption on unexplained differences, lost required wins or
correctness failures. Keep a safe independent reuse improvement eligible
even if the new schedule needs revision.

Use alternating warmed release runs on the same host without concurrent
builds, listing or tracing. Record source fingerprints, line counts,
output identity, wall and CPU medians, variation and peak RSS. Confirm
that each added reuse boundary pays for its comparison and memory
cost after scheduling changes. Protect TN and small programs against
regressions. Report the remaining gap to **250–500 lines/s** even when
the work bound holds. If the floor remains out of reach, profile the
remaining placement, callee and cleanup work before expanding reuse.
