# MIR6502 implementation plan for direct zero-page pointer access

Implemented · 25 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Production qualification](../../../benchmarks/6502-direct-zp-qualification/README.md)
· [Design](../../../MIR6502_DIRECT_ZP_POINTER_HOMES_DESIGN.md)
· [Audit](../../../benchmarks/6502-direct-zp-homes/README.md)
· [Scratch contract](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)

**Remove a pointer copy only when every fetch can use the original home
and every use of the copy is accounted for.** Start with stores that
already satisfy the current privacy checks. Prove the origin of each
scratch byte before admitting additional sites. Extend the proof to one
conditional edge last.

Deliver six independently tested commits. Keep all selection inside
[pointer retention](../../../../src/mir6502/materialize/pointer_retention.rs)
after placement, under the existing peephole and pointer loop retention
gates. Apply the same rules to the default goal, `-O2`, `-O3` and `-Os`.
Leave pointer promotion, call retention, shared-index copying, outlining,
the allocator, ABI, NIR and public options unchanged.

## Delivery

| Slice | Commit | Result |
|---|---|---|
| 1 | `1aaf1334` | Removed ten complete setups across Boing and KALSCOPE. |
| 2 | `e3684941` | All 32 size builds kept the same XEX, listing, map and work counters as slice 1. |
| 3 | `ac45f546` | Removed both independent copies per TN image and the final one in `Compose`. |
| 4 | `d8e3885d` | Reached 43 bytes per TN image and 16 bytes in cartridge ALLOCATE. |
| 5 | `07761085` | Reached 83 bytes per TN image and 16 per Mr. Robot image. |
| 6 | [Qualification](../../../benchmarks/6502-direct-zp-qualification/README.md) | Checked both runtimes, made storage certification lazy after profiling and verified identical artifacts. |

## Baseline and checkpoints

