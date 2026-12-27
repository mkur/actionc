# MIR6502 loop layout with the entry test preserved

Implemented · 24 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_LOOP_LAYOUT_IMPLEMENTATION_PLAN.md)
· [Loop audit](benchmarks/6502-loop-layout/README.md)
· [Qualification](benchmarks/6502-loop-layout/qualification.md)
· [Guard page costs](benchmarks/6502-displaced-stores/release/README.md#loop-guards-under-the-speed-goal)

**Pay for one unconditional jump on entry instead of one on every
iteration.** Place the body immediately before the existing test. Enter
through that test, fall through to it after the update, branch back to
the body on continuation and fall through on exit. Keep every control-flow
edge, operation and machine-state dependency. Require the same linked size
and a cycle advantage at the selected origin.

## Why block order deserves its own decision

The [register carrier](../src/mir6502/materialize/cfg.rs#L1044) already
keeps BSORT's index in X. Its `CPX` header no longer matches the
[memory-based latch selector](archive/implementation-plans/mir6502/MIR6502_COUNTED_LOOP_LATCH_RELAXATION_PLAN.md).
The sieves have computed starts and variable word strides, outside the
[dynamic word loop](archive/implementation-plans/mir6502/MIR6502_DYNAMIC_WORD_INDEX_LOOP_PLAN.md) contract.
All three still end each iteration with a three-byte `JMP`.
[Existing block layout](../src/mir6502/materialize/cfg.rs#L61) prefers
strictly fewer control bytes. Moving that jump to entry ties on size.

The audit ran equivalent native programs through Oscar64 and Mad Pascal.
Both put the sieve tests at the bottom. Both retain an entry test for
SIEVE1899, where **11,790 of 18,990 entries execute no body**. Oscar64
enters BSORT directly. Keeping its test in our trial still paid, and
removing it actually cost another 29,845 cycles on cartridge through a
change in branch placement.

| Layout alone at `$2000` | Entries | Body trips | Standalone cycles saved | Cartridge cycles saved |
|---|---:|---:|---:|---:|
| BSORT inner sort | 254 | 64,516 | 128,524 (6.28%) | 64,262 (3.14%) |
| SIEVE1028 marking | 240 | 146,490 | 438,750 (5.55%) | 438,750 (5.55%) |
| SIEVE1899 marking | 18,990 | 150,020 | 243,070 (1.74%) | 393,090 (2.82%) |

These are assembled experiments at `17539e64`, measured inside the
procedures with page penalties and excluding fill helper bodies. The
[wider survey](benchmarks/6502-loop-layout/screen.csv) found 50 short
backward jumps to comparisons across 12 of 16 programs. Eligibility and
execution frequency still need checking. All five Bobs sites are setup,
and the two Mr. Robot sites account for at most 0.26% of four-enemy
practice cycles even if their jumps disappear for free.

## A permutation of existing MIR blocks

Use the selected, verified MIR6502 routine and its
[CFG](../src/mir6502/analysis/cfg.rs) and
[dominance](../src/mir6502/analysis/dominance.rs) facts. Identify blocks
by routine and block ID. The letters below describe roles in one contiguous
part of the existing order.

| Role | Required control flow |
|---|---|
| P, entry | A single outside predecessor with an unconditional edge to H, currently falling through |
| H, header | One short native conditional test with successors B and E, reached only from P and L |
| B … L, body through latch | H dominates the body. Every path reaches L exactly once before returning to H by an unconditional jump. B and L may be the same block |
| E …, exit | The existing exit and, if moved, its contiguous continuation up to the body |

| Original order | Original taken branch at H | Proposed order |
|---|---|---|
| `P H B … L E` | Exit, as in BSORT | `P B … L H E` |
| `P H E … B … L` | Continue, as in both sieves | `P B … L H E …` |

P ends in `JMP H` in both proposals. Preserve the then and else targets
and the exact flag producer. The normal emitter chooses the branch sense
from the next block. On a zero-trip entry P still executes H and leaves
by E. On every other path H runs once before the body and once after
each update, including the last. A, X, Y, flags, reads and writes thus
reach the same consumers in the same order. This argument works for a
zero-trip loop, any counter width and a variable step. No memory access
moves across another operation on an executed path.

* Start with a single native flag test or fused comparison and a straight
  body or one conditional region that rejoins at the update. Keep the
  body in its existing order. An enclosing loop is fine. Exclude another
  loop inside the body, side entries, early exits, additional backedges,
  composite conditions and unresolved block arguments.
* Keep the routine entry, prologue and code outside the interval in place.
  An exit block can have another predecessor, as when a sieve skips a
  composite. Account for that incoming branch, including its displacement.
  Preserve every fallthrough except the three deliberate changes at P,
  H and L. Reject an exit continuation that would acquire a new transfer.
* Exclude calls, machine blocks, barriers, embedded data and pinned or
  independently addressed code in the moved region. Reject unknown
  transfers, unmodeled instruction sizes and observable code references.
  Ordinary indexed stores can stay in place within their blocks.
* Preserve block IDs, operation indices, fused producer references, edge
  arguments and source spans. Leave previously selected latches, counter
  writebacks and first-entry repairs intact. Keep the existing rules for
  skipping a test or changing an update. SemIR and NIR are unchanged.

## Profitability at the linked address

Compare paths through the same edges in the two layouts. Count an
absolute jump as three cycles. A relative branch costs two when it
falls through, three when taken and four when taken across a page.
Use the PC **after** the two-byte branch for both page and displacement
checks. A relative displacement must be in `−128..127`.

Let **F** be the extra cycles on an empty entry, including P and H's
exit edge. Let **G** be the least saving for one continuation through
H, the body and L back to H. Include branch changes inside expanded
operations as well as MIR terminators. For a conditional body take the
less favorable path. Reject a new page penalty outside these paths
except for the [single guard](#guarded-loops-under-the-speed-goal) allowed by `-O3`.
A skip inside a word update in P that used to end at H still ends at
P’s terminator, now the entry jump. A skip to the old jump at L now
reaches H. Preserve the logical targets even when offsets coincide.

For `n` trips the lower bound on cycles saved is `n × G − F`. With
unchanged body costs this also predicts total savings over many entries
as `trips × G − entries × F`.

| Case | F | G | Explanation |
|---|---:|---:|---|
| BSORT standalone | 2 | 2 | The exit becomes cheaper and continuation now takes the branch |
| BSORT cartridge | 1 | 1 | The old exit and new continuation both cross a page |
| SIEVE1028 both runtimes, SIEVE1899 cartridge | 3 | 3 | Branch direction changes but the taken outcome stays the same |
| SIEVE1899 standalone | 3 | 2 | The new taken continuation crosses a page |

For example, standalone SIEVE1899 saves
`150,020 × 2 − 18,990 × 3 = 243,070` cycles. The raw VM omits the page
penalty and reports 393,090. Its outer scan is a useful rejection case.
Moving that test pushes an unrelated branch out of range, adds three
bytes and loses 4,881 cycles standalone.

**Selection policy.** Require positive G. Decline loops known to run at most
once. Use an exact count or a proven minimum of at least two iterations
when available and require a strict saving. With an unknown count, require an
indexed memory access in the emitted body. Also require the loop to
pay back by the second trip (`2 × G > F`) and cost at most three extra
cycles on an empty entry. Two is the first trip count that can amortize
one entry jump over multiple updates.

The indexed memory requirement limits the scope of the heuristic.
It covers scans and marking passes. It excludes unbounded scalar
reductions such as repeated subtraction, where the entry test can
dominate execution. Indexed access alone establishes no trip count.
Empty and single-trip entries can still regress. Report unknown counts
separately. Never use benchmark names, trace visits or a guessed count
as a proof.

### Guarded loops under the speed goal

A conditional immediately before P can fall through to P or branch
around the entire loop. Moving the exit can make this branch cross
a page when taken. A bypass pays no entry cost and executes no body.
For a one-cycle increase on the bypass, the saving across multiple
visits is at least `trips × G − entries × F − bypasses`. Count an
empty loop as an entry. Count a skipped loop only as a bypass.

Allow that cost only for the speed goal, under all of these conditions.

* One native relative branch ends exactly at P. Its MIR terminator
  has one plain edge to P and one to a block in the moved exit strip.
  The block must be the exit or a join reached from it by consecutive
  unconditional fallthroughs. Check both the MIR identities and the
  linked addresses. Keep the veto on every other new outside penalty.
* Require an indexed body and the usual profitability checks. In
  addition require `2 × G − F ≥ 1`. Two trips must save at least the
  cycle that one bypass costs. A stream of mostly skipped loops may
  still lose time. This is a speed heuristic with unknown frequencies.
* Record the guard PC. Check the actual branch, destination, reach and
  page delta after finalization. Reject the group if the measured cost
  appears on another edge or disappears. Keep the normal byte, fixup
  and storage checks. Report bypass cost separately in the trace.

The default and size goals continue to require zero new page penalties
outside the priced loop paths.

## Selection and rollback

Make the decision once in MIR6502, on the executable returned by
[`select_image`](../src/mir6502/mod.rs#L742), before publishing the final
artifact. This lets existing inlining, register, placement, cleanup and
helper decisions settle first. Leave their size comparisons and the
general reverse-postorder tie rule unchanged. Apply the same policy in
both runtimes under optimized code generation.

1. Retain the winning image as the control. Carry the minimum private
   evidence from its ordinary [final emission](../src/mir6502/emit.rs#L51)
   for block ranges, terminator locations and storage placement. The
   [executable](../src/mir6502/preparation.rs#L113) owns these facts
   independently of tracing. Never parse an assembly listing or repeat
   emission to recover the control.
2. Predict the alternative using those lengths, moving the three-byte
   jump from L to P. Check all affected branches, including branches
   inside word updates, branches into the interval and branches across
   it. Keep single short branches short. Skip ambiguous encodings.
   Consider each header once in stable routine and block ID order.
   Select disjoint intervals with independent affected edges. Keep the
   original order on a tie or conflict.
3. If any survive, permute a copy of the selected MIR and run normal
   verification, layout, relaxation, fixups and physical checks **once
   for the group**. No candidate means no extra emission. Never restart
   placement or run a whole-program trial per loop. Respect the
   [evidence lifetime](MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md) of each
   program and origin. Emission only encodes and reports the chosen MIR.
4. Require the same payload and XEX sizes, routine boundaries, storage
   layout proof, zero-page assignments, helper bindings, machine ranges
   and protected addresses. Match operations and successors by ID.
   Allow only the intended control transfers and their fixups to differ
   after accounting for block movement. Recheck each saving at the actual
   relaxed addresses. A failed check, unavailable proof or failed optional
   trial restores the complete control. Preserve genuine baseline errors.
   Publish the winning MIR, maps, relocations, listing and trace together.

## Independent follow-ups

The [register-value reuse design](MIR6502_REGISTER_VALUE_REUSE_DESIGN.md)
covers the first two opportunities. Keep these decisions separate from
layout and measure against the selected order so that changed page costs
are counted once.

* **Reuse A.** The [indexed compare](../src/mir6502/emit.rs#L5993)
  leaves one byte in A. Dropping the swap reload saved 129,540 cycles.
  Prove the same index and ordinary repeatable read on every incoming
  path. A reload sets N/Z from the byte while the compare sets them from
  the difference. Require dead or equivalent flags. Preserve observable
  reads and the swap temporary's stores.
* **Reuse zero and Y.** The [paged address expansion](../src/mir6502/emit.rs#L4972)
  can leave A zero and Y equal to the index low byte. Expose guaranteed
  register and flag results to MIR6502. Suppressing the second zero load
  and using `TYA` saved 439,470 and 450,060 cycles in the two sieves.
  The latter needs proof that the indirect store cannot change the index.
  Decline volatile reads, alias uncertainty and intervening clobbers.
* **Defer pointer initialization motion.** Moving the zero pointer byte
  to entry changes scratch lifetime and writes it even on empty paths.
  Require [scratch ownership](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)
  across every path, disjoint writes and evidence beyond the two sieves
  before extending pointer retention.

## Qualification

Compare enabled and disabled builds on both runtimes. Exercise both block
orders, empty and one-trip entries, many trips, variable strides, both
swap paths, live flags, shared exits and rejected control flow. Check
relative branch limits on both sides, page boundaries and a neighboring
branch forced long. Verify that rollback and disabled output reproduce
the control byte for byte.

Use the [audit oracles](benchmarks/6502-loop-layout/measure.rs) on freshly
compiled images, including every swap, ordered mark, bitmap, result,
guard and stack check. Keep the historical listing probes as independent
controls. Compare linked cycle counts with a page-aware emulator. Check
MADS round trips and re-origining. Rebuild the 30-image matrix and report
selected sites, rejection reasons, code sizes, runtime cycles, compiler
emissions, inner probes and host time, especially for TN and Mr. Robot.
Require the three measured inner loops to improve on both runtimes at
`$2000`, no image growth and investigation of any other measured slowdown
before enabling the heuristic.
