# MIR6502 implementation plan for indexed masked byte updates

23 December 2026 · Implemented · [Design](../../../MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md)
· [Generated results](../../../benchmarks/6502-loop-counters/README.md#generated-results)
· [Listing trials](../../../benchmarks/6502-loop-counters/masked-updates.csv)
· [Current loop results](../../../benchmarks/6502-loop-counters/README.md)

**Start by selecting `AND table,X` and `ORA table,X`.**
This change accounts for 4,608 of the 8,024 cycles saved in the eight-sprite
trial. Measure it with the table index still in memory. Then carry X
between rows and move the scratch write out of the loop. Each decision
needs its own proof and fallback.

Commit each of the seven slices with its tests and measurements. Keep
the work in MIR6502 and its 6502 emitter. Preserve Action! syntax,
SemIR, NIR, the ABI, home selection, frame reservations and the demo
defaults. Require both `enable_peepholes` and `enable_pointer_loop_retention`.
Exclude call-only retention and pointer promotion. Use typed MIR sites
and storage identities throughout. The sample names, addresses and loop
dimensions below belong only in tests and measurements.

## What to measure

Start from `81ddf61f`. Compare each change with the preceding slice and
the current compiler with Y carrying the column. Disabling loop retention
also removes earlier optimizations, so keep that build as a separate
correctness control.

| Milestone | Routine bytes | Sprite cycles | Crossing cycles | Eight-sprite draw | PAL / NTSC fps |
|---|---:|---:|---:|---:|---:|
| Current compiler | 84 | 2,884 | 2,889 | 25,615 | 25 / 30 |
| 4. Direct operands | 76 | 2,308 | 2,313 | 21,007 | 50 / 30 |
| 5. X across rows | 73 | 2,020 | 2,025 | 18,703 | 50 / 30 |
| 6. Scratch once on entry | 75 | 1,881 | 1,886 | 17,591 | 50 / 60 |
| 6. Alternative exit store | 79 | 1,886 | 1,891 | 17,631 | 50 / 60 |

At planning time only the first row was compiler output. The other
rows were targets from hand-edited listings at origin $8000 with both
tables at page offset $0B. Keep generated results separate. Record actual addresses, branch
crossings, selected homes, image size and the first failed proof for any
missed opportunity. A different layout can change the cycle counts.

## 1. Capture the current loop and its observable behavior

* Add a self-contained Action! fixture to the [VM address tests](../../../../tools/vm-runtime-tests/tests/address_generation.rs).
  Use two ordinary 256-byte arrays, a checked CARD copied to a local
  pointer, a variable starting byte and two named locals as in the
  [source example](../../../MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md#the-source-and-the-target).
  Choose a destination interval clear of the linked program on both
  runtimes. Also exercise the full demo limits in a high-origin build.
  Keep the existing unbounded `Merge` test and its exact access order.
* Extend `Accesses` to decode $3D and $1D as absolute-X reads. Watch
  the actual table and bitmap ranges for the guarded fixture. Compute
  expected addresses and values independently of the listing. Separate
  instruction-level accesses from dummy bus reads, which need explicit
  address-range tests in slice 3.
* Capture the selected attempt's MIR entering and leaving pointer
  retention, its listing and its map. Use the workspace Action!
  compositor in a temporary copy for timings. Record the exact source
  delta from the committed demo so later runs can reproduce the input.
  Keep ordinary regression tests independent of workspace files.

**Exit check.** On cartridge and standalone, verify the original mask,
pixel, bitmap read and bitmap store sequence, final bitmap and sentinels.
Reuse each compiled image for all 256 starting bytes. Include a crossing
row, both rejected pages, the last admitted address and a second call
with changed inputs. Check the stack, live machine state and final homes.
Reproduce the first row of the table before attributing any savings.

## 2. Support the two indexed operands end to end

Extend [verification](../../../../src/mir6502/verify.rs) of
`BinaryDirectIndexedByte` after home assignment. For absolute sources,
admit `And` and `Or` only with X, no carry input and ignored carry output.
Preserve the accepted add and fixed-indirect forms. Update the diagnostic
and [operand contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#post-materialization-mir).

Use the existing [absolute-X encodings](../../../../src/codegen/emitter.rs)
through [TrackedEmitter](../../../../src/codegen/tracked_emitter.rs) and
`emit_binary_direct_indexed_byte` in [MIR emission](../../../../src/mir6502/emit.rs).
Keep the relocatable 16-bit operand even for low addresses. Check the
[effects](../../../../src/mir6502/analysis/effects.rs), machine values, liveness,
printer, cost and listing paths. The operations read A, X and memory,
replace A and N/Z, and preserve X, Y, C and V. Do not emit a carry setup.

**Exit check.** Verify both opcodes from constructed MIR, including a
relocation and a base below $0100. Reject A or Y indexing for the new
forms, bad bases, carry dependencies and premature use. Test live carry
and overflow, N/Z consumers and existing indexed additions. No selector
produces the new forms yet. Require byte-identical baseline images.

## 3. Prove the loop shape and physical accesses

1. Extend [rotated-loop analysis](../../../../src/mir6502/analysis/counted_loops/rotated.rs)
   with a read-only description of one straight-line inner loop and its
   enclosing counted row loop. Recognize it **before** the Y rewrite
   replaces the memory latch. Reuse the inner loop as one region on the
   outer path. Record typed sites, bounds, entries, exits, the pair
   advance and the table index update. Keep X eligibility separate.
2. Recognize two absolute byte reads using one index, the two local
   definitions, optional column staging and a complete indirect
   read/AND/OR/store through the same pair and column. Bind operand roles
   to reaching definitions. Retain the old `column_y` match for other
   prefixes. Reject side entrances, bypasses, divergent definitions,
   calls, helpers, volatile operations, barriers and machine blocks.
3. Prove the dominating unsigned bounds on the copied word in current
   MIR. A high-byte guard followed by a reload needs the same source
   and unchanged lanes. Intersect the accepted edges and prove both
   rejected paths bypass all edits. The existing [call range projection](../../../../src/mir6502/analysis/address_ranges.rs)
   runs later and cannot supply this fact. Use checked wide arithmetic
   for the full bitmap span, including gaps and indexed bus reads.
   Preserve the final pointer increment without adding a row of accesses.
4. In the [physical map](../../../../src/mir6502/analysis/record_bases.rs), check
   both complete table extents with `contains_ordinary_global_range`.
   Check RAM backing separately for every possible bus address, including
   wrong-page reads below a table. Pass the active runtime from
   [materialization](../../../../src/mir6502/mod.rs) through selection and
   [preservation replay](../../../../src/mir6502/late_cleanup/preservation.rs).
   Keep `retention_ram_range` unchanged for pointers. Decline uncertain
   mappings, executable overlap, wrap of a physical range or an alias
   between the bitmap, tables, pair lanes and affected homes. Return
   separate facts for read reordering, counter ownership and scratch
   movement. A failed read-order proof can still allow X with locals.

**Exit check.** Test $1000 through $6BFF with maximum displacement 602,
last byte $6E59 and both rejected edges. Cover table bases $810B and
$820B in a proven RAM layout, a shorter array, an unsafe dummy read,
an intervening high-byte write, an alternate entry, a self-overwriting
pair and a changed map on replay. Test byte-index wrap separately from
address overflow. This slice must leave generated code unchanged.

## 4. Select direct AND/ORA while keeping the memory index

* Prove the three data reads can commute within one iteration. Require
  stable ordinary memory, no intervening conflicting access and no
  observable concurrent access. Preserve the two tables' relative order,
  the number of table and bitmap accesses and every bitmap write before
  the next iteration. Include the staging store and pointer fetches.
  Document this limited exception to the operand contract's read-order
  rule and test that unrelated operations still obey it.
* Resolve the named bytes with the original `CounterHomes` identities and
  current placement. Exclude address exposure, extra reads, persistent
  values and aliases on any exit or later invocation. Reuse
  [invocation lifetime facts](../../../../src/mir6502/parameter_homes/observations.rs)
  and [physical read checks](../../../../src/mir6502/late_cleanup/scoped.rs).
  Retain reader identity and site so only the exact consumed reads can
  be discounted. Check wider accesses, ABI, assembly, other owners of
  shared lanes and the entire indexed extent. A base-only read summary
  cannot prove disjointness. Keep both locals if either store matters.
* Extend the [rotated selector](../../../../src/mir6502/materialize/cfg/rotated.rs)
  inside [pointer retention](../../../../src/mir6502/materialize/pointer_retention.rs).
  Match the original Y-indexed prefix and plan its retargeting to X
  together with the column rewrite. Build the ordinary Y and direct
  operand alternatives from the same immutable routine after pointer
  edits settle. Preserve the per-byte X load, memory increment, staging
  store and row writeback. Extend `supported` and `rotated::disjoint`
  together so the new operands receive the same full indexed-range
  checks as the loads they replace.

**Exit check.** Require the guarded fixture to execute bitmap read,
mask read, pixel read, bitmap store in that order. Check the original
order with an unbounded destination, a persistent mask, an address-taken
pixel, a physical reader or an unsafe table. Test a shared lane that
has a valid lifetime proof and one that lacks it. Measure the direct
operand saving independently and run the PAL frame test.

## 5. Carry X through the inner loop and then across rows

Resolve the index through `CounterHomes` independently of the column.
Prove one dominating initialization, one byte increment per update and
no other observations of the delayed index store. At zero-based row
`r` and column `c`, X must equal `(start + r * width + c) mod 256`
and Y must equal `c`. Keep the Y comparison as the sole inner test.
Replace the index increment in place with `INX`. Update the
[loop contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#counted-loop-facts-and-latch-selection)
as the X and scratch choices become legal.

Consider a load and writeback per row when X cannot cross the row
transition. For the full nest, load X at the original initialization
after the guard and save it once on the sole normal exit. Preserve the
row counter, Y writeback and both lanes and carry of the pointer advance.
Try both X lifetimes with named locals retained as well as direct operands.

Extend `exits_preserved` to check a **changed value** of an already
clobbered X. The old loop leaves the last index and the new one leaves
the next index. Require deadness or exact restoration at successors,
direct callers, tail calls and forwarding callers. Decline unresolved
escapes. Check entry state, live A, Y and flags on all affected paths.

**Exit check.** Verify all 16 resets of Y and the final index advanced
by 48 modulo 256. Test a skipped increment, a clobber between rows,
an extra index read, a live outgoing X and a consumed flag. Exercise
row-only, full-nest and memory fallbacks. Reject the measured one-byte
growth of row-only X with locals. Keep direct operands when X fails.

## 6. Preserve the last scratch value once per sprite

Match a repeated store of Y to one staging byte in a fully entered,
zero-based nest. Prove the final value is `width - 1` on every normal
exit. Check for intervening readers and writers across the whole moved
interval, including physical aliases, shared lanes, pointer fetches,
wider operations and asynchronous observers. Keep the final physical
write even when the virtual temporary is dead.

Prefer one write after the guard and before a load that replaces A and
N/Z. Otherwise try a write on the normal exit with exact restoration of
live state. Charge the row reload and compare when needed. Fall back
to the per-byte write. Do not introduce the scratch-free listing trial.

**Exit check.** Check width one and three, no staging byte, a reader
between iterations, a conflicting row write, a live exit comparison,
an overlapping sibling home and rejection before entry. Verify the last
value, unchanged scratch on rejected calls and the next invocation.
Compare entry and exit placement in the generated listing.

## Selection rules for slices 4–6

* Bound the search to two expression forms and three X lifetimes. Keep
  the best legal scratch placement for each combination. Share one set
  of CFG, machine, range and observation facts per unchanged input.
  Request whole-program evidence lazily after the cheap shape check.
* Use the [operation costs](../../../../src/mir6502/rewrite/posthome.rs) and
  routine layout estimate in the selector. Resolve changed ZP and
  absolute operands on the selected map.
  Charge setup and exit once, row transitions per row, and inner work
  per byte. Include restoration, branch expansion, taken edges, page
  crossings and pointer carry. Cancel only identical costs. Reject
  unknown savings. Require fewer bytes and cycles than the memory loop
  and a cycle win without growth over today's Y form. Rank by conservative
  cycles saved, then bytes and stable rule order. Test the 75-byte win
  over 73 bytes, a losing short loop and a crossing branch. Leave the
  existing ranking intact for other loops.
* Apply one complete choice, remap fused producers and rebuild facts
  before another edit. Keep the verifier, frame, callee and linked cost
  checks. Replay from the original routine on the proposed map and
  after later placement changes, including [resumed compilation](../../../../src/mir6502/preparation.rs).
  Reject stale sites, bindings or a changed winner. A local failure
  keeps weaker legal choices available. Failed final validation restores
  the transaction input. Avoid per-choice emissions or placement trials.
* Trace the operand choice, X lifetime, scratch site, estimated deltas
  and first rejected proof. Count each loop once in the selected attempt.

## 7. Qualify generated code and publish results

1. During development use the affected library tests, [pointer selector tests](../../../../src/mir6502/materialize/pointer_retention_tests.rs),
   [loop consumer](../../../../tests/mir6502_loop_consumer.rs), [pointer retention](../../../../tests/mir6502_pointer_retention.rs),
   [late cleanup](../../../../tests/mir6502_late_cleanup.rs) and the VM targets
   `address_generation`, `pointer_retention` and `reaction`. Exercise both
   runtimes, each gate off, both on, call-only mode and stale replay.
2. Before enabling the change, run the full affected MIR6502 and 6502
   VM suites including ABI checks and the [MADS oracle](../../../../tools/check-mads-listings.sh).
   Reassemble plain and annotated guarded fixtures at $3000 and $41C7
   with disjoint data ranges and compare to direct builds. Normalize
   host text before instrumentation and exercise LF and CRLF through
   the real path. Preserve binary and ATASCII bytes.
3. Repeat the [previous qualification](../../../benchmarks/6502-loop-counters/README.md#qualification)
   for Lander, Boing, Plasma, the 28 images, seven kernels and compiler
   work including TN and Mr. Robot. Investigate unrelated changes in
   code, timing, ZP allocation, analysis, emissions or placement trials.
4. Repeat the [four-effect Atari800 run](../../../MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md#evidence-and-acceptance)
   with unedited compiler output. Check all shifts, the complete bitmap
   and guard bytes before timing. Use the actual linked VBI location.
   Report one- and two-blank intervals over 5,100 samples per system,
   including any longer active gaps. The eight-sprite goal is one
   publication per active blank on PAL and NTSC. Publish the generated
   measurements and reproduction inputs beside the listing trials.
   Keep assembly as the demo default pending a separate decision.
