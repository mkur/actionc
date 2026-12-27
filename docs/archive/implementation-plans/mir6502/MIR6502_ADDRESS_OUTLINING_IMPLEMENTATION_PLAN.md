# MIR6502 implementation plan for multiple address helpers

Implemented · 25 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Design](../../../MIR6502_ADDRESS_OUTLINING_DESIGN.md)
· [Pointer copy audit](../../../benchmarks/6502-outline-pair/README.md)
· [Production qualification](../../../benchmarks/6502-address-outlining/README.md)
· [Previous qualification](../../../benchmarks/6502-outline-stack/QUALIFICATION.md)

**Select all profitable, disjoint groups in one linked trial.**
The first two slices preserved output and work counts. Multiple indexed
helpers and four-operation pointer copies then saved 68 bytes in TN and
155 in TNDBG over the previous size build. The [measured cost](../../../benchmarks/6502-address-outlining/timings.csv)
for opening two 64-file directories in TN cartridge rose by 4.25%.

| Slice | Commit | Result |
|---|---|---|
| 1 | `dd1d6a97` | Separate typed sites, bodies and layout extents |
| 2 | `07af6f32` | Verify each helper binding and rollback |
| 3 | `76cc790b` | Enable all profitable indexed groups |
| 4 | `c5aecf29` | Add four-operation global pointer copies |
| 5 | `c9f84d23` | Exercise both runtimes, traces and MADS |
| 6 | [Qualification](../../../benchmarks/6502-address-outlining/README.md) | Compare production builds and publish the decision |

## Measured checkpoints

Clean release builds from `a363458e` and the slice commits reproduced the
[audit trials](../../../benchmarks/6502-outline-pair/timings.csv) at `$2C00`.
The last column counts static replacement sites.

| Image | Control | After slice 3 | After slice 4 | Final helpers / sites |
|---|---:|---:|---:|---:|
| TN cartridge | 9,286 | 9,279 | 9,218 | 4 / 33 |
| TN standalone | 9,300 | 9,293 | 9,232 | 4 / 33 |
| TNDBG cartridge | 12,219 | 12,139 | 12,064 | 5 / 46 |
| TNDBG standalone | 12,233 | 12,153 | 12,078 | 5 / 46 |

