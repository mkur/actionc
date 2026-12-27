# MIR6502 constant scaling and widened shifts implementation plan

Implemented · 24 December 2026 · [Design](../../../MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_DESIGN.md)
· [Qualification results](../../../benchmarks/6502-constant-scaling/README.md)

**Deliver repeated shifts and full-width record offsets first.** Both
improve existing inline arithmetic without a new whole-program comparison.
Evaluate replacing multiply calls separately against the best linked
program the existing selector can produce.

The eight slices are complete. Optimized builds enable all three
families. The inline proposal edits a copy of the retained typed input
before helper setup. Both normal consumers and arithmetic home
reconstruction therefore see the same operations. A separate rewrite
in each consumer proved unnecessary.

## Scope

Commit each numbered slice separately with its focused checks. Keep
selection inside optimized MIR6502. Preserve Action! evaluation order,
SemIR, verified NIR, provider contracts, public ABI, placement policy
and sample sources. Keep the existing fallbacks available throughout.

## 1. Capture the controls and add execution tests

Record revision, pending compiler and sample changes, runtimes, origins
and release options. Keep the clean `a22b3e1d` audit separate from the
working baseline. Build the [image matrix](../../../benchmarks/6502-constant-scaling/images.csv)
with the same inputs for each comparison. Retain
XEX files, listings, helper inventories and [phase traces](../../../MIR6502_PHASE_TRACING.md)
under an ignored build directory.

| Control | What to locate in MIR and check after selection |
|---|---|
| 19 shift sites per runtime | 11 in Mr. Robot, four in Boing, three in Lander and one in LIPSUM. Identify the low and high homes just before ZP remapping. |
| 22 Mr. Robot record setups | Distinguish repeated reads, bounded indices and full products. Record which sites execute in each practice run. |
| TN SwapWin | Establish where `winnum*20` loses its high byte. Identify the actual binding and argument writes on each runtime. |
| Small neutral procedures | Shift a byte after widening, multiply by 7, 8, 20 and 40, and use the results in stores, additions, arguments and comparisons. |

Extend the [shift](../../../../tools/vm-runtime-tests/tests/private_memory_shifts.rs),
[address](../../../../tools/vm-runtime-tests/tests/address_generation.rs) and
[arithmetic](../../../../tools/vm-runtime-tests/tests/modern_arithmetic.rs) tests.
Batch inputs through each compiled image. Use independent integer results,
guard bytes, stack balance and ordered memory accesses. Include a byte
operation that wraps before extension and a volatile read captured once.

**Exit check.** All semantic controls pass with the current compiler.
Record which shapes reach each selector. Keep the audit's hand-edited
assembly as a reference only. The 24-byte shift procedure writes the
high byte first and cannot serve as a general store-order expectation.

## 2. Add the private byte ASL operation

