# MIR6502 phase tracing

`actionc-emit` can record the actual full code-generation run without changing
its optimizer settings, reporting mode, emitted output or compilation schedule:

```sh
mkdir -p build/traces
cargo run --bin actionc-emit -- --profile modern --backend mir6502 \
  --emit-listing --trace-mir6502 build/traces/tn \
  --trace-routine FormatDirectoryRow --trace-routine SetWin \
  samples/tn/modern/TN.ACT > build/traces/TN.asm
```

The destination must not exist; its parent must exist. Repeat `--trace-routine`
with exact routine names or IDs such as `r12`. Selectors refer to routines in
initially lowered MIR, before generated helpers and inlining. An unknown or
ambiguous selector is an error. Omitting selectors records every routine.
Filtering affects diagnostics only. In the manifest, `selected_routines` is the
resolved selector set; an empty set without filter errors means unfiltered. The option belongs to `actionc-emit` and
requires full MIR6502 generation; other backends and early IR dump modes are
rejected. Existing peephole-report settings remain independent.

The bundle contains:

- `manifest.json`: schema version, effective backend configuration reference,
  source/compiler identities, completion status, work counts, detail budget,
  final snapshot and successful final layout references.
- `events.jsonl`: append-only event IDs, attempt IDs and typed diagnostic facts.
- `snapshot-NNNNNN.mir`: existing MIR text for each captured snapshot.
- `home-summary.json`: final explicit accesses, physical placements and references
  to home demand, remaps and cleanup outcomes in the journal. Access-count
  changes across the returned outer pipeline identify later consumer removal.

Identities use FNV-1a for diagnostic correlation, never optimizer proofs or
cache keys. The qualification harness uses SHA-256 for artifact checks. The
root source identity covers decoded source; the backend NIR identity also
reflects included input. No timestamps or absolute output paths are recorded.

The default detailed journal budget is 32 MiB. `--trace-max-bytes N` overrides
it, including zero for a metadata-only truncated run. The budget measures encoded
records, including snapshot text, rather than allocator/RSS usage. One record
is constructed at a time. After truncation, detailed collection stops while
bounded completion metadata and work counts continue. The derived summary
has a separate 256 KiB output cap and identifies an omitted index explicitly.
Large bundles belong under ignored `build/`.

A manifest distinguishes `complete`, `truncated`, `compilation-failed`,
`filter-error`, `trace-write-failed`, and unfinished `incomplete` runs. A failed
write is a CLI error; recording its failure status is best effort if the
filesystem itself is unavailable. Frontend failures also leave a failed manifest.
A partial trace is useful for inspection but does not qualify a diagnosis.

For [loop register selection](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md),
`core-loop-registers` records the routine ID, stage (`early` or `late`) and
`selected` count. Match events by attempt to `core-callee-first-publication`
and `core-callee-scope-selected`. A `core-callee-contract-declined` reason
of `leaf-loop-layout` or `leaf-loop-bindings` identifies a changed input to
early selection. The work counters `core_loop_registers_early` and
`core_loop_registers_late` include discarded attempts. Check
`core_callee_scope_fallbacks` for retries and the optimization statistic
`register-carried-induction-selected` for conversions retained on selection.

