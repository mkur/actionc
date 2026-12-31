# Implementation plan for MIR6502 storage before zero-page allocation

31 December 2026 · Slices 1–9 complete · Modern Atari 6502 · Standalone `-O2`
· [Combined results](#combined-results)
· [Design](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md)
· [Callee-first implementation](MIR6502_CALLEE_FIRST_COMPILATION_IMPLEMENTATION_PLAN.md#outcome-of-slice-12)
· [Baseline measurements](benchmarks/6502-callee-first/README.md#standalone-qualification)

**Recover useful zero-page placements without repeating lowering.**
Start with the destination of a generic `SArgs` copy. Measure the result
before letting branch conditions influence caller placement. Keep both
changes private to the existing `callee-first` path.

| Milestone | Slices | Evidence at completion |
|---|---|---|
| 1. Plan and verify wide frames | 1–3 | The plan agrees with the resolved entry, and a mismatch invalidates the placement. |
| 2. Place wide frames | 4–5 | The standalone reverse copy passes its placement check. TN shows the effect of capture planning alone. |
| 3. Account for branch conditions | 6–8 | Eligible comparisons publish precise writes. Fresh lowering and real clobber tests check the resulting homes. |
| 4. Qualify both changes | 9 | Matched images, VM results and compilation costs isolate each change's effect. |

Commit each numbered slice after its focused checks. Leave release,
`order`, the ABI, runtime implementations, public options and NIR
unchanged. Keep allocation order, spill policy, inline decisions and
the helper selection policy fixed while measuring the two changes. No
sample-specific decisions or additional production trials.

## Milestone 1. Plan and verify wide frames

### 1. Establish controls and reproduce the rejected frames

Use `a33860a2` as the compiler baseline. Build release with the selector
unset and the experimental control with
`ACTIONC_MIR6502_SELECTION=callee-first` set **at build time**. Use
separate target directories. Check the [reference hashes](benchmarks/6502-callee-first/images.csv)
with the same sources, module paths, origins and toolchain.

Extend the [placement study](../src/mir6502/parameter_homes/initial/study.rs)
to follow a frame through request collection, admission, binding and
final verification. Record the first rejection, parameter IDs and
offsets, selected destination and eventual capture form. Use test-only
observations and compare outputs with observation disabled.

Reproduce the two five-byte cases. In [TN's `Range`](../samples/tn/modern/LIB.ACT#L779-L796)
confirm the generic helper in both builds and the change from a ZP
destination to ordinary storage. In [`CopyBytes`](../tools/vm-runtime-tests/tests/parameter_pointer_homes.rs#L457-L487)
distinguish the existing placement failure from the passing execution
check. Add a reduced mixed pointer and byte entry. Keep the original
placement assertion intact.

**Check the active path.** [Eligibility](../src/mir6502/parameter_homes/initial.rs#L14-L35)
requires the standard optimized configuration. Disabling specialization
or inlining can bypass the experiment. Inspect the resolved generic
entry before late selection and record the actual final form separately.
Require scheduled visits and zero recovery in the experimental run.

### 2. Share the capture decision with prologue generation

Factor the read-only choice of no capture, direct stores or wide
capture out of [prologue construction](../src/mir6502/materialize/abi.rs#L55-L90).
For a wide entry, derive the first parameter, byte count and ordered
input-to-destination mapping from the [typed ABI](../src/mir6502/abi.rs#L67-L111).
Use parameter IDs and offsets until the allocator chooses addresses.
Reuse [canonical capture checks](../src/mir6502/runtime_contracts.rs#L196-L284)
and the generic helper's scratch description. Keep current-binding
validation in the resolved query.

Allow planning only for the [compiler-generated default](../src/mir6502/runtime.rs#L263-L266).
Cover an ordinary request before its declaration exists and a canonical
deferred request. Decline overrides, malformed declarations, unsupported
slots and inconsistent widths. Preserve all existing prologue choices,
including entries that skip capture. Leave placement unchanged.

**Check** four direct bytes, five mixed bytes, an unused parameter and
the 16-byte pool limit. Verify A, X, Y, `$A3` onward, low/high
order and scratch at `$82–$85` and `$A0–$A2`. A 17-byte entry still
needs a valid capture even though its frame cannot fit in the ZP pool.
Compare the generated prologues and control images with slice 1.

### 3. Check a planned frame against the actual entry

Use the [scheduled assignment](../src/mir6502/parameter_homes/initial/ordered.rs)
to retain the required mapping for each affected routine. Resolve its
destinations through the selected frame. Generate the entry once.
Keep the [one-capture check](../src/mir6502/verify.rs#L514-L521).
After helper resolution and before optional specialization, independently
read the actual `sargs_capture` summary. Check the first parameter, count,
every incoming and destination byte, canonical effects and scratch.
If the [late selector](../src/mir6502/mod.rs#L442-L448) replaces the
helper, validate the chosen form against the same installed frame and
retain the generic form when the replacement fails its own checks.
Keep the [residence checks](../src/mir6502/parameter_homes/lifetimes.rs#L40-L54)
and the final physical check independent of the plan.

**Check** a valid test binding, then corrupt its count, layout, helper
binding or scratch. Reject each mismatch with recovery disabled. Verify
that a missing or duplicate entry fails. A planned frame supplies no
new preservation guarantee to a caller while resolution is pending.

## Milestone 2. Place wide frames

### 4. Admit and allocate a complete generic capture

Pass the same decision to [request collection](../src/mir6502/parameter_homes/inventory.rs#L93-L111)
and [candidate admission](../src/mir6502/parameter_homes/cross_call.rs#L139-L149).
Limit the new evidence to the [capture extent check](../src/mir6502/parameter_homes/admission.rs#L55-L72)
on the scheduled path. Preserve the resolved-entry requirement elsewhere.

Use the [existing contiguous allocator](../src/mir6502/parameter_homes/zero_page.rs#L146-L178)
for five through sixteen bytes in `$E0–$EF`. Protect all input and
scratch bytes from conflicting locals. Include unused parameters in the
copy and apply the existing exposure, reservation and per-call lifetime
checks. If no complete run fits, leave all parameters in ordinary
storage and consider eligible locals independently. Keep [outgoing
staging](../src/mir6502/parameter_homes/cross_call.rs#L284-L293) and
[unresolved callees](../src/mir6502/parameter_homes/calls.rs#L461-L486)
conservative.

**Check** an exact fit, a 17-byte frame, a fragmented pool, an exposed parameter,
a nested call clobber and a scratch collision. Add standalone cases
using the [frame boundary examples](../tests/mir6502_parameter_homes.rs#L359-L395)
and [descriptor checks](../tools/vm-runtime-tests/tests/cross_call_homes.rs#L407-L447).
Exercise both a safe placement and a forced ordinary frame. Check
argument values, stack balance, guard bytes and the return past the
descriptor. Run both standalone reverse-copy tests with the private
build, including overlap, empty input, write order and returned pointers.

### 5. Measure capture planning alone

Pin the slice 4 compiler as the capture-only build. Run the three
applications with unchanged structural decisions. Check every changed
frame against [fresh lowering at identical bindings](../src/mir6502/parameter_homes/initial.rs#L229-L250).
Include practice via [the three application inputs](../src/mir6502/selection/fixed/workload.rs#L294-L326).
Inspect `Range` with the generic helper in both listings. Count the
pointer copies, absolute accesses and long branches. Record the
procedure size and complete XEX separately. If the helper form differs,
isolate capture placement before crediting savings to it.

**Milestone decision.** Require the unchanged `CopyBytes.src` assertion
to pass. Look for an installed frame with measurable benefit in TN.
Measure how much of the [44-byte difference](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#why-the-callee-grows)
remains. If placement still fails, report the next blocking call,
reservation or check. Resolve defects in this slice before combining
the changes. Keep any unrelated blocker visible and assess branch
conditions independently.

### Capture placement results

The [capture-only measurements](benchmarks/6502-sargs-placement/README.md)
compare `55ed70d6` with both selectors at `a33860a2`. The original
`CopyBytes.src` check passes. TN's `Range` returns to 122 bytes and its
five-byte frame moves to `$EA–$EE`. Practice recovers a frame and four
locals in `ARTWORK.Letter`. Full Mr. Robot has the same image as the
callee-first control. All three agree with fresh lowering at the
installed bindings, with one scheduled visit per retained routine
and no recovery in the measured builds.

This measurement isolates placement before the branch change. The
release selector and helper specialization policy are unchanged.

## Milestone 3. Account for branch conditions

### 6. Identify eligible pairs without changing instructions

Extract a read-only decision from the [current selector](../src/mir6502/materialize/temps.rs#L1365-L1505).
Return the flag test and the [existing operand adjustment](../src/mir6502/materialize/compare_branch.rs#L4802-L4828).
Keep conversion at its current point after structural cleanup.
For early analysis, require enabled fusion and a final unsigned byte
comparison of A with [a constant or a direct byte](MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#when-a-result-can-stay-in-flags).
Require one definition and one use of the temporary, with the branch
immediately following its producer as the sole consumer.

Reuse [routine-wide use and definition information](../src/mir6502/analysis/use_def.rs#L90-L150)
at most once per candidate routine. Check all lanes and successor uses.
Separately account for physical reads of the projected spill after
materialization. Decline ambiguous identities. Scope the answer to
that body and discard it before rewriting.

**Check** equality and carry tests, direct memory reads, `k + 1` at
254 and 255, disabled fusion, a second definition or use, a spill read,
an intervening instruction and unsupported signed, word and indirect
forms. Count eligible pairs in the study without consuming the answer.
Require unchanged MIR and images relative to the entering build.

### 7. Refine scheduled normal-return writes

At [scheduled publication](../src/mir6502/analysis/known_callees.rs#L387-L410),
pass the decision only into the [normal-return write scan](../src/mir6502/analysis/known_callees.rs#L1084-L1194).
For an eligible pair, use the writes of the equivalent flags form.
Keep operand effects, physical stores, scratch, helper effects and
child calls. Continue to the next blocker. Retain the [generic unknown
rule](../src/mir6502/analysis/known_callees.rs#L1237-L1251) for other
definitions. Leave entry, read, register, flag and stack analyses alone.
Feed the result into the exit summary read by [caller placement](../src/mir6502/parameter_homes/calls.rs#L54-L64).

**Check** precise writes through a nested caller and a shared callee,
including a later unknown write. In tests only, copy the publication
input, lower the eligible pairs with the ordinary selector and recompute
writes without the refinement. Compare scheduled writes against that
reference, including transitive effects. Preserve [fresh comparisons](../src/mir6502/selection/interface/compiled.rs)
against the original body for the other facts. Keep the production
path free of extra lowering and whole-program solves.

### 8. Verify the placement that used the answer

Extend the [caller study](../src/mir6502/parameter_homes/initial/study.rs)
with a value live across a branch-only callee. Demonstrate a recovered
byte, then introduce a real write in the callee, in a descendant and
in argument setup. Verify that each conflict prevents sharing. Force
a result store after planning and check the affected live byte using
the actual lowered body.

Exercise [late edit rejection](../src/mir6502/parameter_homes/initial.rs#L138-L175)
and [clean recovery](../src/mir6502/mod.rs#L633-L648) separately.
An optional incompatible rewrite must leave the accepted body intact.
A mandatory mismatch discards candidate state and allows the existing
single recovery. Never retry for profitability.

**Milestone decision.** Run [fixed replay](../src/mir6502/selection/fixed/workload.rs#L472-L519)
with recovery disabled, including `PLAY.Contact` and `ARTWORK.Player`.
Require identical instructions, diagnostics and artifacts for identical
bindings with tracing disabled, enabled and truncated. Investigate any
difference before crediting a size or cycle gain.

## Milestone 4. Qualify both changes

### 9. Publish the matched standalone results

Adapt the [qualification driver](benchmarks/6502-callee-first/qualify_callees.py)
in a new results directory with explicit compiler revisions. Preserve
the historical results. Remove the allowance for a failed reverse-copy
placement from the new candidates. Compare release, original
`callee-first`, capture planning alone and both changes together.
Repeat the default build from the final sources to check that release
is unchanged. Record revisions, flags, toolchain, inputs and commands.

| Standalone `-O2` reference | TN at `$2C00` | Full Mr. Robot at `$3000` | Practice at `$3000` |
|---|---:|---:|---:|
| XEX bytes, release → callee-first | 9,193 → 9,393 | 25,200 → 25,351 | 15,690 → 15,876 |
| Callee-first queries with unknown return writes | 30 | 26 | 27 |
| [CLI median in ms](benchmarks/6502-callee-first/pairs.csv), release → callee-first | 660.0 → 575.3 | 1,483.5 → 1,000.8 | 1,323.4 → 906.7 |

- **Placement and output.** Compare typed inputs, call sites and the pool
  before placement across the scheduled builds. Distinguish the [83
  queries](benchmarks/6502-callee-first/blockers.csv), eligible
  producers, newly exposed blockers and final homes. Explain changed
  [procedure sizes](benchmarks/6502-callee-first/ranges.csv), storage
  outside procedures and linked bytes. Check unaffected `-Os` and `-O3`
  images against release.
- **Execution.** Run the [standalone loader cases](benchmarks/6502-callee-first/vm.csv)
  for TN, full game and practice. Check state, stack, pixels and cycle
  budgets. Inspect both `Covered` and `Change` for `TakeItem`. Compare its
  [four-enemy cost](benchmarks/6502-callee-first/practice.csv) over 64
  ticks with 45,312 cycles in the experiment and 36,608 in release.
- **Work and time.** Require one shared scan, one binding and lowering
  per retained routine, one layout solve, one encoding and no recovery
  or early linked trials on the scheduled workloads. Report summary
  visits and late relinks. Follow the [paired timing method](benchmarks/6502-callee-first/README.md#host-cost)
  with six alternating, warmed release-build pairs per comparison.
  Keep traces, replay and allocation measurements outside timed runs.

State which change recovered each useful placement, what it cost, and
which losses remain. Keep the selector private. A default change and
the [specialization backlog](BACKLOG.md#mir6502-sargs-specialization)
are separate decisions.

## Combined results

The [standalone qualification](benchmarks/6502-branch-storage/README.md)
compares both changes with the previous three builds. On the original
scheduled inputs, 82 of 83 queries reached eligible first blockers.
The [write scan](../src/mir6502/analysis/known_callees.rs#L1159-L1170)
continues past those comparisons. Five queries still have unknown writes.

The branch change alone saved 20 bytes in TN and 57 in each game.
The full change saved 69, 57 and 107 bytes respectively in TN, full
Mr. Robot and practice. `TakeItem` returned to 217 bytes and 36,608
cycles over 64 practice ticks with four enemies. All three applications
passed [fresh lowering](../src/mir6502/selection/fixed/workload.rs#L472-L519)
and the [comparison of installed homes](../src/mir6502/parameter_homes/initial/study.rs#L600-L644).

The [caller tests](../src/mir6502/parameter_homes/initial/study/branches.rs)
cover real conflicts, rejection of an optional edit and clean recovery.
The final placement check also tests the extent of the encoded image.
Moving the last inline object can otherwise hide an overflow at a high
origin. All measured scheduled builds used one lowering per routine and
zero recoveries. The default build reproduced all release images.

Keep the selector private. The linked images still exceed release by
131, 94 and 79 bytes. Caller preservation across unresolved `SArgs` and
the [TN assembly audit](BACKLOG.md#mir6502-tn-assembly-audit-for-sargs-specialization)
remain separate follow-ups.

## Focused test selection

Use standalone-only filters for this work. Add standalone variants
where an existing example exercises multiple runtimes or a different
preset. Verify LF and CRLF inputs through any changed newline-sensitive
fixture path.

| Slices | Starting checks |
|---|---|
| 1–3 | New standalone capture planning and mismatch cases, [entry contracts](../src/mir6502/runtime_contracts.rs), [override cases](../tests/actionc_cli.rs#L1442-L1516) |
| 4–5 | `parameter_pointer_homes` filtered to `standalone`, standalone capture and live-call cases in [`cross_call_homes`](../tools/vm-runtime-tests/tests/cross_call_homes.rs), `standalone_callee_first_fixed_inputs` |
| 6–8 | New branch decision and write cases, `standalone_callee_first_` library tests, then the ignored `standalone_callee_first_fixed_workloads` and `standalone_callee_first_compare_placements` with game assets prepared |
| 9 | Matched CLI and VM runs above, retaining the existing placement and execution assertions |
