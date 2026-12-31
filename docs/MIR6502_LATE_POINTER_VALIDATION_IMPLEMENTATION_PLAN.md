# Validate pointer retention once for a group of late edits

30 December 2026 · Implementation plan · Modern Atari 6502 · Standalone `-O2`
· [Existing validation contract](MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md)
· [Compiler time audit](benchmarks/6502-standalone-time-audit/README.md)
· [Previous release baseline](benchmarks/6502-captured-comparison-batching/README.md)

**Completed.** The [release results](benchmarks/6502-late-pointer-validation/README.md)
met the adoption criteria. Initial standalone placement now uses deferred
pointer retention. Ordered retry keeps immediate validation.

**Goal.** Keep the original pointer retention decision and the order of
later edits. Defer its repeated checks while those edits are provisional.
Run the existing pointer validator on the layout that survives. If the
group fails, retry the same edits with today's checks.

## Opportunity

Fresh traces at `4f5f3429` reproduced both reference XEX files. Both
programs accepted terminal cleanup, which already replayed pointer
retention on its proposed layout.

| Input | Later edits that trigger a pointer replay | Pointer replays now → target | All preservation replays now → target |
|---|---|---:|---:|
| TN | Pointer-byte fusion, pointer-load sharing, X forwarding, word-load sharing, cleanup | 5 → 1 | 18 → 14 |
| Full Mr. Robot | X forwarding, cleanup | 2 → 1 | 10 → 9 |

The [earlier timings](benchmarks/6502-standalone-time-audit/scopes.csv)
charged 126 ms and 93 ms to all pointer retention replays. Those
measurements predate comparison batching and include the check we keep.
Measure net savings against the current compiler.

## 1. Establish the control

Keep comparison batching enabled in both builds. Limit the experiment
to the existing initial zero-page path with a continuous history and an
accepted `PointerRetention` decision. Keep other policies, retries and
untracked histories on immediate validation. Use a private build switch.

Use the existing [preservation events](../src/mir6502/late_cleanup/preservation.rs#L286)
to distinguish a requested check, an actual replay and a reused result.
Record which later edit caused the replay, which layout won and whether
cleanup accepted its proposal. Confirm the counts above, decisions,
diagnostics and hashes before changing behavior.

## 2. Make the group reversible

Isolate the four [late selectors](../src/mir6502/mod.rs#L361) from
`PointerBytePlusOne` through `WordLoadSharing`. Keep immediate checking
in this slice. Start from the selected input after pointer promotion
and argument staging. Retain the entering program, preservation history
and linked plan once. Keep intermediate winners private to this group.

Account for [plan replacement](../src/mir6502/selection/transaction.rs#L402)
and the generation and deferred choices changed by `freeze`. On failure,
restore the entering winner, discard speculative records and resume in
the original order once. Keep the work charged to the request. Avoid
another core build, placement attempt or full layout solve.

**Check** forced rejection after the first and last changed selectors.
Compare the recovered output and accepted decisions to a clean control.
An earlier winner must survive, and a rejected branch must leave no
proof or linked plan for its siblings.

## 3. Defer only pointer retention

In [late selection](../src/mir6502/late_cleanup/preservation.rs#L91),
keep costing, physical layout, verification and all other preservation
checks in place. Mark the exact pointer decision pending when a changed
proposal wins without its replay. An unchanged or rejected proposal
creates no new obligation. A pending check never counts as a cache hit.

Use [the existing replay](../src/mir6502/materialize/pointer_retention.rs#L828)
with the decision's original before and selected programs, counter homes,
configuration and the surviving physical map. Include removed references
and protected execution ranges. Resolve a pending check as follows.

- If [cleanup](../src/mir6502/late_cleanup/mod.rs#L781) accepts its
  proposal, its ordinary full validation supplies the check. Publish
  success only after the remaining capture and cost checks pass.
- If cleanup is skipped, unchanged or declined, validate the retained
  layout. A successful check on a discarded proposal cannot cover it.
- Before an active selector outside the group, including row addressing,
  SArgs or checked ranges, settle the group first. Keep those selectors'
  own validations and all later relocation checks intact.
- If the pointer replay fails, the layout is unavailable or the history
  loses continuity, use the ordered retry from slice 2. No pending check
  may reach [proof retention or emission](../src/mir6502/preparation.rs#L381).

**Check** each exit above, including a rejected cleanup after successful
validation, an alias exposed by a moved address and a rotated loop counter
that loses ownership. Compare both strategies on a case where an
intermediate layout fails but a later layout would pass. Investigate any
different winner before enabling the experiment.

## 4. Qualify and decide

Run the [standalone preservation tests](../src/mir6502/late_cleanup/preservation/standalone.rs),
[counter ownership case](../src/mir6502/materialize/pointer_retention_tests.rs#L2603),
[cleanup integration cases](../tests/mir6502_late_cleanup.rs#L19) and
[X forwarding VM case](../tools/vm-runtime-tests/tests/argument_x_forwarding.rs#L475).
Use standalone filters only. Compare tracing off, truncated and complete.

Adapt the [paired release driver](benchmarks/6502-captured-comparison-batching/compare.py)
for immediate and deferred validation at one revision. Warm up both
builds, alternate order over six serial rounds and repeat the control
to measure noise. Collect replay counts, allocations and rollback work
outside timed runs. Include a forced retry to price failure separately.

**Adopt** only if both applications meet the replay targets without
retry, preserve decisions, diagnostics, exact XEX bytes and standalone
VM cycles, and save time above control noise in both orders. Require
one placement, late pass, cleanup, full layout solve and encoding on
each successful path. Otherwise keep immediate validation. Publish the
results and update the validation contract if the policy changes.

Commit each slice after its focused checks. Leave register copies,
other rewrite families and NIR outside this experiment.
