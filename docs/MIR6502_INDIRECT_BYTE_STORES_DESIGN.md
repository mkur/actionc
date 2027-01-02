# MIR6502 indirect byte stores with the destination index in Y

Implemented · 27 December 2026 · Action! on Atari 8-bit · Cartridge and standalone
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_INDIRECT_BYTE_STORES_IMPLEMENTATION_PLAN.md)
· [Production results](benchmarks/6502-displaced-stores/release/README.md)
· [62-image audit](benchmarks/6502-displaced-stores/README.md)
· [Pointer scratch and native indexing](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)
· [Byte index cleanup](MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md)

**Keep the captured pointer unchanged and let `STA (zp),Y` add the byte
index.** Reserve Y from the point where MIR6502 would advance the pointer
until the store. A computes the byte to write. If the source is an
absolute indexed load, use X for its independent index.

This is a [common optimization](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations)
under `-Os`, `-O2` (the default) and `-O3` on both runtimes. Both forms
save bytes and cycles. Require peepholes and late private-store cleanup.
This local addressing choice needs no new Action! syntax, NIR operation,
zero-page allocation, runtime helper or 65C02 instruction.

## What changes on a 6502

The corrected [TN directory copy](../samples/tn/modern/TN.ACT#L1130)
uses a one-based length and skips the two-character drive prefix.

```action
FOR i = 1 TO j DO
  s(i) = fname(i+2)
OD
```

Both versions first copy the current value of `s` into `$AA/$AB`.
The following instructions start **after** that common capture.

```text
Before, 24 bytes                  After, 11 bytes
LDA i                             LDY i
CLC                               LDX i
ADC $AA                           INX
STA $AA                           INX
LDA #0                            LDA fname,X
ADC $AB                           STA ($AA),Y
STA $AB
LDY i
INY
INY
LDA fname,Y
LDY #0
STA ($AA),Y
```

The first read of `i` determines the destination. The second determines
the source. Keeping both reads in order means the rule also works for
`dst(d)=table(s+2)` when `d` and `s` are different variables. Neither
equality of their values nor stability between reads is required.

For a captured base `B` and unsigned byte `d`, both versions write once
to `(B + d) mod 65536`. The processor supplies the page carry. For
`B=$40FE` and `d=3` the store reaches `$4101`. The source index wraps
separately at eight bits. For `s=$FF`, `s+2` selects element one.
Folding the two into the table address would select element 257.

## Scope and evidence

The original `-Os` [linked trials](benchmarks/6502-displaced-stores/trials.csv) at
`3a6eacbd` used `count_both` for TN, `both` for QR_1D and `mask` for REAL.
The four `count` controls match the corrected TN sources at `b53f8856`.
These are estimates from whole-image substitutions. Production selection
can change outlining, branch reach and page placement.

| Independent source pattern | Images | Sequence bytes | Bytes saved per image | Cycles saved per store |
|---|---:|---:|---:|---:|
| [TN and TNDBG](../samples/tn/modern/TNDBG.ACT#L1397) • indexed source with two steps | 4 | 24 → 11 | 13 | 18 |
| [QR_1D](../samples/benchmarks/bench/qr_1d.act#L63) • plain indexed source | 4 | 22 → 9 | 13 | 18 |
| [REAL StrR](../samples/toolkit/modern/REAL.ACT#L133) • masked scalar | 2 | 20 → 8 | 12 | 16 |

The estimate is **128 bytes across ten images** including repeated
builds. TN cartridge goes from 8,845 to 8,832 bytes in the trial. The
[eight-character path](benchmarks/6502-displaced-stores/tn.csv) takes
1,172 cycles instead of 1,316, a saving of eight times 18. The earlier
`s(i-2)` loop copied the dot past a full slot. Exclude its results from
the baseline and keep the source fix independent of code generation.

The [first balanced and speed builds](benchmarks/6502-displaced-stores/release/README.md#balanced-and-speed-builds)
saved 76 bytes across six images per goal in REAL and QR_1D. Sharing
the earlier index simplification also enables this store in TN and TNDBG.

## Two accepted forms

Match contiguous, typed, post-home MIR in a single-entry window. Locate
the complete original capture of both lanes of scratch pair `P` in the
same block. Keep those producers. Require an `AdvanceAddress` of
`IndirectIndexedY(Fixed P)` by `Def(Reg(A))` at scale one, followed by
one of the value computations below and `StoreIndirect` of A through
the identical pair at offset zero. Check the actual unsigned byte
producer. A low lane of a wider computation is insufficient.

Replace the final operation with a byte `MirOp::Store` from A to
[`MirAddr::FixedIndirectIndexedY`](../src/mir6502/ir.rs#L1281).
This form consumes the current Y. The original `StoreIndirect` at
offset zero requests Y equal to zero. Simply deleting the advance
would write to the base. Preserve the indirect write and its conservative
memory effects in all analyses.

### Absolute indexed source

Require a direct byte load into A immediately before the advance.
Retarget that load to Y. After the advance accept a direct byte load
into Y, zero to three unit steps in one direction on Y, and a byte
load into A from `AbsoluteIndexedY`. Retarget the second load and its
steps to X, then use `AbsoluteIndexedX` with the same symbolic base,
addend and relocation. Preserve each index cell's identity and width.

Use the existing `UpdateReg` operations for `INX` or `DEX`. This covers
the short steps produced by [byte cleanup](../src/mir6502/late_cleanup/byte.rs#L166).
All three goals can simplify TN's `fname(i+2)` into two unit steps.
The store rewrite consumes the steps when present and independently
checks that it can use X.
Require legal encodings in both layouts. The [address resolver](../src/mir6502/emit.rs#L1365)
can use absolute,Y for a zero-page base that it cannot encode through
`AbsoluteIndexedX`. Decline that case. Substituting zero-page,X would
wrap the effective address inside page zero.

### Direct scalar source

Keep the byte index producer in A and replace the advance with `TAY`.
Allow one direct byte load into A, optionally followed by a byte
`AND` with an immediate mask. Both overwrite A without consuming the
old A, Y or arithmetic flags. X stays untouched. In REAL the resulting
sequence is `TAY / LDA c / AND #$7F / STA ($AC),Y`.

Keeping the producer intact allows the repeated pointer setup and
index load to remain eligible for outlining. The audit sees a `JSR`
immediately before `TAY` in the linked image. Match the underlying MIR
before outlining, with no recognition of helper names or calls across
the window.

## Required proofs

### Access identity and Atari bus effects

Use the existing [native indexing contract](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses).
An ordinary nonvolatile buffer can cross a page without a runtime guard.
An NMOS 6502 performs a preliminary read for an indexed store. With
`B=$D0FF` and `Y=1` it can read `$D000` before writing `$D100`.
Advancing the pointer first and storing at Y zero reads `$D100`.
Matching the final write address alone cannot authorize this change.

The [indexed base collector](../src/mir6502/lower/indexed_bases.rs#L38)
retains its copy proof for two pointer-indexed operands bound to
parameter or local slots. TN and QR_1D use global destination cells.
REAL stores an arithmetic result. A separate [store collector](../src/mir6502/lower/indexed_bases/stores.rs)
uses verified NIR during MIR6502 lowering to check the destination
independently of the source expression.

Store the permission per access alongside the [MIR frame's indexing
facts](../src/mir6502/ir.rs#L416). A global such as TN's `s` is reused
for several buffers. Start at the value reaching this store. A complete
assignment before the loop can kill earlier values, provided the back
edge and all other incoming edges are covered. Never grant every use of
the cell permission because one assignment was safe.

* Bind the destination access to the owning routine, its typed byte
  store and the original pointer cell, including global `SymbolId` or
  the routine's parameter/local identity. Retain the origin restrictions
  and explicit page obligations with that binding. Reconnect it to the
  exact two-lane capture in the current MIR. If several origins can
  reach a capture, require permission on every path. A numeric ZP
  address, a debug name or a stale operation index cannot identify it.
  Drop the opportunity if a transformation loses the correspondence.
* Distinguish the pointer cell from its target. QR_1D's `$E0` holds a
  changing screen address. A load of the OS screen pointer must stay
  ordered. TN obtains `s` through a table of path slots. Preserve the
  restrictions of the possible table entries and of pointer updates.
  An ordinary incoming buffer such as REAL's `s` can have an unknown
  address. A known device origin passed to a parameter or forwarded
  through a table still restricts the access.
* Reject volatile operations, explicit device or bank-switch accesses,
  unresolved aliases of protected storage, missing bindings and opaque
  origins. For explicitly addressed RAM require the existing physical
  proof to cover preliminary and final accesses in each layout. Check
  the actual adjusted base. A page fact for a pointer before arithmetic
  does not establish its current page. Check the source access and the
  index cells independently. Never infer permission from a successful
  assembly trial.

### Scratch lifetime and ordering

* Admit the compiler's destination and ordinary pointer pairs
  (`$AA/$AB` and `$AC/$AD`) by their [typed roles](../src/mir6502/analysis/storage_ownership.rs).
  Check both lanes, their reservations, bindings and physical aliases.
  Require a complete reaching capture with no alternate entry, partial
  redefinition, intervening write, call, machine block or barrier.
* The old pair holds the effective address. The new pair holds the
  original base. The value computation must be unable to observe that
  difference, including an indexed source whose possible range overlaps
  a lane. Require [both lanes dead after the store](../src/mir6502/rewrite/context.rs#L882)
  and apply the [physical observation checks](../src/mir6502/late_cleanup/scoped.rs)
  for supported aliases, ABI inputs, live compiler values and execution
  storage. Scratch residue alone has no preservation requirement.
* Retain the source read before the destination write. Buffers may
  overlap. A store can change a pointer cell or index used on the next
  iteration. Preserve the original recapture and reloads on every path.
  No loop hoisting, read merging or caller-wide disjointness assumption
  follows from this rule.

### Registers, flags and control flow

At the original store's exit, require Y and C/V/N/Z dead, plus X for
the indexed source. A must still contain the stored value. Include
successors, return obligations and known callee effects in
[machine liveness](../src/mir6502/analysis/machine_liveness.rs).
Reject a live output instead of adding a spill or restoring flags.
Use the existing binary arithmetic contract.

Recheck [incoming flags](../src/mir6502/late_cleanup/byte.rs#L235) on
the changed routine. Removing the addition can expose incoming C or V
to a nested call even when local liveness accepts the edit. Preserve
every published entry guarantee, roll back failing edits for that
routine and retain the whole-program callee check.
The [audit's flag probe](benchmarks/6502-displaced-stores/REPRODUCE.md#trial-checks)
found no change to the published contracts. Its unknown answers for
TN and REAL supply no local deadness proof.

## Selection and validation

Use [late cleanup](../src/mir6502/late_cleanup/mod.rs#L446) immediately
after `byte::apply` and before direct parameter consumption. This sees
TN's source offset already expanded into two `INY` operations. Discover
on that current body and refresh affected analyses after any prior
splices. Match disjoint windows and apply edits back to front. Preserve
block identities, successors and [fused compare producer identities](../src/mir6502/rewrite/driver.rs#L556).
Decline a window containing a referenced producer or an interior entry.

Include a cheap shape predicate in [logical discovery](../src/mir6502/late_cleanup/mod.rs#L671)
so a store-only opportunity reaches physical checking even with no
deletions. Build evidence lazily per immutable input. Record the form,
site, operands and changed operations separately from dead-store
deletions. Require exact replay under the proposed physical map and
[outlined layouts](../src/mir6502/late_cleanup/mod.rs#L650). Verify the
combined MIR, earlier placement decisions, callee contracts and captures.
Keep the existing strict packaged-size comparison for the joint cleanup.
Use normal downstream outlining, relaxation and branch selection.
Add no per-site emission or placement search.

### Qualification

1. Exercise both forms with independent indices, plus and minus steps,
   both scratch pairs, direct and relocated operands, and a later fused
   comparison. Run all 256 index values at aligned and crossing bases.
   Change the cell between reads and test overlapping buffers. Compare
   the written address, memory, access order and all required live outputs.
2. Reject a live register, flag or pair lane, a stale binding, a partial
   capture, an indexed read of scratch, a device origin hidden by a join,
   a volatile access, an intervening call, an unsupported X operand,
   a scaled or word index and a nonzero store offset. Keep the control
   when verification, replay or profitability fails.
3. Compare enabled and disabled builds at `b53f8856` or a common later
   baseline across the [62-image matrix](benchmarks/6502-displaced-stores/images.csv).
   Use the corrected [TN controls](benchmarks/6502-displaced-stores/tn.csv),
   both runtimes, the [path boundary regression](../tools/vm-runtime-tests/tests/support/tn_directory.rs#L290)
   and representative QR_1D and REAL executions. Verify native and
   shifted listings with LF and CRLF, fixups, entry points and page costs.
   Report actual XEX deltas, rejection reasons and emission counts.
   Investigate any size regression or missing family. Compare each goal
   against its own baseline. Check that the default matches `-O2`, that
   eligible scalar and indexed stores improve under every goal and that
   disabling peepholes or late private-store cleanup prevents the rewrite.

## Deferred cases

Keep the two reads even for identical cells. Sharing one read needs a
stability proof and saves no further bytes in the corrected TN loop.
[Plasma’s original page copy](../fixtures/runtime/plasma_startup.act#L44) needs Y for the indirect
source as well. Its 26-byte trial moves the destination read past the
source, and the 13-byte source-only change concerns loads. Defer both.
Static destination bases in Bobs and MrRobot need a separate absolute
indexed store decision. Exclude cross-store Y reuse and any change to
loop induction or zero-page placement.
