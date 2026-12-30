# Reject losing MIR6502 optimization trials earlier

Superseded · 30 December 2026 · modern standalone `-O2`

Follow the [decision order implementation plan](MIR6502_DECISION_ORDER_IMPLEMENTATION_PLAN.md).
The observations below remain useful controls. The revised design
allows the planner to keep a call without running a full trial when
its expected benefit is uncertain.

**Start with scalar capture forwarding.** The [time audit](benchmarks/6502-standalone-profile/README.md)
found three expensive trials that left Mr. Robot unchanged. The
[follow-up probe](benchmarks/6502-leaf-eligibility/README.md) found only
one measured tie. The other two failed memory checks before pricing.
Keep those distinctions visible as the compiler evolves.

| Trial in full Mr. Robot | Saving when omitted | First decisive result | Next action |
|---|---:|---|---|
| Scalar forwarding in [PlayTick](../samples/mr-robot/play.act#L533) | 85.6 ms | One load forwarded. Core bytes 27,115 → 27,115, routine 518 → 518, homes 19 → 19 | Look for a cheap proof that the required shrink is impossible |
| Loop-bound motion in [FlexSpring](../samples/mr-robot/play.act#L385) | 82.7 ms | Expanded writes. Spill 72 appears and `$E4` disappears | Find the earliest point where that change is certain |
| Four [Ladder calls in TryClimb](benchmarks/6502-leaf-eligibility/README.md) | 85.5 ms | Expanded reads. Spill 10 and `$E1/$E2` also appear in writes | Keep these opportunities open for scratch reuse |
| Captured byte comparisons | 80.9 ms | Selected. Omitting them adds 18 bytes to the XEX | Keep as a positive control |

The individual savings include downstream changes and cannot be summed.
[Omitting all three together](benchmarks/6502-standalone-profile/combined.csv)
saved 261.8 ms on the game and 2.6 ms on TN. Use this as a comparison
point. A first useful result would take the game from four trial passes
over 101 routines to three, retaining every winning choice.

## Decision rule

Keep the current policy and candidate order. A family may decline early
only when facts already available imply rejection by its current rules.
Otherwise continue the existing trial from the same point. An estimate,
uncertain timing or a changed temporary alone does not establish a loss.
Keep code quality changes, including wider leaf eligibility, separate.

Look first at [candidate creation](../src/mir6502/selection.rs#L486), then
at the [end of local lowering](../src/mir6502/materialize.rs#L1729).
The four trials spent 12.7 ms lowering procedures and 259.6 ms on the
[work that follows](../src/mir6502/materialize.rs#L1796). Reuse facts
computed along this path. Avoid a second lowering, layout solve, whole
program copy, alternate cost model or general cache to make the decision.

## Commit slices

1. **Record first failures and preserve a reference.** Retain the reason
   currently discarded by [regional selection](../src/mir6502/selection/region.rs#L253).
   In the existing trace distinguish eligibility, estimate, work limit,
   failed verification, changed contract, missing price, size, storage,
   timing and placement replay. Record family, affected routine IDs,
   attempt and any known cost deltas. Leave uncomputed costs absent.
   Count proposals, partial retries and entries into callee analysis.
   Preserve existing public diagnostics and avoid allocations for disabled
   tracing. Check the four rows above and TN against the reference before
   changing any decision.

2. **Test one scalar rule without skipping any work.** Start with a
   single affected routine and no restorable subset. The [current test](../src/mir6502/materialize/scalar_captures.rs#L126)
   requires a strictly smaller aggregate and no individual code or home
   growth. Identify whether the forwarded load disappears, survives as
   another load, or enables removal of storage or a later instruction.
   Compare the local result with the retained winner at the same stage.
   An identical result with identical inputs to the remaining passes
   establishes a tie. Check helpers and order, layout, machine state,
   home tracking, call facts, configuration and source reservations.

   In the [control probe](benchmarks/6502-leaf-eligibility/probe.py),
   the only local change in `PlayTick` before callee analysis is the
   source of the X load before `Jump`. Local 7 becomes `robot+10`.
   Exact equality therefore misses this case. Track that load through
   post-home cleanup and register selection. Try an equal-size substitution
   rule only if existing facts exclude a changed address width, subsequent
   forwarding, dead stores, freed homes, different spills or altered
   consumers. Equal instruction counts and zero removed stores alone are
   insufficient. Record predictions, then run the ordinary full evaluation.
   Require zero predicted losses among accepted groups and restored winners.

3. **Enable only a useful verified rejection.** Put the check at the
   earliest decisive point. Return through the existing losing branch,
   retain the winner and let unknowns continue once. Preserve the same
   request-wide [work reservations](../src/mir6502/selection/work.rs#L15),
   candidate ordering, retry limits, helper inventory and rollback.
   A skipped trial must neither consume a later candidate's opportunity
   nor create a new one. Test a real shrink, an equal-size source change,
   a ZP width change, a later cleanup win and a mixed batch where only
   one routine survives. If no cheap rule removes a measured pass, keep
   the measurements and omit the production filter.

4. **Evaluate motion and inlining independently.** For each, compare the
   earliest available typed memory facts with the final [contract check](../src/mir6502/analysis/known_callees/contracts.rs#L51).
   Try an early decline only for a guaranteed surviving new access outside
   an exact old set. A virtual slot can move, be reused, or disappear.
   Preserve the [motion rule](../src/mir6502/materialize/loop_motion.rs#L82)
   that permits ties and retries a profitable subset. Preserve requested
   inlines, grouped sites, per-caller and program budgets, boolean
   expansion and replay under the actual assignment. Use the same
   prediction comparison and adoption criteria as for scalar forwarding.
   Commit each successful rule separately. If neither failure is knowable
   cheaply, leave both on the normal path.

   Keep `Jump` and `Walk` as counterexamples. They have identical early
   estimates and different placement outcomes. Both already skip the
   expensive path. Tightening their estimate cannot save the measured
   `TryClimb` trial. Revisit scratch reuse and relocation-aware timing
   separately, then repeat the measurements before changing any filters.

5. **Qualify the result.** Compare release binaries with the stock allocator
   and `MallocNanoZone` unset. Warm each configuration and run six serial
   pairs in alternating order with CLI startup included. Report individual
   samples, median paired savings, control variation, extra check cost,
   trial passes, routine visits and fallbacks. Collect traces and VM data
   separately. Retain a rule only if the reduction exceeds measurement
   noise and TN shows no repeatable regression.

## Focused acceptance checks

- Compare predicted declines with the unchanged full path in a test or
  study build. Include positive examples for every affected family,
  explicit inline requests, unknown effects, live scratch, changed
  parameter placement and failure followed by another candidate.
  Exercise [selection, replay and rollback](../src/mir6502/selection/transaction_tests.rs#L331).
  Check identical winners, restored subsets, diagnostics and XEX bytes.
- Run the affected standalone cases in [inline scalar](../tools/vm-runtime-tests/tests/inline_scalar.rs#L314)
  and [scalar captures](../tools/vm-runtime-tests/tests/scalar_captures.rs#L239).
  For motion, factor a standalone entry out of the [mixed runtime test](../tools/vm-runtime-tests/tests/captured_bounds.rs#L37)
  before running it. Keep the existing CI matrix and line-ending coverage.
- Use the [release controls](benchmarks/6502-standalone-profile/summary.csv)
  for TN at `$2C00` (626 ms, 9,193 bytes) and full Mr. Robot at `$3000`
  (1,436 ms, 25,200 bytes). Match the [VM results](benchmarks/6502-standalone-profile/combined-vm.csv)
  and retain [one materialization, placement decision, layout solve and
  encoding](benchmarks/6502-standalone-profile/work.csv) per program with
  zero ZP fallback. Keep the 800 ms and 3,000 ms targets. Rebaseline if
  an independent code quality change lands first.
