# MIR6502 implementation plan for verification transfer

22 December 2026 · Implemented · [Cross-selector design](../../../MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
· [Selector-local baseline](../../../benchmarks/6502-selector-reuse/README.md)
· [Qualification and timings](../../../benchmarks/6502-verification-transfer/README.md)

**Carry a successful pre-emission check with the exact MIR selected at a
fixed origin.** Only a check with all bindings ready qualifies. Keep the
measurement cell local to each selector.
Every existing emission, layout probe, physical view, replay and final
artifact remains necessary in this increment. Layout transfer gets a
separate decision after qualification.

## Baseline and expected work

Before editing, freeze a release compiler, matching library and source
identity from the implementation checkout. Capture the selected outputs,
traces and work for the [28 builds](../../../benchmarks/6502-selector-reuse/qualification.csv).
Compare each tree against its own control. The clean and workspace Robot
images differ. Commit each numbered slice separately.

In a diagnostic build count calls reaching
[`verify_with_binding_phase`](../../../../src/mir6502/verify.rs) with
`phase == MirPhase::PreEmission` and `bindings_ready` true. Include failed
calls. Record the trial, selector and baseline or proposal where applicable.
Keep other phases and calls outside selectors separately visible. A call
to `PreEmission::verify` can already be a local hit, so counting that entry
would overstate the work. Use test-only counters or a disposable probe.
Keep instrumentation out of production traces and timed builds.

The [Robot](../../../benchmarks/6502-emission-reuse/robot.csv) and
[TN](../../../benchmarks/6502-emission-reuse/tn.csv) logs project the following
**whole-compile verifier calls**. Group rows with `request=pre` and
`reuse=prior` or `forward` by the receiving selector. These are historical
estimates. The [measured handoffs](../../../benchmarks/6502-verification-transfer/handoffs.csv)
matched every row on the implementation checkout.

| Last selector carrying verification | Robot standalone $3000 | TN cart $2C00 |
|---|---:|---:|
| Before transfer | 52 | 38 |
| 1. Register copies | 48 | 36 |
| 2. Pointer promotion | 40 | 32 |
| 3. Pointer load sharing | 40 | 28 |
| 4. Word load sharing | 32 | 24 |
| 5. Checked ranges | 32 | 22 |

Use the [current production counts](../../../benchmarks/6502-selector-reuse/README.md#work-eliminated)
as a separate control. Emissions / inner probes / physical maps should stay
at **51 / 408 / 48** for Robot, **38 / 228 / 32** for TN and
**691 / 3,652 / 665** across the 28 builds. Require per-build equality.

## 1. Transfer the first check from record bases to register copies

- Add private `LateProgram` to [pre_emission.rs](../../../../src/mir6502/pre_emission.rs).
  Own a `MirProgram`, fixed origin and initially false `Cell<bool>`. Allow
  read-only access, creation of a fresh proposal at that origin and consuming
  extraction of bare MIR. Expose no clone, mutable program, flag setter or
  constructor accepting prior evidence.
- Give `PreEmission` a private choice of a local verification cell for
  `new` or a borrowed cell for a view made by the owner. Only successful
  `verify_program_at_origin` with bindings ready can set the cell. Keep
  `verify_prepared` diagnostic wrapping. Leave the existing measurement
  `OnceCell` on the view. Create one view per immutable candidate per
  selector and reuse it for that selector's requests.
- In [`finish_materialization`](../../../../src/mir6502/mod.rs) wrap the incoming MIR
  once per placement. Convert [record bases](../../../../src/mir6502/materialize/record_bases.rs)
  and [register copies](../../../../src/mir6502/materialize/register_copies.rs) to
  consume and return owners. Derive the origin from the owner. Retain plain
  MIR entry points for direct callers by wrapping and unwrapping once.
  Keep the view and its owner in separate locals so a borrow ends before
  the owner moves. Never store a view in its owner.
  Until slice 5, unwrap just after the last converted family. Move that
  boundary forward in each slice.
- Generalize [`Preservation::select`](../../../../src/mir6502/late_cleanup/preservation.rs)
  over the same input and output type implementing `Borrow<MirProgram>`, as
  [`Trace::run`](../../../../src/mir6502/trace.rs) already supports. Compare and clone
  only the existing MIR witnesses. Transfer works with recording on or off.
  Keep the decision log independent of verification.

**Exit checks.** Exercise a changed winner, a rejected proposal and an
unchanged baseline. A second view of a verified winner starts unmeasured
and emits again on demand without invoking the verifier. A new owner from
an equal clone, extracted MIR or another origin starts unchecked. Verify
invalid input twice and compare ordered diagnostics. Repeat the failed-fixup
test across views. Successful verification may survive that failure, and
each measurement must retry. Preserve TN's register-copy decline before
cost construction.

## 2. Extend through pointer retention and promotion

Convert both traced entry points and their
[shared selection body](../../../../src/mir6502/materialize/pointer_retention.rs).
Keep the baseline owner intact during speculation. Move the proposal on
acceptance and return the baseline on every decline. Skipped selectors pass
the owner through without initiating a check. Retain separate trace scopes,
bounded-call gates, execution protection and baseline references for replay.

Test a successful rewrite feeding promotion, a rejected proposal followed
by reuse of the baseline, and a selector that requests nothing. Cover both
preservation modes and verify unchanged replay counts.

## 3. Handle partial restoration in staging and pointer selectors

Start with [argument staging](../../../../src/mir6502/materialize/argument_staging.rs),
then convert [pointer byte plus one](../../../../src/mir6502/materialize/pointer_byte_plus_one.rs)
and [pointer load sharing](../../../../src/mir6502/materialize/pointer_load_sharing.rs).
Keep staging eligibility, ordered read proofs and physical replay specific
to their callers.

- If all affected routines survive, keep the same proposal owner, borrowed
  view and initial cost through the final gates. A second view here would
  lose selector-local measurement reuse.
- Before [restoring rejected routines](../../../../src/mir6502/late_rewrite.rs),
  end proposal and rewrite borrows, discard the proposal cost and consume
  the owner. Edit bare MIR, create a fresh owner and rebuild local views.
  Preserve the caller's existing empty-set behavior and order of checks.
- Return the mixed owner only on final acceptance. A failed replay, unknown
  cost, failed verification or size tie must return the original baseline
  with its own verification state. Never recover evidence by comparing MIR.

Test intact, mixed and empty selections and rollback after a mixed candidate
has verified. Check that the mixed candidate verifies independently and
that a following selector reuses only the winner's success. Exercise staging
directly since the primary workloads skip it.

## 4. Carry verification through X forwarding and word sharing

Apply the same restoration rule to [X forwarding](../../../../src/mir6502/materialize/argument_staging/x_forwarding.rs)
and [word sharing](../../../../src/mir6502/materialize/word_load_sharing.rs). Preserve
precise entry flags, bitwise forwarding, exit checks and decline reporting.
Keep the [word-sharing work guard](../../../../src/mir6502/materialize/word_load_sharing_tests.rs)
and [trace assertion](../../../../tests/mir6502_phase_trace.rs). A fully accepted
batch still uses **two** emissions even with inherited verification. A
restored batch can use three.

Test a measured winner passing through two selectors that request nothing
before X forwarding. This accounts for four projected Robot savings across
four trials. Check that no skipped stage creates a verification or emission.

## 5. Reach checked ranges and stop before cleanup

Keep the owner through `materialize_program_with_origin_and_runtime_preserving`
and `finish_emission_preparation` on both the [initial path](../../../../src/mir6502/mod.rs)
and [resumed placements](../../../../src/mir6502/preparation.rs). Borrow its MIR for
range projection and convert [checked ranges](../../../../src/mir6502/materialize/pointer_retention/checked_ranges.rs).
Keep the range source and access witnesses unchanged.

Unwrap before [terminal cleanup](../../../../src/mir6502/late_cleanup/mod.rs), even
when cleanup or checked ranges are disabled. The materialization-only path
unwraps after word sharing in both byte-product callbacks. Leave core
checkpoints, placement retries, pruning, prepared and raw finalization
independent. Each new pipeline starts unchecked.

Test TN's word-sharing handoff, missing range candidates, trial rollback
and the materialization-only return. Confirm that final preparation still
checks the selected MIR before its snapshot and raw emission retains its
own diagnostics. Check cleanup and spill pruning with preservation enabled.

## 6. Qualify verification transfer independently

In a separate diagnostic run, recheck every inherited success at its first
use in the receiving selector with the ordinary verifier and the current
program and origin. Fail on any disagreement. Keep these extra checks out
of the call counts. Confirm that verification in other phases, before helper
resolution and outside the late selectors is unchanged.

Run affected MIR6502 library, integration and [VM targets](../../../../tools/vm-runtime-tests/tests)
as each family changes. Finish with full affected MIR6502 coverage, both
runtimes, ABI and placement trials, MADS relocation and LF/CRLF reconstruction.
Exercise tracing off, complete and truncated, plus per-routine reporting.

Repeat the [production comparison](../../../benchmarks/6502-selector-reuse/compare.py).
Compare XEX, listings, diagnostics, complete compiled results, intermediate
and returned MIR, selection, rollback and final proofs. Also compare the raw
event journals and work counters. The existing comparison removes emission
wrappers and separates two counters that must match in this increment.

Use the [six-round serial protocol](../../../benchmarks/6502-selector-reuse/README.md#serial-results)
with the frozen control, slice 2 and slice 5. Warm each ordinary release CLI,
rotate order and keep tests and probes out of the timing run. Publish paired
wall and CPU differences, spread, peak RSS, source identities and verifier
counts for Robot and TN. Include CIRCLE.DM1 and ALLOCATE cart as small
controls. Require repeatable savings over the control on both primaries
and investigate memory or small-program regressions. Resolve any discrepancy
before considering layout transfer.
