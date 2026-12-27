# MIR6502 runtime and standard library contract implementation plan

Status: complete, 2026-11-17. All nine slices implemented and qualified.

Implement the [contract design](../../../MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md) in
the slices below, committing each slice after its focused checks pass. Deliver
SArgs support first through the existing typed capture operation. Reuse that
work for arithmetic helpers and selected standard-library implementations.
Preserve unrelated working-tree changes.

## Outcome and scope

Allow existing entry analysis, callee summaries and ZP residence to understand
supported runtime boundaries. A caller can keep a home across a call when the
complete normal-return footprint preserves it. Inputs and guaranteed results
remain independent of possible clobbers and full invocation observations.

This delivery covers:

- SArgs capture into the existing contiguous parameter frame.
- Word/byte multiply, word shifts and wide multiply/shifts.
- Compiler-owned division/remainder families and their terminal fault paths.
- Ordinary Action library wrappers through existing analysis, plus validated
  `SYS.SCompare`, `SCopy`, `Zero`, `SetBlock` and `MoveBlock` bindings.
- A coverage inventory identifying the remaining library contracts.

Keep source syntax, SemIR/NIR contracts, the public ABI, helper instruction
bodies and emitted capture descriptors unchanged. Keep the ZP pool, ownership
rules, placement transaction, final-cost acceptance and rollback. The four-byte
limit on a routine's own home-selection eligibility is separate from removing
that limit on understanding a callee's argument capture.

Do not fold the other Huffman repairs into this work: public LONGCARD result
support, parameter/result ABI separation, caller-body eligibility, local-only
leaf discovery and ordinary-global overlap precision remain separate. Broader
conversion, I/O and device contracts follow the inventory, after their returning
dependencies are supported. No blanket library purity or preservation claim.

## Working baseline

Before the first behavior change, record the current revision, configuration
and source hashes with the existing
[Huffman audit](../../../benchmarks/6502-huffman-facts/README.md) and TN comparison path.
Reuse matching existing receipts where possible; do not regenerate large
artifacts after every slice. The audited Huffman baselines are 3,851 packaged
bytes for portable storage and 3,781 for the fixed-address driver, both with
zero named ZP homes. Compare each program against itself at the same origin and
runtime. Keep raw images, traces and listings under ignored `build/`.

Commit the completed design/plan and their relevant cross-links separately
from implementation. Do not sweep other documentation or audit files into that
commit without checking their scope.

## Slice 1 — Describe SArgs capture once

- Add one shared capture-summary builder using `SArgsCapture`, its owning
  frame and the supported helper binding. Reuse current home, effect and
  transfer types; introduce no new executable IR form or descriptor parser.
- Enumerate all incoming ABI byte lanes, including `$A3` onward. Describe each
  destination parameter byte and its guaranteed definition on normal return.
  Keep scratch writes and register/flag clobbers separate from those definitions.
- Record supported binding provenance at the existing resolver boundary where
  needed. Use a small local witness; helper names or matching addresses alone
  cannot certify a custom replacement. Keep facts unavailable until binding.
- Retain the Break state observation and may-stop behavior. Describe the normal
  copy and scratch footprint without requiring an Error-handler clobber map.
  Keep full invocation effects for deletion/reordering consumers.
- Reuse the existing frame/count checks, validate representable ABI lanes and
  preserve the emitted call/descriptor. This slice produces facts; entry and
  residence admission remain unchanged until slice 2.

Check a mixed five-byte scalar/pointer capture, a four-byte direct-capture
control, malformed frame/count, an unsupported binding and every captured lane.
Run the affected capture-summary tests and existing
[capture emission tests](../../../../src/mir6502/materialize/sargs_capture_tests.rs).
Commit the slice.

## Slice 2 — Admit SArgs callees to existing analyses

- Feed the capture summary into actual-entry home/machine transfers and callee
  memory summaries. Reads precede guaranteed definitions. Capture initializes
  callee parameter bytes; it does not logically initialize an overlapping
  caller object.
- Remove the four-byte capture-strategy threshold from actual-entry ABI
  completeness for validated SArgs frames. Keep type/frame consistency and
  canonical checks at every call, including repeated sites. Preserve current
  supported ABI extents and planned-capture restrictions.
- Replace blanket SArgs rejection in acyclic entry composition and residence
  call checks with the shared supported-capture query. Compose normal-return
  writes through the whole callee, including its frame, scratch, temporaries
  and descendants. General full-effect queries keep their current meaning.
