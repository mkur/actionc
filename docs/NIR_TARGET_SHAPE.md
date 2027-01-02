# NIR Target Shape

Snapshot date: 2026-09-04. Updated for the target-parameterized NIR contract,
typed target-independent sizes, offsets, and absolute addresses, the completed
TAC-to-NIR naming migration, address-based native `REAL`
operations, cartridge-compatible integer arithmetic typing, explicit record
copies, and the native scalar/callable type surface.

This document describes the target shape of NIR, the Normalized Intermediate
Representation implemented under `src/nir`. It is the contract for hardening,
optimizer work, and independent MIR6502, MIR65816, and MIR68K consumers.

Parts of this document remain aspirational where legacy NIR variants are still
representable internally. The verifier rejects those variants from executable
NIR, and `fixtures/nir` is the optimizer-facing snapshot contract. There is no
separate TAC module or TAC fixture contract.

`NirRoutineEntry::source_span` carries the optional routine source location as
debug metadata. It survives optimization and has no effect on placement, ABI,
or printed executable IR. MIR6502 output associates retained routine ranges
with these NIR locations after final layout; foreign-code locations travel
with their machine-block payloads. Generated entries have no source location.
These are routine and machine-block mappings, not statement-level provenance.

`NirRoutineEntry::abi_inputs_only_review` carries an optional source review
fingerprint from SemIR. NIR prints it as entry metadata and preserves it
through optimization. MIR6502 owns matching the body and ABI to the review
and applying the resulting caller obligation to direct-call source homes.
Instruction effects, read footprints and physical entry liveness retain
their own proofs.

Routine `inline` metadata carries a typed `Auto` / `Prefer` optimization
preference keyed by the routine's stable ID. AST and SemIR own declaration
validation and preserve the diagnostic source span through imports and classic
projections. NIR preserves the preference through optimization; it is neither
an executable operation nor part of the callable type, effects or ABI. The NIR
verifier rejects requests on external declarations. MIR6502 receives these facts
directly from verified NIR and owns eligibility, growth limits and cost decisions.
Printers show non-default metadata as `inline prefer`; default output is unchanged.

For requested routines with at most two parameters, eight blocks and 128 NIR
operations, existing scalar promotion may admit private 8/16/32-bit scratch
below its automatic hot/relay profitability thresholds. The shared storage
analysis must still prove every read has a definition in the current invocation.
Initializers, persistent read-before-definition, addresses/aliases, volatility,
aggregate storage and observable call access remain blockers. Promotion uses the
existing typed SSA/block-parameter rewrite and verifier; the preference supplies
no new alias or lifetime facts. The `inline_scratch` fixture intentionally changes
from routine-static scratch loads/stores to values and a typed join after
optimization. Retained helpers are a subsequent MIR decision.

Modern enum values enter executable NIR as U8 loads/stores, literals, casts,
parameters, and results. Nominal identities and member names remain semantic or
debug metadata; equal machine widths never authorize a source enum conversion.
SemIR validates initializer leaves and CASE label types before this boundary.
CASE lowers one captured selector into ordinary Compare/Branch/Goto blocks,
preserving source arm order and a no-match continuation when ELSE is absent.
There is no executable Enum, Switch, source label expression, or enum runtime
helper. The existing verifier and optimizer operate on these ordinary forms.

Modern integer/enum IF expressions enter NIR as ordinary condition branches,
selected-arm computation and a typed block parameter at the value join. Each
normal incoming edge supplies exactly one value of the result representation
type. Existing verification checks edge arity/types and dominance; no new
executable selection operation or source-name result home is introduced. SemIR
owns the mandatory ELSE, exact canonical arm types and nominal enum identity.
Result arms use value semantics even when the selection is itself a condition.
Only reached conditions and the selected result execute; surrounding operands
remain captured across their effects. Optimization starts after verification
and preserves calls and volatile reads even when the result is discarded.

Integer/enum CASE values use the same normalized intervals and ordered guard
dispatch as statements. Shared SemIR represents a `CaseValue` using
`SemCaseArm<SemCaseResult>`; statement arms retain statement-list bodies. SemIR checks
an explicit final ELSE and exact arm result types before NIR. The selector is
evaluated once into a value retained across guard calls or writes; every normal
selected arm supplies one typed join argument. Labels never execute, and NIR
has no CASE-value operation or source type/coverage lookup. The same lowering
helper serves statement and expression dispatch.