Use unmodified release builds of `cd46f259` for every comparison. The
[audit files](../../../benchmarks/6502-direct-zp-homes/README.md#reproduction)
are in `04ab25f2`. Keep both diagnostic patches and their environment
switches out of production builds. Record the revision, runtime, goal
and origin with every measurement. Use the same sources and runtime
files in each pair of builds.

| Slice | Change | Cumulative evidence to check against the control |
|---|---|---|
| 1 | Simple stores | Boing saves 16 bytes and KALSCOPE 24 per runtime |
| 2 | Definition and observation queries | Identical output and work to slice 1 |
| 3 | Apply the proof to existing accesses | TN and TNDBG save 16 bytes each, Mr. Robot saves 8 |
| 4 | Complete single-block accesses | TN and TNDBG save 43 each, ALLOCATE saves 16 on cartridge |
| 5 | A guarded second read | TN and TNDBG save 83 each, Mr. Robot saves 16 |
| 6 | Production qualification | Account for all 32 cases, including unchanged images |

These are [experimental checkpoints](../../../benchmarks/6502-direct-zp-homes/images.csv).
The scope experiment bypassed a safety check. Explain differences by
site, including correct refusals. Never weaken a proof to reach a byte
count. Compare emitted code against the preceding slice as well as the
control to catch a lost optimization hidden by another gain.

## 1. Accept simple byte stores under the existing checks

* In the [direct selector](../../../../src/mir6502/materialize/pointer_retention/direct.rs),
  reuse `resident_pair`, `owned_pair` and the existing four-operation setup
  for `$AC/$AD`. Keep the fast paths for unobserved scratch and complete
  overwrite. Require both lanes dead after the last operand.
* Recognize an immediate or independent byte loaded into A, an optional
  immediate AND and the final indexed store. Accept an unchanged incoming
  Y or an independent Y load. Keep the payload, mask, index and store in
  their original order. Change only the base pair and delete the setup.
* Check the placed addresses of both home bytes and all direct operands.
  Require a stable, unexposed named object and ordinary target access.
  Preserve the offset or live Y addressing form. Reject live setup A or
  N/Z, unclassified effects and any possible change to the home before
  the address fetch. Retain the physical reads of both home bytes in
  subsequent effect and liveness queries.

**Exit check.** Extend the [retention tests](../../../../src/mir6502/materialize/pointer_retention_tests.rs)
for both Y forms, the retained mask, a valid argument home, split or
wrapping pairs, scratch overlap, volatile targets and a live high lane.
Check [KALSCOPE](../../../../tools/vm-runtime-tests/tests/kalscope.rs) through
the first erase and Boing's zero stores across a page with guard bytes.
Verify the ten removed setups across four images. TN should be unchanged.

## 2. Prove which stores supply each scratch read

* Add a narrow query to [home definitions](../../../../src/mir6502/analysis/home_definitions.rs)
  through the [post-home context](../../../../src/mir6502/rewrite/context.rs).
  For each lane, check the exact store reaching each proposed consumer
  and enumerate every use of that store. Reject an entry path without
  a write, competing origins, unreachable sites or a possible clobber.
  Keep the existing initialization and single-window deadness APIs intact.
* Cross-check the use sites against the actual typed operands. One site
  can read the pair as an address and also read a lane as data. Include
  terminators, call inputs, return obligations and aliases. Use
  [home liveness](../../../../src/mir6502/analysis/home_liveness.rs) for death on
  each exit path. Only definite writes kill earlier values.
* Add a direct-access query alongside [scoped reads](../../../../src/mir6502/late_cleanup/scoped.rs).
  Classify every overlapping [observation](../../../../src/mir6502/late_cleanup/mod.rs)
  as a matched operand, an independent reader or a blocker. Keep the
  existing physical storage and execution exclusions. Preserve ABI,
  machine, interrupt, callback, borrowed storage, indexed range and
  unknown observations. Leave global storage ownership unchanged.
* A retained local reader must exclude the removed definitions on every
  path. A foreign generated reader must have independent local definitions
  for all bytes it reads, including both bytes of a pair. Follow explicit
  definitions across predecessors when necessary. Invalidate this evidence
  at calls, barriers and possible alias writes. Check caller reads after
  return separately. A definition before a call cannot by itself protect
  a read after it.

**Exit check.** Exercise the queries in isolation. Pair a safe predecessor
definition with missing-entry, partial-write, mixed-join, first-iteration,
second-operand, call and return counterexamples. Include a foreign routine
that prepares its own pair and one that reads an incoming lane. Preserve
the standalone `PrintF` observation of `$A3–$AF`. Keep production discovery
unchanged and compare slice 1 artifacts and work.

## 3. Use the proof for existing single-block accesses

* Reuse the current access recognizers. Consider surviving copies after
  the existing rewrites in `apply_with_bounded_calls_traced`, before it
  returns the proposal. Skip promotion and disabled loop retention.
  Filter for eligible setups before requesting expensive facts.
* Freeze this input for discovery. Use one [snapshot](../../../../src/mir6502/analysis/posthome.rs)
  per relevant routine generation and share observation classification
  for a given program and physical map. Keep the original program's
  external obligations. Resolve operation sites against the exact input
  that produced them, rebuilding local observations after earlier edits.
  Never apply baseline operation indices to a shortened block.
* Record the routine, generation, both store sites, original operations,
  selected home and consumer operands. Validate the full replacement
  before splicing. Choose disjoint edits in stable block and site order.
  Update affected routines, statistics and fact generations. Recheck
  surviving readers against the combined result so two deleted setups
  cannot justify each other.
* Use the existing linked trial, `replay_selected` and [late preservation](../../../../src/mir6502/late_cleanup/preservation.rs).
  Reproduce the exact selection from the input with the candidate map.
  Require verified MIR, unchanged frames and observable exits, a smaller
  emitted image and no code or home growth in an affected routine.
  On failure return the intact trial input. Add no per-site emission,
  placement search or subset retries.

**Exit check.** Test an earlier splice shifting a candidate, a changed
home on replay, overlapping edits, circular justification, failed cost
and complete rollback. Check the length read in TN's `Range`, the length
store in `InputLine` and the last store in Mr. Robot's `Compose` with
independent readers in `Label`. Change one reader to consume an incoming
lane and require rejection. Check the [reporting and switch controls](../../../../tests/mir6502_pointer_retention.rs).

## 4. Retarget complete single-block accesses

Extend the same recognizer and proof. Match bounded typed sequences
and list every address operand before proposing a deletion.

| Case | Preserve | Reject |
|---|---|---|
| Computed byte index | Byte addition, transfer to Y, independent payload reload and final store | Reload aliasing scratch, changed flags or an unstable home |
| Byte update | Load, immediate add or subtract and final store through the same address | A changed index, intermediate write or unmatched consumer |
| Two-byte read | Low and high loads, intervening compare or addition, carry and a disjoint low-result store | Overlapping staging, changed offsets or any possible mutation before the high fetch |

Preserve the distinction between explicit offsets and an existing Y.
Prove every intervening direct access against the physical map, including
placed spills and result staging in `$AE`. A final indirect store may
overwrite the pointer after its last fetch. Never infer stability for a
later fetch from that rule. Preserve ordinary page crossing, byte index
wrap and 16-bit address wrap without adding a guard.

**Exit check.** Exercise `curpos+1` wrapping to zero, increment and
decrement with carry or borrow, a low byte at a page boundary, and a
store aliasing each pointer lane before versus after the final fetch.
Check [ALLOCATE](../../../../fixtures/runtime/allocate_word_load_sharing.act)
for exact, split and second-block allocations on both runtimes. Keep
standalone blocked by the machine observation. Separate TN's five
eight-byte savings from the three-byte retry branch relaxation.

## 5. Redirect a guarded second read atomically

* Require a read and compare ending in a conditional branch. Exactly
  one successor must need the complete pair. Require a single predecessor
  for that successor, no alternate entry or backedge into it, and both
  lanes dead on entry to the other successor. A fresh setup in a loop
  header is eligible. A pair carried around the loop is outside scope.
* Allow only independent index preparation before the second load.
  Prove the same source pair and both store origins at both reads.
  Require both scratch lanes dead immediately after the second read.
  Keep the branch, both reads and all index operations in place, even
  when the second address equals the first.
* Extend the local edit record with the exact branch, successor, second
  range and consumer. Validate both blocks together. Reserve both ranges
  before choosing another edit. Change the operands and remove the four
  setup operations as one transaction. Use the [rewrite driver's](../../../../src/mir6502/rewrite/driver.rs)
  `shift_fused_compare_producer_after_splice` on the deletion. Check the
  resulting reference still selects the original compare. Reject stale
  generations, changed edges or conflicts without applying either half.

**Exit check.** Test both edge orientations, an empty path, a one-lane
live sibling, a join, a backedge, a call or barrier, an exposed target,
and stale successor and compare references. Exercise `Range` at both
bounds, `Print` and `PrintFname` at lengths 0, 1, 254 and 255, both
`Convert` loops and `Label`. Check the ordered target reads and calls.
The trial removed ten copies per TN image and left `Pull` untouched.

## 6. Qualify production builds and publish the decision

* Preserve the audit as historical evidence. Publish a separate report
  with clean build revisions, commands, per-case hashes, linked sizes,
  listings, relocation and [work counters](../../../benchmarks/6502-direct-zp-homes/work.csv).
  Compare the 32 cases under each goal and confirm the default matches
  `-O2`. Investigate changes in the 21 previously unchanged images and
  account for every difference from the [copy census](../../../benchmarks/6502-direct-zp-homes/sites.csv).
* Compare loop retention disabled, call retention alone, promotion alone
  and peepholes disabled against the same settings on the old compiler.
  Compare diagnostics for [known disabled-mode failures](../../../benchmarks/6502-address-outlining/README.md#controls-and-backend-checks).
  Check existing address helpers, final branch encodings, selected trace
  snapshots and identical output with tracing off, full and filtered.
* Reassemble changed listings with MADS using LF and CRLF. Compare
  relocation with independent compiles at two valid origins, including
  `$2C00` and `$2E00` for TN. Follow the [relocation test](../../../../tests/mir6502_bounded_call_pointer_retention.rs).
  Normalize only host text and exercise both line endings through any
  changed parsing or instrumentation. Preserve binary and ATASCII bytes.
* Extend the [VM oracle](../../../../tools/vm-runtime-tests/tests/pointer_retention.rs)
  and [TN workloads](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs).
  Compare ordered accesses, guards, returns, stack and [cycles](../../../benchmarks/6502-direct-zp-homes/timings.csv).
  Check Mr. Robot HUD writes on both runtimes and HUD RAM on standalone.
  Report TN buffer addresses, both copy arenas and two 64-file panels
  separately. Check page penalties even in routines with unchanged code.
* Check that TN still needs three materializations, 24 emissions and
  144 inner probes per build. Explain the trial's extra emission in
  cartridge ALLOCATE and both Mr. Robot builds. Measure release compile
  time separately from trace collection. Reject per-site analysis rebuilds
  or linked retries.

**Exit check.** Run the [MIR6502 release checks](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks),
including affected code generation, integration, VM, opt-in MADS and TN
workload tests. Record results and any retained copies. Update this plan,
the design and the [implemented pointer-retention boundary](../../../MIR6502_POINTER_RETENTION_PLAN.md#implemented-boundary).
Leave temporary pairs, partial setups, general control-flow propagation
and narrower runtime invocation contracts for separate work.