- Keep structural checks before helper resolution, and run mandatory
  binding-dependent residence checks immediately after resolution in baseline
  preparation and every replay path. No pending proof may reach dependent
  cleanup or final acceptance. Do not disable unrelated verifier checks.
- Extend existing freshness/compatibility checks to the capture binding and
  normal-return facts used by callers. A changed descriptor, frame, binding or
  descendant invalidates those facts and uses existing rejection/replay.
- Retain the callee's current contiguous parameter homes. Leave its own
  placement eligibility, terminal handoff and unrelated spill-discovery scope
  unchanged. This slice enables caller preservation across SArgs callees.

Check a live caller ZP home, scratch collision, missing/reordered later argument
lane, nested wrapper and stale binding/frame. Run affected entry/residence tests,
the SArgs cases in [call ABI tests](../../../../tests/mir6502_call_abi.rs), and
`sargs_capture_executes_all_lanes_and_returns_past_descriptor` in the
[cross-call VM target](../../../../tools/vm-runtime-tests/tests/cross_call_homes.rs).
Extend that existing VM control to observe caller preservation in both runtimes.
Commit the completed SArgs slice before proceeding to the wider catalog.

## Slice 3 — Consolidate helper signatures and result layouts

- Put existing argument, result and effect descriptions behind one small
  MIR6502 contract module keyed by `MirRuntimeHelper`. Retain thin accessors
  from [materialization](../../../../src/mir6502/materialize/runtime.rs).
- Make the primary and additional result widths explicit. Provide one byte
  projection for both, including all of `$C4–$C7` for wide helpers. Describe
  supported entry and normal-return facts independently of may-effects.
- Reuse the binding and capture machinery from slices 1–2. Avoid a second
  signature catalog, analysis cache or helper whitelist in each consumer.
- Strengthen declaration/invocation checks for canonical inputs, primary and
  additional result homes/widths and effect consistency before stronger facts
  are consumed. Retain conservative behavior for unsupported contracts.

Run focused helper signature, effect-projection and verifier tests. Check
missing high result bytes and inconsistent primary results explicitly. Use
existing emission controls to confirm unchanged helper selection and bytes;
do not update executable fixtures solely to hide a metadata discrepancy.
Commit the slice.

## Slice 4 — Compose multiply and shift contracts

- Validate contracts for `MulByte`, `Mul`, `Lsh`, `Rsh`, `Mul32`, `Lsh32` and
  `Rsh32` against their selected generated, linked or resident implementations.
  Cover private calls/fallthrough where present. Reviewed manual contracts are
  sufficient for supported assembly; no general disassembler expansion is required.
- Adapt validated helper inputs and guaranteed results to the existing entry
  and machine/home liveness transfers. Keep argument reads even for a pass-through
  result. Do not infer entry requirements from the full scratch read footprint.
- Allow these helpers in native call composition and direct residence checks.
  Reuse the normal-return query and binding freshness from the SArgs slices.
  Source caller-body restrictions remain independent.
- Keep conservative register/flag clobbers and publish no new flag provenance.
  Extend the fact report with helper sites and unavailable-contract reasons;
  ordinary Action-call counts alone must not classify helper-bearing routines.

Check zero/boundary shifts, result lanes, initialized internal scratch versus
real inputs, direct and nested preservation, and an unsupported override.
Run relevant MIR6502 cases from the existing integer-shift and wide-integer VM
targets, selecting cases that exercise the affected helper families. Include
an ordinary Action arithmetic library wrapper as the analyzed-library control.
Commit the slice.

## Slice 5 — Use normal-return facts for division

- Complete contracts for signed/unsigned word, narrow, wide and shared-divmod
  helpers using their existing ABI/result layouts and `helper_return_effects`.
- Preserve full invocation effects and the divide-by-zero stop. Normal-return
  entry/result and preservation queries must not be rejected merely because a
  terminal Error path has unknown effects or calls the runtime/OS.
- Retain generated non-return guards, including when Error itself returns.
  Do not export an output from `Fault` or obtain preservation vacuously from
  an invocation with no normal return.
- Compose the normal-return projection through native wrappers without changing
  general read/write summaries used for deletion, motion or observable stores.

