# Implementation plan for MIR6502 helper storage

31 December 2026 · Implemented · Private `callee-first` selector · Standalone `-O2`
· [Design](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#runtime-helper-storage)
· [Release gap audit](benchmarks/6502-branch-storage/RELEASE_GAP.md)
· [Runtime contracts](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#one-shared-description)

[Qualification and decision](benchmarks/6502-helper-storage/README.md)
cover all four milestones. Local placement recovers 19 bytes in TN,
78 in full Mr. Robot and 65 in practice. Caller facts recover another
33 bytes in TN. The selector remains private.

**Give the allocator the same helper decision that lowering will use.**
First place a routine's own parameters and locals across arithmetic.
Then let callers use the requirements of a completed callee. Measure the
two gains separately. Keep one lowering per routine.

| Milestone | Slices | Evidence at completion |
|---|---|---|
| 1. Share helper decisions | 1–3 | Planned sites agree with real lowering and binding. Placement and images are unchanged. |
| 2. Place values across arithmetic | 4–6 | The 20 isolated cases recover their live word. Both native controls still avoid helpers. Measure the applications before changing caller facts. |
| 3. Publish requirements to callers | 7–8 | A safe caller placement survives. A conflicting byte blocks it. Measure arithmetic and `SArgs` separately. |
| 4. Qualify the result | 9–10 | Late edits and recovery are safe. Matched standalone runs account for bytes, cycles and compiler work. |

Commit each numbered slice after focused checks. Keep release, `order`,
the ABI, NIR, runtime implementations, ZP pool, spill policy, optimization
goals and public options unchanged. Parameter capture elimination and
[helper specialization](BACKLOG.md#mir6502-sargs-specialization) remain
separate work. Use no new production trials or sample-specific rules.

## Starting point

Use the [qualified images](benchmarks/6502-branch-storage/images.csv)
from release (`a33860a2`, selector unset) and the existing scheduled build
(`646af162`, labelled `candidate`) as references. In this plan **control**
means that scheduled build with both frame and branch placement enabled.
The older CSV column named `control` predates those changes.

| Standalone XEX bytes | Release | Scheduled control | Gap | In routines declined for arithmetic |
|---|---:|---:|---:|---:|
| TN | 9,193 | 9,324 | +131 | +22 |
| Full Mr. Robot | 25,200 | 25,294 | +94 | +78 |
| Mr. Robot practice | 15,690 | 15,769 | +79 | +65 |

The [ledger](benchmarks/6502-branch-storage/gap.csv) includes ordinary
storage. TN also has 14 bytes in `SetWin` and 23 in `PopUp` attributed
to callee entry checks. These figures locate differences. Recovering a
home can change the next allocation, a branch distance or a spill.

## Milestone 1. Share helper decisions

### 1. Establish controls and observe all three admission failures

Build with `ACTIONC_MIR6502_SELECTION=callee-first` at **build time** and
use a separate target directory for the unset selector. Follow the
[standalone setup](benchmarks/6502-branch-storage/README.md#verification-and-reproduction).
Pin the immediate pre-change revision and reproduce the reference hashes.
If another change has landed, measure it separately and use that revision
as the matched control.

Keep the [original probe results](benchmarks/6502-branch-storage/helper-probes.csv)
immutable. Extend the [probe driver](benchmarks/6502-branch-storage/probe_helpers.py)
to compare a new build with the control. Its current assertion requires
the gap to exist. Instead report the initial decision, actual helper,
final `keep` location, procedure bytes and storage bytes for each build.
Check traced output against ordinary CLI output and confirm scheduled
visits with zero recovery. Use the standard optimized configuration.
[Changing pass switches](../src/mir6502/parameter_homes/initial.rs#L14-L35)
can bypass the scheduled path.

**Check** five multiply or shift cases rejected before expansion, eight
division or remainder cases rejected for effects, and seven explicit
wide helpers awaiting binding. Each loses four instruction bytes and
two storage bytes. The two native controls have no size gap. Include
`w/8`, whose first rejection disappears after constant reduction.

### 2. Share selection and storage requirements at each site

Factor a read-only decision out of [typed helper selection](../src/mir6502/materialize/runtime.rs#L71-L140)
and [binary expansion](../src/mir6502/materialize/runtime.rs#L460-L483).
Tell placement whether the site uses native instructions, needs a
specific helper or remains undecided. An existing `MirOp::RuntimeHelper`
already supplies its identity. Check its fields against the same
[signatures](../src/mir6502/runtime_contracts/signatures.rs) used by
[resolved invocations](../src/mir6502/runtime_contracts/invocation.rs#L100-L140).

Keep the decision local to the scheduled compilation. Identify a site
by routine, block and the retained operation or pair. Track typed
operands, widths, variant, factor and results. Operation indices refer
only to their original body. Match through a rewrite by its producer
and operands or decline the early decision if ambiguous.

Preserve [constant reductions](../src/mir6502/materialize.rs#L1567-L1580),
[adjacent fusion](../src/mir6502/materialize/runtime.rs#L197-L307) and
the [per-routine helper order](../src/mir6502/materialize/procedure.rs#L15-L36).
A helper already requested can change the cost of a narrow division.
Use that same sequence when deciding. Never price from the final linked
set. Share the decision with lowering and leave staging and instruction
generation there. Avoid a second prefix pass or a second expanded body.

**Check** a native shift, a helper shift, a reduced multiply, two calls
in one block, a fused pair and a nonfusible pair. Change the operand
width, carry use, factor and earlier helper requests independently.
With placement unchanged, require identical helper choices, diagnostics
and bytes.

### 3. Check planned requirements against resolved calls

For the scheduled path only, derive provisional requirements for a
compiler-owned standalone default. Check the target policy, any existing
declaration and its ABI. Decline overrides, malformed or duplicate
declarations, unknown implementations and unsupported sites. Preserve
the [current binding requirement](../src/mir6502/runtime_contracts.rs#L175-L194)
for all resolved queries.

Separate setup writes, required inputs, possible observations, guaranteed
results and normal-return clobbers. Record the assumptions used for a
placement in the [scheduled assignment](../src/mir6502/parameter_homes/initial/ordered.rs#L7-L62).
Compare actual staging and calls during lowering. After
[helper resolution](../src/mir6502/runtime.rs#L145-L166), check the
selected implementation and invocation independently beside the
[existing capture check](../src/mir6502/parameter_homes/initial.rs#L204-L217).
Do this before spill promotion. Keep the final physical check independent
of these predictions.

**Check** missing, duplicated, reordered or replaced calls, a changed setup
byte, stale binding, missing result lane and additional clobber. Inject
mismatches in tests with recovery disabled. No new placement is enabled
until these checks work.

## Milestone 2. Place values across arithmetic

### 4. Enable multiplication and shifts

Feed the same decision to [request collection](../src/mir6502/parameter_homes/inventory.rs#L93-L127)
and [candidate discovery](../src/mir6502/parameter_homes/cross_call.rs#L126-L163).
Replace the scheduled dependency on an already expanded comparison body
in [arithmetic planning](../src/mir6502/materialize/arithmetic_homes.rs).
Keep the release path intact. Represent each planned call in the
existing lifetime calculation, including operations that have no
explicit call yet. Reserve fixed setup bytes even if an operand dies
at the call. For live values, exclude the helper's return writes and
protect result lanes until consumed. Preserve ordinary ownership,
alias, address exposure and pool checks.

**Check** the five probes and the two native controls. Cover A/X byte
operands, word staging at `$84–$85`, shift counts at `$84`, a zero count
and a real scratch collision. Check the shift/add factor when selected.
Measure `Window`, `ROOM.IndexMarkers` and the mixed multiply and shift
sequence in `ARTWORK.PrepareSparks` first. Confirm at least one useful
application placement and explain any remaining blockers before
extending coverage.

### 5. Enable division, remainder and fused results

Use the planned call at the [admission check](../src/mir6502/parameter_homes/admission.rs#L95-L115).
Preserve the [general effects of division](../src/mir6502/analysis/effects.rs#L570-L593).
Only the successful continuation can use the bounded return writes.
Keep error-handler observations, the zero check and the non-returning
fault path even when the arithmetic result is dead.

**Check** all eight probes, byte-result extension and changed helper
costs. Add focused signed and unsigned `DivMod` cases with the quotient
and remainder independently live. Verify the extra result starting at
`$86`. Retain two calls when a load, store or changed operand prevents
fusion. In the VM check normal results, signed boundaries, prior visible
stores and division by zero with no continuation.

### 6. Enable explicit 32-bit helpers and measure local placement

Use the same provisional contract for an explicit helper before its
binding exists. Validate all staged bytes at `$82–$85` and `$C0–$C3`
and both result words at `$C4–$C7`. Keep full error effects for wide
division. Reject partial inputs, malformed results and unsupported
targets. Reuse the [existing collision cases](../src/mir6502/parameter_homes/admission/helper_tests.rs)
with standalone scheduled coverage.

**Check** all seven wide probes and VM cases for high lanes, overlapping
operands, live results, zero divisors and stack balance. Run all 22
probes together. Require the 20 live words in ZP, the same helper
choices and no unexplained code or data differences. Pin this revision
for the local placement comparison. Record all three applications
before enabling new caller facts.

## Milestone 3. Publish requirements to callers

### 7. Compose arithmetic facts after lowering each callee

At [publication](../src/mir6502/selection/interface/compiled.rs), use
the actual lowered sites matched to the planned requirements. Include
routines without homes of their own. Supply the same conditional facts
to [entry composition](../src/mir6502/analysis/known_callees/entry_inputs/acyclic.rs),
the normal-return write scan and the [caller checks](../src/mir6502/parameter_homes/calls.rs).
Keep inputs, bytes observed during execution and changed bytes separate.
Propagate existing scratch reservations through descendants. Keep
unknown calls, incomplete cycles, public library boundaries and
unreviewed assembly conservative.

**Check** a direct caller, two siblings and a nested call. A real setup
or descendant clobber must still block a live byte. Recompute consumed
facts from resolved bodies in tests. Follow `SetWin` through its eighth
call to `DrawWinFrame`. Record the next conflict if one appears. Measure
this change before enabling caller facts for wide captures.

### 8. Publish the installed SArgs frame

Use the [bound capture](../src/mir6502/parameter_homes/initial/capture.rs)
and actual prologue to check the first parameter, input order, destination
bytes and copy scratch. Admit only the canonical default with a complete
mapping. Keep [post-binding validation](../src/mir6502/runtime_contracts.rs#L243-L260)
and recheck any late specialization. A frame plan alone grants no caller
permission.

**Check** live and dead values across a five-byte capture, an unused
lane, overlapping scratch, a changed destination and a missing entry.
Keep the standalone reverse-copy assertions. Inspect `PopUp` at its
sixth call to `Range`, including the backward branch. Report subsequent
conflicts and whether the generic copy stayed in use. Leave the
[Getchar audit](BACKLOG.md#mir6502-tn-assembly-audit-for-sargs-specialization)
separate.

## Milestone 4. Qualify the result

### 9. Exercise late edits and recovery

Use the [existing late and final checks](../src/mir6502/parameter_homes/initial.rs#L94-L180).
Permit an optional edit only if actual inputs, results, scratch and
live caller bytes still satisfy the installed bindings. Test an
equivalent replacement and a conflicting one. Reject a bad optional
edit locally. A mandatory mismatch must discard the scheduled candidate
and recover once through the existing path. Verify clean output and
diagnostics after injected failure. Never retry for profitability.

**Check** fresh lowering at identical bindings, full and truncated
traces, a changed provider, a new descendant write and a high origin.
Compare untraced output and work counts. Require zero recovery on
ordinary qualification runs.

### 10. Compare matched builds and publish the decision

Use release, scheduled control, local placement, arithmetic caller and
combined revisions. Adapt the [qualification driver](benchmarks/6502-branch-storage/qualify_storage.py)
in a new results directory. Preserve the existing baselines.

- **Output.** Compare typed input, pool, actual helpers, installed homes,
  diagnostics, procedure ranges, storage and complete XEX files. Explain
  changes in both directions. Check the unset selector against release
  and verify unchanged standalone `-O3` and `-Os` images.
- **Execution.** Run the [three standalone workloads](benchmarks/6502-branch-storage/vm.csv).
  Check state, stack, screen and cycles. Track TN copies and panel setup,
  full-game play and draw, and the [four-enemy practice profile](benchmarks/6502-branch-storage/practice.csv).
  Preserve the 36,608-cycle `TakeItem` result or explain any difference.
- **Work.** Require one shared ZP scan, one binding and lowering per
  routine, one materialization, one layout solve, one encoding and no
  early linked trials, binding replays or recovery. Report decision
  counts, unresolved sites, analysis visits and late relinks alongside
  the [control counters](benchmarks/6502-branch-storage/work.csv).
- **Time.** Use six warmed, alternating pairs per comparison with the
  [same CLI and assets](benchmarks/6502-branch-storage/README.md#host-time).
  Keep traces, replay and VM runs outside timing. Report median changes
  against both control and release.

Retain only changes with verified behavior and useful placements.
Report residual losses and any speed or size trade-offs. Keep the
selector private. Changing the default requires a separate decision.

## Focused checks by slice

Use standalone-only tests throughout. Add isolated standalone variants
when an existing test runs multiple runtimes. Verify LF and CRLF through
any changed newline-sensitive fixture path.

| Slices | Checks |
|---|---|
| 1–3 | New selection and binding tests, [arithmetic planning](../src/mir6502/materialize/arithmetic_homes.rs), [fixed inputs](../src/mir6502/selection/fixed/workload.rs#L540-L550), matched probes |
| 4–6 | Scheduled placement and collision tests, standalone cases in [modern arithmetic](../tools/vm-runtime-tests/tests/modern_arithmetic.rs), [integer shifts](../tools/vm-runtime-tests/tests/integer_shifts.rs) and [wide integers](../tools/vm-runtime-tests/tests/wide_integers.rs) |
| 7–8 | [Caller tests](../src/mir6502/parameter_homes/initial/study/branches.rs), [cross-call homes](../tools/vm-runtime-tests/tests/cross_call_homes.rs), [pointer homes](../tools/vm-runtime-tests/tests/parameter_pointer_homes.rs) |
| 9–10 | `standalone_callee_first_` library tests, then the ignored `standalone_callee_first_fixed_workloads` and `standalone_callee_first_compare_placements` with game assets prepared, plus the matched qualification above |
