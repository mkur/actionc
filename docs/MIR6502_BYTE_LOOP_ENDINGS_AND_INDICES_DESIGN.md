# MIR6502 byte loop endings and displaced indices

Implemented · 26 December 2026 · Atari 6502 · Cartridge and standalone
· [Release measurements](benchmarks/6502-loop-ends-and-offsets/release/README.md)
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_IMPLEMENTATION_PLAN.md)
· [62-image audit](benchmarks/6502-loop-ends-and-offsets/README.md)
· [Late cleanup](MIR6502_LATE_CLEANUP_DESIGN.md)
· [Branch sharing](MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md)

**Simplify unsigned byte comparisons against one and small byte offsets
in Y during late cleanup.** Both rewrites apply under `-Os`, `-O2` and
`-O3` with peepholes and late cleanup enabled. All three goals can then
shorten a backward jump when the guard proves carry and the taken branch
stays on the same page. Only `-Os` allows a page crossing.
Source semantics, NIR, calling conventions and memory homes stay unchanged.

## Why order matters

Consider a descending loop that must leave the counter at zero.
Each row shows the complete ending, including the guard.

| Choice | Instructions | Bytes saved |
|---|---|---:|
| Original | `LDA i / CMP #1 / BCC done / DEC i / JMP loop` | 0 |
| Carry known on fallthrough | `LDA i / CMP #1 / BCC done / DEC i / BCS loop` | 1 |
| Zero test on the load | `LDA i / BEQ done / DEC i / JMP loop` | 2 |

The last row leaves carry unconstrained. Appending `BCS loop` there
would change control flow. **Give the zero test priority** at the 22
overlapping sites. It also works when the back edge is out of range.
If cleanup declines the change, the original carry guard remains eligible.
Discover branch opportunities from the winning MIR and layout.

The [linked trials](benchmarks/6502-loop-ends-and-offsets/images.csv)
at `a746c6e3` give these disjoint estimates after applying that priority.

| Rule | Sites | Bytes across 62 images | Bytes per TN image |
|---|---:|---:|---:|
| Compare with one | 88 | 176 | 0 |
| Short Y adjustments | 38 | 90 | 8 |
| Remaining carry branches | 61 | 61 | 12 |
| **Total** | **187** | **327** | **20** |

The trials shrink 27 images. Six related suite builds account for 200
bytes. Treat the results as estimates because production selection can
change outlining, branch sharing and loop layout.

## Local MIR rewrites

