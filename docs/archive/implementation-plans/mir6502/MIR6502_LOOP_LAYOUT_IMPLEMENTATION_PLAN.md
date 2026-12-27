# MIR6502 loop layout implementation plan

Implemented · 24 December 2026 · [Design](../../../MIR6502_LOOP_LAYOUT_DESIGN.md)
· [Audit](../../../benchmarks/6502-loop-layout/README.md)
· [Measured controls](../../../benchmarks/6502-loop-layout/results.csv)
· [Qualification and rollout decision](../../../benchmarks/6502-loop-layout/qualification.md)

**Move the unconditional jump from the update to loop entry.** Preserve
the first test and every CFG edge. Use the actual linked addresses to
choose between equal-size orders. Spend at most one extra whole-program
emission on all qualifying loops together.

Qualification narrowed the unknown-count rule from slice 4 to loops
with indexed memory accesses. The [design](../../../MIR6502_LOOP_LAYOUT_DESIGN.md)
records the policy enabled by slice 7.

Commit each numbered slice separately with its focused tests. Keep the
feature off by default through slice 6. Use the same policy for cartridge and
standalone. Leave SemIR, NIR, the ABI, placement, existing latch selection
and sample sources unchanged. Register reuse and pointer initialization
motion remain [separate work](../../../MIR6502_LOOP_LAYOUT_DESIGN.md#independent-follow-ups).

## 1. Establish executable controls and a feature switch

Add `enable_loop_layout` to [Mir6502Config](../../../../src/mir6502/passes.rs).
Start with it off in both `default()` and `optimized()`. Require
`enable_peepholes` as well. Use explicit configurations in tests.

* Record the revision, local changes affecting compilation, origins,
  runtime and release settings. Save the [30 control images](../../../benchmarks/6502-constant-scaling/images.csv),
  listings and [work counters](../../../MIR6502_PHASE_TRACING.md) under an ignored
  build directory. Compare fresh builds to fresh builds throughout.
* Add `tools/vm-runtime-tests/tests/loop_layout.rs` following the
  [comparison loop tests](../../../../tools/vm-runtime-tests/tests/comparison_loops.rs).
  Cover a byte counter with a conditional body, a variable-stride word
  loop and a shared exit. Exercise zero, one, two and many iterations,
  a low-byte carry and both arms of the conditional. Check ordered reads
  and writes, final counters, guard bytes and stack balance.
* Feed fresh suite images and their own procedure ranges to the
  [VM oracle](../../../benchmarks/6502-loop-layout/measure.rs) and
  [page-aware cross-check](../../../benchmarks/6502-loop-layout/check_cycles.py).
  Use a separate input manifest. The [historical driver](../../../benchmarks/6502-loop-layout/audit.py)
  asserts pinned hashes and edits assembly. Keep it reproducible.

**Exit check.** Both switch settings produce identical output, diagnostics
and work counts on the unchanged compiler path. Record control cycles,
including the number of empty marking entries, on both runtimes at `$2000`.

## 2. Retain the winning executable's layout evidence

Use the existing finalization of every candidate that can win
[`select_image`](../../../../src/mir6502/mod.rs#L742), including resumed product
and parameter or spill trials.

* In [emit_routine](../../../../src/mir6502/emit.rs#L2321), retain the offset before
  the terminator alongside each final block range, keyed by routine and
  block ID. Distinguish a fallthrough, an absorbed tail call and an empty
  block. Keep offsets relative to the payload, excluding the entry
  prologue from the first block. Record only the converged emission.
* In [finalize_image](../../../../src/mir6502/mod.rs#L788), retain those ranges
  and the existing `MirStorageLayoutProof` before consuming the summary.
  Keep the facts private to the matching [Executable](../../../../src/mir6502/preparation.rs#L113).
  Use its existing bytes, relocations, physical memory and map. Avoid
  duplicating the image or copying large tables on speculative clones.
  Missing facts make an image ineligible.
* Keep tracing optional. Neither a snapshot nor an emission probe supplies
  evidence. Preserve the [lifetime rules](../../../MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
  for verification, layout and checkpoints.

**Exit check.** Check range boundaries against actual instructions for
forward relaxation, backward branches, a prologue, a tail call, a pure
return and zero-length blocks. Check that a later winner carries its own
addresses at two origins. No added baseline emission, probe or placement
trial. No output change.

## 3. Discover legal block permutations

Add a private `src/mir6502/loop_layout.rs` module. Build
[MirCfg](../../../../src/mir6502/analysis/cfg.rs) and
[MirDominance](../../../../src/mir6502/analysis/dominance.rs) once per candidate
routine. Return a plan of IDs, original order, proposed order and affected
edges without modifying the control.

| Existing order | Proposed order | Required detail |
|---|---|---|
| `P H B … L E` | `P B … L H E` | H now branches on continuation. Allow a conditional swap that rejoins at L. |
| `P H E … B … L` | `P B … L H E …` | Move the contiguous exit continuation intact. Include incoming branches from outside the loop. |

P falls through to H. L jumps to H. Require exactly these two predecessors
of H, a single native flag test or fused comparison, one body entry B,
one exit E and a unique update edge from L. H must dominate the body.
Every body path must reach L once. Accept B equal to L, or a straight
sequence with at most one internal conditional region. Preserve the order
within both the body and exit continuation.

Reject side entries, early returns, extra backedges, inner cycles, unresolved
arguments, composite tests, opaque transfers, barriers, calls, machine
blocks, embedded data and pinned or independently referenced code in the
moved region. Keep the entry block fixed. Check all interval boundaries
for unintended fallthrough changes. The enclosing loop may remain.

**Exit check.** Test both orders, a shared exit, a live flag producer,
nonconsecutive IDs, a loop inside an outer loop and each rejection class.
Applying a plan to a copy must preserve every block by ID, including its
operations, terminator, arguments, source spans and fused producer indices.
Check the three audited inner loops reach discovery with X and word
indices intact. Leave already rotated loops alone.

## 4. Predict branch reach and price the two paths

Use a pure query on one plan and the control evidence. Index instruction
positions once per affected routine. Reuse the [6502 decoder](../../../../src/codegen.rs#L436)
and the [inlining cost model's page arithmetic](../../../../src/mir6502/materialize/inlining_cost.rs).
Read final bytes only to establish encodings, positions and costs. MIR
provides the edges and operation identities.

1. Confirm P has no transfer bytes, L has a three-byte absolute jump to
   H and H has a single two-byte branch to the nonadjacent successor.
   Move three bytes from L to P in the projection. Use the normal
   [branch sense rules](../../../../src/mir6502/emit.rs#L4477). Require unchanged
   interval length and unchanged encodings outside the intended changes.
2. Map each affected instruction and target to its projected position.
   Include branches inside expanded operations, including a skip to the
   start of L's former jump, and branches entering, leaving or spanning
   the interval. Use signed displacement from PC + 2 and the actual origin
   for page tests. Reject ambiguous targets, newly long branches and new
   page penalties outside the priced paths.
3. Compute **F** as trial minus control cycles on the empty path through
   P and H to E. Compute **G** as control minus trial cycles on one
   continuation from H through L back to H. Take the least saving across
   the possible body paths. Charge 3 for JMP and 2, 3 or 4 for a branch.
   Use signed checked arithmetic. Preserve the test in every case.
4. Require positive G. Decline a known maximum of one trip. With an exact
   count or proven minimum `n ≥ 2`, require `n × G > F`. Use only facts
   valid for the selected MIR. If an earlier counter fact no longer
   applies, classify the count as unknown. In that case require both
   `2 × G > F` and `F ≤ 3`. Keep the two decision classes visible in tests
   and reports. Never infer a trip count from the bound alone.

**Exit check.** Cover −129, −128, +127 and +128 displacements, a branch
whose operand straddles a page, both outcomes of a moved internal branch,
equal-cost cases and an external branch forced long. Sweep all 256 low
origin bytes on fixed instruction forms. At the audit placements the
following pairs should reproduce the isolated trials.

| Inner loop | Standalone F / G | Cartridge F / G | Cycles saved, standalone / cartridge |
|---|---:|---:|---:|
| BSORT | 2 / 2 | 1 / 1 | 128,524 / 64,262 |
| SIEVE1028 | 3 / 3 | 3 / 3 | 438,750 / 438,750 |
| SIEVE1899 | 3 / 2 | 3 / 3 | 243,070 / 393,090 |

## 5. Validate a complete proposal against the control

Build the acceptance check before connecting selection to normal output.
Use an explicitly constructed group in tests. Run a fresh finalization on
the permuted program with the same origin and runtime. Reuse normal
pre-emission verification, branch relaxation, fixups, physical checks
and map generation.

* Compare the two programs by ID. Allow only the requested block orders.
  Require identical payload and formatted XEX lengths, routine starts and
  ends, entry point, skipped ranges, storage proof, frame and ZP homes,
  bindings, protected ranges and machine block addresses.
* Compare instruction bytes and [relocations](../../../../src/codegen.rs#L29)
  by corresponding block and instruction offset. Account explicitly for
  the relocated jump, branch inversion, moved targets and displaced fixups.
  Require the same logical targets, relocation kinds and addends for
  unchanged instructions. Reject unexpected bytes or missing fixups.
* Recalculate F and G and all affected branch checks from the newly
  emitted ranges. Each loop must qualify independently. Reject the
  complete trial on a mismatch, failed proof or optional diagnostic.

**Exit check.** Test successful single and multiple changes, a changed
home, a stale displacement, a wrong branch sense, an altered operation,
unexpected growth and one invalid member of a group. Include the
SIEVE1899 outer scan's out-of-range entry branch as a negative control.
Verify that an unchanged total size cannot hide an unrelated change.

## 6. Select once after the linked winner is known

In [generate_output_impl](../../../../src/mir6502/mod.rs#L721), call the selector
after `select_image` succeeds and before row and SArgs inventories and
`select_final_artifact`. Leave materialization-only inspection and the
existing strict size tests alone.

* Visit headers once in stable routine and block ID order. Keep the
  original order for ties and conflicting intervals or shared affected
  edges. Group disjoint accepted plans. Empty groups return the original
  executable without cloning MIR or requesting another emission.
* Permute one copy of the winning MIR. Use the existing
  [finalization path](../../../../src/mir6502/mod.rs#L776) once. Do not recurse
  into selection, retry subsets, restart placement or rebuild the
  control. Retain the control through validation and return the entire
  winning executable. Propagate original compilation errors unchanged.
* Record routine and header IDs, orders, count evidence, predicted and
  measured F/G, rejection reasons, grouped attempts and the outcome in
  the [trace](../../../../src/mir6502/trace.rs). Keep trace data out of selection.

**Exit check.** Assert zero additional emissions when disabled, empty or
rejected before trial, and exactly one for any attempted group, including
failure. Count ordinary relaxation probes separately. Force a trial failure
and check exact restoration of bytes, listings, maps, relocations and
selected snapshot. Extend [phase trace tests](../../../../tests/mir6502_phase_trace.rs)
for success, rollback, tracing off and truncated tracing. Ensure no new
materialization, home search or product replay.

## 7. Qualify both runtimes and decide the default

Add `tests/mir6502_loop_layout.rs` for linked output, switch isolation,
relocation and MADS checks. For each changed case, reassemble the listing
at its own origin and compare bytes. Re-origin the same listing to check
fixed and relocatable addresses. Compile independently at a page-sensitive
second origin and check its chosen order and execution. A fresh compile
can legitimately choose a different order there.

Run focused tests during each slice. For final MIR6502 qualification run
the affected backend suites, including the optional MADS checks with
the assembler available.

```sh
cargo test --locked --lib mir6502::
cargo test --locked --lib codegen::
cargo test --locked --test 'mir6502*' --test 'mads*'
cargo test --locked --test 'mir6502*' -- --ignored mads
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml
```

Exercise LF and CRLF through changed text loaders and instrumentation.
Rebuild embedded fixtures in an isolated CRLF checkout where needed.
Preserve binary and ATASCII bytes. Include the ABI, placement, comparison
loop, dynamic word loop, TN and Mr. Robot consumers.

**Release decision.** Publish paired results alongside the audit and
link them from this plan. Enable the switch in `optimized()` only after
the following checks pass. Keep `default()` off.

* At `$2000`, all three inner loops improve on both runtimes with
  unchanged size. Check the ordered swaps and marking writes, every
  bitmap, counts, guards and stack. Confirm local cycles with py65.
  Explain differences from the isolated trials using actual linked PCs.
* Across the 30 images, report hashes, sizes, candidates, decisions,
  unknown counts and measured workload cycles. Check empty-heavy loops
  explicitly. Investigate every measured slowdown before rollout.
  Keep an unqualified heuristic disabled.
* Report emissions, relaxation probes and warmed release compile times
  in alternating order for TN and Mr. Robot. Verify unchanged practice
  state and report peak tick cost. Require unchanged placement and
  zero or one extra emission per compilation. Confirm the optimized
  default reproduces the qualified explicit configuration.
