# MIR6502 Pseudo-Machine Contract

Snapshot date: 2026-06-01. Updated for direct indexed byte arithmetic and
full-range byte-loop carriers on 2026-09-01, and available-register direct
stores and pointer retention on 2026-11-10.

This note defines the intended contract for the first MIR6502 layer after
verifier-clean NIR. It incorporates the review items captured in
`docs/archive/reviews/MIR6502_CONTRACT_REVIEW.md`.

MIR6502 is a target-machine IR, not final emitted 6502 bytes. It should make
6502 lowering decisions explicit enough to verify, print, test, and optimize
locally before the emission layer writes exact opcodes.

The target pipeline is:

```text
Action source -> AST -> semantic model -> SemIR -> NIR -> MIR6502 -> emission
```

## Common optimization policy

Optimizations which improve both size and execution speed belong in the
common optimization pipeline. MIR6502 applies the same legality proofs
and profitability checks for these rewrites under all three
[optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations).
The selected goal can change the input MIR through earlier tradeoffs.
Each rewrite must still verify the current operands, live machine state,
ABI obligations and layout before committing the change.

## Definitions

### Callee exit value and flag provenance

A store may give its source register a memory home without defining processor
flags. Rebase N/Z through that store only when a prior instruction proved that
the stored register established N/Z, or both value provenances are known and
equal. Two unknown provenances do not prove equality. Unknown calls and flag
clobbers invalidate that relationship. This applies independently of memory
footprints and register preservation; valid facts in those domains survive.

Machine-callee Exact memory summaries cover bytes, not just named object bases.
An unbounded indexed read has an Unknown read footprint even when its base is
a global/static object. Independent exact writes and register facts remain usable.
Typed relocation summaries apply checked signed addends before selecting bytes;
they never saturate or drop an offset. A truncated address byte cannot retain
the full object's identity unless emission verifies a zero-page operand. Symbolic
accesses outside a declared object, or unresolved byte selections, fail closed.

Structured read/write region summaries preserve the region's storage identity,
starting byte offset and full extent. Both directions use the same checked byte
projection. Named offsets and absolute addresses must fit in 16 bits; ZeroPage
regions must fit entirely in `$00-$FF`. An unsupported region or an extent that
cannot be represented makes that direction Unknown, rather than truncating,
wrapping or saturating the footprint. The last byte (`$FFFF` or `$FF`) is valid,
and a zero-size region with a representable start contributes no accesses.

Native-callee write summaries project the shared directional effects. Unbounded
pointee reads do not erase complete direct writes, physical home bindings or
address-pair writes. Indirect/opaque writes and unresolved write homes remain
Unknown. Logical temp definitions require physical expansion before a complete
write footprint can be published. This precision does not narrow read effects,
remove ordering constraints or license deleting observable stores/reads.
These are data/home footprints. Implicit CPU-stack traffic, including the
indirect-to-fixed-ZP copy's balanced PHA/PLA staging, remains covered by the
existing stack/ABI contract. Explicit writes to stack addresses still count as
memory writes. A precise data footprint grants no new stack-manipulation permission.

Native-callee read summaries likewise project only read uncertainty. A pure
indirect store reads its value and pointer carrier without reading the pointee;
unknown destination writes do not erase those finite reads. Direct-word copy and
subtraction stores retain every operand lane. Genuine indirect reads, opaque
operations, unexpanded indirect-store operands (including implicit word lanes),
memory-valued branches and incomplete carrier/range projection remain Unknown.
Virtual carrier offsets use the current owning allocation;
wrapping fixed pairs remain conservative in this contiguous-home projection.
The aggregate unknown-effects flag remains available to ordering barriers and
must not substitute for the directional footprint fields.

Home effects distinguish possible writes from guaranteed definitions. The possible
write set includes finite clobber annotations and remains authoritative for
invalidation, interference and preservation checks. Guaranteed definitions form
a subset populated by explicit stores and physical result definitions, not by
memory-effect annotations. Only that subset, together with explicit pointer-pair
definitions, may kill an incoming home value, replace a reaching definition,
initialize an allocated private byte, or supply a replacement read. A finite
may-write cannot establish a value any more than an unknown may-write can.

Machine effects use the same distinction: `register_writes` and `flag_writes`
are guaranteed boundary definitions, while declared/conservative clobbers are
possible changes. Liveness applies reads before subtracting guaranteed writes.
Value invalidation and rewrite effect preservation use the possible-change union;
selecting a concrete recipe may refine a possible write into a definition, but a
selected result still requires an actual guaranteed definition. Finite call or
machine annotations never initialize machine values. Identity moves and zero-work
shifts do not establish flags. These rules also govern local cleanup and CFG
redefinition checks; they do not maintain separate definition whitelists.

**Entry requirements** describe incoming machine values observed before a
guaranteed definition. Typed global reads remain program-memory observations,
including when backed by ZP, and do not become caller-supplied arguments.
Literal scratch reads retain their requirements independently of coincident
global declarations. Canonical ABI supply, memory observations and preservation
remain separate checks; see the [call-fact contract](MIR6502_CALL_FACT_CONTRACT_DESIGN.md).

**Materialization** means turning abstract NIR/MIR values, storage, conditions,
or calls into a concrete target strategy: byte lanes, temporary homes, ABI homes,
carry/flag dependencies, helper calls, and address forms.

**Home** means a place where a byte or word value is intentionally located for a
MIR phase: a virtual temp, register, spill slot, zero-page slot, ABI slot, or
memory location.

**Address form** means a load/store addressing strategy, such as absolute,
static+offset, zero-page, absolute indexed, or indirect indexed through a
zero-page pointer pair.

**Barrier** means an operation boundary that prevents reordering or deletion
unless effects prove it is safe. Calls, OS/runtime interactions, raw data,
machine blocks, hardware registers, and unknown absolute memory are conservative
barriers by default.

Final emission must preserve raw absolute reads retained by materialized MIR,
including a read after a store to the same numeric address. Such a store may
target ROM or hardware and does not prove the subsequent value. The emitter's
late accumulator reload elimination requires compiler-owned, output-relative
storage; relocation provenance must not be discarded before that decision.
Explicit volatile barriers remain effective independently of this rule.

**Pre-materialization MIR** is the first lowering target from NIR. It may contain
virtual temps, abstract storage homes, word pseudo ops, and compare results in
bool temps.

**Post-materialization MIR** is closer to executable 6502 work. It has byte-lane
expansion, explicit carry/borrow behavior, selected ABI homes, selected helper
calls, and concrete-enough address forms.

**Pre-emission MIR** is the final verified subset of post-materialization MIR. It
has no unsupported pseudo ops, unresolved storage, unresolved labels, or
unassigned virtual temps. It is ready to feed tracked emission helpers.

### Private memory right shifts

Post-home `UpdateMem` supports BYTE `Asl`, `Lsr` and `Ror`. Each reads
and writes one direct byte, preserves A/X/Y, writes C/N/Z and preserves V.
`Lsr` shifts in zero; `Ror` reads incoming C and rotates it into bit 7. Neither
is a WORD update, register update, indexed update or pre-home computation.
The verifier rejects those unsupported forms. Printed operations are
`asl.b`, `lsr.b` and `ror.b`. INC/DEC retain their original contracts.

`Asl` shifts in zero and sends bit 7 to C. A one-bit accumulator `Lsh`
with `FromPrevious` rotates that carry into the high byte. The verifier
requires a preceding memory ASL or one-bit left shift producing carry
in the same block. Direct byte stores and loads may preserve the chain.
The tracker invalidates register facts tied to the old memory contents.

An unsigned byte shifted left two or three places in a WORD may keep
the high byte in A. The first low shift is in A. Each subsequent
memory ASL updates the same private low byte and supplies carry to ROL A.
Both homes must be distinct, owned and unexposed. Preserve their live
definitions, store order and all observed register and flag results.
A live V blocks replacing the high ADC unless a following equivalent
addition restores it. A page-aligned add may consume the high byte
directly. Forwarding through X requires dead changed exit state.

MIR6502 selects the right shifts from an exact same-byte
load-A/shift-A/store-A chain on a private spill or virtual zero-page home.
Shared machine liveness must prove A dead after the chain, including successor
blocks. The final home value and C/N/Z match the original chain, so live flags
remain legal. Globals, locals, parameters, fixed zero page, absolute/hardware
storage and mismatched stores retain their original accesses. No source read
is moved, duplicated or removed, and full WORD carry chains remain intact.

Selection precedes physical zero-page coloring and runs only with peepholes
and `enable_private_memory_shifts` enabled. Optimized configuration enables it;
default and explicit feature-off configurations preserve fallback. Emission
writes native memory ASL/LSR/ROR instructions. Their read/modify/write bus behavior
is why the selector requires owned private storage. The emission tracker
forgets register facts that refer to the byte's previous contents without
changing the physical registers. SemIR and NIR contracts are unchanged.

### Complete address values

`ComputeAddress` is a MIR6502 target strategy for a pure complete word:
`base + displacement + index * stride`, modulo 65536. The optional index,
stride and displacement retain their full word range. Bases and indexes are
captured values; implicit mutable pointer-cell reads and real register inputs
are rejected. Storage address bytes retain typed storage identity until layout.
SemIR and NIR continue to own source meaning and typed arithmetic.

The operation defines one full virtual word before materialization. It does
not write a source pointer, select a scratch pair or replace the public return
ABI. Those stores remain explicit. It must disappear before post-materialization
and pre-emission verification; partial destinations are rejected. Conservative
expansion uses existing full-width word arithmetic, including strides above 255.

Same-block provenance may follow exclusive complete-word arithmetic and copies.
Removing a producer additionally requires availability, dead flags and all-lane
whole-routine use proofs. A reaching local-pointer store is a memory fact, not
SSA identity: writes, calls and unknown effects invalidate it. Physical home and
scratch interference are checked by selection at the layout boundary.

Optimized materialization admits known-address local-pointer forwarding and
proven zero-index address values. Conservative materialization retains the
original path. Forwarding preserves the complete local store and checks typed
field identity, descriptor exclusion, fixed backing and mutation/call barriers.
Constant address offsets remain storage operands until final emission.

Indexed value selection uses a complete private address pair for strides 1–255;
the full CARD index and modulo-65536 carry are preserved. Result and source
stores remain explicit, including `$A0/$A1`. A captured BYTE index can remain
in Y across a constructor that preserves Y, after whole-routine private-home
deadness and final physical alias checks. Wider strides retain word arithmetic.
The optimized policy costs final routine code plus ordinary homes and the
complete emitted image against the fallback. Unknown cost, source-owned
scratch overlap or growth rejects the transaction.

A complete indexed value stored to an ordinary pointer local can feed one
following same-block field consumer through the already prepared pair. The
complete local store stays before the field operation and any rebasing. The
transaction validates the construction, unchanged direct-read gap, retained
store and exact byte/word field lanes through the standard Y-window contract.
Writes, calls, pointer mutation and additional address preparations stop this
flow. A field write ends reuse; a later pointer read must observe any mutation,
including when the pointee is the pointer cell itself. Deferred index reads
require ordinary compiler storage, whole-routine exclusive use, no intervening
write/call and final disjointness from zero-page preparation.

New index and complete-address value flows also preserve the original input
snapshot across absolute/hardware, structured and unknown-pointer reads.
Read-only effects do not establish permission to reorder such evaluation.
Ordinary direct storage reads and the constructor's private carrier reads may
remain between a captured load and its exclusive consumer when the existing
availability and physical interference proofs hold.

### Tiny constant fills