Run the affected helper-contract tests and MIR6502 cases from
[modern arithmetic](../../../../tools/vm-runtime-tests/tests/modern_arithmetic.rs) and
[wide integers](../../../../tools/vm-runtime-tests/tests/wide_integers.rs). Cover a live
home outside successful scratch, unused-result division by zero, prior observable
state and the existing returning-Error-handler case. Reuse these controls rather
than adding a new fault-test matrix. Commit the slice.

## Slice 6 — Retain library identity and certify a reader

- Extend [interface resolution](../../../../src/mir6502/interfaces.rs) to retain a typed
  association between the public interface/result signature and its selected
  binding before declaration-only routines are removed. Keep per-binding
  evidence for both absolute and linked targets.
- Feed library contracts into the same query/transfer vocabulary as helpers,
  while retaining the public Action ABI. Ordinary Action implementations use
  existing analysis; embedded assembly/resident entries use reviewed metadata
  attached to implementation/binding identity.
- Certify `SYS.SCompare` in each supported provider, with complete scratch,
  entry and public result facts. Retain string read uncertainty independently
  of finite writes. Include its internal machine control flow in the contract.
- Preserve qualified/prelude identity and user-name shadowing. Preserve
  interface-specific result widths even for shared-address bindings such as
  `Peek`/`PeekC`; this identity regression need not grant those routines new
  optimization eligibility.
- Reuse the existing pre-materialization SYS resolution boundary and freshness
  checks after body transformations. Do not make the optimizer consult SemIR
  or change public declarations to carry physical register clobbers.

Run focused interface/binding tests and a small string-reader VM control for
both providers, observing its signed result and live caller state. Check a changed
implementation/dependency invalidates its certificate. Commit the slice.

## Slice 7 — Describe library buffer effects

- Add only the shared effect representation needed to retain argument-relative
  buffer accesses alongside fixed scratch. Use captured typed arguments and
  existing ownership/overlap queries; unknown extent remains unknown in that
  direction. Do not add a library-specific alias analysis.
- Certify `SCopy` as the first buffer writer. Retain both source reads and
  destination writes. Project its effect at each invocation, including repeated
  calls with different actual buffers.
- A consumer unable to represent the combined footprint keeps its conservative
  answer. The new residence query may exclude unexposed private homes only
  through the existing ownership contract. Exposed objects, explicit numeric
  addresses and unsupported machine effects retain their observations.
- Keep observable calls and reads ordered. A finite scratch set or unused
  result cannot make the operation removable. Preserve full physical checks
  and final-cost acceptance.

Check a live private home, exposed destination, unknown destination/extent and
valid alias/overlap cases under the routine's semantics. Use focused effect and
residence tests plus one cartridge/standalone copy VM control. Commit the slice.

## Slice 8 — Certify the memory library group

- Apply the same buffer-effect machinery to `Zero`, `SetBlock` and `MoveBlock`,
  using separate evidence for each selected implementation.
- Include Zero's fallthrough into SetBlock and each routine's complete scratch
  and result/entry behavior. Read dynamic sizes from actual argument lanes;
  known counts do not prove arbitrary destinations private or disjoint.
- Validate larger public argument lists independently of capture strategy.
  Standard-library assembly entries that consume ABI lanes directly must not
  receive an invented SArgs prologue. Keep any remaining unsupported boundary
  explicit in the coverage report.
- Start the library inventory with all selected contracts and their proof
  components. Record conversion/I/O/device gaps and returning dependencies;
  terminal Break/Error alone is not an unsupported dependency.

Run grouped memory-operation controls in both providers, covering zero/nonzero
counts, a page boundary, valid overlap behavior, scratch collisions and live
caller state. Reuse existing runtime-link closure tests for fallthrough, adding
only a missing contract assertion where needed. Commit the slice.

## Slice 9 — Measure the completed coverage

- Repeat the Huffman facts/home audit for both layouts and the no-inline control
  with matching origins/configurations. Run its MIR6502 cartridge/standalone
  VM tests and retain the existing LF/CRLF loader coverage.
- Compare TN against the recorded baseline: actual packaged size, named homes,
  temporary ZP, changed routines and remaining blockers. Exercise the affected
  TN/runtime controls if its selected code changes. No size saving is promised.
- Save a compact receipt with source/image hashes, contract availability,
  helper/library sites, normal versus full effects, placement outcomes and any
  fallback. Report compiler work/time only from comparable configurations.
