# MIR6502 register-resident loop counters

Implemented · 23 December 2026 · [Measured results](benchmarks/6502-loop-counters/README.md) ·
[Code generation priorities](archive/snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#current-order)

**Keep a private byte counter in the register that the loop body can
use across iterations. Start with Y in Lander.** Its XOR loop already
uses the same Y for both reads and the store. A counter in Y can remove
the repeated transfer, memory increment and reload while preserving all
three accesses.

The goal is to let programmers write ordinary Action! loops with local
variables and pointer parameters. Extend the existing MIR6502 selector
after home placement. Keep direct use of a zero-page pointer and register
selection independently provable and independently profitable. Neither
requires a new source annotation, NIR operation, allocator or ABI.

## What the measurements establish

The [37 measurements](benchmarks/6502-loop-counters/calls.csv) compare
standalone MIR6502 and Mad Pascal 1.7.9. Each cell gives cycles from
routine entry through RTS, followed by routine bytes. Fixed pointers are
explicit source placements. Ordinary pointers can already occupy zero
page at the compiler's discretion. Bobs uses named mask and pixel
temporaries and matched table alignment.

| Work per call | MIR6502 | Mad Pascal | Pascal with fixed pointers | MIR6502 with fixed pointers | Assembly |
|---|---:|---:|---:|---:|---:|
| [Lander](../samples/reaction/lander.act#L84), XOR 12 × 4 bytes | 2,171 / 62 | 4,946 / 108 | 1,925 / 79 | 2,380 / 76 | — |
| [Boing](../samples/reaction/boing.act#L170), copy 52 × 12 bytes | 42,388 / 90 | 43,243 / 93 | 15,493 / 77 | 61,123 / 121 | — |
| [Unlimited Bobs](../samples/demoscene/unlimited-bobs.act), merge 16 × 3 bytes | 4,036 / 99 | 4,753 / 139 | 4,045 / 124 | 3,172 / 87 | 1,781 / 80 |
| [Plasma](../samples/demoscene/plasma.act), update 160 display-list addresses | 13,340 / 102 | 16,372 / 115 | 11,569 / 80 | 13,340 / 102 | 6,756 / 52 |

Two experiments separate the effects.

* **Keep the pointers fixed and vary the loop.** With both pointers
  fixed in zero page, Pascal's inner `FOR` keeps the column in Y and
  stores it once per row. Its `WHILE` updates memory. Boing goes from
  21,941 to 15,493 cycles and Lander from 2,453 to 1,925. The Pascal
  `FOR` tests with `CPY` and `BCS` at the top and returns via `INY` and
  `BNE`. This branch change contributes to the difference. Fixing either
  pointer alone leaves a memory counter.
* **Change only the Action! counter strategy.** In the earlier
  [hand-edited trials](benchmarks/6502-codegen-refresh/README.md#5-improve-loop-counters-independently-of-pointer-proofs),
  Lander with Y took 1,787 cycles in 58 bytes (17.7% fewer cycles),
  retaining the scratch store. Boing with X took 37,396 cycles in 84
  bytes (11.8% fewer cycles), retaining both address additions.
  The 13,696-cycle Boing trial is the target of the subsequent
  [native indexed access design](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#boing-selection-and-measured-alternatives).

Explicit placement alone is a poor selection rule. In the fixed Action!
Boing build extra pointer copies raise the cost from 42,388 to 61,123
cycles. In Bobs direct use of the fixed pair saves cycles even though
the column stays in memory.

## Where the decision belongs

Select from typed MIR and machine effects regardless of source loop
syntax. Reuse [counted-loop analysis](../src/mir6502/analysis/counted_loops.rs),
the [register selector](../src/mir6502/materialize/cfg.rs) and the
[counted-loop contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#counted-loop-facts-and-latch-selection).
The selector already tries X and Y, rewrites direct counter loads, uses
`UpdateReg` and can write the final value back. Its ordinary head-tested
path requires dead A on body entry. It also rejects indirect accesses
when the current disjointness test cannot exclude the counter. Both
restrictions matter for the measured loops.

Keep the [core order](../src/mir6502/materialize.rs). The existing
register selector runs before latch selection. The
[late pipeline](../src/mir6502/mod.rs) runs pointer retention afterwards.
Lander's direct XOR sequence becomes available only then. By this point
both blitters already enter the body directly and test the incremented
column on the backedge.

Reuse the register selector's checks for these rotated loops at the end
of [pointer retention](../src/mir6502/materialize/pointer_retention.rs),
after the [direct pointer selector](../src/mir6502/materialize/pointer_retention/direct.rs)
has considered the body. A loop can still qualify with both address
additions intact. A locally rejected counter leaves the pointer edits
in the proposal. The existing final placement, replay, verification and
cost checks govern acceptance of the complete proposal.

Use the existing MIR register, compare, branch, move, store and indexed
address forms. Keep the restrictions on
[live Y consumers](MIR6502_PSEUDO_MACHINE_CONTRACT.md#index-preserving-indirect-y-consumers).
In particular, an existing `FixedIndirectIndexedY` store can consume Y.
`LiveIndirectIndexedY` does not gain store support. Emission only encodes
the chosen operations and resolves layout.

## One counter across a loop

Initially extend eligibility for a canonical, proven-entered, unsigned
byte loop with a constant start, unit increment, one latch, one normal
exit and an exclusive constant bound representable in a byte. Require a
single entry and an acyclic body once the backedge is removed. Every body
path must execute the update exactly once. An inner loop can qualify
independently of its enclosing loop.

For start `s` and bound `b`, prove `0 ≤ s < b ≤ 255`. At body entry on
iteration `k` the carrier equals `s + k`. The update produces `s + k + 1`.
The comparison continues exactly when this value is below `b`. On normal
exit the carrier equals `b`. Derive these facts from the verified MIR
comparison and edges. In particular, an inclusive source bound need
not equal the value at exit.

| Boundary | Required proof |
|---|---|
| Preheader | The complete initial value reaches the first iteration. The old register value is dead. Preserve any required initialization store and live A or flags from the original guard. |
| Body and joins | Every use sees the same counter definition on every incoming edge. Account for explicit and implicit register reads, writes and clobbers, including addressing modes, scratch setup and terminators. |
| Latch | Replace the exact memory increment with `UpdateReg`. Compare the updated register with the original normalized bound. Preserve the branch condition and remap its flag producer. |
| Exit | Write the final value to its original home before any possible observation. Restore any other live state or decline the candidate. Verify the following row's entry independently. |

Keep existing handling of zero-trip guards, descending loops, full-range
loops, early exits and wraparound. In particular, an increment that wraps
to zero in a 256-iteration loop cannot by itself supply the observable
final value. The new path excludes calls, helpers, machine blocks,
volatile accesses, barriers, alternate entries and unmodelled effects.

## What can observe the counter

Apply the [storage access contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
to the byte whose stores would disappear.

1. Use [address control](../src/mir6502/analysis/storage_ownership/source_objects.rs)
   from the original verified MIR program, independent of placement
   permissions. Bind the owning routine, parameter or local and byte
   offset to the exact selected home. Require
   `compiler_controls_address` and an unambiguous mapping. Address-taking,
   fixed placement, exposed aliases and data or machine references rule
   out this extension. The same test applies to inline and ZP homes.
2. Account for every logical use and definition. An ordinary pointer
   access cannot observe that private byte by guessing its address. Limit
   this exception to that byte. The source and destination may overlap
   each other. Preserve their access count and order. The counter
   rewrite alone grants no permission to change addressing modes.
3. Check [physical observations](../src/mir6502/analysis/record_bases.rs)
   and the expanded instruction effects against the actual layout.
   Reject conflicting numeric accesses, ABI uses, scratch, wider accesses
   and overlapping live homes. Leave the home and its reservations intact.

An intermediate observation disqualifies the rewrite. A final observation
requires a store on the loop's exit edge, before control can join another
path. Honor `MirCountedLoop.final_value_observable`. Omit the store only
with proof that no path can read the value before redefinition, including
the next row, a caller or a later invocation. Action! locals persist.

## Choosing the register

**Lander uses Y directly.** The incoming A is live because the body
stores it to scratch and executes `TAY`. Use the reaching definitions and
[machine values](../src/mir6502/analysis/machine_values.rs) to prove A is
the current column on the first entry and on the backedge. Trace every
use up to redefinition on every path. Replace the scratch store in place
and consume the index directly. The [measured trial](benchmarks/6502-codegen-refresh/trials.py#L67)
has this inner loop, with symbolic names for the selected homes.

```asm
        LDY #0
loop    STY scratch
        LDA (source),Y
        EOR (dest),Y
        STA (dest),Y
        INY
        CPY #4
        BCC loop
        STY col
```

The scratch byte was `$E2` in this build. Keeping its write avoids a
separate proof that it is unobservable. A now holds the last XOR result
at exit and Y has advanced past the last index. Require the old values
to be dead or reproduce them. Reject unexplained A uses. Check each live
flag at each use, including the first iteration. Removing `TAY` can
change N and Z, `STY` sets neither, and `CPY` supplies C, N and Z while
preserving V. A matching branch alone proves too little.

**Boing uses X while both address additions remain.** Supply A with `TXA` at each of the two
address additions. Retain the additions, scratch writes, Y equal to zero
and original indirect accesses. Use `INX`, `CPX` and a final `STX`.
Check transfer flags and carry inputs to both additions. The 6502 has
no X equivalent of the post-indexed `(zp),Y` mode.

**Plasma tests branches and register conflicts.** Try X for the row and
change the absolute wave-table load from Y to X only if the index is
identical and the old Y value is dead. Y must still select display-list
offset 2 on both arms and 1 after the join. Check both incoming states.
The copied pointer at the joined store is a separate opportunity.

**Unlimited Bobs tests the limit of one counter.** The column restarts
every three bytes while the sprite index advances across all 16 rows.
First consider only the column, which controls the inner loop.
Defer simultaneous X and Y selection until a second induction proof
covers initialization, exactly one update on every path, byte wrap, row
transitions, register conflicts and both exit values. Keep the named
mask and pixel temporaries and the order of the table and bitmap reads.

## Direct pointer use is a separate choice

In Bobs the destination pair already occupies ZP. The compiler stages
the column in a temporary, copies both pointer bytes to `$AC/$AD` and
reloads Y. The fixed-pointer build loads Y from the column and uses the
pair directly. Removing six instructions saves 18 cycles per byte,
864 per bob and 6,912 on the first eight-bob draw (34,815 → 27,903).
Both counters still live in memory.

Use the [pointer operand rules](MIR6502_ADDRESS_GENERATION_DESIGN.md#pointer-operands-and-repeated-fields)
at each use. Require a complete, adjacent, nonwrapping ZP pair in ordinary
RAM and the same two bytes on every path from capture to use. Check both
lanes for intervening writes, including writes through a pointer that
can reach a fixed cell. An earlier snapshot may differ from a fresh read.
Prove discarded scratch writes, A and flag results dead or preserve them.
Recheck after row updates. No pointer is hoisted out of the loop.

The [original selector](benchmarks/6502-shared-index/README.md#why-boing-keeps-the-additions)
requires known RAM pages. Under the [native indexed access policy](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses),
ordinary copies may use the incidental bus reads of `(zp),Y`. Select
the pointer operands first, then consider Y for the column across
the whole row. Boing needs no page guard or special last iteration
to restore scratch. Keep X and the full additions when the operand
proof fails. Preserve live counter, register and flag results in both
forms.

## Selection and fallback

Compare the memory loop with at most two alternatives, one per register.
Use the already selected memory latch and pointer operations as the
baseline. Recognize the rotated form from its current edges, definitions
and test. Preserve first-entry state and the original exit edge. Leave
unrotated loops to the existing core selector.

Require a strict reduction in `estimated_routine_layout_bytes` and a
cycle saving for the proven trip count. Charge setup, transfers, all
body paths, taken and untaken branches, writeback and restoration.
Account for branch expansion and page crossings. Use conservative bounds
for unknown placement and compare corresponding paths. Prefer the
smallest qualifying form, breaking ties by cycles. Keep the existing
choice when the gain is uncertain.

Bind each candidate to typed sites, the routine generation and selected
layout. Apply the whole edit together, rebuild the CFG and liveness,
remap fused flag producers and verify the result. Discard stale facts
after any rewrite or placement change. Record the chosen register or
the first failed proof in selector diagnostics. Share the existing
measurement and replay for the whole proposal. Neither register choice
starts a placement retry or a separate emission.

## Acceptance criteria

* **Lander first.** Require shared Y, the ordered XOR accesses, preserved
  scratch and no per-byte access to `col`. Then test Boing with X and
  both additions intact. Compare against the [cart and standalone
  trials](benchmarks/6502-codegen-refresh/calls.csv), including crossing
  calls (Lander 2,184 → 1,800 and Boing 42,396 → 37,404). Report actual
  linked bytes and cycles separately from those targets.
* **Exercise both decisions independently.** Cover all four combinations
  of eligible and ineligible counter and pointer. Check Plasma's two
  arms and join, and Bobs' guard, shifts, row resets and eight-bob draw.
  Require identical visible writes, buffers, live registers, flags,
  stack and persistent state. Use [address-generation](../tools/vm-runtime-tests/tests/address_generation.rs)
  and [blitter VM tests](../tools/vm-runtime-tests/tests/reaction.rs)
  on both runtimes where supported. Check hardware bus traces separately
  for any changed addressing mode.
* **Prove fallback with small independent loops.** Include bounds around
  0, 1, 254 and 255, 256 trips, skipped loops, early exits, signed and
  non-unit steps, nested loops and a read after exit. Vary one edge's
  A value, index clobber or live flags. Test exposed and overlapping
  homes, a write to either pointer lane, observable scratch and calls.
  Check unaffected loops for size, timing and ZP regressions.

## Measurement scope

The [comparison data](benchmarks/6502-loop-counters/calls.csv) came from
the working tree based on `cfc8eb74` with experimental Action! demo
switches `ACTION_COMPOSITOR=1` and `ACTION_LMS=1`. Pascal used libraries
at `ca4ca990` and MADS 2.1.8. Bobs used the guarded compositor in the
full port. The other Pascal programs isolated the kernels. The table
excludes Plasma's raster code. These are ordinary RAM experiments.

* `fixed_zp=none` leaves placement to the compiler. Fixed Action! globals
  use `$F0/$F2`, Pascal absolute locals use `$E0/$E2`. The CSV separates
  single-pointer, global and additional fixed-local variants.
* Blits used `$7000 → $9000` and `$70FF → $90FE`, with separate overlap
  checks at offsets −1, 0 and +1. Bobs used `$1010` with sprite offset 64
  and `$30FE` with offset 128. Compare table offsets of `$0B` across
  builds. Pascal's default `$DF` adds 96 cycles to the first case.
  Plasma used list `$5400` and the low byte of `17 × row`.
* py65 1.2.0 counted CPU cycles with absolute `DEC` corrected to six.
  Inputs were in each compiler's calling convention. Counts include
  pointer copies inside the routine and exclude caller setup, interrupts
  and DMA. In Plasma two branches each cross a page 159 times, explaining
  the difference from the fixed-cost VM measurement (13,022 + 318).
