# Private zero-page homes in MIR6502

## Decision for standalone MIR6502

30 December 2026 · [Implementation plan](MIR6502_ZERO_PAGE_ALLOCATION_IMPLEMENTATION_PLAN.md) · [Compiler audit](MIR6502_ZERO_PAGE_ALLOCATION_AUDIT.md) · [Current implementation](#current-implementation)

**Assign private storage once, before late optimization.** When the
compiler controls an object's address, it may choose zero page (ZP) as
the object's first home. There is no previous inline address to preserve.
The compiler must still honor every address the program can legitimately
observe in the chosen layout.

The [default selector](../src/mir6502/parameter_homes/initial.rs) uses
this rule for the standard standalone modern `-O2` preset when the input
has parameters, locals or calls. These can require named homes or
cross-call spills. Custom pass configurations, other goals and inputs
with none of those opportunities keep the established search. The
private build controls `plan`, `strict` and `estimated` remain available.

The [callee-first default](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#current-boundary-and-default)
uses this pool to choose each caller’s homes after lowering its direct
callees. Set `ACTIONC_MIR6502_SELECTION=pool` at build time to compare
with the previous standalone `-O2` allocator.

One immutable 256-bit mask per retained input supplies the
[joint allocator](../src/mir6502/parameter_homes/inventory.rs),
[scratch](../src/mir6502/materialize/zp.rs), local spills and
[cross-call spills](../src/mir6502/parameter_homes/spills.rs). Independent
trials that change the retained input collect their own masks. The selected
input keeps its mask when procedure lowering installs the chosen homes.

### 1. Who owns each byte

The target and runtime define which bytes each kind of storage can use.
Fixed program storage and permanent runtime reservations take precedence.
Dedicated persistent homes stay occupied between calls. ABI argument,
result and scratch bytes are busy while their values are needed.

Apply the [storage access contract](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract)
before allocation. Taking a cell's address or exposing an alias keeps
it addressable. Dereferencing a pointer exposes its target without
necessarily exposing the cell holding the pointer.

### 2. Reserve explicit uses across the whole program

Scan the linked MIR before assigning any optional home. Mark every byte
of fixed declarations, numeric reads and writes, known buffer ranges and
decoded machine operands. Include access width, indexing and 16-bit wrap.
Continue past an opaque block and record what remains unknown.

Keep one immutable reservation mask for that program. Each allocator
starts with its legal bytes minus this mask. A 256-bit mask represents
the entire page, including holes. No new source annotations are required.

### 3. Allocate callees before callers

Give each routine a fresh copy of the available bytes. Place required
scratch first. For each optional value, exclude overlapping lifetimes
and bytes clobbered by calls it survives, including argument setup,
descendants and result delivery. Use the first suitable byte or
contiguous range. If a whole object or capture frame cannot fit, keep
it inline. Publish the routine's byte usage to its callers.

In the [standalone regression](../src/mir6502/parameter_homes/cross_call/tests.rs),
the program reserves `$A0–$A3` and `$E3–$E4`. Legacy code reads `$E0`
and writes `$E2`. The gap at `$E1` is too small for a word.

| Lifetime | Assignment |
|---|---|
| Two siblings run sequentially | Both use `$E5–$E6`. |
| A caller's last use passes the argument | It can also use `$E5–$E6`. |
| A caller needs its word after both calls | It uses `$E7–$E8`. |

### 4. Freeze the assignment

Use estimated savings to settle competition for scarce bytes. Freeze
the assignments, run late optimization once and verify the resulting
instructions, lifetimes and physical addresses. A late rewrite that
needs an occupied byte must preserve its owner or be declined.

The [proposed procedure order](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#order-of-decisions)
scans the program after inlining and freezes named homes one routine
at a time. Lower each callee, assign its spills and publish its
[checked effects](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#what-a-caller-needs-to-know)
before placing values in its callers. A removed call changes which values
need storage across calls. Its estimated cycle saving imposes no placement
constraint. Keep checks for lifetimes, scratch and physical addresses.

This changes the [current size rule](../src/mir6502/preparation.rs#L206-L209).
An estimate can choose a larger XEX. Compare final sizes against the
existing compiler during qualification instead of requiring a second
finished image on every successful allocation.

### 5. Preserve legacy behavior

Across unknown calls, opaque assembly, recursion, callbacks and
interrupts, share only where the ABI or verified effects establish
preservation. For an explicit physical access of uncertain extent,
exclude every byte it could reach. Check symbolic operands against the
actual layout. If correctness depends on a previous address or final
verification fails, discard the proposal and use the existing checked path.

The [early placement study](benchmarks/6502-early-parameter-placement/README.md#decision-after-discovery)
found two useful controls. TN needed old inline locations for numeric
buffers. Full Mr. Robot needed a relocated base to check indexed
wraparound. A reservation mask alone resolves neither case.

### One late continuation

The initial path binds the selected core before late optimization. It
does not finish an ordinary competitor, run a post-optimization placement
trial or check hypothetical inline addresses. Resolve both retained and
final instructions in the chosen image. Consult the complete storage
inventory because a byte may still be allocated after its last access
disappears. For actual moves, keep the old and new layout checks.

On a failed binding, missing address or invalid final placement, discard
the transaction and run checked Estimated once from the original verified
NIR. The request keeps work counters and reports the checked result.
The separate comparison tests still measure the ordinary competitor.

Today [binding](../src/mir6502/preparation/leaf.rs#L204-L208) can also fail
when replay cannot confirm a previous inline timing estimate. Under the
[revised recovery rule](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#work-limits-and-recovery)
that uncertainty alone cannot trigger the checked retry.

The [release measurements](benchmarks/6502-zero-page-allocation/README.md)
show one late completion and no fallback for TN and full Mr. Robot.
Their median compile times fell by 24.6% and 59.1% against the previous
default. Their images grew by 11 and 30 bytes. See the same report for
the VM cycle tradeoffs and the smaller gains relative to Estimated.

## Current implementation

**Zero page is the default memory home for ordinary locals and parameters
whose address the compiler controls.** In optimized MIR6502, enter each such
object into ZP allocation. Choose inline storage for that object when the
pool has no suitable bytes for its lifetime. A value carried entirely in
registers needs no memory home.

By default an absolute local declaration reserves its full zero-page extent throughout the
linked program, like an absolute global. Core scratch coloring, spill promotion,
and source-home placement use the same declaration set. This protects a fixed
local while other routines run and leaves the existing target ABI scratch rules
in force. MIR verification requires an independently checked proof for a parameter
overlapping a fixed local.

An opt-in MIR6502 trial (`enable_fixed_local_parameter_sharing`) can lend
a byte of a unique fixed scalar local in `$A0–$A3` to an ordinary parameter.
The fixed declaration keeps its address. The proof checks the borrower and
its descendants for physical observers and follows each return to the next
read or definite overwrite. An unbounded pointee can address a fixed local.
Globals, overlapping declarations and virtual allocations retain their existing
reservations. The verifier replays the proof on the retained and expanded MIR
in their corresponding layouts. The ordinary optimized configuration keeps
exclusive placement. [Qualification and implementation plan](archive/implementation-plans/mir6502/MIR6502_FIXED_ZP_LOCAL_SHARING_PLAN.md)

The optimized selector checks each ordinary memory home against the selected
instructions, including in leaf routines and the program entry. A call with
unknown returning writes can exclude every pool byte for a crossing value.
[Implementation plan](archive/implementation-plans/mir6502/MIR6502_DEFAULT_ZP_HOME_IMPLEMENTATION_PLAN.md) · [Selector](../src/mir6502/parameter_homes/cross_call.rs) · [TN and TNDBG qualification](benchmarks/6502-default-zp-homes/README.md)

## Allocating a home

The [joint allocator](../src/mir6502/parameter_homes/inventory.rs) starts
with one [pool](../src/mir6502/parameter_homes/zero_page.rs) for the retained
program. Before assigning any optional home it removes fixed declarations,
persistent homes and known [numeric accesses](../src/mir6502/parameter_homes/physical.rs),
including decoded machine reads and writes in other routines. An undecodable
block still prevents placement where a complete inventory is required.
The scan continues so later declarations and operands stay protected.
With an incomplete inventory, the callee-first allocator closes the
optional scratch window and leaves named objects and spills inline. It
still lowers each routine once. The final check rejects any optional
zero-page assignment in that image. Fixed ABI scratch remains in force.

Visit callees before callers. Each routine starts with the same remaining
pool. Sequential callees can reuse a pair. A caller can share that pair
if its last use supplies the argument. A word needed after the call must
avoid every byte that call can overwrite. The
[standalone regression](../src/mir6502/parameter_homes/cross_call/tests.rs)
checks that reversing routine order leaves all three choices unchanged.
Symbolic accesses that depend on layout still require final verification.
With lifetime allocation disabled, the reference selector retains its
late rejection of cross-routine numeric conflicts.

1. Establish address control from verified IR before placement. Taking
   `@mem`, fixing the address, or exposing an alias to the cell uses the
   existing addressable-storage rules. A local alias pins the inline slots from
   its anchor through its last byte, including gaps introduced by offsets.
   The verifier checks an access against the width of the declaration used
   by the operand. If an alias extends beyond provable local storage, home
   selection keeps the baseline layout. Passing or dereferencing a pointer
   held in `mem` keeps the cell private. [Address-control analysis](../src/mir6502/analysis/storage_ownership/source_objects.rs)
2. Start with the pool for the selected target and runtime. Honor fixed
   program storage and permanent runtime reservations. For each candidate,
   exclude bytes needed by other live values, instruction scratch, call
   arguments, results and callee homes during its lifetime. A word needs two
   adjacent bytes. A contiguous ABI capture frame must fit as a unit.
   [Pool selection](../src/mir6502/parameter_homes/zero_page.rs)
3. Account for loop back edges and every value the home must hold. A local
   read on a later invocation needs its value preserved in between, including
   its initial contents where applicable. Reuse a byte after its last live
   use. A conflict rules out that placement. Try the remaining slots before
   falling back to inline for the affected object or capture frame. Continue
   allocating other objects in the same routine.
   [Lifetime and persistence rules](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#zp-home-lifetimes-and-persistent-storage)

## Calls and pointer writes

An ordinary program-data access has the same aliasing rules for private ZP
and inline homes. The allocator can place a local across an indexed array
store or a copy between ordinary records even when the runtime destination
address is unknown. After lowering an indexed store, an inline local array
retains its ordinary storage identity. The physical check covers the full
index range, including wraparound into page zero. General memory analysis
still records the pointee effect and preserves access order. Explicit
physical accesses occupy their actual
range. Preserve the argument identity and extent of a forwarded destination
so that a caller supplying a numeric address reserves the corresponding bytes.
Account for writes that can overwrite a copy routine's own pointer and redirect
subsequent writes.

A fused absolute-word subtraction through a pointer needs a layout-specific
proof before its routine can use private source homes. The selector can
verify a direct startup call to a leaf by tracking the pointer bytes from
startup assignments and `SET symbol=*` relocations. It checks every indirect
write in the leaf against ordinary RAM outside the program image in both
layouts. A destination that can overlap page zero or an unresolved invocation
keeps the inline home. Before layout, the callee-first allocator recognizes
the same fusion operands as the store selector and keeps that routine's
source homes inline. Other routines remain eligible for placement. The
general call summary retains the indirect write.
[Startup destination proof](../src/mir6502/parameter_homes/indirect_subtraction.rs)

Current-location entries with direct ABI arguments can omit their inline
parameter bytes when every machine block decodes to direct register stores to
literal zero-page addresses. MIR must contain no uses of the parameter storage
or escapes of the frame address. The placement trial checks the original
parameter addresses against explicit observations and declarations in the
linked program. It keeps the original layout if that check fails or the
trial does not reduce the load image.

For a native call, use typed MIR to compose the pool bytes used by argument
setup, the callee and its descendants. A live value needs a home that
survives the call. A value that dies before the call can release its byte
after its last argument use. Entry requirements and result delivery still apply.
The initial allocator protects all assigned scratch lanes within a
routine. A caller excludes them only for a value live across that call.
The reference selector can instead displace scratch. In that case, apply the
core allocator's first-free rule to find the replacement. Include those bytes
in the callee's footprint before placing live values in its callers.
Discovery and verification after expansion use the same byte conflicts and
check explicit observations against the final layout. [Call checks](../src/mir6502/parameter_homes/calls.rs) · [Residence verification](../src/mir6502/parameter_homes/lifetimes.rs)

For opaque assembly, runtime services and callbacks, the target ABI or a
matched review supplies the pool preservation guarantee. If a returning
external call has no such guarantee, its unprotected pool bytes are
unavailable to values live across it. An ABI wrapper can protect specific
bytes by saving and restoring them when no intervening code can read or
update the displaced value, including through reentry. Entry requirements describe
the incoming arguments. Live values need a return guarantee as well.
Values on either side of the call can use those bytes during disjoint
lifetimes. [Shared callee contracts](6502_SHARED_CALLEE_FACTS_DESIGN.md)

## Reviewed inline assembly

An `ASM OPAQUE` block can carry its own review inside the opening comment
lines. It covers one fallthrough block with balanced stack, no calls and no
incoming register or flag requirements. The review lists the A/X/Y registers
the block can change. The compiler conservatively assumes flags can change.

```action
;@actionc reviewed-block-6502 f224518c7e6a7284 clobbers A X Y
;@actionc reads-through PlPtr[0..255]
;@actionc writes-through PlPtr[0..255]
```

The memory contract covers the assembler's explicit storage operands and the
declared ordinary buffer accesses. Each direction can name one local pointer
cell and an inclusive last byte offset. The initial format supports one fixed
ZP pointer pair. An indexed local operand requires space for the entire
256-byte index range. An assembly reference pins the named local in place.
Its relocation follows that declaration in each image layout. Other locals
and parameters remain eligible for ZP.

MIR6502 compares the recorded fingerprint with the bytes, relocations, storage
declarations and claims at home selection and verification. Its MIR listing
prints both fingerprints. A mismatch restores the opaque barrier. Fixed
operand addresses and known numeric buffer ranges protect the old and proposed
homes. A numeric destination that can overwrite the pointer pair on a repeated
write prevents relocation. [PMMove source](../samples/toolkit/modern/PMG.ACT)

### Patched instruction operands

An `ASM OPAQUE` review can supply inclusive physical address ranges for
accesses through patched absolute operands. Use `patched-reads` and
`patched-writes` for the directions the patched instructions actually use.
Include the effective address after indexing. The fingerprint binds both lists
to the assembled bytes and relocations. The address bounds must hold for every
invocation of the block. By default the review covers physical home-placement
checks. `patched-call` also supplies source-home entry and normal-return facts.
It asserts that the block needs no incoming registers or flags and falls
through with a balanced stack. MIR6502 composes its checked writes through
native callers. Numeric writes must stay below the image and avoid the stack
and cartridge bank controls. The block keeps opaque general memory effects.

MIR6502 checks that each patch writes an operand byte of a direct absolute
instruction in the same block. Branches remain within the block or fall
through. It records the relocated instruction bytes as observations in both
layouts. A numeric write into the program image, stack or cartridge bank
window invalidates the layout proof. A symbolic write into the image must fit
inside the emitted storage for the named ordinary global. A stale review keeps
the affected homes inline. [Plasma kernels](../samples/demoscene/plasma.act#L205) ·
[Bob compositor](../samples/demoscene/unlimited-bobs.act#L480)

## Lifetime-aware spill placement

A private byte spill can share a ZP byte with a named local, a parameter or
another spill when their lifetimes permit it. Each spill gets one physical
binding across its blocks. If no byte passes the checks, the spill keeps its
inline binding. [Allocator and verifier](../src/mir6502/parameter_homes/spills.rs)

- **Within a routine**, track each logical byte from its definitions to its
  last uses on the selected MIR control-flow graph, including joins and loop
  backedges. A store to either occupant conflicts while the other's value is
  still needed, even if the value being stored is dead. Each access occupies
  its whole MIR instruction, so a last read can release the byte for the next
  instruction. A physical clobber
  cannot serve as a new logical definition. [Spill liveness](../src/mir6502/analysis/home_liveness.rs) · [Source-object liveness](../src/mir6502/parameter_homes/logical.rs)
- **Across routines**, check each call site that can reach either occupant.
  A caller value live across a call must survive argument setup, the callee
  and its descendants, and result delivery. A callee spill can use a caller's
  byte before the caller defines its value or after its last use. The same
  callee reached at another site while that value is live can rule out the
  binding for the entire spill. Sibling routines may share when their
  activations cannot overlap. Use matched contracts for opaque calls. Account
  for callbacks, interrupts and reentry wherever they can overlap a lifetime.
  A routine whose address escapes, and its direct and transitive callees,
  can execute outside the known call sites. The allocator excludes sharing
  with another occupant in those routines. [Call-site checks](../src/mir6502/parameter_homes/spills/contexts.rs)
- **Permanent reservations** include source-fixed and runtime-reserved bytes
  and dedicated homes for `OWN` or inferred persistent values that must
  survive between invocations. Continue checking address exposure, explicit
  numeric accesses, scratch and both lanes of a word. Every occupant of a
  proposed byte must pass its own check.

Each remapped spill keeps its virtual slot identity. The frame records those
slots and the reservations introduced by named homes. An overlap with an
earlier fixed reservation still fails verification.

Discovery and final verification apply the same interference rule. After
expansion and spill remapping, rebuild the proof from the final instructions,
bindings and call contracts. Check initial spills against the chosen layout.
When relocating existing spills, check both the old inline addresses and
the proposed ZP byte in both layouts and keep the whole-image cost check. [Placement and replay](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#loop-carried-compiler-spills)

The [spill placement implementation plan](archive/implementation-plans/mir6502/MIR6502_LIFETIME_AWARE_SPILL_PLACEMENT_IMPLEMENTATION_PLAN.md) covers cross-routine reuse first, followed by sharing within a frame and TN qualification.

The early block-local allocator can put a compiler-owned byte in ZP when each
value held there dies before an intervening call and the call does not read
the byte. A definite store can start a new lifetime in the same slot after
the call. [Implementation plan](archive/implementation-plans/mir6502/MIR6502_BLOCK_LOCAL_SPILL_CALL_LIVENESS_PLAN.md) · [Measured results](benchmarks/6502-block-local-spill-calls/README.md)

## TN examples

- `PopUp` saves `d = c` before calling `Range(..., limit, @c)` and compares
  `c` with `d` afterwards. Under the write-through contract, both
  conditional updates in `Range` target the same byte of `PopUp.c`. Taking
  `@c` keeps `c` in addressable storage. Its old value must reach `Range`,
  and when `FindItem` finds no match, the comparison must see any update
  alongside the original value in `d`. This write alone leaves `d`, `mp`
  and `limit` eligible for ZP. Each still needs free bytes
  across argument setup, `Range`'s own homes and scratch, and the opaque
  `Getchar` call. On both TN runtimes, `d` takes `$EF`. The word `mp`
  lacks a free pair and `limit` competes with `d` for the remaining byte. [PopUp](../samples/tn/modern/LIB.ACT#L923) · [Write-through contracts](6502_SHARED_CALLEE_FACTS_DESIGN.md#write-through-contracts)
- `PopUp` reaches `ArenaCursor` through
  `Push` and `SavePos` before `d = c`, and through `RestorePos` and `Pull`
  after the last use of `d`. The direct calls permit reuse of `$EF`. However,
  TN also stores the addresses of `Format` and `Copy` in its command table.
  These entries reach `PopUp`, `ArenaCursor` and `Sort`. Without a fact limiting
  when those entries can run, the allocator keeps the cursor and sort spills
  inline on both runtimes. [Command table](../samples/tn/modern/TN.ACT#L1040) · [Measured spill costs](benchmarks/6502-tn-home-breakdown/README.md#lifetime-aware-spill-placement)
- `Copy.mem`, `len` and `files` survive `Tag(j)`. Its reviewed
  `Store(v(i), value)` writes a directory row and uses `$A0/$A1` as scratch.
  Reserve the scratch and other callee homes. The row's numeric address is
  unnecessary for placing the three private locals. Calling the same writer
  with `$00A2` also occupies `$A2`. Passing `@mem` exposes `mem` itself.
  [Tag](../samples/tn/modern/TN.ACT#L355)
- `Close` preserves the source-home pool when TN's reviewed error handler is
  installed. `Open` and `Bget` use `$A1` as scratch, and their callers stage
  an argument at `$A3`. In `Bget(1, mem, len)`, CIO writes through the address
  held in `mem`. The compiler controls the separate home storing that address.
  The allocator currently leaves `Copy.mem`, `len` and `files` inline because
  it cannot determine the destination when the call loads the advancing cursor
  from the local `mem`. An explicit one-byte destination at `$EC` excludes
  `$EC` while allowing adjacent pool bytes at that call.
  [File routines](../samples/tn/modern/LIB.ACT#L559) · [Copy loop](../samples/tn/modern/TN.ACT#L910)
- `Copy.j` holds the source drive across the first `SwapWin()`. On that
  path, `SetWin(n, 0)` copies two nine-byte panel records. Those ordinary
  copies can coexist with a private caller home. `SetWin`'s physical homes
  and the copy helper's ABI and scratch still occupy pool bytes. Later,
  `j` holds the file index across `Bget` and is read by `copytab(files) = j`.
  A single ZP home must also survive that returning CIO boundary.
  [Panel switch](../samples/tn/modern/TN.ACT#L515) · [Copy loop](../samples/tn/modern/TN.ACT#L915)

## Cost and qualification

Pool availability admits a home without a separate trial against its inline
version. When eligible objects compete for the same bytes, prefer placements that
save more at executed uses, including repeated accesses in loops. Count
argument capture, spills, reloads and any call protection in that comparison.
Use estimates for initial placement and the whole-image cost check for
the reference relocation selector. Qualify the
policy with final home maps, packaged image bytes and VM cycles on the same
workload for each runtime. For an inline fallback, report the live call,
reservation or competing home that exhausted the usable slots. Measure
compiler time separately to check whether fewer pointer-range queries speed
allocation.

### Retained local values at program entry

A local that can be read before its first definition needs the value left by its
previous invocation. A dedicated home reserves the entire byte or word across
the image, including compiler scratch, ABI lanes, and other routines' locals.
MIR6502 currently establishes this for a closed native program with a
parameterless, nonreturning entry. Every call stays in the image. Opaque code,
unresolved indirect memory effects, calls back into the entry, and observable
external entry points prevent this proof. Such locals retain inline storage.

For an accepted dedicated home the emitter writes its initial bytes in the
program entry prologue. The first basic block follows the prologue, so a loop
back to the first block preserves the value. The selector supports scalar
constant initializers and zero-filled storage. The image comparison includes
the initialization instructions and the removed inline data.
