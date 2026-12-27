# MIR6502 pointer scratch and native indexed accesses

Implemented · [Compiler results](benchmarks/6502-pointer-scratch/README.md) · [Implementation plan](archive/implementation-plans/mir6502/MIR6502_POINTER_SCRATCH_OBSERVATION_IMPLEMENTATION_PLAN.md) · 23 December 2026 · Audited at `844cf2c6`

**Use unguarded `(zp),Y` for eligible ordinary byte copies.** A runtime
pointer may cross a page. Its address need not be known at compile time.
Keep the original effective addresses, evaluation order and data accesses.
Protect volatile storage and explicit hardware accesses separately.

**Compiler scratch belongs to the compiler.** Action! programs must leave
the MIR6502 pointer workspace to the compiler. Its contents after an
operation are unspecified. The compiler may omit a scratch write, use
a different pair or leave different bytes behind.

The compiler still has to preserve every live value it assigns to those
bytes. A compiler-generated pointer and an ordinary local can use the
same two physical bytes at different times. Resolve each read against
the definition it consumes.

## What an Action! pointer can observe

The [pointer workspace](../src/mir6502/analysis/storage_ownership.rs)
uses $AA/$AB for the destination, $AC/$AD for the ordinary pointer and
$AE/$AF for the index. User code must neither allocate data there nor
read or write it through raw addresses, aliases or inline assembly.
Declaring a byte at $AA does not claim that address. The same applies
to a pointer assigned $AA. An explicit ABI contract can assign a value
to a lane for a particular operation.

The [allocator](../src/mir6502/parameter_homes/zero_page.rs) can lend
workspace bytes to a named object. Accessing that object by its Action!
identity remains supported. Its value has the normal lifetime and must
survive any overlapping use. The rule applies only to compiler scratch.
It gives no general permission to clobber ZP, ABI results or OS storage.

