# MIR6502 implementation plan for pointer retention across zero-page reads

Implemented · 26 December 2026 · Atari 6502 · Cartridge and standalone
· [Destination address audit](../../../benchmarks/6502-address-across-calls/README.md)
· [Pointer retention](../../../MIR6502_POINTER_RETENTION_PLAN.md#implemented-boundary)
· [Machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#L592)

**Let the existing redundant-setup check remember a captured pointer
across a native byte add or subtract that reads a named zero-page byte.**
Preserve the read, its position and every arithmetic effect. Use the
existing call, liveness, placement and cost proofs to decide whether
the later pointer setup can disappear.

## Delivery record

* `d944d2f0` records the [control audit](../../../benchmarks/6502-address-across-calls/README.md)
  and this plan.
* `cd0e6d65` confines retention to the setup query and tests the transfer,
  boundary conditions, native encodings and carry chains.
* `9c94a7a2` covers physical clobbers, liveness, replay, cleanup and
  [execution](../../../../tools/vm-runtime-tests/tests/pointer_retention.rs#L451).
* The [release qualification](../../../benchmarks/6502-pointer-retention-zp-read/README.md)
  confirms all 126 image comparisons and the eight TN workloads. It is
  the third slice and changes documentation and measurement scripts only.

## Evidence and scope

The [two assignments in TN](../../../../samples/tn/modern/TN.ACT#L420) read and
write different indices of the same array. In the control build the compiler saves the two
destination base bytes before computing the source index. A subtraction
reads [`i` at `$E0`](../../../../samples/tn/modern/LIB.ACT#L21) and clears both
saved origins. The subsequent load puts the base in `$AC/$AD`.
[The call](../../../../samples/tn/modern/LIB.ACT#L213) preserves the pair, but
the compiler can no longer prove that reloading the saved base would
give the same two bytes. See the [before and after facts](../../../benchmarks/6502-address-across-calls/facts.csv).

The audit changed a shared tracker and accepted a broader set of binary
operations. Limit production use to the current block while checking a
redundant setup. Addition and subtraction share an explicit carry
contract and a direct, read-only 6502 memory operand. Subtraction is
the measured case. Include addition with its own positive test.
Leave logical operations, shifts, wider arithmetic, ordinary loads,
raw addresses and other storage classes for separate evidence.

Keep the current MIR6502 configuration gates and all optimization goals.
No new pass, command-line option, emitter strategy, ABI, callee summary,
SemIR or NIR change is needed. Keep the audit switches, forced edits,
routine names and site numbers out of the compiler.

## Delivery

Commit each slice separately. Use the unchanged compiler at `0338ccab`
as the control. Keep the [audit sources and tables](../../../benchmarks/6502-address-across-calls/REPRODUCE.md)
available independently of the compiler commits.

### 1. Retain the captured base during the setup check

* In [`ResidentFacts::redundant_setup`](../../../../src/mir6502/analysis/record_bases/retention.rs#L898),
  opt into the narrower read rule when reconstructing the state **before**
  the candidate. Reuse the block prefix walk in
  [`ResidentFacts::at`](../../../../src/mir6502/analysis/record_bases/retention.rs#L558).
  Keep the existing entry state and routine identity check. Use one walk
  with an explicit private policy. Keep the default transfer for other
  queries, CFG propagation, promotion, loop seeding and replay of the
  candidate instructions themselves. Avoid a second dataflow solve,
  a second prefix scan or a cache keyed only by routine.
* Scope the exception to the initial nonordinary-read reset in
  [`State::observe_with`](../../../../src/mir6502/analysis/record_bases.rs#L423).
  Share the existing effect transfer. Do not return early past register
  invalidation or restore a saved state after processing the operation.
  Leave [`MirPhysicalMemory::ordinary`](../../../../src/mir6502/analysis/record_bases.rs#L244)
  and the rules for establishing a new value from memory unchanged.
* Require verified byte `MirOp::Binary` with A as both destination and
  left input, and `PointerCell(Global { id, offset })` as the right input.
  Admit `Add` with clear or previous carry and `Sub` with set or previous
  carry. Preserve carry-out and all flag consumers. Check the
  [effect classification](../../../../src/mir6502/analysis/effects.rs#L523)
  against the [emitter](../../../../src/mir6502/emit.rs#L3623) and its
  [memory forms](../../../../src/mir6502/emit.rs#L6388). Require the single
  corresponding direct byte read, no memory or implicit pair writes,
  and no helper, indirect, volatile, opaque or hardware effects.
  Verify the native encodings in tests without adding an emission probe.
* Use the [placed global record](../../../../src/mir6502/emit.rs#L247) to require
  a known extent, `offset < size` and checked addition inside zero page.
  The general [address lookup](../../../../src/mir6502/analysis/record_bases.rs#L203)
  also supports one-past addresses and wrapping arithmetic. An address
  below 256 alone is insufficient. Keep the old fallback on uncertainty.
* The read establishes no reusable value, ownership or permission to
  move or delete an access. Invalidate the old A value. Preserve the
  original X/Y, carry and flag behavior. Keep the ordinary rules for
  every following write, barrier and call.

**Exit check.** Add focused [pointer-retention tests](../../../../src/mir6502/materialize/pointer_retention_tests.rs)
that capture both lanes, compute a different source index, load through
the same base, call a preserving function and rebuild the pair.
Show that the existing selector removes the reload. Cover add and
subtract with fresh and incoming carry, including both carry values.
Check an in-bounds nonzero offset, the last ZP byte, an out-of-bounds
offset, address wrap, a missing placement and an operand outside ZP.
Verify that ordinary tracking, a successor's entry facts and unrelated
consumers keep their previous behavior.

### 2. Verify call boundaries, cleanup and invalidation

* Use the [four fixture variants](../../../benchmarks/6502-address-across-calls/focused.py)
  to extend the [integration tests](../../../../tests/mir6502_pointer_retention.rs)
  and [VM tests](../../../../tools/vm-runtime-tests/tests/pointer_retention.rs).
  Keep the existing same-index coverage. Exercise distinct source and
  destination offsets with the index in ordinary storage and assigned
  ZP, with and without a callee that writes through another pointer.
  Keep the fixture independent of TN and use typed identities in the
  compiler. Normalize host text before instrumentation and check LF and
  CRLF through the same path.
* Retain [physical call writes](../../../../src/mir6502/analysis/record_bases/retention.rs#L201),
  including argument setup, and the original two-lane equality test.
  Break the proof independently with writes to either base lane, either
  saved spill or either scratch lane. Include a physical alias with a
  different identity, an unknown call, an implicit pair clobber and a
  volatile read. Preserve the second refresh after an unbounded indirect
  store. Test the existing fallback with retention disabled.
* Check the [selector's live-out decision](../../../../src/mir6502/materialize/pointer_retention.rs#L200).
  Keep required producers when A or N/Z is live. With dead outputs the
  two setup loads and stores can disappear. Verify that the arithmetic
  read still executes once in order, and that stale A cannot supply a
  later pointer byte. Leave removal of dead captures to
  [late cleanup](../../../../src/mir6502/late_cleanup/mod.rs#L347). Keep an observed
  capture and preserve the original frame and spill allocation.
* Exercise [selection and replay](../../../../src/mir6502/materialize/pointer_retention.rs#L714)
  with changed placement and callee evidence. Recompute the proof from
  the candidate map. Require the same rewrite, verifier-clean MIR,
  preserved published results, unchanged frames, strict linked saving
  and no growth in affected routines under the existing cost test.
  A failed proof or cost check retains the full incoming program.

**Exit check.** On both runtimes compare results, guards, second-buffer
writes and returning stack pointer for the [256-seed workload](../../../benchmarks/6502-address-across-calls/fixture.rs).
Only the preserving ZP variant should shrink, from 121 to 99 XEX bytes
at `$3000`. Check the same behavior at a second origin. In TN, expect
two four-operation reloads to disappear from materialized MIR. Verify
separately that the dead captures disappear from final code. Keep the
existing checks for [producer cleanup](../../../../tests/mir6502_late_cleanup.rs)
and [execution of the original routine](../../../../tools/vm-runtime-tests/tests/late_dead_producers.rs).

### 3. Qualify linked images and publish the result

Use clean, matching release builds of `actionc` and `actionc-emit`.
Compare the unmodified production candidate against the control and
the [audit matrix](../../../benchmarks/6502-address-across-calls/images.csv).
Use the audit's [inventory](../../../benchmarks/6502-address-across-calls/collect.py)
and neutral cases. Skip the audit instrumentation and forced edits.
The experimental hashes are comparison points. Explain any differences
and investigate every regression or unexpected change.

| TN at `$2C00` | Control XEX cart / standalone | Expected XEX cart / standalone | Saved per image |
|---|---:|---:|---:|
| TN `-Os` | 8,995 / 9,009 | 8,959 / 8,973 | 36 |
| TNDBG `-Os` | 11,608 / 11,622 | 11,572 / 11,586 | 36 |
| TN `-O2` and `-O3` | 9,397 / 9,411 | 9,353 / 9,367 | 44 |
| TNDBG `-O2` and `-O3` | 12,366 / 12,380 | 12,322 / 12,336 | 44 |

* Compare 32 release images per goal and 30 additional `-Os` builds.
  Expect 14 smaller and 112 byte-identical pairs. Check default against
  `-O2` for the affected programs. In TN size mode account for four
  removed calls and both obsolete helper bodies. Check that the other
  address helpers survive, both spill bytes remain allocated and the
  TN copy buffers move to `$59D3` and `$59E1`.
* Reassemble changed listings with MADS using LF and CRLF at their
  original origins and `+$0200`. Compare with independently compiled
  images at each origin. Check maps, entry addresses, signatures and
  relocation targets. Compare traced and untraced output and the
  [work counters](../../../benchmarks/6502-address-across-calls/work.csv).
  Each TN size build should retain three materializations, 24 emissions,
  144 inner probes and one outlining trial.
* Compare [TN and TNDBG timings](../../../benchmarks/6502-address-across-calls/timings.csv)
  under balanced and size goals on both runtimes. Verify the two
  64-file panels, tags, sorting, menus, swaps, both copy sizes and the
  ten-byte peak panel stack. Report layout-related cycle changes.
  The audit measured about 5.6% fewer TN panel cycles under `-Os`.
* Publish the revisions, commands and measured deltas alongside the
  audit. Update the [pointer-retention boundary](../../../MIR6502_POINTER_RETENTION_PLAN.md#implemented-boundary)
  and machine contract with the qualified rule and exclusions. Record
  the slice commits and link the results from this plan.

## Checks

Use focused release checks during development.

```sh
cargo test --release --locked --lib -- mir6502::analysis::record_bases:: mir6502::materialize::pointer_retention::
cargo test --release --locked --test mir6502_pointer_retention --test mir6502_bounded_call_pointer_retention --test mir6502_late_cleanup
manifest=tools/vm-runtime-tests/Cargo.toml
cargo test --release --locked --manifest-path "$manifest" --test pointer_retention --test bounded_call_pointer_retention --test late_dead_producers
ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked --manifest-path "$manifest" --test tn_dispatch optimization_goal_directory -- --ignored --nocapture
```

For final qualification run the [6502 backend checks](../../../benchmarks/6502-outline-stack/QUALIFICATION.md#backend-checks),
including the opt-in MADS targets and full 6502 VM suite. Reuse passing
checks from the same revision. The planned change stays within MIR6502.
