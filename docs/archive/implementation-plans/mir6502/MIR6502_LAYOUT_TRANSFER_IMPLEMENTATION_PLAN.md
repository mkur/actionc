# MIR6502 implementation plan for layout transfer

23 December 2026 · Implemented · [Cross-selector design](../../../MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
· [Verification transfer](MIR6502_VERIFICATION_TRANSFER_IMPLEMENTATION_PLAN.md)
· [Measured baseline](../../../benchmarks/6502-verification-transfer/README.md)
· [Qualification and timings](../../../benchmarks/6502-layout-transfer/README.md)

**Carry a finalized measurement with the selected MIR at its fixed origin.**
When the next selector asks about that program, it can read the length and
ranges or build a new physical view without emitting the program again.
Every selector still runs its own legality, replay and profitability checks.
Commit each of the three slices separately.

## Baseline and targets

Before editing, freeze the release CLI, trace binary, matching library,
source identity and [28 reference builds](../../../benchmarks/6502-verification-transfer/qualification.csv)
from the implementation checkout. Use separate Cargo target directories for
each version. Compare clean and workspace builds to their own controls.
The [verification results at `98997ef8`](../../../benchmarks/6502-verification-transfer/README.md#equivalence)
record a 76-byte difference between the two Mr. Robot images.

Each pair below counts **whole-program emissions / inner layout probes**.
Slice 1 preserved the control. Slice 2 matched the [design projections](../../../MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md#expected-work-and-acceptance).

| Optimized build | Control and slice 1 | Slice 2 measured | Physical maps throughout |
|---|---:|---:|---:|
| Mr. Robot practice, standalone $3000 | 51 / 408 | 31 / 248 | 48 |
| TN, cartridge $2C00 | 38 / 228 | 22 / 132 | 32 |

The [verification handoffs](../../../benchmarks/6502-verification-transfer/handoffs.csv)
identify where to look. Each of four Robot trials has five receiving
selectors, including X forwarding after two idle pointer selectors. Each
of two TN trials has eight, including checked ranges after word sharing.
Confirm that the earlier selector actually finished a measurement at each
site. Verification alone gives no layout guarantee.

Across 28 builds the control recorded 691 emissions, 3,652 probes, 665
physical maps and 367 bound pre-emission verifier calls. Reconcile savings
per build with the actual requests. Preserve the map and verifier counts.
The 326 inherited checks in the earlier run are a separate measurement.

## 1. Separate owned placement facts from the borrowed input

Keep the measurement cell local to each [`PreEmission`](../../../../src/mir6502/pre_emission.rs)
view in this slice. Change the representation without extending its lifetime.

- In [`emit.rs`](../../../../src/mir6502/emit.rs), remove the MIR borrow and duplicate
  origin from `SelectorMeasurement`. Retain the finalized payload length,
  block ranges, converged `MirObjectLayout`, machine-block ranges and
  execution intervals. Keep the existing selector emission path through
  convergence, instruction writing and `finish_with_relocations`. Publish
  only after success. Drop the writer, bytes, patches and branch plan.
- Have `PreEmission::measure` return a short-lived view binding those facts
  to its own program and origin. Keep construction private. Implement
  the view constructor in the emitter with a single input that supplies
  both the program and the measurement. Expose read-only lengths and
  ranges and the two physical queries. Callers supply the ordered reference
  programs for each query. Avoid cloning MIR or layout.
- Keep [cost aggregation](../../../../src/mir6502/materialize/address_values.rs)
  local to the request. Recompute routine sizes from block ranges and
  home counts from the current frame. For every physical query start with
  a fresh copy of the machine ranges and populate storage against the
  requested witnesses, including removed accesses. Apply execution
  protection only for callers that request it.

**Exit checks.** Compare both request orders with fresh emission. Extend
the [placement tests](../../../../src/mir6502/mod.rs) to alternate ordinary and
protected maps, two reference sets and two origins. Check the complete maps,
machine bytes, deferred storage movement, self-enabling branches, finalized
length and per-routine costs. Two views of one verified owner still emit
twice. Require identical raw trace journals, work counters and artifacts
against the control across the 28 builds.

## 2. Transfer the measurement with the winning owner

Add one initially empty `OnceCell<Box<SelectorMeasurement>>` to
`LateProgram`. Use a private local-or-borrowed cell in `PreEmission`.
`LateProgram::view` borrows the owner's cell. `PreEmission::new` keeps an
independent local cell. Use a small enum so the payload needs no `Clone`.
Both `measured()` and `measure()` must consult the same cell. Preserve the
existing verification flag and the distinction between verified and measured.
Only moving the exact owner preserves the cell. Expose no mutable MIR,
detached measurement setter or lookup by equality, address or hash.

All late selectors already move the owner. Enable transfer at this one
boundary. Keep the [selection witnesses](../../../../src/mir6502/late_cleanup/preservation.rs)
as plain MIR and exercise recording both enabled and disabled.

| Case | Required behavior and regression |
|---|---|
| Accepted intact | Move the measured proposal. [Pointer promotion](../../../../src/mir6502/materialize/pointer_retention_tests.rs) sees the retention winner's measurement. |
| Decline or rollback | Return the untouched baseline with its own cell, including after a measured proposal loses. Check that the next cost and map use the baseline. |
| Idle selector | Preserve an existing measurement and leave an empty owner empty. In the [X forwarding test](../../../../src/mir6502/materialize/argument_staging/x_forwarding/tests.rs), expect one emission before forwarding and two total after acceptance. |
| Partial or complete restoration | [Consume the trial](../../../../src/mir6502/late_rewrite.rs) before editing. The mixed owner starts unchecked and unmeasured even if equal to the baseline. Extend [staging tests](../../../../src/mir6502/materialize/argument_staging_tests.rs) through both acceptance and rollback. |
| Failed verification, emission or fixup | Publish no measurement. Retry on the next request, including in a new view. Preserve successful verification if a later step failed. Compare ordered diagnostics. |
| New input | Bare extraction, a clone, a new origin or a [resumed placement](../../../../src/mir6502/preparation.rs) starts without evidence. Test independent initial and resumed trials. |

Exercise TN's handoff from word sharing to [checked ranges](../../../../src/mir6502/materialize/pointer_retention/checked_ranges.rs).
Use the winner's placement first with the old program's references for
replay, then with the winner's own references. Check both maps independently.
End ownership at the existing `into_program` calls in [`mod.rs`](../../../../src/mir6502/mod.rs).
Both materialization-only callbacks return plain MIR after word sharing.
Executable paths drop the measurement before terminal cleanup even if
checked ranges are disabled. Keep pruning, image sizing and raw and
prepared final emission independent.

### Work accounting

Keep [word sharing's `Work` guard](../../../../src/mir6502/materialize/word_load_sharing.rs)
at seven. Charge each actual attempt before it runs, including failures.
Count each physical inventory build even on a hit. For successful
measurements, check the following new emissions within the selector.

| Path | Fresh baseline | Inherited measurement |
|---|---:|---:|
| Ineligible | 0 | 0 |
| Discovery map only | 1 | 0 |
| Intact accepted proposal | 2 | 1 |
| Trial and measured mixed proposal | 3 | 2 |

Keep the [direct two-emission test](../../../../src/mir6502/materialize/word_load_sharing_tests.rs).
Add the inherited cases and change the [full pipeline assertion](../../../../tests/mir6502_phase_trace.rs)
to require exactly one new emission for each intact accepted batch in
the fixture. Reconcile `word-load-sharing-additional-emissions` with actual
attempts. Keep request scopes, emit no synthetic attempts and increment
`inner_emission_probes` only for probes that ran.

**Exit checks.** Run both primaries with tracing. Reconcile the table
against the actual emissions by selector and trial before timing. A
missing measurement must take the ordinary path. Investigate any shortfall
without forcing an earlier selector to measure speculatively.

## 3. Prove equivalence and measure the incremental gain

1. In disposable builds of the control and slice 2, log the trial, selector,
   baseline or proposal, origin and outcome of each request. Distinguish the
   first inherited use from subsequent local hits. In a second run re-emit
   every inherited measurement through a fresh `PreEmission::new` with
   tracing disabled. Compare finalized length, block ranges, typed storage
   placements, machine and execution ranges, and the maps and costs actually
   requested. Fail on any disagreement. Keep these probes out of production
   traces, budgets and timing.
2. Compare the three release builds with the [existing artifact driver](../../../benchmarks/6502-selector-reuse/compare.py).
   Require identical XEX, listing, diagnostics, complete compiled results,
   relocations, symbols and MIR snapshots. Slice 2 changes trace IDs.
   Supplement the driver's normalization by matching each omitted successful
   selector emission to an inherited request and its probe count. Preserve
   request order, failures, parent links, selections, rollback witnesses
   and final proofs after ID translation. Require equality of every other
   work counter. Compare reporting separately and account for the exact
   change in the word-sharing work statistic.
3. Use focused MIR6502 library, integration and [VM targets](../../../../tools/vm-runtime-tests/tests)
   during slices 1 and 2. Finish with full affected MIR6502 coverage, both
   runtimes, ABI and placement retries, [word-sharing corpus measurements](../../../../src/mir6502/materialize/word_load_sharing_measurements.rs),
   MADS relocation and LF/CRLF reconstruction. Check tracing off, complete
   and truncated, plus per-routine reporting. No NIR contract change is planned.
4. Repeat the [six-round serial protocol](../../../benchmarks/6502-verification-transfer/README.md#serial-results)
   with the control, slice 1 and slice 2. Warm each ordinary release CLI,
   rotate order, check each image and exclude concurrent builds and probes.
   Publish paired wall and CPU differences, spread, peak RSS, source identities,
   handoffs and per-build work for both primaries and the CIRCLE.DM1 and
   ALLOCATE cart controls. Require repeatable savings on both primaries
   against the control and isolate the effect of transfer against slice 1.
   Investigate memory and small-program regressions before keeping the change.

Leave branch replay, selection heuristics, placement policy and reuse across
trials outside this plan.