Optimized executable generation now includes `late-private-store-cleanup` after
T10 checked-range retention. Its input/proposed/returned snapshots and
`late-cleanup-result` distinguish accepted savings from rollback;
`late-cleanup-store-retained` explains physical read blockers. The historical
stage name also covers the byte-producer extension. Accepted outcomes report
`removed_stores` and `removed_producers` separately; removed MIR operations are
not themselves an emitted-byte saving. Final cost decides acceptance. Logical
discovery, physical deletion, final-placement replay and earlier-decision validation have
separate diagnostic scopes. See the [cleanup contract](MIR6502_LATE_CLEANUP_DESIGN.md).
The opt-in `late-spill-pruning` transaction reports candidate, unreferenced and
removed spill counts separately. Its `late-spill-pruning-result` records core
allocation, exposure, physical placement and earlier-proof rejection reasons.
A rejected allocation experiment retains the accepted store/producer cleanup.
`--trace-core-layout` adds an opt-in planning-address census. `core-layout-round`
events associate observations with actual applied rewrite rounds; they are
conservative envelopes that can include rejected-candidate queries. Queries
outside the shared drivers produce `core-layout-unattributed` events. Neither
kind is proof metadata. Check `core_layout_census.status` as well as the overall
trace status before interpreting coverage. See the
[census contract](MIR6502_LATE_CLEANUP_DESIGN.md#core-allocation-dependency-census).
The historical materialized-MIR dump still ends before T10 and terminal cleanup;
the exact `pre-emission` snapshot includes all selected terminal work.

## Optimization goals

The `outline-sharing` event reports the extra groups competing alongside
address recipes, stable first sites, redirect counts, overlaps and the
combined estimate. The `windows` and `unprofitable` counts are in tail,
leaf and final-call order. They count occurrences before overlap
resolution. Each binding identifies its group, site and any stack
witness. A retained ending keeps its original ranges. The
first redirected operation owns the jump. Remaining operations and the
consumed terminator have empty ranges at its end. The linked decision
continues to use the `address-outlining` selector.

Use `-Os`, `-O2` or `-O3` on a full MIR6502 generation. The
`goal-comparison` event identifies the goal and selector, signed
candidate-minus-control image delta, exclusive allocation ends,
timing evidence, proposed and committed growth and decision reason.
`Faster(n)` records a conservative saving. `NoWorse` certifies no
regression. `Uncertain` gives no timing guarantee. A missing measurement
cannot establish equivalence.

In size builds `outline-discovery` reports `candidates`, `unsupported_recipe`,
`physical_mismatch` and `no_stack_witness`. The latter sums three counts.

* `owner_rejected` covers an unsupported caller, entry or stack effect.
* `missing_call` means no dominating direct call or qualifying later
  call exists in the reachable block.
* `invalid_linked_call` means the linked call, relocation or intervening
  instructions failed verification.

`eligible` counts sites that passed the individual checks, including
singletons. `groups`, `sites`, `later_sites` and `estimated_saving` describe
the combined proposal. The ordered `bodies` array reports `kind`
(`Scale2` or `Copy`), private label, global ID, pair base, site count and
estimated saving for each group. `outline_trials` counts finalizations,
including rejected ones. Look for one `goal-comparison` for the whole
linked image. A failed emission reports its reason on `attempt-end`.

For example, [TN cartridge](benchmarks/6502-address-outlining/README.md)
selects 33 sites across four groups. Six sites rely on a later original
call. The estimates sum to 263 bytes and the linked delta is −262 bytes,
relative to the image entering outlining.

The materialized MIR still contains the original operations. For a copy,
the first operation's `emitted-range` covers the three-byte call and the
next three have empty ranges at its end. For an indexed address, the
operation range includes the index producer and the call. Look for
`ACTIONC.OUTLINE.Scale2` and `ACTIONC.OUTLINE.Copy` in the listing and map.
Additional bodies of each kind have numeric suffixes starting at `.2`.
Follow the selected snapshot through loop layout and rollback.

## Scalar inlining

Join events within one inlining attempt by caller and callee IDs. The
group's `goal-comparison` follows its layout and timing records and
precedes `inline-selection`. Each group receives at most one linked price.

- `inline-growth-estimate` reports the automatic allowance and predicted
  growth. A null estimate passes the group to measurement. Requested
  groups bypass this filter.
- `inline-expansion` records the proposed form (`value`, `constant` or
  `boolean`). Each direct route gives the original call block and
  operation, unsigned comparison, literal and operand order, leaf
  return block (null for a Boolean outcome), exact byte, selected
  successor, public slot and proposed write. A retained write records
  the first observation blocker and its MIR location.
- `inline-layout` reports caller sizes, signed image change and exclusive
  occupied ends. The charge is the larger of positive caller growth and
  positive image growth. The `branch_timing` value `untaken-2-taken-3`
  excludes page alignment. There are no inline placement trials.
- `inline-path-cost` compares the old minimum with the new maximum.
  Each visited exit reports both ranges, ordered calls, the signed
  `independent` bound, `proof` and credited `saved` cycles. An `unchanged`
  proof cancels equivalent work. A `masked-prefix` proof compares the
  suffixes of the same taken and untaken cases separately and credits
  the smaller saving per exit. `inline_paired_states` counts charged
  instruction pairs across comparisons. The legacy `penalty` is zero.
  The balanced minimum is four cycles per executed site.
- `inline-path-balance` follows a local miss on a complete acyclic graph.
  Each reachable `class` (site or bypass) has a `minimum_saved` and a
  separate minimum `balance` after site charges. The block IDs in `path`
  witness the limiting balance. `inline_graph_edges` counts the graph
  work submitted, capped at 4,096 per comparison. If that proof cannot
  run, `inline-balance-unavailable` leaves the local decision in force.
- `inline-timing-blocked` records a failed correspondence or incomplete
  walk, with the available block, exit and ordered calls. A
  `helper-mismatch` identifies failed kernel, ABI or target correspondence.
- `inline-selection` gives the group decision. A proposed write omission
  affects the emitted image only if its expansion wins and survives the
  enclosing selectors. Zero credited cycles with `Uncertain` gives no
  timing guarantee.

The work counters `inline_observation_queries`, `inline_observation_points`
and `inline_observation_callers` count distinct successor queries, visited
program points and lazy reverse call indexes built across groups.
See [direct return examples](benchmarks/6502-direct-returns/README.md)
and [standalone exit costs and limiting paths](benchmarks/6502-inline-profitability/README.md#decisions-at-the-inline-selector).

## Reading evidence

Attempts form a tree, not a linear list of optimization passes.
Starts labeled `context` group child work and inherit their completion from the
parent; starts labeled `attempt` have their own completion record. Nested successes
remain speculative until selected by every parent. Selection records carry
accepted/rejected routine IDs; returned snapshots show the actual composite
program after rollback. Equivalent source snapshots are explicitly labeled
as equivalent, rather than guessed to be the unique supplier.

An operation coordinate belongs to its snapshot, or to a driver invocation plus
its generation. A generation number alone is insufficient. Home IDs belong to a
routine and representation; coloring may put distinct values in the same home.
Follow typed remap records for exact correspondence. Changes without operation
maps are comparisons between snapshots, not persistent operation identity.

`compat-spill-stop` observes the compatibility scan's actual short-circuit path.
`home-definition-reader` identifies the first reader outside the queried deletion
window. `rewrite-blocked` preserves the proof's typed reason. None of these
records runs a new proof or makes a rewrite eligible.

`emitted-range` associates final MIR operations and terminators with offsets
from the emission origin. Empty ranges are explicit, including suppressed loads
and tail-call terminators. They establish that an operation emitted no bytes;
they do not establish general deadness. `final-home` uses the final emitter's
own layout, including declarations with no explicit accesses. Final layout is
qualified by successful relocation and output construction in the manifest.

Executable placement trials can contribute several complete emissions to the
journal. The manifest's `final_snapshot` and `final_layout`, together with
`final-artifact-selection`, identify the selected artifact, including rollback
to an earlier emission. Filter `emitted-range` and `final-home` by that snapshot
ID. The home summary performs this join for final placements and zero-byte
reads; speculative records remain available as history. A missing snapshot after
trace truncation is never replaced by an earlier trial's ID. This selection uses
the existing emitted artifact and does not request another emission.

The [loop layout selector](MIR6502_LOOP_LAYOUT_DESIGN.md) runs after
image selection. Each `loop-layout-price` gives the routine and header
IDs, old and proposed orders, entry cost and least saving per trip.
A null `trips` means the count is unknown. A `loop-layout-refusal`
records a declined candidate, including a conflict after pricing.
`loop_layout_trials` counts grouped emissions and is absent when no
group runs. The single `loop-layout-group` event gives the outcome,
any rejection reason and the verified costs for each accepted site.
The selected snapshot still identifies the winner after a rollback.

Parameter placement has two bounded trials: leaf selection and the optional
terminal parameter-to-argument handoff. `parameter_home_trials` counts both;
`parameter_argument_handoff_trials` identifies the handoff subset. Its
`parameter-argument-handoff-result` records final acceptance or fallback relative
to the selected leaf artifact. An empty candidate set records a skipped stage
and adds no continuation. Follow final artifact identity after either trial;
an accepted leaf result is not necessarily the final selected executable.

Zero explicit reads, opaque effects, and zero emitted bytes are separate facts.
The summary retains attempt IDs and does not count speculative removals as final
savings. Use final snapshots and selection records when following its references.

The API is additive: `mir6502::generate_output_with_trace` takes a caller-owned
`Mir6502Trace`; existing entry points use a disabled context. The backend chooses
no filesystem paths. Work counters cover actual core materializations, pipeline
attempts, emission invocations and inner probes. Analysis-build counts cover the
instrumented shared local rewrite drivers, not every compiler analysis.

Use `selection_schedules` to count independent pre-home searches. Each
bounded schedule has one `core_entry_baseline`. Add `core_entry_inline`,
`core_entry_family` and `core_entry_restore` for actual proposals and
subset retries. `selection_batches` includes the named
`selection-refinement` slots.
`selection_winner_reuses` and `winner_cost_reuses` avoid a new evaluation
and a repeated cost request respectively. `copy-scalar-choice` resolves
two competing proposals on the same baseline. Read it after the
individual eligibility decisions.

`core_entry_placement` and `core_entry_product` count continuations.
A product rebuild from source instead opens its own schedule. The sum
of `core_entry_*` counters equals `materializations`. The nested test
control charges `core_entry_reference` for its pre-home evaluations.
Aggregate sides and enclosing attempts overlap those counts. A callee
fallback can do additional work inside a single entry. A zero event
budget keeps the work counters, including when a detailed trace truncates.

A `work` event names the counter at the point work starts. Its attempt
identifies the immediate caller. Follow parent attempts for the surrounding
selection. Paired `work-begin` and `work-end` events bracket synchronous
callbacks that share a caller's trace, such as a product resume. They carry
no additional build charge. The [standalone audit](benchmarks/6502-selection-and-layout/README.md#where-the-work-went)
joins these records and checks them against the manifest.

- `form_selection_passes` starts the all-routine loop inside its core entry.
  Count one build for the pair. A failure before the loop still costs a core
  entry. `routines_lowered` counts entries to the loop body including hits.
- `selector_measurement_requests` includes `selector_measurement_hits`.
  A miss starts an emission or a `selector_plan_measurements` attempt
  in the [X-forwarding experiment](benchmarks/6502-selection-and-layout/README.md#first-planned-measurement).
  An emission may fail verification before
  `layout_solves` starts. `layout_iterations` counts deferred storage rounds
  and `relaxation_iterations` counts branch rounds within them.
- `plan_coverage_checks` counts admission checks. `x_plan_unsupported`
  counts trials routed to ordinary emission before planning. Each
  `plan_form_passes` entry charges a whole-program selection. A
  `plan_layout_solves` entry covers the following `plan_layout_iterations`
  and `plan_relaxation_iterations`. `plan_region_visits` includes tentative
  positions for `plan_shortening_trials`. Deferred address checks and
  changed block selections increment `plan_dependency_visits` and
  `plan_reselected_blocks` respectively. The `plan-evidence` event reports
  lengths, occupied end and fixup count. `plan-branch` gives payload offsets
  and taken and untaken cycles. `plan-declined` records a failed solve.
- `sizing_walks` includes every `inner_emission_probes` visit, including
  extra branch probes. `byte_encodings` starts the output walk, even for
  speculative results. `code_regions_visited` sums routine basic blocks
  across both kinds of walk. The `regions` field splits that total by walk.
  The selected `final-layout` reports the exclusive `occupied_end`.
- Replay counters cover earlier late decisions, cleanup deletions, relocation
  checks on placement, products and sharing, and spill evidence. Fallback
  sites distinguish a conservative callee retry, an aggregate layout retry,
  a missing product checkpoint, an index-only row retry and exhaustion of
  branch relaxation. Inspect the work site and its enclosing selection before
  charging any further build.

At the [routine boundary](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#first-reusable-work),
`prefix_requests` equals `prefix_hits` plus `prefix_executions`. Executions
include bypasses. A `prefix_miss_*` records the first failed dependency.
A layout miss can also hide a changed routine. `prefix_bypass_machine`
counts routines with opaque machine dependencies. The cumulative
`prefix_retained_bytes_min` counts newly retained routine structures
and their block, operation and temp arrays. It excludes nested storage
and allocation overhead. For peak process memory and isolated timing
see the [qualification](benchmarks/6502-bounded-selection/README.md).

Within a late selector, cost and physical map requests for one immutable
program at one origin can share a successful measurement. A reuse adds no
emission attempt and increments neither `emission_invocations` nor
`inner_emission_probes`. Each physical view still resolves the requested
references and increments `source_storage_inventory_builds`. A restored
candidate starts with a fresh measurement. When comparing traces across
this change, follow the selection and snapshot links as in the
[production comparison](benchmarks/6502-selector-reuse/README.md#equivalence).

See the [implementation plan](archive/implementation-plans/mir6502/MIR6502_PHASE_TRACING_IMPLEMENTATION_PLAN.md) and
[pipeline audit](archive/reviews/MIR6502_OPTIMIZATION_PIPELINE_AUDIT.md) for boundary ownership.


The word-result destination proof also emits
`ordinary-range-outside-zero-page`. This is a declaration/extent/budget result,
not a numeric predicate: its input address is null because no address was
queried. Count `address-query` events separately when measuring numeric layout
dependence. Unsupported shapes can emit a false structural observation followed
by explicit address queries. Round envelopes still include rejected candidates.


Pointer candidate scopes add an optional `candidate` key to observations and a
`candidates` array to `core-layout-round`. Keys contain family/block/start; each
shape records its exclusive end and latest exact driver outcome (`candidate`,
`overlap-rejected`, `applied`). `shape-only` and `no-shape` are not accepted plans.
The containing attempt/routine/generation forms the rest of the identity. SSA
prefix queries have no candidate key and remain shared analysis. These scopes
cover local gates only; inherited facts and parent selection still matter.
`fits-fixed-zero-page-pair` records a resolved pointer-pair choice. Structural
bounds observations remain separate from numeric queries.

With both spill pruning and the layout census enabled, a rejected core allocation
can emit `core-allocation-movement`. It links the baseline/proposed snapshots and
reports whole-program planning-frame changes, including later routines regardless
of routine-detail filters. Its own `delta.status` and `delta.omitted` must also be
checked: detail is capped at 2,048 changes. Counts include alias views and are not
unique physical objects or byte savings. No candidate emission or proof replay is
performed by this diagnostic. Candidate attribution additionally covers local
selectors for direct fixed-pointer placement, direct word-to-indirect copying
and word-array value staging; shared structural analysis remains separate.

## Wide argument capture

The `sargs` selector reports the first refusal or acceptance of each
candidate group in `sargs-link`. When the provisional plan contains a
direct entry, `sargs-direct.outcome` records `fast` for the shared
whole-image proof, `joint` for the [additional proof](MIR6502_SARGS_DIRECT_STORES_DESIGN.md)
or `staged` when the selector retries the choice with direct stores disabled.
`initial` gives the shared refusal. On fallback, `refused` gives the
reason and `owner`, `site` and `byte` locate a known observation. A
`return` site denotes a promised result. An unsuccessful staged choice
keeps the generic helper.

`sargs-entry` records only the chosen proposal's owner, form, copy
bytes and normal-return cycle bounds including the call. `sargs-size`
records measured packaged bytes before and after the proposal.
`sargs_trials` counts proposals sent to emission across all selector
inputs. The selected image's `sargs-final` records identify the actual
static entries, including generic cartridge calls. Dynamic visits come
from [VM measurements](benchmarks/6502-sargs/README.md).
