# MIR6502 loop registers and callee summaries

Completed · 29 December 2026 · [Design](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md)
· [Callee contracts](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#delayed-callee-analysis)
· [Counted loops](MIR6502_PSEUDO_MACHINE_CONTRACT.md#counted-loop-facts-and-latch-selection)

**Keep the loop counter in X and let callers see the clobber on the first
analysis.** The [feasibility check](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_DESIGN.md#feasibility-check)
found the existing selector could already do this for `MACHINE.PublishSlot`
in all 20 checked game evaluations. The [results](benchmarks/6502-loop-registers/README.md)
cover caller changes, compile time and the cost of linked page crossings.

Work in four independently tested commits. Keep this within modern Atari
MIR6502 on both runtimes and all three optimization goals. Preserve the
existing selector, ABI, verification, publication policy and trial budgets.
Add no public option, summary cache or selective caller replay.

Reuse [Boolean lowering build C](benchmarks/6502-boolean-lowering/README.md)
as control **A**. Its release binaries, listings, images and counters are in
`build/boolean-lowering/C`. The input manifest and all 12 [image digests](benchmarks/6502-boolean-lowering/images.csv)
matched when this plan was prepared. Use the same source inputs for the
candidate **B**. Keep the existing controls intact.

## 1. Share the loop selector and identify eligible leaves

In [materialization](../src/mir6502/materialize.rs), extract the current
call to [`select_counted_loop_register_carriers`](../src/mir6502/materialize/cfg.rs)
with its conditional reverse-postorder layout and selection statistics.
Use it at the existing late site first. Keep the subsequent general block
layout and latch selection in place.

- Add a cheap early eligibility check over the complete typed routine.
  Require a native body with a potential byte `UpdateMem` increment or
  decrement. Exclude calls, runtime helpers, machine code, SARGS captures,
  volatile operations, barriers and unknown effects relevant to the proof,
  including operations outside the loop. A candidate found in an early
  block cannot end the scan before checking later blocks.
- Preserve the selector's current X/Y choice, fixed point, liveness,
  alias checks, cost rule, final writeback and fused producer repairs.
  Do not duplicate loop analysis in the filter. After a successful early
  rewrite, check the CFG and discard analyses of the previous body.
- Exercise the new entry point with a byte-copy loop using Y for indexed
  accesses and X for counting, two independent loops and a call outside
  the loop. Reuse the [selector tests](../src/mir6502/materialize/cfg.rs)
  for full-range Y, observable final values, live flags, escaped counters
  and wrapping indexed aliases. Check exact input preservation on rejection.

**Exit** — In direct tests, selecting twice on an unchanged result adds
no second conversion. The production pipeline still invokes the selector
only at the late site. Run the focused CFG tests and
[`mir6502_loop_consumer`](../tests/mir6502_loop_consumer.rs).

## 2. Select before publication and guard physical layout

Land scheduling and the rollback guard together in
[`finish_core_callee_tail`](../src/mir6502/materialize.rs). Use the existing
[checkpoint](../src/mir6502/materialize/callee_scope.rs) at tail entry.

1. Require both `config.delay_callee_analysis()` and a checked scope.
   Insert the batch after the second `allocate_zero_page_slots`, following
   block-local spill remapping, immediately before `post-zp-remapping`.
   Leave the early-analysis control and conservative retry on their
   original schedule.
2. Build one [layout](../src/mir6502/materialize/layout.rs) lazily at
   `object_origin` when the first eligible leaf appears. Run the shared
   selector once per eligible routine in program order. Change blocks
   only. Retain the layout and affected routine IDs only on a win.
3. Finish the batch before the existing `Scope::refresh`. Let
   `analyze_for_rewriting` derive the complete transitive summaries.
   Pass them to [call-result reuse](../src/mir6502/materialize/spills.rs).
   Preserve the first published program as the reference for bindings.
4. Construct the existing `final_layout` just before the
   `post-call-result-zp-reuse` refresh and reuse it below. On an early
   win require exact layout equality. Before replacing the published
   program, compare each affected routine's physical ZP allocations by
   stable ID against that program. Preserve the existing domain check on
   named home bindings. Layout equality alone omits virtual ZP bindings.
   Missing evidence or a mismatch returns `Ok(false)` from the checked
   attempt. Avoid another whole-program clone.
5. Keep the full [compatibility check](../src/mir6502/analysis/known_callees/contracts.rs)
   at both remaining boundaries. Preserve the late selector after SSA,
   flag folding and direct updates, even in a routine with an early win.
   A newly exposed loop can still qualify. Keep the existing single
   conservative retry on failure, including mandatory lowering and
   restoration of home tracking and selected statistics.

Extend [scope tests](../src/mir6502/materialize/callee_scope/tests.rs)
in both routine orders. Check the first bundle directly for X and Y
clobbers and a forwarding wrapper. Move an earlier routine's spill so the
leaf's ordinary address shifts. Separately move a physical ZP allocation
while keeping the planning layout equal. Exercise a genuine late loss of
preservation after a caller rewrite. Verify exact rollback, one retry,
no new placement trial and propagation of a mandatory retry diagnostic.

**Exit** — The checked path retains the early loop and passes both refreshes
on stable input. A late-only loop remains eligible. Disabled, early-analysis
and fallback controls retain their old schedule. No additional summary
solve is introduced. Run the scope, spill reuse and known-callee unit tests.

## 3. Prove caller behavior and account for retries

Keep the existing `register-carried-induction-selected` total for the
selected attempt. In the [trace](MIR6502_PHASE_TRACING.md) distinguish
early and late conversions by routine and attempt, layout mismatches and
binding mismatches. Reuse first-publication events, contract decline reasons,
summary builds and `core_callee_scope_fallbacks`. Count work from discarded
attempts separately from accepted optimizations. Keep details lazy.

- In [phase trace tests](../tests/mir6502_phase_trace.rs) check event order
  through the real pipeline. Per affected core run, require early conversion
  before first publication, one checked success and no duplicate selection.
  Verify identical artifacts with tracing enabled and disabled. Use the
  scope tests to check the trace of a forced rollback and late conversion
  on retry.
- In the [callee VM tests](../tools/vm-runtime-tests/tests/callee_facts.rs)
  keep a caller index live across an X-clobbering and a Y-clobbering leaf,
  directly and through a wrapper. Disable inlining for these probes and
  confirm the calls survive. Choose indices different from the loop exit
  value. Check the indexed result, copied bytes, adjacent sentinels, final
  counter when observable and stack balance on both runtimes.
- Put an independent preserving callee in the same program. Demonstrate
  that its caller still eliminates a redundant reload while the caller
  of the clobbering leaf recovers the original index. Inspect the emitted
  call sites as well as VM results. Exercise ordinary and ZP counters.

**Exit** — Run the affected integration and VM targets, including
[`mir6502_cross_call_homes`](../tests/mir6502_cross_call_homes.rs),
[`full_range_static_array_loop`](../tools/vm-runtime-tests/tests/full_range_static_array_loop.rs)
and [`mr_robot`](../tools/vm-runtime-tests/tests/mr_robot.rs). Check
glyph data, actor and no-actor frame limits and stack balance. Verify LF
and CRLF through any changed newline-sensitive fixture path. Broaden the
[backend checks](../AGENTS.md#backend-test-scope) if results warrant it.

## 4. Measure the release compiler against the retained control

Use an isolated work directory with A, the shared input manifest and
its four work-local Action! inputs. Check the manifest again and keep
any unrelated compiler edits identical across A and B. Build
`actionc` and `actionc-emit` for B in release mode. Reuse the
[four-case image collector](benchmarks/6502-boolean-lowering/images.py)
for **12 new images**, one per case at `-O2`, `-O3` and `-Os`.

| Case | Origin | A core runs / retries / summary builds per goal | Required result |
|---|---|---|---|
| Mr. Robot practice, standalone | `$3000` | 10 / 10 / 20 | Keep X in `PublishSlot`, remove its retries, preserve frame limits |
| Mr. Robot, 22 rooms, standalone | `$3000` | 10 / 10 / 20 | Same loop and retry checks, verify clearance below `$9800` |
| TN cartridge | `$2C00` | 3 / 0 / 6 | Keep zero retries and investigate every image change |
| TN standalone | `$2C00` | 3 / 0 / 6 | Same checks with the linked runtime |

Read each build's per-image counter JSON. Use complete filtered traces
for attribution. Compare early and late selection counts, fallback causes,
summary builds, materializations, emissions, layout probes and placement
decisions. Verify the surviving X loop and inspect `Present` and any other
changed routines. Account for linked size, occupied extent and affected
path cycles. Explain each output difference, including wins exposed by
retaining checked caller rewrites. Check that the scheduling change adds
no trial, materialization or emission. Investigate any new fallback.

Use the [serial timing harness](benchmarks/6502-bounded-selection/measure.py)
with `--builds AB --cases robot-standalone robot-full tn-cart tn-standalone`.
Run uninstrumented, without tracing or listings. Alternate builds after
warm-up and report paired differences, medians and ranges over three timed
rounds. Repeat noisy pairs before drawing conclusions. Check each timed
image against its own listing build. Report lines/s and the remaining gap
to 250–500 lines/s. The measured 1.43–1.66 s retry cost at `-O2` overlaps
other trial costs and is an estimate of potential savings.

**Exit** — Require zero `PublishSlot` retries, repeatable net improvement
on both game builds, no material TN slowdown and no unexplained code or
timing regressions. Publish the measurements, input identities and
reproduction steps. Update the design, delayed-analysis contract and index
with the outcome. Keep the broader matrix and both PAL progressions in
[consolidated release qualification](MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification).
