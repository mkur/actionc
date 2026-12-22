# MIR6502 verification and layout reuse across late selectors

22 December 2026 · Verification implemented, layout proposed · [Emission design](MIR6502_EMISSION_MEASUREMENT_DESIGN.md)
· [Verification transfer implementation plan](MIR6502_VERIFICATION_TRANSFER_IMPLEMENTATION_PLAN.md)
· [Verification results](benchmarks/6502-verification-transfer/README.md)
· [Layout transfer implementation plan](MIR6502_LAYOUT_TRANSFER_IMPLEMENTATION_PLAN.md)

**Move the selected MIR, its origin and its successful verification together.**
The next selector can use that exact program as its baseline after a
successful rewrite or a decline. The proposed second step would also carry
the finalized layout. Each selector still decides which references to
resolve and which proofs to run.

## Why the selected program matters

The [earlier experiment](benchmarks/6502-emission-reuse/README.md#what-two-adjacent-selectors-can-reuse)
found 16 repeated pre-emission verifications and 16 repeated layouts per
program between adjacent selectors. The preceding selector had **changed** the MIR in 14 of
those cases for Mr. Robot and 11 for TN. Most of the opportunity lies in
keeping the winning proposal's evidence.

For example, in [TN's cross-call trial](benchmarks/6502-emission-study/ACCOUNTING.md#seven-requests-two-inputs),
word-load sharing accepts program 21 after replaying program 20's accesses
at 21's addresses. Checked-range retention then asks about 21's own accesses.
It reuses 21's check and measures placement again. Even with layout reuse,
checked-range retention would still need range projection, a fresh physical
view and a legality check. Terminal cleanup later needs eleven ordered
witnesses and a storage layout proof.

## Ownership contract

Today [`PreEmission`](../src/mir6502/pre_emission.rs) borrows the program,
and [`SelectorMeasurement`](../src/mir6502/emit.rs) also borrows it.
Returning a bare `MirProgram` from a selector ends both borrows. Keeping
either borrow inside an object that owns the same program would make it
self-referential.

The private, movable `LateProgram` owns the program, its fixed origin and
the successful verification flag. It exposes read-only access to the MIR
and a short-lived `PreEmission` view. Each view borrows the flag and owns
a fresh measurement cell. Ordinary `PreEmission::new` callers keep both
cells local. The proposed second increment would move the measurement
cell into `LateProgram` as well.

| Evidence | Publish only after | What it permits |
|---|---|---|
| Successful bound verification | [`verify_program_at_origin`](../src/mir6502/verify.rs) succeeds at `MirPhase::PreEmission` with bindings ready, including fixed-sharing claims | Skip that same check at the same origin |
| Finalized measurement | Verification, converged layout and emission, then `finish_with_relocations` all succeed | Use the payload length, final block ranges, object layout, machine ranges and execution intervals |

For layout transfer, store owned measurement facts without a back-reference
to MIR. The emitter binds them to the owner's program and origin for the
duration of a query.
Keep that pairing private. A caller can supply historical references, but
cannot substitute another program as the placement being measured. Drop
the emitter, bytes and patches as today. A measurement implies verification.
A failed emission can leave a successful verification intact. Retain no
failure or diagnostic, and retry a failed request at its normal call site.

Give the owner no `Clone`, mutable MIR access, origin setter or operation
that attaches detached evidence. Consuming it to recover editable MIR drops
all evidence. Construct a fresh owner after an edit, even if the resulting MIR
compares equal. This keeps invalidation local and requires no global cache,
generation ID, pointer comparison or program hash.

## Selection and rollback

Each selector consumes one owner and returns the owner it actually selected.
Keep the baseline intact while a proposal is speculative. Use the existing
proposal construction and preservation copies. Moving an owner adds no
whole-program copy. Only one owner survives a selector boundary.

| Outcome | Owner returned to the next selector |
|---|---|
| Skipped or unchanged without a measurement request | Pass the same owner through. Do no work to populate it. |
| No proposal, rejection or failed optional check | Return the untouched baseline with its own evidence. Discard the proposal. |
| Proposal accepted intact | Move the proposal with its own evidence. Discard the baseline. |
| Some routines restored | Discard the proposal's evidence before [restoration](../src/mir6502/late_rewrite.rs). Give the mixed program a fresh owner. Return it if accepted, otherwise return the original baseline. |
| Propagated error | Return the existing diagnostics in the existing order. No owner escapes. |

Restore by selecting the retained baseline when possible. A reconstructed
checkpoint or clone always starts empty. A new origin, binding, frame,
helper inventory, storage assignment or instruction sequence also requires
a fresh owner. Pre-materialization, post-home, post-materialization and
unbound checks remain independent.

## Pipeline boundaries

- Start empty in [`finish_materialization`](../src/mir6502/mod.rs) for each
  initial or [resumed](../src/mir6502/preparation.rs) placement. Carry the
  owner from record bases through word-load sharing. For executable output
  retain it through `finish_emission_preparation` and checked-range retention.
  Range projection borrows the current MIR and uses the existing range source.
- Let [`Preservation::select`](../src/mir6502/late_cleanup/preservation.rs)
  forward the owner whether recording is enabled or disabled. Continue
  comparing plain MIR and storing the same before/selected witnesses and
  changed routine IDs. Witness equality establishes replay coverage only.
  [`Trace::run`](../src/mir6502/trace.rs) can read the returned program via
  `Borrow<MirProgram>`. Neither tracing nor preservation owns the evidence.
- Consume the owner after the last selector, even when [terminal cleanup](../src/mir6502/late_cleanup/mod.rs)
  is disabled. Return plain MIR to materialization-only callers. Cleanup keeps its existing
  storage proof, cost, replay and pruning transaction. Final images keep
  their preparation diagnostics, real emission, fixup and physical checks.
  Keep evidence out of core checkpoints and executables. Each parameter,
  spill or byte-product trial starts independently.

Keep costs and proofs local. Rebuild physical maps from the caller's ordered
references, including removed accesses. Preserve each caller's execution
protection rules. Recompute routine costs from the current frame and ranges
on demand. Keep callee summaries, range facts, entry and exit checks, replay
and acceptance decisions within their existing scopes. This change leaves
selector order, placement policy and branch relaxation intact.

## Expected work and acceptance

The following projections join the historical [Robot](benchmarks/6502-emission-reuse/robot.csv)
and [TN](benchmarks/6502-emission-reuse/tn.csv) logs to the
[request ledger](benchmarks/6502-emission-study/requests.csv) by workload and
event. Each matching layout is the first request for a baseline owner.
The pairs below are whole-program emissions / inner probes.
The [current counts](benchmarks/6502-selector-reuse/qualification.csv)
come from `79c415c2` and stayed unchanged with verification transfer.
Both reuse columns are projections for layout transfer.

| Optimized build | Current | Adjacent matches only | Including unchanged pass-through | Physical maps throughout |
|---|---:|---:|---:|---:|
| Mr. Robot standalone $3000 | 51 / 408 | 35 / 280 | 31 / 248 | 48 |
| TN cartridge $2C00 | 38 / 228 | 22 / 132 | 22 / 132 | 32 |

Each of Robot's four trials has four adjacent matches and one further
match at X forwarding. The [intervening pointer selectors](benchmarks/6502-emission-study/selectors.csv)
return the same program without measuring it. Passing the owner through
covers these four extra cases automatically. TN has eight adjacent matches
in each of two trials, including the last handoff to checked ranges.
The [measured handoffs](benchmarks/6502-verification-transfer/handoffs.csv)
confirm all 20 avoided bound pre-emission checks on Robot and 16 on TN.
The old probe used structural equality and excluded pass-through from its
timings.

If layout transfer proceeds, charge only real emissions and probes. Count
every map and replay as before.

For word-load sharing, keep the [two-emission test](../src/mir6502/materialize/word_load_sharing_tests.rs)
for a fresh baseline. In a [pipeline trace](../tests/mir6502_phase_trace.rs),
an inherited measurement lets an intact proposal win with one new emission.
Test both cases explicitly. A mixed proposal can require one more emission.
Keep the hard budget and charge failed attempts as before.

Compare both increments against their immediate predecessor with the
[28-build equivalence checks and serial timing protocol](benchmarks/6502-selector-reuse/README.md).
Check accepted and declined handoffs, failed fixups, partial restoration,
trial isolation, changed origins and both runtime modes. Require identical
decisions, rollback, diagnostics, linked trace evidence and artifacts after
accounting for actual work and event renumbering. Compare wall time, CPU
and peak memory, including the small controls. Keep each increment only
if it earns repeatable savings on the main programs. Historical timings
already include overlapping work from selector-local reuse.
