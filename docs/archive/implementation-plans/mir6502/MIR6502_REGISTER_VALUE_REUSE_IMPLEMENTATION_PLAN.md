# MIR6502 register-value reuse implementation plan

Implemented · 24 December 2026 · [Design](../../../MIR6502_REGISTER_VALUE_REUSE_DESIGN.md)
· [Linked controls](../../../benchmarks/6502-loop-layout/qualification.md)
· [Listing experiments](../../../benchmarks/6502-loop-layout/register-reuse.csv)
· [Release qualification](../../../benchmarks/6502-register-value-reuse/README.md)

**Start with the redundant zero load.** It needs no memory-read proof.
Then use one bounded address analysis for the indexed compare and the
two consumers of Y. Keep every decision in late MIR6502, before direct
parameter consumption. Cartridge and standalone use the same rules.

Commit each numbered slice separately with its focused tests. Keep the
extension off in normal builds through slice 7. Leave SemIR, NIR, the
ABI, home selection, helper choices and sample sources unchanged.
Keep the first loop test, pointer setup, scratch writes, swap temporary
and source-visible stores. Limit reuse to the specified adjacent
operations or one compare edge.

## 1. Establish controls and isolate the switch

Add `enable_register_value_reuse` to [Mir6502Config](../../../../src/mir6502/passes.rs).
Start with it off in both `default()` and `optimized()`. Require
`enable_peepholes`, `enable_late_private_store_cleanup` and
`enable_late_register_reuse` as well. Use an internal test harness to
exercise individual rules without adding CLI options.

* Build fresh release controls from the same tree. Record revision,
  pending compiler changes, options, runtime and origin. Save binaries,
  listings, maps, relocations and traces under an ignored build directory.
  Compare the [30 image hashes](../../../benchmarks/6502-loop-layout/images.csv)
  with the optimized loop-layout controls and explain any drift.
