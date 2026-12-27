# MIR6502 implementation plan for register forwarding across branching tail calls

Prepared 24 December 2026. Implemented in six independently checked commits.
The [SORT audit](../../../benchmarks/6502-sort/README.md#1-preserve-x-and-y-through-tail-calls)
provides the performance target. A fresh build of the working tree at
`2ccbfa84`, including pending compiler edits, reproduced all four
[baseline XEX hashes](../../../benchmarks/6502-sort/matrix.csv).

## Decision

Keep incoming X and Y in place when a dispatcher tests a value in A
and passes the same argument bytes to a direct tail call. Remove each
redundant reload that has a proof. Remove its entry store only if no
execution can observe the saved byte. A blocked store can coexist with
successful forwarding.

The full target is 52 bytes per image and 12 cycles per dispatch. On
the audited inputs that saves 187,452 cycles in DM1 and 4,764 in DM2.
Keep production selection unchanged through slice 4.

Work on expanded MIR6502 inside [terminal cleanup](../../../../src/mir6502/late_cleanup/mod.rs).
Keep parameter bindings, ZP reservations and the calling convention
intact. The [existing handoff selector](../../../../src/mir6502/parameter_homes/handoff.rs)
chooses new homes for single-block void wrappers. Its single-target
contract and the placement consolidation check stay unchanged. This
optimization needs neither a placement trial nor a new emission rule.

The final MIR explains why current cleanup misses the opportunity.
The captures are stores to logical parameter bytes. The reloads name
`FixedZeroPage` after [call materialization](../../../../src/mir6502/materialize/calls.rs),
so the logical parameter reload matcher misses them. [Late register reuse](../../../../src/mir6502/late_cleanup/register_reuse.rs)
currently requires a compound pointer operation to expand. All four
SORT builds end terminal cleanup with `NoDeadDefinitions`.

| Dispatcher | Entry | Tail sites | Target saving |
|---|---|---|---:|
| [`Compare`](../../../../samples/toolkit/modern/SORT.ACT#L173) | `i.hi` in X, `j.lo` in Y | Eight calls followed by return, BYTE in `$A0` | 36 bytes |
| [`Swap`](../../../../samples/toolkit/modern/SORT.ACT#L196) | Same | Three calls jumping to one empty return block, void | 16 bytes |

Both dispatchers need the A save and reload. Keep the fourth byte in
its selected home, including standalone `Swap`'s copies between `$A3`
and `$E3`. Direct use inside comparison bodies, alternate argument
orders, type specialization and further ZP placement are separate work.
Leave source semantics, NIR and tail-call selection unchanged.

## 1. Freeze the controls and expose the two tail shapes

* Add an independent Action fixture with two CARD arguments, a nested
  choice of byte-returning callees and a void dispatcher with a shared
  return. Make each destination and each byte distinguishable. Retain
  real calls under normal optimization. Use constructed MIR for boundary
  cases that source optimization simplifies away.
* Add `mir6502_branching_tail_calls` integration and `branching_tail_calls`
  Atari VM targets. Observe A, X, Y, `$A3` and SP at the selected target
  **before** its prologue. Check the target ID, returned byte or memory
  effect, caller continuation and stack balance against a host oracle.
* Record compiler revision, pending diff identity, sources, configuration,
  origin, XEX hashes, routine sizes, sites, placement and emission counts.
  At `$3000` use the audit's `base` and `xy` rows. Keep historical receipts
  and the [listing experiment](../../../benchmarks/6502-sort/registers.py) unchanged.
  The experimental image is a comparison point, never the VM oracle.

**Exit check** — Both neutral shapes execute on cartridge and standalone.
Record the final pre-emission snapshot selected for each image. Separate
rejected placement attempts from final counts. Keep compiler output unchanged.

## 2. Identify eligible dispatchers and arguments

* Share the pure [tail-position query](../../../../src/mir6502/emit.rs#L2421)
  between analysis and emission. Preserve existing emission behavior
  for all targets. Require a last `MirOp::Call` to a known Action routine
  with direct return or an argument-free jump to a parameterless, empty
  return block. A shared return adds no extra call site.
* Start with a closed acyclic CFG, at least one branch, direct scalar
  BYTE/WORD parameters of at most four bytes in total, and one terminal
  call on every path. Admit direct loads, comparisons, flag branches,
  jumps and canonical capture/setup operations. Reject alternate entries,
  mutated or exposed formals, helpers, earlier calls, machine blocks,
  volatile or indirect effects, SArgs and unknown transfers in the wrapper.
* Check [ABI lanes](../../../../src/mir6502/abi.rs) and actual callee signatures.
  Require matching void or direct BYTE return contracts on every arm.
  Expanded calls can have `result=None` even when the target supplies
  `$A0`. Check the routine return ABI and target's guaranteed result,
  including all return paths. Reject extra results, conversions and
  post-call work. A materialized memory argument's placeholder value
  gives no evidence about the contents of `$A3`.
* Identify the canonical [entry captures](../../../../src/mir6502/abi/param_capture.rs)
  and each terminal setup by routine, block, operation, parameter ID,
  byte offset and register. Use a cheap shape filter before building
  analysis snapshots. Use one immutable generation for each proof.

**Exit check** — Inert discovery finds eight and three sites in each
SORT image and both neutral shapes. Reject a return block with work, a
noncanonical call, a loop and a mismatched result. Keep the established
straight-line [handoff tests](../../../../tests/mir6502_parameter_argument_handoff.rs) green.

## 3. Prove and remove redundant reloads with stores retained

* For each direct byte reload into X or Y, tie the incoming lane to the
  same outgoing register. Query [parameter availability](../../../../src/mir6502/analysis/param_availability.rs)
  for the logical byte and [machine values](../../../../src/mir6502/analysis/machine_values.rs)
  for its current value. Resolve the capture and reload through the
  selected frame and [physical map](../../../../src/mir6502/analysis/record_bases.rs).
  A fixed address alone cannot identify a parameter. Require the exact
  same byte, ordinary RAM and no intervening aliasing write. Different
  routines can legally use the same physical address at different times.
* Require agreement on every reachable predecessor. Check all operations
  and terminators between capture, reload and call for explicit and
  implicit register clobbers, physical writes and hidden setup. Restrict
  initial edits to same-register loads in the terminal setup. A blocked
  arm keeps its reload. Other arms and the other register can qualify.
* Check N and Z for the **combined** edit. A surviving `LDY` can overwrite
  `LDX` flags. Two deleted loads cannot justify each other's deletion.
  Require no intervening flag consumer and a current
  [callee entry flag proof](../../../../src/mir6502/analysis/entry_flags.rs) for
  every changed flag that reaches the jump. Respect the precision gate,
  the target body identity and existing preservation guarantees. Leave
  carry, overflow, call metadata and all argument writes intact.

**Exit check** — Unit-test the rewrite with all captures retained.
Include a diamond, a conflicting join, a one-arm X or Y clobber,
physical aliases, swapped byte positions, live N or Z, a stale callee
and a flag read hidden behind a nested call. In SORT, 22 redundant
two-byte reloads account for 44 instruction bytes and six cycles per
visit before layout effects.

## 4. Prove which entry stores are now unobservable

* Consider only a matching compiler-generated `STX` or `STY` after
  forwarding. Check all uses of that byte, including surviving reloads,
  word and pointer-pair reads, terminators, call inputs and result slots.
  Keep the store if any path still needs the definition. Retain all
  declarations and reservations, including the other byte of a CARD.
* Check [address control](../../../../src/mir6502/analysis/storage_ownership.rs),
  actual bindings, residence and **every** overlapping record in the
  protected physical map. Follow the [storage observation rules](../../../MIR6502_STORAGE_OBSERVATION_DESIGN.md).
  Ordinary scratch deletion excludes parameter captures. Give this
  narrowly defined edit its own validator and document it in the
  [late cleanup design](../../../MIR6502_LATE_CLEANUP_DESIGN.md#store-deletion-scope).
  Keep the general private-store predicate unchanged.
* Reuse the [physical read inventory](../../../../src/mir6502/late_cleanup/row_reads.rs)
  and the relevant [SArgs observer checks](../../../../src/mir6502/sargs/direct/reads.rs)
  for specified bytes. Preserve existing consumers and their policies.
  Verify a fresh independent definition before overlapping reads, including
  in called routines and callers that resume after a tail chain. Check
  explicit numeric and indexed ranges, callbacks, machine observations,
  provider buffers and return obligations. Use current
  [actual-entry facts](../../../../src/mir6502/analysis/known_callees/entry_inputs/acyclic.rs)
  where applicable. A possible write cannot establish initialization.
* Check the proposed removals together on the edited program. A removed
  capture cannot protect another read. For a byte with incomplete
  evidence retain its stores. Revalidate the exact remaining edit set
  without searching subsets. Treat `$A2`, `$E1` and `$E2` as measured
  examples only. No address receives a special exemption.

**Exit check** — Cover an overlapping private home independently defined
in a sibling, a conflicting second declaration, a callee reading before
overwrite, an exposed caller read after return, an unknown buffer and
two dispatchers sharing a byte. A blocked capture keeps its original
write and still permits proved reload removal. Four removable stores
would save eight more bytes and six more cycles per visit.

## 5. Integrate selection and final replay

* Add `enable_branching_tail_call_forwarding` to [MIR6502 configuration](../../../../src/mir6502/passes.rs),
  initially off, under peepholes and late private-store cleanup. Run a
  bounded forwarding step after existing deletion and register reuse.
  Run it independently of the compound-operation expansion filter.
  Keep the deletion-only intermediate and validate the new operation
  delta separately. Repair fused-compare producer indices after deletions.
  Require identical CFG edges, call and result contracts, frames and data.
* Include potential reloads in logical discovery so `NoDeadDefinitions`
  cannot skip the physical check. A shape miss must add no cost emission.
  Share the existing baseline and candidate measurements. At most one
  pair of measurements per eligible cleanup invocation, with no emission
  per arm, register, capture or replay. Record any newly activated pairs
  across placement attempts. Add no materializations or placement trials.
* Reconstruct the edits from the immutable input against the final
  protected map. Require an exact match to the proposed edits. Recheck
  the final target bodies, combined observations,
  pre-emission verifier, [callee contracts](../../../../src/mir6502/analysis/known_callees/contracts.rs),
  [prior decisions and SArgs captures](../../../../src/mir6502/late_cleanup/preservation.rs).
  If optional spill pruning moves storage, revalidate these obligations
  against its final map or decline that pruning candidate.
* Require a strictly smaller packaged image. On failed verification,
  replay, candidate emission or cost, restore the exact cleanup input.
  Trace sites, register, saved byte, refusal, retained stores, measured
  bytes and selection. Check identical output with tracing disabled.

**Exit check** — Exercise the production path with the gate on and off.
Test a changed branch distance, stale proof, moved alias, equal cost,
rejected trial and unchanged program. Check the effect of disabling
precise flags and composing with late register reuse, SArgs and pruning.

## 6. Qualify on both runtimes and enable optimized builds

Run the neutral controls at `$3000` and `$41C7`, including every arm,
distinct high and low bytes, zero, sign boundaries and both carry states.
Check actual callee entry, results and SP with independent expected values.
Exercise the integer and word branches that the two timed demos miss.

Export both stock and optimized production images and their relocated
`SortB` and `SortS` entries for [the VM tests](../../../../tools/vm-runtime-tests/tests/placement_trials.rs).
Use `ACTIONC_PLACEMENT_IMAGES` with `--ignored --nocapture --test-threads=1`
for each set. Run full DM1 output and direct DM1 and DM2 calls. Repeat
the [boundary cases](../../../benchmarks/6502-sort/README.md#validation-and-reproduction)
including duplicates, page crossings, guards and pointer permutations.
DM1 times combine both directions. DM2 times exclude disk I/O.

| Audit target at `$3000` | XEX bytes, base → `xy` | Sort cycles, base → `xy` |
|---|---:|---:|
| DM1 cartridge | 3,900 → 3,848 | 3,156,669 → 2,969,217 |
| DM1 standalone | 4,689 → 4,637 | 3,207,387 → 3,019,935 |
| DM2 cartridge | 2,250 → 2,198 | 201,528 → 196,764 |
| DM2 standalone | 2,663 → 2,611 | 203,154 → 198,390 |

Compare against `xy` alone. Account for all 11 exits and four capture
stores per image. Explain any gap by site, proof or layout. Keep safe
fallbacks even when that leaves part of the target unrealized.

Repeat the [28-image comparison](../../../benchmarks/6502-sargs-joint/README.md#reproduction).
Report every changed image, compiler work counts and untraced timings,
including TN and Mr. Robot. Pin earlier historical controls explicitly.
Enable only the optimized default after a general fixture and SORT show
verified savings with no unexplained regression. Publish commands, hashes,
refusals and measured results alongside the audit in a separate directory.

## Checks by slice

| Slices | Compiler checks | Atari VM targets |
|---|---|---|
| 1–2 | New integration target, tail-call emission tests, `mir6502_parameter_argument_handoff`, `mir6502_call_abi` | New VM target, `parameter_argument_handoff` |
| 3 | Focused availability, machine-value and entry-flag tests, `mir6502_callee_entry_flags`, `mir6502_argument_x_forwarding` | `callee_entry_flags`, `argument_x_forwarding` |
| 4 | Focused observation, residence, entry and SArgs tests, `mir6502_parameter_homes` | `parameter_homes`, `cross_call_homes`, `runtime_library_contracts` |
| 5 | New integration target, `mir6502_late_cleanup`, `mir6502_late_register_reuse`, `mir6502_late_spill_pruning`, `mir6502_phase_trace` | New VM target, `late_private_store_cleanup`, `late_register_reuse`, `late_spill_pruning` |
| 6 | Full affected MIR6502 unit and integration suites, emission/load sweep, [MADS round trips](../../../../tools/check-mads-listings.sh) | Full affected Atari VM and ABI suites, including the measured SORT images |

Follow [repository checks](../../../../AGENTS.md#required-checks). Exercise LF and
CRLF through actual fixture loading and listing assembly. Compare XEX,
ATASCII and VM data as exact bytes. Update this plan with results and
commit each slice separately. Keep unrelated workspace edits out of the
commits.

## Implementation record

1. [Baseline controls](../../../benchmarks/6502-branching-tail-calls/README.md)
   cover both return shapes, all five neutral exits and both SORT demos.
   The neutral VM test makes 280 calls across both runtimes and origins.
2. The shared emission query and inert dispatcher analysis recognized the
   three and two neutral sites and all eight and three SORT sites in each
   runtime. The focused library run included the ignored SORT inventory.
3. The inert rewrite proved all 22 fixed reloads in each SORT image
   with the stores retained. The neutral controls cover a conflicting
   join, changed target flags, physical overlap and swapped lanes.
4. The joint physical-read proof removes all four neutral captures.
   SORT's providers fall outside that proof. A separate proof of
   overwrite at every target entry removes the cartridge Swap Y store.
   The remaining stores survive. All four builds retain their 22 reload
   savings in the inert rewrite. The observation and entry suite passed
   111 tests including the SORT inventory.
5. With the new gate explicitly enabled, cleanup selected reductions of
   28 bytes on the neutral fixture and 46 or 44 bytes on SORT. The
   control keeps forwarding off. A changed target must still satisfy
   the tail ABI and any entry flag proof after joint editing. Replay
   uses the final physical map, and successful forwarding skips optional
   spill pruning. Both disabled master gates preserve the existing output
   or diagnostic. Disabling all peepholes leaves abstract branch conditions
   on the neutral fixture in both builds.
6. [Qualification](../../../benchmarks/6502-branching-tail-calls/README.md)
   enabled forwarding for optimized builds. The fresh controls and
   optimized SORT binaries passed the full DM1 output check, 768 byte
   and string boundary cases and 32 further word sorts. Only four SORT
   images changed across 28 builds. The emission/load sweep passed
   170 inputs and MADS reproduced all 284 listings across 73 cases.
   The 40 MIR6502 and listing test targets passed 2,108 tests and
   the 143 Atari VM targets passed 646. The separate SORT inventory,
   measured-image tests and three opt-in MADS unit checks also passed.
   Rebuilding the four demos with the pending local compiler changes
   reproduced all four optimized XEX files byte for byte.
