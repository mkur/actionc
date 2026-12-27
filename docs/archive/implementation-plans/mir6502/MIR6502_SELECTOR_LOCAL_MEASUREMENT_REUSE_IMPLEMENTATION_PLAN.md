# MIR6502 implementation plan for selector-local measurement reuse

22 December 2026 · Implemented · [Design](../../../MIR6502_EMISSION_MEASUREMENT_DESIGN.md)
· [Study results](../../../benchmarks/6502-emission-study/README.md)
· [Production results and reproduction](../../../benchmarks/6502-selector-reuse/README.md)

**Make one successful emission serve the cost and placement questions about
one immutable candidate in one late selector.** Preserve discovery, the order
of legality checks, candidate filtering, replay, diagnostics and the selected
executable. Commit each of the three slices separately.

## Targets and reference

Use the study published in `5a50e73f` as the reference. Before editing, save
the source identity, a release compiler and the selected outputs from the
actual implementation checkout. Keep clean and workspace comparisons separate.
Their [Robot images differ](../../../benchmarks/6502-emission-study/README.md#controls).
Use the same inputs, options and origins on both sides of each comparison.

| Optimized build | Before | Slice 1 | Slice 2 | Physical maps throughout |
|---|---:|---:|---:|---:|
| Mr. Robot practice, standalone $3000 | 101 / 808 | 83 / 664 | 51 / 408 | 48 |
| TN, cartridge $2C00 | 80 / 480 | 56 / 336 | 38 / 228 | 32 |

Each pair counts **actual whole-program emissions / inner layout probes**.
These are regression targets for the measured inputs. Reconcile any drift
against the [request ledger](../../../benchmarks/6502-emission-study/requests.csv)
before attributing savings. Keep the 11 / 8 emissions outside the late
selectors, four / two late pipelines and all original selection decisions.
There is no production work limit tied to either sample.

The [study prototype](../../../benchmarks/6502-emission-study/measure.rs) intercepted
logical requests, cloned emitters and still finalized them on hits. In
production answer the caller directly from a successful measurement. Count
`emission_invocations` and `inner_emission_probes` only where emission and
probing actually run. Never manufacture an emission attempt for a hit.
Keep physical inventory counts attached to actual map construction.

## Slice 1 — Reuse finalized costs in strict size checks

Start with [word-load sharing](../../../../src/mir6502/materialize/word_load_sharing.rs).
Its [seven-request example](../../../benchmarks/6502-emission-study/ACCOUNTING.md#seven-requests-two-inputs)
is the positive control. Apply the same rule to the other four callers.

1. Keep the existing [`PreEmission`](../../../../src/mir6502/pre_emission.rs) borrow
   and origin as the identity of each baseline and trial. Within the selector,
   keep its successful [`Cost`](../../../../src/mir6502/materialize/address_values.rs)
   beside that input. Use a private owner or local values. No shared cache,
   program hash, pointer lookup or full-program clone is needed.
2. Keep the initial baseline and proposal measurements and local filters.
   When every affected routine survives, move the trial and its cost together
   to the final check. On restoration, end the borrow before editing MIR,
   drop the trial cost and start a fresh owner. Measure that mixed candidate
   once at the original final cost check, after its required proofs succeed.
   Preserve each caller's existing empty-set and failed-measurement behavior.
3. Derive the strict packaged comparison from those two **successfully
   finalized** payload lengths. Put a crate-private length helper beside
   [`format_load_file`](../../../../src/codegen/output.rs) and test it against real
   packaging. Today's single-segment XEX adds twelve bytes. Keep that
   format knowledge in the writer. Compare like formats and keep the real
   packaging path wherever length alone is insufficient. Preserve the
   separate local non-growth and strict final saving tests, including ties.
4. Remove redundant production `image_size` requests from the five
   selectors. Keep an independent full-emission and packaging oracle in
   tests. Avoid unrelated signature cleanup. Preserve the real byte paths
   for [inline costing](../../../../src/mir6502/materialize/inlining_cost.rs), placement,
   byte products, late cleanup and final artifacts.

| Strict selector | Checks to preserve after filtering |
|---|---|
| [Word load sharing](../../../../src/mir6502/materialize/word_load_sharing.rs) | Replay the surviving routines against the baseline accesses and recheck exit facts |
| [Pointer load sharing](../../../../src/mir6502/materialize/pointer_load_sharing.rs) | Preserve physical replay and the surviving routine checks |
| [Pointer byte plus one](../../../../src/mir6502/materialize/pointer_byte_plus_one.rs) | Rebuild the ordered read proofs without introducing a physical map |
| [Argument X forwarding](../../../../src/mir6502/materialize/argument_staging/x_forwarding.rs) | Preserve the entry-target set, precise flags, bitwise policy and exit checks |
| [Argument staging](../../../../src/mir6502/materialize/argument_staging.rs) | Restore rejected routines in both the proposal and replay, retaining eligibility |

The study exercised four strict selectors. Ordinary argument staging uses the
same pattern but had no entries in the 28-build prediction table. Give it a
[direct regression](../../../../src/mir6502/materialize/argument_staging_tests.rs).

**Exit checks.** Remove 6 / 8 repeated costs and 12 / 16 image emissions.
The successful two-routine [word-sharing test](../../../../src/mir6502/materialize/word_load_sharing_tests.rs)
should still save 12 bytes and now charge four emissions. A partial selection
that reaches the final comparison can use five. Charge `Work` and the
`word-load-sharing-additional-emissions` statistic only when starting real
work. Preserve the hard safety guard and test exhaustion separately. Cover
all accepted, all rejected, mixed restoration, equal size, unknown cost and
failed relocation. Exercise both runtimes and more than one origin. Verify
the writer helper for empty and nonempty payloads and an actual linked image.

## Slice 2 — Share a measurement with physical map requests

Keep the [emitter](../../../../src/mir6502/emit.rs) responsible for converged placement,
instruction choices, ranges and patch validation. Keep acceptance rules in
MIR6502. Implement the two request orders below behind a selector-local API.
Use the same emission and map-building code as the ordinary path.

| First use | Retain on success | Later use |
|---|---|---|
| Map for discovery or replay | Finalized payload length and existing block ranges | Derive the local cost lazily from those ranges and the borrowed frame |
| Cost for a candidate that may need replay | Cost, converged object layout with final code extent, typed machine ranges and required source ranges | Resolve the requested witnesses and build the physical view once without re-emitting |
| Cost only | Finalized cost | Compare sizes directly |

1. Split physical map construction out of `emit_input`. Supply the actual
   program, converged layout and the caller's ordered reference programs.
   Preserve storage intervals, source storage, runtime high water, ordinary
   data ownership, ZP lanes and resolution of removed accesses. The ordinary
   emission path must use the same builder. Leave its diagnostic order and
   final-artifact tracing intact.
2. Capture machine block ranges by routine and block ID during the final
   instruction walk when a later map is possible. Today recording depends
   on `storage_layout.is_some()`, which is false on the cost-first path.
   Preserve the exact source execution ranges required by word sharing and
   pointer retention. Keep the other consumers' existing protection rules.
   Do not infer identity from display names or range lengths.
3. Publish evidence only after verification, converged emission and
   `finish_with_relocations` succeed. Move out the needed facts, then drop
   bytes, patches and unused metadata. Do not retain an emitter, clone the
   program, or eagerly aggregate routine costs for map-only discovery.
   Of 543 observed owners, 281 only requested a map.
4. Extract the existing routine-cost calculation without changing it.
   Sum final block lengths by routine ID. Keep spills and eligible parameter
   and local storage sizes as a **separate** non-growth test. Preserve
   missing-ID rejection. Executable cost uses different home accounting.
   Never substitute it for the local filter.
5. Apply sharing to the mixed callers from slice 1, then to the remaining
   map consumers below. Rebuild a view for different witnesses from retained
   facts, or use ordinary emission if those facts are unavailable. A cached
   placement cannot authorize a replay, a callee fact or an exit proof.

| Caller | Required reference behavior |
|---|---|
| [Record bases](../../../../src/mir6502/materialize/record_bases.rs) | Map the baseline against itself and the candidate against the proposed program |
| [Register copies](../../../../src/mir6502/materialize/register_copies.rs), ordinary staging, X forwarding and pointer load sharing | Resolve baseline accesses using the candidate placement for replay |
| [Pointer retention and promotion](../../../../src/mir6502/materialize/pointer_retention.rs), [checked ranges](../../../../src/mir6502/materialize/pointer_retention/checked_ranges.rs) and word sharing | Resolve baseline accesses and protect execution ranges, including machine payloads and embedded initializers |

**Exit checks.** Remove another 32 / 18 emissions without reducing map or
replay coverage. Word sharing now charges two emissions on full acceptance
and at most three with restoration. Count a discovery-only map once and an
ineligible batch zero times. Add differential tests for both request orders,
a removed reference, two witness sets for one placement, machine ranges,
deferred storage movement, branch relaxation and a changed origin. Compare
the complete typed physical view and cost with fresh uncached computation.
Exercise failed verification and fixups twice to prove failures are never
published. Preserve the TN register-copy decline before cost construction.

## Slice 3 — Qualify the implementation and publish the comparison

- Extend [trace tests](../../../../tests/mir6502_phase_trace.rs) and the existing
  [work-budget checks](../../../../src/mir6502/materialize/word_load_sharing_measurements.rs).
  Compare ordered selector decisions, accepted and rejected routine IDs,
  intermediate and winning MIR, rollback and final proofs. Fewer emission
  attempts can renumber trace IDs. Compare linked semantic events and
  account explicitly for work counters and changed work-report lines.
  Require the same selected output with tracing disabled, complete and
  truncated and with reporting enabled. Keep trace collection observational.
- During slices 1 and 2 run the affected MIR6502 library and integration
  targets and matching [VM tests](../../../../tools/vm-runtime-tests/tests) for the
  selectors changed in that slice. Include both argument modes and bitwise
  forwarding, checked ranges, bounded calls, record bases, late cleanup and
  the [whole-image win with local growth](../../../../tests/mir6502_cross_call_homes.rs).
  Finish with full affected MIR6502 qualification, including both runtimes,
  ABI, MADS relocation and LF/CRLF reconstruction. Run the shared writer's
  focused tests. No NIR contract change is planned.
- Repeat the [28-build comparison](../../../benchmarks/6502-emission-study/qualification.csv)
  against the frozen control. Use an opt-in differential test or disposable
  probe for intermediate facts. Keep the study installer as historical
  evidence because it patches the old call sites. Compare diagnostics,
  XEX, listing, relocations, symbols, maps and complete selected outputs.
  Investigate the first differing decision. No code-quality change is intended.
- Build release binaries for the control and both implementation commits.
  Warm each, rotate order for six serial rounds and time ordinary CLI builds
  without tracing, diagnostic probes or concurrent tests. Include both
  primaries, CIRCLE.DM1 cart and ALLOCATE cart. Publish paired wall and CPU
  differences, spread, peak RSS, source and output identities, work counts
  and test scope alongside the [study timings](../../../benchmarks/6502-emission-study/README.md#serial-results).
- Require repeatable savings on both primaries against the preceding slice,
  investigate small-program or memory regressions and keep the simpler
  version if the extra machinery fails to earn its cost. The prototype's
  paired savings over release were 362 / 203 ms after sharing. Use these as
  reference measurements when interpreting the new timings.

End every owner's lifetime at mutation, rollback, selector exit or a new
placement. Cross-selector transfer, byte counting, branch replay, heuristic
rejection and placement reordering remain separate decisions.
