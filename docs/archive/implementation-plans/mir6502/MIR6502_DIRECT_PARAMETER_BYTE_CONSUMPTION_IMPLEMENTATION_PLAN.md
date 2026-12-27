# MIR6502 implementation plan for direct consumption of incoming parameter bytes

Prepared 24 December 2026 against `cf0941c9`. Implemented in six independently
checked commits. See the [measured results](../../../benchmarks/6502-direct-parameter-bytes/README.md). This follows [branching tail calls](MIR6502_BRANCHING_TAIL_CALL_FORWARDING_IMPLEMENTATION_PLAN.md)
and addresses [the second SORT recommendation](../../../benchmarks/6502-sort/README.md#2-consume-argument-bytes-directly-in-the-comparison-routines).

## Decision

Let an indexed address calculation use individual incoming argument bytes
while each byte is still available. **Start with the entry stores intact.**
Removing a read needs value equality at one use. Removing the store needs
proof that no execution can observe the saved byte. Keep those decisions
separate, including when one byte of a word still needs memory.

Work in [terminal cleanup](../../../../src/mir6502/late_cleanup/mod.rs) on the
selected, expanded MIR6502. Limit the first consumers to scale-one and
scale-two full-pointer `MirOp::MaterializeIndexedAddress` operations with
a word index in the entry block. Later branches and calls are allowed.
Keep the ABI, frames, parameter bindings, reservations, source semantics
and NIR unchanged. No new placement alternative, register allocator,
instruction-selection rule or routine-specific recognizer is needed.

The [register-home selector](../../../../src/mir6502/parameter_homes.rs#L293)
answers a different question about a whole formal. The [reload pass](../../../../src/mir6502/materialize/calls.rs#L3764)
matches standalone loads. The [address pass](../../../../src/mir6502/materialize/calls.rs#L3835)
substitutes base bytes for plain addresses or constant indexes. Here
the dynamic **index** contains the reads. Replace eligible
`MirValue::PointerCell(MirMem::Param { id, offset })` operands inside its
`MirValue::Word` with existing typed register values. The [emitter](../../../../src/mir6502/emit.rs#L4682)
already consumes A in place and emits TXA or TYA for X and Y.

## Evidence and targets

Fresh traced builds of both demos and runtimes with the pending local
compiler edits reproduced all four [production hashes](../../../benchmarks/6502-branching-tail-calls/after.csv).
The selected MIR shows the same two argument words in the comparison
bodies. A carries `i.lo`, X carries `i.hi`, Y carries `j.lo` and
`$A3` supplies `j.hi`. The table gives instruction estimates **per
routine and execution**, before layout effects, with all stores retained.

| Ascending and descending bodies | Direct sources at the index use | Bytes / cycles saved |
|---|---|---:|
| [BYTE](../../../../samples/toolkit/modern/SORT.ACT#L42) | First index A/X, second Y and the existing high byte | 4 / 5 |
| [CARD](../../../../samples/toolkit/modern/SORT.ACT#L62) | Same order, scale two | 4 / 5 |
| [INT](../../../../samples/toolkit/modern/SORT.ACT#L82) | First index A/X. Indirect reads overwrite Y before the second index | 3 / 4 |
| [String](../../../../samples/toolkit/modern/SORT.ACT#L110) | X only. The fourth-byte copy clobbers A and an indirect read overwrites Y | 1 / 1 |

Across these eight bodies that gives a **24-byte first checkpoint** if
all the listed operands qualify. DM1 executes 13,479 BYTE comparisons,
so the first five cycles alone are worth 67,395 cycles. DM2 executes
329 string comparisons. Both other types need direct VM coverage.

| Production control at `$3000` | XEX bytes | [Sort cycles](../../../benchmarks/6502-branching-tail-calls/cycles.csv) |
|---|---:|---:|
| DM1 cartridge | 3,854 | 3,056,517 |
| DM1 standalone | 4,645 | 3,113,661 |
| DM2 cartridge | 2,204 | 198,942 |
| DM2 standalone | 2,619 | 200,772 |

The [hand-edited leaf trial](../../../benchmarks/6502-sort/registers.py) covers
only the two BYTE and two string bodies. Its full target is 10 bytes
and 14 cycles per BYTE body and 11 bytes and 16 cycles per string
body. That is **42 bytes across those four bodies**, 188,706 cycles
in DM1 and 5,264 in DM2. Treat these as potential incremental gains.
Measure against the production baseline above. Report CARD, INT and
other matches separately. Never add the 24-byte and 42-byte estimates.

## 1. Freeze controls and expose the consumers

* Add a neutral Action fixture with two CARD indexes, ordinary byte
  and word arrays, and independently distinguishable results. Include
  one routine that builds both addresses before reading and another
  that loads the first element before forming the second address.
  Include a fourth-byte copy followed by a later call. Use constructed
  MIR for shapes that normal linking, placement or inlining removes.
* Add `mir6502_direct_parameter_bytes` and Atari VM
  `direct_parameter_bytes` targets. Capture final selected MIR, listing,
  XEX hash, routine sizes, actual homes, captures and compiler work.
  Separate rejected placement attempts from final counts. Record
  shapes by typed operation and site. Names belong in reports only.
* Reproduce the [branching controls](../../../benchmarks/6502-branching-tail-calls/README.md#reproduction)
  with forwarding enabled. Save both SORT images per runtime, relocated
  entries and MADS labels. Keep historical drivers and receipts intact.

**Exit check** — Both neutral shapes run with a host oracle. All four
SORT controls match the table. Identify every retained operand and
entry copy before implementing any rewrite.

## 2. Substitute available register bytes with captures retained

* Add a small sibling of [register reuse](../../../../src/mir6502/late_cleanup/register_reuse.rs).
  Share the [canonical prefix walk](../../../../src/mir6502/late_cleanup/entry.rs#L23) with branching
  where useful. Derive lanes from [the ABI](../../../../src/mir6502/abi/param_capture.rs),
  including reordered stores and omitted self-copies. Preserve the
  dispatcher's existing eligibility rules.
* Require a direct Action entry, at most four scalar argument bytes,
  a unique entry with no backedge or alternate entry, and verified,
  compiler-controlled parameter storage. Start with ZP-backed parameters.
  Reject SArgs, handoff frames, exposed or mutated bytes and unresolved
  lanes. Stop tracking at earlier calls, helpers, volatile or machine
  operations, barriers and unknown effects. A later call still matters
  to the store proof.
* Key evidence by routine, block, operation, parameter ID, byte offset
  and ABI lane. Use [parameter availability](../../../../src/mir6502/analysis/param_availability.rs)
  and [machine values](../../../../src/mir6502/analysis/machine_values.rs)
  with the [physical map](../../../../src/mir6502/analysis/record_bases.rs).
  Require both the original register value and the exact saved byte
  at the read. Check preceding writes through every physical alias,
  including pointer scratch, direct numeric addresses and temporaries.
  A later store to the same formal cannot establish an entry witness.
* Follow [actual instruction order](../../../../src/mir6502/emit.rs#L4890).
  Require a fixed complete pair, ordinary resolved inputs and a base
  supported by the direct addition sequence. Exclude scratch fallback,
  paged, live or scaled Y consumers and scale three. A can supply only
  the low index byte. Check the low pointer store against unread high
  bytes of the index and base. Preserve both base reads and their order.
  Track Y separately through each [implicit index use](../../../../src/mir6502/analysis/effects.rs#L1676).
* Show that omitted LDA flags die before observation, including saved
  status. TXA and TYA supply the same N/Z and preserve carry. Keep
  the scale-two shift, saved status, low addition, rotate and high
  addition unchanged. Verify register inputs, pointer writes, flags
  and stack balance for the actual recipe. Substitute bytes independently
  on one immutable snapshot. Keep all entry stores.

**Exit check** — Unit-test the inert rewrite for both scales, partial
availability, swapped operands, A used too late, Y overwritten by an
indirect read, a high-byte alias with the low store, an entry backedge
and stale layout. Verify the estimated sites in SORT. Explain misses.

## 3. Remove independently unobservable register captures

* Consider only a canonical entry store with a rewritten consumer.
  Keep the original frame and reservations. Check the candidate after
  substitution for other byte, word, pointer, indexed, call-input,
  terminator or return reads. Preserve a surviving use on any path.
* Reuse the [physical inventory](../../../../src/mir6502/late_cleanup/row_reads.rs)
  and [capture observation checks](../../../../src/mir6502/sargs/direct.rs#L105)
  for specific bytes. Validate every overlapping declaration, address
  control, binding, residence, execution range, caller after return,
  callback, machine observation and provider buffer. Keep the existing
  scratch and SArgs policies. SORT already hits `unbound-provider`.
* Permit a bounded local proof when **every** path independently
  overwrites that same private byte before any possible observation
  or exit. For example, both Boolean result paths write `$A0`.
  Check all earlier reads, including indirect reads under the
  [storage contract](../../../MIR6502_STORAGE_OBSERVATION_DESIGN.md). A possible
  write or a result declaration alone proves nothing. Preserve the
  result stores even when a parameter occupies the same address.
  The [dispatcher overwrite proof](../../../../src/mir6502/late_cleanup/branching.rs#L321)
  assumes a much narrower body and cannot be applied unchanged here.
* Validate all removals together. Restore blocked stores and recheck
  the exact remainder once. Fall back to the retained-store substitutions
  if the joint proof fails. Document the exception in the
  [late cleanup design](../../../MIR6502_LATE_CLEANUP_DESIGN.md#store-deletion-scope).

**Exit check** — Cover a surviving use, both versus one return defining
the result, an overlapping private home, an explicit observer in a
returning caller, an unknown buffer and two edited owners sharing a
byte. A failed store proof must leave the corresponding read saving
available. Record the actual blockers per byte.

## 4. Handle the fourth argument without losing incoming A

* Distinguish a home already at the incoming ABI slot from an expanded
  load and store through A. In the string case the entry copies
  `$A3` to `$E3`. The second index reads that high byte, then setup
  overwrites `$A3` with the outgoing high byte for `SCompare`.
* Admit the exact canonical pair as one dependent edit. Require the
  original memory lane to survive unchanged until **every** redirected
  read, including the low pointer write inside the consumer. Recheck
  temporary aliases, physical ranges and call setup. Redirect only
  proved reads to the canonical fixed lane. Prove the copied destination
  unobservable using slice 3. Keep the outgoing store and call metadata.
* Recompute availability on the tentative program with that copy gone
  and the register captures still present. Prove that no intervening
  operation needs the copy's A or N/Z. Only then can incoming A feed
  the first index. Keep the Y capture after an intervening indirect load.
  Recheck stores jointly. On refusal restore the copy, the original
  memory reads and every dependent A edit. Retain independent X uses.

**Exit check** — Test identity placement, early and late overwrites of
the fourth byte, surviving reads of the copy, live flags, clobbered A
and both implementations of the later call. Keep the separate fourth-byte
round trip in the Swap dispatcher outside this change.

## 5. Integrate with one cleanup decision and final replay

* Add `enable_direct_parameter_byte_consumption` to
  [MIR6502 configuration](../../../../src/mir6502/passes.rs), initially off,
  under peepholes and terminal cleanup. Include a cheap logical shape
  test before `NoDeadDefinitions`. A miss adds no measurement. Keep
  this independent of compound expansion and the tail-forwarding gate.
* In [cleanup selection](../../../../src/mir6502/late_cleanup/mod.rs#L410) apply
  direct uses after existing deletion and reuse, before branching
  forwarding. Rebuild target facts on edited bodies. A removed callee
  store cannot justify deleting a dispatcher store. Validate both sets
  of removals on the final combined program, including any calls between
  edited routines. Reject circular dependencies.
* Check the allowed operand and capture changes separately. Repair
  fused-compare producer indexes. Preserve CFG, signatures, data,
  call arguments, result obligations and frame layouts. Repeat the
  proof from the immutable input against the final protected map.
  Require identical edits, pre-emission verification, [callee contract
  preservation](../../../../src/mir6502/analysis/known_callees/contracts.rs)
  and [prior decision and SArgs replay](../../../../src/mir6502/late_cleanup/preservation.rs).
  Skip optional spill pruning after an accepted direct use until it
  can replay these proofs.
* Share the existing baseline and candidate measurements. No emission
  per site, subset or replay. No new materializations or placement
  trials. Require a strictly smaller packaged image and restore the
  exact cleanup input on failure. Trace sites, lane sources, refusals,
  stores retained or removed, measured costs and selection.

**Exit check** — Exercise all four combinations of the two forwarding
gates. Cover a callee losing a previously required overwrite, moved
aliases, rejected placement, equal cost, changed branch distance and
unchanged output with tracing disabled. Preserve all 22 selected SORT
tail reload savings. SORT already pays for cleanup, so expect **no
additional emission pair** in those builds.

## 6. Qualify and enable optimized builds

* Run both runtimes at `$3000` and `$41C7` on the neutral fixtures.
  Check nonzero high bytes, distinct lanes, page crossings, low-byte
  addition carry and scale-two shift carry independently and together.
  Include both incoming carry states, sign boundaries, equal keys,
  both result paths, guards, SP and the outgoing call's actual bytes.
  Use safe mapped addresses for VM reads and constructed MIR for
  unsafe wraparound cases.
* Use [placement trials](../../../../tools/vm-runtime-tests/tests/placement_trials.rs)
  and [the boundary and word tests](../../../../tools/vm-runtime-tests/tests/branching_tail_calls.rs#L298)
  on control and candidate XEX files. Check full DM1 output, timed
  SortB in both directions and SortS without disk I/O. Repeat the
  768 boundary cases and 32 CARD/INT sorts. Report selected savings
  per body, store blockers, cycles and layout effects.
* Repeat the [28-image comparison](../../../benchmarks/6502-branching-tail-calls/README.md#reproduction).
  Record every changed hash, trial and emission counts, and paired
  untraced compile times for SORT, TN and Mr. Robot. Pin earlier controls
  explicitly. Publish commands and results in a new benchmark directory.
  Enable only the optimized default once the neutral case and SORT show
  verified gains with no unexplained regression. Keep safe partial wins.

## Checks and delivery

| Slices | Compiler checks | Atari VM targets |
|---|---|---|
| 1–2 | New integration target, indexed-address emission, parameter availability, machine values and effects | New VM target, `address_generation` |
| 3–4 | Physical observation, actual-entry facts, SArgs, `mir6502_parameter_homes`, `mir6502_call_abi` | `parameter_homes`, `cross_call_homes`, `runtime_library_contracts` |
| 5 | `mir6502_branching_tail_calls`, late cleanup, register reuse, spill pruning and phase trace | `branching_tail_calls`, `late_private_store_cleanup`, `late_register_reuse`, `late_spill_pruning` |
| 6 | Full MIR6502 unit and integration suites, emission/load sweep and [MADS round trips](../../../../tools/check-mads-listings.sh) | Full affected Atari VM and ABI suites plus the measured images |

Follow [repository checks](../../../../AGENTS.md#required-checks). Exercise LF and
CRLF through actual fixture loading and listing assembly. Compare binary
and ATASCII output exactly. Update this plan with results and commit each
slice separately. Leave broader register residence, cross-block consumer
search, general provider expansion and type specialization for later work.

## Implementation record

1. The [controls](../../../benchmarks/6502-direct-parameter-bytes/README.md)
   reproduce all four SORT images. Both neutral images are 456 bytes.
   The compiler and VM checks passed, including 768 direct calls on
   the two runtimes and origins and 19 address generation tests.
2. The retained-store checkpoint found all 18 register operands across
   the eight comparison bodies in each SORT build. The neutral and SORT
   MIR passed pre-emission verification. Alias, entry, scale, clobber,
   effect and branching-forwarding checks passed with the shared prefix.
3. The joint proof removed nine register stores in the neutral case.
   Both cartridge demos could drop six `$A0` captures before definite
   result writes. Both standalone builds kept all captures. The saved
   operand substitutions survived every refusal. The tests cover missing
   results, reads in the body and caller, and overlapping declarations.
4. Matching can drop the fourth-byte copy and use A again. An early
   overwrite, pointer alias, surviving read, flag use or missing proof
   keeps the original copy. In both SORT string bodies the independent
   X edit survives. The later call and its outgoing setup remain intact.
   All 19 ABI and home integration checks and 37 related VM tests passed.
5. With the new switch explicitly enabled, both neutral images save 38
   bytes. Cartridge DM1 saves 45 bytes independently of the 46-byte
   dispatcher improvement. This includes three first-index substitutions
   in swap bodies. The joint result saves 91 bytes with both gates on.
   A miss adds no measurement. Each selected placement shares cleanup's
   emission pair. The two switches passed 1,536 direct VM calls across
   the two origins and runtimes with consumption off and on.
6. Optimized builds enable [direct consumption](../../../../src/mir6502/late_cleanup/direct_parameters.rs#L327).
   The [qualification](../../../benchmarks/6502-direct-parameter-bytes/README.md)
   reports gains of 45 bytes on cartridge and 27 standalone in both SORT
   images. DM1 saves 116,400 and 69,537 cycles. DM2 saves 601 and 397.
   Only those four images changed in the 28-image comparison. One earlier
   SORT placement unexpectedly qualifies before dispatcher forwarding,
   adding one measurement pair. No placement trial was added. Qualification
   also caught an assumption that a deleted capture would stay absent when
   resuming placement. Cross-call planning now reserves its write again.