Use the [late cleanup transaction](../src/mir6502/late_cleanup/mod.rs#L431)
after register reuse, before parameter and tail-call decisions. Match
contiguous typed operations in a single block. Check the current
[machine liveness](../src/mir6502/analysis/machine_liveness.rs), including
return obligations and known callee effects. Reject alternate entries,
unresolved effects and barriers within the sequence. Preserve every
memory access, its width, address and order. Do not move reads across
stores, calls, machine blocks or volatile accesses.

### Compare an unsigned byte with one

Require a direct byte load into A immediately followed by the block's
last operation, an unsigned flags-producing `Compare` of A with
`ConstU8(1)` for `Lt` or `Ge`. The branch must test that comparison's
carry. Accept a plain flag test or a fused comparison identifying this
exact producer. Exclude multi-flag tests and materialized Boolean values.

The load establishes Z exactly when A is zero. Replace `CClear` with
`ZSet` and `CSet` with `ZClear` in the logical condition. Keep both
successors and their order. Physical branch inversion remains the
emitter's responsibility. Require C, N and Z dead **at both successor
entries**. A, X, Y and V are unchanged.

The immediate compare costs two bytes and two cycles. With the same
branch direction, a new taken page crossing costs at most one cycle.
The [linked comparison trials](benchmarks/6502-size-only/README.md#whole-routines-can-still-lose)
also show why loop rotation must price the resulting addresses separately.

Remove the compare and replace the condition with `MirCond::FlagTest`
atomically. The load cannot be a `FusedCompare` producer. Follow the
[existing zero-test convention](../src/mir6502/materialize/ssa_lite.rs#L3893)
and keep the [producer verifier](archive/implementation-plans/mir6502/MIR6502_FUSED_COMPARE_REPAIR_IMPLEMENTATION_PLAN.md)
strict. Do not infer the predicate from block order or a listing.

### Adjust a byte index in Y

Match byte arithmetic in A followed by a byte move from A to Y.
Require explicit clear carry for addition or set carry for subtraction,
an immediate positive magnitude and ignored carry output. Limit the
first consumer to an absolute or indirect byte access indexed by Y.
Allow one intervening direct load into A for a store. Preserve the
consumer and any existing pointer preparation.

| Input | Replacement for addition by k | Profitable k | Bytes saved | Cycles saved |
|---|---|---:|---:|---:|
| `LDA i / CLC / ADC #k / TAY` | `LDY i` then k × `INY` | 1–3 | 4 − k | 6 − 2k |
| `CLC / ADC #k / TAY` with index in A | `TAY` then k × `INY` | 1–2 | 3 − k | 4 − 2k |

Both direct loads cost three cycles on zero page and four at an absolute
address. The original carry setup, immediate arithmetic and transfer cost
two cycles each. Each step costs two cycles. The largest admitted offsets
save one byte at equal speed. The indexed access still uses the same base
and wrapped index, so its page penalty is unchanged. This makes the
[index adjustment common](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations)
even when the later store cannot use X. Recheck that store independently.

Use `DEY` for `SEC / SBC #k`. Prefer the direct load when the same
resolved byte has an equally short, legal `LDY` encoding. Use
`MirOp::UpdateReg` for the steps. Require A, C and V dead after the
original move. In binary arithmetic the last step produces the same
Y, N and Z. Repair any later fused producer indices through the
[rewrite driver](../src/mir6502/rewrite/driver.rs) when the operation
count changes.

The index wraps at eight bits **before** addition to the base. For
`i = 0`, `i-1` selects `base+255`. Moving the displacement into the
base would select `base-1`. Exclude word carry chains, scaled products,
complete pointer advances and adjustments that save no bytes.

### Acceptance

Check the scalar entry flag guarantee of each changed routine. An
arithmetic instruction can be the last definition of C or V before a
nested call. The entry analysis conservatively treats calls as flag
observers even when local liveness has more precise information.
If a rewrite exposes one of those incoming flags, discard the byte
edits in that routine before measuring the joint cleanup. The final
callee contract check still applies to the whole proposed program.

Include both rules in logical discovery and physical replay even when
there are no store deletions. Keep their edit records separate from
the deletion proof. Use a cheap shape check before requesting liveness.
Check the combined body, callee contracts, earlier placement decisions
and exact replay at the selected homes. Require verifier-clean MIR and
a smaller packaged image under the existing cleanup cost check. If the
transaction fails, keep its control. Reuse the same decision procedure
when later layouts replay cleanup.

## Shorten a backward jump using carry

Use the [branch selector](../src/mir6502/branch_sharing.rs) after
outlining and ordinary relaxation. Under `-Os`, choose the existing
three-byte jump deletions first and respect their pins. Give each
one-byte carry replacement its own binding in the same grouped trial.
The selector needs the physical fallthrough, protected spans and
incoming references.
The early eligibility check must retain layout evidence for a carry-only
plan even when no destination is shared. Keep the final reach check in
branch relaxation for each layout.

* Require a single emitted two-byte `BCS` or `BCC` whose fallthrough
  reaches the very next block. Match its logical edge and actual
  polarity. The update block must have that sole incoming edge and no
  other entry, including a reference directly to its jump or operands.
* Require exactly one native byte `INC`, `DEC`, `INX`, `DEX`, `INY`
  or `DEY` followed by an ordinary absolute backward jump. Verify the
  typed operation, both terminators, empty edge arguments and the
  unique unbiased `Word16` fixup to the original block in this routine.
  Exclude outline-owned transfers, pinned jumps and redirected guards.
* After `BCS` falls through, C is clear. Emit `BCC` to the jump target.
  After `BCC` falls through, emit `BCS`. The update preserves C.
  No relation between the tested byte and the updated byte is required.
  Branching on the update's Z would fail if the byte changed between
  the guard and the increment.

Optimized balanced and speed builds use `enable_same_page_carry_branches`
when peepholes are enabled. A taken branch costs the same
three cycles as `JMP` when the address **after the displacement** (`PC + 2`)
and the target share a page. Otherwise it costs four. Consider sites
in ascending address order, projecting both offsets through earlier
deletions before adding the load origin. Either end can change pages.
Recheck the linked addresses after the grouped edit and after any loop
rotation. A page crossing rejects the proposed layout under these goals.
This timing check applies at the compilation origin. Moving a
[MADS listing](REORIGINABLE_MADS_LISTING_IMPLEMENTATION_PLAN.md)
preserves its instructions and relative displacements. Recompile for the
new origin to price the branches there.

Bind by routine, blocks and edge identity. Keep the unconditional MIR
successor. Check projected and final displacement from the replacement
branch's end in the inclusive range −128 to +127. Extend the
[linked validation](../src/mir6502/branch_sharing/validation.rs)
to account for both edit lengths, the changed opcode and the replacement
`Relative8` relocation. Verify both guard paths, unchanged update bytes,
unrelated fixups, maps, RUNAD, storage and outline evidence.

Use at most one grouped branch finalization, none for an empty plan.
Keep the pre-trial image on failed replay, unknown or increased occupied
end, or lack of a strict XEX saving. Do not retry per site. Protect the
guard and update from separation during [loop layout](MIR6502_LOOP_LAYOUT_DESIGN.md).
Price the always-taken branch including page crossing and revalidate
the binding after rotation. The existing relative fixup cost includes
the taken-page penalty on an edge entering a rotated interval. Its
acyclic body model rejects an internal back edge. A failed rotation
retains the earlier winner.

## Qualification and boundaries

Exercise all 256 byte values, both comparison polarities, live outputs
on either edge, stale fused references, wraparound, multiple entries,
intervening counter changes, pinned jumps and reach at −128 and −129.
Include a descending guard where both shortcuts appear possible and
a mixed plan with a retained shared jump. Check rollback and disabled
controls. Compare both Atari runtimes across the [same matrix](benchmarks/6502-loop-ends-and-offsets/REPRODUCE.md),
recording final bytes, occupied end, page costs, emission counts and
compile time. Repeat the TN workloads and listing checks at two origins
with LF and CRLF. Explain differences from the fixed-layout estimates.

The [indirect store rewrite](MIR6502_INDIRECT_BYTE_STORES_DESIGN.md)
consumes these steps in the paired filename copy in `Handle`.
Defer register-based counter updates and keeping Y across multiple
stores. They need additional memory or caller proofs.