- Verify trace/report generation does not change the image, remove temporary
  probes, update design/plan status and document the remaining library inventory.
  Keep large raw artifacts under `build/`. Commit the qualification slice.

## Validation discipline

Use filtered library tests and explicit affected integration/VM targets. Do not
run the full repository suite after each slice or repeat passing cases after
documentation-only changes. Batch distinct boundary cases; use existing VM
controls for runtime behavior and units for the contract matrix. If affected
host fixture processing is newline-sensitive, exercise LF and CRLF through
the actual loader/instrumentation path.

Changes are intended to stay within MIR6502 contracts and their consumers.
If implementation changes shared frontend/NIR/verifier/printer contracts, run
the required shared-contract checks from AGENTS.md. Broaden backend coverage
when the actual change or a failure requires it. Record exact commands, filters
and results in each slice's receipt; never label filtered runs a full suite.

The accepted result is accurate, current contracts used by existing analyses,
with retained execution behavior and exact rollback on failed proofs/costs.
Contract availability and ZP placement are separate outcomes. Unchanged TN or
Huffman size is acceptable when independent restrictions still block placement.

## Implementation checks

All commands use `CARGO_TARGET_DIR=build/checked-arena/shared-target`, dev/test
optimization level 1, debug info disabled and two build jobs.

- Slice 1: `cargo test --lib sargs`: 11 passed. Includes mixed five-byte
  capture metadata in both runtimes, stale/custom binding rejection and the
  existing descriptor/relocation emission oracle at two origins. No admission
  or emitted-code change. A test with unused call arguments encountered an
  existing pre-materialization temp-cleanup loop; the metadata control now
  constructs the callee without an unnecessary caller. Runtime calls remain
  covered by the existing emission and upcoming VM controls.

- Slice 2: `cargo test --lib mir6502::runtime_contracts` (2),
  `cargo test --lib mir6502::analysis::known_callees` (73),
  `cargo test --lib mir6502::parameter_homes::calls` (9),
  `cargo test --test mir6502_call_abi sargs` (1), and the VM target
  `cross_call_homes sargs_capture_executes_all_lanes_and_returns_past_descriptor`
  (1, both runtimes) passed. The VM control confirms an actual caller ZP home
  survives capture. Nested entry composition, every later argument lane,
  scratch collisions and stale frame/binding rejection are covered. Full
  invocation effects remain unknown; only the explicit residence summary uses
  returning writes. Core structural checks precede resolution; mandatory full
  residence validation runs immediately after resolution, including replay.

- Slice 3: shared helper signatures and explicit primary result widths;
  argument byte lanes derive from the private ABI. Focused library filters:
  `mir6502::runtime_contracts` (3), `mir6502::verify` (44),
  `mir6502::analysis::effects` (27), and
  `mir6502::materialize::sargs_capture_tests` (2) passed. Two legacy unit
  fixtures used fictitious helper result homes; they now use real signatures
  and explicit result capture. The wide result projection intentionally adds
  the formerly omitted primary high byte. No helper body or executable fixture
  was changed.

- Slice 4: `cargo test --lib mir6502::runtime_contracts` (5) passed;
  the same freshly built library test runner passed `mir6502::analysis::known_callees`
  (73) and `mir6502::parameter_homes::calls` (9). VM filters
  `integer_shifts integer_shifts_dynamic_counts_and_argument_calls_match_floor_division`
  and `wide_integers wide_multiply_divide_remainder_and_shifts_match_host_oracles`
  passed across their existing modes/runtimes. Native arithmetic wrappers now
  compose canonical entry and result facts, including pass-through shifts;
  scratch reads stay out of entry requirements. Binding evidence includes
  private fallthrough dependencies and adjacency. The audit probe reports
  helper sites and normal-return writes separately from full effects.
  Test preparation now uses optimized NIR and the public MIR preparation path,
  avoiding the raw-core temporary-cleanup issue noted in slice 1.

