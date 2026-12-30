# One zero-page allocation for MIR6502

30 December 2026 · Implementation plan · Modern Atari 6502 · Standalone only
· [Design decision](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#decision-for-standalone-mir6502)
· [Compiler audit](MIR6502_ZERO_PAGE_ALLOCATION_AUDIT.md)

**Goal.** Reserve program-owned bytes once, allocate callees before
callers and finish the selected program once. A successful placement
must use only the current request's MIR and its own final layout.

The [first pass](../src/mir6502/parameter_homes/zero_page.rs) and
[bottom-up traversal](../src/mir6502/parameter_homes/cross_call/chains.rs)
were the starting point for the eight slices below.

**Completed.** The [qualified policy](benchmarks/6502-zero-page-allocation/README.md)
is the default for standard standalone modern `-O2` requests with parameters,
locals or calls. Custom pass settings, other goals and programs without
such opportunities retain the established path. B, Strict and ordinary
Estimated remain available as controls. NIR, the ABI, runtime and public
CLI are unchanged.

## Milestone 1. Share reservations

### 1. Build the pool before scratch allocation

At the retained input in [routine expansion](../src/mir6502/materialize.rs),
collect reservations before the first scratch assignment. Carry the
immutable result with that input through the selected core. Use a
256-bit mask for occupied bytes. Keep unresolved observations explicit.
Each consumer still restricts allocation to its legal ABI ranges.

Feed this pool to [scratch allocation](../src/mir6502/materialize/zp.rs),
scratch displacement and the [joint selector](../src/mir6502/parameter_homes/inventory.rs).
Keep routine-specific scratch, arguments and results separate. Reuse
reservations only for the input that produced them. A different retained
program gets its own scan. Include new helper requirements before using
their bytes.

**Check** one collection per retained input, including a request with
both leaf and cross-call candidates. Exercise a fixed word, a numeric
read and write in a later routine, an opaque block followed by a known
operand, and reversed routine order. Verify that scratch cannot take
an explicitly used byte. Check every mask position, including `$FF`.

### 2. Give spills the same starting pool

Use the shared reservations in [early spill selection](../src/mir6502/materialize/spills.rs)
and [cross-call spill placement](../src/mir6502/parameter_homes/spills.rs).
Retain any additional observations required for spills, including
machine operands that only named homes may disregard under a verified
call contract. Keep permanent homes unavailable between invocations.
Preserve independent verification against expanded instructions.

**Check** that all four consumers exclude the same program-owned bytes.
Exercise a split pair, a full pool, a spill live across a loop backedge
and a helper using scratch. An optional value that cannot fit stays
inline. Required scratch must have a legal lowering or take the checked
fallback. Record any assignment changes caused by newly protected bytes.

## Milestone 2. Make one bottom-up assignment

### 3. Publish each callee's occupied bytes

Reuse [call ordering and per-site liveness](../src/mir6502/parameter_homes/cross_call.rs).
Place mandatory scratch first. Rank competing optional values with the
existing estimates and break ties by stable ID. Try the first complete
legal range. Publish the routine's actual clobbers, including captures,
scratch, spills and descendants, before allocating its callers.

Apply a callee's clobbers only to values live across that call. Check
argument setup and result delivery separately. Propagate usage through
routines that receive no optional homes. Give unknown calls, recursion
and reentry no sharing credit without a preservation guarantee.

**Check** the [existing sharing cases](../src/mir6502/parameter_homes/cross_call/tests.rs).
Siblings and a caller whose last use passes the argument may share
`$E5–$E6`. A live caller needs `$E7–$E8`. Add a diamond, a second call
with a longer lifetime, a restored capture and a clobbered word lane.
Check the assignments against final residence and spill verification.

### 4. Choose storage before the first late pass

Use [early discovery](../src/mir6502/parameter_homes/early.rs) at
[the selected core](../src/mir6502/mod.rs#L506-L539). Compute one
assignment from the current input and resolved program. Freeze all four
classes of storage before late optimization. A late rewrite that would
invalidate a binding must be declined.

First run discovery alongside normal Estimated without changing its
output. Compare the decisions on TN and full Mr. Robot. Explain differences
by reservation, lifetime, eligibility or cost. Record which decisions
still need an old address. The recorded winner and ordinary map are
available only to the independent checker.

**Check** deterministic assignments with tracing disabled and enabled,
an input with no opportunity and a changed helper or stale checkpoint.
For each dependency on ordinary completion, identify the object and
access involved. Use these cases to test the distinction in slice 5.

## Milestone 3. Finish one image

### 5. Validate initial storage in the chosen layout

Use the [storage contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
to distinguish a private cell receiving its first home from a move of
observable storage. Preserve fixed declarations, exposed addresses,
aliases and persistent values. Check the retained input and expansion
against the chosen map, including the effects on other objects.
Extend [final verification](../src/mir6502/parameter_homes/physical.rs)
and spill verification where they currently depend on an old executable.
Keep the existing relocation checks for actual moves.

| Control | Required outcome |
|---|---|
| TN numeric buffers | Check their effects on the chosen image. Fall back if an old observable location is needed. |
| Full Mr. Robot indexed global | Resolve the actual base and check index, width and 16-bit wrap. An unresolved base grants no exclusion. |
| Explicit address, alias or machine access | Preserve the named storage and reject conflicting assignments. |
| Hidden pointer cell | Preserve accesses through the pointer independently of where the cell lives. |

Test a numeric buffer that overlaps a fixed object, an indexed access
that wraps into ZP and a safe indexed access. Use a fresh checked build
outside the timed request to investigate any disagreement. Reject unsafe
results. A different private address alone is permissible under the
proposed policy.

### 6. Run the late continuation once and recover safely

Reuse the [early replay boundary](../src/mir6502/selection/early/replay.rs)
with the live assignment from slice 4. Refresh affected callee and helper
facts, then finish the chosen program. Skip the ordinary late run and
subsequent placement trial. Cost estimates decide profitability.
The [exact packaged comparison](../src/mir6502/preparation.rs#L206-L209)
stays in the reference path and qualification harness.

On failure, discard speculative bindings, forms and proof state.
Resume the unchanged checked path from clean input once, with early
allocation disabled. Preserve its diagnostics. Count all attempted work.

**Check** one late materialization, cleanup and finalization for a
successful placement, zero ordinary completions and no later placement
submission. Check the no-op path finishes once. Count other optimization
trials separately and include them in the request total. Force a failed
binding, late conflict and unresolved address. Confirm fallback matches
the reference XEX, map, listing and diagnostics.

## Milestone 4. Qualify and simplify

### 7. Measure the complete path

Reuse the [standalone measurement procedure](benchmarks/6502-early-parameter-placement/README.md#method)
with fresh same-revision builds of B, Estimated and the proposed policy.
Use TN at `$2C00` and **full** Mr. Robot at `$3000`. Run paired release
batches in both orders with repeated controls to measure noise.
Include discovery, validation and recovery in whole-request time.
Report allocations, reservation scans, late pass counts, fallback
reasons, XEX bytes and VM cycles for each program.

Run the [TN directory, panel and copy checks](../tools/vm-runtime-tests/tests/tn_dispatch.rs#L966)
and [full game frame](../tools/vm-runtime-tests/tests/mr_robot.rs#L860)
on each distinct output. Link the matching compiler policy when using
the [VM loader](../tools/vm-runtime-tests/tests/support/selection.rs),
which recompiles and checks the captured bytes.

**Decision.** Require correct standalone behavior, one late completion
on the successful path and repeatable net savings above noise on both
programs. Report size and cycle regressions explicitly before adopting
the policy. The [earlier replay savings](benchmarks/6502-early-parameter-placement/README.md#timing-decision)
excluded discovery and relocation checks and are only a comparison point.
Keep the default unchanged if qualification falls short.

### 8. Retire duplicated work on qualified paths

Switch only the qualified standalone configuration. Remove redundant
reservation scans, post-optimization rebinding, replay and checks of
hypothetical private addresses from that path. Retain the checked
fallback, the independent comparison tests and all checks of observable
storage. Verify the default build selects the measured path and reproduces
its artifacts. Update the design and publish the measurements with the
decision.

## Focused checks

Start with the existing `standalone_program_pool`, `standalone_peak_demand`
and `standalone_early_placement` library filters. Add a focused regression
for each new boundary. For allocation changes, run the standalone
[parameter-home](../tests/mir6502_parameter_homes.rs#L121) and
[trace](../tests/mir6502_phase_trace.rs#L19) integration cases and the
[alternating-subtree VM test](../tools/vm-runtime-tests/tests/cross_call_homes.rs#L251).
Use the two complete applications for the discovery decision and final
qualification. Commit after each checked slice.
