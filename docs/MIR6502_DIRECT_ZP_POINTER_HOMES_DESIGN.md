# MIR6502 direct indexed access through zero-page pointer homes

Implemented · 25 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_DIRECT_ZP_POINTER_HOMES_IMPLEMENTATION_PLAN.md)
· [Production qualification](benchmarks/6502-direct-zp-qualification/README.md)
· [Linked audit](benchmarks/6502-direct-zp-homes/README.md)
· [Address generation](MIR6502_ADDRESS_GENERATION_DESIGN.md#pointer-operands-and-repeated-fields)
· [Pointer scratch contract](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)

**Use the pointer where the allocator already put it.** When a parameter
or local occupies adjacent zero-page bytes, let each eligible indexed
access read that pair directly. Remove the copy into `$AC/$AD` only when
every use of the copied value is accounted for and the original pair
still holds the same address at each fetch.

Extend the [direct selector](../src/mir6502/materialize/pointer_retention/direct.rs)
in post-placement MIR6502. Use the existing peephole and pointer loop
retention gates for `-O2`, `-O3` and `-Os`. Keep placement, the ABI, NIR,
runtime providers and public options unchanged. This needs no helper,
additional zero-page bytes or runtime guard.

## What the copy costs

In [TN's Range](../samples/tn/modern/LIB.ACT#L779), the compiler already
uses the home of `c` directly for bounds checks. Before this change it
copied `$EA/$EB` to `$AC/$AD` for the length of `s`.
The selector keeps `LDY #0` and uses `LDA ($EA),Y` directly. Removing
the two zero-page loads and two stores saves eight bytes and 12 cycles
each time the setup executes.

The [experiment at cd46f259](benchmarks/6502-direct-zp-homes/images.csv)
separates three opportunities. Savings are cumulative linked bytes per
image, relative to the same control. Both runtimes agree except where
shown.

| Program | More stores under current privacy rules | All single-block cases | Include one guarded read |
|---|---:|---:|---:|
| TN or TNDBG | 0 | 43 | 83 |
| Boing | 16 | 16 | 16 |
| KALSCOPE | 24 | 24 | 24 |
| Mr. Robot practice | 0 | 8 | 16 |
| ALLOCATE cartridge / standalone | 0 | 16 / 0 | 16 / 0 |

Five same-block copies in TN account for 40 bytes. A shorter retry
branch saves three more. Five setups shared across a branch account
for the remaining 40. The trial reduced TN at `-Os` from 9,218 to 9,135
bytes on cartridge and from 9,232 to 9,149 standalone. That gives the
copy buffer 83 more bytes on either runtime.

The last two columns used a relaxed observation check. They measure
opportunity. The trial removed 56 of 82 complete copies across 32 images.
A typed read of a fixed byte alone cannot establish which write supplied
it. **Keep the copy whenever the production proof fails.**

## Which pointer can replace the copy

Start with the existing four-operation setup of the ordinary pointer
pair. Resolve the low and high source operands through `owned_pair` and
the selected frame's [object binding](../src/mir6502/ir.rs#L607). Require
consecutive offsets in the same parameter or local, two reserved adjacent
ZP bytes without wrap, and agreement with the physical map. Both bytes must
be disjoint from `$AC/$AD`. A parameter can occupy incoming argument
slots such as `$A1/$A2` when its binding and lifetime permit the access.
Adjacency in a listing supplies no object identity.

Apply the [storage access contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
to the cell and the [native indexing rules](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses)
to the pointee separately. Require an unexposed, stable home. An ordinary
pointer can have an unknown runtime value and cross a page. Keep volatile,
explicit hardware or bank accesses, unresolved physical aliases and
unclassified effects on their existing paths.

Prove that neither home byte can change between the setup and **each**
replacement address fetch. A final indirect store fetches its address
before it writes, so this proof ends at that fetch. A write between
fetches needs independent evidence of disjointness. Retain all writes
in the effects, and record the new reads of both physical home bytes so
later rewrites preserve the extended lifetime of the named object.

## When scratch writes may disappear

Keep the existing fast paths for globally unobserved scratch and a
proven complete same-block overwrite. Keep their local use and liveness
checks. The new alternative is a proof about two particular stores,
local to pointer retention.

The [ownership analysis](../src/mir6502/analysis/storage_ownership.rs)
starts each block without any local definitions. A read in a successor
can therefore look like an incoming value. The program-wide
[read inventory](../src/mir6502/late_cleanup/mod.rs) can block
deleting setups even in another routine. In Mr. Robot, the scope check
now allows the last setup in `Compose` to disappear while accounting
for both reads in `Label`. Changing the ownership of
`$AC/$AD` globally would also affect unrelated optimizations.

### Prove the origin and complete use of both bytes

Use the [post-home snapshot](../src/mir6502/analysis/posthome.rs) and
[reaching definitions](../src/mir6502/analysis/home_definitions.rs) for
the exact routine generation. Identify each definition by its
`MirHomeByte` and store `MirSite`. For the two stores and the proposed
set of consumers, require all of the following.

1. At each consumer, the only reaching definition for each lane is its
   corresponding setup store. Exclude an unwritten entry path, competing
   definitions, a partial overwrite or any possible clobber. A byte
   being definitely initialized does not establish its value.
2. In the reverse direction, every use of either store is one of the
   selected address operands. Check individual operands, including any
   second read in the same operation. Include terminators, call inputs,
   live results and routine exits. A use as ordinary data blocks removal.
3. Both old lanes are dead after the last consumer on **each** path.
   Only definite overwrites kill a value. Include aliases and account
   for reads before writes in the same operation.

Expose a narrow query for the complete use sets and incoming definitions.
The existing single-window deadness query can stop at the first outside
use. It cannot certify a list of consumers in two blocks.

### Check all physical observations

Independently retain the scratch checks for source storage, executable
ranges, exposed addresses, ABI obligations and physical overlap. Follow
the [scoped read analysis](../src/mir6502/late_cleanup/scoped.rs) when
classifying observations against the original program. Never infer
privacy from a reservation or from an operation's fixed-address spelling.

* Match selected operands to the two proven stores. For a retained read
  in the same routine, exclude both deleted definitions on every path
  to that read, including paths around loops.
* For a generated reader elsewhere, prove that every overlapping byte
  comes from independent local definitions on all entry paths. For a
  pair read, cover both lanes. An independent calculation can produce
  those bytes without matching the direct-access pattern. Reject a
  possible incoming value, an intervening call or barrier that breaks
  the proof, or a dependence on what the edited routine returns.
* Keep obligations for callers, callbacks, interrupts, machine operands
  and named objects borrowing scratch. Check indexed and wrapping ranges
  as well as direct addresses. An unresolved observation blocks this
  alternative. Unspecified scratch residue gives no exemption for a
  live value.

The [reader check](../src/mir6502/late_cleanup/scoped/pointer.rs)
tests ABI lanes directly. Any source storage overlap blocks the edit,
so the check can skip certifying individual storage lifetimes. An
unrelated reader can retain its own lane across a direct call only
when the physical write summary, including argument setup and transitive
writes, proves that lane unchanged. An unknown summary breaks the proof.
Calls remain outside the matched access.

The standalone ALLOCATE fixture includes a machine observation of
`$A3–$AF` in `ACTION.RUNTIME.RESIDENT::PrintF`. Keep that veto. Removing
it requires separate evidence about the invocation. Apply the same rule
to either runtime provider.

## Bounded access patterns

Replace only the pair operand and remove its complete setup. Preserve
explicit byte offsets on `LoadIndirect` and `StoreIndirect`. Keep
`FixedIndirectIndexedY` accesses dependent on the existing Y value.
Preserve the index calculations, eight-bit wrap, address carry,
16-bit wrap, order and number of target reads and writes. Prove the
removed loads' A and N/Z results dead or overwritten before use on all
paths. Preserve live registers, flags, carry chains and exit summaries.

| Region | Allowed operations and limits |
|---|---|
| Simple store | Load an immediate or independent byte into A. Keep an optional immediate AND and an independent Y load, or use the existing Y. Boing and KALSCOPE qualify under the current privacy checks. |
| Computed index | Preserve the byte addition and transfer to Y, then reload an independent payload for the store, as in `InputLine`. Check the placed reload address. |
| Byte update | Redirect both the load and final store through the same home. Preserve the intervening immediate addition or subtraction, index and flag behavior. |
| Word read | Redirect both byte reads in order. Allow the intervening compare or addition and a proven independent result store such as staging the low byte in `$AE`. Keep the high-byte access and carry dependencies intact. |
| Guarded read | Redirect the first read and one conditional second read under the edge rules below. The indexes may differ. |

### One conditional edge

The setup block reads a byte and branches on the original test. Exactly
one outgoing edge carries the pair to another read. The other edge must
have both lanes dead on entry. The consuming successor must have the
setup block as its only predecessor, with no alternate entry or backedge
into it. Allow only independent index preparation before the second
read. Both lanes must die there, before any subsequent call.

This permits a loop that creates a fresh setup on every iteration.
It preserves the guard on `s(i+1)` in `Range`, the length checks in
`Print` and `PrintFname`, and both reads of the same byte in `Convert`.
Never speculate the second load, reuse the first result or move a
`Putchar` or `Ascii` call. Exclude calls, machine blocks, barriers and
unproved writes throughout the matched region.

## Selection and replay

After the ordinary retention rewrites, match surviving setups in
[one batch](../src/mir6502/materialize/pointer_retention/direct/scoped.rs).
Check the original readers, the input to this batch and the resulting
program against their own operation positions. A single routine snapshot
serves every candidate in one immutable generation.

Discover disjoint edits in deterministic order in the existing
[pointer-retention pass](../src/mir6502/materialize/pointer_retention.rs).
Share the read inventory and per-generation analyses. Bind the proof
to the routine, generation, blocks, original operations, lane definitions,
consumer sites and branch edges. Apply a two-block change atomically.
Use the [rewrite driver's](../src/mir6502/rewrite/driver.rs) splice rules
to preserve fused compare producer references. Reject stale references,
overlapping edits or a changed test or target.

Recompute facts after edits. Keep the original readers available for
proof replay and recheck retained readers against the selected program.
Two deletions cannot justify each other by relying on a definition that
also disappears. Never use an operation index from a different generation.

Use the existing linked comparison and [late preservation checks](../src/mir6502/late_cleanup/preservation.rs).
Replay from the unchanged input with the candidate physical map and
require the same program, verified MIR, unchanged frames and preserved
observable exits. Require a smaller emitted image. Neither code nor home
storage may grow in any affected routine. On failure retain the input to
the trial. Add no per-site emission, subset retry or placement search.

## Qualification and limits

The [production results](benchmarks/6502-direct-zp-qualification/README.md)
match every size-build image and copy location from the final experiment.
The following checks also apply to future extensions.

* Exercise each accepted pattern and isolate rejection for a single
  live lane, mixed definitions, incoming values, a use as data, source
  mutation, observed A or flags, borrowed storage, caller reads, opaque
  ranges, alternate predecessors, stale proofs and changed layouts.
  Include unrelated readers with and without independent definitions.
* Compare enabled and disabled builds on the [audit matrix](benchmarks/6502-direct-zp-homes/README.md#reproduction)
  for all three goals and both runtimes. Check final listings, branch
  relaxation, existing address helpers, relocation at two origins and
  MADS reassembly with LF and CRLF. Explain any change outside the
  identified sites.
* Compare VM outputs, ordered accesses, stack and [cycles](benchmarks/6502-direct-zp-homes/timings.csv)
  at zero and maximum lengths, page crossings, wrapped indexes and
  both branch outcomes. Measure TN's copy and panel workloads separately.
  The trial saved 5,012 cycles in the cartridge copy with a 512-byte
  arena. Layout changes added 832 cycles when opening two 64-file panels
  standalone, even though that workload entered none of the edited routines.
* Track [compiler work](benchmarks/6502-direct-zp-homes/work.csv).
  TN stayed at 24 emissions and 144 inner probes. Investigate the extra
  emission seen in cartridge ALLOCATE and both Mr. Robot trials.

Leave temporary pairs such as TN's `Pull`, partial or register-fed
setups, pointer arithmetic, multi-store sequences and general propagation
across control flow for separate evidence. No sample name, address from
a listing or expected saving participates in selection.
