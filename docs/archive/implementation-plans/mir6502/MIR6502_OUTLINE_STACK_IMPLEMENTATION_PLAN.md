# MIR6502 implementation plan for stack checks in address outlining

Implemented · 25 December 2026 · [Stack audit](../../../benchmarks/6502-outline-stack/README.md)
· [Production qualification](../../../benchmarks/6502-outline-stack/QUALIFICATION.md)
· [Optimization goals](../../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md#repeated-address-calculations)
· [Current machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)

**Let a shared address calculation use two stack bytes that an existing
call already needs on the same path.** First admit parameterless `=*`
commands with a prior call. Then accept a guaranteed call later in the
same block. Keep tail-only paths inline. Commit each numbered slice with
its tests. Both changes use the existing optimized `-Os` switch on
cartridge and standalone.

| TN cartridge at `$2C00` | Shared sites | XEX bytes | Copy buffer | InitPanels cycles |
|---|---:|---:|---:|---:|
| Previous size build | 13 | 9,352 | `$5B5C` | 671,544 |
| After admitting observable commands | 15 | 9,330 | `$5B46` | 671,513 |
| After also admitting later calls | 19 | 9,286 | `$5B1A` | 692,364 |

The production builds reproduced the [XEX hashes](../../../benchmarks/6502-outline-stack/images.csv)
from the [measured trials](../../../benchmarks/6502-outline-stack/timings.csv). The
[qualification report](../../../benchmarks/6502-outline-stack/QUALIFICATION.md)
records the final VM comparisons, stack limits and control builds.
The second change adds four sites because two need both rules. The
combined saving is 66 bytes for about 3.1% more CPU cycles when opening
two 64-file panels. Use the same legality test for every program. No
program names, addresses, cycle thresholds or expected sizes enter the
selector.

## Scope and invariants

* Keep the existing 14-byte scale-two suffix, index producer, register
  and flag results, scratch pair and 15-byte leaf helper. Every indirect
  read and write stays in the caller. Keep the existing inlining, home,
  product and loop policies. Leave the ABI, source programs and IR
  contracts unchanged.
* Prove stack capacity separately from memory visibility. Preserve
  [page-one exclusions](../../../../src/mir6502/parameter_homes.rs#L34) in both
  layouts. Free stack slots are ABI scratch. Reject explicit observers,
  including numeric ranges. Keep the current exclusions for machine
  blocks, barriers, indirect calls and known nonzero stack changes.
* Use the original selected image after placement and product selection.
  Keep one winning recipe, at most one outlining finalization, strict
  linked size reduction and nonincreasing occupied end. No additional
  materialization, speculative placement, alternate group or new user
  option. Leave general postdominance, interprocedural stack budgets,
  new helper bodies and the two tail-only opportunities for separate work.

## 1. Retain the original call and verify it after linking

Start from [the address selector](../../../../src/mir6502/outline.rs). Record a
clean baseline revision, source hashes, toolchain and build settings.
Save listings, XEX files, maps, relocations and trace work counts under
ignored `build/`. Use the [32 cases](../../../benchmarks/6502-outline-stack/images.csv)
with identical inputs across revisions. Preserve the existing admission
rules during this slice.

* Replace the yes/no stack query with a deterministic witness per selected
  site. Record the original call's `MirSite::Op`, target `RoutineId` and proof
  kind alongside the existing routine, block and operation key. Prefer
  a dominating call whenever available. Reuse the routine's reachable
  CFG and dominance analysis. Keep the evidence private to the plan.
* In [physical emission](../../../../src/mir6502/emit.rs#L2378), retain the final
  offset of each relevant direct, non-tail routine call and its typed
  target. Carry this through [LinkedLayout](../../../../src/mir6502/preparation.rs#L95)
  like `scaled_sites`. Limit collection to owners with eligible address
  forms. Use the converged emission, independent of trace settings.
  Avoid a general per-instruction log.
* Check the original operation, target identity, containing block,
  three-byte `JSR`, operand and unique zero-addend word relocation to
  the target's entry in **each** layout. Join emitted entries to routine
  IDs during emission. Addresses may move. A tail `JMP`, a runtime helper,
  a similar byte pattern inside an operand or a newly inserted call
  cannot establish capacity.
* [Ordinary Action calls](../../../../src/mir6502/call_plan.rs#L178) can carry
  `stack_depth_delta = None`. Use the existing balanced-return convention
  for a verified direct call. Its emitted `JSR` establishes the two-byte
  push. A missing delta gives no permission to cross an unknown stack
  operation, an explicit SP clobber or an opaque boundary.
* Recheck the retained witness in `Plan::realized`. Keep the existing
  helper, placement, relocation and late rewrite checks. During a
  [loop layout trial](../../../../src/mir6502/mod.rs#L732), verify the same keys
  in that layout alongside the [permutation checks](../../../../src/mir6502/loop_layout/validation.rs).
  Factor the per-image checks so a rotation can reorder blocks without
  requiring equality to the unrotated program. A failed outline restores
  the original image. A failed rotation retains the accepted outlined
  image, including its selected trace snapshot.

**Exit check.** Reproduce the baseline outputs and trial counts. Corrupt
a call key, target, opcode, relocation, addend and block range separately.
Verify exact rollback for both selectors. Check trace-off, filtered and
truncated runs. Keep `no_stack_witness` as an aggregate and distinguish
owner rejection, missing call and invalid linked evidence in opt-in
[phase traces](../../../MIR6502_PHASE_TRACING.md#optimization-goals).

## 2. Admit parameterless observable commands with a prior call

* Keep ordinary Action and program entries on their current path. For
  [`ActionObservable`](../../../../src/mir6502/ir.rs#L369), require a generated,
  non-program, non-external routine at `CurrentLocation`. Project these
  existing [verified entry facts](../../../../src/nir/ir.rs#L615) by routine ID
  from the NIR already available to `outline::select`. Require a known
  empty, nonvariadic parameter ABI and no parameter slots or captures.
  An empty frame after optimization alone cannot prove arity. Reject
  missing facts, absolute entries, observable program entries and source
  assembly bodies. Ordinary local variables remain legal.
* Permit relocatable references to the entry, including split low/high
  bytes in a callable table. Verify these still resolve to the same
  routine in the selected image. Reject unproved interior entry points
  and references into the affected body that could bypass the witness.
  Preserve signatures, physical entry layout and startup selection.
* Require the original direct call to dominate the site, including
  operation order within one block. A later call alone still fails.

**Exit check.** Exercise a generic callable table with an entry whose
address moves, a branch that bypasses the prior call, and each excluded
entry class. Run the linked dispatcher at two origins on both runtimes.
Expect `Delete` and `Rename` to join the TN group, saving 22 bytes.
`View` and `TagAll` still lack a prior call. Check the winning group
separately from the count of eligible sites across all recipes.

## 3. Admit an unavoidable later call in the same block

* When no prior witness exists, walk to the first call boundary within
  the same reachable block. A reverse pass can reuse the next call for
  several sites. Stop at an exit, another block, an unsupported expansion,
  a stack operation, `SArgsCapture`, a machine block, a barrier or any
  nonqualifying call. Require an original direct routine call that
  [emits a JSR](../../../../src/mir6502/emit.rs#L4289) at the same ABI depth.
  The owner restrictions apply to the caller. An ordinary call to a
  machine implementation such as `Store` still pushes a return address.
* Verify straight-line execution from the end of the candidate suffix
  to that call in the original and selected images. Walk instruction
  boundaries with the [existing decoder](../../../../src/codegen.rs#L436) and
  checked offsets. Start with the operand forms for loads, stores,
  transfers, shifts, index changes and carry arithmetic exercised in
  the [linked audit](../../../benchmarks/6502-outline-stack/paths.py). Use
  opcode and addressing-mode facts. Reject branches, jumps, returns,
  stack access, hidden calls, undecodable bytes and range mismatches.
* Two argument setups can share one witness. In the trial, allow an
  intervening helper call only at another exact planned site with its
  verified fixup and balanced leaf body. Continue to the original call.
  Check each segment once where paths overlap. A failed check rejects
  the whole proposal without another emission.

**Exit check.** Cover two arguments before one call, an observable
command with its first call after the setup, a loop that skips both
setup and call, and negative cases for optional calls, tail calls,
stack changes and accidental opcode matches. Include a corrupted second
helper and a missing original call. Expect two new `Sort` sites plus
`TagAll` and `View`, another 44 bytes. Keep `IsTagged` and `RowMarker`
inline even when their callers have spare stack space.

## 4. Qualify both runtimes and publish the decision

Extend the [VM address tests](../../../../tools/vm-runtime-tests/tests/address_outlining.rs)
and [trace checks](../../../../tests/mir6502_phase_trace.rs). Compare against the
previous size build for incremental savings and against outlining off
for semantics. Reuse the [audit path checks](../../../benchmarks/6502-outline-stack/paths.py)
with production builds. Keep the historical probe and its unrestricted
mode out of the compiler and out of the qualification path.

| Check | Acceptance |
|---|---|
| Stack and ABI | Compare peak depth, live page-one sentinels, final SP, A/X/Y, flags, pointer pair, argument lanes and memory guards. Cover every byte index, page crossings and both word lanes. With caller SP `$03` verify sequential reuse of the last available pair. With SP `$01` verify both tail-only paths preserve `$01FE/$01FF`. |
| TN and TNDBG | On both runtimes measure XEX, buffer start, directory cycles, comparison counts, panel swaps and both copy arenas. Expect 19 and 22 shared sites respectively. Compare to the [paired images](../../../benchmarks/6502-outline-stack/images.csv) and explain any differences. Check sorting, tags, command dispatch, copied data and stack balance. |
| Other programs and goals | Check all 32 cases. The audit found the other 28 size builds byte-identical. Investigate every additional difference. Require unchanged output and work counts for omitted goals, `-O2`, `-O3` and disabled outlining. |
| Layout and work | Verify branch relaxation, loop acceptance and rollback, callable entries and helper fixups. Reassemble LF and CRLF listings at `$2C00` and `$2E00` for TN and TNDBG, and compare with independent compiles. Track materializations, emissions, outlining and rotation trials separately. |

Run focused tests in each slice. Finish with the
[MIR6502 backend qualification](MIR6502_LOOP_LAYOUT_IMPLEMENTATION_PLAN.md#7-qualify-both-runtimes-and-decide-the-default)
in release mode, plus the ignored library MADS and TN workload checks.

```sh
cargo test --release --locked --lib mir6502::outline::tests::outlined_mads -- --ignored
ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
    --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch \
    optimization_goal_directory -- --ignored --nocapture
```

Publish commands, per-slice results, decline reasons and remaining
exclusions alongside the audit. Update the machine contract, optimization
goals design, trace guide and this plan to describe the qualified rules.
If the forward proof cannot be established, retain the independently
qualified prior-call change and report the missed sites.
