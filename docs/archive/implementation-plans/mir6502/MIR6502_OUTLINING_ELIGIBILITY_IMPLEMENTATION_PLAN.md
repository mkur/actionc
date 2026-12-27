# MIR6502 implementation plan for outlining eligibility

Implemented · 26 December 2026 · Atari 6502 · Cartridge and standalone
· [Design extension](../../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#outlining-eligibility)
· [Release results](../../../benchmarks/6502-outlining-eligibility-release/README.md)
· [Audit](../../../benchmarks/6502-outlining-eligibility/README.md)
· [Delivered selector](MIR6502_GENERALIZED_OUTLINING_IMPLEMENTATION_PLAN.md#delivered-slices)

**Extend the existing size selector in six independently reviewable commits.**
Start with the callee proof. The first three slices cover all the additional
TN savings seen in the recommended experiment. The next two address the
wider suite. Qualify the combined selector in the last slice.

| Slice | Deliverable | Evidence to collect |
|---|---|---|
| 1 | Single-block final callees with native byte add/sub | Same callee state and continuation, independent of the return PC |
| 2 | Fixed `$A4–$AF` byte operands | Correct lane, owner, access order and lifetime |
| 3 | Movable whole byte additions and subtractions | Exact expansion and carry across both boundaries |
| 4 | Compiler-placed ZP homes | Same logical object at every occurrence |
| 5 | AND and constant shifts or rotates | Exact operand, count and flag behavior |
| 6 | Combined qualification | Linked sizes, controls, runtime cost, compiler work and rollback |

## Delivered slices

| Slice | Revision | Additional XEX bytes saved across 32 images |
|---|---|---:|
| Final callee | `acfe4c1f` | 170 |
| Fixed lanes | `5a583da7` | 588 |
| Byte arithmetic | `0778e3ef` | 350 |
| ZP homes | `d7bd68fc` | 126 |
| AND, shifts and rotates | `4e5c3033` | 37 |
| Combined qualification | [Report and checks](../../../benchmarks/6502-outlining-eligibility-release/README.md) | 1,271 total |

These increments depend on order. The [image table](../../../benchmarks/6502-outlining-eligibility-release/images.csv)
also isolates the two families. The callee proof alone saves 170 bytes
and the movable operations alone save 1,101. TN saves 50 bytes per runtime,
including 39 from enabling the final call. The added cost for opening
both panels is about 1.3% with an unchanged ten-byte stack peak.

The [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)
keeps the single linked trial, original stack witnesses and closed-end
checks. Nested calls, multi-block callees, source-assigned movable storage,
indexed and indirect operations, memory shifts and variable counts
remain outside the extension. The steps below record the original
scope and experimental estimates.

## Baseline and scope

Use a clean release build of `9b1ec57a`, which adds the audit to the
`10ed5125` compiler. Check its 32 hashes against the `final_sha256` column
of the [release matrix](../../../benchmarks/6502-generalized-outlining/images.csv).
Keep the same sources, origins and runtimes. TN and TNDBG use `$2C00`.

| Cumulative comparison | TN XEX cart / standalone | TNDBG XEX cart / standalone | Suite bytes saved |
|---|---:|---:|---:|
| Released selector | 9,045 / 9,059 | 11,821 / 11,835 | 0 |
| Callee only, audit `byte_call` | 9,006 / 9,020 | 11,775 / 11,789 | 170 |
| Through arithmetic, audit `simple` | 8,995 / 9,009 | 11,608 / 11,622 | 1,097 |
| Full recommendation, audit `shortlist` | 8,995 / 9,009 | 11,608 / 11,622 | 1,258 |

These are [experimental comparisons](../../../benchmarks/6502-outlining-eligibility/matrix.csv).
The probe permitted additional operations that produced no selected groups.
Use the [group inventory](../../../benchmarks/6502-outlining-eligibility/groups.csv)
to explain differences. Require a real linked win and a sample-independent
regression test for each extension. For every accepted trial, both the
linked payload and XEX must shrink against the input to outlining, with
a known nonincreasing occupied end. Separately compare the final output
with the released selector so a lost existing saving remains visible.
Never select by sample name, benchmark size or a target such as 9,000 bytes.

* Use only verified MIR6502, its placed memory and the selected linked
  layout. Keep the existing optimized `-Os`, peephole and address-outlining
  gates. Leave SemIR, NIR, the ABI, runtime, CLI and other goals unchanged.
* Preserve address recipes and their reservations, the closed-end rule,
  16 whole operations per start, existing ordering and conflict handling.
  Keep one combined trial at most, zero for an empty plan. Discovery must
  require no extra emission, placement, materialization or retry.
* Keep source-assigned and numeric addresses out of the **new movable**
  operands. Exclude generic indirect and indexed accesses, memory
  read-modify-write, volatile and hardware operations, machine blocks,
  stack operations and hidden helper calls. Defer nested or multi-block
  callees, broader observable entries, calls inside a prefix and any
  relaxation of the stack or fallthrough proofs.
* Keep the audit probe and its flags out of production. Use compact
  typed records with stable IDs. Avoid cloning whole operations per
  window, scanning every routine per occurrence or comparing listing text.

## 1. Prove byte arithmetic in the final callee

Separate the present uses of [`scalar`](../../../../src/mir6502/outline/sequence.rs).
Keep the current movable operations while introducing an independent
test for generated callees in [`direct`](../../../../src/mir6502/outline/sharing.rs).
Later changes to the caller matcher must leave this test unchanged.

* Keep the exact non-tail `JSR`, unbiased entry relocation, non-library
  call effects, ordinary Action entry, direct parameter and result ABI,
  one block and a real return. In addition to the existing scalar forms,
  admit only native byte `Add` and `Sub` with proven register, immediate
  or resolved direct data operands. Permit a named nonvolatile ZP byte
  in this body when it cannot touch the stack. A call summary alone
  cannot establish this property.
* Check the actual entry through the terminating `RTS`, including any
  generated prologue. Account for all instructions and boundaries.
  Reject hidden pushes, pulls, SP reads or writes, alternate entries,
  page-one or unresolved operands, calls, branches and implicit helpers.
  Reuse the linked entry, block, terminator and relocation evidence.
  Compute the body decision once per target ID in each layout. Keep
  call-site ABI, continuation and fixup checks per occurrence.
* Guard the body used for this proof against a conflicting redirection.
  Resolve overlaps during selection, including when a competing ending
  was chosen first. Recheck the target after linking and loop layout.
  `Sharing::check` currently revisits `direct` on the original image only.
  On replay verify the surviving target at its current address and the
  helper's `JMP`. The old `JSR` no longer exists there.
* Preserve the independent early-push and page-one checks. The replaced
  call provides its own stack pair and cannot witness a separate leaf.

**Exit check** — Use a procedure taking two byte parameters with repeated
argument setup and a real continuation. Observe entry A/X/Y, flags,
argument lanes and SP, results, side effects and resumed caller on both
runtimes. Include explicit nonvolatile ZP data in the callee. Reject a
stack reader, hidden call, changed entry, wrong relocation, missing return
and a second call inside the proposed prefix. Check that the shorter
suffix after that call can still qualify. In TN, account for four
`Relpos` groups at 26 sites and the displaced one-byte leaf if reproduced.

## 2. Admit typed fixed lanes

Extend [direct operand matching](../../../../src/mir6502/outline/sequence.rs)
locally. Leave the existing `$A0–$A3` behavior intact. For a new
`MirMem::FixedZeroPage` operand in `$A4–$AF`, retain the routine owner,
exact slot, register, access direction and physical encoding. Respect
the [ABI and scratch lifetimes](../../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md).
An argument or borrowed byte can be live through a helper. No extra
temporary or scratch write is permitted.

* Verify a direct ZP opcode and the exact operand without a fixup.
  Distinguish a fixed lane from a parameter, spill, named object or
  numeric reference at the same address. Recheck placement and access
  order on the representative body and every site.
* Exercise retained endings, leaves and prefixes with unrelated values
  live in adjacent lanes. Include `$A3/$A4`, `$AB/$AC`, `$AF` and
  out-of-range controls. Refuse mismatched owners and lane order.
  Keep indirect consumers and address setup reservations intact.

**Exit check** — Demonstrate a linked saving with fixed lanes alone.
Verify staging through the following call and both bytes of a live
pointer. Inspect TNDBG, SORT.DM1, Lander and Boing. The isolated audit
saved 585 bytes across 12 images, including 312 bytes in TNDBG.

## 3. Share whole byte additions and subtractions

Generalize the [sequence evidence](../../../../src/mir6502/outline/sequence.rs)
from one instruction per operation to one typed record per operation
with a known encoded length. Reuse the simple forms unchanged.

* Cover byte `Binary` into A. Bind the left input, any required load
  or register transfer, explicit `CLC` or `SEC` when required, and
  `ADC` or `SBC` with an immediate or admitted direct byte. Include
  `MirCarryIn`, `MirCarryOut` and every memory operand in equality.
  `FromPrevious` must consume the incoming C without initializing it.
  Reject an elided prerequisite, partial range, unexpected encoding,
  interior label, overlapping fixup or unproved absolute operand.
* Keep instruction count, MIR operation count and encoded byte length
  distinct. Use MIR counts for the search bound, site reservations,
  trace ownership and locating a final call. Use actual byte lengths
  for pricing, instruction ranges, helper offsets and linked checks.
  Represent relocations symbolically and regenerate them at the new
  layout, including an allowed uniform slide of deferred storage.
* Keep the candidate prefilter, [proof retention](../../../../src/mir6502/outline.rs),
  [operation ranges and helper emission](../../../../src/mir6502/emit.rs),
  [later-call starts](../../../../src/mir6502/outline/stack.rs) and
  [binding checks](../../../../src/mir6502/outline/sharing.rs) consistent.
  Register new possible starts without broadening the decoder for the
  path **after** a leaf. Capture one range for the whole operation.
  Re-emit the representative MIR through the existing emitter at a
  fresh label. Recheck all bytes and fixups after tracking and relaxation.

**Exit check** — Compare with outlining disabled using live carry into,
through and out of shared code. Include both carry values, zero, sign,
overflow, wrap, borrow, a low/high byte boundary, different register
sources and a changed relocation inside an expansion. Test a boundary
at 16 MIR operations with more than 16 instructions. Exercise a tail,
a returning leaf and an arithmetic prefix ending in a call. Verify
that a failed check restores the complete input and trace. Compare
against `simple` and explain differences in TN, SORT.DM2 and Lander.

## 4. Admit additional compiler-placed ZP homes

Use the [selected physical memory](../../../../src/mir6502/analysis/record_bases.rs)
and placement evidence to identify additional `Param`, `Local`,
`Spill` and `ZeroPage` operands with a proved ZP home. Keep this rule
local to outlining. Leave the shared `ordinary` query, allocator, lending
and alias policies unchanged.

* Require the owner, typed object or slot ID, byte offset where applicable,
  physical address and access class to agree. Check each direct input
  and output, including both operands of arithmetic. Keep the existing
  handling for ordinary globals and statics.
* Reject unresolved, out-of-bounds, source-fixed or ambiguous storage.
  A colored slot can hold different objects at different sites. Preserve
  the logical identity even when addresses and encoded instructions
  coincide. Revalidate it after placement replay.

**Exit check** — Share repeated accesses to the same home. Refuse equal
addresses with different owners, objects or offsets, and a named object
matched to fixed scratch. Exercise standalone CIRCLE, both SORT variants
and a small independent fixture. Compare mixed groups with and without
this rule. The 39-byte isolated gain omits longer arithmetic sequences.

## 5. Share AND and constant shifts

Reuse the whole-operation records from slice 3. Bind byte AND with an
immediate or admitted direct input. Admit nonempty constant byte shifts
of A with the exact emitted count. Represent a repeated opcode compactly.
Check the entire emitted range, even for long sequences.

* Distinguish `ASL` and `LSR` from `ROL` and `ROR` consuming prior carry.
  Preserve incoming C for AND, the final C for shifts, N/Z and all
  unaffected flags. Require the precise input preparation from MIR.
  Exclude variable counts, zero-byte expansions and memory shifts.
* Exercise compositions with arithmetic, fixed lanes and compiler homes.
  Keep AND and shifts out of the expanded callee predicate. Leave
  operators with no selected groups, such as negation and register
  updates, deferred.

**Exit check** — Test both directions, one and several steps, both carry
inputs, a mismatched count, a zero-byte operation and an interior target.
Compare every byte input in a batched VM fixture. Check Lander and the
CIRCLE demos. Measure the combined increment over slice 3. The audit
attributed 161 suite bytes to adding the remaining families together.

## 6. Qualify and publish the result

Run focused checks with each producing slice. Finish with the full
affected backend checks once on the combined compiler.

* Extend [selector tests](../../../../src/mir6502/outline/tests.rs),
  [phase trace tests](../../../../tests/mir6502_phase_trace.rs) and
  [runtime tests](../../../../tools/vm-runtime-tests/tests/address_outlining.rs).
  Combine the new operations with both address recipes, an existing
  scalar group, a shared ending and a final call. Exercise overlaps in
  both orders, ties, stale evidence, low stack, a page-one observer,
  open code ends and a later loop rotation. Corrupt a body, witness,
  callee, fixup and range independently. Check the original image on
  rejection and the accepted image after a failed rotation.
* Use existing trace events to distinguish tested windows, selected
  groups, displaced groups, gross estimates and linked savings. Check
  full, filtered, truncated and disabled tracing for identical output
  and work. A replaced span assigns the transfer to its first operation
  and empty ranges to the rest. Preserve all original anchor ranges.
* Use the [matrix driver](../../../benchmarks/6502-optimization-goals/measure.py)
  with matching release `actionc` and `actionc-emit` builds. Record
  the baseline and each slice. Compare the callee and movable families
  separately and together using isolated builds. Investigate every
  regression and lost address group. Narrow any admission that loses
  existing savings through late rejection. Require unchanged output
  and work counts for default, `-O2`, `-O3`, disabled outlining and
  disabled peepholes against their respective controls. Check unchanged
  diagnostics for pre-emission failures.
* For every changed XEX, check maps, entries, ABI, listings and MADS
  byte identity at the original origin and `+$0200` with LF and CRLF.
  Also move the original listing. Use the [audit procedure](../../../benchmarks/6502-outlining-eligibility/verify.py)
  as a reference and derive the changed set from the actual releases.
  Reproduce any existing MUSIC `DL15` failure on the control and
  distinguish it from a new failure. Normalize host text only. Preserve
  exact binary and ATASCII data.
* Compare TN and TNDBG on both runtimes at `$2C00` using the
  [opt-in VM workload](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs).
  Validate two 64-file panels, sorting, tags, swaps, menus, copies
  with 256 and 512 bytes, guard bytes, cycles and peak stack. The
  shortlist experiment cost TN about 1.3% in panel cycles and retained
  a ten-byte peak. Record the copy-buffer address separately from XEX
  length. Report measured costs for independent non-TN examples too.
* Publish the commands, revisions, per-image hashes and sizes, occupied
  ends, relocations, trial counts, emissions, probes and materializations
  under `docs/benchmarks/6502-outlining-eligibility-release/`. Measure
  compiler time and peak memory on TN, TNDBG and Mr. Robot against
  [prior work counts](../../../benchmarks/6502-generalized-outlining/work.csv).
  Explain misses and costs, including any newly triggered single trials.
  Update the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)
  with each delivered behavior. Link the final evidence from the design
  and record the commit IDs and remaining exclusions here.

### Checks

Use the affected targets during development. Run the ignored MADS
check when encoding, relocation or listing behavior changes.

```sh
cargo test --release --locked --lib mir6502::outline::
cargo test --release --locked --test mir6502_phase_trace
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test address_outlining
cargo test --release --locked --lib -- --ignored outlined_mads
```

For final qualification run the [MIR6502 backend commands](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks)
plus `cargo test --release --locked --lib compiler::artifacts::`.
Include the full 6502 VM suite and opt-in TN workload. Reuse passing
results from the same revision. This scope has no shared IR changes.
