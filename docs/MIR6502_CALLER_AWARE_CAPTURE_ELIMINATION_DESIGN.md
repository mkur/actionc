# MIR6502 caller-aware parameter capture elimination

**Implemented, 2026-12-24.** [Late cleanup](MIR6502_LATE_CLEANUP_DESIGN.md#direct-parameter-bytes-in-index-calculations)
has two ways to remove a remaining register save after replacing its
index use. Both operate on the same candidate and preserve the existing
Action! calling convention. See the [implementation plan](archive/implementation-plans/mir6502/MIR6502_CALLER_AWARE_CAPTURE_ELIMINATION_IMPLEMENTATION_PLAN.md)
and [production measurements](benchmarks/6502-caller-aware-captures/README.md#production-verification).

| Proof | What justifies omitting the store? | Where does the proof end? |
|---|---|---|
| Equal incoming value | Every incoming edge already supplies the register value in the destination byte. | At the store. Memory is identical afterwards. |
| Dead value after return | No path reads the changed byte before an independent overwrite. | By the time the immediate caller writes its result. |

Try equality first. It permits later readers and needs no analysis of
the caller after return. Use the second proof only when the returning
contexts can be enumerated and checked within this bound. A store needs
one complete proof across all its contexts. Keep it on uncertainty.

## Why both proofs matter

In the [SORT audit](benchmarks/6502-caller-aware-captures/README.md),
`Partition` calls `Compare`, which jumps to a comparison routine.
`Compare` saves X at `$E1` and Y at `$A2`. The numeric routines save X
at `$A1` and Y at `$A2`. Forwarding preserves both registers at the jump.

* **Four Y saves repeat a value.** The BYTE and CARD routines use Y
  directly. Their preceding X store leaves `$A2` intact. Keep the
  dispatcher's Y save that establishes the equality.
* **Six X saves change a byte.** The BYTE, CARD and INT routines use X
  directly and return a byte in `$A0`. Omitting the save can leave
  `$5A` at `$A1` where the original left `$01`. All five continuations
  in `Partition` discard this difference. Its CARD result replaces `$A1`
  before control reaches `QuickSort`.
* **Keep both INT Y saves.** These routines reuse Y for the first load,
  then read `$A2` to form the second address. Deletion adds a memory
  input to each routine. The dispatcher happens to supply it, so the
  normal demos pass. All eight direct-entry checks of that variant give
  the wrong comparison, and the residence verifier rejects it.

The current [shared observation proof](../src/mir6502/sargs/direct.rs)
requires broader provider coverage and checks readers in returning
callers without distinguishing a later result from the saved value.
The [local overwrite proof](../src/mir6502/late_cleanup/direct_parameters.rs)
ends inside the callee. Keep both rules intact. Registering more
providers would still leave the caller reads unresolved. A BYTE result
alone gives no guarantee about the caller's use of the adjacent byte.

## Shared eligibility

MIR6502 owns the decision. Use typed MIR, current runtime bindings and
the physical map supplied by emission. Preserve the existing direct
parameter and scoped observation gates. No SemIR or NIR changes, new
ABI lanes, placement policy changes or changes to SArgs ownership.

1. Start with a surviving canonical register-to-ZP parameter store in
   the unique entry prefix of a direct native routine. Require a proven
   substitution of at least one read of that capture. Exclude fourth-byte
   copies, result writes and arbitrary prologue stores. Initially limit
   targets to call-free leaves with closed control flow.
2. Match the parameter, offset and physical byte with
   [`entry::owns_byte`](../src/mir6502/late_cleanup/entry.rs). Require
   `private_capture` and [`RowReads::unexposed`](../src/mir6502/late_cleanup/row_reads.rs)
   on the candidate. Verify every overlapping home. Reject missing
   inventories, exposed storage, fixed user addresses, executable ranges,
   volatile memory and hardware. Even a same-value write can be observable.
3. Check every path from the save to the leaf's return for surviving
   uses of the captured value, including physical aliases. Reject any
   such use. Compare actual entry facts before and after deletion **at
   the leaf itself**. Allow no new register, flag or memory inputs,
   including observed ZP bytes. Preserve all required results. A wrapper
   can hide a new leaf input.
4. Enumerate every incoming call site by routine, block and MIR site.
   Require a nonempty, complete set of direct native edges and validate
   argument lanes, frames and result conventions. Check
   [alternate entries](../src/mir6502/runtime_contracts/observations.rs)
   for each routine whose incoming edges the proof uses. Decline escaped
   or indirect entry, unsupported machine transfers, callbacks, re-entry,
   recursion and any uncovered route into the interval.

## Equal incoming value

For a store of register `R` to byte `b`, require `R = memory[b]` on
**every** incoming edge. Use the caller's own surviving parameter save
as evidence. Resolve its home to `b` and use `RegisterFacts::available`
at the actual transfer to check both logical parameter availability and
the machine value on every path. Matching argument positions or matching
register names alone say nothing about the destination address.

Initially use the closed, call-free prefix of a
[validated tail dispatcher](../src/mir6502/late_cleanup/branching.rs).
Confirm that argument setup, the jump and the remaining leaf prefix
preserve both `R` and `b` up to the omitted store. Check intervening
stores by physical address. Refuse an unknown alias, a clobber on one
branch, a missing witness or an additional unproved caller.

At that point the original store changes neither memory nor registers
nor flags. The two executions agree immediately. This also explains why
no definite overwrite of `$A2` in `Partition` is required.

## Dead value after return

### Find the actual continuations

Start at each leaf return. A normal direct call resumes immediately
after its call site. A certified tail jump has no continuation in the
dispatcher. Follow it back to **every** returning call of that dispatcher
and start immediately after each such call. Use the emitter's tail-call
predicate and the existing forwarding checks for ABI and result
compatibility. Allow at most one tail hop. Reject an open chain, cycle,
noncanonical exit or missing continuation.

Require the byte to be outside the leaf's and dispatcher's required
results. Bound the search at a caller that returns this byte as part of
its own direct result. Require both the declared result slot and a
verified definition on every return. A definition earlier in the caller
could precede the call being checked, so prove the order separately.

### Prove that the old byte cannot be read

Reuse [backward home liveness](../src/mir6502/analysis/home_liveness.rs)
with transfers for the physical byte. A lookup of a fixed ZP slot alone
can miss a spill allocated there. Mark the byte live at every returning
exit, including when supplying custom transfers with an otherwise empty
exit boundary. A synthetic read at the return terminator suffices.
Reject unsupported exits. Join successors by union and solve loops to
convergence. For each operation use
`live_before = reads_old || (live_after && !definitely_replaces)`.
Require `live_after` to be false at every identified call site.

* Resolve accesses through the current physical map, including parameters,
  locals, spills, pointer pairs, absolute operands, ranges, indexed
  accesses, widths, wraparound and terminators. Include actual result
  consumption, including any result copy implicit in the call.
* Count reads before writes, including read-modify-write operations.
  Only a guaranteed independent definition on every continuing path
  kills the old value. A possible clobber leaves liveness unchanged.
  A read after a definite replacement observes the new value.
* At each intervening call include argument setup and ABI inputs, then
  compose [actual entry facts](../src/mir6502/analysis/known_callees/entry_inputs/acyclic.rs)
  for the edited callees at the selected origin. Cover all reachable
  arms, even those absent from a measured execution. A callee that
  neither reads nor definitely replaces the byte passes liveness through.

In SORT this covers five calls each to `Compare` and `Swap`, including
the two loops. Checking only the instructions that test the Boolean
result would miss later calls. The audit also found `$A2` locally dead
at those sites. It lacks the required caller result boundary.

### Account for buffers and machine code

[Invocation transfers](../src/mir6502/runtime_contracts/invocation.rs)
describe ABI inputs and definitions. Separately account for buffer and
machine reads using the [physical observation rules](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#pointer-reads-and-writes-across-calls).
For each buffer prove disjointness or show that the selected body
independently replaces the byte before any possible read of it. Check
this order through nested calls. A decoded read in another routine
matters if that routine can execute while the byte differs. An unknown
execution path, unresolved access, missing binding or incomplete
summary blocks the proof.

The string arm of `Compare` illustrates the requirement. `SCompare`
can read two counted strings. The audited cartridge and standalone
implementations clear `$A1` before either read. Require a checked
ordering fact tied to the actual ROM entry and bank or linked body,
analogous to the [existing buffer prefix check](../src/mir6502/sargs/direct/reads.rs).
The routine name, a word-result declaration and a passing trace cannot
certify that order. Keep the same standard for both runtimes. Leave
the shared provider policy and unrelated machine-read checks intact.

## One cleanup transaction

Retain the original capture identity and substituted use when recognizing
the canonical prefix. Earlier deletions can break that prefix and shift
indices. Record tail edges before removing reloads. Resolve surviving
sites afresh after direct substitution and branching forwarding, then
freeze that program as the input to this extension.

Filter ineligible stores first, including surviving leaf reads. Remove
the proposed stores together on a copy, repairing fused comparison
indices. Rebuild facts on that copy. Recheck both new proofs, earlier
direct and dispatcher capture decisions, tail edges and flag obligations.
A removed dispatcher save cannot witness equality. A removed leaf save
cannot justify a dispatcher's guaranteed overwrite. Keep the evidence for
each proof distinct so replay checks the reason actually used.

Restore refused stores and check the remaining set together once. If
the set still fails or invalidates an earlier decision, discard the
extension. Share caller and entry analyses within one immutable candidate.
Skip them when no eligible stores remain. Avoid per-store emissions,
placement trials, rematerialization and subset searches.

Apply the existing [transaction and acceptance rules](MIR6502_LATE_CLEANUP_DESIGN.md#transaction-and-acceptance).
Keep frames, reservations for re-expanded captures and spill placement.
Replay cleanup from its original input at final layout. Require the same
edits and program, valid residence and callee contracts, preservation of
earlier decisions, successful pre-emission verification and a strictly
smaller packaged image. Failure here restores the transaction baseline.

## Qualification

The [edited images](benchmarks/6502-caller-aware-captures/images.csv)
and [VM clocks](benchmarks/6502-caller-aware-captures/cycles.csv) at
`cf55f112` and `$3000` give independent targets for each proof.

| Trial | Bytes saved per SORT image | DM1 cycles saved in each runtime | DM2 cycles saved |
|---|---:|---:|---:|
| Equal value (`y4`) | 8 | 40,437 | 0 |
| Dead after return (`x6`) | 12 | 40,437 | 0 |
| Combined (`both`) | **20** | **80,874** | **0** |

Qualify equality independently before adding caller liveness. Check both
proofs together on cartridge and standalone. Preserve the INT Y saves and
repeat the direct-entry and dispatcher probes. Add neutral tests for a
second caller, a lost equality witness, an alias read on one loop path,
a conditional overwrite, an early return, reversed buffer order, mutual
store dependencies and a changed layout on replay.

Trace the proof or refusal per owner and byte alongside existing refusal
reasons. Compare selected MIR, image bytes, VM results and compiler work
against the [existing matrix](benchmarks/6502-capture-observation/matrix.csv).
The [implementation](../src/mir6502/late_cleanup/caller_captures.rs) requires
a jump certified by branching forwarding for either proof across a tail
edge. The [continuation analysis](../src/mir6502/late_cleanup/caller_captures/continuation.rs)
also accepts ordinary direct calls. It rejects implicit result copies and
requires a checked write before any library buffer access. The current
[ordering proof](../src/mir6502/runtime_contracts.rs) covers the selected
`SCompare` implementation on both runtimes.