Extend [MirUpdateOp](../../../../src/mir6502/ir.rs) and the
[machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#private-memory-right-shifts)
together. Leave production selection unchanged.

* In the [verifier](../../../../src/mir6502/verify.rs), allow `Asl` only as a
  direct BYTE `UpdateMem` from PostHome onward. Reject register, indexed,
  word and earlier forms. Check the new shift chains in their block.
  A memory ASL produces carry for a one-bit `Lsh` with `FromPrevious`.
  Allow carry-preserving stores and immediate loads between a producer
  and consumer. Reject a missing producer, clobber or barrier. Preserve
  existing unrelated carry uses.
* In [effects](../../../../src/mir6502/analysis/effects.rs), record a read and
  definite write of that byte, C/N/Z writes, no C input and preserved
  A/X/Y/V. Invalidate facts about the old contents. Exclude the update
  from INC/DEC induction recognition and check spill lifetime tracking.
* Update printing, [emission](../../../../src/mir6502/emit.rs) and listing checks.
  Exercise ZP `$06` (2 bytes, 5 cycles), absolute and relocated `$0E`
  (3 bytes, 6 cycles). The raw emitter has both. Add the absolute form
  to the [tracked emitter](../../../../src/codegen/tracked_emitter.rs) and use
  `shift_memory` for both forms. The current ZP path uses `mutate_memory`,
  which leaves register references to old contents intact. Check a reload
  through each register and exercise existing ZP ASL callers.

**Exit check.** Execute both memory forms with all 256 byte values and
both states of C and V in binary mode. Check the outgoing flags and
preserved registers, malformed chains, MADS round trips and relocation.
Check existing right shifts. Investigate any image change before selection.

## 3. Keep the high byte in A for two or three shifts

Extend both the early filter and discovery in
[memory_shifts.rs](../../../../src/mir6502/materialize/memory_shifts.rs).
The current filter looks for a right shift. A routine containing only
left shifts must reach the matcher. Keep the existing peephole and
`enable_private_memory_shifts` gates, after dead arithmetic and before
ZP remapping.

1. Match the complete typed chain in one block. Start with a captured
   byte, one low shift and zero high byte plus carry. Require each
   following step to double the preceding high byte with carry from the
   corresponding low shift. Prefer a complete three-step match to its
   prefix. Cover both explicit shifts and reduced powers of two.
2. Build the [design sequence](../../../MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_DESIGN.md#keep-the-high-byte-in-a)
   from typed MIR operations.
   Require distinct private homes. Only an owned spill or virtual ZP
   byte may receive the NMOS read/modify/write sequence. Recreate both
   final lanes first. Forward directly to an adjacent ordinary store or
   constant add only with proved disjointness, original store order and
   the complete low-to-high carry. Keep the one-bit consumer unchanged.
3. Use [structural_plan](../../../../src/mir6502/rewrite/posthome.rs) to check
   removed definitions, replacement reads and changed exit state through
   successors. Verify final writes independently. Declare changed V
   because `ROL` preserves it while `ADC` defines it. Check remapped
   homes for interference, including cross-call spill reuse.
4. Calculate bytes and cycles for the actual instructions, including
   delivery. The generic plan estimate assigns one cost to all byte
   binaries. It cannot prove a saving here. Check both legal addressing
   modes for unsettled spills. Reject unknown costs, ties or an increase
   in either measure. Add no extra placement search or emission trial.

**Exit check.** Run shift counts 0, 1, 2, 3, 4, 7, 8, 15 and 16 and
all byte inputs for the selected counts. Test live V, extra lane uses,
overlap, fixed ZP, device stores and disabled selection. Check the
19 sites and explain misses. Record call cycles and bytes for both
spellings of ×8 before adding any product policy.

## 4. Share a bounded factor query

Add a pure MIR6502 query beside the [factor decoder](../../../../src/mir6502/byte_products/factors.rs).
For each byte literal return the power-of-two shift or the possible
`(2^p ± 1) << q` decompositions. Strip trailing zeros and test both
neighbors of the odd part. Check reconstruction in wider arithmetic.
Enumerate no other expressions. Keep the existing zero, identity and
wide power-of-two paths.

Let the existing helper decoder use only the addition form. Preserve
its `MirMulFactor`, X count, verification and common `q ≤ 3` selection
rule. Keep the subtract form available to inline consumers only.

**Exit check.** Compare all 256 literals against a small independent
enumeration. There are 57 representable positive byte factors including
one, 64 forms counting both choices for odd part three, and 28 two-bit
factors. For every form check all byte inputs against ordinary integer
multiplication and its low byte. Include `255 = 256 - 1`, invalid counts
and unsupported factors. Require unchanged helper choices and trials.

## 5. Compute the full seven-byte record offset once

Extend [scaled record selection](../../../../src/mir6502/materialize/record_bases/scaled.rs)
inside the existing record and indexed-address gates. Keep resident
reuse first. Retain the current [bounded window](../../../../src/mir6502/analysis/address_uses.rs)
when it wins. For the unrestricted byte case select the `p=3, q=0`
subtract form when the following conditions hold.

* Match the original base setup and captured byte `AdvanceAddress`.
  Preserve the immediate or relocatable base and evaluation order.
  Keep `i` in `$AC`, save `i >> 5` in `$AD`, form the low byte of
  `i << 3` and subtract `i` with carry set. Propagate borrow into
  `SBC #0` on the saved high byte. Add the base once with a fresh carry
  chain and leave the full pointer in `$AC/$AD`. Leave field operations
  unchanged. Use accumulator shifts on the capture.
* Require dead C/V and check all other exit differences. Before omitting
  `4*i` in `$AE/$AF`, check both lanes with the [scratch ownership rules](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#what-an-action-pointer-can-observe).
  Protect generated uses on every path, ABI inputs and overlapping named
  homes. A removed setup cannot count as a later overwrite. Revalidate
  adjacent reuse against the definitions still present. Fall back to the
  current exact sequence on any failed proof.
* Update the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md).
  Keep the [record comparison](../../../../src/mir6502/materialize/record_bases.rs)
  and its [late replay](../../../../src/mir6502/late_cleanup/preservation.rs).
  Require a smaller image, no affected routine growth, unchanged frames
  and no additional occupied ZP. Reject a changed physical proof.

**Exit check.** Cover all 256 indices, all four incoming C/V combinations,
page crossings, address wrap, field widths and Y at 255. Exercise 32
(borrow), 36 (product 252), 37 (259), wider indices, stale bounds,
changed flags, live scratch and repeated reads with intervening stores.
Check all 22 audit sites. Compare practice state after every tick with
zero and four enemies. Report shifts and record changes separately and
together. These two optimizations can ship independently of inlining.

## 6. Lower selected literal products in typed MIR

Build and exercise an internal candidate path before enabling automatic
selection. Use the same query for discovery and actual lowering in
[materialization](../../../../src/mir6502/materialize.rs), ahead of constant
word-shift expansion and helper setup.

1. Reuse [captured operands](../../../../src/mir6502/materialize/runtime/products.rs)
   and the routine use/def index. Accept a literal on either side of one
   captured unsigned byte or its proved zero extension. Include native
   byte products even when no extension survives. Require independent
   arithmetic with no carry input or requested carry output. Preserve
   source reads and byte wrap. Reject ambiguous lanes, signed widening,
   mutable pointer cells, barriers and additional uses of deleted temps.
2. The [narrowing pass](../../../../src/mir6502/materialize/narrowing.rs) only
   admits power-of-two factors today. Reuse its sole-use truncation proof
   for selected literals inside the alternative. Keep all other products
   unchanged. A BYTE multiply can return A:X. Preserve both lanes unless
   the low-only requirement is established for this result.
3. Save the original byte once. Use explicit byte shifts and one add or
   subtract, carrying into the high lane before the trailing shifts.
   For `p=8` put zero in the low byte and the saved input in the high
   byte. Avoid creating
   a variable shift or a new helper call. Use modulo-256 steps for a
   proved low result such as `((i << 2) + i) << 2`.
4. Match against the unchanged block, then apply edits and refresh
   affected facts. Keep [store consumers](../../../../src/mir6502/materialize/store_consumers.rs)
   and [arithmetic home reconstruction](../../../../src/mir6502/materialize/arithmetic_homes.rs)
   consistent. Decline home proofs on any mismatch in surviving helpers,
   setup writes or result lanes. Preserve [row-read identities](../../../../src/mir6502/row_address.rs)
   and exclude products serving the winning row-table loads.

**Exit check.** Execute each admitted inline form over all 256 inputs
in both operand orders with incoming C and V independently clear and
set. Compare both widths, guard bytes, stack, ordered reads and all live
outputs. Include several sites in one block, a high-byte use on a
successor and a second read of volatile storage. Normal builds must
still reproduce the slice 5 control.

## 7. Compare one inline proposal with the linked winner

Extend [byte_products::select](../../../../src/mir6502/byte_products.rs) behind
an independent, initially disabled inline option. Keep widening and the
shared constant trial in their current order. Replace the early return
on a shared-helper win with a retained control, policy and continuation.
Extend the initial candidate filter to catch subtraction, low-only
products and mixed factors even when neither older trial applies.

* Identify sites on the accepted input by routine, block, ordered
  occurrence, typed capture, literal and result requirement. Reconcile
  them with surviving calls and bindings. Reject ambiguous matches and
  changes to selected row tables. Never authorize a rewrite from an X
  immediate, a helper name, a stale operation index or a trace record.
* Pick the cheapest legal form per site by bytes, then cycles. Collect
  locally smaller sites. Include larger ones for a helper only
  if all remaining users can be replaced and removing its linked body
  makes that group smaller. Count setup, private storage, result delivery
  and the body once. A resident routine saves zero body bytes. Skip
  empty or unprofitable proposals. Do no subset search.
* Prove the original invocation replaceable. Check changed runtime
  lanes in **both** layouts using the [provider checks](../../../../src/mir6502/row_address/scratch.rs)
  and [physical read analysis](../../../../src/mir6502/late_cleanup/row_reads.rs).
  Include argument setup, surviving callers, return paths and stack and
  flag effects. The new image may have no multiplier declaration left.
  Validate its observations independently. Test the existing shared
  helper proof with a private ASL in the caller. Its current operation
  list excludes `UpdateMem`. Require physical disjointness for any new
  case. Reject overrides, opaque bindings and unresolved observations.
* Use the [selected checkpoint](../../../../src/mir6502/preparation.rs) and
  accepted placement. Pass the decision through `product_input`,
  rediscover sites, rebind helpers, reconstruct spills and replay
  placement, verification and relocation. Cover both [entry points](../../../../src/mir6502/mod.rs).
  Use the existing measured image cost for materialized MIR inspection
  and require a strictly smaller final XEX for output. Missing continuation,
  partial replacement, changed proof, tie or failure retains the control.
  Replay reporting only for the winner. Trace eligible and selected
  sites, rejection reasons, before and after costs and replay counts.

**Exit check.** Assert zero or one extra inline comparison and no new
parameter search. Cover a last caller, shared and mixed users, a dynamic
multiply, retained MultI, a winning shared helper, observable scratch,
changed placement and forced replay failure. Verify identical XEX with
reporting on and off and with full and truncated tracing. Count diagnostic
replays separately. Programs with no qualifying sites add no emission.

## 8. Qualify the combined changes and decide defaults

Use focused tests per slice. For final qualification run the full affected
6502 library, integration and VM suites, including ABI, MADS, relocation,
flag, placement and trace checks. Include existing consumers of the
shared emission tracker. The following commands cover the main targets
from the repository root.

```sh
cargo test --locked --lib mir6502::
cargo test --locked --lib codegen::
cargo test --locked --test 'mir6502*' --test 'mads*'
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml
```

Run the affected VM targets during development with `--test`, including
`private_memory_shifts`, `integer_shifts`, `modern_arithmetic`,
`address_generation`, `record_base_reuse`, `mr_robot` and `tn_dispatch`.
Check LF and CRLF through changed fixture or instrumentation paths.
Rebuild embedded text fixtures in an isolated CRLF checkout where needed.

Repeat the [audit workloads](../../../benchmarks/6502-constant-scaling/README.md#execution-costs)
using actual compiler output. Compare the 28 paired-runtime images plus
Bobs standalone and Plasma cartridge. Check a second origin for affected
cases. Record XEX size and hash, site decisions and refusals, helper
inventory, target cycles, peak practice tick and unchanged state. Include
Boing setup, Lander pixels, LIPSUM rows, TN panels and copies. Report
CPU cycles separately from raster deadlines. Measure warmed release
compiles in alternating order and count materializations, emissions,
layout probes and placement searches.

Publish the comparison under `docs/benchmarks/6502-constant-scaling/`.
Explain all changed images and resolve growth or correctness regressions
before enabling a family. Enable inline products in optimized builds
only on demonstrated linked savings and faster execution within the
replay budget. If the measured gains stop after slice 5, retain those
wins and document why the helper choices survived. Do not trade four
extra standalone bytes for the TN speedup under this policy.
