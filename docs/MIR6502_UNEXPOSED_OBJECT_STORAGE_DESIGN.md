# MIR6502 unexposed object storage

Status: base contract implemented and qualified, 2026-11-15.
Shared address-control facts, residence verification and bounded native
indexed/constant-byte-shift admission are implemented.
The [implementation plan](archive/implementation-plans/mir6502/MIR6502_UNEXPOSED_OBJECT_STORAGE_IMPLEMENTATION_PLAN.md)
defines four slices with focused validation and a commit after each slice.

The [private-home rule for native calls](#ordinary-pointer-writes-across-calls)
was implemented and [qualified](benchmarks/6502-private-home-writes/README.md)
on 2026-12-20 for ordinary paged byte stores and indexed byte stores
through a proven ordinary image base. The
[implementation plan](archive/implementation-plans/mir6502/MIR6502_PRIVATE_HOME_POINTER_WRITES_IMPLEMENTATION_PLAN.md)
covers the controls for physical destinations, dependent reloads and
multi-byte stores. The [admission audit](benchmarks/6502-zp-admission/README.md)
records the earlier behavior.

The [ZP lifetime rules](#zp-home-lifetimes-and-persistent-storage) still
apply independently to each object.

## Decision and motivation

Whether an ordinary pointer access can observe a compiler-managed object must
depend on that object's address exposure, independently of its placement.
Compute that fact before placement. For an ordinary local or parameter with
a compiler-controlled address that needs memory, the default home is ZP.
Its lifetime and physical byte conflicts determine which pool bytes are
available. If none fit, use inline storage for that object.
[Private ZP home placement](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md)

An errant pointer can hit an inline local as easily as a ZP local. Moving
the local inline provides no memory protection. A callee can, however,
legitimately use a specific ZP byte for an argument, a result or scratch.
That use can rule out the byte even when the local's address never escapes.
The allocator must distinguish these two reasons for a possible write.

This extends the shared ownership model in the
[storage-observation design](MIR6502_STORAGE_OBSERVATION_DESIGN.md) and the
[parameter/local placement design](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md).
The completed [private-storage boundary work](archive/implementation-plans/mir6502/MIR6502_PRIVATE_STORAGE_BOUNDARY_IMPLEMENTATION_PLAN.md)
already applies a non-exposure rule to compiler-created temporaries. Eligible
source objects use the same principle while retaining their own lifetime
and initialization requirements.

## Storage access contract

The compiler chooses the physical home of an ordinary object unless the program
exposes or constrains that home. A supported program may use the object by its
language identity or through an exposed address. It cannot depend on an
undisclosed compiler-chosen address, including one guessed through numeric
pointer arithmetic or inferred from another object's accidental adjacency.
This contract applies equally to inline and ZP homes. It neither imposes
array bounds on Action programs nor changes 16-bit address arithmetic.

Preserve explicit address-taking, aliases, fixed placement, data/machine
relocations, decoded numeric physical observations, declared regions and ABI
requirements. Missing or ambiguous exposure evidence grants no exception.
Source-owned ZP is program storage. Pointer arithmetic, pointee read/write
ordering, hardware effects and Action local persistence retain their meanings.
No runtime bounds checks or new annotation syntax are introduced.

Taking the address of a pointer *cell* exposes that cell. Reading the pointer
value, passing that value or dereferencing it does not by itself expose the cell.
The pointed-to program storage remains observable in all cases.

### Compiler-chosen addresses and programmer-managed memory

The compiler places ordinary unexposed parameter cells and static literals.
The program and loader are responsible for choosing raw memory regions
compatible with the loaded image and platform reservations. A program that
needs a particular address can declare fixed storage or use an explicit
physical address. The compiler must honor those uses, exposed aliases and
ABI or machine-code references when choosing a layout.

Apply this rule to the specific object an optimization changes. A reviewed
`SYS.Peek` reads its target and a reviewed `SYS.Poke` writes its target.
Neither operation by itself exposes an unrelated pointer cell. Preserve the
target access, its order, hardware effects and the provider's actual scratch
use. When a physical access identifies bytes in an old or proposed home,
check that overlap. Proving the bounds of an unrelated buffer is unnecessary
to substitute a known pointer value for a read of an unexposed cell.
[Parameter home selection](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#decision)

## Three independent facts

| Fact | Question | Existing authority to extend/reuse |
| --- | --- | --- |
| Address control | Can ordinary pointer access legitimately reach this object's hidden home? | Shared ownership and exposure inventory |
| Invocation lifetime | Is every value read defined in this invocation? | ABI capture and logical home liveness |
| Physical safety | Does any scratch, ABI, callee or explicit physical write overlap a live home? | Allocation, expanded effects, residence verification and final layout |

An affirmative address-control fact does not make a source local a temporary.
It does not authorize deleting its storage, discarding reads, merging objects,
reordering accesses or sharing a lifetime. Keep the source declaration identity
and the existing storage role. Each transformation retains its own proof.

An unexposed local may retain its value across invocations. Initially relocate
only the existing uninitialized BYTE/WORD scalar or pointer locals with a
complete definition before every read on every invocation. Partial/conditional
initialization, entry-value dependence and initializer-backed storage retain
their existing homes. Parameters use verified ABI capture. Calls and physical
scratch writes never count as logical initialization of a caller's object.

This initial admission rule applies to shared invocation homes. It is not a
requirement that persistent values live outside ZP. The extension below bases
direct-home sharing on value lifetimes and treats working copies as optional.

## One shared address-control query

The shared [storage ownership module](../src/mir6502/analysis/storage_ownership.rs)
provides `ObjectAddressControl::compiler_controls_address(owner, object)` from
an immutable program's declaration/exposure inventory. Use routine-qualified ParamId/LocalId and
existing typed memory/storage identities. Names and trace records remain diagnostic.
Unknown identity or incomplete inventory returns no proof.

The query must work for an inline object before placement is attempted. A ZP
binding is neither a prerequisite nor evidence of privacy. Moving an otherwise
unchanged object must preserve its logical exposure classification. Known
physical observations are checked against both placements separately.

Consolidate the exposure checks currently used by
[object_exposed](../src/mir6502/parameter_homes.rs),
[local eligibility](../src/mir6502/parameter_homes/locals.rs) and
[InvocationHomes](../src/mir6502/parameter_homes/observations.rs) behind that
shared authority. Reuse typed machine observations and retained-program exposure
evidence. Do not introduce a competing object inventory or a general points-to
analysis. Build facts once for each existing immutable program snapshot and
reuse them across candidates; a changed body, declaration or exposure needs
current evidence.

Logical exposure can be established before addresses are final. An explicit
numeric observation or overlap which still depends on layout remains a pending
physical obligation. Unresolved obligations cannot approve a final binding.

For the native pointee extension, finalization retains the existing emission's
physical map and complete declaration inventory. It checks resident ranges;
the placement transaction additionally checks the old ranges and retained input
observations before accepting relocation. This adds no emission or materialization.
Decoded machine operands and declared physical regions remain observations;
an undecodable explicit machine operand blocks this extension conservatively.
Discovery rejects that known missing obligation before adding a native writer
to the combined proposal, preserving independently eligible candidates. Concrete
overlaps still require both final layouts; there is no subset retry.
Generated fixed-ZP scratch operands remain the residence verifier's responsibility.
Different invocations may reuse certified compiler-chosen homes, but fixed source
declarations and aliases retain protection in both layouts.

Explicit fixed globals and their typed alias chains share one address query in
the machine scanner and physical collector. The query retains logical identity
and resolves only declared fixed backing, with checked offsets and bounded alias
traversal. Indirect pointer fetches remain separate byte observations, including
zero-page and NMOS JMP page wrapping. This does not establish a pointee footprint
or make generated scratch traffic a source observation. Layout-dependent storage
still requires the existing authoritative placement evidence.

Keep every declaration in the physical storage inventory, including unexposed
objects and unused aliases. Address control is not permission for another
allocation to overlap that object. Keep `source_storage_disjoint` conservative;
contextual consumers must identify the object and applicable lifetime explicitly.

## Ordinary pointee effects and physical effects

### Symbolic observations and ABI descriptors

Post-materialization liveness must read every populated call argument home.
The retained argument values may be placeholders after argument setup, so they
cannot substitute for those ABI reads. A byte used as pointer scratch elsewhere
in the same routine can also carry an outgoing argument; its scratch role never
makes that argument definition dead. Pre-materialization effects keep treating
argument homes as setup destinations.

The [symbolic-observation plan](archive/implementation-plans/mir6502/MIR6502_SYMBOLIC_STORAGE_OBSERVATION_IMPLEMENTATION_PLAN.md)
extends this boundary in commit-sized slices. MIR6502 owns SArgs parameter
capture as one typed operation containing its helper call and inline descriptor.
The descriptor references a parameter ID in its owning routine and an explicit
byte count. Emission resolves the contiguous frame and writes the ABI bytes.
The entry descriptor follows the entire frame when MIR6502 relocates it. The
allocator requires a contiguous run for every ABI byte, including unused
parameters. Separate address uses and machine observations retain their usual
protection. The capture contract supplies the argument reads, destination
definitions and normal-return scratch writes. [SArgs capture contract](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#sargs-as-parameter-capture)

Explicit machine observations retain typed storage identity, signed addends,
operand encoding and addressing behavior. An indexed encoded base can precede
its named object; this does not prove an out-of-bounds runtime access or supply
an index bound. Exact callee-summary checks remain separate. A decodable operand
awaiting layout is a pending physical obligation, distinct from opaque code.

Final resolution validates the encoded base under emission's relocation rules,
then applies ISA indexing and pointer-fetch wrapping. Each retained input uses
its corresponding executable layout, with missing mappings failing the proof.
Both old and proposed homes remain checked, and cleanup retains logical exposure
as well as physical ranges beyond the named object. Unresolved final obligations
cannot approve relocation or deletion. The existing single proposal, whole-image
cost guard, preservation replay and exact rollback remain unchanged.

### Effect classification

Placement and verification classify the effects of each operation separately.
A single indirect store can have several of these effects.

| Effect | Consequence |
| --- | --- |
| Ordinary program-data access through a native pointer or array index | Preserve the access and its ordering. It cannot observe an unrelated object's hidden home. |
| Logical access to the object | Reads or defines the object through its authoritative binding |
| Explicit physical access | Protect the observed bytes in both layouts, including reads of the old location |
| Address preparation, emitted fixed scratch or ABI write | Check physical overlap with the live object |
| Supported direct call | Apply existing per-site entry, argument, result and callee-write checks |
| Opaque, undecoded or unaccounted operation | Retain conservative rejection |

Reuse the memory, home and address-pair portions of
[operation effects](../src/mir6502/analysis/effects.rs). Only the ordinary
pointee component receives the object-specific exception. Pointer-cell reads,
address construction, carry/flags, register effects, stack traffic and implicit
scratch remain part of the expanded operation's proof. A partial word write or
one overlapping pointer lane is a real conflict.

### Pointer reads and writes across calls

Use the same address evidence in both directions. An in-bounds byte of
ordinary image storage above page zero is disjoint from a private ZP
home. A literal pointer such as `p=$E0` followed by `p^` observes that
physical byte even when the caller installed its value through a different
pointer. The same rule applies when the environment supplied the byte
and the program only reads it. Retain the identity of the address through
argument forwarding. Check both operands of indirect comparisons, the
width of word accesses and 16-bit wrap.

Collect literal alternatives through word copies before byte selection
can obscure them. At a join, protect each possible address. Two names
for one fixed cell share those alternatives, while local identities
remain scoped to their routines. This inventory can only exclude placements.
A load from a mutable word alone cannot certify an ordinary buffer.

An indirect read can observe a store after the stored value has died
in the caller. Protect the old and proposed locations against explicit
physical observations independently of live-across write checks. A
reviewed buffer contributes its possible incoming physical observations
separately from fixed machine inputs. Apply this distinction to wrappers,
argument handoff and callbacks. Keep the general memory read effect and
its ordering even when a private home is disjoint.
[Reviewed block composition](6502_SHARED_CALLEE_FACTS_DESIGN.md#composing-reviewed-inline-blocks)

### Ordinary pointer writes across calls

**An ordinary program-data access can have an unknown destination and still
preserve a private home.** Apply this rule both inside a routine and
across a known native call. Moving the store into a wrapper must preserve
the decision about the pointee. The wrapper's own machine effects can still
change which bytes are available.

For each value live across a call, require all three conditions.

1. [Address control](../src/mir6502/analysis/storage_ownership/source_objects.rs)
   establishes that the compiler owns the choice of address before placement.
   Passing `@i` to a writer exposes `i`. It leaves an unrelated `keep`
   eligible. Passing the value in a pointer cell leaves that cell private
   unless another use exposes it.
2. Account for each indirect access on every feasible path. Establish its
   origin from typed MIR, such as a reference to an ordinary array, a
   coherent pointer value derived from program data, or a matched contract
   for the producer. Track explicit physical addresses through pointer
   arithmetic, fixed aliases and forwarded arguments. Storing a numeric
   address in an ordinary cell does not make the destination ordinary.
3. Check every live byte against argument setup, entry capture, results,
   pointer preparation, scratch, helpers and descendant homes in their own
   frames. Include temporary writes even if the callee later restores the
   byte, unless a verified save/restore boundary protects the value from all
   intervening uses and reentry. Keep the existing ABI and lifetime checks.

Carry the distinction through direct calls and acyclic wrappers. A forwarded
pointer retains its argument identity, offset, scale and width until the
actual argument settles the obligation. At a join, retain all possible
physical accesses alongside any ordinary effect. If a path may supply an
explicit address and its extent remains unknown, exclude every candidate it
could touch. An opaque operation, unknown call, stale review or missing
machine effect leaves only independently guaranteed bytes available.
Reviewed buffers and callbacks retain their own contract requirements.

#### When a bound is necessary

| Question | Required evidence |
| --- | --- |
| Can an ordinary array store alias an unrelated private local? | Address control and classification as ordinary program data suffice to exclude that alias. No index bound is needed. |
| Can a physical access observe the old home or the proposed one? | Check both layouts against the possible byte range, including fixed backing, aliases, indexing, word width and wrap. A conservative superset suffices. |
| Can a store change a pointer, index or address pair needed later? | Prove the relevant bytes survive, derive the later access afresh, or leave it unresolved. A bound may be needed even when the caller's local is private. |
| Can the callee use a pool byte for its own purposes? | Require the selected instructions' physical effects or an applicable ABI or review guarantee. Array bounds cannot establish this. |

For example, the same writer can receive an ordinary array at one call and
a fixed base of `$E0` at another. A byte store at index three in the second
call excludes `$E3`. If that index is unknown, the physical range must cover
its possible values. Failure to recover the base at a third call supplies
no evidence that it is ordinary.
[Call-site controls](../src/mir6502/analysis/known_callees/native_writes/tests.rs#L109)

#### Scope of the simplification

The [native summary](../src/mir6502/analysis/known_callees.rs) can currently
lose the entire write footprint when an indexed store has no proven bound.
Keep an ordinary pointee effect and the independently known physical writes
together in `MirKnownMemoryWrites::Pointee` when the conditions above hold.
Make that distinction while the operation and its operands are available.
An existing `Unknown` summary cannot be treated as preservation.

For an ordinary access, remove the requirement to propagate a maximum
index through wrappers solely to prove the caller's private home disjoint.
Keep [index analysis](../src/mir6502/analysis/known_callees/native_writes/indexed_cells.rs)
where it resolves physical spans, protects address inputs or supplies a
stronger memory fact. Keep [numeric observation collection](../src/mir6502/analysis/known_callees/native_writes/observations.rs)
independent of summary precision. An unresolved store must never hide an
explicit read or write elsewhere in the routine.

Only the private-byte query may use this distinction to infer preservation.
General memory queries must still allow the pointee write.
Keep call ordering, value invalidation,
fixed-address checks and the rules for exposed objects unchanged.
[Discovery](../src/mir6502/parameter_homes/cross_call.rs) and
[expanded verification](../src/mir6502/parameter_homes/lifetimes.rs) must
apply the same rule to the actual call sites in their respective bodies,
including manually supplied bindings. Replay
[physical observations](../src/mir6502/parameter_homes/physical.rs) against
both layouts even when a descendant performs the access.

#### Existing sources of evidence

An indirect byte store can also use a program-data word held in two ordinary
byte arrays. A native producer must fill both lanes at the same index from one
declared word. The consumer must read both lanes at the same index without
intervening writes to the arrays or index. Independent writers, exposed table
addresses and literal address definitions in the producer keep the write
footprint unknown. This proof applies to private homes. The indirect store
retains its general memory effects.

A literal register-capture prefix can supply exact effects to the acyclic
call analysis when the image is above zero page. The decoder requires a
complete sequence of direct `STA`, `STX` or `STY` zero-page stores followed
by native MIR. The analysis composes the register reads and fixed-address
writes with the rest of the routine. Each store preserves flags and the stack.
Emission and storage-observation checks use the original machine block.

The acyclic source-home analysis can also compose a reviewed SYS `Plot`
call with the default exiting error vector. Entry analysis reserves its
workspace and tracks the A, X and Y arguments. Return analysis combines the
CIO application ZP guarantee with the wrapper's possible writes and the
enclosing routine's own footprint. `Plot` contributes no definite result
definitions. An unresolved error vector keeps this composition unavailable.

The [paged-Y proof](../src/mir6502/analysis/known_callees/native_writes/paged_index.rs)
establishes an ordinary image array above ZP and a matching pointer pair
and Y. Private residence needs no upper bound on this subscript. A consumer
that needs a physical range still has to verify its bound on the selected
instructions. Writes between a guard and argument staging can invalidate
that bound. Reusing an address across a call also requires that its inputs
survive.

**TN acceptance case.** `Print` passes the value of `s(i)` to `Putchar`.
Neither the address of the loop index nor the address of the cell holding
the string pointer is passed. `CalcAdr` defines the screen pointer at
`$E6/$E7`, `Internal` writes its result at `$A0`, and `Putchar` writes
through the screen pointer. Both `Print.i` and `Print.s` pass the cost and layout checks.
A live candidate overlapping `$A0` fails at that same call. This uses the
existing assembly reviews and requires no screen-address bound.
[TN source](../samples/tn/modern/LIB.ACT) ·
[Implementation plan](archive/implementation-plans/mir6502/MIR6502_CROSS_CALL_POINTER_WRITES_IMPLEMENTATION_PLAN.md)

**TN counterexample.** In [Copy](benchmarks/6502-zp-admission/README.md#tn)
the reviewed `Bget` buffer still requires a destination check. The input
review for `Bput` gives no guarantee about writes on return. Even if both
were resolved, independent conflicts already exclude all 24 pool bytes
for each of the eight rejected scalars. A private address cannot recover
bytes the current call contracts reserve.

### Indexed writes through mutable pointer cells

For a store at `load_word(cell) + index * scale + offset`, classify the
value loaded from the cell. The cell's own address says nothing about the
destination. Track both pointer bytes and the selected address preparation.
Substitute actual arguments through [native wrappers](../src/mir6502/analysis/known_callees/native_writes/indexed_cells/calls.rs).
Where a physical range matters, include scaling, offset, every byte of the
store and 16-bit wrap. A length argument supplies a bound only if the
program relates the index to that length at the store.

A second store can reuse a previous fact only while its inputs remain
valid. In the [pointer reload test](../tools/vm-runtime-tests/tests/home_admission.rs#L713)
the cell at `$0700` initially points to itself. Writing `$20` at index zero
changes its low byte. Reloading it for index one writes to `$0721`. Reusing
the original base would predict `$0701`. Invalidate facts on writes to
either lane, the index or the physical carrier, including through aliases.
If the new origin is unresolved, retain the conservative decision.

**Toolkit SORT.** The [admission audit](benchmarks/6502-zp-admission/README.md#sort)
found six words in `Partition` blocked across `Swap`. First ask whether
each store through `BArray`, `CArray` or `IArray` is an ordinary access and
whether its preparation survives. In [BSwap](../samples/toolkit/modern/SORT.ACT#L130)
the second store reloads `BArray`. Proving the first store stays within
[DM1's array](../samples/toolkit/modern/SORT.DM1#L9) is one way to protect
that reload. A separate proof that the reload still yields an ordinary
pointer also suffices for private homes. There is no independent requirement
to prove the sorting algorithm keeps every index in `0..499`. Cover both
lanes in the word variants and all feasible branches unless a current
`SortKind` fact excludes one. The [qualification](benchmarks/6502-private-home-writes/README.md#why-sort-still-keeps-six-words-inline)
found that the first store already lacks a proven pointer base at each of
the five calls. All six words remain inline in both demos.

**Acceptance.** Use an ordinary array and a runtime index for which the
compiler has no upper bound beyond the type. Compare the same store in the
caller, in a direct callee and through a wrapper. With disjoint machine
effects, require a surviving private ZP value and the correct stored result.
Check the same decision for a supplied binding. Exercise an exposed sibling,
a numeric destination on only one branch, a word overlapping by one lane,
address wrap, a retargeted pointer, scratch overlap and an opaque descendant.
Protect an [observed old inline address](../tools/vm-runtime-tests/tests/home_admission.rs#L636)
even if the proposed ZP byte is disjoint. For [DM1](../samples/toolkit/modern/SORT.DM1)
and [DM2](../samples/toolkit/modern/SORT.DM2), verify sorted data and stack
balance on both runtimes. Report actual homes or remaining blockers, XEX
sizes and sort-only cycles. [SORT runtime fixture](../fixtures/runtime/sort_runtime.act)

## Placement and verification

Replace the indirect-write veto in both
[candidate eligibility](../src/mir6502/parameter_homes.rs) and
[expanded lifetime verification](../src/mir6502/parameter_homes/lifetimes.rs)
for objects satisfying the shared contract. Check those objects even when MIR
bindings are supplied directly rather than produced by automatic selection.

Qualified operations include native byte/word indexed reads and writes,
immediate BYTE shifts, and the materializer's native WORD shift recipes.
The latter cover identity, small shifts, lane projection and a zero result.
They require unused carry input and output. Lane selection preserves complete
pointer-cell reads. When an operation selects a helper, its typed invocation
and caller staging must agree with the selected executable. Expanded residence
verification checks the physical writes against every live sibling.
See the [parameter-home design](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#further-widening-follows-measured-blockers).

For a native absolute-indexed store with a numeric base, the layout proof
checks both the old and proposed home against every possible destination.
An eight-bit X or Y index covers offsets 0 through 255, plus any additional
bytes of the stored value, with addresses wrapping at `$FFFF`. For example,
`STA $02C0,Y` is disjoint from every ZP home even when Y is unknown. Leaf
and cross-call selection exclude observed pool bytes before assigning homes.

An array parameter with a verified scalar word ABI lane is a pointer cell and
may receive a home. This does not promote inline array objects or reinterpret
array storage that has no scalar lane.

Keep current source-ZP exclusions, logical binding resolution, scratch
reservations, definite initialization, call checks and pair coherence. Binding
selection may exclude live call-clobbered slots as today. Expanded verification
must still catch hidden physical conflicts in the candidate.

InvocationHomes consumes address control plus its existing initialization,
residence and ABI proofs. Its current scoped cleanup exception does not become
a general permission to prune source storage or move inline allocations.
Terminal cleanup continues to prove individual stores dead and replay earlier
preservation obligations. It may not ignore an observation merely because a
source object is now classified unexposed.

Use the same retained core continuation and combined ordinary-call proposal.
Keep frames/bindings fixed within downstream terminal transactions. Recheck
explicit physical observations using authoritative baseline and candidate
layouts and retained witnesses. Recompute candidate facts after expansion;
stale facts never validate a caller rewrite. Accept only a valid, strictly
smaller complete image, with exact rollback otherwise. No subset retries,
extra materialization stage or per-object compilation is added.

### Loop-carried compiler spills

An optimized source local can become a compiler spill before placement. Its
absence from the source-local binding table must not permanently exclude it
from ZP. Use `StorageOwnership` to select private byte spills, retaining address
exposure, source-owned bytes and definite entry initialization as exclusions.

The allocator considers CFG-spanning byte spills in callers of ordinary leaves.
A spill can share a byte in `$E0..$EF` with a named home or another spill.
Discovery checks the occupants' uses, definitions, call sites and possible
reentry. The verifier repeats the checks after expansion, using distinct
logical identities even when several occupants have the same physical address.
Ordinary pointee stores use the existing private-storage boundary and
physical scratch checks.
[Lifetime-aware spill placement](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#lifetime-aware-spill-placement)

Discover these spills after core materialization and coloring, inside the same
combined cross-call placement trial. Do not carry spill IDs across core replay.
Allocate before late cleanup so its decisions and preservation witnesses are
rebuilt for the new homes. Keep downstream frames fixed. Recheck final callee
writes, scratch conflicts and explicit observations in retained source, accepted
fallback, original core and final layouts. Protect the fallback's entire inline
spill inventory for affected callers when coloring prevents an ID correspondence.
A single measurement of the original core supplies the old spill addresses.
Acceptance remains strict whole-image improvement, with
complete rollback on a failed proof or cost check.

## ZP home lifetimes and persistent storage

Direct invocation placement implemented 2026-11-16; dedicated persistent homes
and working copies remain proposed. This extends placement policy without
changing Action local persistence or relaxing the address-control contract above.

The [implementation plan](archive/implementation-plans/mir6502/MIR6502_ZP_HOME_LIFETIMES_IMPLEMENTATION_PLAN.md)
delivers direct invocation placement and lifetime-based sharing in four slices.
The [qualification](benchmarks/6502-zp-home-lifetimes/README.md) records the
optimized default, focused execution checks and TN's four-byte saving. Dedicated
persistent reservations have a separate initialization and global-preservation
boundary; working copies remain optional follow-on work.

### Decision

A value's storage duration does not determine its address range. Prefer a direct
ZP home when its value lifetime and physical preservation permit it. Separate
call subtrees may share the same bytes when their values do not interfere;
placing a home in ZP does not imply reserving those bytes for the whole program.

The strategy order is:

1. Direct ZP homes, shared wherever proven value lifetimes permit. Extend the
   existing placement and reservation machinery without adding a backing copy.
2. Dedicated ZP homes for values that must persist between invocations, where
   reservation, initialization, preservation and final size justify them.
3. Optional working copies with retained canonical backing, only when measured
   savings justify the extra traffic and storage. They are not a prerequisite
   for either direct strategy.

These arrangements have different proof obligations:

| Arrangement | Canonical storage | ZP reservation | Required value at entry |
| --- | --- | --- | --- |
| Direct invocation home | Selected ZP bytes | Proven value lifetime; existing policy conservatively reserves the invocation | Defined by capture or this invocation before use |
| Dedicated persistent home | Selected ZP bytes | Includes time between invocations; program lifetime unless a shorter interval is proved | Same initial and retained value as the original object |
| ZP working copy | Existing source home | Bounded live region | Copy invalid until populated from a proven current value |

There is no measured pool-exhaustion result that makes working copies the
preferred strategy. They retain backing storage and can add stores and reloads,
which matters when optimizing for image size. Measure ZP pressure and complete
image cost; do not infer exhaustion from the total number of declared homes.

An entry-dependent local remains ineligible for the existing invocation-home
binding. Do not simply remove that verifier check or silently reinterpret
`MirLocalHome::ZeroPage` as a permanent reservation or a cache.

### Sharing follows value lifetimes

Call-graph separation proves that supported activations cannot overlap. Sharing
also requires that no value needed later is lost. For example:

```text
A defines a retained local value
B writes the same proposed ZP bytes
A reads its retained value on its next invocation
```

A and B do not execute simultaneously, but their values interfere. Conversely,
if both define their homes before each read on every invocation and neither can
reenter the other, their independent subtrees can reuse those bytes.

Use the existing call graph, logical liveness and physical reservations:

- Sibling subtrees may reuse bytes when neither has a retained value crossing
  execution of the other. This must hold for their relevant descendants too.
- A caller's home conflicts with descendant writes while its value is live
  across the call. Discovery now computes exclusions separately for each object
  using logical byte liveness; expanded residence verification repeats that
  proof after physical placement. Distinct objects within one routine remain
  conservatively disjoint.
- Argument setup, result delivery, helpers and scratch participate in the same
  interference check. A disjoint source call graph alone does not certify them.
- Recursion, callbacks, interrupts and unresolved targets require applicable
  preservation/non-overlap facts. Missing facts retain the existing placement;
  this extension does not add general recursive or asynchronous analysis.
  A proven-dead value at a supported direct native call needs no preservation,
  even for reentry. This does not turn static parameters into automatic storage
  or certify any value that crosses a recursive call.

Source persistence alone does not force a program-long reservation when all
relevant values are proved dead before reuse. An entry read does require
preserving the reaching value until that read unless a separate transformation
proves it unnecessary. Do not infer death merely from a routine returning.

Reuse the coordinated proposal and sibling-reuse rules in the
[acyclic call-chain design](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#proposed-extension-zp-placement-through-acyclic-call-chains).
Do not create a second call-graph allocator or another per-subtree compilation
trial. The implemented live-call refinement retains one combined trial and the
existing leaf-only preservation certificates; nested contract composition is
still separate work.

### Dedicated persistent ZP homes

A direct persistent binding replaces the canonical inline home. Its reservation
must cover every interval in which the retained value is needed, including time
when the owning routine is inactive. Until a shorter lifetime is proved, use an
explicit program-lifetime reservation visible to all routine allocators,
ABI/scratch users, helper expansion and final layout. Separate call subtrees
cannot reuse these particular bytes merely because their activations are disjoint.
Other invocation homes remain shareable under the preceding rules.

Such placement must preserve initial contents, subsequent stores and repeated
program-entry behavior. ZP contents cannot be assumed to match emitted inline
storage at startup. Account for any required initialization in both semantics
and final cost. Source-owned ZP, fixed aliases, hardware, numeric observations
and runtime/interrupt reservations retain precedence.

Compiler-wide reservation alone cannot certify opaque external code. Relevant
runtime, assembly and external-call contracts must preserve the object while it
is live, including between owner invocations. Unknown obligations keep the
existing home. This design does not invent guarantees for the keyboard handler.

Global ZP pressure is part of profitability: a dedicated home can force larger
code or spills elsewhere, while invocation homes can share. Accept a reservation
only through whole-image measurement and complete rollback of affected placement
state. Implement direct placement and sharing first; persistent reservations are
a distinct extension that does not depend on introducing working copies.

### PopUp.menu and the actual lifetime

In [PopUp](../samples/tn/modern/LIB.ACT), `Push(menu)` reads the previous value
before `menu = mp`; `menu = Pull()` restores it near return. The current local
liveness analysis correctly identifies an entry dependency. A direct ZP home
is possible if its retained value and physical bytes can be preserved over the
required lifetime. Call-subtree sharing alone does not justify overwriting this
entry value. Proving that the save/restore value is unobservable would be a
separate transformation, not an assumption made by placement.

If a direct home cannot be justified, inline storage remains the fallback. A
working copy for the value defined by `menu = mp` is an optional size candidate;
the following table describes that alternative, not the default placement:

| Point | Canonical menu home | Working copy |
| --- | --- | --- |
| Entry and `Push(menu)` | Previous invocation value | Invalid; entry must not read it |
| `menu = mp` | Updated to the current menu | May be populated from the same value |
| Menu traversal and redraw | Remains authoritative | Reads may use it while validity and physical preservation are proved |
| A call without sufficient preservation facts | Remains authoritative under normal source semantics | Invalidate; refill after the call only if profitable |
| `menu = Pull()` | Receives the restored value | The traversal copy is dead; no refill is necessary |
| Return and time between invocations | Retains the restored value | Bytes may be reused by other routines |

Keep the source calls and their order. This design does not remove Push/Pull,
change arena contents or failure behavior, assume the saved value is irrelevant,
or turn a static local into an automatic one. Recursive or callback invocation
does not grant permission to overwrite a live copy: it needs a preservation
proof or forces invalidation before control returns to cached reads.

### Optional working copies and validity

If working copies are implemented, start with unexposed, ordinary, nonvolatile
BYTE/WORD scalar and pointer cells with inline canonical homes. Reuse
`ObjectAddressControl`;
fixed addresses, aliases, address-exposed cells and unsupported storage shapes
retain their present policy.
An entry dependency alone no longer excludes a working-copy candidate, since
the canonical home remains intact. Do not broaden initializer-backed or other
previously excluded storage in this slice.

Canonical storage remains authoritative at every source observation boundary.
Initially keep every logical source store to that home. When a selected region
needs the new value, also populate the working copy or invalidate the old copy.
There is no deferred write-back, dirty state, implicit exit flush or source-store
deletion permission. Extra copy traffic must earn its cost in final emission.

A cached read requires all of the following:

- Every incoming path establishes the complete current value in the copy.
  Reuse existing reaching-definition/value and CFG analyses; a declaration or a
  physical scratch write is not initialization.
- No intervening logical write has made the copy stale. Full definitions can
  update both homes; partial/unknown definitions invalidate the copy unless the
  existing byte facts prove the complete value remains current.
- No intervening physical write has clobbered a selected ZP byte. Preserve word
  lane coherence and the addressing constraints of any pointer consumer.
- Substituting the ordinary home read preserves source ordering, required
  register/flag state and observable reads. It grants no access-reordering rule.

At CFG joins, retain a copy only when every predecessor proves it agrees with
the current canonical value. Otherwise invalidate it and use the canonical home
or explicitly refill. Loop backedges obey the same rule; no validity may be
assumed on the first iteration. The first slice may decline joins requiring
new edge copies or complex region splitting.

### Per-home admission and call boundaries

Classify each object and value region independently. `PopUp` passes `@c` to
Range; keeping `c` inline must not reject an unrelated direct home or optional
working copy. Direct address formation for such an inline object is admissible
through its existing typed address-reference effects. Keep routine-wide ABI and
structural verification, but do not
turn one object's exposure or persistence into a veto for every other object.
Unsupported effects can end a proposed region; this is not permission to lower
unsupported executable operations or weaken their normal verification.

Use logical liveness to ask whether a value must survive a particular call. Check
argument setup before invocation effects and argument reads before clobbers.
A value dead before the call requires no preservation proof for that call. A
new result defined after the call has no lifetime before it. This also explains
why PopUp's `item`, consumed between FindItem and Ord, should not require a
contract for Range/Getchar; return-home forwarding remains a separate candidate.
The first direct-placement slice keeps result slots excluded even at a dead
call boundary. Reusing those bytes requires a distinct handoff between the
source value and the returned value, beyond proving that the source value died.

Dead boundaries still require supported call inputs. The implemented slice
admits direct native Action entries with canonical flattened ABI lanes, checking
any available actual-entry requirements. A selected SArgs capture supplies the
full set of incoming lanes for a wide native entry. A reviewed assembly entry
requires its matched call contract. Unknown preservation clobbers every
resident byte at a dead boundary. In TN, `PopUp.menu` is entry-dependent and
`@c` exposes `PopUp.c`.

For native pointee writers, discovery excludes layout-independent numeric ZP
observations using the existing physical-observation inventory. This avoids
known conflicts before the combined trial. Symbolic observations, old-home
overlaps, setup/scratch clobbers and preservation replay still require the final
candidate's proofs. Failure or non-improvement restores the exact selected
artifact; discovery adds neither subset retries nor another continuation.

A direct home is authoritative. A live value must survive the callee's physical
clobbers; it cannot be invalidated and reloaded from a nonexistent backing copy.
Preserve legitimate source writes according to their ordinary semantics. When
the required direct-home proof is missing, retain the existing home unless a
separately qualified and profitable preservation strategy applies.

For a copy kept across a call, prove both that its physical bytes survive and
that the corresponding canonical value is unchanged. A callee preserving a ZP
pair can still modify the source object; conversely an unchanged object does
not protect its working pair from ABI or scratch writes. Reuse current typed
entry, write, exposure and preservation facts, including permitted object-specific
pointee reasoning. Do not turn an Unknown whole-memory summary into Exact.

When either proof is missing, invalidate the copy and retain canonical reads
after the call, or refill from canonical storage after the call. Synchronized
stores let unknown readers observe the proper source value without a read-footprint
proof. Reloading after a possible write preserves that write's normal meaning.
Cache invalidation does not bypass the existing call ABI or emission checks.

In TN's `PopUp → Range → Getchar` chain, MIR analyzes the native `Range`
and stops at `Getchar`. Its signature supplies zero Action! arguments and a
one-byte result in `$A0`. The reviewed keyboard boundary accepts the ordinary
ABI, returns the key in A and `$A0`, and preserves `$A1` and `$E0–$EF`
on normal return. Its general memory reads and writes remain unknown.
For a native caller, intersect the preserved bytes of its opaque callees
and account for the caller's own stores, argument staging and indirect
destinations. This decision requires no inspection of the keyboard handler.
The write-through contract binds `Range`'s one-byte update to
`PopUp.c` when the third argument is `@c`. [Write-through contracts](6502_SHARED_CALLEE_FACTS_DESIGN.md#write-through-contracts) · [PopUp placement example](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#tn-examples) · [TN declarations](../samples/tn/modern/LIB.ACT) · [Opaque call facts](6502_SHARED_CALLEE_FACTS_DESIGN.md#opaque-reviewed-calls-at-every-depth)

### MIR ownership and shared machinery

SemIR continues to own local persistence and initialization semantics, carried
by verified NIR. MIR6502 chooses homes, reservation lifetimes and physical bytes.
It must not look back into SemIR or infer lifetime meaning from a name such as `menu`.
Missing semantic facts require a separate typed-IR contract change.

Retain the canonical ParamId/LocalId. Direct placement changes its binding;
reservation facts must distinguish invocation and retained-value obligations.
A direct home has one authoritative location and needs no synchronized duplicate.
When choosing an optional copy, keep the canonical binding and represent the copy
with existing compiler-private MIR homes and explicit loads/stores.
Associate a copy proof with the owning routine, logical object, selected bytes
and CFG definition/use sites. Printed names and trace events are diagnostics.
Do not give one LocalId two ambiguous physical meanings or pretend that its
canonical inline allocation disappeared.

Extend the existing placement, value-tracking and preservation machinery rather
than adding a second local allocator or exposure inventory. Reuse virtual-ZP
reservations and the current pointer-retention consumers where applicable;
competing strategies must not independently allocate copies of the same value
using stale facts. An immutable candidate owns its facts; rewrites that change
definitions, calls, regions or layout require fresh validation.

Source maps and physical storage records identify the selected canonical home,
including a direct ZP binding. A working copy remains a private allocation with
a bounded lifetime. `InvocationHomes` must not classify the persistent object itself as
dead at return merely because one copy has died. Existing private cleanup may
remove redundant copy operations only under its normal proofs.

### Acceptance and focused qualification

Use the existing selected continuation and final-cost transaction. Establish
home allocation and any copies before downstream cleanup, keep frames fixed
within terminal transactions, and replay preservation obligations against the
final candidate.
Validate explicit observations against retained source/witnesses and authoritative
physical layouts. Do not add per-home compilation or a per-routine growth veto.
Invalid or non-improving candidates restore the exact selected artifact and
reservations.

Report instruction savings, removed inline storage, initialization/copy/reload
costs and peak or dedicated ZP use separately. Direct placement may remove the
old inline home; working copies retain it and must not claim its bytes as saved.
Measure competing use of the pool through the final image, without assuming a
distinct reservation for every routine. PopUp is a qualification case, not an
admission special case or a promised size reduction. Its existing call boundaries
may leave no profitable region until their contracts improve.

Focus qualification on the strategy being implemented:

- Direct sharing: two independent subtrees reuse bytes successfully; a caller
  value live across a descendant's clobber cannot use those bytes. Include a
  short-lived local and an exposed sibling parameter.
- Persistent homes: interleave repeated invocations of two routines whose entry
  reads need their old values. Verify that their live retained homes cannot
  overlap, initial contents are preserved, and unrelated scratch cannot overwrite
  them while their owners are inactive.
- Optional copies, when implemented: reuse temporary bytes between invocations
  while canonical values survive; cover preserved and unknown/clobbering calls,
  conditional definition/join and both word lanes.

Check results and retained state against independent oracles. Reuse existing
observation, reservation and terminal-replay controls, including exact rollback.
An implementation plan will choose the affected MIR6502 unit and VM targets,
with LF/CRLF coverage wherever host-text fixtures are introduced. Do not require
working-copy machinery or its tests to qualify direct placement.

## Ownership of the boundary and scope

Source meaning and persistent-local behavior remain owned by SemIR and carried
by verified NIR. MIR6502 derives exposure, lifetime and placement facts from
those typed inputs. Emission resolves final addresses and proof obligations.
No SemIR lookback, string-based identity or NIR shape change is planned. If a
required source fact is absent from NIR, separate that contract migration and
apply its shared checks rather than reconstructing meaning in MIR.

New recursive/nested-call contract analysis, assembly admission, arbitrary
pointer-range analysis, array-object promotion, source-variable DSE and new
ABI/result coalescing are outside this proposal. Direct-home sharing reuses the
call-chain design and its qualified contracts; it does not establish new ones.
Eligible source objects continue to use existing home tables and feature gates.
There is no Sort-specific rule.

## Qualification

Use independent controls for equal exposure facts before/after binding, actual
pointer reads/writes beside live homes, explicit exposure, physical scratch
collisions, stale facts and persistent locals. Execute a native array swap with
a live scalar and an ordinary leaf call, including a word crossing a page.
Check results and program-memory sentinels against an independent oracle.
Do not use an undeclared pointer into a hidden home as a supported-program oracle.

Reuse the final [callee-facts qualification](benchmarks/6502-callee-facts-repair/README.md):
TN is 9,846 bytes, Sort is 250 code bytes with three mapped ordinary-home bytes,
and its Fnamecmp call passes independently. Measure actual selection and savings;
remaining scratch or cost failures are valid outcomes. The implementation plan
scopes local testing to focused unit/VM groups and one final TN measurement.

The [completed qualification](benchmarks/6502-unexposed-object-storage/README.md)
measures **9,838 bytes**, eight fewer than the baseline. Instr gains three ZP
parameter bytes and saves five code bytes. Sort passes native-body admission but
remains inline because TN's explicit assembly-observation inventory is incomplete;
its Fnamecmp call contract passes independently. Existing Ord/Items/FindItem
savings survive. Materializations and emissions are unchanged; final emission
now retains four additional source-storage inventories.

The follow-up [labeled data block plan](LABELED_DATA_BLOCK_IMPLEMENTATION_PLAN.md)
implements explicit `DATA name = [...]` declarations so menu data can leave the
executable machine-block scan while retaining storage and relocation protection.
Unclassified raw machine blocks remain conservative. The
[DATA qualification](benchmarks/6502-labeled-data/README.md) preserves all six
TN table payloads and the 9,838-byte image size. Sort remains inline: the first
unresolved observation is now identified as Block's machine block m7, whose
symbolic `(screen),Y` pointer fetch is not resolved by the observation scanner
despite screen's fixed `$E6` address. This is a separate scanner limitation;
DATA does not weaken the physical-observation requirement.
The completed [fixed-address observation plan](archive/implementation-plans/mir6502/MIR6502_FIXED_ADDRESS_OBSERVATION_IMPLEMENTATION_PLAN.md)
shares typed fixed-storage resolution between the scanner and physical collector.
Its [qualification](benchmarks/6502-fixed-address-observations/README.md) resolves
Block/m7 while preserving the exact 9,838-byte image. Sort's first unresolved
observation is now _Cio/m11's layout-dependent `JMP (ErrorHandler)`; the selected
program also retains unresolved blocks in _StrNam, Range and MakeJmp.

The [symbolic-observation qualification](benchmarks/6502-symbolic-storage-observations/README.md)
resolves all four remaining obligations while preserving Unknown pointee and
helper effects. Sort's two-byte `h` local now resides at `$E2/$E3`, saving six
bytes including its former inline storage. Complete observations also permit
existing terminal cleanup to remove four two-byte staging stores. TN is now
**9,824 bytes**, 14 fewer than the fixed-address baseline, with unchanged
materialization/emission counts and unchanged leaf entry/exit summaries.
Explicit physical conflicts still reject the combined proposal with exact
rollback; complete decoding alone never proves a placement safe.
