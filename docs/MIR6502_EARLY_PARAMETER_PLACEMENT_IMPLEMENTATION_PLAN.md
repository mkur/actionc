# Early parameter placement for MIR6502 — implementation plan

30 December 2026 · Modern Atari 6502 · Standalone only
· [Design](MIR6502_EARLY_PARAMETER_PLACEMENT_DESIGN.md)
· [Compiler costs](benchmarks/6502-standalone-cost/README.md)
· [Previous qualification](benchmarks/6502-persistent-procedure-analysis/README.md)

## Implementation status

**Slices 1–8 complete. Stop at the milestone 2 decision.**
The [fixed replay study](benchmarks/6502-early-parameter-placement/README.md#timing-decision)
found 254–268 ms of paired saving on TN and 569–579 ms on full Mr. Robot.
[Shadow discovery](benchmarks/6502-early-parameter-placement/README.md#discovery-before-late-rewriting)
reproduced both winners at a median cost of 29 ms and 38 ms respectively.
[Both relocation checks](benchmarks/6502-early-parameter-placement/README.md#decision-after-discovery)
still required the ordinary layout. No measured assignment class qualified
for slices 9–13. Keep the two-image comparison in Estimated.

| Milestone | Slices | Decision |
|---|---|---|
| 1. Replay a known winner | 1–6 | Does omitting ordinary completion save time on both controls? |
| 2. Discover homes earlier | 7–8 | Can the selected core predict the same assignment often enough to justify the cost? |
| 3. Prove the decision | 9–11 | Can we preserve the existing safety, size and recovery guarantees? |
| 4. Qualify Estimated | 12–13 | Does the complete path deliver a repeatable net saving? |

Keep B as the default. Change only private standalone Estimated requests.
Preserve Strict, the public interface, ABI, runtime, NIR and optimization
goals. Use fresh captures from the same revision for every comparison.
Keep the [original measurements](benchmarks/6502-standalone-cost/work.csv)
as a check on the controls.

## Milestone 1. Replay a known winner

Use TN at `$2C00` and full Mr. Robot at `$3000`, both at `-O2`. Each
currently accepts one joint cross-call assignment. Establish all three
paths in a private harness before changing how the compiler chooses homes.

| Path | Ordinary late pass | Assignment source | Bound late pass |
|---|---|---|---|
| Estimated | Once | Normal discovery and comparison | Once |
| Fixed late | Once | Recorded winner | Once |
| Fixed early | Omitted | Same recorded winner | Once |

### 1. Capture the assignment that survives selection

Add a test-only companion to the [Fixed workload driver](../src/mir6502/selection/fixed/workload.rs).
Use a separate slot in the [request transaction](../src/mir6502/selection/transaction.rs).
Keep the existing ordered replay queue and its tests intact.

- Stage the typed input at `place_procedures`. Record the result of
  `select_trial_result` after installation, relocation and the size check.
  Follow the accepted branch through product and aggregate selection.
  Export a choice only for the final winning branch.
- Match the full entering `CoreInput`, resolved program, origin, runtime,
  configuration, helpers, policy and goal. Record all changed parameter
  and local bindings, handoffs and reservations by typed ID. Reapply them
  to a copy of the input and require equality with the complete proposal.
- Keep the ordinary executable, original input and comparison evidence
  in the checker. The replay builder receives the choice and matching
  data only. Trace events and formatted names supply no decisions.

**Check** one accepted choice, an initially successful proposal displaced
by an outer choice, rejection, no proposal and an ambiguous winner.
With tracing disabled, confirm that both applications yield one usable
assignment. Check the placement comparisons against 9,750 → 9,193 and
26,149 → 25,200 packaged bytes respectively.

### 2. Expose the common core before the first late rewrite

Split [preparation](../src/mir6502/mod.rs#L282) immediately after core
selection. Preserve the ordinary continuation for all existing callers,
including callers that request no checkpoint. Carry the selected program,
validated [checkpoint](../src/mir6502/preparation.rs), prefix, staging
routines, counter homes, inline obligations and original range source
through the split. Keep frozen forms with their owning transaction.

Count entries into late materialization, cleanup and finalization by
ordinary or bound program. Keep elapsed times out of deterministic work
counters. Record the current plan input and origin at both boundaries.

**Check** ordinary Estimated against the pre-split captures. Compare
the core, ordered choices, existing work counters, final artifacts and
diagnostics. Exercise missing and guarded checkpoints and a program
changed after checkpoint creation. None may admit an early assignment.

### 3. Replay late and build the independent checker

Finish the ordinary program normally. At the [placement boundary](../src/mir6502/parameter_homes.rs#L82)
substitute the recorded choice for discovery in the private replay.
Match all inputs and reconstruct the proposal on this request's own
checkpoint. Share this matching and installation code with slice 4.
Use [procedure placement](../src/mir6502/preparation/leaf.rs#L110) to
build the candidate. Keep it private until checked.

Run normal discovery independently on the captured ordinary reference.
Require the exact same proposal. Against each actual replay candidate,
run the [entering and relocation checks](../src/mir6502/parameter_homes/physical.rs#L176)
with each input and expansion on its own map. Check installation,
physical residence, routine inventory and strict packaged size reduction
before later image choices. Preserve the selected input with the
executable through final output.

**Check** stale origin, altered helpers or frame, a missing reservation,
an observed old address, a size tie and a candidate that fails relocation.
Require fixed late to match normal Estimated at the bound core, finished
placement and final artifact. Any mismatch fails the replay.

### 4. Apply the same assignment before ordinary completion

Branch at the split in slice 2. Use the existing placement allowance
and rebind the checkpoint input just once. Refresh callee facts, resolve
helpers and verify the resulting program. Revise the current core's
[frozen forms](../src/mir6502/emit/plan/linked.rs#L383) against that
bound program. Check the plan's origin and exact entering program first.
Measure any extra blocks that need selection from this earlier starting
point.

Validate retained inline paths, then use [the existing continuation](../src/mir6502/preparation.rs#L348)
with fresh preservation history. Return the placed input and executable
to the common outer selectors. Skip the ordinary late pass, ordinary
finalization and subsequent placement submission. Route the result
through the checker from slice 3.

**Check** the entry counts in the table above. Reject an unavailable
allowance, stale forms, invalidated inline timing or failed regional
revision. Report each miss and its charges. A second full solve or a
silent return to fixed late would invalidate the measurement.

### 5. Verify the three paths independently

Add focused `standalone_early_placement` library cases and an ignored
workload test using the [existing application loader](../src/mir6502/selection/fixed/workload.rs#L294).
Compare the common prefix and winning decisions in order. Account for
the intentionally omitted ordinary work separately. In untimed runs
rebuild the bound core and link from fresh inputs. Check form selection,
branch range changes, relocations, physical ranges and occupied end.
Exercise disabled, truncated and complete journals.

Require equality of selected MIR, helper and ABI decisions, proofs,
diagnostics, XEX, maps and listings. Run the exact [TN](../tools/vm-runtime-tests/tests/tn_dispatch.rs#L966)
and [full-game](../tools/vm-runtime-tests/tests/mr_robot.rs#L860)
standalone tests once per distinct checked image. The [VM loader](../tools/vm-runtime-tests/tests/support/selection.rs)
recompiles and checks bytes. Record the path, entry counts and image
hash in the replay harness itself so identical bytes from the ordinary
path cannot masquerade as an early replay.

| Control | XEX | VM checks |
|---|---:|---|
| TN | 9,193 bytes | Directory, panels, copy and menus pass. 64-file initialization takes 639,458 cycles. |
| Full game | 25,200 bytes | Last address `$9263`. First frame passes with 3,669 play and 9,206 draw cycles. |

### 6. Measure and decide whether to continue

Add a reproducible study under `docs/benchmarks/6502-early-parameter-placement/`.
Use one private release harness, following the [isolated build approach](benchmarks/6502-standalone-cost/cost_build.py).
Make only the necessary replay hooks available in that build. Leave
fresh verification and diagnostic instrumentation out of timed runs.
Capture the choice in memory before timing. Use fresh request state
for every run and include matching and installation in both replays.
Check every candidate outside the timed interval. Report capture and
independent checking costs separately.

- Run two serial batches per input. Warm each path once, alternate
  order over three measured rounds and reverse the second batch. Pair
  identical fixed-late runs to measure noise. Keep the ordinary CLI
  baseline separate from in-process timings.
- Measure both whole requests and the interval from selected core to
  finished candidate. Publish raw wall and CPU times, paired differences
  and medians. Separately count allocation requests, peak live bytes,
  regional expansions, selected blocks, relinks, callee visits, proof
  replays and failed work.
- Require one full materialization, form selection, layout solve and
  encoding per successful run. Require zero sizing walks and fallbacks.
  Reconcile the [coverage ledger](../src/mir6502/selection/work.rs)
  across all attempts. Flag any newly admitted work.

**Decision.** For each program subtract fixed early from fixed late
within each round. Use whole-request wall time for the decision. In
each batch the median saving must exceed the median absolute difference
between identical runs, with all correctness checks passing. Use the
shorter interval to explain the result. Report Estimated minus fixed
early separately as an optimistic comparison that omits discovery and
part of validation. If either control misses the gate, publish the cause
and stop before milestone 2.

## Milestone 2. Discover homes earlier

### 7. Identify dependencies on ordinary completion

Inspect [joint inventory](../src/mir6502/parameter_homes/inventory.rs),
[cross-call assignment](../src/mir6502/parameter_homes/cross_call.rs)
and fixed sharing. Compare the selected core with the finished ordinary
image in independent observations. Classify each consumed fact by when
it becomes available. Include removed captures, changed helper calls,
spills, lane pressure, exposed storage and observations of old addresses.
Record which difference first changes admission, a binding or its rank.

**Check** a store removed by late cleanup that returns during rebinding,
a handoff that ends a lifetime and a routine with an unresolved numeric
observation. Prove that observation alone leaves ordinary decisions,
coverage and artifacts unchanged with and without tracing.

### 8. Predict one complete assignment in shadow mode

Use the existing inventory and allocation rules with an explicit view
of facts available at the selected core. Keep unavailable answers
unknown. Never substitute a provisional map for the ordinary final map.
Compute the early proposal before ordinary completion, seal it and
let normal Estimated decide independently. Do not borrow the recorded
winner or modify transaction reservations from the shadow computation.

Compare exact typed assignments, including displaced locals, reservations
and handoffs. Separate identical wins, different proposals, predicted
wins that lose, missed wins, missing evidence and no opportunity.
Measure discovery cost and identify the obligations still requiring
the finished reference.

**Decision.** Estimate remaining time from the measured replay saving
on matching cases, charging discovery on every request. Publish misses
and their cost. Continue only for a class of assignments with repeatable
headroom for proofs and recovery. If all useful cases still need the
complete ordinary image, retain current Estimated and stop.

## Milestone 3. Prove the decision

### 9. Establish physical safety without the ordinary map

For the supported class, list every old-layout dependency in
[physical validation](../src/mir6502/parameter_homes/physical.rs).
Use typed storage and conservative address ranges to prove each
observation invariant or exclude overlap. Defer cases with missing
facts before changing the core. Keep the candidate's actual residence,
installation, lifetime, callee, inline and final placement checks.

**Check** each proposed proof against the existing two-layout validation
on fresh complete images. Cover numeric aliases of old inline homes,
machine operands, indirect writes, fixed sharing and displaced helper
scratch. Require zero false approvals. Record conservative refusals and
their cost. Drop any case that still requires the old map.

### 10. Establish a strict packaged saving

Keep the [existing cost rule](../src/mir6502/preparation.rs#L206).
Require the same routine IDs. Prove an exact packaged difference or
derive a lower bound for ordinary length and an upper bound for
candidate length. The candidate upper bound must be strictly smaller.
Account for helper changes, late rewrites, storage, branch relaxation,
alignment and packaging. A ranking estimate alone cannot authorize
the change.

**Check** the bounds against both actual finalizations at the placement
boundary. Exercise a one-byte saving, equality, growth, a changed routine
inventory and a branch crossing its short range. Keep unresolved cases
on ordinary Estimated. Stop if establishing the bounds consumes the
measured saving.

### 11. Reserve recovery before admitting early work

Implement a private, independently chosen path only for cases passing
both proofs. Check the [request limits](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#work-limits-and-recovery)
and reserve recovery before modifying anything. Missing evidence or
insufficient coverage must leave the ordinary continuation untouched.

Keep candidate plans, helper decisions, reservations, preservation
history, diagnostics and artifact ownership separate. On failure
discard the candidate and resume from the saved entering state within
the reservation. Retain all work charges. Prohibit a second placement,
subset search, extra solve or restart through B. Propagate mandatory
failures and writer disagreements.

**Check** failures at reservation, allocation, form revision, inline
validation and relocation using the [transaction tests](../src/mir6502/selection/transaction_tests.rs).
Verify rollback of the complete result and subsequent sibling decisions.
Count ordinary bypasses separately from attempted recoveries.

**Decision.** Enable qualification only if fresh two-image comparisons
confirm every early approval and recovery stays within the original
budget. Keep cases without a safe recovery path observational.

## Milestone 4. Qualify Estimated

### 12. Compare independent release requests

Use the [standalone matrix](benchmarks/6502-persistent-procedure-analysis/README.md#standalone-timing-matrix)
of TN, full game and practice under `-O2`, `-O3` and `-Os`. Compare
ordinary Estimated with the independently chosen path. Remove the
replay harness from both measurements. Charge all discovery, validation,
bypass and recovery costs to the request.

Recheck the slice 5 artifact and VM comparisons, including the
[practice frames](../tools/vm-runtime-tests/tests/mr_robot.rs#L854).
Audit work limits and trace independence. Repeat paired release timings
on both controls and report every matrix regression. Publish wall time,
CPU, allocations, peak live bytes, coverage, refusals and failed work
beside the actual sizes and cycles. Report the remaining distance to
0.8 s for TN and 3.0 s for full Mr. Robot.

### 13. Record the decision

Update the design, this plan and the study report with the supporting
captures and results. Require identical artifacts and VM outcomes,
preserved proof and work limits, a repeatable net improvement and no
repeatable control slowdown. Keep unqualified cases on the current
comparison. If the evidence supports adoption, enable only the proven
cases in private standalone Estimated in a separate commit. Leave B
and Strict unchanged.

## Focused checks by slice

Use the new standalone cases as they land. Run the existing tests for
the boundary changed in each slice. Keep mixed-runtime targets filtered.
The [Fixed workload tests](../src/mir6502/selection/fixed/workload.rs)
need the generated game modules and their documented release captures.

| Boundary | Existing checks |
|---|---|
| Capture and matching | `cargo test --lib standalone_fixed` |
| Preparation and placement | `cargo test --lib standalone_procedure` and `cargo test --lib standalone_preparation` |
| Branch recovery and work limits | `cargo test --lib standalone_budget` and `cargo test --lib standalone_work_distinguishes` |
| Standalone register homes | `cargo test --test mir6502_parameter_homes register_parameters_save_final_bytes_without_upstream_search_standalone` |
| Trace independence | `cargo test --test mir6502_phase_trace standalone_work_is_independent_of_trace_detail` |

Run the ignored application comparisons explicitly in release mode
with the [standalone captures](benchmarks/6502-procedure-compilation/README.md#procedure-builds).
For new scripts, check missing captures, mismatched controls and bad
sample counts. Verify LF and CRLF through any new newline-sensitive
input handling and keep binary comparisons byte-exact.