Use the previous compiler to measure incremental gains. Use outlining
disabled to check execution. Inside the compiler the only comparison is
against the image entering [outlining](../../../../src/mir6502/mod.rs#L733) after
placement and product selection, before loop layout. Preserve the existing
optimized `-Os`, peephole and address-outlining gates. Keep MIR, the ABI,
other optimization goals, other backends and source programs unchanged.
All sample names, counts and sizes above are qualification data only.

## 1. Represent sites and bodies separately

* In [outline.rs](../../../../src/mir6502/outline.rs), give a recipe a pattern kind,
  global `SymbolId` and scratch pair base. Introduce a block-local recognizer
  at an operation index. Initially return only the existing scale-two form.
  Use it for `Proof::retain`, call recording, [stack analysis](../../../../src/mir6502/outline/stack.rs),
  discovery and emission replay. Preserve counts for unsupported indexed forms.
* Give `Plan` an ordered body list and a map from routine ID, block ID and
  first operation index to operation count, body index and original call
  witness. Keep the current winner and tie order. Record the full emitted
  extent and the replaced portion separately in [LinkedLayout](../../../../src/mir6502/preparation.rs#L95).
  Rebuild byte offsets for each converged layout independently of tracing.
* Keep one reachability, dominance and following-call analysis per relevant
  routine. Preserve the existing [entry checks](../../../../src/mir6502/outline/entry.rs),
  stack exclusions and original direct non-tail call requirements.

**Exit check.** Run the [outline tests](../../../../src/mir6502/outline/tests.rs)
and [phase trace tests](../../../../tests/mir6502_phase_trace.rs). Cover an empty
plan, singleton groups, tied groups and a zero-byte index producer. Match
control XEX files, listings, selected groups and work counts across the
[32 cases](../../../benchmarks/6502-outline-pair/images.csv).

## 2. Emit and verify several indexed bodies under test

* Keep production discovery at one winner. Construct two-body plans in
  tests using the same builder and finalization path. In [emission](../../../../src/mir6502/emit.rs#L2373)
  replace the single call flag with a per-site destination. Recheck each
  site, preserve its producer and append each 15-byte leaf once in plan
  order during every relaxation pass and final writing.
* Preserve `ACTIONC.OUTLINE.Scale2` for the first indexed body regardless
  of overall rank. Generate deterministic private labels. Reject conflicts
  under linker and MADS naming rules with user, runtime or generated names.
  Keep the closed final block requirement and give helpers no ABI signatures.
* In `Plan::realized` and `check_image`, split off the full helper region
  using checked lengths and addresses. Check the original routine prefix,
  site inventory, producer bytes, body order, ranges, exact bytes, both
  relocations and each `RTS`. Build a map from each planned `JSR` operand
  to its expected destination. Check bytes and require exactly one unbiased
  `Word16` fixup per binding. Reject extra or interior entries. Preserve
  the existing checks for biased indexed references to deferred data.
* Only after verifying every binding allow a sibling helper on the path
  to a later call. Recheck the retained original call, target and fixup.
  Reuse decoded suffixes only within one layout, block and original call.
  Repeat binding and witness checks after [loop rotation](../../../../src/mir6502/loop_layout.rs#L303).

**Exit check.** Exercise two groups sharing one later call. Swap both
operands and their matching relocations so each still reaches a valid
but wrong leaf. Also corrupt a body, a fixup, a label and an original
call independently. A failed trial must retain the exact incoming image
and selected trace snapshot. A failed rotation must retain the accepted
two-helper image and its snapshot. Compare the production control again.

## 3. Select all profitable indexed groups

* Filter out unproved sites before pricing. Reject conflicting operation
  spans or replaced byte ranges, duplicate records and overflow. Keep
  groups with positive checked savings of `11n − 15` bytes. Sort by
  decreasing saving, then pattern kind, global ID and pair base. Sort
  sites by their stable keys. Freeze this plan once.
* Skip empty plans. Otherwise run one combined finalization. Replay
  placement, product, late rewrite and cleanup proofs, including callable
  entries, startup and the permitted uniform slide of deferred storage.
  Require a strictly smaller linked image and known, nonincreasing occupied
  end. On any failure keep the control without retrying a subset, changing
  placement or materializing MIR again.
* Extend [discovery tracing](../../../MIR6502_PHASE_TRACING.md#optimization-goals)
  with selected group count and ordered per-group kind, sites and estimate.
  Report total eligible, selected and later-call sites, summed estimate
  and a single linked decision with actual delta or rejection reason.
  Keep `outline_trials` equal to the number of attempted finalizations.

**Exit check.** Test shuffled discovery order, ties, a group that loses
its second site, overlapping records, branch relaxation, no net saving,
unknown or growing occupied end and one bad group among good ones.
Compare the audit's `scale` rows on both runtimes. Expect two indexed
helpers in TN and three in TNDBG, saving 7 and 80 bytes respectively in
one trial. Resolve discrepancies before introducing another pattern.

## 4. Add exact four-operation pointer copies

* Extend the shared recognizer to match four consecutive typed operations
  in one reachable block. Load global byte 0 into A, store A to fixed
  zero-page slot `p`, load byte 1 of the same global into A and store A
  to `p + 1`. Accept only ordinary relocatable storage and `p` equal to
  `$AC` or `$AE`. Ensure proof retention and direct-call recording also
  work in programs with no indexed sites.
* Verify the ten bytes of the two absolute loads and two zero-page stores
  in order. Require exactly two nonoverlapping, unbiased `Word16` fixups
  at offsets 1 and 6 for the two global lanes. Keep offsets 3 and 8 for
  the indexed form. Reject interior entries and any other overlapping
  fixup. Apply the same checks to the copy body followed by `RTS`.
* Price copies at `7n − 11`. Check dominance at the first operation.
  For a later witness start straight-line decoding after the fourth
  operation in the control and after the replacement call in each trial.
  Only the original qualifying call establishes stack capacity.
* Recheck and consume the four operations exactly once. Leave the following
  index setup and indirect accesses in the caller. Keep the [tracked
  emitter's call handling](../../../../src/codegen/tracked_emitter.rs#L191). Clear
  stale address state. Attribute the three-byte call to the first
  [emitted range](../../../../src/mir6502/trace.rs#L231) and give the other three
  operations empty ranges at its end. Preserve all original operation
  indices, the next operation and the terminator event.

**Exit check.** Test copy-only and mixed programs, both pair bases,
adjacent sites, different globals at equal addresses, a copy ranked
ahead of the first indexed group and a shared later call across kinds.
Reject volatile, numeric, local, parameter and spill operands, mixed or
reversed lanes, wrong registers, split blocks, intervening operations
and stale spans. Compare with the `all` rows. Expect another 61 bytes
in TN and 75 in TNDBG. Account for the one-byte loss of Y knowledge in
`FormatDirectoryRow` when reconciling estimates with linked savings.

## 5. Exercise the generated calls and replay paths

Extend the [VM tests](../../../../tools/vm-runtime-tests/tests/address_outlining.rs)
on both runtimes. Execute every helper in a mixed program. The audited TN
directory workload stubs UI routines and misses the extra indexed helpers.

| Check | Evidence |
|---|---|
| Copy return | Vary the high byte through all 256 values. Compare A, N and Z with the high byte, preserve X, Y and the other flags, and check both scratch lanes and adjacent guards. |
| Indexed and mixed calls | Compare outlining on and off across all byte indices, page crossings and both word lanes. Check indirect reads and writes, argument bytes, command entry tables and memory guards. |
| Stack | With caller SP `$03`, share the last free pair sequentially across groups and the original call. With SP `$01`, keep tail-only paths inline. Check live page-one sentinels, peak depth and final SP. Reject explicit stack observers, optional calls and barriers. |
| Layout and traces | Force branch relaxation, accepted rotation and both rollback paths. Compare selected bytes, maps and work counts with tracing off, full, filtered and truncated. In the full trace require one range per operation and terminator. |

**Exit check.** Run the focused library, phase trace, VM and ignored
`outlined_mads` tests. Reassemble mixed listings with LF and CRLF input
at `$2C00` and `$2E00`. Compare with independent compiles at each origin.
Normalize only host text for newline-sensitive test parsing. Preserve
binary and ATASCII bytes exactly.

## 6. Qualify production builds and publish the result

* Follow the [clean build procedure](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#reproduce-the-comparisons)
  with this plan's revisions. Run the [matrix driver](../../../benchmarks/6502-optimization-goals/measure.py)
  from each source tree with matching release `actionc` and `actionc-emit`
  binaries. Keep the historical diagnostic patch and switches out of the
  builds. Record commands, revisions and per-case results in a new
  `docs/benchmarks/6502-address-outlining/` directory.
* Compare sizes, hashes, listings, relocation counts and work across all
  32 cases at their recorded origins. Investigate every difference from
  the audit, including any lost single-group saving. Expect the other
  28 size builds to stay byte-identical. Require unchanged output and
  work for omitted goals, `-O2`, `-O3` and disabled outlining or peepholes.
* For TN and TNDBG on both runtimes repeat the two-origin MADS checks
  and [directory workloads](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs).
  Check buffer start, sorting, tags, panel swaps, both copy arenas and
  stack balance. Report cycle costs alongside bytes saved. The TN
  cartridge reference is 692,364 to 721,760 cycles for two 64-file
  panels, about 4.25% more, with ten bytes of peak stack use.
* Compare complete work counters separately from compile times. The
  cartridge trials used three materializations, 24 emissions, 144 inner
  probes, one outlining trial and one accepted rotation per TN program.
  Investigate added work. Reject any per-group finalizations or retries.
* Run the [release backend checks](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks),
  including MIR6502 and code generation library tests, integration and
  MADS targets, the VM suite and the opt-in TN workload. Update the
  [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing),
  [goal policy](../../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md#repeated-address-calculations),
  trace guide and this plan with the qualified behavior and report.

**Release decision.** Keep both patterns under optimized `-Os`.
Production images reproduced the linked gains with one outlining trial.
The [qualification report](../../../benchmarks/6502-address-outlining/README.md)
records the unchanged controls and the baseline limitations with all
peepholes disabled. Leave arbitrary instruction matching, cross-block
forward proofs and special register tracking for helpers outside this work.