- Slice 5: helper contract tests (6) and the built library runner's existing
  known-callee tests (73) passed. VM filters passed in their existing modes
  and runtimes: `cross_call_homes returning_division_preserves_a_live_caller_home`,
  `modern_arithmetic error_handler_observes_state_before_the_failed_operation`,
  `modern_arithmetic modern_fault_survives_dead_result_elimination_but_not_unexecuted_branch`,
  and `wide_integers wide_zero_divisors_fault_before_stores_and_do_not_resume`.
  These retain unused-result faults, prior observable stores and the defensive
  guard when Error returns. Fault itself has no returning contract. Aggregate
  OS effects are accepted only when explained by current returning boundaries.
  A word-sized caller control exposed an independent planning limit: a proposed
  `$A2/$A3` home collides with fourth-argument setup at `$A3`; final validation
  correctly rejects the trial. The byte control verifies actual ZP preservation
  across division. Allocation and rollback policy are unchanged.

- Slice 6: `cargo test --lib mir6502::runtime_contracts::library_tests` (1),
  the built library runner's `mir6502::interfaces` filter (3),
  `cargo test --test embedded_modules implicit_sys_compatibility_aliases_compile_in_all_backend_runtime_pairs`
  (1), and VM `runtime_library_contracts` (1, both providers) passed.
  The control checks signed string comparisons, page crossing, untouched strings
  and a live caller ZP home. Binding tests retain Peek/PeekC identity at their
  shared cartridge address, reject missing/stale evidence and preserve local
  name shadowing. Assembly bytes and public declarations are unchanged.

- Slice 7: library contract tests (2), physical-observation tests (3), and VM
  `runtime_library_contracts scopy_` (1, both providers) passed. Copy cases cover
  empty/one-byte/page-crossing/255-byte strings, guard bytes and identical source
  and destination. A caller home at `$E0` saves 3 bytes in each provider's control.
  Full buffer-writing footprints remain unknown; the residence projection keeps
  scratch and numeric buffer bounds and requires existing private-object proof.
  Repeated sites, unknown pointers, numeric collisions and exposed parameters
  have focused checks. Parameterized native wrappers with buffer writes retain
  unknown returning writes until argument substitution is supported.
  Standalone qualification exposed literal machine words at opcode boundaries
  in the physical scanner. Splitting those words into emitted bytes reuses its
  existing relocation-aware reader and retains all physical checks.

- Slice 8: all 10 runtime-contract unit cases passed in the broader MIR6502 run;
  the freshly built `runtime_library_contracts` VM target passed all 3 cases in
  both providers. Memory controls cover counts 0/1/3/255/256/257, page crossings,
  lower overlapping destination, guards and live caller homes. The three memory
  callers share `$E0`, saving 9 bytes in each provider's control. Contract checks
  cover fifth/sixth lanes, zero extent, wrapping ranges, scratch collisions and
  stale Zero/SetBlock fallthrough evidence. Public prelude identity is checked.
  The count projection follows existing fixed-cell equalities for shared
  constant stores. No helper or library instruction body changes.
  The [coverage inventory](../../../MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md) records
  supported contracts and remaining returning dependencies. Broader test failures
  are investigated against the starting revision during slice 9 qualification.

- Slice 9: the combined TN/Huffman fact probe passed both diagnostic tests,
  including independent controls and traced/untraced image equality. TN is
  9,913 bytes, down eight from 9,921; `PopUp.item` gains `$E2/$E3`, bringing
  named-home routines from nine to ten. All three Huffman images are unchanged
  (3,851/3,781/3,851 bytes); all 14 helper sites are supported and `ReadBit`/
  `BuildTree` gain entry certificates. Temporary ZP allocations are unchanged.
  The existing layout fallback still triggers; it is recorded explicitly.
  Final `cargo test --lib mir6502::` produced 1,525 passes, six failures and
  15 ignored cases. All six failures reproduce at `0a291ceb`. The full
  `callee_facts` VM target produced ten passes and one placement-assertion
  failure, also reproduced at that revision. No expectations were relaxed.
  The full `mir6502_call_abi` integration target (11), `cross_call_homes` VM
  target (14), and `runtime_library_contracts` VM target (3) passed. The
  `huff_dec_mir6502 huff_dec_vectors_accept` filter passed three cases with
  370 executions and LF/CRLF loading. The `tn_dispatch` and `tn_checked_arena`
  VM targets each passed two tests; one frozen unchecked-arena control remains
  intentionally ignored. These execute the changed PopUp path, panels,
  allocator/window behavior and both-runtime LF/CRLF controls. Temporary
  compiler hooks and the baseline worktree were removed. Source hashes,
  exact failures, scope and measurements are in the
  [qualification report](../../../benchmarks/6502-runtime-contracts/README.md).