* At `$2000` and `$20F2`, record suite procedure ranges, local cycles,
  page penalties and execution results using each build's own listing.
  Keep the [listing edits](../../../MIR6502_REGISTER_VALUE_REUSE_DESIGN.md#measurement-provenance)
  as independent estimates.
* Add `tests/mir6502_register_value_reuse.rs` and
  `tools/vm-runtime-tests/tests/register_value_reuse.rs`. Start with
  synthetic compare, marking and carry cases in both runtimes. Retain
  the existing [fixed-pair output](../../../../tests/mir6502_late_register_reuse.rs)
  and [execution](../../../../tools/vm-runtime-tests/tests/late_register_reuse.rs)
  tests as controls.

**Exit check.** With no rules installed, both settings give identical
artifacts, diagnostics and work counts. For each parent switch held off,
toggling the new switch must continue to have no effect in later slices.

## 2. Consume zero after paged address preparation

Specify the scale-one `PagedIndirectIndexedY(pair)` result in the
[pseudo-machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md). Check
[emission](../../../../src/mir6502/emit.rs#L4972), [effects](../../../../src/mir6502/analysis/effects.rs),
[machine values](../../../../src/mir6502/analysis/machine_values.rs) and the
[paged-Y verifier](../../../../src/mir6502/verify.rs#L2520) together. The final
pointer stores leave A zero, Z set, N clear and Y equal to the effective
low byte. C and V keep the address arithmetic results. Expose precisely
this result to the new rule. Keep other recipes conservative and check
that disabled builds gain no incidental folds.

* In [register_reuse.rs](../../../../src/mir6502/late_cleanup/register_reuse.rs),
  finish the existing fixed-pair work first, including its rollback
  when no old rule applies. Run the new rules on the resulting routine
  even when it needed no expansion. Keep the existing direct ZP rules
  confined to their original cases.
* Match adjacent `MaterializeIndexedAddress`, byte `LoadImm A,0` and
  `StoreIndirect` from A through the prepared pair at offset zero. Delete
  only the immediate. Retain both pointer writes and the indirect store
  in order. A nonzero base low byte is legal here.
* Use [structural_plan](../../../../src/mir6502/rewrite/posthome.rs) and the
  [current rewrite context](../../../../src/mir6502/rewrite/context.rs). Apply
  one edit, remap fused compare sites and rebuild facts before the next
  proof. Count all loads, immediate loads and memory-input additions
  before the first round. Each edit must reduce that count. Allow one
  final empty round. Record the rule and both sites.

**Exit check.** Cover aligned and unaligned bases, low-byte carry,
live flags, a routine without expansion and a mixed routine. Reject
nonzero immediates, wrong pairs, other Y protocols, nonzero offsets
and intervening effects. Include a store that overwrites the index.
Only the immediate may disappear in that case.

## 3. Prove a bounded read or write footprint

Add side-effect-free queries beside late register reuse. Return a
checked interval or a specific blocker. Use typed storage IDs, byte
offsets, declaration extents and [resolved addresses](../../../../src/mir6502/analysis/record_bases.rs).
Bind the result to the current sites, generation and physical map.

* Separate permission to repeat a byte read from the question of which
  bytes a store can hit. Admit ordinary placed data and declared
  nonvolatile absolute globals under the [access policy](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md).
  Resolve `MirMem::Global` with `MirGlobalBacking::Absolute` even when
  the selected instruction addresses ZP. Exclude ABI, scratch and
  protected bytes from [application ZP](../../../../src/callee6502/sys_cio.rs#L141).
* For fixed arrays require an in-bounds data access and stable RAM
  mapping, including `$8000..$9FFF` where supported. Check preliminary
  indexed bus reads for side effects too. Reject unknown provenance,
  volatile aliases, device or bank overlays and executable overlap.
  Leave `ordinary`, `retention_ram_range` and general alias rules intact.
* Try the full input range first. If necessary use the current
  [CFG](../../../../src/mir6502/analysis/cfg.rs) and [dominance](../../../../src/mir6502/analysis/dominance.rs)
  to prove the selected guard edge is unavoidable and the tested bytes
  survive to the access. Admit two unsigned forms initially.

| Selected continuation | Bound to prove | Boundary example |
|---|---|---|
| `CPX/CPY #L`, carry clear | index < L | `L = $FE` and offsets 0, 1 reach bytes 0 through 254 |
| `LDA #H`, compare with index high, carry set | high ≤ H for the same word | `H = $1F` bounds the word by `$1FFF` |

Use checked wide arithmetic through the inclusive end. Decline wrap,
incoherent low/high homes, alternate entry, clobbers and stale facts.
Never derive a guard from a declaration's size.

**Exit check.** Unit-test limits 0, 1, `$FE`, `$FF`, exact extent,
one byte past, `$FFFF`, wrong-page reads, reversed edges, invalidated
guards and changed placement. Confirm no new rewrites in this slice.

## 4. Remove the indexed reload on a compare edge

Wire a cheap, gated shape check into [logical discovery](../../../../src/mir6502/late_cleanup/mod.rs#L670).
A plausible memory-dependent candidate must reach physical analysis
even if there are no dead stores or fixed-pair expansions. Defer the
read proof until a physical map exists. Reuse this path for slices 5–6.

* Match unsigned `CompareDirectIndexedBytes` producing flags immediately
  consumed by its own fused branch. Require the successor's first
  operation to load A from the **left MIR operand**, with identical
  storage, displacement and absolute X or Y mode. Check both operand
  footprints with slice 3.
* Prove index continuity from compare to load on a single incoming
  edge. Reject extra entries, backedges, edge arguments and intervening
  operations. A loop-carried index may lack an exact value. Comparing
  two unknown machine values cannot establish continuity.
* Delete only the successor load. Mark N and Z as changed in
  `MirExitStateChange` and require both dead **after** the load using
  [machine liveness](../../../../src/mir6502/analysis/machine_liveness.rs).
  Preserve the branch's compare flags and allow C and V to remain live.
* Replay from the original input under the proposed map. Require the
  same sites, edits and MIR. If [spill pruning](../../../../src/mir6502/late_cleanup/pruning.rs)
  could invalidate a selected proof, exclude that pruning proposal
  until it can replay the proof.

**Exit check.** Exercise X and Y, both outcomes, branch inversion and
fallthrough, an unknown loop index and reversed operands. Reject the
right operand, wrong offset or mode, signed or Boolean results, live N
or Z, clobbers and a second predecessor. Check ordered swap writes.
Prove a load-only opportunity reaches selection and a routine without
a plausible shape adds no measurement.

## 5. Forward Y to an explicit low-byte load

Extend the paged sequence from slice 2 to the next direct byte load of
the word index's low byte into A. Share one proof with slice 6. Accept
both the original zero immediate and the form after its deletion.

* Require scale one and a base low byte guaranteed zero through
  relocation. Check the same coherent index, pair, offset-zero store
  and unchanged Y. Prove the low-byte read repeatable.
* Prove **both** scratch writes and the entire possible indirect store
  disjoint from both index bytes. Reject overlapping or wrapping pairs.
  Use the high-byte guard from slice 3 when needed. Keep the general
  unknown-write effect of `StoreIndirect`.
* Replace the load with a byte `Move` from Y to A. Preserve N/Z from
  that byte, C, V, Y, both additions and all writes. Refuse calls,
  helpers, machine blocks, volatile operations or other barriers.

**Exit check.** Compare VM memory, flags and ordered writes for zero,
one and many trips, including low-byte carry. Exercise a nonzero base
low byte, incidental alignment, an overwritten Y, a different word,
scratch overlap and a real store into the reloaded byte. Check the
last case reads the newly stored value. Inspect SIEVE1899 in both modes.

## 6. Forward Y into the compound word addition

Give [AddByteToWordMem](../../../../src/mir6502/ir.rs#L934) a typed low-byte
input, `Memory` or `Y`. Existing constructors select `Memory`. Audit
[materialization](../../../../src/mir6502/materialize) and remapping so rebuilding
an operation preserves its choice. Leave `SubByteFromWordMem` unchanged.

* Select `Y` only with the slice 5 proof for the destination word.
  Check the required producer, store and matching operand in the
  [verifier](../../../../src/mir6502/verify.rs#L2528). Require physical validation
  at selection and replay. A structurally valid operation alone cannot
  authorize the read removal.
* Update [printing](../../../../src/mir6502/printer.rs#L612), the pseudo-machine
  contract, effects and [cost estimates](../../../../src/mir6502/rewrite/posthome.rs#L132).
  Record the Y use and drop only the implicit low read. Preserve any
  separate addend read, the high-byte dependency and the low write.
  Distinguish the logical word definition from the conditional high
  write when checking effects.
* In [emit_byte_to_word_mem](../../../../src/mir6502/emit.rs#L5516), emit `TYA`
  for the selected input. Preserve CLC, ADC, the low store, BCC and
  conditional high INC, including path-dependent flags. Leave the
  memory form's listing unchanged.

**Exit check.** Reject malformed Y inputs, missing producers and stale
proofs. Test addends 0, 1 and 255, aliased operands, low-byte carry and
word wrap. Compare N/Z/C/V and the actual high-byte writes on each
path. Inspect SIEVE1028 alongside the explicit SIEVE1899 case.

## 7. Verify selection, rollback and work counts

Exercise the complete [late cleanup transaction](../../../../src/mir6502/late_cleanup/mod.rs)
with all rules enabled together. Test each safeguard as its rule lands.
Use this slice to cover interactions across passes and selection trials.

* Leave an unproved site untouched and continue with independent sites.
  Require pre-emission verification, preserved callee contracts, exact
  replay, earlier placement and capture checks, and strict packaged
  image shrinkage. Test changed homes, lost disjointness, mismatched
  edits, failed verification or emission, ties and growth. Restore the
  complete control on failure. Exercise optional spill pruning explicitly.
* Use the existing control and proposal measurements. Add no selector,
  per-site emission, placement search or retry. Distinguish a newly
  reached physical measurement from repeated work. Run [loop layout](../../../../src/mir6502/mod.rs#L733)
  once on the selected image with fresh offsets and its existing
  equal-size rule.
* Extend [tracing](../../../../src/mir6502/trace.rs) and [trace tests](../../../../tests/mir6502_phase_trace.rs).
  Report rule, producer, consumer, replacement and refusal reason.
  Distinguish possible sites, applied changes, replay and the final
  selected artifact. Exclude rolled-back and losing trials from wins.

**Exit check.** Mix old and new reuse, deletions, direct parameters,
tail forwarding and caller captures. Check exact rollback of output,
maps, fixups and selected snapshot. Disabled and truncated tracing must
produce identical code and decisions. Assert unchanged work for a
disabled gate or absent shapes and account for every added emission.

## 8. Qualify linked builds and decide the default

Publish paired results and reproduction commands under
`docs/benchmarks/6502-register-value-reuse/` and link them here.
Reuse the [matrix builder](../../../benchmarks/6502-loop-layout/qualify.py)
with a separate comparison driver. Its original assertions assume
equal sizes and layout-only changes. Keep historical evidence intact.

* At both origins and in each runtime, build control, A, zero, Y,
  zero plus Y and all rules. Also isolate each Y consumer in focused
  tests. Use fresh [procedure ranges](../../../benchmarks/6502-loop-layout/linked.py),
  [VM measurements](../../../benchmarks/6502-loop-layout/measure.rs) and the
  [page-aware cycle check](../../../benchmarks/6502-loop-layout/check_cycles.py).
  Compare ordered swaps and marking writes, every bitmap, empty
  entries, counts, guards, flags and stack balance.
* Reassemble changed MADS listings byte-for-byte, relocate by `+$0200`
  and verify fixed addresses and fixups. Separately compile at `$20F2`
  to allow a fresh layout. Exercise LF and CRLF through changed text
  readers and instrumentation. Rebuild embedded fixtures in an isolated
  CRLF checkout where needed. Keep binary and ATASCII bytes exact.
* Rebuild all 30 cases. Report hashes, sizes, candidates, selections,
  layout changes, emissions, probes and [workload cycles](../../../benchmarks/6502-loop-layout/workloads.py).
  Alternate warmed release timings for TN and Mr. Robot with tracing
  off. Check practice state and peak tick cost. Collect counters in
  separate traced runs.

The five listing edits at `$2000` give these comparison points. Use
measured local cycles including page penalties. Explain deviations
with the selected operations, branch PCs and actual execution counts.

| Routine | Bytes | Standalone cycles | Cartridge cycles |
|---|---:|---:|---:|
| BSORT | 72 → 69 | 1,919,387 → 1,789,847 | 1,983,903 → 1,886,494 |
| SIEVE1028 | 159 → 156 | 7,443,326 → 7,003,856 | 7,443,986 → 7,004,516 |
| SIEVE1899 | 177 → 174 | 13,749,666 → 13,299,606 | 13,536,716 → 13,086,656 |

One indexed reload (3 bytes), two immediates (4 bytes) and two Y
transfers (2 bytes saved) account for nine XEX bytes on each runtime.
In the cartridge experiment BSORT saves 129,540 cycles alone and
97,409 combined because the smaller sieves move its branch from
`$2FFE` to `$2FF8`, adding 32,131 page penalties. Measure unchanged
procedures in each image too.

Run focused tests per slice. For final backend qualification include
the optional MADS and TN checks with their dependencies available.

```sh
cargo test --locked --release --lib -- mir6502:: codegen::
cargo test --locked --release --test 'mir6502*' --test 'mads*'
cargo test --locked --release --test 'mir6502*' -- --ignored mads
cargo test --locked --release --test mir6502_late_cleanup -- --ignored late_producer_listings_relocate_with_lf_and_crlf
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch -- --ignored default_home_panel_and_copy_cycles
```

**Release decision.** Enable the extension in `optimized()` only after
all three routines improve at `$2000` on both runtimes, the matrix has
no image growth, and every measured slowdown has been investigated
and resolved or explicitly justified. Require correct execution at
both origins and no unexplained compiler work. Otherwise keep it off
and publish the blockers. Keep `default()` off and verify the shipped
configuration reproduces the qualified result.
