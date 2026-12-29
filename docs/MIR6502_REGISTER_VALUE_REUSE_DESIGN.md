# MIR6502 register-value reuse

Implemented · 24 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_REGISTER_VALUE_REUSE_IMPLEMENTATION_PLAN.md)
· [Loop layout](MIR6502_LOOP_LAYOUT_DESIGN.md#independent-follow-ups)
· [Linked controls](benchmarks/6502-loop-layout/qualification.md)
· [Listing experiments](benchmarks/6502-loop-layout/register-reuse.csv)
· [Release qualification](benchmarks/6502-register-value-reuse/README.md)

**The late register-reuse pass can reuse a byte already
in A or Y when a selected MIR6502 operation guarantees that byte and
the next consumer can use it without changing observable behavior.**
Limit this to three short sequences. Keep the existing register allocation,
loop structure, memory homes, pointer setup and source-visible stores.

The key distinction is between knowing a register's numeric value and
knowing that two operations use the same value. In a loop, X may change
on every iteration. An indexed compare and the first load on its swap
edge can still use the same X on every execution of that edge.

## Parameter transfers before inline pricing

The existing post-home reload fold also consumes a register relation from
machine-value analysis. A byte TXA or TYA makes A equal to the corresponding
index register even when the value has no constant or memory identity.
An unsigned immediate byte compare to flags preserves this equality.
Keep it through simple transfers of control only when every incoming
edge agrees. Other operations, including calls and machine blocks, clear it.

With peepholes and `enable_register_value_reuse` enabled, remove a repeated
transfer only if its N and Z definitions are dead. CMP leaves both register
values intact but gives the flags different meanings. Rebase any fused
compare producer after deletion. This runs on ordinary and expanded bodies
before the selector sees either image. The late rules below retain their
own placement and cost checks.

## Evidence after loop layout

The [earlier audit](benchmarks/6502-loop-layout/README.md#what-else-is-worth-doing)
predates the loop layout selector. The new controls are the two
[qualified suite images](benchmarks/6502-loop-layout/images.csv) at
`$2000` from `dde9658f`. These experiments edit and reassemble their
listings, holding the selected block order fixed. They estimate the
opportunity. A compiler build must independently prove legality and
select layout again at its own addresses.

| Independent edit | Bytes per site | Saving at the edited site on either runtime |
|---|---:|---:|
| Skip the BSORT reload after the indexed compare | 3 | 32,385 swaps × 4 = 129,540 cycles |
| Skip the second zero load in SIEVE1028 / SIEVE1899 | 2 | 292,980 / 300,040 cycles |
| Replace the low-byte reload with TYA in SIEVE1028 / SIEVE1899 | 1 | 146,490 / 150,020 cycles |

Applying all five edits to each full image saves **nine bytes**.
The standalone XEX falls from 5,717 to 5,708 bytes and cartridge from
5,003 to 4,994. Local cycles include taken-branch page penalties and
exclude fill helper bodies.

| Routine | Procedure bytes | Standalone cycles | Cartridge cycles |
|---|---:|---:|---:|
| BSORT | 72 → 69 | 1,919,387 → 1,789,847 | 1,983,903 → 1,886,494 |
| SIEVE1028 | 159 → 156 | 7,443,326 → 7,003,856 | 7,443,986 → 7,004,516 |
| SIEVE1899 | 177 → 174 | 13,749,666 → 13,299,606 | 13,536,716 → 13,086,656 |

**The cartridge BSORT saving drops to 97,409 cycles.** Shrinking both
sieves moves its internal no-swap branch from `$2FFE` to `$2FF8`.
The original next PC and target were `$3000` and `$3010`. After all
edits they are `$2FFA` and `$3007`. Each of 32,131 taken branches now
costs one extra cycle. Changing only the sieves makes the unchanged
BSORT routine slower. Measure every affected procedure in the combined
image before drawing conclusions from a local saving.

## What the backend already knows

* [Machine values](../src/mir6502/analysis/machine_values.rs) already
  track constants, direct bytes, indexed bytes with a known index value
  and N/Z provenance. `CompareDirectIndexedBytes` can establish A from
  its **left MIR operand**. In [BSORT](../samples/benchmarks/bench/bsort.act)
  that is the element at `i+1`. The loop-carried X has no single exact
  value at the join, so this lookup alone cannot discharge the proof.
* [Late register reuse](../src/mir6502/late_cleanup/register_reuse.rs)
  first handles fixed-pair `OffsetPointerByIndirectByte` expansion
  and direct fixed-ZP byte loads. The [indexed rules](../src/mir6502/late_cleanup/register_reuse/values.rs)
  run independently, including in routines without an expansion.
  [Earlier copy forwarding](../src/mir6502/materialize/register_copies.rs)
  also has a different direct-load and store contract.
* The [paged-Y emitter](../src/mir6502/emit.rs#L4972) finishes by
  storing the pointer high byte, loading zero and storing the pointer
  low byte. [Machine effects](../src/mir6502/analysis/effects.rs)
  conservatively clobber A and flags for general indexed preparation.
  The [paged-Y protocol](../src/mir6502/verify.rs#L2520) checks how Y
  reaches a consumer. It does not prove that the index in memory still
  equals Y after a store.

## Proof boundary

MIR6502 owns the facts and the rewrites. Consume typed operations,
resolved storage, the current CFG and actual post-home liveness.
SemIR, verified NIR and the ABI stay unchanged. Emission implements
the selected operation and reports layout. Keep the decision visible
in the pre-emission MIR and independent of tracing.

Use the [post-home context](../src/mir6502/rewrite/context.rs) and
[structural rewrite checks](../src/mir6502/rewrite/posthome.rs).
Keep exact machine values for established cases. Add bounded queries
for the producer, consumer and intervening effects below. Bind every
answer to the current routine generation and operation sites. Rebuild
or remap those sites after an edit, including fused compare producers.
A fresh path query avoids introducing a loop-wide identity for an
unknown X or Y. Two unknown facts never prove equality.

Prove three things separately for each proposed replacement.

1. **Register contents.** The producer guarantees the required value
   on every admitted path. Neither a possible clobber nor a coincidental
   instruction in one listing establishes a result.
2. **Read validity.** Any removed memory read must be ordinary,
   repeatable and still yield that byte. Check physical aliases as
   well as typed identities. This obligation is empty for an immediate.
3. **Machine state.** Preserve each live register, N, Z, C, V, stack
   effect, scratch write and outgoing edge. Use definite definitions
   for liveness and possible writes for invalidation. An equal byte in
   A gives no general proof about flags.

Begin with adjacent operations within a block and the single branch
edge described below. Reject extra predecessors, unproved entry paths,
edge arguments, opaque transfers, calls, helpers, machine blocks,
barriers, volatile accesses and unrelated intervening operations.
No propagation around a backedge or new global dataflow pass is needed.

## 1. Consume zero left by paged address preparation

Both sieves have the following selected operations in their marking body.

```text
MaterializeIndexedAddress  PagedIndirectIndexedY(pair), scale 1
LoadImm                   A, byte 0
StoreIndirect             same pair, offset 0, source A
```

Specify the successful scale-one paged form's result in the
[pseudo-machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md).
The pair holds the page base of the effective address. Y holds the
effective low byte. A is zero, Z is set and N is clear. The final
`LDA #0` establishes these flags and `STA pair.low` preserves them.
C and V retain the arithmetic results of address preparation. The
removed immediate would leave both untouched.

Delete only the second `LoadImm`. Preserve the two pointer writes in
order and the indirect store itself. Require the exact prepared pair
and offset-zero protocol. Keep the result valid across every legal
emission of this form. Update the specific machine definitions, value
and flag queries and verifier tests together. Keep the existing
conservative effects for other address forms. Avoid exposing a new
general constant-folding opportunity in unrelated passes by accident.

A nonzero base low byte still permits reuse of zero. It generally
prevents the next optimization because Y then contains a sum.

## 2. Use the indexed byte already in A on a branch edge

Accept the unsigned, flags-producing
[indexed compare](../src/mir6502/emit.rs#L5997) immediately feeding
its own conditional branch. The swap successor begins with a byte
load into A from the same left base, displacement and absolute indexed
mode, using the same X or Y. Require a single incoming edge from that
producer and no other entry. Check the actual producer and successor
IDs independently of physical fallthrough or branch inversion.

The compare executes `LDA left,index` followed by `CMP right,index`.
CMP and the branch leave A and the index unchanged. Match both
addresses by storage identity, checked byte offset and index register
over this small region. The proof holds even when the value of X is
unknown at the start of the region. Decline a differing base, offset,
mode or index, a signed or materialized Boolean comparison, or any
intervening clobber. Keep the compare, branch, temporary store and
remaining swap operations.

The branch consumes compare flags. After that branch, the original
reload would set N/Z from the byte while CMP set them from a difference.
Require both flags dead after the removed load, or independent proof
of the same live flag results. Initially accept dead N/Z only. C and V
are unchanged by the deleted load. Check both indexed operands and
possible preliminary bus reads for observability or read side effects.

## 3. Use Y for the low byte after the indirect store

For an aligned base, scale one and a coherent word index, preparation
leaves Y equal to the exact low byte read from the index. Require the
base low byte to be zero by construction or by a placement invariant
that survives relocation. A convenient address in one linked image
is insufficient. The matching offset-zero store from A preserves Y.
It can still overwrite the memory that the next load would read.

Prove that the two scratch writes and the complete possible indirect
write footprint are disjoint from the index bytes. Require the same
low byte at the following consumer, no intervening change to Y, and
an ordinary removable read. Only this local proof may carry equality
across the store. Retain the general `StoreIndirect` unknown-write
effect. Replacing `LDA low` by `TYA` produces the same A, N and Z and
preserves C, V and Y. It also works when the subsequent addition carries.

There are **two different consumers** in the selected MIR.

| Consumer | Representation and required change |
|---|---|
| [SIEVE1899](../samples/benchmarks/bench/sieve1899.act) | The byte load is explicit. Use a byte `Move` from Y to A. Preserve both additions, carry flow and stores. |
| [SIEVE1028](../samples/benchmarks/bench/sieve1028.act) | [AddByteToWordMem](../src/mir6502/emit.rs#L5516) loads low internally. Give this operation an explicit low-byte input choice, memory by default or the current Y under the same proof. |

For the second form, represent the Y read, removed low read and
unchanged conditional high-byte update in typed MIR6502. Emit `TYA`
in place of the internal load. Preserve the existing CLC, ADC, low
store, BCC and conditional high INC, including their path-dependent
flags and memory effects. Teach verification, effects, printing and
costing the choice. Reject an unproved Y input. Do not expand a
conditional carry update into an unconditional high-byte write.
The two consumers can qualify independently of zero-load removal.

## Memory and range evidence

Follow the [ordinary, volatile and device access policy](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md).
Explicit volatility, a volatile alias, hardware or bank-switch effects,
executable overlap and missing access provenance block read removal.
A direct store to ordinary RAM can still invalidate a value through
a physical alias. Fixed ZP source storage remains source storage.

The existing [physical memory queries](../src/mir6502/analysis/record_bases.rs)
answer different questions. In particular, `ordinary` and
`retention_ram_range` stop below `$8000` for their normal RAM window.
BSORT's table is an absolute array starting at `$8000`. The sieve
indices are absolute source globals at `$E2` and `$E4`. Requiring an
allocation-owned object would miss these examples. Widening that
window globally would grant unrelated optimizations new permissions.

Introduce a narrow **repeatable byte read** query. Start with ordinary
placed data and these two additional cases for the Atari profiles.

* Admit a direct byte of a declared nonvolatile scalar in
  [application ZP](../src/callee6502/sys_cio.rs#L141) when the selected
  home is outside ABI reservations, scratch and protected ranges.
* Admit an indexed byte of a declared nonvolatile array at a fixed
  address when its bounded data accesses stay inside the declaration
  and ordinary application RAM. For the standard profiles this includes
  program data in `$8000..$9FFF` below the Action! cartridge. Require
  the target mapping to support that use. Reject device or bank-switch
  overlays, including any observable preliminary bus read on a carry.

Both cases require checked addresses, stable storage and exclusion of
code and explicit device aliases. Use identical criteria in both
runtimes. Decline an unknown mapping. This read permission grants no
ownership, capacity, permission to remove writes or general no-alias
fact. In particular, proving the sieve store disjoint from the index
permits reuse of the ZP byte alone. The indexed store still executes.

Use a short, current MIR guard proof where a full byte or word range
is too broad. Require the selected guard edge to dominate the access,
no alternative entry and unchanged tested bytes to the use.

* BSORT's unsigned `CPX #$FE` continuation gives `0 ≤ X ≤ 253`.
  The two offsets reach bytes 0 through 254 of the declared 255-byte
  table. A full 256-value X range would overrun that declaration.
* Both sieve guards compare `#$1F` with the high byte and continue
  on carry set. The high byte is at most `$1F`, giving the inclusive
  word range `$0000..$1FFF`. With fixed base `$8000` the write spans
  `$8000..$9FFF`, disjoint from the two ZP index pairs. Use the
  actual selected high byte and prove its connection to the low byte.
  An array declaration alone does not bound an unchecked index.

Use checked wide arithmetic for interval endpoints, base plus offset,
and scale. Decline wrap, unknown layout, an unproved guard, a pointer
or index overlapping scratch, and any store that may hit the reloaded
byte. Keep these questions separate from call-site range projection.

The [implemented range checks](../src/mir6502/late_cleanup/register_reuse/ranges.rs)
accept declared globals with ordinary placement or fixed addresses.
A guard can narrow the range only at the first operation on its unique
continuation. Y forwarding also needs a fixed page-aligned base and a
coherent word. Unresolved volatile accesses block these read removals.
For direct volatile transfers with known addresses, exclude the actual
bytes touched, including both bytes of a word. Keep the general alias
and barrier rules unchanged.

## Selection and rollback

Use the [late cleanup transaction](MIR6502_LATE_CLEANUP_DESIGN.md#instruction-exposure-and-register-reuse)
after home selection, alongside the existing register reuse and before
direct parameter consumption. Keep a separate qualification switch
under the peephole, late cleanup and register-reuse gates. Disabling
this extension must preserve the existing fixed-pair optimization.

* Add a cheap typed shape check for the new families. The
  [logical discovery path](../src/mir6502/late_cleanup/mod.rs#L670)
  can return early before a physical map exists. Let a plausible
  physical candidate reach that map even in a routine with no dead
  stores or fixed-pair expansion. Leave unrelated routines untouched.
* Apply the existing post-home rewrite discipline to one current proof
  at a time. Preserve frames, order, helper choices and callee contracts.
  Replay from the original input with proposed physical addresses.
  Require the same edits and revalidate earlier decisions. If later
  spill pruning can move a dependency, replay the proof there or
  exclude that pruning proposal.
* Retain strict whole-image shrinkage and the existing preservation
  checks. A failed proof leaves the original operation in place.
  A failed transaction restores the complete control. Reuse its
  existing measurements. No extra selector, per-site emission, new
  placement search or per-loop retry.
* Run [loop layout](../src/mir6502/mod.rs#L733) once on the selected
  image with its new offsets. Keep its equal-size acceptance rule
  independent. Include changes in layout decisions and branch page
  costs in runtime qualification.

Enable `enable_register_value_reuse` in `Mir6502Config::optimized()`.
The default configuration leaves it off. A placement-dependent edit
excludes subsequent spill pruning that could invalidate its proof.

Report the producer and consumer sites, operation kind, chosen
replacement, refusal reason and final acceptance in the existing
[trace](MIR6502_PHASE_TRACING.md). Separate possible sites, applied
rewrites and changes surviving selection. Tracing must supply no proof.

## Qualification and limits

Use synthetic routines independent of the suite. Check both X and Y,
reversed operand order, both branch outcomes, live N/Z, preserved carry,
an index clobber, a second predecessor and a backedge. Exercise aligned
and unaligned bases, low-byte carry, pointer and index aliases, an
indirect write to the index itself, volatile barriers and device reads.
Include a case where only the immediate can disappear. Verify the
compound update with and without a high-byte increment.

Compare disabled, individual and combined changes on both runtimes.
Use the [linked execution oracles](benchmarks/6502-loop-layout/qualification.md#reproduction)
at `$2000` and a page-sensitive second origin. Check ordered swap and
marking writes, every bitmap, zero-trip entries, results, flags, stack
and guards. Reassemble and relocate MADS listings. Rebuild the
[30-image matrix](benchmarks/6502-loop-layout/images.csv), including
TN and Mr. Robot. Report final sizes, cycles, emissions, probes and
compile times. Require no growth and investigate every measured
slowdown before enabling the extension. The [static survey](benchmarks/6502-loop-layout/README.md#scope-and-recommendation)
found the exact sequences only in the suite. Broader wins remain open.

Leave pointer initialization motion, longer register lifetimes,
swap-temporary elimination, loop rotation and new alias assumptions
outside this decision.

### Measurement provenance

The [36 rows](benchmarks/6502-loop-layout/register-reuse.csv) use the
[listing assembler](benchmarks/6502-codegen-refresh/trials.py), fresh
MADS labels and the [VM oracle](benchmarks/6502-loop-layout/measure.rs).
The unchanged listings reassembled byte-for-byte. Each runtime has six
full builds. The unsuffixed row is the control. `a` omits the second
`LDA $8001,X` on the swap path. `zero` omits the immediate between
`STA $AC` and `STA ($AC),Y` in both marking bodies. `y` changes the
following ZP reload to `TYA` in both. `zero-y` combines the sieve
edits and `all` includes the swap edit as well.

[py65](benchmarks/6502-loop-layout/check_cycles.py) matched all 36
`local_model` totals. The `min_saved` and `max_saved` columns shift
the executed branches of each pair by the same 0–255 byte offset with
fixed instruction forms. A fresh compile can choose another layout.