The [storage access contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
covers compiler-chosen homes, and the
[observation contract](MIR6502_STORAGE_OBSERVATION_DESIGN.md#semantic-boundary)
covers active compiler scratch. The decision here clarifies the treatment
of explicit numeric references to that workspace. At the audited revision
the compiler accepted the two $AA examples and conservatively preserved
their reads. The optimizer now checks the live uses of both scratch
pairs before deleting their setup. The compiler adds no diagnostic.

| Access | What MIR6502 must preserve |
|---|---|
| An ordinary array or pointer access | The pointee, evaluation order, overlap between buffers and observable reads and writes. The access alone does not expose an unrelated hidden home. |
| A pointer passed by value | Its value and effects on the pointee. Taking the address of the pointer cell separately exposes the cell. |
| Supported fixed storage, a raw address, or a numeric address forwarded through another cell or call | All possible physical overlaps with program data, including either lane, indexing and 16-bit wrap. A missing bound can block the rewrite. |
| A user read of leftover pointer scratch | No particular result. A later read alone cannot require the compiler to manufacture the old scratch contents. |
| A typed compiler scratch use | The definition consumed at that site. A reservation alone establishes neither ownership nor deadness. |
| An ABI input, result, persistent local, machine operand or callback | The corresponding entry, exit, lifetime and physical obligations, even if the same byte serves as scratch elsewhere. |

For example, writing through a pointer that explicitly targets its own
low byte can redirect the next store. Reading a ZP pair afresh each
iteration and caching it across stores need different proofs. Always
keep the actual write in the effect summary. An unclassified access
cannot acquire ordinary program-data provenance merely because the
compiler stored the address in a private cell.

## Native indexed accesses

For an ordinary nonvolatile byte access, the program may rely on the
requested read or write. The target may use an addressing mode with
incidental bus reads. The
[6502 bus sequences](https://xotmatrix.com/6502/6502-single-cycle-execution.html)
include a preliminary read for an indexed store and an extra read for
a crossing load. The ordinary pointer contract permits these reads.
It gives no permission to insert extra writes, remove source reads,
cache a mutable pointer or assume disjoint buffers.

Classify the source and destination independently. The first consumer
is the [shared-index byte copy](../src/mir6502/materialize/pointer_retention/shared_index.rs).

| Evidence at the access | Addressing rule |
|---|---|
| Ordinary byte pointer or array, including a parameter with an unknown runtime address | Allow native indexing without a RAM-range proof or a page guard. |
| Volatile access, including an alias that inherits volatility | Preserve access count, order, width and barriers. Keep the existing lowering for this copy. |
| Explicit hardware or bank-switch address, including legacy unqualified storage | Preserve observable bus effects. Keep the existing lowering if a preliminary read could change them. |
| A known device or volatile address forwarded into a pointer, or a join with such a path | Keep the restriction on the affected access. A generic copy shared with that path must remain safe for it. |
| Missing access identity, opaque effects or an unresolved explicit physical obligation | Keep the existing lowering. |

An ordinary argument with an unknown numeric value is sufficient for
the first row. No closed list of callers is required. Code that needs
device-specific bus behavior must use a supported explicit hardware
access. It cannot rely on the incidental bus sequence of an ordinary
buffer routine. For example, indexing $D0FF by one can read $D000
before writing $D100. The original full-address store with Y zero reads
at $D100. An explicit device access must retain that distinction.

### Volatile storage and pointer values

[VOLATILE](Action_2027/VOLATILE_STORAGE_IMPLEMENTATION_PLAN.md#language-contract)
qualifies declared storage. Reading a volatile cell that contains a
screen address must perform the read. The resulting address can point
to ordinary screen bytes. Taking the address **of** a volatile object
instead identifies the object whose accesses need protection.

The current [semantic checks](../src/semantic.rs#L4810) reject volatile
pointer declarations and parameters. In a probe with a volatile byte
array at $D200, direct element assignment produced a volatile NIR
store. Passing the array's address to a byte-pointer parameter produced
an ordinary indexed store inside the callee. A missing volatile marker
on that store alone cannot discharge a known hardware obligation.

Use typed access, storage and argument facts through copies, aliases
and joins. SemIR owns qualifier meaning and NIR carries that meaning
to MIR6502. Preserve [volatile lowering](../src/mir6502/lower.rs#L1607)
and fall back where a known restriction cannot be tracked. Do not
recover qualifiers from source names. Syntax for pointers to volatile
data is separate language work.

## Boing at the audited revision

[Blit](../samples/reaction/boing.act#L170) copies 52 rows of 12 bytes.
On both runtimes the selected homes are $A0/$A1 for the destination and
$A2/$A3 for the source. X carries the column. Each iteration constructs
two full addresses in $AA/$AB and $AC/$AD and copies through them with
Y equal to zero.

The [pointer selector](../src/mir6502/materialize/pointer_retention.rs)
requires every scratch byte to be disjoint from all source storage and
execution and to have no reads in the program-wide scratch inventory.
The [physical map](../src/mir6502/analysis/record_bases.rs) correctly
retains every declaration. The selector loses precision when it uses
that inventory as a lifetime test.

The following observations use the bindings in the final linked image.
Both pairs are locally initialized `PointerScratch` in Blit. Both are dead
after the store in the local pair analysis. Neither fact proves that a
later physical observer is absent. The two
[MakeFrames](../samples/reaction/boing.act#L136) locals `sq` and `at`
share $AA/$AB. [InvocationHomes](../src/mir6502/parameter_homes/observations.rs)
certifies each of them. The [scratch read inventory](../src/mir6502/late_cleanup/mod.rs)
contains the following sites on each runtime.

| Kind of read | $AA | $AB | $AC | $AD |
|---|---:|---:|---:|---:|
| MakeFrames reads of its own certified locals | 5 | 4 | 0 | 0 |
| Other routines' generated `PackedRealCopy` pointer operands | 9 | 9 | 0 | 0 |
| Blit's own `StoreIndirect` destination pair | 1 | 1 | 0 | 0 |
| Total | 15 | 14 | 0 | 0 |

The [contextual read check](../src/mir6502/late_cleanup/scoped.rs)
can account for the first row. I applied it separately to the recorded
sites because the current selector checks only their physical ranges.
The remaining ten reads of each lane
include the store being rewritten. The collector retains direct reads
of fixed pointer scratch whenever source storage overlaps. Removing the
declaration check alone would therefore still reject this copy. For the
nine real-number operations a proof must establish that their own setup
supplies both bytes. Their routine names provide no such proof.

There is an independent block in
[`safe_page`](../src/mir6502/materialize/pointer_retention/shared_index.rs).
Both parameter pages are unknown at entry. The current proof checks
the entire possible indexed range against ordinary RAM and the execution
map. Its RAM window ends before $8000, the screen address in the
[animation test](../tools/vm-runtime-tests/tests/reaction.rs). Even an
exact screen address there would fail this particular test.

Under the new policy, reading [OS.SAVMSC](../embedded/modules/atari/os.act#L38)
remains volatile. [The call to Blit](../samples/reaction/boing.act#L222)
passes an address computed from its saved value and a pointer into
the frame array. Both are ordinary buffer uses. The same rule applies
to any equivalent copy on cart and standalone.

## Measured controls

I compared the stock compiler with a disposable build that bypassed
only the `private_pairs` condition on `shared_index::plan`. This bypass
also drops checks for legitimate internal uses. Both builds retained the page,
liveness, cost and replay checks. Runs used the modern profile, MIR6502,
origin $3000 and py65 1.2.0. Cart and standalone agreed.

| Input | Stock | Bypassing the scratch check |
|---|---:|---:|
| Original Blit, crossing buffers | 84 bytes, 37,404 cycles | Identical XEX |
| One fixed row in the same program | 63 bytes, 712 cycles | 43 bytes, 386 cycles |
| Historical probe using a fixed byte at $AA, unsupported | $0A | $C5 |
| Historical probe using a pointer assigned $AA, unsupported | $0A | $C5 |

The row control changes only Blit's body. It copies 12 bytes from
$74FE to $70FF and keeps the rest of the linked program, including
MakeFrames. Both page proofs pass. The 20-byte saving reaches the
linked image on both runtimes. The experimental row also changes exit
registers. Production selection must check which results are live.

The historical probes copied twelve bytes from $54FE to $50FF with
$AA initially set to $C5. The final address calculation wrote the low
byte of $510A to $AA. Omitting it left $C5. Both scratch values are
permitted. All twelve destination bytes matched. The regression harness
now checks the actual last byte at $510A through a fixed declaration
and a numeric pointer. These supported aliases both returned the
expected payload byte $BE on cart and standalone.

Across the [28 MIR6502 images](benchmarks/6502-codegen-refresh/images.py),
only the two Boing images reached this specific five-operation copy
window with a matching index. Removing the scratch veto alone saved
zero bytes in the original corpus. The fixed row isolates the opportunity.

## Proof for an indexed copy

1. **Identify the changed definitions.** At the current post-home site
   recover both complete scratch pairs, their producers and consumers.
   Use [StorageOwnership](../src/mir6502/analysis/storage_ownership.rs)
   for the typed role and the existing physical map for all four bytes.
   Require exact reservations, no overlap with the resident
   operands, executable bytes or protected ABI storage, and dead pair
   values after the original window. Retain the full declaration inventory.
2. **Check each overlapping declaration and read.** Allow a foreign
   invocation home only with its current certificate and matching read
   identity. For a generated pair read require a typed operand and a
   complete local definition of both lanes before the use on every path.
   Start with same-block setup, with no possible intervening clobber,
   call, machine block or alternate entry. The old copy's own consumers
   are covered only by the exact replacement of that window. Reject
   ambiguous roles, partial definitions and stale or missing sites.
3. **Separate scratch residue from live storage.** A user dependence
   solely on the last incidental scratch value imposes no write-back.
   Keep the general inventory of physical accesses. Check supported
   aliases, machine contracts, caller inputs, writes that can redirect
   later reads and any live result. Reject unresolved roles and effects.
   Keep `source_storage_disjoint` conservative for other consumers.
4. **Choose the addressing mode per access.** Apply the
   [native indexing rule](#native-indexed-accesses) to both operands
   in place of the blanket `safe_page` requirement. Preserve the exact
   unsigned index and effective addresses modulo 65536. Prove that
   reading the destination pair at the store yields the value captured
   before source evaluation. Keep the original setup if either lane
   could change before use. The next iteration must see any preceding
   write to the pointer cell. Retain the RAM checks for optimizations
   that depend on ownership, stability or reuse across writes.
5. **Validate the whole rewrite.** Retain register, flag, alias,
   execution-map and operation-order checks. Use immutable, generation-scoped
   evidence and replay against both layouts, including the original
   consumers that disappear. Keep the existing size and verification
   gates. Build the contextual evidence once per matching program and
   add no placement or emission trials.

Extend the existing observation analysis. The
[masked-loop check](../src/mir6502/materialize/cfg/rotated/masked.rs)
provides a precedent for moving a scratch write while preserving its
final value. It applies to virtual ZP and a particular loop shape.
Deleting fixed pair writes needs the separate proof above. Likewise
[constant multiplication](../src/mir6502/byte_products/factors.rs)
changes the values a helper leaves behind. Revisit that case only
after identifying its own observers and call boundaries.

## Boing selection and measured alternatives

Select the two indexed operands first. Then let the
[register counter selector](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#direct-pointer-use-is-a-separate-choice)
consider Y for the column. The preferred loop reads through the source
pair and writes through the destination pair with the same Y. It
increments Y once per byte. Preserve row updates, live counter values
and caller-visible exit state. There is no row guard, slow loop or
final iteration dedicated to restoring scratch.

For comparison, two guarded variants of the linked listing check both
high bytes against $04–$CF on every row and fall back to the original
loop if either check fails. The first requires both low bytes at most
$F5, copies columns 0–10 with Y and uses the original last iteration
to restore all four scratch bytes. The second requires both low bytes
at most $F4, so offsets 0–11 stay on the base page. It copies all
twelve with Y, sets X to 12 and Y to zero and rejoins the existing
column write-back. No scratch restoration is needed.

| Linked variant | Blit bytes | Aligned / crossing call cycles | Cart cycles, 119 updates | Standalone cycles, 119 updates |
|---|---:|---:|---:|---:|
| Stock | 84 | 37,396 / 37,404 | 4,779,358 | 4,780,072 |
| Eleven indexed columns | 131 | 19,364 / 20,166 | 2,652,604 | 2,655,808 |
| Twelve indexed columns | 133 | 17,684 / 18,556 | 2,463,852 | 2,426,766 |
| Unguarded indexed loop | 58 | 13,696 / 13,713 | 1,957,630 | 1,958,348 |

These are assembled experiments at $3000. All three passed the
[call and overlap checks](benchmarks/6502-codegen-refresh/calls.py)
and the 120-frame bitmap hash on both runtimes. The unguarded loop
saves **26 bytes and 59% of standalone update cycles** against stock.
The [compiler measurements](benchmarks/6502-pointer-scratch/README.md)
confirm the same loop size and call costs with both live-state and
layout checks enabled. VM timings do not establish device bus behavior
or hardware frame rates.

## Reproduction and acceptance

Run the [control harness](benchmarks/6502-pointer-scratch/check.py)
from the repository root with Python 3 and py65 1.2.0.

```sh
cargo build --release --locked --bin actionc
python3 -B docs/benchmarks/6502-pointer-scratch/check.py
```

The script generates disposable sources, checks LF and CRLF extraction,
calls the linked routines through RTS, checks buffers, padding and stack,
and checks both reads of $510A against the copied payload. Pass
`--compiler PATH` to compare a second build. Scratch contents are
excluded from the expected results.

For the read census, inspect each matched `shared_index::capture` in
the placement with the final bindings. Group `scratch_read_aliases`
by byte, owner, site and operand kind. Resolve foreign local reads with
`InvocationHomes::read_object` and `certifies_storage`. Count each
materialization separately to avoid counting repeated trials as sites.

The [selector tests](../src/mir6502/materialize/pointer_retention_tests.rs)
separate unknown parameter pages from explicit hardware addresses.
Require direct indexing for eligible ordinary parameters, including
crossing rows. Check both operands separately for volatile storage,
forwarded device addresses and mixed joins. Keep negative controls for
one-lane overwrites, missing definitions, live ABI or scratch values,
reentry and stale maps. Retain the [overlap and page controls](../tools/vm-runtime-tests/tests/address_generation.rs)
and require identical decisions on cart and standalone for equal facts.