Variant CASE values share statement pattern resolution, coverage, binder scopes
and aggregate capture. `SemCaseValue.preparation` owns the ordered selector
snapshot and any early deep validation. Each `SemCaseResult` either yields a
typed expression after arm-local preparation or terminates with a structured
fault. Guard binders initialize only after their pattern tests succeed; other
binders initialize only on the selected arm. All declaration, storage and
dependency walks include these expression-local preparations. NIR sees only
resolved storage, byte-offset tests and ordinary dispatch; no constructor name,
pattern or source scope becomes executable. Exhaustive source matches need no
ELSE, but invalid tags retain terminal fault paths with no edge to the result
join. Flat matching may fuse outer validation into dispatch. Establish
active nested validity before payload tests, binders, guards or user ELSE.
The [nested dispatch](VARIANT_CASE_VALIDATION.md#dispatch-for-nested-variants)
allows an outer tag branch to select which fields require checks.
Comparison results are converted from NIR Bool to the source BYTE representation
before joining, preserving the verifier's exact edge-type contract.

Joining a selection does not relax ordering barriers or add alias facts.
Captured destinations, earlier operands and argument values remain live across
guard/result calls. Unused joins may disappear only while preserving required
effects. Proving validity can remove a redundant check even when the
constructor remains unknown. Resolving a particular arm additionally
requires evidence for its constructor and any pattern tests or guards.
MIR6502 chooses edge copies and register placement from verified NIR alone.
See the [measured statement/value comparison](Action_2027/IF_CASE_EXPRESSIONS_CODEGEN_AUDIT.md)
for the current cost of these ordinary joins.

Local `USE ALL FROM` openings are resolved by SemIR to the same constructor IDs
as qualified expressions/patterns. Their lexical scopes carry no executable
operation, storage, effects or name lookup
into NIR; constructor computation and validation retain the existing contract.

For a SemIR `FOR`, the entry path stores the start value and evaluates the
inclusive limit before branching to the test. The limit is a typed value
that dominates the test, including when a selection yields it at a join.
Only the counter is reloaded for each comparison. Backedges bypass all
limit computation, including calls and volatile loads. A target must keep
the captured value available across body calls and nested loops. The step
and wrap guard retain their separate execution points.

Modern LET bindings enter NIR as ordinary typed local storage, initializer
computation, stores and loads. SemIR resolves sequential scopes and enforces
immutability before this boundary; there is no executable LET operation or
source-name lookup. Each binding has a distinct storage identity. Initialization
remains at the source execution point, including repeated loop entries, and is
not emitted as static data. Source immutability does not mark the storage as
permanently read-only or prove initializer purity. Existing verified passes may
propagate values/remove unused homes only while preserving calls, volatile reads
and other ordered effects. LET adds no specialized optimizer or target strategy.

Record-valued bindings use the shared typed-place/`CopyBytes` value transfer.
Their local purpose is `AggregateCapture`: ordinary backing, complete nominal
aggregate layout and executable initialization, with the target's existing
storage duration. The verifier rejects scalar types, external/alias backing or
static initializers for this purpose. The semantic boundary prohibits source
address escape; the marker alone does not license alias-sensitive optimization
or imply that Atari static activation is reentrant. Pointer-valued subobjects
are loaded explicitly before selecting pointee fields, so nested/indexed pointer
cells need no target-specific source reconstruction.

Fresh aggregate initialization is selected in shared SemIR lowering, before
NIR optimization: eligible constructors write payload/gaps/tag into the fresh
binding or an inline field of its private enclosing capture. Ordinary snapshots
still copy the full image, with checked sources validated before publication.
Whole native automatic bindings may be aggregate call-result homes; Atari
routine-static calls keep staging without a nonreentry proof. The complete-home
ABI verifier is unchanged: a nested field is not a legal call-result capture.
Replacement assignments and CASE snapshots retain their existing boundaries.
See [fresh initialization](PRIVATE_AGGREGATE_FRESH_INITIALIZATION.md) for the
bounded effect/backing proof and measurements. No new executable NIR form or
general aggregate copy-forwarding pass is introduced by this lowering change.

Aggregate references carry the defining semantic `SymbolId` through SemIR into
`NirTypeKind::Record.definition`, including through pointers and callable facts.
The reference is finite: it never contains the record's recursively expanded
fields. Semantic field/layout lookup and NIR storage-size lowering use IDs;
record names remain printable metadata. Callable signature serialization uses a
stable canonical declaration key, not allocation-order IDs or import aliases.
The verifier rejects name-only aggregate references in storage, signatures and
executable types. Existing record copies still lower to ordinary address
computation and overlap-safe `CopyBytes`; aggregate scalar loads/stores remain
rejected. No variant construction or pattern operations are
introduced by this identity migration.

### Checked expression boundaries

SemIR owns typed result checks and handler selection. A SemIR `Prepared`
expression contains executable preparation and one typed value. NIR lowers
the preparation in the current block and evaluates the value only on the
continuing path. A return or invalid-tag fault supplies no join argument.
The ordinary typed places, copies, tag comparisons and branches preserve
active-payload validation. There is no executable handler name, source
operator, implicit error register or additional MIR call convention.
See [checked results](SEMANTIC_INVARIANTS.md#checked-results-and-local-error-handlers).

An `IF` or `CASE` statement needs a continuation only when an arm or an
unmatched path can reach it. If all paths return or fault, lowering ends
with those terminators. Creating an empty fallthrough block there would
violate the verifier's requirement that aggregate returns supply a complete
value. Selection expressions retain their typed value joins.

### Aggregate call boundaries

Scalar preparation homes carry `NirLocalPurpose::ArgumentCapture`; scalar CASE
payload bindings carry `PatternBinding`. SemIR marks these at their creation,
and NIR preserves the provenance by local ID. Both require ordinary scalar
integer, Boolean, data/code-pointer storage with executable initialization and
no load-time image.
Neither purpose grants a no-alias, freshness, single-assignment, or no-reentry
promise. In particular, classic routine-static homes remain observable across
unknown effects. Targets must prove value availability separately from store
and home deletion. Aggregate captures retain their existing contract.

SemIR owns by-value argument capture, left-to-right evaluation, result-buffer
lifetimes and variant validation. A `SemCall` carries ordered preparation and an
optional aggregate result place. Classic projects preparation as a compiler-only
`Prepared` expression, executed at the original expression evaluation point.
It is not source syntax and must remain visible to call/effect/helper visitors.
An Action! string literal supplies a static address directly, including
in calls that prepare other arguments. Evaluating that address has no
effects. Reading a string pointer from mutable storage still requires
the ordinary ordered capture.

Logical NIR represents whole-object arguments and returns as `NirValue::Aggregate`
with a typed place. `NirOp::Call.aggregate_result` names a complete caller-owned
object, separate from scalar `result`/TempId. The verifier requires exact nominal
types and extents, ordinary compiler-owned capture storage, complete arity, and
opaque unknown memory effects. Aggregates cannot inhabit scalar temps, loads,
stores, operators, conditions or block arguments. External/raw entry conventions
and program-entry aggregate signatures are rejected.

After logical NIR verification and optimization, the shared backend ABI expansion
converts these carriers to pointer operands before existing target ABI planning.
The first physical argument is the result destination when needed; each aggregate
argument is the address of its captured value. Callees copy incoming objects into
independent mutable homes, and returns copy into the incoming result destination.
Atari homes retain routine-static duration; native homes follow automatic frame
duration. Existing scalar signatures bypass this expansion unchanged.

Physical NIR is verified again. Signature IDs retain logical nominal identity;
they are not recomputed from the erased physical pointer signature. MIR consumes
only this verified physical view, with no SemIR lookup or source reconstruction.

### Internal signatures for known callbacks

Before aggregate ABI expansion, linked modern MIR6502 compilation may remove a
resolved callback parameter from a routine whose entries are all known direct
calls. Every caller must supply a complete argument list with the same typed
routine address at that position. The parameter must have no remaining storage
references after callback resolution and capture cleanup. Exposed entries,
variadic routines, foreign bodies and partial calls keep their interfaces.

NIR gives the shortened signature a fresh `TargetInternal` identity and updates
the declaration and every incoming call together. The original signature may
still describe other routines. Surviving parameters keep their storage IDs and
relative order. Removing a routine address operand leaves the instructions
that evaluate surrounding arguments in place. The verifier checks the rewritten
calls before ABI expansion. MIR still chooses all physical argument locations.

### Bounded aggregate storage proofs

`analyze_aggregate_regions` verifies its input and borrows an immutable program.
Its per-routine queries reuse storage identity, activation, CFG, dominance and
use/def facts. Exact ranges require ordinary non-aliased storage, checked byte
offsets and complete in-bounds extents. Direct fields, dominating SSA `AddrOf`
origins and constant indexed offsets are supported; mutable pointer cells,
unknown addresses, dynamic indexes and unresolved/absolute aliases are not
disjointness proofs. Union views compare byte ranges, not field names.

Address-use classification distinguishes bounded internal memory consumers from
stored/returned/observed addresses and unsupported flows. Storage analysis retains
`address_in_data` separately so initializer/relocation exposure cannot be mistaken
for an internal executable address. This does not weaken scalar promotion or
establish private invocation lifetime for routine-static Atari objects.

The same-block unchanged-range query examines operations in a half-open interval
and rejects overlapping/unknown writes, calls, machine/REAL/unsupported effects,
volatile boundaries and potentially faulting arithmetic. It does not prove
initialization, deadness, safe publication, nominal value substitutability or
permission to eliminate a copy. Recreate the analysis after any program rewrite.

The bounded aggregate-forwarding pass combines those queries with a complete
same-block snapshot-use check. One complete initializing copy must precede all
uses of a private capture; its backing and captured image must remain unchanged
through the last replaced read. Nominal definition IDs and complete extents must
match. Direct fields and bounded internal `AddrOf` consumers can read the source
instead; observable identity, ABI operands and cross-block uses retain storage.
This is read forwarding, not producer redirection or early publication.

Home elision separately removes unreferenced private captures, accounting for
executable places, aggregate call/return values, explicit effects, aliases,
foreign relocations, data-image exposure and opaque machine visibility. Existing
dead-temp cleanup handles unused address computations. Scalar eligibility,
executable NIR forms and the complete-capture ABI verifier are unchanged.
Cross-block lifetime/CASE reuse remains a later slice.

## Position In The Compiler

The intended pipeline is:

```text
Action source -> AST -> semantic model -> SemIR
              -> target-parameterized NIR
              -> MIR6502 | MIR65816 | MIR68K
              -> target emission and linking
```

NIR is the final Action!-aware normalized IR and the first optimizer-grade IR.
It should be low enough that expressions, storage, branches, calls, and effects
are explicit, but high enough that it does not commit to registers, addressing
modes, byte order, bank-register state, or final instruction forms.

## Core Responsibilities

NIR owns:

- routine, block, and terminator structure;
- stable IDs for MIR-relevant entities;
- typed temps and typed values;
- explicit loads and stores;
- explicit casts, unary ops, binary ops, compares, and branches;
- destination-passing operations for address-only native `REAL` values;
- explicit address-of and address-shaped storage facts;
- the resolved target data-layout contract used by all storage facts;
- static data references;
- call signatures and conservative effects;
- machine-block barriers and payloads when available;
- verifier guarantees strong enough for optimization.

NIR must not own:

- source parsing;
- source-level name resolution;
- source-level type checking;
- Action! lvalue legality decisions;
- target register allocation;
- target addressing-mode selection;
- final instruction emission;
- source syntax as executable semantics.

## Non-Goals

Verifier-clean NIR is not:

- printed or source-summary text;
- AST-shaped syntax;
- a collection of expression summary strings;
- a target instruction stream;
- a final storage allocator;
- an SSA-only IR.

NIR may later gain an SSA view or analysis layer, but the recommended base form
is explicit basic blocks with single-definition temps and verified use-def facts.

## Target Parameterization

Target-independent does not mean target-free. Every verifier-clean
`NirProgram` is produced under one explicit, resolved data-layout contract.
The operation, CFG, storage, type, and effect vocabulary is shared by all
targets; widths, alignments, address spaces, and aggregate offsets are facts in
that contract or in the program facts derived from it.

The compiler boundary separates five concerns:

| Concern | Owns | Does not belong in NIR operations |
| --- | --- | --- |
| CPU | instruction set and architectural state | A/X/Y, D/A registers, flags, 65816 M/X or bank state |
| Platform | memory map, external symbols, hardware regions | Atari OS addresses as generic language meaning |
| Data layout | endian, address width, pointer classes, alignment and aggregate policy | instruction selection for aligned or unaligned access |
| Runtime ABI | externally visible signatures and target bindings | physical argument registers, stack slots, helper sequences |
| Output format | sections, relocatable objects, load files and entry records | XEX segments, 65816 bank records, 68k executable headers |

NIR stores a complete stable layout value or layout ID plus all resolved facts
needed by a backend. A backend must not consult SemIR to recompute field
offsets, element strides, storage extents, pointer classes, signatures, or
effects.

### Linked scalar constants

For modern Atari MIR6502 with an explicit entry-reachable link plan,
the compiler and inspection CLI share a [linked preparation step](../src/compiler/linked.rs).
Lowering records a compilation-local mapping from final routine IDs to
source symbol IDs, distinguishing the synthetic entry. Raw NIR, the
standalone optimization API, retain-all links and other backends keep
their existing contracts.

After ordinary optimization, [bounded analysis](NIR_INTERPROCEDURAL_CONSTANTS_DESIGN.md)
may substitute a typed integer at loads of an unexposed global. Every
reached load must see the same value established by a store on every
path. Independent entries begin without a known value. A returning
opaque call or unresolved write loses the fact. The driver supplies the
Atari storage guarantee for ordinary pointers. Pointee operations and
stores remain ordered.

The linker can withdraw a direct call dependency only after cleanup
removes its last site. It preserves independent entries, data and other
retention reasons. Surviving routine IDs can be sparse. The driver
returns the verified program and corresponding selection together or
keeps both originals if the evidence is incomplete. Verifier failures
remain errors. Optimized inspection, tracing and emission consume the
same result.

### Verified backend handoff

`backend::VerifiedNir` is the only unchecked-to-backend transition. Its
constructor runs the complete NIR verifier and exposes three read-only inputs:
the verifier-clean program, its resolved `TargetLayout`, and its selected
`NirRuntimeBinding` table. The common `NirBackend` interface rejects a target
that the selected backend does not advertise before target lowering begins.

MIR6502, MIR65816, and MIR68K implement separate entry points behind this
boundary. They may share analyses whose inputs and outputs remain entirely in
NIR vocabulary, but they must not share register models, instruction forms,
physical calling conventions, object formats, linker policy, or listing
syntax. Compatibility wrappers may accept an unchecked `NirProgram`, but must
construct a `VerifiedNir` token before invoking target lowering.

MIR65816 retains a contract canary; MIR68K also emits executable native images.
They independently lower scalar arithmetic, address forms, aggregate
copies, branches, calls, returns, and typed relocations. MIR65816 records the
native three-byte and small-model two-byte pointer policies on a 24-bit
architecture. MIR68K projects integer data as big-endian, retains four-byte
data and code pointers, and selects bytewise access for a 16-bit value unless
its base alignment, displacement and index stride prove a legal 68000 access.

The [MIR65816 lowering contract](MIR65816_LOWERING_CONTRACT.md) retains integer
signedness, stable data and array-backing identities, allocation/alias facts,
initialization extents, alignment and explicit relocation byte selection.
Preserving these facts is separate from executable 65816 qualification.

The read-only NIR alignment analysis borrows verified NIR and derives guaranteed
even values from layouts, addresses, scalar computation, private cell stores
and SSA edge arguments. Its fixed point distinguishes unreachable paths from
reachable unknown values, and meets all incoming edges, including parallel
edges. Calls cannot invalidate captured SSA values; tracking a cell requires
the existing storage/effect proof that writes cannot reach it indirectly.
Descriptor pointer slots are identified by structured array/storage facts and
have the target pointer width, independently of the size word and backing.
Their contents start unknown at entry. Exact full-pointer runtime stores can
establish alignment; partial/overlapping writes invalidate it. Exact disjoint
regions and unescaped invocation-private storage can preserve a fact across
other writes; unknown alias cases lose precision. Automatic initialization is
an explicit entry store from the actual backing address, not an entry promise.
Loads capture the fact valid at their operation; later rebinding cannot change
that SSA value or retroactively prove an earlier load. Unknown initial values
never gain alignment from the layout or initializer of their containing cell.
Volatile consumers use the pre-descriptor analysis so these stronger facts do
not widen observable accesses. Facts must be recomputed after rewrites.
Opaque result receipts may cross into MIR as proof metadata, bound to their
routine/block/value association. NIR derives the guarantee; MIR68K decides
whether it permits a native memory instruction.

Unsigned numeric ranges are also read-only derived analysis tables over verified
NIR, not executable assumptions or allocator annotations. BYTE/CARD and 16-bit
pointer values use widened endpoint arithmetic, conservative joins and explicit
CFG edge refinements. A guard such as `n <= E-c` certifies a non-wrapping sum only
for those captured values after the subtraction's own bounds are established.
Re-executed definitions invalidate their prior certificates; loop backedges do
not supply entry facts. Unsupported widths, signed variables, lost storage
identity and possible memory interference yield unknown.

Range queries identify an exact routine/block/operation/value point. Temp type,
unique definition, availability and dominance must match; tables borrow their
immutable input program and require recomputation after rewrites. The initial
limits are 512 blocks, 4,096 operations and 4,096 transfer evaluations per
routine. Exhaustion discards the routine result, including partially converged
facts. Unreachable paths remain distinct from reachable unknown values.
Explicit sink CFGs and acyclic verified direct dependencies may prove lack of
normal return; names, recursive assumptions and opaque machine control flow
cannot do so. This analysis changes no executable NIR or printed snapshot.

Normal-return summaries join every executable return, carry no freshness or
allocation-extent promise, and never specialize a generic entry from one
caller's arguments. Call dependencies are acyclic and bounded to height sixteen,
including previously cached dependencies. External/retargetable interfaces,
opaque bodies, unresolved calls, recursion and exceeded limits do not establish
a numeric return summary. Opaque code cannot be hidden by a later apparent
source failure edge, since it may itself return early.

Complete ordinary-cell values can flow through verified normal-return write
summaries. Local/parameter IDs are scoped by routine; global IDs remain program
identities. Partial, indirect, volatile, machine, unknown-call and possible
reentry effects invalidate unproved cell values. Failure-only writes are
excluded solely from the resumed caller's proof when non-returning control
flow is independently established; their executable stores and calls remain.
Storage receipts identify the exact routine/block/point/storage and width.
Global initializers or a census of assignments do not establish entry ranges.
Operation-point storage queries replay the exact block prefix: a receipt for a
captured temp never substitutes for the current value of a subsequently
overwritten pointer cell. MIR projects complete current storage words alongside
call argument words, then independently checks physical writes at final layout.

Scalar promotion uses one shared legality analysis and SSA rewrite engine.
The default `Conservative` profitability policy retains existing hot-byte,
word-induction and bounded-relay selection. Explicit `NativeLoops` policy also
selects repeatedly loaded private automatic integer/pointer locals in natural
loops, provided their addresses and effects permit promotion. It does not
assign physical registers or change the ABI. Native pointer cells with verified
three- or four-byte widths are supported scalar storage, rather than rejected
as if every pointer occupied a 6502 word. All policies retain volatile, aliased,
address-required and potentially uninitialized storage constraints. The native 65816 driver
selects `Native65816`, which additionally admits exact three-byte private pointer
locals and immutable pointer parameters in a single block of at most 64 ordinary
load/store operations ending in a procedure return. Parameter values are captured
once by the existing entry-seed machinery. Indirect memory operations retain their
order and effects; this does not forward pointee loads. Existing home elision
removes unused local storage. Other targets receive only `NativeLoops` behavior
when this policy is requested; physical placement remains a MIR responsibility.

When promotion removes a load, the replacement must reach every use,
including the source and destination of `CopyBytes`. Both places can
contain a captured pointer or index under field projections. Rewrite
those values without reevaluating either address or changing the copy's
position, extent or volatility. The verifier checks definition and dominance
for both operands.

Action! scalar meaning remains fixed: `BYTE` and `CHAR` are 8-bit, `CARD` and
`INT` are 16-bit, and `LONGINT` and `LONGCARD` are 32-bit. `ADDRESS` and `SIZE` are
distinct unsigned integer roles whose widths come from the selected target
layout. Native indexed places require a typed address base, including absolute
arrays declared at a 16-bit source address. NIR lowering supplies an
`AddressConst` with the target data-pointer width; the verifier rejects integer
bases before MIR lowering. Dynamic indexing can therefore carry into the next
bank without reconstructing a pointer type in the backend.

Pointer and callable widths are selected by their address spaces and
are not aliases for `CARD` on native 65816 or 68k targets. The classic Atari
ABI may retain the historical 16-bit pointer/`CARD` interoperability as an
explicit compatibility rule.

For a native data-pointer function, each explicit `Return` must carry a
pointer with the signature's kind and width. The verifier rejects a missing
value, an unconverted integer, a callable address or an incompatible pointer
even when the byte counts agree. Accepted raw `CARD` returns reach NIR as
typed `Null` or `AddressConst` values for literals, or as a conversion via
target-sized `ADDRESS` and `IntegerToPointer` for computed values.

Explicit named pointer conversions such as `Link POINTER(address)` and
`Module.Link POINTER(address)` parse as casts, including through generic type
applications. SemIR validates and resolves the destination type just as for a
fundamental pointer cast. The result enters NIR as an ordinary typed cast with
the target pointer width and resolved pointee identity, never as a call to a
type. A pointer cast takes exactly one operand; unknown destination types are
rejected before NIR.

Classic Atari records remain packed. A native ABI may use target-natural field
and tail alignment, but layout is resolved once before NIR optimization and is
never changed as an optimization. Packed records remain available for hardware
maps and external byte layouts; MIR68K must lower an unaligned word field to a
safe byte sequence when alignment is not proven.

Semantic layout facts now retain each record's final size, required alignment,
tail padding, stable field IDs, field offsets, and field alignments. Array facts
retain element size, element alignment, padded stride, optional element count,
and complete storage extent. NIR receives the resolved record sizes, field
offsets, copy extents, index strides, and target-sized descriptor extents; MIR
backends do not walk source record declarations. An initialized sized-array
descriptor occupies one data pointer plus the Action! two-byte size word, while
an unsized descriptor occupies one data pointer. Callable-address descriptors
use the selected code-pointer width.

Portable source observes layout through the canonical compile-time intrinsics
`SYS.SIZEOF`, `SYS.ELEMENTS`, `SYS.ALIGNOF`, and `SYS.OFFSETOF`. Their
unqualified compatibility-prelude aliases are ordinary shadowable names. The
queries fold during semantic/layout lowering, so executable NIR receives their
role-preserving `SIZE` constant results and resolved layout facts rather than
source-level intrinsic operations. Semantic array lengths, record sizes, field
offsets, alignments, and strides remain at least 32-bit until they cross into
checked `ByteSize` and `ByteOffset` NIR facts; no `CARD`-sized host field limits
native objects to 64 KiB.

## Routine Activation And Automatic Storage

The target ABI selects a routine activation model independently from physical
register and stack placement. The classic Atari ABI retains one fixed
parameter/local storage block per routine. A native ABI uses reentrant
activations: parameters and ordinary locals denote a distinct dynamic object
for every invocation, including recursive and concurrently re-entered calls.

SemIR owns the source meaning of declarations, aliases, initialization, and
storage duration. Verifier-clean NIR now carries:

- a structured routine identity, signature, call-convention identity, and
  activation model;
- automatic versus routine-static duration for every storage-bearing local;
- final target-selected size and alignment for every local cell, descriptor,
  parameter, and aggregate backing object.

Storage analysis interprets an automatic `LocalId` or `ParamId` in the owning
routine's current invocation, while classic storage identities remain
routine-wide. Alias facts retain their target identity and its duration.
Address-taking, aggregate copies, volatile operations, foreign-code metadata,
and opaque escape barriers keep affected automatic objects addressable. The
lowerer represents native initialization as ordinary operations at the start
of the entry block: scalar and pointer stores, immutable-template `CopyBytes`,
and descriptor stores. Descriptor-backed arrays have a distinct hidden
automatic backing `LocalId`; their descriptor receives that invocation's
backing address on every entry. Uninitialized automatic objects carry neither
a load-time image nor implicit zeroing.

SemIR records an explicit `OWN` declaration. Its NIR local carries
`NirLocalPurpose::Own`. An ordinary object declared this way has
`RoutineStatic` duration on every target. On reentrant targets its scoped
`LocalId` aliases private program data, which holds the initializer and any
array backing. A load-time image cannot point into an automatic activation.

`NirStorageFacts::may_read_previous_call_value` describes an observable
dependency independently of the declaration. A reachable read before a
definite write can observe the incoming value of a routine-static local.
An invocation-local object has a fresh identity on each call. Address exposure,
partial accesses and aliases can leave the answer unknown. Code that reuses
storage must preserve the value in that case. On classic Atari this protects
unmarked legacy locals. MIR6502 also checks liveness of individual bytes when
choosing between shared ZP, dedicated ZP and inline storage.

For native ABIs, indexing or decaying an initialized descriptor-backed array loads its element pointer
explicitly. Native automatic arrays already resolve to their distinct backing
`LocalId`, so those accesses form a backing address directly. Named record
pointer fields, like nested pointer fields, capture the pointer in a typed load
and use a `Deref` place before `Field`. The verifier rejects native pointer-typed field
bases that would require a backend to invent the dereference. `AddrOf` still
forms a storage address; descriptor cells are not silently element storage.
The Atari ABI retains its existing named-cell addressing projection; migrating
that shape requires preserving MIR6502's established addressing optimizations.

Optimization uses the same identity domain. An automatic scalar is proven
private to its current invocation only while no address-forming operation
requires its storage. Unknown and recursive calls cannot name that private
dynamic instance, so its value may remain promoted or forwarded across the
call; a recursive callee's equal lexical `LocalId` denotes a different object.
Routine-static homes keep the shared-cell call barrier. Until a path assigns
a promoted local, calls observe and update its existing memory cell directly.
When that path joins one with a promoted assignment, a live block parameter
takes the memory value after the last call on the incoming path. A pending
promoted value is written back before an observer, including a possible
arithmetic fault. Address-taking, aliases, volatile or aggregate access, explicit
effect regions, and foreign visibility conservatively retain an addressable home.
Every storage pass re-verifies NIR, including activation/duration consistency,
after rewriting.

NIR does not assign a stack offset. MIR68K and MIR65816 independently select
register homes, frame objects, stack or software-frame layouts, prologues,
epilogues, and physical call sequences. MIR6502 continues to map classic
routine storage to its established fixed locations. An automatic object must
never acquire a load-time relocation or be silently promoted to static storage
because its address escapes.

The executable NIR now carries structured routine IDs, callable signatures,
call-convention identities, entry classifications, activation models, storage
durations, and final object layouts. It describes automatic storage without
choosing stack offsets or registers. The verifier rejects load-time
relocations to automatic storage as well as malformed alias duration, target,
cycle, and ownership facts. The complete sliced migration is specified in
[`NATIVE_ROUTINE_ABI_AND_AUTOMATIC_STORAGE_IMPLEMENTATION_PLAN.md`](NATIVE_ROUTINE_ABI_AND_AUTOMATIC_STORAGE_IMPLEMENTATION_PLAN.md).

The detailed migration order is recorded in
[`NIR_TARGET_INDEPENDENCE_IMPLEMENTATION_PLAN.md`](NIR_TARGET_INDEPENDENCE_IMPLEMENTATION_PLAN.md).
The byte-exact Atari guardrail is recorded in
[`NIR_ATARI_BASELINES.md`](NIR_ATARI_BASELINES.md).

## Top-Level Shape

The initial executable contract is implemented by `src/target.rs` and the
`target_layout` fields on `SemProgram` and `NirProgram`. `TargetId` selects one
of four complete registered layouts; verifier-clean NIR rejects a layout whose
contents do not match its ID. The Atari layout remains the default and is
omitted from normal IR printing to keep established fixtures stable. Candidate
target layouts are printed explicitly during NIR inspection.

Recommended Rust-like target shape:

```rust
pub struct NirProgram {
    pub target_layout: NirTargetLayout,
    pub globals: Vec<NirGlobal>,
    pub statics: Vec<NirStaticData>,
    pub routines: Vec<NirRoutine>,
    pub signatures: Vec<NirSignature>,
    pub machine_blocks: Vec<NirMachineBlock>,
}

pub struct NirRoutine {
    pub id: RoutineId,
    pub name: String,
    pub signature: NirCallableSignature,
    pub convention: NirCallConvention,
    pub activation: NirActivationModel,
    pub entry: NirRoutineEntry,
    pub params: Vec<NirParam>,
    pub locals: Vec<NirLocal>,
    pub temps: Vec<NirTemp>,
    pub blocks: Vec<NirBlock>,
    pub effects: NirRoutineEffects,
    pub notes: Vec<NirRoutineNote>,
}

pub struct NirParam {
    pub id: ParamId,
    pub duration: NirStorageDuration,
    pub layout: NirObjectLayout,
    // display name, storage class, and value type omitted
}

pub struct NirLocal {
    pub id: LocalId,
    pub duration: NirStorageDuration,
    pub layout: NirObjectLayout,
    // display metadata, type, backing, and initializer omitted
}

pub struct NirBlock {
    pub id: BlockId,
    pub label: String,
    pub params: Vec<NirBlockParam>,
    pub ops: Vec<NirOp>,
    pub terminator: NirTerminator,
}

pub struct NirBlockParam {
    pub dest: TempId,
    pub ty: NirType,
}
```

The current implementation still contains Atari runtime-symbol and 6502
machine-payload forms. Data images are endian-neutral: typed integers and
addresses remain logical fragments until a backend projects them. NIR no
longer uses Action! `CARD`/raw `u16` fields for storage extents, byte offsets,
or absolute addresses. The remaining target-specific forms are migration
inputs, not the portable contract.
Verifier tightening must remove each old form once its replacement lands so a
backend cannot silently recover the old assumption.

Display names such as routine names, block labels, local names, and global names
are metadata for printing and diagnostics. Stable IDs are the executable
identity.

`NirRoutine.locals` contains storage-bearing parameters and declarations only.
Source-local `TYPE` and `RECORD` declarations are consumed into semantic type,
layout, field-offset, and record-size facts; they do not acquire `LocalId`
values or MIR6502 frame slots. Lexical shadowing may produce duplicate local
display names in one routine, but each stored declaration has a distinct
`LocalId`, and target labels derive uniqueness from that ID rather than from
the display name.

Routine-entry facts that affect calling convention are structured metadata, not
printer strings. In particular, a source `=*` entry carries a structured
current-location entry kind so MIR6502 can preserve the public Action ABI
boundary without parsing a displayed note.

Every external routine entry also carries `external_symbol: RuntimeSymbolId`,
derived during semantic-to-NIR lowering from its resolved interface identity.
Ordinary routine entries cannot carry this field. The verifier rejects missing
external IDs and duplicate/colliding IDs. Platform binding uses this ID plus the
verified signature; changing the routine's display name cannot change its
implementation. Direct/indirect call sites still use the existing routine and
signature IDs. This adds no executable operation or target register detail.

The structured `NirRoutineEntry.program` fact records Action!'s source rule
that the last code-emitting `PROC` is the program entry. `Main` has no special
entry-point meaning, a trailing function cannot replace the entry, and runtime
routines linked after the application must not inherit or override this fact.
MIR6502 uses it when emitting Atari `RUNAD`; any corresponding note is debug
metadata only.

Source `ORG` is root-program placement metadata owned by SemIR. SemIR resolves
its constant expression to a numeric address, after which compiler orchestration
selects the effective origin using command-line override precedence. `ORG` does
not become a `SemItem`, executable NIR operation, or target instruction; NIR and
MIR6502 receive the already selected materialization origin.

Sized-array backing expressions follow the same ownership rule. Semantic
analysis resolves literal and qualified-`CONST` arithmetic to the structured
`SemDeclarationStorage::Array.fixed_address` fact, rejecting runtime-dependent
or out-of-range expressions. NIR projects that exact address to
`NirGlobalBacking::Absolute` and `NirArrayFact::address_initializer`; it does
not re-evaluate source syntax or ask MIR6502 to resolve a SemIR name. The source
expression remains only as readable initializer metadata. Verifier-clean NIR
therefore guarantees that executable fixed-array consumers use the resolved
storage identity and an address-space-qualified target address.

When that procedure also has a current-location (`=*`) entry, MIR6502 retains a
combined program-entry/observable-ABI classification; choosing it for `RUNAD`
must not enable private-entry parameter-home optimizations.

## Stable IDs

NIR should use stable ID newtypes for every entity that MIR6502 or optimizer
passes need to reference:

```rust
pub struct RoutineId(pub u32);
pub struct BlockId(pub u32);
pub struct TempId(pub u32);
pub struct ParamId(pub u32);
pub struct LocalId(pub u32);
pub struct GlobalId(pub u32);
pub struct StaticId(pub u32);
pub struct SignatureId(pub u32);
pub struct RuntimeSymbolId(pub u32);
pub struct MachineBlockId(pub u32);
pub struct BuiltinId(pub u32);
```

String names should not be executable identity in verifier-clean NIR. A printer
may map IDs back to labels and names for readability.

Routine addresses are carried as `NirValue::RoutineAddr` with a stable routine
ID. They are not encoded as `AddrOf` on a name-bearing or synthetic global
place. MIR6502 maps that value directly to its routine-address form.

## Types

NIR types should preserve the machine-relevant semantic facts from SemIR:

```rust
pub enum NirType {
    Void,
    Bool,
    U8,
    I8,
    U16,
    I16,
    Real,
    Pointer {
        pointee: Option<Box<NirType>>,
        address_space: AddressSpaceId,
    },
    Record {
        record: RecordId,
        size: ByteSize,
    },
    Callable {
        signature: SignatureId,
        convention: NirCallConvention,
        address_space: AddressSpaceId,
    },
}
```

Required type facts:

- width in bytes;
- signedness for arithmetic and comparisons;
- pointer-ness and pointee facts where known;
- record identity and size;
- callable signature for routine values and indirect calls.

Recommended width rules:

```text
Void      -> 0 bytes
Bool      -> 1 byte
U8/I8     -> 1 byte
U16/I16   -> 2 bytes
Pointer   -> selected data-pointer width
Callable  -> selected code-pointer width
Real      -> 6 bytes, address-only
Record    -> known record size
```

Signedness should be derived from `NirType`, not from opcode names or display
strings. For Action!, `INT` should lower to `I16`; `CARD`, pointers, and raw
addresses should lower to unsigned word-like behavior unless a specific operation
requires otherwise.

## Values

Value operands are already-materialized values. They are not places.

```rust
pub enum NirValue {
    ConstU8(u8),
    ConstU16(u16),
    Null { ty: NirType },
    AddressConst { address: AddressValue, ty: NirType },
    StaticAddr(StaticId),
    RoutineAddr(RoutineId),
    Temp(TempId),
    Param(ParamId),
    GlobalAddr(GlobalId),
}
```

Rules:

- Constants are numeric and width-shaped; source literal text is metadata only.
- Source `NULL` is resolved by SemIR using a checked pointer context. SemIR
  represents it as the existing typed cast of zero; static pointer initializer
  leaves use the existing zero initializer. NIR receives concrete pointer
  types and ordinary zero values, never an unresolved `NULL` name or an
  untyped universal pointer. Backends do not infer its source-language meaning.
- SemIR retains an indexed array place's declared element type, including
  data, record and callable pointers. A decayed address type alone cannot
  reconstruct that type. Pointer-array reads and writes lower to typed scalar
  accesses; assigning `NULL` to a record-pointer element never selects
  whole-record `CopyBytes`. Ordinary pointer indexing uses the pointee type.
- `Temp` values get their type from the routine temp table.
- `Param` values get their type from the routine parameter table.
- `StaticAddr`, `RoutineAddr`, and `GlobalAddr` are address-valued and carry or
  resolve to the selected pointer/callable type.
- Values must never be raw expression strings.
- Native `REAL` is not a `NirValue`: a six-byte value remains in a typed place
  or immutable typed static throughout NIR.

## Places

Places describe storage that can be loaded from, stored to, or addressed.

```rust
pub struct NirPlace {
    pub kind: NirPlaceKind,
    pub ty: NirType,
}

pub enum NirPlaceKind {
    Param(ParamId),
    Local(LocalId),
    Global(GlobalId),
    Static(StaticId),
    Absolute(AddressValue),
    Deref {
        addr: NirValue,
    },
    Field {
        base: Box<NirPlace>,
        offset: ByteOffset,
    },
    Index {
        base_addr: NirValue,
        index: NirValue,
        elem_size: ByteSize,
    },
}
```

Rules:

- `Symbol(String)` is not allowed as executable storage identity.
- Field access stores byte offsets, not field names.
- Index access stores semantic element size, not source syntax.
- A scalar store to a named inline byte array requires an element place.
  The verifier rejects direct stores to the array base. Array pointer cells
  and mutable descriptors retain their own storage identities. SemIR's
  `mutable_descriptor` requires a target-width base pointer in NIR even when
  the initial backing address is known. Indexing reads the current pointer.
- Dereference and index forms use values, not legacy operands.
- Source syntax may be kept only as metadata for diagnostics or source maps.

Embedded fixed-length record arrays reuse `Field`, `AddrOf` and `Index`; they
do not introduce an array-valued scalar or a field descriptor cell. SemIR owns
the field's bound, full storage extent and element type. On entry to NIR
lowering, the complete field extent must agree with bound times element stride
and fit the enclosing record. The normalized field place denotes its first
element, with the complete element type and width. Decay takes this place's
address; it never loads a pointer from the first bytes of the array.

The enclosing record storage and `CopyBytes` retain the full record extent.
An indexed embedded array is ordinary address computation using the captured
base address, the field's byte offset and the complete element stride. Base
addresses are evaluated before effectful indexes and assignment right operands;
volatile accesses retain their conservative effects. MIR needs no source array
name, field name or SemIR lookup to consume the normalized result.

The verifier recursively validates field bases, field/index element type
consistency, nonzero strides covering the full element width, and normalized
field extents within complete enclosing record places. This is structural
validation, not runtime bounds checking: NIR does not retain source array
bounds across pointer temporaries. The SemIR-to-NIR boundary rejects bare
inline-array scalar loads/stores and whole-array copies before normalization.

Fixed multidimensional places also reduce to one `Index`. SemIR retains the
checked shape and ordered coordinates; its shared normalization constructs the
row-major expression for NIR and the classic projection. NIR captures the base,
then evaluates each coordinate once and converts it to the target ADDRESS
integer width before generated multiplication/addition. No executable shape or
source-coordinate syntax reaches a MIR backend. Ordinary source coordinate
expressions keep their own arithmetic types before the conversion.

Source SIZE multiplication keeps the unsigned target-sized SIZE domain through
NIR and emission. It must not narrow to the classic signed INT product; both
raw and optimized native code support the 24-bit product. Ordinary narrow
integer multiplication retains its cartridge-compatible INT rule.

Generated ADDRESS multiplication is distinct from Action's ordinary INT
multiplication rule: its result and both inputs must have the same target-sized
unsigned ADDRESS domain. The verifier rejects narrow inputs, noninteger indexes,
invalid flattened array counts/strides, overflowing extents, and direct backing
storage smaller than its declared extent. These facts describe declared storage;
they prove no bounds for dynamic indexes or a rebound descriptor. Native literal
lowering applies the target type before masking, preserving large SIZE/ADDRESS
constants. Runtime descriptor size words remain separate from canonical counts.

Named multidimensional arrays use the existing mutable descriptor form on every
target, including BYTE and uninitialized arrays. `Load` captures the current
base before index computation; native automatic descriptors retain their own
storage identity and point to invocation-local backing. Inline fields remain
inline. Static array address relocations name initial element backing, whereas
executable descriptor loads/stores access the base cell. Neither descriptor size
words nor initial backing locations constrain a subsequently rebound base.

## Operations

Recommended core operation set:

```rust
pub enum NirOp {
    Load {
        dest: TempId,
        place: NirPlace,
    },
    VolatileLoad {
        dest: TempId,
        place: NirPlace,
    },
    Store {
        place: NirPlace,
        src: NirValue,
    },
    VolatileStore {
        place: NirPlace,
        src: NirValue,
    },
    CopyBytes {
        destination: NirPlace,
        source: NirPlace,
        size: ByteSize,
        destination_volatile: bool,
        source_volatile: bool,
    },
    AddrOf {
        pointee_volatile: bool,
        dest: TempId,
        place: NirPlace,
    },
    Cast {
        dest: TempId,
        src: NirValue,
        from: NirType,
        to: NirType,
        kind: Integer | Pointer | IntegerToPointer | PointerToInteger,
    },
    PointerOffset {
        dest: TempId,
        base: NirValue,
        offset: NirValue,
        subtract: bool,
        ty: NirType,
    },
    Unary {
        dest: TempId,
        op: NirUnaryOp,
        src: NirValue,
        ty: NirType,
    },
    Binary {
        dest: TempId,
        op: NirBinaryOp,
        left: NirValue,
        right: NirValue,
        ty: NirType,
    },
    Compare {
        dest: TempId,
        op: NirCompareOp,
        left: NirValue,
        right: NirValue,
        operand_ty: NirType,
    },
    Call {
        callee: NirCallee,
        args: Vec<NirValue>,
        result: Option<TempId>,
        signature: SignatureId,
        effects: NirEffects,
    },
    MachineBlock {
        id: MachineBlockId,
    },
    Real(NirRealOp),
}
```

`PointerOffset.offset` must be an integer constant or integer-typed temporary,
never an address/pointer value. Native targets accept up to four-byte integer
displacements; classic Atari retains the two-byte limit. The integer type carries
signedness so each MIR can extend/truncate the displacement to its pointer width.

SemIR decides whether a source lvalue is volatile. NIR records that decision
on the executable access, after names and aliases have been resolved, so MIR
does not need to recover language meaning from SemIR. A volatile load or store
executes exactly once and is a conservative memory-ordering barrier. It may
use the same target instruction as an ordinary access; the distinction limits
legal transformations rather than prescribing an opcode.

`AddrOf.pointee_volatile` records the qualifier of the addressed storage,
including inherited aliases and array decay. Forming the address remains
pure. Preserve the fact when comparing expressions or forwarding addresses.
A qualified address cannot collapse to an unqualified literal. A parameter
cell cannot itself be volatile. A volatile load of a numeric address
preserves the load barrier and gives no qualifier to the referenced bytes.

Whole-record assignment lowers to `CopyBytes`, not to a scalar load/store or a
source-shaped field walk. Both operands are typed addressable record places and
their known storage widths must equal the non-zero copy extent. The operation
copies the source value as it existed before any destination byte is written,
so overlapping and self copies are well-defined. Its two volatile flags retain
the independently resolved source-read and destination-write facts. Ordinary
`Load`, `VolatileLoad`, `Store`, and `VolatileStore` reject record types; this
keeps aggregates out of the byte/word scalar lane and gives MIR6502 one explicit
aggregate-copy contract to lower.

Native entry initialization also uses `CopyBytes` to copy an immutable static
template into an automatic array, record, or descriptor-backing byte range. In
that form the verifier proves the non-zero extent against the referenced
storage object's final layout and the static template extent; it does not infer
an aggregate size from an element type. Address fragments targeting automatic
storage are removed from the template and materialized afterward with
`AddrOf` and typed stores, so load-time data never captures another
invocation's address.

Recommended operator sets:

```rust
pub enum NirUnaryOp {
    Plus,
    Neg,
    BitNot,
    LogicalNot,
}

pub enum NirBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Lsh,
    Rsh,
    And,
    Or,
    Xor,
}

pub enum NirCompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}
```

Rules:

- `Load.dest`, arithmetic destinations, compare destinations, call results, and
  cast destinations define temps.
- The temp table is the type authority for temp IDs.
- `Compare` result type is always `Bool`; signedness comes from `operand_ty`.
- Ordinary `Compare` operands have one common scalar machine type. SemIR
  promotes both source operands before NIR lowering. An operator retains its
  own semantic result type, and any assignment or comparison conversion is an
  explicit outer `Cast`; the NIR verifier checks operand width and signedness
  against `operand_ty`.
- Integer `Mul` always has an `I16` result, and integer `Neg` always has an
  `I16` result. Byte operands are explicitly extended before negation. The
  verifier rejects the former byte-result shapes so MIR6502 never has to
  reconstruct the cartridge typing rule.
- Constant `U8` addition and subtraction remain `U8` only when their 16-bit
  result fits in one byte. Overflow and subtraction underflow produce `I16`;
  an explicit cast back to `U8` records intentional truncation. Dynamic byte
  addition and subtraction remain byte operations. When constant propagation
  exposes overflow in a verified byte operation, the rewrite records the
  truncation as an `I16` to `U8` cast before the next verifier boundary.
  A later word conversion sees the wrapped byte.
- Expensive operations such as word multiply/divide may remain semantic NIR ops
  and lower to runtime helpers in MIR6502.
- NIR should not encode final 6502 addressing modes.

### Address-based native REAL

Native `REAL` does not use ordinary `Load`, `Store`, `Unary`, `Binary`, `Cast`,
or six-byte temps. Its executable shape is explicitly destination-passing:

```rust
pub enum NirRealOp {
    Copy {
        destination: NirPlace,
        source: NirRealSource,
    },
    Unary {
        operation: NirUnaryOp,
        destination: NirPlace,
        operand: NirRealSource,
    },
    Binary {
        operation: NirBinaryOp,
        destination: NirPlace,
        left: NirRealSource,
        right: NirRealSource,
    },
    Compare {
        predicate: NirCompareOp,
        result: TempId,
        result_type: NirType,
        left: NirRealSource,
        right: NirRealSource,
    },
    IntegerToReal {
        destination: NirPlace,
        source: NirValue,
        source_type: NirType,
    },
    RealToInteger {
        result: TempId,
        result_type: NirType,
        source: NirPlace,
    },
}

pub enum NirRealSource {
    Place(NirPlace),
    Static {
        id: StaticId,
        name: String, // display metadata only
    },
}
```

Compiler-created six-byte evaluation locals carry
`NirLocalPurpose::RealTemporary`. Ordinary addressable locals carry
`NirLocalPurpose::Storage`. This structured purpose is the only fact target
lowering may use to distinguish private REAL staging storage; printable names
and declaration-kind strings never affect executable lowering.

The lowerer materializes mutable or computed expression children left-to-right
into compiler-owned six-byte locals. Literal operands flow directly into unary,
binary, and comparison operations as immutable six-byte `rodata` sources, so
they do not require an otherwise redundant six-byte staging local and copy.
Statics are identified by stable IDs and deduplicated by canonical Atari packed
decimal bytes. The static name is diagnostic/printer metadata, not executable
identity.

The verifier guarantees:

- every real place operand and destination is typed six-byte `Real` storage;
- every real static operand names immutable six-byte `rodata`;
- every `RealTemporary` local is ordinary, uninitialized, scalar six-byte
  `Real` storage;
- routine temps and block parameters never carry `Real`;
- scalar operations, scalar calls, and scalar returns never carry `Real`;
- real comparisons alone define an ordinary canonical Boolean temp;
- integer-to-real conversion sources are ordinary typed 8- or 16-bit integers.
- real-to-integer conversion results are ordinary typed 8- or 16-bit integers;
  the six-byte source remains an address-based place.
- indexed REAL places carry a six-byte REAL element type and an element stride
  of six; REAL field places carry the same six-byte field type metadata.

Until a narrower proof exists, optimizers treat real operations as memory/call
ordering barriers. They may rewrite scalar temps used to address a real place,
but they do not fold, eliminate, reorder, or scalarize the real operation.
Selection of Atari FR0/FR1 workspaces and FPP entry points belongs exclusively
to MIR6502.

## Terminators

Every block has exactly one terminator.

```rust
pub enum NirTerminator {
    Goto(NirEdge),
    Branch {
        condition: NirValue,
        then_edge: NirEdge,
        else_edge: NirEdge,
    },
    Return(Option<NirValue>),
    Exit,
    Unreachable,
}

pub struct NirEdge {
    pub target: BlockId,
    pub args: Vec<NirValue>,
}
```

Rules:

- Branch targets are `BlockId`, not strings.
- Edge argument arity and types exactly match the target block parameters.
- Edge arguments are uses at the predecessor terminator; block parameters are
  definitions at target block entry.
- Every parameterized block has at least one predecessor contribution.
- Branch conditions must be `Bool` values, or a future explicitly documented test
  terminator must be added.
- Integer return values have the routine result width. Lowering converts
  constants with their signedness and inserts explicit casts for computed
  values before `Return`; the verifier rejects implicit return-width changes.
  Backends must not guess extension or truncation from their return ABI.
- There is no `Open` terminator in verifier-clean NIR.
- Fallthrough should either be made explicit as `Return(None)` where appropriate
  or represented by a documented terminator with clear MIR6502 behavior.

### MIR6502 merge handoff

Pre-materialization MIR6502 preserves the same typed merge contract with
`MirBlockParam` and typed `MirEdgeArg` values. This is a target representation,
not a request for NIR to choose registers or storage.

Before ordinary 6502 materialization, conditional edges that carry arguments
are split so their copies execute only on the selected edge. Each argument is
then lowered to its target parameter temp as a parallel copy. Copy cycles use a
fresh MIR temp, whose eventual register, zero-page, or spill placement remains
a MIR6502 decision. Post-materialization and pre-emission MIR contain neither
block parameters nor edge arguments.

## Conditions

Recommended initial condition model: value-producing bool temps.

Examples:

```text
%0:u8   = load skstat
%1:u8   = binary And %0, #$04
%2:bool = compare Ne %1, #0 operand_ty=u8
branch %2, bb_then, bb_else
```

Rules:

- Bitwise expressions in conditions are materialized and tested against zero.
- Comparison-only `AND` and `OR` trees lower recursively to explicit CFG
  blocks. Each right operand is emitted only in the predecessor selected by
  its left operand, preserving left-to-right evaluation and conditional calls.
- Numeric bitwise trees, including conditions such as `flags & mask`, remain
  value-producing operations and are tested against zero. They are not
  reinterpreted as logical control flow from operator spelling alone.
- `IF`, `WHILE`, and `DO`/`UNTIL` share this condition lowering contract.
- Negation lowers either to condition CFG inversion or to a bool-producing op.
- Constant conditions may be folded by a NIR optimization pass after verification.

A later MIR6502 pass may fuse compare/test/branch patterns to use processor
flags directly. NIR should prefer clarity and verifier simplicity.

## Calls

Recommended call shape:

```rust
pub enum NirCallee {
    User(RoutineId),
    Builtin(BuiltinId),
    Runtime {
        symbol: RuntimeSymbolId,
        name: String,
    },
    Indirect {
        target: NirValue,
        signature: SignatureId,
    },
}

pub struct NirSignature {
    pub id: SignatureId,
    pub params: Vec<NirType>,
    pub result: Option<NirType>,
    pub convention: NirCallConvention,
}
```

Rules:

- Indirect callees use typed values, not expression summary strings.
- Call argument count and types are verified against the signature.
- Call result temps are verified against the signature result type.
- Calling-convention class is structured and participates in signature
  identity and indirect-call verification; physical ABI placement belongs to
  the selected MIR backend.
- Runtime calls use a stable `RuntimeSymbolId`; the readable name is debug/link
  metadata and the selected runtime target comes from the verified program
  binding table.

Runtime declarations and classic helper overrides are program metadata:

```rust
pub struct NirRuntimeBinding {
    pub symbol: RuntimeSymbolId,
    pub name: String,
    pub target: Option<NirRuntimeTarget>,
}

pub enum NirRuntimeTarget {
    Absolute(AddressValue),
    Routine(RoutineId),
}
```

They must not appear as executable operations. An unbound target names a
service that the selected runtime or linker must resolve below NIR.

## Effects

Effects must be conservative enough to protect optimization around memory,
hardware, runtime calls, OS calls, and machine blocks.

```rust
pub struct NirEffects {
    pub memory_reads: NirMemoryEffect,
    pub memory_writes: NirMemoryEffect,
    pub may_call_external: bool,
    pub opaque: bool,
}

pub enum NirMemoryEffect {
    None,
    Regions(Vec<NirMemoryRegion>),
    Unknown,
    All,
}

```

Rules:

- NIR effects describe target-independent memory and ordering behavior only.
- Physical registers, condition flags, stack state, and ABI volatility are not
  represented in NIR. MIR derives those facts from the selected target and ABI.
- Unknown or opaque effects are full ordering barriers unless a later effect model
  proves a narrower behavior.
- Runtime and platform/environment calls should be conservative by default.
- The external-call flag does not name a particular operating system.
- Absolute memory and hardware-register interactions must not be optimized away
  unless facts prove it is safe.
- Machine blocks are opaque by default.

## Static Data

`DATA label = [...]` is a module-level mutable byte object. SemIR owns the
label identity and resolves literal items to bytes, integer widths, and symbolic
address targets with addends. NIR owns the resulting `NirStaticData` image and
stable static ID; references use `StaticAddr` and `Static` relocation targets.
Forward and cyclic static references are legal. Verification checks all target
IDs after collecting the complete declaration inventory. DATA emits no executable
operation, routine entry, descriptor, implicit terminator, or return instruction.
Its presence cannot introduce a machine block or an instruction-scanner input.

Literal integers occupy one byte through 255 and two through 65535; strings
carry a one-byte length, encoded bytes, and a trailing pointer back to the
length byte. Characters carry their encoded byte followed by `$9A`. This is the
existing Action! raw-block literal layout, not array-initializer string syntax.
Full symbolic addresses use the selected target's pointer width; integer
fragments use its endianness. Explicit `<`/`>` selectors retain target identity.
`*` denotes the current initializer position relative to its DATA object.
The literal initializer has its own AST/SemIR variant. The current generator
consumer is the array initializer. Labeled DATA still accepts literals only.
Labels require `@label` in value expressions and are not callable.
The classic backend projects resolved DATA onto initialized inline byte storage;
NIR backends consume its resolved image. Unrecognized or mixed executable raw blocks remain opaque.

[Compile-time generators](SEMANTIC_INVARIANTS.md#compile-time-generators)
expand before array layout. NIR receives the same `NirDataImage` and storage
facts as for a handwritten array, including symbolic fragments at their
expanded byte offsets. No generator invocation, local or yield reaches NIR.
The [lowered fixture](../fixtures/nir/compile_time_generators.nir) shows the
two self-address patches and a runtime element write.

For fixed arrays, `NirArrayGlobalFact.address_initializer` names element
zero. `owns_image` distinguishes a placed Atari image from a view of
existing memory. The [placed fixture](../fixtures/nir/placed_arrays.nir)
shows both at the same address. The owner has a `NirGlobalInit::Bytes`
image exactly as wide as its elements combined, with no trailing zero fill.
A direct owner has matching absolute backing. A descriptor-backed owner
has separate ordinary storage for the descriptor. The image still belongs
at the fixed address. Static references to the array identify its backing
by storage ID, including references from the image to itself.

Verification rejects missing or inconsistent images, element data on
views, invalid fragments, wrapping ranges, overlapping owners and placement
on other targets. The linker retains placed owners independently of code
references. MIR6502 uses the verified facts for layout. Emission checks
the final physical ranges and records fixed and movable relocation endpoints
separately. Read-only source access conveys no physical immutability.

Recommended static data shape:

```rust
pub struct NirStaticData {
    pub id: SymbolId,
    pub name: String,
    pub ty: NirType,
    pub image: NirDataImage,
    pub alignment: ByteSize,
    pub section: NirStaticSection,
    pub mutable: bool,
    pub display: String,
}

pub struct NirDataImage {
    // Explicit source bytes and zero placeholders only.
    pub bytes: Vec<u8>,
    pub fragments: Vec<NirDataFragment>,
}

pub enum NirDataFragment {
    Integer {
        offset: ByteOffset,
        width: ByteSize,
        value: u64,
    },
    Address {
        offset: ByteOffset,
        encoding: Pointer(AddressSpaceId, ByteSize)
                | TargetByte(TargetId, u8),
        target: Static(SymbolId)
              | Storage(NirStorageId)
              | Routine(RoutineId)
              | Absolute(AddressValue),
        addend: i64,
        span: SourceSpan,
    },
}
```

Rules:

- `image.bytes` contains authoritative explicit bytes and zero placeholders at
  logical-fragment positions. A backend serializes integer fragments with the
  selected endianness and lowers address fragments to its relocation model.
- Every initialized storage object has one exact declared extent. Its literal
  bytes plus explicit zero-fill equal that extent; a present initializer may
  never disappear into fallback zero storage.
- Aggregate layout is already resolved before NIR. Record and record-array
  images contain final byte offsets and widths, with no source initializer
  strings, field names, or SemIR lookup required by MIR6502.
- Address fragments use stable storage or routine identity and do not assign
  final addresses. Full pointer fragments carry their address space and
  target-selected width. Explicit address-byte selectors are target-tagged and
  rejected under a different target rather than masquerading as generic
  low/high relocations.
- A storage address fragment names the source-level object's data address. For an
  array this is its element backing, not an implementation descriptor cell.
- Load-time images may address routine-static or external storage, but may not
  contain a relocation to an invocation-relative automatic object. Native
  per-entry address construction belongs in executable initialization NIR.
- Fragment ranges must fit within the image and must not overlap.
- Fragment placeholder bytes must be zero, and total image extents must fit
  the NIR `ByteSize` storage model. Global, descriptor-backing, and local-backing image
  extents are verifier-checked against their storage descriptors.
- Image-end materialization is a generic link value in NIR. The Atari backend
  maps it to the historical program-end word; that load-file convention is not
  an NIR operation or relocation kind.
- `display` is for diagnostics and fixtures only.
- `StaticAddr(id)` must reference an existing static data entry.
- String representation policy should be documented at this boundary.

## Foreign Code And Machine Blocks

Executable foreign code has one target-tagged envelope:

```rust
pub struct NirForeignCode {
    pub target: TargetId,
    pub kind: LegacyMachineBlock | InlineAssembly | ReviewedInlineAssembly(review),
    pub payload: Structured(Vec<NirMachineItem>)
               | Bytes { bytes: Vec<u8>, relocations: Vec<NirForeignRelocation> },
    pub source: String,
    pub span: SourceSpan,
}

pub struct NirForeignRelocation {
    pub offset: ByteOffset,
    pub encoding: Address(ByteSize)
                  | Unsigned(ByteSize)
                  | TargetByte(TargetId, u8),
    pub target: NirForeignCodeTarget,
    pub addend: i32,
    pub required_address_bits: Option<u8>,
    pub symbol_use: ForeignSymbolUse,
    pub span: SourceSpan,
}
```

Rules:

- A payload target must equal the selected NIR target. Legacy Action! machine
  blocks and current inline assembly are tagged `Atari6502`; 65816 and 68k
  compilation rejects them at the retained source span.
- SemIR carries the assembler's operand use into each relocation. NIR preserves
  the distinction between a fixed pointer fetch and an indexed pointer fetch.
  On 6502, `(zp),Y` reads the two pointer bytes at `zp` and its zero-page
  successor. In `(zp,X)`, X selects the pointer before the fetch. MIR6502 uses
  this fact when checking which physical storage a reviewed opaque body exposes.
- Machine blocks must either carry enough structured payload for the selected
  backend to preserve them or produce a precise unsupported diagnostic.
- Raw parser items do not enter executable NIR; lowering replaces the whole
  machine block with an explicit `Unsupported` operation.
- Formatted effect strings are not optimizer-grade effects.
- Default effects should be opaque and conservative.

Source-level inline assembly uses a stricter verifier-clean payload than
legacy Action! machine blocks. The assembler has already encoded target code
before NIR, so NIR carries generic bytes, stable relocations, and
target-independent effects without carrying 6502 mnemonics, addressing modes,
registers, or flags. Target byte selectors are explicitly tagged rather than
represented as generic low/high meanings.

A reviewed 6502 inline block carries its fingerprint and target-specific
claims as metadata. A bounded pointee claim refers to the byte offset of a
resolved storage relocation in the block. NIR verifies those anchors and
requires opaque effects with unknown reads and writes. MIR6502 validates
the review against the current implementation before using it for home
placement. [Inline block contracts](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md#reviewed-inline-assembly)

`Storage` denotes the compiler-managed storage object whose bounds the verifier
checks. A fixed numeric array whose Action-compatible representation includes a
pointer or descriptor cell instead uses `Absolute(declared_backing_address)`:
the machine operand denotes the array's declared backing, not its descriptor.
Its addend is preserved on the relocation, and its memory effect is an absolute
range at the resolved backing address plus that addend. The descriptor remains
a separate, correctly sized storage object. Signed addends are resolved without
clamping, and absolute underflow or overflow fails verification.

The verifier checks the target tag, relocation bounds and overlap, stable target IDs,
inline-offset bounds, and address-size constraints. Optimizers consume the
structured storage/memory effects; they must not decode the debug `source`
string. The selected backend may decode the byte payload for target-specific
register, flag, stack, and internal-control analysis because those facts belong
below the NIR boundary. Conversion from the integrated 6502 assembler's types
belongs to the semantic or MIR6502 adapter boundary; verifier-clean `src/nir`
has no assembler dependency.

## CFG And Temp Facts

NIR routines should expose or be able to derive:

```rust
pub struct NirCfg {
    pub entry: BlockId,
    pub preds: Vec<Vec<BlockId>>,
    pub succs: Vec<Vec<BlockId>>,
}

pub struct NirTemp {
    pub id: TempId,
    pub ty: NirType,
    pub def: NirTempDef,
    pub source_span: Option<SourceSpan>,
}

pub struct NirTempDef {
    pub block: BlockId,
    pub op_index: usize,
}
```

Verifier-clean NIR requires:

- every temp has exactly one definition;
- every temp use has a known type;
- every use is dominated by its definition or is accepted by a documented
  conservative dataflow rule;
- terminator targets exist;
- CFG predecessor/successor facts match terminators;
- unreachable blocks are either allowed explicitly or removed by cleanup.

## Verifier Contract

The NIR verifier should check at least:

- unique IDs in each table;
- valid references to routines, blocks, params, locals, globals, statics,
  signatures, temps, and machine blocks;
- every block has exactly one valid terminator;
- no verifier-clean block contains metadata as an executable op;
- no legacy operand or stringly executable shape appears in migrated profiles;
- temp single-definition and use-def validity;
- type compatibility for loads, stores, casts, unary ops, binary ops, compares,
  calls, returns, and branches;
- static address references are valid;
- call arity, argument types, result types, and effect facts are valid;
- branch conditions are bool/condition values;
- unsupported source constructs are rejected before NIR or represented by precise
  unsupported diagnostics that cannot reach optimization/codegen as normal ops.

## Optimization Readiness

Optimizer passes may run only on verifier-clean NIR.

Initial safe NIR passes:

- CFG cleanup;
- unreachable block removal;
- constant folding;
- constant condition folding;
- routine-wide constant, copy, and algebraic-identity propagation with
  conservative joins and sparse propagation over executable branch edges;
- branch simplification;
- routine-wide, liveness-based dead temp elimination;
- local load/store forwarding only when storage identity and effects make it
  safe.
- pruned private-scalar promotion, using storage live-in sets and iterated
  dominance frontiers to introduce typed block parameters only at required
  merges;
- explicit synchronization before effects that may read a promoted home and a
  reload after effects that may write it.
- fixed-point sparse value propagation and CFG cleanup after representation
  changes expose new constants;
- folding of block parameters whose executable incoming values are identical;
- forwarding unconditional edges through empty scalar value-return blocks,
  substituting the returned block parameter with its corresponding typed edge
  argument; existing dominating scalar values can be returned directly too;
- dominance-safe GVN for pure typed computations when reuse does not lengthen
  the canonical temporary's live range.

Return forwarding introduces no computation or memory motion. The target block
must have no operations; conditional edges, nonempty return blocks, void returns
and aggregate storage returns are outside this cleanup. Calls, volatile and
ordinary memory accesses, machine blocks and faulting operations remain at their
original execution points. Fault exits never become value returns. Existing
edge arity/type and dominance validation is required before substitution;
newly unreachable blocks and temporary definitions are cleaned up in the
verified optimizer fixed point. Target consumers decide return placement and
inlining from the resulting CFG. See the
[selection return measurements](Action_2027/IF_CASE_EXPRESSIONS_CODEGEN_AUDIT.md#return-forwarding-follow-up).

Private aggregate captures also admit U8 intervals at exact byte offsets.
A literal byte store establishes a singleton. Successful comparisons can
narrow the range of an unchanged byte. Overlapping writes invalidate
facts using their complete width. Loads may use a typed constant when
every reachable incoming CFG path agrees on its exact value. Entry has
no byte facts, and backedges cannot bootstrap initialization. Bounds,
backing, identity domain and address-use proofs come from the aggregate
region analysis. The capture
marker and static initializers establish no value facts. Globals, aliases and
exposed homes are excluded. Calls (including pure calls), machine/REAL effects,
potentially faulting arithmetic, volatile access and unknown/absolute memory
access clear these memory facts. Already captured SSA constants remain valid.
A [direct return proof](#reusing-variant-validity) may supply new facts
for an eligible result capture after the call.
Exact nonvolatile disjoint copies and exact self-copies transfer known source
bytes from their input state, after invalidating the destination range. Partial
overlap declines propagation but still invalidates overwritten cells. Snapshots
keep their own facts after source mutation. The copy operation remains unless
aggregate forwarding independently proves it redundant. Candidate closure is
limited to 4,096 cells and 65,536 copy probes per routine; exhaustion leaves that
routine unchanged by the byte pass. Call results have a separate allowance
of 4,096 imported byte facts per routine. An over-budget call remains
a barrier with an unknown result. Aggregate extents are never enumerated.
This is a NIR byte proof, independent of source constructors or field names.
Programs with captures stabilize byte propagation, aggregate forwarding,
scalar storage propagation, dead-home cleanup and value/CFG cleanup together. The round budget
is the initial operation, block and local count plus one. This dependent group
runs before and after scalar promotion; promotion itself runs once. Programs
without captures retain the previous scalar schedule. Each group component
verifies its boundary, and all analyses are rebuilt after rewrites.

Promotion does not make a target allocation decision. NIR removes direct
source-home traffic and represents merged values with block parameters and edge
arguments. MIR owns the transient home, register, and spill strategy. The
initial automatic policy is deliberately pressure guarded: it promotes hot
ordinary byte locals with small definition sets, while initialized,
address-taken, aliased, absolute, machine-visible, wider, parameter, and colder
homes remain in storage form until target home coloring can carry them without
regressing output.

After promotion, backward storage liveness may remove a direct private-local
store only when no later load, structured effect read, machine barrier, or exit
persistence rule observes the value. A source local declaration may then be
removed only when it has no remaining access, address, initializer, alias,
effect-region reference, or machine visibility. Parameter homes remain ABI
owned, and globals remain observable storage; neither is erased by this pass.

Do not perform aggressive alias-sensitive optimization until all of these are
strong enough:

- structured storage identity;
- call and machine-block effects;
- absolute memory policy;
- pointer dereference policy;
- dominance/use-def validation;
- volatile or hardware-register modeling.

Target-specific optimizations such as zero-page placement, compare/branch flag
fusion, indexed addressing selection, helper selection, and peepholes belong in
MIR6502 or later.

## Nonreturning runtime faults

`NirCallee::Fault(RuntimeFault)` is a compiler-owned nonreturning call, not a
user-callable routine or a missing callable signature. Verification requires
no arguments, result or signature; unknown read/write effects, external/opaque
effects; and placement as the final operation of an Exit block. Ordinary calls
still require signatures. This preserves all observable stores before failure
and forbids a continuation after it.

Variant construction and matching erase in shared SemIR lowering after nominal
constructor/projection checks. NIR uses ordinary typed capture locals,
overlap-safe CopyBytes, canonical field offsets, ordered stores and CFG.
Constructor lowering writes/copies active fields once in argument order, zeros
only byte ranges outside both the tag and complete active-field extents,
then stores the tag last before publishing the private capture. Copied field
padding is part of the field's byte image, not a gap to clear. Empty complements
produce no zeroing operations or scratch locals; singleton gaps use a store,
and larger gaps retain an ordinary SIZE-indexed loop over that exact range.
This reuses the typed aggregate/loop boundary rather than adding variant-aware
NIR or target-specific constructor passes.
Separate validation of contiguous valid tags without inline nested variants
uses one existing CASE interval. For matching those values, shared SemIR folds
validation into constructor dispatch and a final unmatched InvalidVariantTag arm.
Source ELSE/wildcard arms receive a valid-tag interval before their bindings,
guards or bodies, so invalid values cannot enter user code. No separate
preliminary validation CASE is needed. Simple exhaustive constructor
matches and checked results validate active inline values on the selected
arm. Other nested matches validate them before matching. Pointers are
never followed. A semantic zero image without a source initializer still requires native activation
initialization, including for one- and two-byte aggregates.

MIR6502 retains the reason as `MirRuntimeHelper::Fault(RuntimeFault)`. The Atari
adapter maps InvalidVariantTag to Error(105) and InvalidVariantOverlap to
Error(106), with A/Y=code and X=0. The complete mapping is documented in
[Atari runtime errors](ATARI_RUNTIME_ERRORS.md).
Both Atari runtime linkers select the real Error
entry independently of user routine names. If Error returns, a defensive guard
clears decimal mode and stops. Native construction/layout lowering is supported;
MIR68K preserves typed faults and provides the bare TRAP adapter described in
[MIR68K execution](MIR68K_EXECUTION_CONTRACT.md). MIR65816 still diagnoses native
fault calls until its target runtime adapter exists.

## Reusing variant validity

The [validity rule](VARIANT_STORAGE_CONTRACT.md#variant-validity)
uses exact byte regions of private captures. SemIR owns the meaning of a valid
constructor, the active fields and where failure must occur. It may
discharge those obligations during construction or emit ordinary checks.
Only verified NIR may be optimized. At that boundary, reuse a success
condition for the same typed value or a proved exact copy while the
relevant bytes are unchanged. Keep only facts true on every incoming
edge, including loop entry. A successful outer comparison alone proves
no nested condition.

[Byte analysis](../src/nir/subregion_constants.rs) interprets successful
unsigned byte comparisons before aggregate forwarding can erase a
snapshot. A load can refine storage only while it still denotes that byte.
Only singleton intervals substitute for loads. Exact copies transfer
ranges and joins take their hull. Calls clear earlier storage facts.
[Return summaries](../src/nir/subregion_constants/returns.rs) can then
install ranges shared by all reachable normal exits on the verified
whole-result capture. They do not imply purity or make recursive,
external or opaque producers trustworthy.

Use stable identities, concrete types, offsets, extents and structured
effects. A capture marker, a tag-shaped store or a callable signature
alone supplies no validity guarantee. If the required relationship
cannot be proved from NIR, keep the check. MIR6502 consumes the resulting
typed control flow without consulting SemIR. No runtime validity flag,
new executable variant operation or change to the ABI is required.

## Checked aggregate transfers

Checked variant-containing value assignments receive ordered ADDRESS comparisons
and an InvalidVariantOverlap fault for partial overlap when SemIR cannot establish
identical/disjoint extents. Establish source validity before the single
transfer. Known self-copies retain any required check but omit the transfer.
CASE and call captures retain their snapshot semantics. `CopyBytes` stays
overlap-safe. The source restriction gives NIR no general no-alias guarantee.
See [the storage contract](VARIANT_STORAGE_CONTRACT.md).

## Untagged aggregate views

SemIR resolves union members to nominal types, canonical overlapping offsets and
the target aggregate extent. NIR uses the existing typed field places, loads,
selected-width stores and overlap-safe `CopyBytes`; there is no union opcode or
runtime helper. Different member identities do not prove disjoint storage.
Writing one view neither clears bytes outside that view nor validates another
view. Full-value captures and copies include the entire union extent, including
padding. A union payload does not remove its enclosing variant's tag checks.
MIR consumes these ordinary storage facts without recovering source types or
member names from SemIR.

## Concrete generic instances

The semantic resolver interns a generic TYPE definition ID plus canonical
concrete argument types before lowering. Regular recursive pointer instances
share finite nominal identities; unresolved parameters and expanding instance
graphs are rejected there. SemIR receives concrete field/layout declarations
and lowers their values, calls and validity checks through the existing aggregate
contracts. NIR and MIR never interpret type applications or substitute source
names. Different concrete instances remain nominally distinct even when their
target sizes match. Reusing an instance does not duplicate its layout facts.

## Ordered pattern refinements

SemIR resolves nested patterns to nominal constructor/field identities and checks
projection ownership, alternative membership, types and extents before erasing
them. CASE arms retain ordered typed condition refinements: tag dispatch dominates
the first refinement, each successful refinement dominates the next, and all
refinements dominate payload binding initialization. NIR lowers these to ordinary
typed comparisons and CFG edges. No constructor names or pattern syntax reach
MIR. The selector's validated capture remains stable across arm effects; scalar
CASE intervals and existing flat-pattern snapshots keep their previous shapes.

An optional SemIR arm guard owns its arm-local binding declarations and ordered
initialization, followed by a typed condition. They execute after tag/refinement
success and before the body; false branches to the next arm. Dependency, storage,
link, feature and effect visitors include both initialization and the condition.
Unconditional ELSE is distinct from a guarded catch-all. NIR uses ordinary
branches/calls/copies, without speculating guard work into unmatched paths.
Classic projects binding initialization through its existing prepared-expression
carrier, which also composes with short-circuit conditional branching.

## Red Lines

Do not consider NIR complete while any of these are true:

- optimizer passes run on legacy/stringly NIR shapes;
- MIR6502 consults SemIR to recover missing NIR facts;
- executable field/index forms preserve source syntax instead of semantic facts;
- ordinary calls lack signatures or conservative effects, or compiler faults
  fail their explicit terminal-call contract;
- machine blocks lack payload/effect handling or an explicit unsupported barrier;
- cross-block temp use is not verified;
- branch conditions are not typed or explicitly tested;
- verifier-clean IR can contain unknown/open boundaries.

Verified ordinary 32-bit integer scalar homes participate in exact storage-value
forwarding and dead-store/home elimination using the same stable storage IDs,
escape, initialization, persistence and effect barriers as byte/word homes.
Eligibility for these passes does not imply profitability for loop promotion.
MIR owns sign-mask and carry-lane selection; NIR retains typed casts and integer
arithmetic without machine flags.

## Signed integer binary inputs

When an integer binary operation consumes a signed operand narrower than its
result, NIR makes the sign extension explicit through a Cast or an extended
constant. The verifier rejects hidden signed widening, including in compound
assignments. This applies before the operation, independently of destination
store conversion. Shift counts retain their original width and are excluded
from result-domain conversion; truncating a count could change shift behavior.

## Index arithmetic optimization

Index calculations remain ordinary typed casts, arithmetic and indexed places.
The shared optimizer can reuse equal integer coordinate computations within a
bounded region of one block, without reusing loads or descriptor cells. Calls,
foreign code and volatile accesses bound this additional reuse. Source widths
and captured evaluation order remain intact. See
[the optimization contract](INDEX_ARITHMETIC_OPTIMIZATION.md).

The optimizer may hoist total integer index arithmetic to an existing dedicated
loop preheader when all operands dominate it. It neither hoists memory reads nor
faulting arithmetic, and excludes loops with call/machine/volatile barriers.

Proven increasing SSA counters can carry generated address-stride products as
ordinary block parameters. A header bound must exclude source-counter wrap before
widening; backedges advance the offset in the target ADDRESS width. This adds no
IR opcode, shape metadata, memory caching or alias assumption.

A routine entry can also carry a complete 6502 assembly review with separate
optional read and write footprints. Global ranges use NIR symbol IDs and
inclusive byte offsets. The verifier checks their bounds. The target binds the
review to the selected implementation before a caller may use any field.
