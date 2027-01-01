# Reject unprofitable MIR6502 inlining trials earlier

1 January 2027 · Implemented · Modern standalone `-Os` · Baseline `207d6843`

The [release comparison](benchmarks/6502-early-inline-rejection/README.md#release-qualification)
found 27 fewer candidate core runs across 101 builds with identical XEX
files. The rule skips all five original targets and preserves every
measured winner, including the direct filter's smaller Boolean branch.

**Goal.** Avoid building a complete candidate when a cheap estimate can
reliably predict that the size selector will keep the call. Preserve
profitable inlines, including faster replacements of the same size.
Start by measuring how often the estimate would discard a winner.

## What we know

[Removing unused callback arguments](Action_2027/KNOWN_CALLBACK_FRAME_RESULTS.md#compiler-cost)
made several small leaves eligible for inlining. The current compiler
tries them separately in each aggregate layout. All five trials below
keep the call after paying for candidate materialization.

| Standalone driver | Predicted growth per trial | Measured image change | Current core runs | Target core runs |
| --- | ---: | ---: | ---: | ---: |
| Filter + Map, Keep | +3 B | +3 B, +1 B | 8 | 6 |
| Three maps, Increment | +2 B | +3 B, +3 B | 8 | 6 |
| Pointer filter, Keep | +3 B | +11 B | 4 | 3 |

Filter + Map took 76.31 ms after the frame change and 57.54 ms before it.
Use the compiler **with** the shorter frames as the timing reference.
The earlier build also generated different code, so that difference
does not isolate the cost of the trials.

The [selector](../src/mir6502/materialize/inlining.rs) has two estimates.
The [MIR estimate](../src/mir6502/materialize/inlining_estimate.rs) predicts
growth from typed operations. Its growth saturates at zero. Zero can hide
a saving. In the established search this estimate is computed for tracing.
The [linked estimate](../src/mir6502/materialize/inlining_cost.rs) recognizes
a narrower argument pattern and checks a growth budget, initially 32 bytes
for one automatic site plus a two-byte margin. It returned no estimate for
these trials.

The [final size decision](../src/mir6502/goal.rs) rejects growth in the
image or occupied extent. A smaller image can win despite a cycle cost.
At equal size a faster expansion can win. Caller growth, budget charge
and predicted growth are all distinct from the final image delta.

## Implementation slices

Commit each slice separately. Keep the existing size search as the
reference throughout.

### 1. Audit proposed skips against actual decisions

Collect complete release traces for standalone `-Os`. Start with the
[16 callback cases](../tools/vm-runtime-tests/tests/support/option_result_cost.rs),
the [small inlining cases](benchmarks/6502-inlining-cost/cases.csv), TN
and Mr. Robot practice. Use the [standalone manifest](benchmarks/6502-standalone-release/cases.csv)
for origins and module paths. Include full Mr. Robot when its generated
inputs are available. Reserve the standalone rows of the
[holdout cases](benchmarks/6502-inlining-cost/holdout.csv), Kalscope and
the compatibility benchmark for qualification.

* Join events by build, aggregate alternative, enclosing inline attempt
  and ordered caller/callee group. Keep repeated trials separate. Verify
  event completeness against the summary counters and rerun truncated
  traces with a larger budget.
* Record site count, automatic or requested, argument and result shape,
  proposed and actual expansion form, both estimates, measured image and
  occupied-end deltas, timing, outcome and candidate core runs. Leave
  missing prices unknown. Distinguish groups already skipped from those
  that reached layout. Add trace fields only where needed.
* For each proposed rule count avoided materializations and list every
  accepted group it would skip. Separate smaller images from faster ties.
  Include constant arguments, computed arguments, direct predicates and
  multiple sites. Keep placement, timing and verification failures
  distinct from measured size losses.

Publish the collector, group data and a short decision table under
`docs/benchmarks/6502-early-inline-rejection/`. Reproduce the five trials
above and identify at least one real winner to protect. If a workload
has no eligible groups, record it as a control.

### 2. Compare simple rules without changing selection

Evaluate positive predicted growth as the broad comparison. Then restrict
it to automatic, single-site, byte-value calls with a runtime argument,
a bound result, ordinary value expansion and no linked estimate. Check
the actual argument producers in the audit before choosing the rule.
Evaluate direct Boolean branches separately. The two Keep trials in
Filter + Map use the [Boolean form](../src/mir6502/materialize/inlining_direct.rs)
and retain the public result write on both exits. Increment uses the
value form. Test a Boolean rule only for a validated plan that retains
all result writes. Record any cases where omitting a write, bypassing a
block or falling back to value expansion changes the outcome.

Compare the effect of retaining borderline predictions. Count the cost
of obtaining the estimate on builds without tracing.

Prefer the simplest rule that removes material work and misses **zero
accepted groups**. Protect unknown or zero estimates, constants, foldable
arguments, tail calls, untested branch forms and uncertain helper or
result handling. If a winning counterexample shares the proposed shape, narrow
the rule using existing MIR facts or retain the trial. Freeze the rule
before opening the holdout set. If none qualifies, publish the audit and
leave selection unchanged.

### 3. Skip candidate materialization

Apply the chosen rule in the established standalone `-Os` search only.
Keep explicit `INLINE`, the existing budget filter, experimental policies,
`-O2` and `-O3` unchanged. The estimate can only decline a proposal.
Every surviving candidate goes through the existing decision process.

Start immediately before candidate materialization, after request limits,
expansion fallback, helper checks and MIR verification. This preserves the
effective expansion form and existing diagnostic behavior. Consume the same
trial slot, charge no growth and leave the current winner and replay state
intact. Preserve group order and the opportunity for later groups to win.

Compute the MIR estimate once for a qualifying group and share it with
tracing. If expansion falls back to a different form, keep the full trial.
Record a distinct decline reason and counter. Keep actual trial
counts separate from consumed slots. Disabled or truncated tracing must
give the same answer. Avoid a new layout pass, whole-program analysis,
public switch or sample-specific rule.

### 4. Check decisions, code quality and time

Extend the [inlining trial tests](../src/mir6502/materialize/inlining_trial_tests.rs)
to exercise the size goal. Compare the new rule enabled and disabled with
all other filters fixed. Retain the existing unpruned comparison as a
separate check. Cover a loss, a shrinking winner, a faster tie, unknown
cost, explicit requests, a later winner and the last available trial slot.
Exercise both retained and omitted result writes for Boolean branches.
Check the winning program and selected calls, including both aggregate
layouts. A positive estimate is a heuristic and needs counterexample tests.

Run focused standalone inliner tests, the [CLI outcome check](../tests/mir6502_leaf_inline_cli.rs)
and the standalone cases in [inline scalar](../tools/vm-runtime-tests/tests/inline_scalar.rs)
and [Option and Result](../tools/vm-runtime-tests/tests/option_result.rs).
Use the `atari-test/standalone` feature and `standalone_suite_` filter for
the VM targets. Check the callback outputs, cycles and SArgs bindings.
Use representative `-O2` and `-O3` builds as unchanged controls.

Compare release compilers on identical inputs, including the reserved
cases. Check XEX bytes, diagnostics, selected inlines and occupied ends.
Collect work counters separately from ten alternating, untraced CLI runs
after two warm-ups per compiler. Report paired medians and spread, actual
candidate materializations, core runs and final emissions separately.

**Enable by default only if** the comparison loses no accepted inline,
all reference images and diagnostics match, and fewer candidate builds
give a repeatable time saving without a consistent slowdown on controls.
Report how many of the five target trials remain and why. If the check
fails, keep the current search and retain the failing case as a regression
test for the next proposal.
