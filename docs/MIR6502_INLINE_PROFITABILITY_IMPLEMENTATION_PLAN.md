# MIR6502 inline profitability

Implementation plan · 29 December 2026 · Modern Atari 6502 · Both runtimes
· [Direct byte branches](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#profitability-and-compile-time)
· [Inline contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining)
· [Goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#scalar-leaf-inlining)

[Standalone qualification](benchmarks/6502-inline-profitability/README.md)
covers the three standalone cases at all three goals. The cartridge checks
in the original plan remain outside this qualification.

**Price the work that changes for the same execution.** Leave branch
page alignment to [future procedure ordering](BACKLOG.md#mir6502-post-release-work).
Keep charging actual instructions, branch direction and long transfers.
An inline site may pay for a later expense only on paths that executed
the saving. A bypass must stand on its own.

Use six commits with focused tests in each. Change only MIR6502.
Keep the existing leaf and argument proofs, public result rules, call
order, retained bodies, verifier, automatic estimate, requested priority,
growth budgets and winner rollback. Keep one group proposal and one
linked comparison. No source changes, new switches, instruction-set
extensions, placement search or additional whole-program emissions.

## What must be explained

Reuse the [linked measurements](benchmarks/6502-direct-returns/README.md#why-mr-robot-still-calls-ladder)
at `c4779c18`. The three proposals cost 60, 6 and 9 bytes of caller
growth for `TryClimb`, `Jump` and `Walk` respectively. The signed image
changes are +59, +5 and +9. Each first balanced failure is outside the
expanded sites. All 284 [recorded comparisons](benchmarks/6502-direct-returns/costs.csv)
have zero helper penalty. None of the three first failing branches
crosses a page. Ignoring alignment alone cannot unlock these trials.

| Caller | Problem in the current comparison | Evidence to require |
|---|---|---|
| [Walk](../samples/mr-robot/play.act#L443-L477) | b5 → b6 compares the old decrement without borrow to the new one with borrow. This path returns before `Ladder`. | 19 → 19 and 24 → 24. Inspect b8's signed tests, b11 and the other word updates too. |
| [TryClimb](../samples/mr-robot/play.act#L357-L371) | b1 → b5 has the same 13–18 cycle ambiguity. The second pair of calls in b2 receives seven cycles of credit per exit, short of the eight required. | Cancel the unchanged decrement. Pair the common stick test before measuring the calls. Keep the two eager results and their effects. |
| [Jump](../samples/mr-robot/play.act#L406-L426) | Reversing the spring test costs one cycle on b7 → b8 and saves one on b7 → b9. The phase path can bypass b4 entirely. | Account for the spring cost on the path through `Ladder`. Independently check the extra transfers and changed jumps on the bypass. |

### Additional checks on the retained trials

The following are new py65 measurements of the discarded full-game
`-O3` proposals, before later selectors. Reproduce from [the private
observer](benchmarks/6502-direct-returns/trials.py) using the
[existing instructions](benchmarks/6502-direct-returns/README.md#reproduction).
Retain these controls under `build/`. Capture stable block IDs along with
addresses in the new collector. Some IDs have gaps. For the sweeps below
load each recorded byte array at its own origin in zeroed 64 KiB memory.
Use the call and trial from the same group. Compare state at the
specified boundary before executing it.

- For each `TryClimb` region, start at its recorded entry and stop at
  the next original region boundary. Sweep all 65,536 pairs of tile
  bytes with the relevant stick bit both clear and set. At this link,
  `$4957` holds the stick, `$4962` the floor and `$4963` / `$4964` the
  adjacent tiles. Compare the successor, stack and second result at
  `$A0`. For 262,144 matched executions, b0 saved **17–21 cycles**
  and b2 saved **17–21 cycles**. These measurements justify improving
  the proof. They supply no input distribution or compiler constant.
- Start `Jump` at entry with A = 7 and X = phase. Set the vertical
  coordinate at `$4951` to 0–255 and the motion bytes at `$4958` to
  2 (jumping) and phase. Stop before the terminal `JMP MoveAcross`.
  For all 61,696 combinations with phase 15–255, neither version
  executed a call. Coordinates and motion bytes matched. Phases 15–22
  saved one cycle, 23–30 saved six, and 31–255 **lost one**.
  [LaunchPhase](../samples/mr-robot/play.act#L12) is 31. The 69 → 70
  change at launch is reachable. Branch inversion at the spring cannot
  explain this regression.

## 1. Separate placement from inline timing

Change [the inline cost walk](../src/mir6502/materialize/inlining_cost.rs)
only. Use two cycles for an untaken relative branch and three for a
taken one, independent of address. Apply this consistently to the
original leaf, caller and proposal. Continue decoding the linked
instructions at the actual origin. Include relaxed branches, additional
`JMP` instructions, spills, register transfers, addressing modes and
call/return overhead. Retain the current indexed-read convention.
Leave shared instruction costs and other selectors' page checks alone.

- Split helper correspondence from `helper_relocation_penalty`. Keep
  typed helper identity, ABI, ordered invocations, input proofs, kernel
  bytes, nested helper set and error target checks. Drop the counter
  simulation and page-delta graph in `relative_layout_penalty`. Missing
  identities, changed bodies or fault targets still fail the proof.
- Remove the [requested helper placement retries](../src/mir6502/materialize/inlining.rs)
  and the associated move list and replay in the [selection driver](../src/mir6502/selection.rs).
  Preserve unrelated witnesses and checkpoints. Never reorder a raw
  branch or fall-through routine. Keep 16 slots per policy, with the
  existing charge for early declines. Report any later groups now
  reached because no slots were spent on placement.
- Label the [trace](MIR6502_PHASE_TRACING.md#scalar-inlining) timing
  convention. Keep the existing penalty field at zero for old readers.
  Report a helper mismatch separately from a timing miss. Update the
  inline contract, [bounded selection](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#inlining)
  and goal rules with this slice. Preserve historical measurements.

**Exit** — Move identical short branches and an unchanged counted helper
across a page in both directions. Require identical inline scores.
Changing taken direction or relaxing a branch must still affect them.
Test mismatched helper bytes, targets and ordered calls. Check the
[Q4.12 controls](INLINE_Q4_12_VALIDATION.md) at two origins on cartridge
and standalone, including faults. Require zero inline placement trials.
Measure real page-sensitive cycles separately from the selector score.

## 2. Give unchanged regions zero cost difference

Extend the existing unaffected-block check in `saving`. The current
shortcut also compares generated blocks elsewhere in the routine.
Limit the comparison to instructions reachable from the corresponding
original block up to its next original boundaries. One changed expansion
elsewhere must not defeat this proof.

Use the current block origins, emitted ranges, typed storage identities
and ordered exit keys. Match instructions and internal branches in
execution order, with one-to-one control flow, identical conditions,
operands and addressing modes. Resolve control targets to corresponding
blocks, routine IDs or the same return. Keep the existing proof for
renamed private storage. Reject changed inputs, uncertain live state,
unmatched transfers or ambiguous correspondence. Equal minimum and
maximum ranges alone cannot prove equality.

On success record zero per exit and skip independent extremes. Otherwise
keep the current conservative comparison. Bound the paired walk and
memoize only within this image pair. Preserve the existing single-RTS
rule and all call checks.

**Exit** — Prove the two decrements neutral, including moved addresses.
Test increment, carry, signed comparison, short circuit and a join with
an unrelated generated block. Negative cases must include swapped
conditions with equal ranges, changed operands, extra jumps, live
register differences and reordered calls. Trace every remaining
failure in `Walk` against the current accepted baseline.

## 3. Compare shared decisions inside changed regions

Reuse the paired walk for a common prefix when the rest of a region
changes. At a proven common test compare taken with taken and fall-through
with fall-through. Keep these cases separate until computing a signed
saving for each corresponding exit. Merge with the **minimum saving**.
At divergence apply the existing old-minimum minus new-maximum bound
to the remaining work for that case. Count shared instructions once.
Do not enumerate input values or infer a condition from a matching
branch opcode. Require the same reaching value, mask and flags, with
no intervening clobber or unproved observation.

Start with the byte mask and branch before the two eager calls in
`TryClimb` b2. In [both instruction sequences](benchmarks/6502-direct-returns/trials.csv)
the masked value takes one of two routes through `BNE`, `LDA` and
`STA`. The false route also executes a `JMP`. Those routes differ by
two cycles. Pairing just this split should raise the lower bound from
seven to nine cycles against the eight required. Verify that prediction
before extending the matcher. Preserve a safe independent bound when pairing
fails. Cap the number of paired states and reuse suffix summaries by
program point and exit. Stop at calls unless their existing proofs
suffice. Keep costs for changed private stores and result transport.

**Exit** — Cover two calls, mixed taken outcomes, a shared suffix,
different masks, lost flag provenance, a volatile input, unmatched
calls and exhaustion. Check seven versus eight cycles explicitly.
Keep the [per-exit trace](MIR6502_PHASE_TRACING.md#scalar-inlining)
readable with independent bounds, proof kind and credited saving as
separate fields. Recheck all three groups. No new expansion form or
additional emission is needed.

## 4. Remove redundant register transfers exposed by inlining

Inspect the selected MIR and emitted code before the inline image is
priced. In the retained `Jump` proposal, keeping phase in X avoids an
entry `STX` but introduces repeated `TXA` operations before comparisons.
A `CMP` leaves A and X intact. A later `TXA` can still be necessary
for its N and Z flags or because another predecessor changed A.

Use [machine values](../src/mir6502/analysis/machine_values.rs) and
[machine liveness](../src/mir6502/analysis/machine_liveness.rs) at the
earliest existing post-home step that sees the redundant transfer.
Require A and the source register to agree on every incoming edge and
the replaced flag definitions to be dead or equivalent. Keep calls,
machine blocks, uncertain joins and clobbers conservative. If the
transfer is implicit, fix its typed instruction choice. A cost discount
cannot substitute for removing an emitted instruction.

Apply the rule to ordinary and inlined code in the common pipeline.
Keep the [register-reuse contract](MIR6502_REGISTER_VALUE_REUSE_DESIGN.md)
and existing pass controls. Recompute both sides of the comparison.

**Exit** — Use a generic range-test chain with a saved parameter, a
diamond, a live flag consumer and a clobbering predecessor. Compare
instructions, stack, coordinates and state on the phase sweep above.
Require no remaining launch slowdown before accepting an expansion.
If another instruction accounts for a loss, identify it in the trace
and keep the call until the path satisfies the policy.

## 5. Allow a saving to cover a later cost on the same path

Keep the existing successful local proof as the fast path. For a missed
timing threshold with complete correspondence, finish the cost walk on
the **same two images**. Carry signed savings over the original caller's
acyclic region graph. First support single-entry graphs with matched
successors, normal returns and proved tail transfers. Use the existing
local rule for loops, incomplete graphs or exhausted bounds. Never
carry credit around a backedge or across an unmatched call.

- Start with zero at entry. For each exit add its guaranteed saving.
  For balanced pricing subtract four cycles per executed inline site
  in that region. Track separately paths with and without a site.
  At joins take the minimum for each class. Propagate in topological
  order using checked arithmetic. Charge an edge once. No path
  enumeration, profiling, assumed branch probabilities or dominance
  shortcut that spends the same saving twice.
- Require a nonnegative balance at **every** reachable terminal for
  each class reaching it. Require a reachable site and a positive guaranteed
  saving on site paths for a speed win. Keep the minimum actual saving
  separate from the balance after the balanced threshold. Feed the
  resulting evidence through [the existing goal decision](../src/mir6502/goal.rs).
  At `-Os` retain the occupied-extent check, the existing allowance
  for a strict image shrink with uncertain timing and the requirement
  for a speed win on a tie. An incomplete equivalence walk still
  declines. A failed timing bound remains uncertain.
- For `Jump`, b4 saves at least 13 cycles to either destination. Every
  route to the spring test passes b4, so b7 → b8 may spend one of
  those cycles. Other entries into the phase path bypass b4. They
  receive no such credit. Preserve the two-versus-three-cycle branch
  distinction. Do not start a block-layout search to force acceptance.

**Exit** — Test a covered one-cycle loss, an uncovered bypass, two
expenses exhausting one saving, a join with unequal credits, separate
early returns, a tail call, a loop and a changed call sequence.
Compare the bounded calculation with exhaustive route costs on tiny
synthetic graphs. Trace the limiting path and class on a miss. Keep
the original call at `-O2` and `-O3` whenever one path can still
regress under this model.

## 6. Qualify linked decisions and publish the results

Use retained [build C](benchmarks/6502-direct-returns/README.md) as A.
Recheck its 12 image hashes and the [42 inputs](benchmarks/6502-bounded-selection/inputs.csv).
Save B after slice 3 and C after slice 5 in a separate directory.
Use the [four-case collector](benchmarks/6502-boolean-lowering/images.py)
at `-O2`, `-O3` and `-Os`. Adapt the [decision collector](benchmarks/6502-direct-returns/decisions.py)
and reporter in a new study directory. The old report intentionally
asserts identical listings and fixed outcomes. New winners may change
later candidates, addresses and charges.

- For both game variants show proposed and committed caller/image bytes,
  extent, per-exit proof, limiting path, actual cycles and fallback
  reason for every group. Check `Ladder` retention, `$A0`, argument
  order, `PublishSlot` in X, no callee retries, glyphs, room paths,
  [frame budgets](benchmarks/6502-loop-registers/frames.rs) and clearance
  below `$9800`. Measure actual linked page effects even though the
  inliner ignores them. Explain every changed TN image or new trial.
- Compare [serial CLI timings](benchmarks/6502-bounded-selection/measure.py),
  lines/s, materializations, emissions, internal probes, retries, paired
  states and graph work. Rotate A/B/C after warm-up, use three timed
  rounds and repeat noisy pairs. Check every timed XEX against its
  listing. Separate fewer placement trials from changes in eligible
  groups. Require bounded work and no unexplained regression.
- Run focused MIR6502 inliner, cost, selection/replay, comparison and
  register tests. Include `mir6502_leaf_inline_cli`, `mir6502_phase_trace`,
  `mir6502_direct_comparisons` and affected register integration tests.
  In the [VM crate](../tools/vm-runtime-tests/Cargo.toml) include
  `inline_scalar`, `call_predicates`, `comparison_values`, `callee_facts`,
  `fixed_q4_12`, affected register tests, the Atari and VBXE Mandelbrot
  controls and `mr_robot`. Compare ordinary and requested inlining,
  disabled controls and unpruned search. Exercise LF and CRLF through
  changed fixture or listing readers. Broaden for unexpected changes
  under the [backend test rules](../AGENTS.md#backend-test-scope).

Publish the traces, inputs and reproduction steps. Update the direct
branch note, active contracts, trace reference and index. Keep broader
matrix and PAL runs in [release qualification](MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification).
Success means justified decisions and verified code. The number of
`Ladder` calls removed is a measurement, never an acceptance criterion.
