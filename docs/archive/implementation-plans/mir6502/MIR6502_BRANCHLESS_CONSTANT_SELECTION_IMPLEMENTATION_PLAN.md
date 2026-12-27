# MIR6502 implementation plan for branchless conditional constant selection

23 December 2026 · Implemented · [Generated results](../../../benchmarks/6502-loop-counters/README.md#branchless-conditional-constant-selection)
· [Machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#branchless-conditional-constant-selection)

**Replace a branch between two constant stores with at most one
logical operation and a single store.** Keep the readable Action! `IF`. In
Plasma this brings the display-list updater within the measured NTSC
deadline while retaining the row in X. The scanline raster kernel and
the demo's assembly default stay unchanged.

Commit each of the five slices separately with its focused tests.
Keep this in MIR6502. Use existing byte operations, storage identities
and emission. Preserve SemIR, NIR, the ABI, home assignments and frame
reservations. No sample names, addresses or loop dimensions belong in
the selector.

## Evidence and target

Start at `28ff560c`. The [committed demo](../../../../samples/demoscene/plasma.act)
uses assembly. The experimental Action! routine computes
`pixels=wave(row) RSH 2`. Odd values select $61 for `lms(2)` and even
values select $60. It then writes `pixels RSH 1` to `lms(1)` and
advances the pointer by three.

The measurements compare the assembly control with the workspace
variant using `ACTION_LMS=1`, standalone at $3000. The last row is a
hand-edited MADS listing of compiler output. The generated code reproduced
this target. Each timing covers all 160 rows, from entry through RTS.

| Updater | Routine bytes | CPU cycles | PAL / NTSC updates per second |
|---|---:|---:|---:|
| Assembly control | 52 | 6,756 | 50 / 60 |
| Current Action! | 89 | 9,662 | 50 / 30 |
| Branchless listing trial | 78 | 9,022 | 50 / 60 |

Atari800 reached the NTSC raster sync check on lines 37–39 in the
current Action! build. The kernel deliberately skips the lead pair
beginning on line 36 if setup reaches it too late. The trial reached
line 32 on every measured update. It saved 640 cycles on the reference
input and crossed the frame deadline. The timing margin is specific to
this layout, emulator and OS.

### Selection rule

Let `m` be a nonzero byte with exactly one bit set. After `AND #m`,
A is either zero or `m`. Let `c0` and `c1` be the constants stored on
the zero and nonzero paths respectively, derived from the actual
branch edges. Require `c0 XOR c1 = m`.

| Condition | Replacement after the original AND | Example |
|---|---|---|
| `c0 = 0` | Use A directly | $00 / $04 with mask $04 |
| `c0 AND m = 0` and `c0 ≠ 0` | `ORA #c0` | $60 / $61 with mask $01 |
| `c0 AND m ≠ 0` | `EOR #c0` | $14 / $10 with mask $04 |

XOR toggles exactly the selected bit. OR gives the same answer when
that bit is clear in the base. Preserve the original mask, its input
and every preceding use of A. Defer equal constants, multiple tested
bits, shifts to a different bit position, arithmetic with carry, word
results and general conditional expressions.

## 1. Capture both compiler shapes and the timing control

* Extend [the 6502 VM address tests](../../../../tools/vm-runtime-tests/tests/address_generation.rs)
  starting with `rotated_row_counter_preserves_both_arms_and_crossing_writes`.
  Keep the exact ordered access oracle. Add a small direct assignment
  fixture with normal and reversed constants, a high-bit mask and
  consecutive decisions. Cover a join with a following statement and
  one ending in a return. Use both cart and standalone.
* Save the selected MIR before and after pointer retention, the final
  listing, map, linked size and compiler work. Follow the trace's
  `final_snapshot` and parent selections. Use the actual routine ID
  or internal name for `--trace-routine`. Display names can differ.
* Make the experimental updater reproducible from a clean checkout.
  Follow the [temporary input generator](../../../benchmarks/6502-loop-counters/action_compositor.py)
  pattern, including the list-select mask, high-byte-first conditional
  and increment by three. Validate the generated input against the
  workspace version before using it as a control. Keep the two
  assembly routines available for comparison.

**Exit check.** Reproduce the 89-byte routine and verify the row still
uses X. Both runtimes currently have the following typed shape after
pointer retention. The two high-byte arms contain `LoadImm A` followed
by `StoreIndirect` with offset 2. That store prepares Y implicitly.
The low-byte store at the join uses a different MIR form. Preserve
the local `pixels` store before the mask and its reload at the join.
A source-level rewrite using OR lost the X loop in the experiment.

## 2. Recognize and prove a complete diamond without changing output

Add a read-only query under [MIR6502 analysis](../../../../src/mir6502/analysis).
Return a proof tied to one immutable routine generation. Record the
test, exact operation sites, zero and nonzero arms, join, shared store,
mask, constants and replacement. Use [CFG identities](../../../../src/mir6502/analysis/cfg.rs)
and typed operands throughout.

1. Require adjacent byte `Binary And` on A with an immediate mask and
   an unsigned flag-producing `Compare` of A with zero (`Eq` or `Ne`).
   Require no carry input and ignored carry output on the AND.
   The terminating `FusedCompare` must reference that exact final
   comparison. Map `ZSet` and `ZClear` to the correct edges. Reject
   stale producers, ambiguous flag sources and all other predicates.
2. Require distinct reachable test, arms and join. Each arm has only
   the test as predecessor, holds exactly two operations and jumps to
   the same join. Require plain edges, no block arguments or parameters
   in the affected region, no secondary entry or external reference to
   a removed block, and only the two arms entering the join. The test
   may itself be a loop header. Preserve its incoming edges.
3. Both arms load one byte constant into A and issue the identical
   typed store from A. Admit ordinary direct byte stores to the same
   object and offset, and `StoreIndirect` through the same complete
   fixed ZP pair with `IndirectIndexedY` and the same byte offset.
   Validate pair placement and extent. Reject live, paged or scaled Y,
   unresolved homes, explicitly volatile or hardware stores, and
   extra reads, writes, calls, helpers, barriers or machine operations
   in either arm. Physical address equality alone cannot equate stores.
4. Prove the same A, X, Y, stack and observable flags at the join.
   Logical immediates reproduce the selected byte's N/Z and preserve
   C/V. The [tracked emitter](../../../../src/codegen/tracked_emitter.rs) can
   omit `CMP #0` after AND. [MIR effects](../../../../src/mir6502/analysis/effects.rs)
   conservatively clobber C for that compare. Require C dead before use
   on all successor paths in the first version. For indirect stores,
   account for Y preparation and any suppressed reload. Require N/Z
   dead wherever the last flag writer could differ. Check live returns
   and caller-visible summaries. Decline missing facts.

**Exit check.** Exhaustively compare the byte rule with the original
choice for all input bytes, eight one-bit masks and every compatible
base, including both branch polarities. Mutate one precondition at a
time, including a skipped store, swapped edges, differing offsets,
aliasing but distinct homes, a second predecessor, live carry and a
stale generation. Require byte-identical compiler output.

## 3. Build and cost the atomic CFG rewrite

Implement a routine transaction alongside [CFG selection](../../../../src/mir6502/materialize/cfg.rs).
Use the [predicate transaction](../../../../src/mir6502/rewrite/predicate_abi.rs)
as a model for checking the complete change. A single-block operation
splice cannot certify the removed edges.

* Keep the test prefix through AND. Replace the compare and branch
  with the chosen byte `Binary Or` or `Binary Xor` on A when needed,
  with no carry input and ignored carry output. Append one copy of the
  original store, jump to the existing join and remove only the two
  private arms. Preserve surviving IDs, order, references and the join
  body. Apply nothing if the proof no longer matches.
* Preserve the pointer fetch, the number and order of all data accesses
  and the original high-before-low order. An indirect store still has
  unknown write effects. No memory operation crosses it. Preserve the
  X increment, comparison, pointer advance with carry and exit writeback.
* Use the [operation costs](../../../../src/mir6502/rewrite/posthome.rs) and
  CFG layout estimates. Start with contiguous test, arms in either
  order, then join. Charge the real fallthrough, jump or folded return,
  possible branch expansion, page crossings and implicit `LDY` instructions
  on each path. Give no credit for
  removing a zero compare that can already disappear. Require a byte
  saving and a cycle win on each original path. Reject uncertain costs.
  For Plasma, the 17 bytes after AND through the high store become six.
  The zero path saves three cycles and the nonzero path saves five
  on the reference layout. The input exercises each path 80 times.
* Rebuild CFG and machine facts after each accepted change. Use stable
  traversal order and bound progress by the number of removed branches.
  Leave the production gate off for this slice.

**Exit check.** Verify direct and indirect candidates, adjacent diamonds,
an enclosing loop, an immediate return, nonconsecutive IDs, a branch at
the displacement limit and a losing layout. Inject a failed validation
and require the original routine intact. Check exact emitted instructions
using the existing [6502 emitter](../../../../src/mir6502/emit.rs).

## 4. Integrate once after counter and pointer selection

Add `enable_branchless_constant_selection` to [MIR6502 configuration](../../../../src/mir6502/passes.rs)
under `enable_peepholes`. Keep it off by default until qualification.
Schedule it at the end of [finish_materialization](../../../../src/mir6502/mod.rs),
after word-load sharing and before emission preparation. This preserves
the diamond needed by [rotated X selection](../../../../src/mir6502/materialize/cfg/rotated.rs).
Direct assignments remain eligible with pointer retention off.

* Use a cheap typed shape check before cloning, constructing whole-program
  facts or requesting measurements. Batch eligible routines in one
  [late proposal](../../../../src/mir6502/late_rewrite.rs). Reuse the selected
  input's cached measurement. Allow one combined proposal measurement
  per eligible attempt, with no emission per diamond, new placement
  trial or rematerialization. Roll back the batch on final failure.
* Follow [word-load sharing](../../../../src/mir6502/materialize/word_load_sharing.rs)
  for verification, unchanged frames, entry dependencies, callee
  summaries and linked cost. Require smaller packaged output and no
  affected routine growth. On rejection retain the incoming optimized
  program, including the earlier X and pointer decisions.
* Add a family and validator to [preservation replay](../../../../src/mir6502/late_cleanup/preservation.rs).
  Reconstruct the same winners from the original input on the proposed
  map and after later placement changes. Exercise [resumed compilation](../../../../src/mir6502/preparation.rs).
  Replay uses no emission. Report selected and declined sites, reason,
  mask, polarity, operation and cost. Count selected sites once on the
  winning attempt. Update the machine contract and trace tests.

**Exit check.** Exercise the master and feature switches independently,
pointer retention on and off, call-only retention, both runtimes, changed
bindings, stale replay and failed linked cost. Check that unrelated
programs incur no new emissions or placement trials. Inspect the final
Plasma loop for `AND #$01`, `ORA #$60`, Y offset 2 and a single high
store, followed by the unchanged low-byte computation.

## 5. Qualify, publish and enable

1. Compare gate-off and gate-on execution on both runtimes. For all
   256 wave bytes and both lists, verify 160 input reads, 320 ordered
   writes, complete lists and guards, stray list-select bits, a pointer
   carry, final homes, live registers, flags and stack. Also compare
   the assembly control's final bytes. It writes the two lanes in the
   opposite order. Exercise LF and CRLF through real instrumentation
   and rebuilt fixtures. Preserve binary and ATASCII bytes.
2. Use the [CPU measurement conditions](../../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#measurement-scope)
   with the low byte of `17 × row`. Reassemble plain and annotated
   listings with the [MADS oracle](../../../../tools/check-mads-listings.sh)
   at $3000 and $41C7. Compare each with direct output. Publish actual
   bytes, cycles, addresses and page crossings separately from the trial.
3. Run unedited standalone output in Atari800 7.3.1 with XL AltirraOS,
   BASIC off, normal DMA and refresh 1. Isolate HOME, configuration
   and working directory as in the [Bobs runner](../../../benchmarks/6502-loop-counters/measure_masked.py).
   Break at the first compare after the VCOUNT load in `Raster`, using
   the linked listing. Capture scanline, A and the three-byte RTCLOK
   for 1,026 entries per TV system. Discard the first entry and count
   all 1,024 tick deltas modulo the clock width. Require all ones on
   PAL and NTSC and report the latest sync arrival. A CPU estimate
   alone cannot establish the deadline.
4. Enable the optimized default once the checks pass. Run the full
   MIR6502 library and integration targets, 6502 VM suite, ABI and
   opt-in MADS checks with that default. Repeat the [image, kernel and
   compiler work comparison](../../../benchmarks/6502-loop-counters/README.md#regression-checks)
   against the baseline. Explain every changed image and keep Bobs,
   Boing and Lander timings covered. Publish reproduction inputs and
   results beside the loop measurements. Any switch of the demo default
   is a separate decision.