Before home allocation and ABI prologues, MIR6502 can replace a closed
word-counter loop that stores one constant byte into one through eight
consecutive bytes of an ordinary local object. Selection uses typed storage
IDs, exact constant bounds and an in-object byte window. It does not inspect
variant types, constructor names or source syntax. SemIR determines which
[constructor writes](VARIANT_STORAGE_CONTRACT.md#what-a-constructor-defines)
are required. The selector only transforms actual typed fills in its input.

The matched pointer setup and counter have no other executable, alias or data
relocation uses. Other frame-address exposure, observable routine entries,
machine code, volatile barriers, calls in the loop, extra CFG entries, escaping
temps, signed/wrapping bounds and unknown destinations reject selection. The
replacement preserves every destination write in ascending byte order and
leaves later stores, including constructor tag publication, in place. No
snapshot, validation or aggregate-return ABI rule changes.

The bounded replacement costs at most one immediate load plus eight absolute
stores (26 bytes), below the conservative 30-byte lower bound of the matched
word-counter computation. Larger fills keep the loop. Selection removes the
unobserved pointer/counter homes, verifies pre-materialization MIR again, and
reports `tiny-constant-fill-selected`. It requires peepholes and
`enable_tiny_constant_fills`, enabled in both default and optimized policies;
the explicit feature-off configuration retains the original computation.

### Costed scalar leaf inlining

MIR routines preserve verified NIR's typed `Auto` / `Prefer` inline metadata.
The span is diagnostic metadata; no source text or SemIR lookup participates in
selection. A preference changes neither the ABI nor storage/effect guarantees,
and may be declined. External-interface routines cannot carry `Prefer`.

The optimized configuration may expand private byte-only, acyclic leaf routines
in pre-materialization MIR, before parameter prologues or home allocation.
Eligibility is a whole-program typed-ID census: every direct call must supply
all arguments, and address escapes, observable entries, parameter writes,
non-parameter memory reads, helpers and machine state disqualify the leaf.
The initial limits are two byte parameters, four blocks and twelve operations.

`Prefer` candidates retain the same legality checks but admit up to eight
acyclic blocks and 128 operations. Requested candidates sort before automatic
candidates, with deterministic routine-ID ties. Each policy has 16 trial slots and eight sites per group.
Requested growth limits are 192 bytes/site, 512/caller and 1024/program.
Automatic groups use 32/128/256 bytes for balanced and size, and
192/512/1024 for speed. Automatic eligibility stays the same.
Both policies charge accepted growth cumulatively against a combined
1280-byte program ceiling. Retained callee bodies receive no deletion credit.
Recursive call-graph components are rejected before eligibility classification.

Automatic groups can be declined before expansion when the current emitted
body suggests excessive growth. This requires a direct global byte load for
each single argument in A, a bound result, and matching ordinary calls in
the emitted caller. Account for removable entry, return, call and result
transport instructions. When a straight-line comparison tree acquired
two shared terminal exits, estimate its inline copy with numeric comparison
results. The cloned return jumps to a continuation and loses the terminal
optimization. Keep a margin for simplification. Unknown costs,
close estimates and explicit `INLINE` requests retain the full trial.
An estimated decline consumes a trial slot and charges no growth. It cannot
approve an expansion. Reports distinguish it from measured growth.

Each group gets one linked comparison. Inlining preserves routine order,
including raw branches and fall-through across machine blocks.

Existing optimization reports count requested/applied/declined outcomes.
Site reports include caller, source callee, stable block/site, preference,
outcome and available group byte/cycle estimates. They distinguish recursion,
observable storage/entry, unsupported shape, budget exhaustion, uncertain cost
and known non-improvement. Speculative materialization never emits reports.

Requested routines also admit integer word and LONG computation. The optional
`scalar_signature` records integer parameter/result lane groups from verified
NIR; pointers, aggregates, variadics and machine-owned entries have no integer
signature and are ineligible. A LONG parameter is one logical parameter with
two word lanes at byte offsets 0 and 2. NIR's existing scalar promotion removes
proven private scratch in bounded requested routines. MIR eligibility continues
to reject any residual local frame; it never clones persistent storage into a
per-call activation. Retained helpers obey the additional protocol below.

Ordinary calls carry `additional_results` with logical destinations, widths and
homes, and the ABI declares additional lanes independently of live uses.
User LONG calls define their low and high word at one operation; lowering no
longer pairs a call with a neighboring `$A2` load. The verifier checks complete
logical argument groups, target scalar result declarations, canonical
non-overlapping LONG homes at `$A0`/`$A2`, unique result definitions and exact lane
widths. An unused lane may lack a logical binding but retains its ABI declaration.
Materialization places every bound lane and clears the logical call bindings
before emission. Physical result-slot loads after this boundary are target
placement, not a way to infer call ownership.

Actuals are evaluated once in order at the original call point.
Fresh clone IDs cannot overlap either routine's original IDs. Ordinary
value expansion retains every public result store, even for discarded
results. Entry parameters carry captures and continuation parameters
carry the original result temps. Existing block-argument lowering owns
the copies.

[Direct branching on known return bytes](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md)
can replace a whole group of exclusive call, comparison and branch
consumers. Prove the exact byte on every leaf exit or both outcomes of a
pure captured-parameter comparison tree. Evaluate the original unsigned
test for each exit. Preserve the byte independently of the chosen edge.
Reuse an existing virtual byte or constant for tree tests. Keep the
original function and all its public stores.

An inline exit may omit its own result write only when **every** path
from that successor reaches an independent overwrite before a possible
observation. Check incoming reads before writes, including aliases and
other routines. Protect promised outputs and require complete caller
coverage on outward returns. No proposed omission or replaceable call
result can justify another omission. Unknown effects, escaping returns,
cycles and exhausted bounds retain the write. The proof uses the current
accepted MIR before placement and grants no exception to ordinary calls.

Requested straight-line bodies can share the caller block. Only proven immutable
fresh temp copies are substituted; result definitions can reuse the original
call destinations when they do not overlap actual inputs. Other bodies retain
explicit block parameters and return continuations. Profitability can still
decline a legal expansion, including parameter-prologue costs it cannot bound.

Selection retains the winning source, prepared program and image together.
Only accepted trials advance them. The winner carries any checkpoint
invalidation through to the next stage. Diagnostic replay uses the same
selected source.

The backend materializes and emits the baseline and each full trial in
memory at the same origin and runtime. Final instruction
ranges carry routine/block IDs for path costing. For a direct proposal,
one missing pure return can match an in-place RTS when the original
block contains just that instruction and the ordered calls agree.
Compare both paths at RTS entry, accounting for its six cycles exactly
once. Unknown control, internal
cycles, lost region correspondence, or changes to other routines reject the
trial. The callee remains emitted and receives no deletion credit. Growth,
trial-count and conservative cycle-saving limits are described in
the [small leaf inliner plan](archive/implementation-plans/mir6502/MIR6502_SMALL_LEAF_INLINER_PLAN.md). The default configuration remains off;
`optimized()` enables this cost-gated pass. Materialized CLI dumps honor the
same profile choice as executable generation.

Requested straight-line wrappers may retain the closed `Mul32`, `Div32`,
`Mod32`, `UDiv32`, `UMod32`, `Lsh32` and `Rsh32` helper set. Admission requires
four complete word input stores at `$82/$84/$C0/$C2`, the canonical helper ABI
and effects, and both result loads at `$C4/$C6`. No other workspace accesses,
ordinary nested calls, OS calls or opaque machine blocks qualify. Division's
nonreturning Error effects remain part of the helper; they are not relaxed to
normal-return effects. Constant scalar shifts through 15 are supported for
requested wrappers.

Expansion checks helper input correspondence with an interned symbolic byte
DAG after capture substitution and copy folding. Unknown expressions or changed
inputs, ABI/effects, result lanes or helper order reject the trial. Canonical
public return stores remain executable; straight-line helper wrappers bind
caller results by reading those completed public homes.

Final-code path summaries carry ordered helper events. Only equivalent work
cancels, with retained bodies charged to image growth. Check typed declarations,
kernel bytes, nested wide helper identities and division fault targets
in both images. Unknown helper correspondence rejects the proposal.
No data-dependent helper is assigned a fixed execution cost.

Generated comparison/continuation blocks are included until the next original
caller boundary. For an unaffected region with variable path costs, pair
only its reachable blocks and instructions. Require a bijection of generated
successors, matching typed operands, no live A/X/Y or flags at entry,
and identical linked operations and transfers up to relocation. Compare
routine and original exit IDs, including ordered calls and helper identity.
Block-local virtual zero-page bytes may be renumbered only without an
incoming or outgoing value or exposed address. A successful match credits
zero per exit. Ambiguity or budget exhaustion keeps the independent bound.
Equal ranges alone cannot establish equal timing for the same execution.

For a changed region, a matching nonvolatile global byte load, immediate
mask and zero test can prove one common decision. Confirm identical linked
inputs, flag provenance and branch direction. Compare each arm separately
from its first unshared instruction, retaining private stores and result
transport. Require matching exits and ordered calls within each arm and
use the minimum signed saving per exit. Reuse the two walks' suffix costs.
The shared budget is 1,024 instruction pairs per linked comparison.

Price linked relative branches at two cycles untaken and three taken.
Use the actual linked control flow at each origin, including relaxed
branches, extra jumps, register transfers and spills. Indexed reads keep
their maximum cost. Measure branch page crossings separately in execution
profiles. They do not affect inline selection or trigger layout retries.

### Optimization goals and final address sharing

In the same size-only decision, the [sequence selector](MIR6502_GENERALIZED_OUTLINING_DESIGN.md)
may redirect a complete scalar suffix and its original exit to a
retained copy. An explicit jump must reach the same block in the same
routine. An ordinary return must end in a real RTS. Sharing across
routines requires the same known Action result convention. Local,
parameter and spill operands retain their original owner. The private anchor
adds no call, signature or stack use. Each redirected path pays three
cycles. The linked payload and load file must both shrink.

For direct byte operations in an ending, leaf or argument prefix, the
fixed lanes at `$A4–$AF` retain their routine owner and exact lane.
Preserve the order and lifetime of staged arguments and pointer bytes.
A named object using the same address keeps its own storage identity.

For a local or parameter placed in zero page, require the final
placement certificate to agree with its resolved byte address. Check
split parameter lanes individually. Match the same routine, object
and byte offset even when coloring gives other objects the same slot.
Existing compiler ZP and spill operands retain their owner.

A shared operation may include a complete native byte add or subtract
into A. Bind operand preparation, carry initialization or incoming C,
the final opcode, its relocation and the carry result as one operation.
A word calculation may span helper boundaries only when all incoming
and outgoing flags are preserved. Recheck the entire encoding when
moving it to a new label.

Byte AND and constant shifts of A also qualify in movable code.
Retain the complete input preparation, direct or immediate operand,
shift direction and nonzero count. Distinguish plain shifts from
rotations through C. These operations confer no eligibility on a
final callee. Indexed, indirect and memory shifts remain excluded.

A scalar leaf ends with RTS. Replace only complete admitted byte
operations, register transfers and immediates with a JSR. An original
dominating call or a surviving call on a verified same-block path after
the entire span proves the extra pair is available. Recheck the witness
and page-one exclusion against the linked image. Only verified returning
leaves may intervene on a later-call path.

A prefix ending in a direct JSR can instead move that same push earlier.
Require an identical materialized call and a generated Action callee
with a known ABI, one block and a real return. The callee may execute
direct byte transfers and native byte additions or subtractions. Check
the linked body at its entry, including implicit instructions. Only RTS
may touch the stack or SP. A nonvolatile direct ZP operand in the callee
grants no permission to extract that access. Protect the body from
competing redirects and recheck it in every selected layout. End the
helper with JMP to that entry. The existing return pair still leads to
the original continuation. The moved call cannot prove another site's
stack capacity.

The [program-wide goal](MIR6502_OPTIMIZATION_GOALS_DESIGN.md) changes
profitability after the selector proves legality. First check every exit locally.
Balanced requires four cycles saved per site. Unaffected regions must
break even. A positive lower bound at every site and no local loss give
a speed win. All goals require complete correspondence.

After a local miss, a single-entry acyclic region graph of at most
4,096 edges may carry signed savings to a return or proved tail transfer.
Reuse the linked exit costs. In topological order, keep the minimum actual
saving and the minimum balance after any balanced charge separately for
paths with and without a site. Every terminal balance must be nonnegative.
A speed win needs a reachable site and a positive saving on all site paths.
Loops, disconnected regions, unknown successors and exhausted bounds
retain the local decision. A missed threshold is uncertain. An unmatched
walk always declines. Size requires a strict image saving or
a faster tie, and a checked nonincreasing allocation end. Compare extent and bytes
at this selector's linked images. Later parameter placement can change
the relative sizes, as in the [standalone size measurements](benchmarks/6502-inline-profitability/README.md#final-images-and-execution).
The charge is the larger of positive caller and image growth. Only committed charges
consume the separate and combined budgets. Shrinks never refund growth.

After placement and product selection, optimized size builds with
peepholes and address outlining enabled may share two exact address
calculations. Group sites by pattern, ordinary global ID and fixed
pointer pair at `$AC` or `$AE`. Emit a private leaf for each profitable
group. Each extra `JSR` and `RTS` costs 12 cycles per execution.
There is no source signature or additional inlining site.

* For a scale-two `MaterializeIndexedAddress`, keep the index producer
  in the caller. The leaf shifts A into Y, sets the pair from the global
  and adds the ninth index bit into the high byte. X survives. A, Y,
  the pair, flags and the scaled-Y offset agree with the inline suffix.
* For four consecutive byte operations in one block, load the low global
  byte into A, store it to the low scratch byte, then repeat for the high
  bytes. Preserve this order. A returns the high byte and N and Z reflect
  it. X, Y and the other flags survive. Index setup and the indirect
  access stay in the caller. Tracked emitter knowledge remains conservative
  across the call.

An original direct routine call must establish room for two transient
stack bytes at normal ABI depth. Prefer a dominating non-tail call.
Otherwise require the first call boundary later in the same reachable
block. Decode the path from the end of the setup to that call. Only
reviewed straight-line instructions and verified calls to other planned
leaves may intervene. Every layout must retain the witness operation and
a three-byte `JSR` with a unique, unbiased word relocation to its typed
target's entry. A tail transfer, runtime helper or newly inserted call
cannot establish capacity.

Ordinary Action and program entries qualify. An observable `=*` entry
also needs verified current-location placement, a known empty nonvariadic
signature and parameter ABI, and a generated body without parameter
slots or captures. Exclude external and observable program entries.
Relocatable entry references, including split table bytes, must still
name the same entry. Reject unproved interior entry points.

Exclude machine blocks, barriers, indirect calls, SP clobbers and known
nonzero stack deltas in the owner. An ordinary returning call follows
the balanced ABI even when its instruction-level delta is absent.
Interrupts and returning callees must honor that convention. Independently
reject exposed page-one storage and numeric stack observations. Free
hardware stack slots between calls belong to the call ABI. Keep every
indirect access in the caller.

The [immutable plan](MIR6502_ADDRESS_OUTLINING_DESIGN.md) binds each
disjoint operation span to one body and original witness. Use it during
relaxation and final emission. Verify exact typed operations, bytes and
both unbiased global word relocations in each original sequence and leaf.
Check the entire ordered helper region and every assigned call destination
and fixup before allowing a sibling on a path to a later call.

Revalidate entry points, signatures, placement, products, late rewrites
and cleanup. Preserve physical homes apart from the permitted uniform
slide of deferred storage. Accept the single combined trial only for a
strict linked size reduction and known, nonincreasing occupied end.
Failure retains the complete previous executable.

After outlining, optimized size builds with peepholes enabled may
[share local jump destinations](MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md)
even if no outline was selected. A single flag test may branch to a
retained absolute jump for the same plain MIR successor in that routine.
Enter at the jump opcode. Pin the outgoing edge through relaxation and
preserve the condition producer, both successors, A/X/Y, flags and stack.
Exclude protected tails. One grouped finalization must reproduce the
planned edits and relocations, satisfy the same placement and cleanup
checks, shrink the XEX and keep the known occupied end from growing.

Loop layout prices the selected image and rechecks the same branches,
outline bindings and original calls after any block permutation. Failed
rotation keeps the pre-rotation image.

## Address-use proofs

Pre-home constant address folding consumes only exclusive word definitions
with a surviving captured base. It retains all memory loads and their order,
proves the base available at the consumer, and rejects writes, calls, implicit
machine inputs and live arithmetic flags. Field offsets wrap as 16-bit address
arithmetic. Mutable pointer-cell reads are never substituted for captured temps.
For embedded byte fields with unrestricted byte indexes, the constant field
displacement is added to the scratch base and the full index is carried in Y.
Exclusive captured word multiply/add chains can instead select a record-element
consumer with an explicit stride. The existing byte scale contract limits this
selection to strides at most 255; wider strides and escaping addresses retain
word arithmetic. Constant indexed construction adds its complete scaled offset
with 16-bit wrap. Its high base byte must survive the low-byte computation and
pointer store; emission retains the general path when that condition is absent.

`MaterializeIndexedAddress` admits scales one and two for general word inputs.
Scale three is a MIR6502 recipe for an immediate base (including typed storage
relocations) and a byte index, with a complete `IndirectIndexedY` pointer result.
The verifier rejects wider indexes, mutable base lanes, other consumers and
unsupported scales. The index is captured once before any scratch write; the
recipe computes the full `base + 3*index` modulo 65536 for every index 0–255.
Y counts multiplication carries, so neither an array capacity nor a narrower
range assumption is needed. A, Y, flags and reserved `$AE` are clobbered; X and
`$AF` survive. Effects and machine-value analysis expose these clobbers. Wider
indexes and dynamic bases retain the general address path. This recipe does
not license reusing an address across a potentially aliased store or call.

After placement a scale-seven advance from a captured byte and an immediate
base may expand to typed byte arithmetic. All forms leave the complete
address in `$AC/$AD`. The general and bounded forms leave the complete
`4*i` in `$AE/$AF`. The general form
adds `3*i` to the base and then adds `4*i`, including both carries. The
short form computes `8*i-i` modulo 256 only when the exact captured
definition proves that the product fits and C/V are dead. The array length
supplies no bound. When C/V and both index scratch bytes are dead and
disjoint from source storage and the image, the full-width form subtracts
`i` from `8*i` with borrow before adding the base once. It leaves
`$AE/$AF` untouched. These rules leave ordered field operations untouched.
Adjacent reads may skip an identical setup only if both pairs and the
index agree, the next read defines A/N/Z and C/V are dead. Replay these
proofs against final physical placement.

Post-home block-local base reuse requires exact resident pointer provenance,
unchanged source cells and pair bytes, and dead removed register/flag effects.
Unknown writes, calls and machine barriers invalidate the fact. Final placement
must exclude source cells overwritten by preparing the pointer pair.
The record-base proof hook obtains typed storage addresses from the converged
emission layout, including deferred storage and final homes; provisional
materialization addresses cannot establish its alias guarantees. Complete pair
facts distinguish constants from current memory-byte dependencies. An ordinary
direct write preserves only physically disjoint facts; unknown writes remain
barriers. An optional bounded indirect-write proof requires the complete
destination address and footprint and cannot follow a pointer type alone.
Proofs name the routine, generation and operation site and are independently
replayed before selection. A changed final placement invalidates an earlier
alias proof. These facts alone do not enable a rewrite or change memory effects.
Optimized selection replaces a redundant complete setup with its original high
byte load. This retains A/Z/N, including callee exit facts already consumed by
caller optimization, and preserves all pointee accesses. The transaction driver
checks generation and dependencies; final emission checks code/home/image and
zero-page budgets and rebuilds the alias proofs against the proposed placement.
Selection runs after completed inlining and home selection, comparing the same
feature-off materialized program. Original frames and reservations stay exact.
Indirect BYTE and direct-to-indirect WORD stores can preserve a base only when
the complete destination lies inside a compiler-owned data allocation from
final placement. A numeric RAM address alone is insufficient: it may name
instructions or foreign memory. Source bytes, pointer-pair bytes, implicit
pair clobbers and both WORD destination lanes are checked independently.
RHS capture and original store order remain executable and unchanged.
The initial owned-data proof uses the common Atari RAM window `$0400–$7FFF`;
cartridge, ROM and hardware windows cannot certify a mutable source or write.
Parameter origins start unknown at every block entry. Complete explicit stores
inside the block may establish an address into owned data. A partial assignment
does not bound the other lane. Private ABI storage and a direct-call census do
not prove closed entry, so caller-only bounds are not propagated to callees.
Canonical parameter carriers may feed plain or constant-index preparation only
when block-local capture, register availability and intervening physical write
ranges prove the bytes still equal their parameter homes. The high byte must
survive low-byte computation. Canonical stores and public result homes remain
part of the ABI; this proof never licenses repeating an indirect field read.

A separate final pointer-retention family extends residence across direct calls
and CFG edges. A pair holding a captured value and a later reevaluation of its
source cells are distinct facts. Complete low/high equality is required before
removing two setup stores; the original ordinary producers remain whenever A
or N/Z is live. Existing A/X/Y placement can supply either byte. Unknown values
do not establish equality. Hardware/volatile reads remain observable; retained
zero-page reads do not become permission to delete absolute reads.

While reconstructing the block prefix for a redundant setup, a native
byte `ADC` or `SBC` may preserve known memory origins. Require A as both
input and output and one direct `PointerCell(Global)` read. Check the
offset against the placed extent and add it to the base without wrap.
The byte must lie in zero page. Addition takes clear or incoming carry,
subtraction takes set or incoming carry. Invalidate the previous A value.
Keep the read, its order, carry and all flag effects. The operand acquires
no reusable value or ordinary-memory status.

This [exception](archive/implementation-plans/mir6502/MIR6502_POINTER_RETENTION_ZP_READ_IMPLEMENTATION_PLAN.md)
does not apply to a helper, implicit pair write, indirect, volatile,
opaque, hardware or raw absolute access. Use normal invalidation for
writes and calls, normal transfer through the candidate itself and
unchanged facts at CFG edges. Repeat the proof with the candidate map.

An assigned pointer home may replace a scratch copy at a byte access when
both physical lanes match the owned frame, are consecutive within ZP and
survive through the operand. The removed scratch definition must die at
the access. When an opaque observer could inspect scratch, require a
complete independent overwrite before any such observation. The direct
operand reads the pointer at each use. A write through it may change
either lane before the next access. Combining two reads at the same Y
requires dead private staging bytes and preserves the original read order.

Call preservation uses complete owner-qualified physical write footprints,
including transitive direct bodies, bounded machine summaries, ABI argument
placement and callee scratch. Unsupported results/arguments, recursion, helpers,
opaque bodies and unknown writes retain fallback. Preserving the pair does not
prove that source cells are unchanged, or that a saved private store is unread.
Unknown callee reads cannot justify removing observable captures.
Hardware/bank-switch accesses and unowned writes remain barriers even when an
instruction walk lists only their direct ISA effects. Flat indexed-read bases
are checked with the complete possible byte-index displacement in final RAM;
typed global bases are resolved even when only machine code references them.

CFG retention is forward must-agree dataflow over an immutable routine. Reachable
unknown entry is distinct from unreachable, and every predecessor must agree.
A backedge never proves initial residence. Indexed writes preserve facts only
when the entire possible Y footprint is inside one owned RAM allocation and
disjoint from their dependencies. Source/physical aliases and implicit pair
clobbers invalidate facts. Analysis rejects graphs beyond its admitted bounds.
One-time setup movement initially requires an entered constant-bound byte loop,
unchanged source values and dead changed entry state; unknown/zero-trip paths
retain their setup. Loop bounds, pointee accesses and final counters are unchanged.

An indexed-store region may replace a pair containing `base + byte_index` with
the same complete resident base and the index in Y. The original effective
address is preserved modulo 65536. Its exact-window proof checks source/result
aliases, the original operations and generation, and dead changed pair/Y/flags.
This representation change has a dedicated region plan; it does not weaken the
shared driver's removed-definition checks. All original pointee accesses remain.
Loading a direct byte index into Y may preserve the conversion result in A.
After a successful retention rewrite, a typed ABI-result reload is removable
only when the shared machine-value query proves exact A equality and the
structural exit-state proof establishes dead N/Z. Raw absolute readbacks retain
their original reads.

For the [shared-index byte copy](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses),
MIR6502 may use `(zp),Y` on ordinary pointers with unknown runtime
addresses. Its inherent preliminary and page-crossing reads are permitted.
Preserve the effective addresses, widths, access count and order of all
program operations. Keep volatile accesses and known hardware or bank-switch
references on their conservative paths, including through identified aliases.
Unknown pointer values alone require no RAM or page guard. This permission
does not establish pair stability, scratch ownership, bounds for reuse
or the safety of moving an access.

The optimized selector can delete both address setups when the resident
pairs still name the original operands and the same byte index reaches
both uses. Check each scratch lane against the original operations and
both layouts. A certified foreign home or a generated read with its own
complete pair setup need not observe the removed writes. Both scratch
pairs must be dead after the copy. Fetch both resident pointers again
on each iteration. Keeping the index in Y across iterations requires
the separate counter, liveness and cost checks.

A captured pair may also serve a complete byte operation through a
resident home. Between capture and the final store the selector permits
an independent Y setup and either a shifted byte payload or a masked
read and merge. All operand reads retain their order. The pair stays
unchanged through the last address read. The scratch copy must die there.
A staged index may become a direct Y load only with a private temporary,
a dead definition and dead A. Otherwise the staging store remains.

Changing-home promotion is independently costed after accepted retention.
Initially it admits one unexposed ordinary local word, initialized to owned
storage, in an entered bounded scan with unit updates and exclusive pair use.
Initial stores target the pair at their original point, updates advance the
pair, and the source home is reconstructed before every admitted exit consumer.
Physical aliases, frame exposure, intervening observers, competing pointers,
live changed exit state and incoming/self-aliasing parameter pointers retain
fallback. No closed-entry fact is inferred from a direct-call census.

These selectors run after earlier placement decisions with independent optimized
controls. Whole-program verification, published callee A facts, identical frames,
final code/home/image budgets and baseline-reference layout replay are mandatory.
Promotion failure retains accepted call/loop retention. All proofs are rebuilt
against the combined proposed callees and final physical layout. No allocation,
source-language rule, NIR form or public ABI is changed by these families.

The target analysis distinguishes an already captured pointer value from a
mutable pointer cell read at an access. Folding pure address arithmetic may
retain a captured value; it does not authorize repeating or moving the load
that produced it. Address uses name typed byte displacements, indexes/strides
and access widths, without source field names or SemIR lookups.

Removing a private word producer requires both byte lanes to share one
dominating definition and exactly one complete consumer, including all later
lane and CFG-edge uses. The pre-home rewrite context owns this proof.

Fused copy and arithmetic consumers must prove their complete indirect window.
Consumers without wide-offset preparation defer to general materialization.

An indirect Y window must contain every byte of an access. A word beginning at
offset 255 requires rebasing, and offset arithmetic preserves 16-bit wrap.
Dynamic folding needs a proven index bound, not an array's declared capacity;
an unrestricted byte index is bounded only by 255. Unknown aliases and effects
remain barriers to reloading mutable bases or reusing machine state.

## Purpose

MIR6502 exists to bridge the gap between normalized Action!-aware NIR and final
6502 emission.

NIR owns source-language meaning and normalized computation:

- typed values, places, temps, routines, blocks, and terminators;
- structured storage identity;
- call signatures and conservative effects;
- explicit loads, stores, casts, arithmetic, compares, calls, and branches;
- static data and machine-block references.

MIR6502 owns target strategy:

- byte and word expansion;
- local A/X/Y/flags use;
- ABI argument and result homes;
- zero-page and scratch-slot decisions;
- 6502 addressing-form selection;
- runtime-helper selection;
- compare/test/branch fusion;
- target-specific peepholes and local machine cleanup.

Constant 32-bit logical shifts legalize into ordinary word projections, shifts
and bitwise combinations. Counts of zero preserve the input; counts at least
32 produce zero. Dynamic counts retain the compiler-owned wide shift helper.
The inputs are captured NIR values, so projection does not repeat or remove
observable source loads or calls. Existing materialization owns byte selection
and removal of unused result lanes; NIR retains its typed 32-bit operation.

For constant shifts on byte or nibble boundaries (4, 8, 12, 16, 20, 24, or 28
bits), MIR6502 lowering projects captured input bytes directly. Byte-aligned
results use byte references and zero constants; nibble-aligned results combine
at most two independent byte shifts per output byte. Assemble the resulting
halves with the existing structured `MirValue::Word` form, avoiding full-word
staging and OR operations on known zero lanes. Compute each crossing nibble
before the main nibble so ordinary materialization can retain the latter in A
through the OR. No explicit physical-register dependency is introduced in raw
MIR. Other counts retain the existing word-shift strategies.

This is target legalization, also valid with peepholes disabled. It preserves
both full result words; ordinary use/liveness analysis owns removal of unused
bytes for narrow consumers. All explicit input loads and calls still occur
once in source order, including bytes that truncation or overshifting makes
irrelevant. Shared results, aliasing stores, and values live across calls keep
their normal storage and effect proofs. Signed inputs retain logical RSH
semantics. See [wide-shift validation](MIR6502_WIDE_SHIFT_COPY_REDUCTION.md).

The compiler-owned `Mult32` kernel is shared with the classic backend. It
selects 8, 16, 24 or 32 shift/add rounds from the captured multiplier's magnitude,
with an immediate zero result for a zero multiplier. Negating both operands
when the multiplier's top bit is set preserves the product modulo 2^32 for
all signed and unsigned inputs, including MIN. This is runtime helper strategy,
not a change to NIR multiplication semantics. Inputs remain at $82..$85/$C0..$C3,
result at $C4..$C7, scratch/clobbers remain $82..$87/$C0..$C7 and A/X/Y/P;
decimal mode is cleared and the stack is balanced on every return path.

For byte/word multiplier magnitudes, Mult32 also checks the captured left
operand's upper word. If it is zero or $FFFF, a 16x8 or 16x16 kernel rotates
the partial product right, keeps its high byte in A, and adds only the two
low multiplicand bytes on each set multiplier bit. An upper word of $FFFF
requires subtracting the unchanged multiplier from the product's upper word:
`(low16(a) - 65536) * b = low16(a) * b - (b << 16)` modulo 2^32.
The check admits signed values down to -65536 as well as unsigned words;
all four result bytes remain significant. This is a general runtime value
check, independent of source types, names, fixed-point scaling or inlining.

Other left operands retain the four-byte shift/add loops. For a byte/word
multiplier these shift only its retained bytes: width dispatch proves omitted
bytes zero, and LSR on the top retained byte introduces zero carry. The
24/32-round fallback retains the full multiplier shift. No table, additional
scratch, external dependency, source load or new helper ABI is introduced.

Wide comparisons against constants at the start or end of a low-lane range
use only the high lane: `x < K` / `x >= K` when K's low lane is zero, and
`x <= K` / `x > K` when it is all ones. Constant left operands reverse the
predicate before applying the same rule. This applies recursively to words
and bytes; equality and non-aligned bounds retain the necessary lower lanes.
The significant lane retains signed ordering. For a signed byte comparison,
XOR both sign bits with $80 and use the existing unsigned comparison form.
These choices consume captured values; they do not remove or re-order NIR
loads, volatile accesses or calls. In particular, a volatile wide input still
reads all four bytes even when only its highest byte decides the comparison.

Before comparison branch/value expansion, MIR6502 can collapse a contiguous
suffix of a comparison and private BYTE-temp copies into a comparison defining
the final branch condition directly. The analyzed operation rewrite preserves
the comparison's operands, predicate, width, signedness, and evaluation point.
Shared use/definition and reaching-definition facts must prove that every temp
in the chain has a single BYTE definition and precisely its expected use; reused
IDs, other lane/value uses, and uses on successors or backedges block selection.
The final result must be used only by this branch. Both outgoing edges must
have no arguments, and shared machine liveness must prove A/X/Y and arithmetic
flags dead on the successors. Machine liveness is computed lazily within the
same immutable pre-home snapshot.

Existing unsigned-byte and signed/unsigned-word branch selectors then consume
the comparison. Numeric results still materialize canonical BYTE 0/1 whenever
the proof fails or another consumer needs the value. The rewrite neither
crosses effects nor follows memory aliases, casts, Boolean expressions, or
cross-block copies. It uses the normal transaction/invalidation workflow and
is disabled with `enable_peepholes`; no NIR or emitter operation is added.

An unsigned BYTE comparison may also consume an adjacent addressed load in A
when the other operand is an earlier captured BYTE. The selected suffix keeps
that capture and all pointer producers, replaces only the loaded temp, and
reverses `capture <= loaded` to `loaded >= capture` or `capture > loaded` to
`loaded < capture`. The original addressed read stays at its original point.
A unique complete captured definition must reach the suffix, the loaded temp
must die there, and the condition must feed the branch exclusively. Shared
machine liveness requires changed register and flag state dead on successors.
The normal branch selector consumes the resulting carry condition. Selection
is controlled by `enable_captured_byte_comparisons` together with
`enable_peepholes`; the optimized configuration enables it.
Selection runs through the shared pre-home transaction driver before final
home and branch layout. If a routine has one legal capture and the same
branch already admits the five-operation dual-indirect BYTE plan, keep the
original reads for normal lowering. That pass checks the pointer pairs again
in the actual frame. Report this preference as
`captured-byte-compare-declined-dual-indirect`. Multiple captures and
indexed alternatives still go through layout costing.

Final costing compares each participating routine's code and ordinary homes
against its fallback, then checks the combined image and occupied zero page.
The same measurement covers both checks on an unchanged proposal. Restoring
any growing routine requires a fresh measurement of the surviving proposal.
Unknown cost or a failed trial retains the valid fallback.
See [comparison-result fusion](archive/implementation-plans/mir6502/MIR6502_COMPARE_BRANCH_FUSION_PLAN.md) and
[captured comparisons](archive/implementation-plans/mir6502/MIR6502_DIRECT_COMPARISONS_AND_FLAG_REUSE_PLAN.md)
for implementation and validation.

Emission owns concrete bytes and output mechanics:

- exact opcode selection and writing;
- label binding and patching;
- branch-distance repair or diagnostics;
- Atari load-file segment writing;
- source maps, listings, and proof hooks;
- tracked processor-state updates;
- raw data and machine-code barriers.

## Red Lines

MIR6502 must not recover missing facts by inspecting SemIR or parsing printed IR.
Verifier-clean NIR is the only semantic input.

MIR6502 must not contain executable source syntax:

- no expression summary strings;
- no unresolved symbol names as executable identity;
- no record field names instead of byte offsets;
- no array/index source syntax strings;
- no SemIR expression handles as hidden lowering side channels.

MIR6502 may keep display names only as diagnostics, comments, source maps, or
printer metadata. Display names may be non-optional for readability, but they are
never executable identity.

## MIR Phases

The MIR machine is intentionally phased. The first implementation should not
force all NIR operations directly into final 6502 instruction forms.

### Pre-materialization MIR

Pre-materialization MIR is the initial NIR lowering target.

It may contain:

- virtual MIR temps;
- abstract storage homes;
- word-width pseudo operations;
- compare results materialized as bool temps;
- direct references to MIR blocks and storage IDs;
- calls expressed through ABI plans rather than final byte sequences.

Examples:

```text
vt0:u8  = load.u8 local(x)
vt1:u16 = add.u16 local(a), #1
vt2:bool = cmp.lt.i16 vt1, #100
branch bool vt2, bb_then, bb_else
```

A branch should not duplicate compare operands. The compare fact has one owner:
either a `Compare` op result or a lowered flag-producing sequence.

### Pre-home selection

Start from one verified, resolved program per search. Build one ordinary
baseline, visit eligible inline groups, then visit the non-inline families
in the [selection order](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#a-single-pass-through-the-choices).
An evaluation has fixed lowering settings. It cannot start a second
search. Each nonempty batch can submit one proposal and, where allowed,
one reduced subset. A named refinement consumes its own slot. A conflict
between indirect copy expansion and scalar store removal can make the
two proposals compete on a common baseline.

Keep the selected source, settings, materialized program, measurements,
proof obligations and checkpoint together. Later edits must preserve or
revalidate earlier proofs. A failed trial preserves the complete winner.
A placement or product resume uses its authorized checkpoint and repeats
the layout-dependent work. Neither resumes pre-home search.

A trial can reuse the routine prefix from aggregate copy selection
through exposure of zero-extended binary inputs. This requires exact
typed routine, runtime, configuration, layout (including origin) and
private input facts. Opaque machine dependencies bypass reuse. Give
the trial an editable copy and merge the original ordered statistics.
Shared helper selection, callee analysis, cleanup, physical proofs and
verification remain outside this boundary. Entries expire with the
compilation. See the [reuse contract](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#first-reusable-work).

### Post-materialization MIR

Post-materialization MIR is closer to legal 6502 work, but it is still MIR, not
emitted assembly.

A placed ordinary byte load can split its offset between an A/X word
and an unsigned column in Y. The existing scale-one
`MaterializeIndexedAddress` adds A low and X high to the current
descriptor with carry, preserves Y and defines the complete pair.
`LiveIndirectIndexedY` consumes it once. Selection must prove the
discarded spill values, pair contents, Y and changed carry and overflow
unobservable on every exit. The typed load identity permits an indexed
preliminary read only for ordinary, nonvolatile origins.

A bounded alternative must re-establish the helper operands, accepted
guard edges and unchanged row at the placed use. Removing the invocation
requires a current provider binding and a read-before-definition proof
for every changed scratch lane, including any removed argument stores.
A separate call cannot supply a kill. Capture and arithmetic bodies can
use their invocation contracts only while every entry is accounted for.

A static row table contains two adjacent byte arrays of equal length.
The first contains low bytes, the second high bytes. X must be bounded
for both absolute indexed loads. Y may temporarily carry the high byte
through address preparation before the column load. Require dead X on
every successor in this case. Each linked layout must preserve the
complete data image, ordinary RAM placement and disjointness from
observable writes. See the [qualified forms](benchmarks/6502-row-products/compiler.md).

Runtime-helper selection may distinguish operand width from result width. In
particular, an unsigned byte multiply with a word consumer uses the target-owned
`MultB` contract: byte operands in A/X and the complete word result in A/X.
This decision is derived from typed MIR values, not from source syntax, and is
selected only when the chosen runtime makes the additional helper profitable.

The generated `MulByteShiftAdd { shift: q }` variant shares a body across
calls with the same trailing shift. Each call carries a typed
`MirMulFactor { literal: k, count: p }` satisfying
`k = (1 + 2^p) << q`, `1 <= p` and `p + q <= 7`. The captured byte goes in
A. The immediately preceding operation must set X to the literal count
`p` in the same block. Other helpers must carry no factor. The verifier
checks the count and selected implementation after binding. The product
returns in A/X with the same conservative scratch and flag effects as
`MultB`. Replacing a whole group additionally requires a physical proof
that callers cannot observe changed exit bytes `$82–$84` and `$86–$87`.

Optimized MIR6502 may replace independent multiplication of an unsigned
captured byte by a literal with typed shifts and one addition or
subtraction. The result remains a word unless the use/def proof covers
every discarded high lane. A removed zero extension must have no other
use. Preserve all source captures and all low-to-high carries or borrows.

With `enable_inline_byte_products`, at most one grouped proposal may
resume from the winning placement. Require the current default provider,
balanced stack and dead changed flags and Y at each replaced call. Prove
changed scratch unobservable in both images, including the argument
writes and extra workspace of a word multiply. The proof still applies
after the last helper disappears. Rebind the remaining helpers and
recheck their order, static data, placement and relocation. Only a
strictly smaller linked image may replace the winner. See the
[selection rules](MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_DESIGN.md#selection-and-cost).

It should contain:

- byte-expanded word operations;
- explicit carry/borrow dependencies for byte-lane `Add`/`Sub`;
- selected ABI homes;
- selected runtime helpers for expensive operations;
- selected addressing forms where known;
- flag-producing compare/test sequences where useful;
- explicit barriers around calls, raw data, machine blocks, and unknown effects.

Example word add after byte-lane expansion:

```text
vt0:u8 = load.u8 local(a).lo
vt1:u8 = add.u8 vt0, #1 carry_in=Clear
store.u8 local(a).lo, vt1
vt2:u8 = load.u8 local(a).hi
vt3:u8 = add.u8 vt2, #0 carry_in=FromPrevious
store.u8 local(a).hi, vt3
```

The final emission layer decides which exact opcodes write these operations.
MIR may contain carry-aware pseudo ops, but it should not become a complete
one-variant-per-6502-opcode pseudo ISA in the first implementation.

`CompareIndirectWords` is a selected unsigned relational operation over two
already prepared, distinct indirect pointer pairs. It is legal only for `<` and
`>=`; reversible `>` and `<=` relations must be normalized before selection.
Its low-byte `CMP` produces the carry/borrow input consumed by the high-byte
`SBC`, so no intervening operation may alter carry. Emission uses one shared Y
offset, increments it for the high lane, and therefore requires both
`offset` and `offset+1` to fit in Y. The operation cannot use scaled-Y
consumers: scale-two address construction must already have been incorporated
into each prepared pointer.

`BinaryDirectIndexedByte` is a post-home target operation for byte arithmetic
whose left operand and result are the accumulator. Its structured
`MirByteIndexedSource` admits only an absolute memory byte indexed by X or Y, or
a fixed-zero-page pointer pair indexed by Y. The indirect form reads both
pointer bytes, Y, and one unknown memory byte; it remains a conservative
indirect memory effect.

Selection must preserve the source read's ordering and prove that any
source-visible operation crossed by the rewrite is unaffected. Absolute
sources also prove that removed compiler homes cannot alias the indexed byte
range. Absolute operands permit addition with clear carry and ignored
carry-out. Absolute X also permits byte AND and OR with no carry input
and ignored carry output. They read A, X and the indexed byte, update A
and N/Z, and preserve C/V and both index registers. The absolute operand
retains its 16-bit addressing and relocation even for a low base.
Fixed indirect operands permit initialized addition or subtraction
and byte OR or XOR with no carry input and ignored carry output. OR and XOR
read A and Y, update A and N/Z, and preserve C/V and Y. Both pointer lanes
must be contiguous within ZP. The original source read precedes the second
read even for commutative operations. A store ends the proof for the next
access unless its entire footprint is disjoint from the pointer bytes.

A [guarded masked update](MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md)
may read the destination before the two table bytes within one iteration.
The three reads must commute on the selected map, including wrong-page
bus reads, pointer lanes and staging writes. Both tables retain their
relative order. The bitmap read and write retain their addresses and
order across every iteration. Each removed local must have a single
consumed read and no other physical observer. A sibling's captured
parameter can be discounted only with a verified complete entry capture,
no intervening call and an unexposed home. Recheck all proofs on replay.

### Pointer byte increment fusion

`OffsetPointerByIndirectBytePlusOne` is a selected post-home MIR6502 operation
for `(P + BYTE[P+offset] + 1) mod 65536`. Source and destination must be
disjoint, non-wrapping fixed zero-page pairs; the immediate Y offset fits a
byte and the consumer cannot retain a scaled index in Y. The verifier rejects
other placements and pre-home use. Existing unfused operations remain valid.

The operation establishes Y, reads source-low, performs one indirect byte read,
then reads source-high. It writes the complete destination and may repair its
high byte after incrementing the low byte in X. Its destination has no incoming
arithmetic dependency; an indirect alias can still observe its entry contents.
Effects retain that unknown read, both pointer-lane inputs, both destination
writes, A/X clobbers, the Y definition and C/N/Z/V clobbers. There is no stack
effect. Ordinary arithmetic uses the existing decimal-mode-clear invariant.

Selection must independently prove A/X and arithmetic flags dead, preserve
the incoming indirect-read prefix and account for removed intermediate scratch
definitions. Fixed pair preservation cannot justify removing parameter-home
reloads across a call. Emission receives this typed strategy and only writes
its carry chain and local repair branch. See the
[implementation plan](archive/implementation-plans/mir6502/MIR6502_POINTER_BYTE_CONSTANT_ARITHMETIC_PLAN.md).

Its selected effect projection includes unknown fixed-home reads. A bounded
old/new-operation certificate permits the entry-value read before any replaced
scratch definition; the general dependency check remains conservative for
opaque readers and mismatched operands. The transaction driver reconstructs
that proof at application. Final costing also preserves already-published
callee A results and X/Y preservation facts, so local liveness cannot break
earlier caller rewrites. Literal fixed pairs make physical alias replay
independent of ordinary code/data relocation; frames must remain identical.

`enable_pointer_byte_plus_one_fusion` enables final selection in the optimized
configuration and remains off in the conservative/default configuration.
Selection runs after preceding final selectors, preserves their published
callee facts and accepts only a strict final XEX saving without routine/home
growth. Missing proofs or unknown emission costs retain the baseline. The
[measured results](benchmarks/6502-pointer-byte-plus-one/README.md) qualify this
bounded `+1` form; other constants and consumers retain their existing paths.

### Context specific machine call writes

Pointer retention may refine an unknown leaf-machine write footprint using
the call's actual materialized A/X/Y and known scratch bytes. A bounded
forward analysis over typed machine bytes enumerates all reachable direct
writes and indirect-Y destinations. At joins, differing byte/flag values
become unknown; an unknown Y covers all 256 offsets, including zero-count
loops. No footprint is cached by callee ID without its actual inputs.

Every indirect destination must belong to an owned ordinary RAM allocation;
zero page, stack, hardware, code, wrapping addresses and missing placement
reject the proof. Reads must remain in the supported RAM address space.
Direct scratch writes are included in the footprint, so preservation of a
pair and preservation of the pointer homes it represents remain separate
requirements. Writing a pointer home invalidates the captured value's
availability even when the scratch pair itself is untouched.

The initial ISA subset admits leaf loads/stores, register transfers,
increments/decrements, immediate comparisons, flag branches, CLC/SEC/CLV,
NOP and one terminal RTS. Calls, stack-manipulation instructions, unknown
operands, arithmetic and indexed-X addressing retain the fallback. A branch
must have a definite prior definition of its input flag on every path;
helpers observing incoming flags retain the previous call barrier. The
analysis is bounded to 512 bytes and 4,096 worklist steps. It uses the existing
decoder and rejects unresolved machine names rather than interpreting source
strings. Nonzero relocation addends, high-byte relocations and byte operands
whose full storage address is outside zero page also retain the fallback;
the older flat decoder cannot certify those address projections. Ordinary
JSR/RTS stack traffic remains part of the call ABI; this
proof cannot certify stack-backed source homes or indirect destinations.

Existing resident-value, source-home, machine-state, transaction and final
physical replay checks own the actual setup removal. Callee bodies and input
constants are rebuilt for replay, frames remain allocated, and strict final
image savings remain required. `enable_bounded_call_pointer_retention` refines
the existing call-retention pass; disabling that parent pass also disables
this consumer. It does not establish a closed-entry or allocator-bounds
contract. See the [implementation plan](archive/implementation-plans/mir6502/MIR6502_BOUNDED_CALL_POINTER_RETENTION_PLAN.md).

### Pointer load sharing

An exact post-home schedule may share ordinary parameter/local pointer-byte
loads between `S+1` capture and a following offset-zero indirect byte read.
Retain both capture stores and both original-pointer scratch stores. Moving
the latter beside the first source loads removes two redundant loads only
when complete physical S/capture/pointer ranges are disjoint and ordinary RAM.
The terminal indirect read stays after complete setup and may alias those
cells; its address, value and single observation must remain equal.

The bounded transaction includes that terminal load so A/N/Z are restored.
The carry chain, C/V, X, Y and stack state remain equal at exit. The shared
driver revalidates a typed witness against its supplied physical map and the
exact old/new operations. Equal write counts alone do not prove store motion.
Final selection replays the proof against proposed layout, preserves published
callee exit facts and requires a strictly smaller XEX without routine/home or
storage growth. No executable MIR form or emission heuristic is added.
`enable_pointer_load_sharing` controls this schedule independently. Qualified
optimized configuration enables it; conservative/default remains off. See the
[implementation plan](archive/implementation-plans/mir6502/MIR6502_POINTER_LOAD_SHARING_PLAN.md) and
[measured applicability](benchmarks/6502-pointer-load-sharing/README.md).

### Argument setup A to X forwarding

A bounded post-home transaction can retain a stored byte in X through direct
argument setup: preserve `store H,A`, insert `Move X,A` and remove its later
`Load X,H`. The source producer is outside the window. H can be ordinary
parameter/local storage, an allocated private byte or a fixed backend staging
cell. Its store and every other operation remain in order with equal values.
No home, capture or ABI change follows from removing the ordinary RAM reload.

Selection proves H unchanged under complete physical write ranges, no incoming
X use and no gap read/clobber of X, including address operands. It separately
proves N/Z changes from inserting TAX and removing LDX unobservable. A preserved
tail definition can restore N/Z before any machine-call input; absent that,
complete scalar-entry facts are required. These include CFG liveness at entry,
with every nested call/helper/barrier treated as a flag observation; signature
and routine effects alone do not prove transitive inputs absent. A/C/V/Y/SP
stay unchanged. The call and its effects remain outside the mutation.

Shared typed witnesses cover both pointer load sharing and argument forwarding;
the driver reconstructs their proofs against its snapshot and supplied map.
The original restricted argument-staging path uses the same witness while
retaining its source/callee admission policy and final emitted sequence.
Final selection preserves published exits and storage, replays the proposed
layout and requires a strictly smaller XEX. `enable_argument_x_forwarding`
is enabled by `Mir6502Config::optimized()` and disabled by the conservative
default. See the [implementation plan](archive/implementation-plans/mir6502/MIR6502_ARGUMENT_X_FORWARDING_PLAN.md)
and [measured results](benchmarks/6502-argument-x-forwarding/README.md).

The optional `enable_argument_x_bitwise_forwarding` admits BYTE A AND/OR/XOR
with `ConstU8` in the unchanged gap, no carry input and ignored carry output.
Its typed witness records the basic or immediate-bitwise policy and driver
validation reconstructs that policy against current operations. Memory/WORD
operands and the tail vocabulary retain their previous paths. The earlier
restricted staging selector keeps its basic policy. The optimized default
enables this extension; the conservative default keeps it off. See the
[implementation plan](archive/implementation-plans/mir6502/MIR6502_ARGUMENT_X_BITWISE_PLAN.md) and
[measured results](benchmarks/6502-argument-x-bitwise/README.md).

### Callee entry flag requirements

MIR6502 analysis metadata can describe incoming C/N/Z/V observations as a
known mask or unknown. Entry proofs use certified definitions; conservative
flag clobbers and register self-moves do not kill an incoming dependency.
Definitions come from the central operation classifier, shared with ordinary
machine liveness and local cleanup. Nested uncertified calls, helpers and barriers
observe all flags under the conservative entry policy; certified acyclic calls
use the child's actual inputs. Machine-block eligibility stays closed. Incoming
masks establish neither incidental output flag values nor a weaker ABI
preservation contract.

Selected unsigned byte CMP/CPX/CPY comparisons establish C/N/Z and preserve V.
A flags-only comparison of X against a direct byte uses CPX. It reads X and
the byte once, preserving A, X and Y. Both fixed zero-page and absolute
addresses are supported. Output-relative references retain the full
relocatable operand. Comparing Y against direct memory still transfers
Y to A first. Immediate CPX and CPY preserve A.

For A equality/inequality with zero, emission may reuse existing N/Z instead of
executing CMP: N/Z have the comparison postcondition, but C is only possibly
changed. Folded Boolean compares establish A and N/Z, without guaranteeing C.
Unselected word recipes do not promise physical definitions; their selected
byte chains are analyzed after expansion. Reads of incoming carry remain reads
even when ADC/SBC/rotate also define carry. A definition on only one CFG arm
cannot discharge another arm's incoming flags. Layout-dependent packed-REAL
copies only possibly change X because their forward-overlap path is unrolled.

`enable_precise_callee_entry_flags` permits additional late argument-X
admissions when only N/Z are unobserved. The optimized configuration enables
it; the conservative default keeps it off. The coarse all-flags answer is the
all-bits projection of the same eligible entry analysis. A typed
witness records the target, requested bits and immutable callee body; driver
reconstruction checks the supplied snapshot and final replay uses proposed
callee facts. Consumed input bits and published output facts must survive the
combined proposal. See the [implementation plan](archive/implementation-plans/mir6502/MIR6502_CALLEE_ENTRY_FLAG_SUMMARIES_PLAN.md)
and [measured results](benchmarks/6502-callee-entry-flags/README.md).

### Post-home private-byte definitions

At the post-home and pre-emission boundaries, every reachable read of a
compiler-private spill or virtual zero-page byte must have a definition on
every path from routine entry. Allocation alone is not initialization. This
includes address bases, indexes, pointer-pair lanes, and Boolean condition
spills. Virtual allocations have byte-offset identities; their pointer pairs
are checked before conversion to fixed physical consumers. Initialization
recognizes adjacent allocated byte slots and explicit fixed-pair setup of
those private bytes; unknown writes do not initialize their aliases.

The shared forward home-definition analysis tracks a possible undefined entry
value as well as concrete definitions. Joins preserve that possibility, and
loop backedges cannot initialize a first-iteration read. Reads precede writes
within an operation. Structured helper results and compare-to-temp spill
writes count as definitions; unknown may-writes do not. Source storage and
externally supplied fixed ABI homes are outside this initialization contract.
Diagnostics identify routine, block, operation/terminator, and private byte.

### Pre-emission MIR

Pre-emission MIR is the final checked subset of post-materialization MIR.

It should contain:

- no unsupported pseudo ops;
- no unresolved storage or label references;
- no unassigned virtual temps;
- no unresolved helper selections;
- no abstract compare conditions;
- no raw data or machine-code boundary without an effect barrier;
- only ordinary instruction work expressible through tracked emission helpers.

## Core Program Shape

Recommended Rust-like shape:

```rust
pub struct MirProgram {
    pub statics: Vec<MirStatic>,
    pub globals: Vec<MirGlobal>,
    pub routines: Vec<MirRoutine>,
    pub runtime_helpers: Vec<MirRuntimeHelperDecl>,
}

pub struct MirRoutine {
    pub id: RoutineId,
    pub name: String,
    pub abi: MirRoutineAbi,
    pub frame: MirFrame,
    pub temps: Vec<MirTemp>,
    pub blocks: Vec<MirBlock>,
    pub effects: MirEffects,
}

pub struct MirBlock {
    pub id: MirBlockId,
    pub label: String,
    pub ops: Vec<MirOp>,
    pub terminator: MirTerminator,
}
```

Routine names and block labels are display metadata. Stable IDs are executable
identity.

Global initializers retain the structured NIR array fact needed by target
layout: element size, optional declared length, pointer-backed status, and any
explicit address initializer. MIR6502 layout may use those facts to place
uninitialized sized array backing in deferred storage; it must not infer array
identity from a display `kind` string.

Initialized data also retains literal bytes plus low-byte, high-byte, and
word-address relocation records. MIR6502 translates NIR targets to MIR storage
and routine IDs without consulting SemIR. Emission resolves storage targets
only after final object layout, resolves array identities to element backing
rather than descriptor cells, and leaves forward routine targets as normal
label fixups. A relocation reference makes a local or parameter home
address-observable, so ABI/home-elision passes must preserve that home.

Splitting a global or static address for executable pointer materialization
retains its storage identity in low/high `StorageAddrByte` operands. Immediate
loads and additions then emit the corresponding relocations when placement is
output-relative. Fixed-address storage remains absolute, even when its numeric
address falls inside the emitted segment. Byte selection occurs after rebasing
the full address, preserving carries into the high byte.

Foreign-code routine relocations use the NIR routine ID and its placement fact.
MIR lowering resolves an absolute routine placement to an absolute machine
target for both inline assembly and structured machine blocks. Relocatable
routine targets retain IDs for rebasing and final label fixups. A fixed entry
must never resolve to an emitted parameter-capture stub or acquire an
output-relative relocation; full addresses, byte selectors and addends obey
the same rule. MIR needs no SemIR lookup to distinguish these targets.

Block order is a layout hint, not semantic identity. MIR passes may preserve or
adjust order for readability and branch locality. Emission remains responsible
for final label binding, branch patching, and long-branch repair or diagnostics.

## Frame And Storage Layout

`MirFrame` is the routine-local target layout record.

```rust
pub struct MirFrame {
    pub params: Vec<MirStorageSlot>,
    pub locals: Vec<MirStorageSlot>,
    pub spills: Vec<MirStorageSlot>,
    pub virtual_zero_page: Vec<MirZpSlot>,
    pub fixed_zero_page: Vec<MirFixedZpSlot>,
}

pub struct MirStorageSlot {
    pub purpose: MirStoragePurpose,
    pub id: MirStorageId,
    pub width: MirWidth,
    pub base: MirStorageBase,
    pub offset: u16,
    pub mutable: bool,
}

pub enum MirStorageBase {
    Param(ParamId),
    ParamAbiOnly(ParamId),
    Local(LocalId),
    Spill(MirSpillId),
    Global(GlobalId),
    Static(StaticId),
    Absolute(u16),
}
```

Rules:

- Scalar argument-capture and pattern-binding provenance is retained by local ID.
  It requires ordinary uninitialized scalar storage and supplies no alias or
  reentry exemption.
- MIR6502 accepts only NIR routines with `ClassicStatic` activation. It maps
  their parameters and ordinary locals to the established fixed per-routine
  homes. `NativeReentrant` is rejected before home selection; supporting it
  would require a separately specified native 6502 ABI rather than silently
  reusing static cells.
- NIR stable IDs remain the source of identity for params, locals, globals,
  statics, and routines.
- MIR may assign target storage homes, but it must not resolve names through
  SemIR or source strings.
- An optional MIR6502 parameter binding table separates formal identity from
  working placement. When present it covers every parameter and is authoritative
  for planning and emitted layout: only `Inline` allocates ordinary frame bytes;
  a reserved ZP binding resolves to its real address, and register/absent bindings
  have no address. `MirParamHome::Lanes(Vec<MirParamLane>)` represents mixed
  BYTE/WORD placement in low/high order; each lane is `Reg` or `ZeroPage`.
  Binding normalization and canonical argument normalization share this lane
  vocabulary and width checks. A mixed word has no whole-object address: scalar
  memory references resolve byte by byte, and pointer consumers require two
  adjacent memory lanes. Maps publish actual one-byte fragments as `name+offset`;
  register lanes produce no storage symbol. Physical ownership, final allocation
  certificates, and trace layout observations retain the same fragments. Conflicting legacy ABI-only metadata, malformed lanes/pairs,
  missing bindings, exposed-home relocation, source-storage overlap, and residual
  post-home memory uses of register/absent parameters are rejected. Legacy
  parameter remappers do not operate on bound routines. Optimized executable
  selection retains the pre-capture checkpoint. Each placement trial keeps
  the complete entering input and executable together for exact fallback.
  The [home selector](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#cost-rollback-and-preservation)
  defines the staged order and when a single combined trial may replace it.
  Each continuation has its own [callee scope](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#initial-hardening-boundary).
  Retrying the core tail spends no additional placement trial.
  Register candidates use canonical entry
  lanes and existing flag-aware consumer proofs. ZP candidates reserve complete
  objects before temporary allocation; source globals, absolute locals, numeric
  accesses, and wrapping source ranges take precedence. Expanded CFG liveness
  treats only logical parameter writes as parameter definitions: an overlapping
  scratch/result write cannot kill its own safety obligation. Direct and dual
  pointer consumers resolve resident pairs through the binding; their rewrite
  effect checks require exact source-pair agreement. Comparison staging cannot
  overwrite another resident pair. Pointer-reading candidates currently retain
  legacy placement for non-immediate word arithmetic. Acceptance requires
  successful proofs, the same routine-ID inventory and a strictly smaller
  packaged image. Individual routine growth is diagnostic.
  Historical materialized-MIR dumps precede this final executable selection;
  the final pre-emission trace records accepted bindings. See the
  [parameter home design](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md).
- A bound wrapper may carry `MirParamHandoff { target, argument_bytes }`.
  This is a revalidated terminal-consumption boundary, not permission to keep
  arbitrary values across calls. The verifier reconstructs the unique direct
  call followed by a void return, checks its canonical argument window and
  current callee entry obligations, and rejects earlier barriers or later uses.
  Argument reads precede invocation clobbers. Every protected ZP byte is treated
  as potentially clobbered by invocation; safety requires it dead afterwards.
  Setup writes still cannot kill their own parameter-liveness obligation.
  Discovery facts own their original routine/callee bodies and global placement
  dependencies; expansion never reuses their original instruction indices.
  Shared callee entry analysis distinguishes fixed-byte reads before overwrite
  from the callee's complete write footprint, and tracks C/N/Z/V independently
  through supported machine control flow. Unknown entry observations fail closed.
  A resident parameter pair may feed a byte dereference and terminal call through
  the existing parameter-consumer rewrite. Both word definitions and all uses
  must be proved; intervening source writes reject the rewrite. Pointee reads
  retain their original order. Canonical call normalization and pointer consumers
  resolve the same binding, allowing fixed-slot identity transfers to disappear.
- `MirZpSlot` is abstract/virtual until a zero-page allocation pass maps it to a
  concrete address.
- Fixed ABI zero-page locations must use a separate fixed form so they cannot be
  confused with allocatable zero-page temps.
- In legacy frames, `Param(ParamId)` denotes a physical parameter home. In
  bound frames it retains logical identity; the binding decides whether it has
  inline storage, a fixed ZP address, or no address. Typed memory references may
  survive only for bindings that actually have memory.
- `ParamAbiOnly(ParamId)` retains the formal's signature and direct-register ABI
  position after its private, write-only home has been proven unnecessary. It
  consumes no storage, has no storage symbol or address, and verifier-clean
  post-home MIR must not reference it as memory.
- Parameter-home elision is permitted only for ordinary internal Action ABI
  entries after a whole-routine effect query proves that the home has no read,
  address use, or non-store access. Entry capture and later ordinary stores may
  then be deleted together with the home. System-address and current-location
  entries remain ABI-observable and retain physical parameter homes. Machine
  blocks, address escape, opaque effects, or any residual non-store access also
  require the physical home.

## Width Model

MIR6502 should make byte and word work explicit.

```rust
pub enum MirWidth {
    Byte,
    Word,
}
```

Pre-materialization MIR may use `MirWidth::Word` on pseudo operations.
Post-materialization MIR should prefer explicit byte lanes for operations that
are ready for emission.

For post-materialization word values, use explicit low/high byte locations:

```rust
pub struct MirWordValue {
    pub lo: MirValue,
    pub hi: MirValue,
}

pub struct MirWordDef {
    pub lo: MirDef,
    pub hi: MirDef,
}
```

This avoids hiding 6502 byte order and carry behavior inside a generic word
location after materialization.

## Register And Flag Model

MIR6502 may mention physical 6502 resources when a target decision has been made.

```rust
pub enum MirReg {
    A,
    X,
    Y,
}

pub enum MirFlag {
    Z,
    N,
    C,
    V,
}
```

Pre-materialization MIR should avoid overcommitting to registers unless an ABI
or addressing mode requires it. Post-materialization MIR may use A/X/Y and flags
as explicit local resources.

There is no general register allocator in the first MIR implementation.
Materialization may assign A/X/Y locally for concrete sequences. A broader
allocator, if added later, should be a separate post-materialization pass.

A fixed-address volatile scalar read lowers to one `a =.b volatile-load`
per byte. The operand retains its absolute address or source-fixed global
identity. Each execution issues one ordered bus read and defines A, N and Z.
Word and 32-bit reads capture consecutive lanes from low to high. Optimization
must preserve the count and order even when a captured lane is dead.
Caller summaries use the operand's exact read footprint and the actual stores
that materialization introduces to capture live values.

A direct volatile byte store to a source-fixed address lowers to
`volatile-store.b destination, a`. Each execution issues exactly one
ordered store. Fixed zero-page RAM requires A and retains the exact
write footprint for private home analysis through native calls.
An absolute address above zero page permits X or Y after home assignment
when the selected register contains the requested byte. The absolute
forms encode as one three-byte instruction taking four cycles. They read
the selected register and preserve all CPU registers and flags.
Indexed, indirect, wider and unresolved volatile stores retain their
opaque ordering barriers.

All ordered stores invalidate memory-derived values and prevent memory
motion. An already captured byte can survive in a register. A subsequent
read of its source must still see any change. The [counted loop selector](../src/mir6502/materialize/cfg/table_indices.rs)
can change the input register with a proof bound to the current routine,
operation window, replacement and placed homes. It checks each write
against the original value at that point. Other rewrites must preserve
the ordered accesses unchanged. A known CPU effect at an absolute store
does not establish an entry contract for calls to that routine.

The pre-home demand analysis may forward a uniquely defined, uniquely used byte
`Load` directly through A to an immediate store, compare, unary operation, or
byte binary operation. The load stays at its original program point. At most
one adjacent compiler barrier may remain between the load and consumer; this is
the volatile-load shape, and the barrier emits no instruction. The rewrite must
not delete or duplicate the load. Calls, machine blocks, additional barriers,
intervening operations, cross-block uses, and consumers that cannot accept A
retain a materialized home.

Post-home machine-value analysis carries must-agree exact byte identities for
A, X, and Y across ordinary CFG edges. Identities include constants, direct
memory bytes, and directly indexed bytes paired with the exact index value that
was present at the read. `CompareDirectIndexedBytes` establishes its left
indexed operand in A because that is the value left by the emitted `LDA`/`CMP`
sequence. A late rewrite may remove a matching A/X/Y load only when its N/Z
result is dead and the source is safe to reread. Absolute hardware reads still
have a value identity so register-to-register copies can share the value, but
the reads themselves are never removed. Aliasing writes, unknown calls,
machine blocks, barriers, or disagreement at a CFG join invalidate the fact.

### SSA-lite memory equalities after home expansion

The existing byte-value environment may retain several equalities across a
direct write. `D = S` means D equals the **current** byte in S, rather than a
historical snapshot of S. A write invalidates an equality unless its byte range
is proved disjoint from both D and every memory dependency in the value key.
Register provenance naming a possibly overwritten byte is invalidated too;
unrelated constant provenance survives. Unknown stored values still invalidate
dependencies. A just-executed RAM byte copy may establish its own equality:
even if its two byte homes alias, the source was rewritten with its own value.
Exact self-copy equalities can be omitted.

This precision runs only after executable logical temps and block parameters
have been expanded into explicit home writes. Earlier scans retain their
existing coarse transfer. The proof uses declared ordinary scalar parameter,
local and spill objects, in-bounds byte ranges, and canonical local-alias
views. Separate declared objects are allocated separately by emission;
different view IDs alone do not prove disjointness. Missing, duplicate,
out-of-bounds, cyclic, initialized or unsupported views remain unknown.
Absolute memory, globals and fixed/virtual zero-page overlays do not acquire
new no-alias permission through this proof. Estimated materializer addresses
are never physical alias evidence.

Every routine generation rebuilds the storage views, including rewritten spill
IDs after coloring. Implicit home writes also invalidate dependencies. Unknown
effects, calls, helpers, machine blocks, barriers, indirect writes and
absolute-backed reads retain conservative invalidation. Existing single-copy
eligibility does not authorize keeping other facts across an unknown write.
At most 256 byte equalities are retained per environment; exhaustion drops
memory-dependent facts and disables further memory learning for that scan.

The environment follows the existing single-forward-predecessor chains only;
joins, backedges and cross-call propagation gain no precision. Existing typed
rewrite plans consume the equalities and enforce dependency, required-home,
register/flag liveness and generation checks. Existing cleanup may remove dead
compiler-private copies; source-visible stores and ordered accesses remain
observable. The sites report records the maximum retained fact count, while
accepted rewrite counts continue to come from the rewrite driver.

### Available-register direct stores

After home selection, MIR6502 may replace an adjacent byte `Move A <- X/Y;
Store direct <- A` or `Load A <- direct; Store direct <- A` with a single
direct store from A/X/Y. A load replacement requires an exact available byte
identity from shared machine-value analysis. Unknown incoming values are not
equal. The store retains its address, width, value and original position.
No source names, source syntax, pointer-pair template or emission-state cache
participates in selection.

Removing a load also requires independent permission to remove the read:
the source must be an ordinary compiler-controlled home with proven ordinary
RAM backing in the final physical map. Raw absolute, absolute-backed, hardware,
volatile, indirect and indexed reads remain observable. Logical identities do
not override physical aliases; writes invalidate overlapping facts and unknown
placement remains conservative. Calls, machine blocks and barriers keep their
existing invalidation and ordering rules.

The rewrite must preserve the final A and N/Z values by exact byte provenance,
or explicitly declare them changed and prove them dead with shared liveness.
C/V, X and Y are preserved. Dependencies, live exit state and verification are
checked through structural rewrite plans. Only one shrinking rewrite is applied
per immutable snapshot; facts and physical mappings are rebuilt before the next
decision. The initial operation count bounds this fixed point.

Newly dead private scratch definitions may be removed only with routine-wide
reaching-definition proofs and exclusion of separately named physical readers.
Successor, address, argument and terminator uses retain their definitions.
Source-visible parameter/local stores and ABI/pointer destinations remain.
Frame objects and zero-page reservations are retained.

This family runs as a final optimized-only transaction, controlled by
`enable_register_copy_forwarding` under `enable_peepholes`. Earlier placement
and inlining trials use the feature-off configuration. Acceptance requires
pre-emission verification, preserved published callee A results, unchanged
frames, a strictly smaller emitted image, and no growth in affected routines
or homes. All proofs are replayed from the complete baseline against the
proposed emitted layout, including reference identities removed by the trial.
Failure retains the complete baseline. No new NIR form or ABI rule is introduced.

### Counted-loop facts and latch selection

`mir6502::analysis::counted_loops` recognizes typed byte induction cycles from
stable MIR block and storage identities. Its result records the preheader,
header, body, latch, exit, induction home, initial value, normalized bound,
direction, step, signedness, entry-guard requirement, and whether the final
home may be read after exit. MIR6502 does not recover these facts from printed
labels or source syntax.

The first target selector accepts unit-step byte loops over compiler-controlled
RAM. A proven-entered head-tested loop may rotate its `INC`/`DEC` latch behind
the body. A descending inclusive loop with a representable `bound + 1` guard
may bypass its repeated header and replace the guarded `ADC #$FF`/store or
`SBC #1`/store update with a direct `DEC`; it reloads A only when machine
liveness proves the body consumes that value. Dynamic initial values retain
their entry header. The bottom-guarded form rejects a `$FF` lower bound because
its next guard constant is not representable in a byte. Absolute hardware
storage, volatile induction homes, signed loops, non-unit steps, and observable
machine flags retain the general CFG.

For an ending-at-zero loop whose constant initial value is at most `$7F`, a
stronger range proof may select `DEC/BPL`. Every body path must leave the
induction home untouched and free of unproved aliases. The terminal `DEC`
temporarily wraps zero to `$FF`; a compiler-created restoration block then uses
`INC` or stores zero when A must also be restored before routing through the
original guard. This preserves both the source-visible final zero and the exit
machine state. Countdown-to-one head-tested loops use the corresponding
`DEC/BNE` form when entry and liveness proofs permit it.

A head-tested unsigned byte loop with the exact guard `induction != $FF`, a
unit `DEC` latch, and a constant start in `0..=$80` may use `DEC/BPL` without a
restoration block. The branch observes the post-decrement value, so `$80` is
safe (`$80 -> $7F`) while `$81` is not. The terminal decrement naturally
stores the source-visible `$FF`. Selection requires a canonical natural loop,
dead incoming A/flags at the body and exit, and a body free of induction
writes, address aliases, calls, runtime helpers, machine blocks, and barriers.
Dynamic or initially `$FF` entries keep their entry guard; higher proven
entries retain the exact byte comparison.

The analysis also names the proven-entered inclusive unsigned range `255 TO
0 STEP -1` as a full-range descending byte shape. When its bottom guard
reloads the exact induction home immediately before `CMP #1`, the target may
remove both the repeated entry header and the comparison, place a direct
`DEC` latch immediately before the body, and branch back to it with `BNE` from
the zero flag produced by that reload. This executes the body for zero and
exits without decrementing zero, so an observable final induction value stays
zero and no restoration block is needed.

Selection requires byte/unsigned/unit-step facts, constant initial 255 and
bound zero, a canonical acyclic body without early exits, calls, barriers,
machine blocks, runtime helpers, or direct induction writes, and a strict
size win. A and all flags must be dead at body entry; C/Z/N must be dead at
normal exit. V may remain live there because both the removed `CMP` and the
retained `LDA` preserve it. The exact post-body reload observes any preceding
indirect write, so this rewrite does not weaken the global conservative alias
contract or assume that a pointer cannot name the induction home.

A later target-home selector may carry a proven-entered, head-tested byte
induction value in X or Y. The selected form uses `UpdateReg { Inc|Dec, X|Y }`
for the latch and compares the carrier directly against the constant bound.
The carrier must be dead on loop entry, remain unmodified on every loop path,
and win the MIR6502 size model after any required final writeback. Loads of the
induction home become register transfers; a directly indexed Y access may
become X-indexed only when a dominating load proves Y held that induction
value. The selector rejects noncanonical entries or exits, calls, barriers,
machine blocks, address-taken homes, unproved aliases, hardware-backed homes,
and conflicting register uses. When the final induction value may be read
after the loop, the canonical exit writes the carrier back before that read.

After pointer retention, a rotated ascending byte loop can already have
a direct first entry, one increment and a separate test block. The
[late counter selector](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md)
reconstructs that shape from current edges. It uses pre-placement address
control for the induction byte and checks physical aliases again on the
proposed layout. The body may consume the incoming column through A
only with a matching first entry and backedge. A scratch store can use Y
at the original site before a shared indirect read and update. When Y
is needed for two full address additions, X may supply A at each original
use. Losing incidental X preservation requires dead X at every affected
call, including forwarding callers, and no escaped entry. A conditional
body may use X for an absolute table read if Y dies after the read.
Both arms must preserve X and rejoin at the sole increment. A separate
table index may use X for a closed sequence of absolute reads with
direct stores when X is dead and the next Y definition supplies the
column. The column exit writes the normalized bound to the original home.

For a guarded row loop, an independent packed index may advance with
INX at the original increment and write back at row or nest exit.
Only Y resets and controls the inner test. The full nest requires X
to survive the row advance, including pointer carry. A live X result
blocks a changed exit value even when the routine already clobbers X.
This includes observations through callers that forward register state.
The memory increment remains available with either operand form.

In a fully entered zero-based nest, a staging store of Y to one
compiler ZP byte may instead write the final column (width minus one)
once. This requires an ordinary row counter, a single normal exit,
no intervening access or escape and disjoint physical lanes on the
current map. Uncertified sibling storage, ABI uses, raw observers and
explicit machine writes block movement. The entry store follows the
guard and precedes the row load that replaces A and N/Z. An exit store
must repeat the original row load and compare to restore machine state.
Keep the final physical value and leave scratch untouched on rejection.
A failed proof keeps the per-byte store and the independent X and
operand choices available.

The same target-owned analysis recognizes the otherwise overflow-sensitive
inclusive unsigned range `0 TO 255` as a distinct full-range shape. When all
loop paths preserve a free index register, MIR6502 may remove the always-true
header and memory latch and select `LDY #0` with `INY/BNE` (or the equivalent
X carrier when it wins the size model). The zero flag written by the register
increment is then the sole backedge condition. A normal exit writes `255` to
the induction home when its source-visible final value is observable; every
early `EXIT` edge writes the current carrier value before joining the original
exit. A staged store to an exact, disjoint static byte range may become direct
indexed storage, with required compiler scratch-pair state restored on a cold
normal-exit block rather than in the hot loop.

This full-range form requires stable direct storage, exact byte/unsigned/unit
step facts, a proven zero initial value, dead incoming body flags, and proofs
that the induction home is neither address-taken nor ambiguously aliased.
Calls, barriers, machine blocks, volatile or hardware storage, opaque indirect
accesses, conflicting carrier use, and noncanonical CFG edges retain the
overflow-safe general loop.

## Definitions, Values, Memory, And Addresses

MIR distinguishes definition sites, value operands, and memory/addressing sites.
This avoids treating memory as if it could directly receive pure operation
results.

### Definition sites

A definition site can receive the result of a pure MIR operation.

```rust
pub enum MirDef {
    VTemp(MirTempId),
    Reg(MirReg),
}
```

Rules:

- `Load`, `LoadImm`, `Unary`, `Binary`, `Compare` materialization, `Extend`,
  `Truncate`, and `LeaAddr` define `MirDef`s.
- Memory destinations are written through `Store`, not used as operation defs.
- Pre-emission MIR must not contain unassigned virtual temps.

### Value operands

Values are already materialized or materializable machine values.

```rust
pub enum MirValue {
    ConstU8(u8),
    ConstU16(u16),
    Def(MirDef),
    Word { lo: Box<MirValue>, hi: Box<MirValue> },
    StaticAddr(StaticId),
    GlobalAddr(GlobalId),
    RoutineAddr(RoutineId),
}
```

Rules:

- Constants are numeric and width-shaped.
- Address values are 16-bit values and should materialize as low/high bytes.
- Source literal text is never executable MIR semantics.

### Memory and addressing sites

`MirMem` describes memory that can be read or written. It is not a value by
itself.

```rust
pub enum MirMem {
    Absolute(u16),
    Static { id: StaticId, offset: u16 },
    Global { id: GlobalId, offset: u16 },
    Local { id: LocalId, offset: u16 },
    Param { id: ParamId, offset: u16 },
    Spill { id: MirSpillId, offset: u16 },
    ZeroPage(MirZpSlot),
    FixedZeroPage(MirFixedZpSlot),
}
```

`MirAddr` describes the address form selected for a load/store operation.

```rust
pub enum MirAddr {
    Direct(MirMem),
    Label(MirLabel),
    ZeroPageIndexedX { base: MirZpSlot },
    AbsoluteIndexedX { base: MirMem },
    AbsoluteIndexedY { base: MirMem },
    IndirectIndexedY { zp: MirZpSlot },
    FixedIndirectIndexedY { zp: MirFixedZpSlot },
    ComputedIndex { base: MirValue, index: MirValue, elem_size: u16, offset: u16 },
    PointerCell { ptr: MirMem, offset: u16 },
    PointerIndex { ptr: MirMem, index: MirValue, elem_size: u16, offset: u16 },
    Deref { ptr: MirValue, offset: u16 },
}
```

Rules:

- `MirMem` says what memory is being accessed.
- `MirAddr` says how the access will be addressed.
- Direct, indexed, pointer-cell, pointer-index, and dereference forms preserve
  structured NIR address facts until materialization.
- Do not add source-shaped address forms.
- `Field` lowering must already have a byte offset before MIR.
- `Index` lowering should use element size facts from NIR, not source syntax.
- NIR address-of accepts computed field/index places, not only direct storage.
  Direct storage retains `LeaAddr`; computed addresses use existing loads,
  typed word arithmetic and temps. A pointer-cell value is captured at the
  address operation, not reloaded at a later use after a call. Inline array
  decay is an address calculation, never a field-descriptor load.
- Scalar/REAL accesses retain the existing byte-scale selectors. Strides above
  255 expand through word arithmetic before selection rather than being
  truncated to the scale byte. Aggregate copies retain their own address
  preparation and complete byte-count contract.
- `ComputedIndex` bases such as `GlobalAddr`, `StaticAddr`, and storage-address
  byte pairs are addresses, not pointer cells. Materialization must not read
  the first element as a pointer. `PointerIndex` explicitly requests a pointer
  load, including for descriptor-backed arrays.
- Indexed-rewrite validation checks memory reads used in address setup before
  discarding carrier effects. They must come from original window inputs or
  transaction-written storage (private pointer scratch must be written before
  use). This bounded read-provenance check does not prove full effective-address
  equivalence; selectors remain responsible for preserving base, scale, and
  offset semantics.
- A byte index into directly allocated local, global, static, or absolute
  storage may select `AbsoluteIndexedX` or `AbsoluteIndexedY`. The storage ID
  remains authoritative until emission resolves its address. Pointer- and
  descriptor-backed arrays must retain an indirect address strategy.
- A byte `Load` into X may use `AbsoluteIndexedY` (`LDX abs,Y`, `$BE`).
  A byte load into Y may use `AbsoluteIndexedX` (`LDY abs,X`, `$BC`).
  Both read the index and one data byte, define the destination and N/Z,
  and preserve A, the index, C and V. Both encode a full 16-bit base with
  the original relocation, even below $0100. Each costs three bytes and
  four cycles plus one for a page crossing. Same-register indexed loads
  are invalid.
- [Static byte copies and masked updates](MIR6502_STATIC_BYTE_ARRAY_UPDATES_DESIGN.md)
  require an ordinary RAM span for every possible byte index and
  incidental bus read. Address selection keeps the original read/write
  order. Register reuse additionally requires that no intervening store
  can change the value being reused.
- Fused byte-value and byte-arithmetic stores may use Y alone for the index
  only when MIR proves that index is byte-sized. A byte element size does not
  prove a byte index: word indexes must contribute both lanes to the effective
  address, including page carries, before the byte result is stored.
- `Deref` lowering should materialize pointer values into an explicit address
  strategy, usually a zero-page pointer pair plus `Y` for indirect-indexed work.
- `AdvanceAddress` accepts any nonzero byte scale representable by the MIR form.
  Its index can contain stored byte/word lanes, just like
  `MaterializeIndexedAddress`; the operation consumes those lanes itself.
  Scale 1/2 retain their compact paths. Larger strides stage the index and use
  a costed binary shift/add encoding when it improves both bytes and cycles,
  with repeated word addition retained as a conservative fallback. The
  calculation wraps at 16 bits before updating the prepared pointer, matching
  MIR address arithmetic across page and `$FFFF` boundaries.
- Ordinary indirect-Y load/store offsets must fit in Y. Larger offsets (or a
  word spanning Y's end) require pointer advancement before byte accesses;
  verification must not permit silent low-byte truncation.
- Indexed pointer-staging elimination does not move pointer-source reads
  across unsummarized calls, machine blocks or barriers. Empty call-site
  effects are not a transitive known-callee preservation proof.

### Index-preserving indirect-Y consumers

MIR6502 owns three target-specific address consumers that retain an index in Y
between address materialization and the indirect access:

- `LiveIndirectIndexedY` consumes a complete prepared pair and the explicit
  current Y register. Its byte effective address is `(base + Y) mod 65536`;
  only offset zero and contiguous nonwrapping pair lanes are valid. Emission
  never reloads or adjusts Y. It reads
  both pair lanes and Y, reads memory, writes A and N/Z, and preserves Y.
  An unsigned `CompareIndirectBytes` may use two live consumers with offset
  zero and a flags destination: it emits the left LDA before the right CMP,
  reads both pair lanes and Y, writes A/C/N/Z and preserves Y. Mixed consumer
  kinds and Boolean destinations are rejected. Address construction, word
  access and stores cannot use this consumer.
  CFG must-initialization verifies both complete bases and Y on every entry
  path; a backedge alone cannot initialize a first iteration. Pair-lane writes,
  opaque effects and Y clobbers invalidate the corresponding state. Allocation
  and source-owned physical overlap remain separate final selection checks.

- `PagedIndirectIndexedY` is valid only for a scale-one word-sized index (the
  CARD-indexed case) into a statically addressable byte array. The pointer pair
  contains the effective address page, with a zero low byte, and Y contains the
  effective address low byte. Materialization must propagate any carry from an
  unaligned static base into the pointer high byte. Only access offset zero is
  valid because changing Y could wrap without carrying into the pointer page.
  Scale-one preparation writes pair.high then finishes with `LDA #0` and
  `STA pair.low`. A is zero, Z is set and N is clear. C and V keep the
  results of the high-byte addition. The adjacent offset-zero store from
  A can consume that result directly even for an unaligned base. Both
  scratch writes and the indirect store remain observable in order.
- `ScaledIndirectIndexedY` is valid only for a scale-two index. The pointer pair
  contains the base with the scale carry folded into its high byte, while Y
  contains the scaled low-byte index. It supports only byte offsets zero and
  one under the verifier's ordered-access protocol.

After a scale-one paged store, late cleanup may select the Y low-byte
input of `AddByteToWordMem` for the same index word. The default input
is memory. The Y form requires a fixed page-aligned base, coherent word
lanes and an adjacent matching pair. The guarded write range and pointer
writes must exclude both index bytes at selection and final replay.
The operation reads Y in place of its implicit low-byte read. It still
reads the addend, even if the addend aliases the destination. Both forms
clear carry, add, write low and increment high only on carry. The high
byte remains an input on either path. Subtraction always reads memory.

These consumers are MIR6502 addressing decisions. NIR continues to describe the
typed base, index, element size, and byte offset without encoding A/X/Y or a
6502 pointer-pair strategy. Pointer-backed and otherwise dynamic bases do not
qualify for the paged form and retain ordinary full-address materialization.

With bounded call pointer retention enabled, the backend can complete a
paged pointer immediately after its first byte read by saving Y into the low
byte of the existing pair. A terminal byte store with the same word index and
base can then reuse the pair with Y set to zero. The defining read must
dominate the store. All intervening paths, including those that skip the
store, must preserve the pair and index and leave the saved low byte
unobserved. The reviewed default `SYS.Plot` entry provides this guarantee for
application zero-page bytes outside its workspace. The final store requires
dead Y, flags and pointer scratch. The costed rewrite rechecks physical
aliases at the final layout. Source-home analysis reconstructs the retained
store's indexed destination and still requires the outgoing index bound.

## Carry And Borrow Model

Post-materialization byte-lane arithmetic must make carry behavior explicit.

```rust
pub enum MirCarryIn {
    Clear,
    Set,
    FromPrevious,
}

pub enum MirCarryOut {
    Ignore,
    Produce,
}
```

Rules:

- Pre-materialization word `Add`/`Sub` may omit carry fields.
- Post-materialization byte-width `Add` and `Sub` must carry explicit
  `carry_in` and `carry_out` facts.
- A low-byte add normally uses `carry_in=Clear` and `carry_out=Produce`.
- A high-byte add in the same chain normally uses `carry_in=FromPrevious`.
- A low-byte subtract normally uses `carry_in=Set` and `carry_out=Produce`,
  matching 6502 borrow convention.
- A byte `Lsh` or `Rsh` with `carry_in=FromPrevious` is a rotate through the
  carry produced by the preceding byte-lane shift. With no carry input it is a
  plain shift. `Clear` and `Set` are not valid shift inputs.
- The verifier should reject byte-lane add/sub chains whose carry dependency is
  implicit or impossible to preserve across intervening flag-clobbering ops.

### Destination-aware widened-byte shifts

Before generic word-shift expansion assigns an intermediate word home,
MIR6502 may consume a single-use unsigned byte extension shifted left by one
directly into a word store. The selected form shifts the byte in A, stores the
low lane, and derives the zero-extended high lane from the produced carry. A
following constant word add may join the same chain when its byte-lane carries
remain explicit.

This selection is valid only when routine-wide use/def proves that every
removed definition has no other consumer. The direct destination must be
ordinary non-volatile RAM, and a directly loaded source byte must not overlap
either destination lane. Hardware destinations, ambiguous aliases, signed
extensions, and unsupported consumers retain the general word path. This is a
MIR6502 destination strategy; NIR continues to carry the ordinary typed
`Extend`, `Lsh`, `Add`, and `Store` operations.

## Operation Families

MIR opcodes should be added by family. The initial enum should stay small and
stable enough for scalar lowering.

```rust
pub enum MirOp {
    LoadImm {
        dst: MirDef,
        value: u16,
        width: MirWidth,
    },
    Load {
        dst: MirDef,
        src: MirAddr,
        width: MirWidth,
    },
    Store {
        dst: MirAddr,
        src: MirValue,
        width: MirWidth,
    },
    Move {
        dst: MirDef,
        src: MirValue,
        width: MirWidth,
    },
    LeaAddr {
        dst: MirDef,
        target: MirMem,
        width: MirWidth,
    },
    Extend {
        dst: MirDef,
        src: MirValue,
        from_width: MirWidth,
        to_width: MirWidth,
        signed: bool,
    },
    Truncate {
        dst: MirDef,
        src: MirValue,
        from_width: MirWidth,
        to_width: MirWidth,
    },
    Unary {
        op: MirUnaryOp,
        dst: MirDef,
        src: MirValue,
        width: MirWidth,
    },
    Binary {
        op: MirBinaryOp,
        dst: MirDef,
        left: MirValue,
        right: MirValue,
        width: MirWidth,
        carry_in: Option<MirCarryIn>,
        carry_out: MirCarryOut,
    },
    Compare {
        dst: MirCondDest,
        op: MirCompareOp,
        left: MirValue,
        right: MirValue,
        width: MirWidth,
        signed: bool,
    },
    Call {
        target: MirCallTarget,
        abi: MirCallAbi,
        args: Vec<MirArgHome>,
        result: Option<MirResultHome>,
        effects: MirEffects,
    },
    RuntimeHelper {
        factor: Option<MirMulFactor>,
        helper: MirRuntimeHelper,
        args: Vec<MirArgHome>,
        result: Option<MirResultHome>,
        effects: MirEffects,
    },
    Barrier {
        effects: MirEffects,
    },
    MachineBlock {
        id: MachineBlockId,
        effects: MirEffects,
    },
}
```

Compare destinations are explicit:

```rust
pub enum MirCondDest {
    Temp(MirTempId),
    Flags,
}
```

Operator sets should initially mirror only target-meaningful NIR operations:

```rust
pub enum MirUnaryOp {
    Neg,
    BitNot,
}

pub enum MirBinaryOp {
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

pub enum MirCompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}
```

Rules:

- `Move` represents identity/copy; there is no separate identity unary op.
- Source-level logical-not should already be a bool compare or branch inversion
  by the time MIR is reached. If NIR still delivers logical-not, NIR-to-MIR
  lowering should expand it into compare/branch logic, not preserve it as a MIR
  unary op.
- NIR `Cast` lowers to `Extend`, `Truncate`, or `Move` depending on width and
  signedness.
- NIR `AddrOf` lowers to `LeaAddr` or direct address materialization.
- `Mul`, `Div`, `Mod`, and wide shifts may remain pseudo ops until helper
  selection.
- Byte and word `Add`, `Sub`, `And`, `Or`, and `Xor` should be the first expanded
  arithmetic families.
- Do not add one pseudo-op per source-language pattern.
- Add a new pseudo-op only when it represents a stable target-level decision that
  NIR should not know about and emission should not rediscover.

### Discarded-high arithmetic and constant products

The same sole-use, single-definition, immediately-following truncation proof
also narrows word Add/Sub/And/Or/Xor when only their low byte is stored. Their
low result depends only on the low input lanes. Operand loads remain intact;
the rewrite selects low lanes of already materialized integer temps/constants,
not pointer cells or memory operands. Live high results, explicit carry inputs
or outputs, and unknown operand widths block the rewrite. Division, remainder
and shifts are excluded; the wide divisor in `BYTE ==/ CARD` must survive.
NIR retains its correctly typed operation and explicit store cast throughout.
This extension currently requires an immediate byte-store consumer. Call
arguments keep their existing expression/truncation shape so early lane
projection does not defeat the richer argument selector or introduce spills.

An analyzed pre-home rewrite may narrow a word constant multiplication to byte
width when its single routine-wide use is the immediately following explicit
word-to-byte truncation. The initial proof requires a byte-derived operand, a
byte-sized power-of-two constant, one reaching product definition, ignored
carry output, and no complete-word or additional CFG use. Pointer-cell and
unknown-width operands remain on the word path.

The rewrite records the truncated destination as a proven low-only result for
the immediately following constant-multiply strength reducer. That proof
suppresses the usual synthetic high result of an Action byte multiply, allowing
the low lane to become a byte `Lsh`. With factor 32 this emits five `ASL`
instructions and no high-lane carry chain. Without the explicit proof, byte
multiplication retains its complete A:X result for word stores, word call
arguments, comparisons, and other full-width consumers.

### Adjacent direct byte indexing

MIR6502 may canonicalize `base[index + delta]` to
`(base + delta)[index]` for byte arrays in directly allocated storage. The
canonical form uses one Y index for adjacent accesses. A selected comparison is
represented explicitly:

```rust
CompareDirectIndexedBytes {
    dst: MirCondDest,
    op: MirCompareOp,
    left: MirMem,
    right: MirMem,
    index: MirReg,
    signed: bool,
}
```

The selector must require all of the following:

- both operands have the same direct storage base and byte index root;
- folded index additions are unsigned byte additions with known clear carry;
- address displacement arithmetic is checked rather than wrapping;
- a dominating unsigned guard proves `index <= 255 - max(delta)` and the index
  storage is unchanged on every path from that guard to the selected access;
- comparisons are unsigned, use a single flag test, and preserve operand order.

Emission lowers a selected comparison to the matching X- or Y-indexed
`LDA`/`CMP` pair. An adjacent same-array copy uses ordinary indexed `LDA`/`STA`.
The initial selector chooses Y; a later proven induction-carrier decision may
change it to X. If the no-wrap proof is unavailable, materialization must
retain the independent index computations so byte-index modulo behavior is
unchanged.

For a single direct byte load, a constant displacement can move into the
base under the same carry and no-wrap conditions. The selected guard edge
must be unavoidable on the way to the use. Check index writes along every
path, including any loop that can repeat the load without retesting the
guard. The original and displaced bases must have the same fixed high byte
so that a page crossing generates the same preliminary NMOS read. Preserve
the load at the original use, even when A still contains an earlier read.
Require the old Y, carry and overflow results to be dead after the load.

### Unsigned word comparisons at byte boundaries

After reducing a comparison to unsigned `<` or `>=`, a literal low byte of
`$FF` on the left or `$00` on the right makes a borrow impossible. For a
single-use branch, a complete ordinary word or fixed zero-page RAM word
permits omission of the low read. Volatile operations, indirect sources
and higher absolute addresses keep their reads. The high subtraction must
start with carry set. It may become a byte comparison when both exits
discard A and V. With decimal mode clear, `CMP` and `SEC` followed by
`SBC` agree on carry, zero and negative.

### Unsigned byte arithmetic stored as a word

When a byte operation feeds only an unsigned extension and the extended
value feeds only a direct word store, the selector may store the byte in A
and then zero the high lane. Both lanes must belong to one ordinary scalar.
Preserve the original input captures and carry convention. The result wraps
at byte width even if the operation produces a carry or borrow. Verify both
removed definitions and the outgoing machine state before assigning homes.

### Word expression stores through same-width moves

Before home allocation, the existing expression-store consumer may carry a
word Add/Sub expression through one or more word `Move` operations. These
moves include the MIR representation of bit-preserving integer/pointer casts;
the typed cast remains in NIR. The consumer retains the computation tree and
selects the existing low/high arithmetic stores directly into the destination.
No new NIR form, MIR opcode, allocation policy or public ABI is involved.

This extension requires a complete, non-wrapping fixed zero-page word
destination and pure input reads proved disjoint from it. Fixed zero-page
inputs use their exact ranges. Declared, in-bounds, uninitialized scalar local
and parameter roots are separated by emission's main-origin lower bound when
that origin is at least `$0100`; tentative per-object layout addresses do not
prove disjointness. Local alias views, initialized/descriptor frame views, ordinary global
or static inputs, unresolved/virtual destinations and origins inside zero page
do not gain permission through this narrow proof.

Both operand words must retain their captured values when the low result is
stored before the high-byte reads. Physical overlap therefore retains the
original staging, even when different global IDs denote the same bytes.
Explicit register inputs, indirect reads, hardware reads and unknown effects
are excluded. The producer window crosses no call, barrier or machine block.
Width-changing moves and narrowed stores retain their previous behavior.
Existing single-consumer checks and routine-wide removed-definition proofs
reject escaping results, and the existing rewrite driver enforces generation
and effect checks. There is no general word copy-propagation pass.

### Direct word load sharing

A post-home word-load-sharing transaction may replace exactly two consecutive
direct byte-lane copies of the same ordinary word with one low-byte load and
both low stores, followed by one high-byte load and both high stores. The
eight-operation original becomes six existing MIR operations; all four stores
and the low-before-high order within each destination remain.

The typed witness resolves complete, non-wrapping source and destination
footprints against the actual physical layout. All three pairs must be
disjoint. Ordinary parameter/local sources retain the existing backing
exclusions; ordinary global sources additionally need complete data ownership.
Destinations are ordinary complete words, owned compiler home bytes, or the
existing `$AA/$AB`, `$AC/$AD`, `$AE/$AF` pointer scratch pairs. Arbitrary absolute,
hardware, volatile and outgoing ABI storage cannot authorize this motion.
Execution-memory overlap, unresolved placement, partial words, intervening
operations and cross-block schedules reject the transaction.

The witness proves equal exit memory, A and N/Z, with X/Y/SP and all other
flags unchanged. It is revalidated at application against the current routine,
generation and physical map. This proof does not relax other rewrite families'
dependency checks. Final selection must replay from the unchanged baseline
with the combined proposal's placement and preserve frame/home capacities,
zero-page reservations and published callee facts. A strict final image saving
is required. There is no general memory scheduler or new executable MIR form.

### Branchless conditional constant selection

After counter and pointer selection, a byte AND on A with one set mask
bit may feed a fused equality or inequality test against zero. The actual
Z edges determine the constants `c0` and `c1`. Each private arm must load
one constant into A, issue the same typed byte store and jump to their
exclusive join. The rule requires `c0 XOR c1` to equal the mask. Keep
the AND, use A directly for a zero base, otherwise OR in a base with the
mask bit clear or XOR in a base with that bit set.

Direct stores require ordinary owned memory. An indirect store requires
the same byte offset and complete resident pointer pair under the current
bindings. It retains its original pointer reads, Y preparation and unknown
write effects. No memory access changes order. Carry must be dead at the
join because emission can omit the zero compare. Indirect selection
also requires dead N/Z there because emission can omit a Y reload.

Only adjacent arms with a saving on both paths qualify. The batch must
replay on the proposed physical map, preserve frames and callable facts,
and shrink the packaged image without growing an affected routine.
Subsequent placement changes must replay the original decisions.

### Destination-aware indirect word arithmetic

`IndirectWordCompound` is a post-selection MIR6502 operation for an alias-safe
word update through two prepared pointer pairs:

```rust
IndirectWordCompound {
    op: MirBinaryOp,
    target: MirAddressConsumer,
    source: MirAddressConsumer,
    offset: u16,
}
```

Its initial contract is deliberately narrow:

- only `Add` is accepted;
- target and source use distinct fixed zero-page pointer pairs;
- `$AE/$AF` is a third, disjoint compiler-reserved result pair;
- neither consumer may use scaled-Y addressing;
- `offset` and `offset + 1` must fit in a byte;
- both lanes of both inputs are read before either target lane is written;
- carry flows from the low-byte addition into the high-byte addition;
- result writes occur low lane first, then high lane;
- A, Y, flags, the fixed result scratch, and indirect memory effects are
  explicit in effect analysis.

The read-before-write rule makes identical pointers, one-byte source/target
overlap, and arbitrary runtime aliasing safe. Selection must prove the logical
destination is also one input and must reject the operation when its emitted
cost estimate is not smaller than the unfused sequence. `Sub` remains an
ordinary byte-lane sequence until its borrow schedule has equivalent runtime
coverage.

### Paired word arithmetic consumed by a comparison

A pre-home comparison selector may consume two adjacent pure word `Add`/`Sub`
producers directly when both definitions are single-use and the shared rewrite
proof shows that every removed definition is dead outside the window. The
selector must:

- evaluate both operations independently as modulo-16-bit carry/borrow chains;
- never replace `(x+k) op (y+k)` with `x op y`, because wrapping changes that
  relation;
- keep one result in the compiler-reserved `$AE/$AF` pair and the other in
  X/A, then branch from byte-comparison flags;
- normalize operand order only by an exact comparison reversal;
- reject effect barriers, unsafe source memory, fixed-scratch overlap, and
  multiple uses of either arithmetic result.

The fixed scratch is transient within the selected sequence. It must remain
explicit in MIR so zero-page reservation and effect analysis see the clobber.

### Alias-safe direct-word to indirect copy

`CopyDirectWordToIndirect` copies a word from ordinary compiler-owned storage
through one prepared destination pointer:

```rust
CopyDirectWordToIndirect {
    source: MirMem,
    destination: MirAddressConsumer,
    destination_offset: u16,
}
```

Its contract is:

- `source` is ordinary global, local, parameter, or spill storage, not absolute
  or hardware-backed memory;
- `destination` is an unscaled fixed zero-page pointer pair;
- `destination_offset` and its high lane fit in a byte;
- the source low and high lanes are both read before either indirect write;
- the destination low lane is written before its high lane;
- temporary stack staging is balanced and the stack pointer is restored;
- A, X, Y, flags, both source reads, the destination-pair reads, and the
  unknown indirect write are explicit in effect analysis.

Selection may therefore accept exact and one-byte overlap between source and
destination. Its post-home rewrite must prove A/X/Y/flags dead at the window
exit and must reject a nonpositive emitted-cost estimate.

### Alias-safe indirect byte range to fixed call homes

`CopyIndirectBytesToFixedZp` copies a bounded byte range through one prepared
pointer into consecutive fixed zero-page homes:

```rust
CopyIndirectBytesToFixedZp {
    source: MirAddressConsumer,
    source_offset: u16,
    destinations: Vec<MirFixedZpSlot>,
}
```

Its contract is:

- `source` is an unscaled fixed zero-page pointer pair;
- the operation contains two through eight consecutive destination homes;
- the complete source range fits in Y;
- every source byte is read and pushed before the first destination write;
- bytes are popped into the destinations in reverse stack order, preserving
  source-to-destination byte order;
- stack staging is balanced and restores the incoming stack pointer;
- A, Y, Z/N, the source-pair reads, the unknown indirect reads, and each exact
  fixed-ZP write are explicit in effect analysis.

The call-field selector uses this operation only for adjacent, nonoverlapping
word fields whose final homes are consumed by the immediately following call.
Any intervening argument load must be ordinary compiler-owned storage proven
disjoint from the fixed destination homes. This permits the source range to
alias the ABI homes themselves without changing argument evaluation.

## Terminators

MIR terminators are block-level control transfers.

```rust
pub enum MirTerminator {
    Jump(MirBlockId),
    Branch {
        cond: MirCond,
        then_block: MirBlockId,
        else_block: MirBlockId,
    },
    Return,
    Exit,
    Unreachable,
}
```

Rules:

- Terminator targets are block IDs, not strings.
- NIR fallthrough must be normalized to `Return(None)` or a documented NIR
  terminator before MIR lowering; MIR does not carry a separate `Fallthrough`.
- Pre-materialization branches should consume bool values produced by `Compare`
  or equivalent bool materialization.
- Post-materialization branches should prefer flag tests when a compare/test can
  feed the branch directly.
- Compare results that are used as ordinary values must still be materializable as
  `0` or `1` bytes.

## Condition Model

Conditions support both bool-value branches and flag-aware lowering without
duplicating compare operands.

```rust
pub enum MirCond {
    BoolValue(MirValue),
    FlagTest(MirFlagTest),
    FusedCompare {
        producer: MirOpRef,
        flag_test: MirFlagTest,
    },
}

pub enum MirFlagTest {
    ZSet,
    ZClear,
    CSet,
    CClear,
    NSet,
    NClear,
    VSet,
    VClear,
}
```

Rules:

- `MirCond` must not duplicate a full compare operation. The compare has one
  owner: a `MirOp::Compare` or an already-lowered flag-producing sequence.
- `BoolValue` is the ordinary pre-materialization branch form.
- `FlagTest` is the ordinary post-materialization branch form.
- `FusedCompare` references the current zero-based operation index in the
  branch's own block. The verifier requires a direct, direct indexed byte,
  indirect byte or indirect word compare with destination `Flags` that
  defines the tested flag. An intervening operation may not overwrite or
  clobber that flag. A load can preserve C while replacing N and Z.
- Every splice, compaction or block split must update the reference to
  the surviving producer. If a transform replaces the compare with an
  equivalent flag source, it must also rewrite the condition to a proven
  flag test. An out-of-range index or a slot naming another operation is
  invalid even when the branch would emit the same instruction.
- Multi-step word and signed comparisons may lower to a small MIR control-flow
  sequence rather than a single `FlagTest`.
- A signed word relation against zero may read only the high lane for `< 0` or
  `>= 0`. The `> 0` and `<= 0` forms must additionally test both lanes for
  zero, preserving the high-byte Z/N provenance across any empty intermediate
  block.

### Shared Boolean returns

Modern comparison results are BYTE 0 or 1. Bitwise AND and OR on these
values agree with conjunction and disjunction. Value operands remain
eager. Skipping a leaf requires a proof that it has no observable effect.
A truthy byte or an arbitrary mask is insufficient.

Before generic comparison value expansion, a complete contiguous tree of
unsigned byte comparisons against constants may share outcomes. Each
leaf must use the same stable byte. An adjacent load or a direct
`PointerCell` operand can read a compiler-controlled parameter, local or
ordinary scalar global. Require the exact storage identity and offset.
An already captured byte must have a unique definition reaching every
read. Keep its producer in place even when it performs a call or volatile
read. The tree may contain no indirect access, intervening effect,
observable read or escaping intermediate. Every bypassed computation has
one definition and exactly its expected use, counting edges and terminators.

Route AND to its next test on true and OR on false, in source order.
The consumer determines how the tree completes.

- **Direct return.** For a parameter tree ending in the exact scalar BYTE
  result store and `Return`, emit the normal constant result store and
  return on each exit. The declared ABI determines the slot.
- **Value.** Pass 0 or 1 to one byte block parameter defining the original
  root. Every original use must see this definition. Resume the suffix
  exactly once, including any public result store and caller result move.
- **Branch.** For an exclusive adjacent zero test and plain successor
  edges, target the original successors directly. Reverse them for equality
  with zero. Preserve existing branch fusion and call predicates.

Preserve each original entry ID, arguments and prefix. Check live machine
state at the split, including the suffix and successors. An ordering
fence passes live state through. A byte compare producing a branch
condition or an explicit carry-producing shift supplies its own condition.
Keep flag producers with their consumers, remap surviving fused producer
references and validate the reconstructed CFG and temp flow before
publishing the batch. A failed reconstruction leaves the routine unchanged.

Prefix reuse requires identical program-level input facts. Recheck local
proofs after inline expansion. A growth estimate can admit a trial only.
The linked size and timing rules still decide whether to retain a clone.
See the [design](MIR6502_GENERALIZED_BOOLEAN_LOWERING_DESIGN.md) and
[focused results](benchmarks/6502-boolean-lowering/README.md).

## ABI Model

MIR must make call homes explicit before emission.

```rust
pub struct MirCallAbi {
    pub params: Vec<MirArgHome>,
    pub result: Option<MirResultHome>,
    pub clobbers: MirRegisterSet,
    pub preserves: MirRegisterSet,
}

pub enum MirArgHome {
    Reg(MirReg),
    RegisterPair { lo: MirReg, hi: MirReg },
    ZeroPage(MirZpSlot),
    FixedZeroPage(MirFixedZpSlot),
    Absolute(u16),
    StackFrame { base: u16, offset: u16 },
}

pub enum MirResultHome {
    Reg(MirReg),
    RegisterPair { lo: MirReg, hi: MirReg },
    ZeroPage(MirZpSlot),
    FixedZeroPage(MirFixedZpSlot),
    Absolute(u16),
    ReturnSlot { offset: u16 },
}
```

Rules:

- Call lowering should be signature-driven.
- Argument packing should be planned in one place, not spread across source
  shapes.
- Opaque, OS, runtime, and unknown-effect calls are full barriers unless precise
  effects prove otherwise.
- Indirect calls must have typed 16-bit callable targets before MIR lowering.
- MIR carries both `clobbers` and `preserves` so NIR effect facts are not silently
  lost before ABI lowering and call scheduling decisions consume them.
- A call result may be consumed directly from a `ReturnSlot` only when the call
  and consumer are adjacent, the result definition has no other live use, and
  no intervening operation can overwrite the return bytes. Removing the
  logical result temp does not weaken the call's memory or machine effects.
- When a call result is first stored to ordinary compiler-owned storage, later
  same-block uses may be redirected to that canonical stored value before
  result-home selection. The reaching call definition must be unique, all uses
  must be inside the rewritten window, and no call, machine block, barrier,
  unknown write, or write to either destination lane may intervene. This
  forwarding enables the existing adjacent call-result/store selector; it does
  not make the destination store dead.
- For the canonical four-byte Action argument prefix, selected word arithmetic
  may write the first word directly to A:X or the second directly to Y:`$A3`.
  The scheduler must place the companion word afterward only when that cannot
  overwrite an unread source, and must preserve the low-lane carry or borrow
  through the high-lane operation.
- A zero-extended indexed BYTE feeding a canonical Action word argument may be
  loaded directly into its fixed-ZP low lane when the base is identified
  compiler-owned storage, the index reads only ordinary compiler-owned
  storage, and the complete producer group is single-use and source-ordered.
  Constant additions to an element-size-one index may become an indirect-load
  offset, preserving 16-bit wrap and page crossing without a transient word
  home.
- The Y low lane is evaluated in source order and staged temporarily in `$A3`;
  after all indexed address calculations have finished, it moves to Y and
  `$A3` is initialized as the zero-extension high lane. Fixed argument homes
  must be unique, disjoint from pointer scratch `$AC-$AF`, and absent from all
  retained address inputs. Absolute and arbitrary pointer-backed indexed loads,
  indirect calls, barriers, and reordered producer groups are ineligible.

### Callee entry analysis boundary

`MirCalleeEntryStage` is an explicit query and fact dependency. `PlannedCapture`
refers to the retained input before ABI capture; `ActualEntry` refers to the
operations now present at the entry, including any capture that survived cleanup.
Changing stages invalidates a fact even for an empty capture. The complete routine
(including its ABI declarations, bindings and CFG), machine payloads and absolute
global backings are also dependencies. Capture construction is centralized in
`abi/param_capture.rs`; materialization and prologue-matching cleanup share its
ordered description.

The verifier maps `PreMaterialization` to planned capture. Its production callers
are lowering/runtime resolution, upstream retained-input transformations, and
`resume_core` before `prepend_action_abi_param_prologue`. The checkpoint is saved
before that insertion. `PostHome`, `PostMaterialization` and `PreEmission` run
after insertion and use actual entry operations. These are caller-established
boundaries, independent of whether a binding exists or a prefix resembles stores.
A future verifier caller crossing this boundary must supply the appropriate phase
or introduce explicit provenance; it must not infer the stage from instructions.

`MirFrame::direct_parameter_abi` is an optional, complete declaration of finite
byte/word integer or pointer parameters with a scalar/void result. MIR lowering
copies this from verified NIR; the entry proof checks it against the current
frame. Missing, variadic, aggregate, wider or inconsistent declarations remain
unknown. The existing integer-only `scalar_signature` and separate entry-flag
and machine-callee contracts retain their meanings.

Each direct parameter is `Scalar(Byte/Word)` or `Pointer`; the latter certifies
a two-byte data-space pointer from verified NIR. Array-reference parameters keep
their Array storage class and are accepted at entry only with this explicit
pointer representation and matching width, size and capture metadata. A scalar
word descriptor does not certify an array or a same-size record. Both entry
stages and ABI observation inventory use the descriptor's physical width.
This entry fact does not admit array objects to ZP placement or change capture.

Emitted map signatures are diagnostic metadata, populated from verified NIR's
callable signature using the stable routine ID. They describe PROC/FUNC,
parameter types and widths, and result type and width independently of
optimization-only `scalar_signature`. Pointer and array-reference signatures
remain visible when that integer-only fact is absent. A generated/MIR-only
routine without source callable metadata has kind `UNKNOWN` and no claimed
source result type. These map fields never authorize a transformation or infer
a return type from stores to the ABI result area.

Planned entry analysis composes the shared ordered capture with the body before
running byte-definite memory and physical-state liveness. This slice certifies
plain A/X/Y stores, omitted homes, retained canonical registers and identity
fixed-slot lanes. A retained `$A3` remains an incoming byte. Memory-sourced
capture and SArgs are outside this slice: a pseudo Store alone does not describe
the hidden A and N/Z effects of their expansion. They retain unknown-contract
fallback. Actual entry analysis uses the operations present once, and final
verification can still reject a new requirement exposed by expansion.

Entry liveness excludes Return's implicit SP use, which belongs to the normal
balanced call/return convention. Rewrite liveness continues to keep that use.
Explicit stack reads and opaque effects remain dependencies. This distinction
does not change stack behavior or authorize stack manipulation.

## Captured word argument carriers

For an admitted scalar WORD/WORD/BYTE direct call, MIR6502 may retain the first
word's high byte in X through its remaining setup. A pre-home complete-lane
witness restricts the source shape. An independent post-home transaction
reconstructs the arithmetic capture and canonical five-byte call; source names
and old generation facts do not authorize the rewrite.

The initial carrier replaces a private `LDX high` reload with `TAX` immediately
after the unchanged high-byte store. Its bounded gap has only supported direct
byte loads, constants and fixed argument stores. X cannot be used or overwritten
there. Shared liveness checks the insertion's X/N/Z and the removed load's N/Z;
the unchanged final Y load establishes the same N/Z at the call. Final physical
mapping proves the captured byte survives every gap write. The low/high carry
chain, all source reads, stores, call arguments/results and frame layout remain
unchanged. This family does not delete capture stores or homes.

`enable_argument_staging_reduction` enables this optimized-only final selection.
Exact code/home/XEX cost, pre-emission verification and physical-placement replay
must accept the complete result. Failure retains the previous accepted program.
See the [argument staging plan](archive/implementation-plans/mir6502/MIR6502_ARGUMENT_STAGING_IMPLEMENTATION_PLAN.md).

## Scalar argument captures and pattern bindings

`MirStorageSlot::purpose` preserves verified NIR argument-capture and
pattern-binding provenance by local ID. It does not imply privacy, freshness,
single assignment, or freedom from reentry. The verifier requires ordinary,
uninitialized scalar local storage for either purpose. Names are debug data.

Before home allocation, BYTE/word capture loads may reuse the value of a
preceding complete store in the same block, within 32 operations. Constants
and uniquely defined virtual values are snapshots; immutable code/data address
constants also retain their relocation identities when forwarded. Live
registers and memory operands are not snapshots. A direct scalar load wholly
within an ordinary global preserves availability; its offset plus width must
fit the declared storage size without arithmetic overflow. The load remains
at its original evaluation point. Absolute/aliased globals, unknown identities,
out-of-bounds loads and global writes retain their barrier behavior. Calls,
barriers, indirect/absolute accesses, alias views and overlapping writes end
availability. Original evaluation, conversion and
validation points remain intact. Register/zero-page argument placement is
still owned by the existing ABI materializer.

Store deletion is a separate observation proof, including checked bounds for
every written byte. An unexposed frame may lose
an unread binding home only when every stored byte remains unobserved on all
successor paths until overwrite or return. Unknown effects retain the home;
an invalid-tag failure on a different CASE arm is not a successor of a matched
binding's initialization. Data relocations and frame-address exposure remain
independent blockers.

The bounded call extension (`enable_scalar_capture_call_elision`) admits an
acyclic direct callee graph only when existing summaries have exact reads and
writes and every named access is within an ordinary object in its owning
routine. Callee-local IDs are never compared with caller-local IDs. Calls with
opaque/OS/unknown effects, helpers, machine blocks, indirect accesses,
absolute/hardware memory, aliases and unbounded accesses remain barriers.
Argument/result placement must use registers or zero page; the callee summary
does not prove arbitrary absolute ABI homes safe. A candidate's stored-byte
lifetimes share a 512-operation budget. Each complete callee audit also has a
512-operation budget; call depth is capped at 16. Effects on other CASE arms
do not invalidate a proved lifetime.

A second, narrower proof removes stores while retaining their allocations:
every read in the complete MIR program must name storage directly, every call
must have its complete body in that census, and the candidate must have only
captured-value stores left. Indirect calls/reads, helpers, machine blocks and
barriers reject this proof. Absolute/hardware accesses and general pointer
writes also reject it; nonvolatile `CopyBytes` retains its explicit write-only
destination contract. Thus copies and static-frame layout retain their
storage, and reentry cannot introduce an unenumerated read. This does
not assume that a routine-static capture is private to an invocation.

The bounded pointer extension (`enable_scalar_capture_pointer_elision`)
independently removes capture stores while retaining their slots. It audits
complete routines and direct callees with actual bounded pointer arguments.
Object identities include the owning routine for locals and parameters;
checked singleton offsets and access widths must fit ordinary named objects.
Numeric/routine addresses, variable offsets, partial address lanes and
cross-block pointer values do not establish bounds. Pointer values require
complete preceding same-block definitions. Private pointer homes require
complete same-block transfers and a census excluding all other reads and
address exposure; their physical aliases must also be excluded.

Incoming pointer parameters are immutable facts, and all audited parameter
writes are unsupported. Canonical Action argument placement is mandatory;
more than four argument bytes are excluded because they require an SArgs
prologue. Scalar call results require proved scalar writes of every consumed
public return byte in each returning block after its last call. Coarse
unknown/opaque effects of complete direct Action calls may be narrowed by this
body audit; explicit OS/all-memory/region effects, unknown or indirect calls,
helpers, machine blocks, volatile copies, recursion, reentry, frame data
relocations and alias slots remain barriers. The complete audit has a shared
512-operation budget and at most 16 active routine frames.

This proof applies to the tentative program with the candidate stores removed;
no remaining read or write may touch those cells. Other routines retain their
previously accepted bodies during each initial proof, and the combined proposal
is audited again. Final physical checks in both layouts cover retained captures
and pointer homes, non-wrapping borrowed object extents outside the Atari
hardware window, and their separation from the candidate cells. Failure of any
proof or cost gate preserves earlier scalar optimizations. No effect annotations,
ABI transfers, source evaluation points, validation or allocations are changed
by this extension.

All deletion proofs require final physical exclusion of absolute addresses,
global aliases and local alias views, including views into a neighboring home.
Retained allocations are checked in both baseline and proposed
layouts. `enable_argument_capture_forwarding` and
`enable_pattern_binding_forwarding` are independent, enabled with peepholes.
Fully emitted costing requires a smaller image, no affected-routine code/home
growth, and no additional occupied zero-page bytes. One bounded rollback removes
growing routines before final remeasurement. Failure restores the original
program. The call extension is costed independently against the previously
accepted scalar result. It may combine otherwise cost-neutral load forwarding
with home deletion, but failure retains all earlier accepted savings. Reports
distinguish forwarded loads, removed stored/home bytes and
final cost/alias rejection. Already promoted NIR is unchanged.

## Whole-Record Copies

NIR `CopyBytes` lowers to a pre-home MIR6502 `CopyBytes` operation carrying the
two lowered addresses, verified extent, and volatile flags. This retains
aggregate identity until target-copy selection instead of requiring later
passes to reconstruct it from unrelated scalar operations. The operation is
rejected after materialization and can never reach emission unresolved.

Target selection keeps direct endpoints as constant-offset byte accesses. For
`ComputedIndex`, `PointerIndex`, `PointerCell`, and `Deref` endpoints whose byte
range fits indirect Y addressing, it prepares one fixed pointer for the source
phase and reuses it for every source lane. After all source lanes have been
staged, it may prepare the same fixed pointer pair for the destination phase
and reuse it for every store. A scaled endpoint therefore has one base
materialization and one address advance, not one per copied byte.

The general selected strategy and the correctness-first fallback load every
source lane into a distinct generated byte temporary before emitting any
destination store. Reusing already-normalized address and index values
preserves single evaluation, while staging the complete value makes
self-copies and arbitrary overlap safe. Volatile source and destination phases
retain explicit barriers around their respective memory operations. Address
forms or indirect offsets that cannot be represented exactly use the scalar
fallback.

This is intentionally a correctness-first target strategy. Later target
optimization may select a smaller directional loop when structured address
facts prove the ranges disjoint or establish a safe direction, but emission
must not infer aggregate semantics or alias facts on its own.

### Forwarding captured copy values

`MirStoragePurpose::AggregateCapture` preserves the verified NIR capture
provenance by local ID. The MIR verifier requires ordinary record local storage,
zero base offset, no scalar width and no load-time initializer. This purpose is
not a no-alias or invocation-private lifetime promise. It distinguishes generated
value captures from addressable source objects without consulting source names.

For nonvolatile copies of one through eight bytes from an ordinary local
object, MIR6502 may reuse the values of the most recent covering stores.
Every byte must be a constant or a uniquely defined virtual-temp lane, with
no intervening call, machine block, volatile/unknown read, or other memory
write. The bounded search may follow an unconditional unique predecessor;
joins, cycles and block arguments end the proof. It never substitutes a live
register or pointer-cell read for a captured value, and rejects destinations
that depend on live machine registers. Forwarding can continue through a
chain of snapshot copies: each round rechecks the modified routine and
strictly reduces the number of `CopyBytes` operations.

The rewrite keeps all original constructor stores and input evaluations,
prepares the destination once, and writes the captured bytes in ascending
order. All values are captured before the first destination write, so exposed
source storage, identical objects and either direction of overlap remain safe.
It neither removes CASE snapshots nor changes variant validation, tag
publication in the constructor, or the aggregate-call ABI. Tiny constant fill
selection may first expose explicit stores. An omitted constructor write
provides no byte to forward. Full coverage is still required for `CopyBytes`.

`enable_copy_value_forwarding` is enabled by default with peepholes. Selection
is accepted only after full materialization and emission show a smaller total
image, no growth in each affected routine's code or homes, and no additional
occupied zero-page bytes. Otherwise the original copies are materialized.
The report records `aggregate-copy-values-forwarded` or
`aggregate-copy-values-declined-final-cost`.

### Unobserved constructor stores

`enable_constructor_store_elision` enables an independent costed refinement
after captured-copy forwarding. A complete one-to-eight-byte aggregate capture
must have only bounded constant/virtual-value stores and one terminal, nonvolatile
whole-value transfer. The region may follow at most four unconditional unique
predecessors and 64 operations, accommodating selected tiny fills. Joins, loops,
block arguments, observable reads, calls and faults in the region reject it.
The original evaluations and destination writes retain their order and position.

The transfer must use an unchanged first word parameter whose complete direct
caller census supplies distinct, complete ordinary aggregate buffers. Escaped
or observable routine entries, unknown callers, frame-address/data exposure and
local alias views reject the proof. A hidden result pointer is not itself a
no-alias fact. Calls elsewhere in the producer require exact existing write
summaries and bounded checks of their writes in each owning routine; unknown,
recursive, pointer-writing or machine-code callees remain barriers. Every
removed store and admitted named read/write has checked in-object byte bounds.

Store elision initially retains allocated homes. Captures, incoming pointer homes and
caller result buffers undergo final absolute/global/local-alias exclusion in
both layouts. The fully emitted proposal must beat forwarding alone, without
affected-routine code/home growth or additional occupied zero page. Failure
restores the forwarding-only program. Reports distinguish observation and
destination proof rejection, removed stored bytes, retained home bytes, and
final cost/alias rejection. Existing overlap-safe forwarding remains available
when this stronger proof fails.

`enable_constructor_home_elision` adds a separate transaction after successful
store removal. It rechecks capture provenance, extent, executable/effect
references, local alias views and whole-frame address/data exposure before
removing any allocation. The original layout checks all protected bytes;
the proposed layout checks surviving incoming-pointer and caller-buffer homes.
The proposal must shrink the fully emitted store-only image, without increasing
affected routine code/homes or occupied zero page. A failed home proof or cost
check retains store-only savings. Reports distinguish removed and retained home
bytes. Both switches default on with copy-value forwarding and peepholes;
home elision depends on successful store elision.

`enable_constructor_payload_forwarding` adds a separately costed refinement
after successful store elision (with or without home elision). In a terminal
transfer already covered by the complete caller-buffer proof, a uniquely
defined byte/word load from an ordinary producer local or parameter can become
direct byte reads at its result stores. Up to eight uniquely defined,
width-preserving virtual moves may connect the load to its stores, including
pointer-to-CARD casts. All uses must be in that chain or the transfer.
The load and transfer must share a block, with at most 64
intervening operations, all inert virtual scalar preparation. Calls, writes,
pointer/global/absolute reads, faults, additional uses and ambiguous definitions
retain the capture. This changes only the placement of proven inert reads;
result store order and all effectful payload evaluations remain unchanged.

Every source lane has checked in-object bounds and joins the surviving
incoming-pointer and caller-buffer cells in physical alias checks against both
layouts. Address preparation must use the exact captured-copy transfer suffix.
The emitted proposal must shrink the previous image without growing affected
routine code/homes or occupied zero page. Rejection retains the earlier store
and home savings. The switch defaults on; reports count
`constructor-payload-bytes-forwarded` or
`constructor-payload-declined-cost-or-alias`. Ordinary overlap-safe copies keep
their captured inputs when the constructor's stronger destination proof fails.

### Direct aggregate assignment

The final-image selector may replace a single constant indexed byte store
through a proven local address with the corresponding direct store. Both
an adjacent saved-word reload and a forwarded address temporary are legal.
Keep all other uses of the address. This rule shares
`enable_tiny_constant_fills` with counted fills and can run independently
of copy forwarding.

Under `enable_copy_value_forwarding`, a whole nonvolatile copy from an
ordinary one-to-eight-byte `AggregateCapture` may use a fixed writable
global and checked offset. Require complete captured lanes, one basic
block and at most 64 preceding operations. Follow the actual destination
value, including an optional saved word with an unchanged reaching
definition. Emit the stores in ascending order at the original copy.
Keep old-value reads, payload computations, validation and faults in
place. The tag-last rule still applies to private construction.

Store elision and allocation elision have separate switches and proofs.
Only remove unobserved writes inside the matched region. Check remaining
uses across the routine, including terminators, address uses and structured
effects. Check aliases, initialization, machine and data references and
ABI roles before dropping a slot. Preserve the existing proof for terminal
transfers through a caller's result pointer.

The whole proposal competes with the current compiler after placement
and late layout. The selected artifact must shrink without growing any
affected procedure's code, inline homes or the occupied ZP set. Speed mode
requires conservative cycle bounds for each affected block. A missing
layout proof can trigger one weaker proposal for the batch. Neither
speculative output nor report replay can replace a verified control.
See [the paired measurements](benchmarks/6502-mr-robot-motion/DIRECT_ASSIGNMENT.md)
for assignment costs, full-image sizes and compilation work.

## Runtime Helpers

Known runtime helpers should be represented explicitly before emission.

```rust
pub enum MirRuntimeHelper {
    MulByte,
    MulByteShiftAdd { shift: u8 },
    Mul,
    Div,
    Mod,
    Lsh,
    Rsh,
    SArgs,
}

pub struct MirRuntimeHelperDecl {
    pub helper: MirRuntimeHelper,
    pub target: MirRuntimeHelperTarget,
    pub abi: MirCallAbi,
    pub effects: MirEffects,
}

pub enum MirRuntimeHelperTarget {
    KnownAbsolute(u16),
    RuntimeSymbol(String),
    Deferred,
}
```

Rules:

- Use the known-helper enum for helper selection.
- Helper declarations provide target addresses, variants, ABI facts, and effects
  when emission needs them.
- Unknown helper targets are allowed only before pre-emission MIR.
- Optimized Action entries capture argument frames of up to four bytes directly;
  larger frames use `SArgs` to bound callee-prologue size.

### Atari FPP target services

Native `REAL` arithmetic uses a distinct structured call target:

```rust
pub enum MirCallTarget {
    // Ordinary source/runtime call targets omitted.
    AtariFpp(MirAtariFppService),
}

pub enum MirAtariFppService {
    IntegerToFloat, // IFP   $D9AA
    FloatToInteger, // FPI   $D9D2
    Add,       // FADD  $DA66
    Subtract,  // FSUB  $DA60
    Multiply,  // FMULT $DADB
    Divide,    // FDIV  $DB28
}
```

These identities are fixed Atari OS services. They are neither source-level
routines nor Action cartridge/standalone runtime helpers, and standalone
linking leaves them unchanged. Maps and listings expose them as Atari OS ROM
dependencies; the existing runtime-binding record is output metadata only and
does not cause an embedded routine to be linked.

Before a service call, lowering copies all six left operand bytes into FR0
(`$D4`-`$D9`) and all six right operand bytes into FR1 (`$E0`-`$E5`). After the
call it copies all six FR0 bytes to the typed destination. `PackedRealCopy`
provides the directional direct transfer and complete indirect-source staging
described below, so assignment remains correct for supported aliases. Constant
integer promotions use the same exact Atari decimal codec as literals. Dynamic
integer conversion calls IFP/FPI, whose unsigned-word convention is adapted for
signed Action `INT` values. Sign state that must survive a call uses generated
frame storage rather than a register or virtual temp.

An adjacent, single-use compiler-owned REAL result may remain in FR0 instead of
round-tripping through its six-byte frame slot. A following left-hand consumer
uses FR0 directly. A following right-hand subtraction or division first copies
FR0 to FR1 and then stages the left operand in FR0; addition and multiplication
instead stage the other operand directly in FR1. The latter rewrite relies only
on those operations' commutativity. Target lowering applies these forms only
after structured NIR use counting and an exact MIR sequence match; intervening
operand evaluation keeps the frame slot.

REAL equality and ordering compare the canonical six-byte representation
directly. Equality requires all six bytes to match; ordering first handles sign
classes and then compares bytes lexicographically, reversing same-sign order
for negative values. This preserves distinctions between adjacent packed
decimal values that subtraction-based comparison could round away. Direct REAL
conditions compare against canonical zero.

When a REAL comparison is the final NIR operation in a block and its result is
consumed only by that block's branch, MIR6502 selects `PackedRealCompare` after
staging the operands in FR0 and FR1. The operation compares sign and packed
bytes directly, leaves A as canonical Boolean zero or one, and exposes Z for
the immediate branch. It reads `$D4`-`$D9` and `$E0`-`$E5`, clobbers A and C,
and writes N/Z. The verifier requires it to be the final operation before a
Z-flag branch. Comparisons whose result is stored, returned, or otherwise used
as a value retain the ordinary explicit Boolean-producing lowering.

Aggregate REAL assignment lowers to one `PackedRealCopy` carrying structured
source and destination addresses plus byte offsets. Materialization prepares
independent fixed-ZP pointer pairs for indirect operands; pre-emission MIR
permits only direct or `(zp),Y` copy endpoints, and each indirect offset must
leave room for all six bytes. Ordinary direct ranges use one descending
X-indexed loop; a statically known leftward overlap retains a forward fallback
for explicit absolute aliases. If either endpoint is indirect, emission uses
two Y-indexed loops: the first pushes all six source bytes before any write and
the second pulls and stores them in reverse lane order. The stack is balanced
on exit, pointer aliases retain copy semantics, and the six lanes never become
six simultaneously live compiler temporaries.

The same operation implements native REAL negation with its `negate` flag.
After copying, it tests the six-byte magnitude and toggles bit 7 of byte zero
only for a nonzero value; zero is normalized to its canonical positive form.
This avoids staging zero and the operand in FR0/FR1 and avoids an Atari FPP
subtraction call. The operation clobbers A and N/Z, clobbers X for direct copies
or Y/C for an indirect endpoint, preserves V, and uses only transient balanced
stack storage. A negated immutable static source with one same-block consumer
may carry that flag directly to the consumer's packed copy, eliminating its
private REAL frame slot. Initialized scalar/array storage already contains
authoritative packed-decimal bytes; FPP calls are needed only for runtime
computation.

The audited core FPP services clobber A, X, Y, flags, and service-specific
subsets of the Atari FPP workspace. MIR uses the stable portable envelope for
compatible ROMs: structured zero-page reads and writes over `$D4-$FF`. These
calls are not opaque, do not make nested OS calls, and have a known balanced
stack-depth delta of zero. The verifier requires that exact contract. Emission
implements an Atari FPP call as `JSR service; CLD`, restoring the compiler's
binary-arithmetic invariant because compatible packages do not provide a
portable decimal-flag result.

The allocator reserves `$D4-$FF` in every routine containing an FPP call, so
virtual zero-page homes cannot overlap the workspace. Structured-effect
analysis records those bytes as exact fixed-zero-page homes rather than
turning them into unknown compiler-home effects. Consequently a pointer or
other value held in an ordinary param, local, spill, or the `$AA-$AF` pointer
scratch may be rematerialized across an FPP call. Values stored in the FPP
workspace itself remain killed normally. The byte-level source audit and the
original/AltirraOS compatibility union are recorded in
`docs/Action_2027/ATARI_FPP_ORACLE.md`.

This preservation proof applies only to the FPP call. It does not make a
pointer snapshot removable when its live range also crosses an indirect write:
without a stronger alias fact, an indirect `PackedRealCopy` may overwrite the
pointer cell itself, so the original pointer value still needs a durable home.

## Effects And Barriers

Effects are required from the first MIR slice.

```rust
pub struct MirEffects {
    pub memory_reads: MirMemoryEffect,
    pub memory_writes: MirMemoryEffect,
    pub clobbers: MirRegisterSet,
    pub preserves: MirRegisterSet,
    pub stack_depth_delta: Option<i8>,
    pub may_call_os: bool,
    pub opaque: bool,
}

pub enum MirMemoryEffect {
    None,
    Regions(Vec<MirMemoryRegion>),
    Unknown,
    All,
}

pub struct MirMemoryRegion {
    pub kind: MirMemoryRegionKind,
    pub offset: u16,
    pub size: u16,
}

pub enum MirMemoryRegionKind {
    Local(LocalId),
    Global(GlobalId),
    Static(StaticId),
    AbsoluteRange,
    ZeroPage,
    Stack,
}

pub struct MirRegisterSet {
    pub a: bool,
    pub x: bool,
    pub y: bool,
    pub flags: bool,
    pub sp: bool,
}
```

Rules:

- Calls, runtime helpers, OS calls, machine blocks, raw data, stack operations,
  and unknown absolute memory interactions must preserve conservative ordering.
- Machine blocks are opaque by default.
- MIR6502 may replace that default only after recognizing an exact instruction
  and data-flow contract. The current narrow case is a terminal
  `JMP (word-local)` whose vector was loaded from a compiler-known table
  containing only parameterless Action routines. It reads the two-byte local
  vector, observes no incoming register/flag/pointer-scratch state, clobbers the
  Action call-volatiles, and remains an all-memory-write barrier for the
  tail-dispatched routine. Other machine payloads stay opaque.
- Structured named local, parameter, global, static, and stack regions do not
  alias compiler spill or zero-page homes. Unknown/all-memory, absolute-range,
  and zero-page regions remain conservative home-liveness barriers.
- Hardware registers must not be optimized away or reordered unless explicitly
  modeled.
- `sp` models stack-pointer effects. `stack_depth_delta` may be `None` for
  opaque/unknown calls and must be balanced where the verifier is able to prove a
  routine-local stack discipline.
- `preserves` is retained from NIR effects until MIR ABI and scheduling decisions
  have consumed it.

## Initial Acceptance Profile

The first MIR6502 implementation should accept only a small scalar profile from
verifier-clean NIR. See `docs/NIR_TARGET_SHAPE.md` for the canonical definition
of each NIR operation consumed here.

Initial NIR inputs:

- scalar `Load`, `Store`, `AddrOf`, `Cast`, `Unary`, `Binary`, and `Compare`;
- `Goto`, `Branch`, `Return`, `Exit`, and `Unreachable` terminators;
- constants, temps, params, locals, globals, statics, absolute places, static
  addresses, routine addresses, and global addresses;
- direct user/runtime calls only if signatures and effects are complete.

Initial MIR outputs may contain:

- virtual temps;
- simple direct storage addresses;
- byte and word pseudo arithmetic;
- bool temp compare results;
- flag tests after materialization;
- call placeholders with conservative effects;
- barriers.

Initial MIR should reject or defer:

- unresolved NIR compatibility shapes;
- field/index/deref places not yet represented by exact address facts;
- machine blocks without structured payloads;
- indirect calls without typed callable values;
- aggregate operations other than verified whole-record `CopyBytes`;
- alias-sensitive memory optimization.

## Verifier Contract

The MIR verifier should support phase-specific validation.

### All MIR phases

Check:

- unique routine, block, temp, storage, and static IDs;
- valid references to blocks, temps, statics, globals, locals, params, helpers,
  memory regions, and machine blocks;
- every block has one terminator;
- terminator targets exist;
- operation widths are valid;
- memory destinations are written only through store-like operations;
- operation definitions target `MirDef`, not arbitrary memory;
- call ABI homes, clobbers, preserves, stack effects, and memory effects are
  present;
- machine blocks and barriers carry effects;
- `MirCond` does not duplicate compare operands;
- no executable source syntax or SemIR handles appear in MIR.

### Pre-materialization MIR

Allow:

- virtual temps;
- word pseudo ops;
- bool-value branch conditions;
- abstract storage homes;
- abstract zero-page slots;
- deferred runtime helper targets.

Reject:

- missing widths;
- unknown call effects;
- unresolved NIR compatibility forms;
- address forms without enough facts to lower later.

### Post-materialization MIR

Require:

- word pseudo ops expanded or explicitly assigned to runtime helpers;
- byte-lane `Add`/`Sub` carry behavior made explicit;
- ABI homes selected for calls;
- compare/branch forms either materialized as bool bytes, lowered to flag tests,
  or represented as explicit multi-block compare sequences;
- virtual temps assigned homes or proven acceptable for the next phase;
- concrete enough address forms for emission.

### Pre-emission MIR

Require:

- no unsupported pseudo ops;
- no unresolved storage or label references;
- no unassigned virtual temps;
- no unresolved runtime helper targets;
- no abstract zero-page slots unless the emission layer explicitly owns their
  final address assignment;
- all raw data and machine-code boundaries represented as barriers;
- all ordinary instruction work expressible through tracked emission helpers.

## Initial Implementation Slices

Suggested first commits:

```text
mir6502: document pseudo-machine contract
mir6502: add MIR observation surface
mir6502: define scalar MIR verifier profile
mir6502: map NIR storage to MIR homes
mir6502: lower scalar loads and stores from NIR
mir6502: lower scalar casts and address materialization
mir6502: lower scalar arithmetic from NIR
mir6502: lower compares and branches from NIR
mir6502: select helpers for wide operations
mir6502: emit scalar MIR through tracked emitter
```

The first code slice should create the observation surface only: module scaffold,
IR skeleton, verifier shell, printer, `--emit-mir6502` or `--emit-mir`, and one
fixture. It should not attempt full arithmetic, calls, register allocation, or
emission.

## Deferred Opcode Families

Do not fully design these until a lowering slice needs them:

- complete 6502 opcode-level pseudo ISA;
- full zero-page placement;
- general register allocation;
- dynamic indexed array addressing;
- pointer dereference address staging;
- signed relational compare sequences;
- machine-block payload preservation;
- indirect calls;
- target peepholes;
- final opcode scheduling.

Each deferred family should add MIR forms only when it represents a stable target
choice that cannot remain in NIR and should not be rediscovered by emission.

`Unary SignMask` is target-owned byte/word computation: it returns all ones
when the captured input's sign bit is set and zero otherwise. Word
materialization reads the high input byte once and duplicates its byte mask.
The byte operation clobbers C/N/Z/V and runs under ordinary MIR's binary-mode
arithmetic contract; it neither consumes incoming carry nor reads memory
again to recover a sign. Pre-emission verification rejects word unary forms.

Small constant word shifts inline through count four. Counts one through three
use bounded byte carry chains; count four uses three byte shifts and an OR,
capturing the crossing nibble before writing either destination lane. This
selection requires captured operands, no incoming/outgoing carry contract and
a splittable destination. Dynamic and larger general shifts retain helper
selection; existing byte-aligned projections remain separate.

Wide integer addition, subtraction and negation lower to four ordered byte
operations over captured word lanes. The low byte explicitly clears carry for
addition or sets it for subtraction. Each interior byte consumes and produces
carry; the final byte consumes it and discards overflow beyond bit 31. No
comparison or Boolean temporary transports carry between words. Captures must
precede the chain, and optimizers must preserve lower-lane carry contributions
even when only upper result lanes are used. NIR still expresses typed integer
arithmetic; signed and unsigned operations share this modulo-2^32 strategy.

## Argument snapshots across numeric predicates

A typed `PointerCell` call operand reads its home during ABI staging; it is not
an earlier captured value. Replacing an argument load with that operand requires
a generation-scoped snapshot proof from the immutable pre-home context. Each
complete BYTE/WORD definition must dominate its exclusive call use, with every
lane reaching that use. The initial region is one block, a pure byte equality
or inequality against zero, and its adjacent direct call. Initially it must be
an exit block with at most one predecessor; loop and ambiguous-join propagation
retain their captures.

Only ordinary compiler-owned scalar parameter/local bytes qualify. Absolute
backing, descriptors, unresolved storage, extra lane/edge uses, calls (including
apparently effect-free calls), writes, machine blocks and observable or indirect
reads block deferral. The original predicate evaluation remains in place.
Logical byte identity and physical interference are separate proofs: final
source bytes must survive all ABI and scratch writes before their staging read.
Final code plus all ordinary homes and complete image cost must not grow.

Taking a caller home's address invalidates the older cleanup pass's permission
to sink its load across an internal call based solely on a callee summary. A
pointer write in that callee need not name the caller's home in that summary.
The effect classifier records address references separately from content byte
ranges. A high-lane content read is not address exposure, and a combined address
and content operand does not conceal exposure.

The initial Boolean schedule is WORD in A/X, WORD in Y/`$A3`, normalized BYTE
in `$A4`. Both complete word sources must survive staging. An exclusive
BYTE equality/inequality against zero may define `$A4` directly on both paths,
then reach one unchanged call. The comparison, true/false stores and continuation
are one generation-checked routine transaction; exact diamond reconstruction
and CFG verification precede its commit. The continuation has no Boolean block
argument. A/flags must be dead at the original comparison exit. Other ABI homes,
extra uses and incomplete or aliased sources retain the ordinary carrier.

## Captured bounds and computation placement

A pre-home BYTE/WORD arithmetic operation remains the same typed operation
when moved from a proven natural-loop header to its unconditional preheader.
Constants and captured temp lanes must be available there; complete use-def
and dominance facts must preserve every use. Only total non-helper arithmetic
qualifies. Registers and flags cannot carry an observable changed state at
either boundary.

Reloading a captured scalar local once requires a unique complete dominating
store, unchanged ordinary storage throughout the loop and no frame exposure
or local alias. Calls, pointer writes, unknown effects and absolute writes
block this initial proof. Source record/pointer reads are not moved, narrowed
or removed. Zero-trip loops still execute the original capture and arithmetic.
The final code, home, image and occupied zero-page budgets cannot increase.
This is MIR6502 target strategy; SemIR meaning and verified NIR stay unchanged.

### Bound argument capture

MIR6502 keeps one typed `SArgsCapture` at entry for a wide, contiguous
parameter frame. Its generic form calls the selected SArgs provider and
consumes the three-byte frame descriptor. A generated form binds a copy
strategy to the owning routine, ordered parameter IDs, offsets, homes and
reviewed Break closure. It uses a plain call with no descriptor. Changing
the owner, frame, dependency or entry position invalidates that binding.
The shared invocation summary reads all ABI lanes and defines every
destination byte on normal return. Only the selected implementation
contributes scratch writes. Both forms test BRKKEY after capture.
A staged loop or descending unroll uses the incoming register staging
bytes at `$A0–$A2`. Direct copies store A/X/Y to their placed slots
before loading the remaining inputs. No generated entry writes
`$82–$85`. The copy leaves Y at `$FF`. The shared tail reproduces C/V
for the proven binary-mode return address range. A jump to the bound Break entry preserves the capture call's
stack depth. The original generic path remains available to overrides,
cartridge builds and applications with unproved handler effects.
See the [specialization contract](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#specializing-sargs-capture).
