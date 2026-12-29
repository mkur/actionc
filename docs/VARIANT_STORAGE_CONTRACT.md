# Variant storage and checked transfers

**Implemented 29 December 2026.** Prefer
direct construction when safe. A constructor defines its tag and active
payload. Inactive payload bytes and variant padding are unspecified.
This supersedes the zeroing requirement in the
[original ADT plan](Action_2027/ALGEBRAIC_DATA_TYPES_IMPLEMENTATION_PLAN.md).
The [direct construction results](benchmarks/6502-direct-variants/README.md)
cover both fresh bindings and replacement. Private preparation for a later
full-width transfer still fills gaps to back every byte copied.

## What a constructor defines

The tag selects the active fields. Every active field must receive its
complete value on each construction, even when replacing a value of the
same alternative. Apply this rule recursively to nested constructors.
[Validation](VARIANT_CASE_VALIDATION.md) checks the outer tag and the
tags of active inline variants. It ignores inactive alternatives.

| Operation | Required result |
|---|---|
| Construct a nullary alternative | The new tag alone determines the value. |
| Construct a payload alternative | Initialize all active fields and write the tag last. |
| Copy an existing aggregate, including one used as a payload | Preserve its full stored extent, including any padding, unused union storage and inactive variant bytes. |

Bytes outside the tag and active field extents include unused payload
storage, alignment gaps and tail padding. After construction these bytes
may retain previous contents, be zero or contain other data. A raw byte
read can observe the actual contents. Programs cannot rely on zeroing or
preservation across construction. An explicit byte write remains a real
write, and an ordinary copy still reproduces the source bytes. Never use
the whole representation for semantic equality or stable serialization.

For example, replacing `Jumping(31)` with `Walking` may leave 31 in the
payload. A match on `Walking` ignores it. A later `Jumping(7)` must write
7. Neither the object size nor the offsets of neighboring fields change.

Tag zero still denotes an unconstructed value. Keep declaration zero
images at load time on Atari and at activation entry for native automatic
storage. The rule for constructor gaps does not change object lifetime,
layout, alignment, calling conventions or ABI padding requirements.

## Direct construction and evaluation order

Prefer direct construction for fresh bindings and replacement assignments
whenever the following ordering can be proved.

1. Evaluate the destination once, before the right-hand side. A fixed
   object or field needs no saved address when its identity is stable.
2. Evaluate payloads once, left to right. Preserve every old-value read,
   required check and possible fault before the first replacement store.
   Capture scalar results as needed. A failing expression or validation
   leaves the destination free of constructor writes. Earlier source
   effects still stand.
3. Store the active values and write the tag last in the object being
   constructed. A direct nullary construction needs only the tag store.
   This ordering provides no atomicity guarantee.

If a destination, alias, intervening effect or possible failure defeats
the proof, prepare a private value and perform the existing whole-value
transfer at the assignment point. Tag-last ordering applies to construction
in that private object. The subsequent copy keeps its existing transfer
order. CASE snapshots, argument ordering and hidden result buffers retain
their own lifetime and validation rules.

## Allowed storage relationships

Modern Action! variant objects must not partially overlap independent live
objects. This replaces the earlier guarantee that typed variant assignment
could relocate an object onto part of its source.

- Distinct variables, array elements and fixed-arena slots have separate extents.
- Multiple pointers may refer to the same object. Exact self-assignment is valid
  but still checks that the source is constructed and has valid active tags.
- A nested variant is a subobject of its parent. Its containment is intentional,
  not two independent objects sharing bytes.
- Alternatives inside one variant still share the canonical payload storage.

For a whole-value assignment involving inline variants, the complete source and
destination ranges must be identical or disjoint. This includes a record with
inline variants: its complete checked value is the transfer unit. Pointer fields
are not followed. Plain records and untagged unions without inline variants keep
their existing overlap-safe assignment semantics.

Overlapping relocation/compaction remains a low-level byte operation, outside
typed variant assignment. Such a move must preserve the representation and
update/invalidate old pointers; it does not leave two independent live objects.
There is no new relocation API or automatic object-lifetime tracking.

## Enforcement and ordering

For assignment from an existing value, the compiler captures the destination
address first, then evaluates and captures the source address. It checks
the complete ranges when canonical declaration and field facts leave their
relationship unknown.
Different starts less than the value extent apart are rejected. Equal starts and
exact adjacency are allowed. Address comparisons/subtraction use the target's
unsigned ADDRESS width, not Action!'s 16-bit CARD. Subtracting the smaller address
from the larger avoids wrapping end-address calculations.

A partial-overlap failure uses the nonreturning InvalidVariantOverlap fault:
Error(106) on Atari, in classic/MIR6502 and both runtimes. Invalid active tags
separately report InvalidVariantTag/Error(105). The guard runs before
any destination copy. Active source tags are then validated in place, including
all active inline nested values, before any destination write. If Error returns,
the existing defensive stop remains. Native fault emission still requires a
native Error adapter; this change does not add one.

The address-evaluation expressions may have effects before a failure. Those
effects retain source order; a failed transfer is not a rollback transaction.
No new compile-time pointer-flow analysis or global live-object overlap registry
is introduced. Fabricating overlapping views, accessing dead/unallocated memory,
wrapping an object around the address space or corrupting it through raw bytes
does not become safe merely because a particular tag happens to be valid.

## Lowering and simplifications

SemIR owns this contract. It lowers checks through ordinary typed comparisons,
branches and the existing fault operation. NIR/MIR do not infer source types or
receive blanket no-alias promises. `CopyBytes` retains its overlap-safe contract
for every consumer, including ordinary records and unions.

Once both addresses are captured, in-place validation performs no user calls
except a terminal fault. The checked assignment therefore transfers the source
once, without an extra whole-value RHS snapshot. Its logical copy count falls
from two to one, and the hidden aggregate capture disappears. A statically known
self-copy validates but transfers no bytes. Direct compiler-owned objects and
canonical fields do not require a runtime overlap guard.

SemIR resolves constructor identity and active field layout before lowering.
When direct construction is safe it emits the required typed assignments
without creating a whole-value capture. NIR and MIR may only use facts from
actual writes and established storage or value proofs. An omitted write
supplies no constant and never authorizes shortening a `CopyBytes` operation.
An implementation may initialize private storage as needed for a safe
full-width transfer. It must not introduce invalid reads of uninitialized
storage on any target.

## Earlier implementation and regression coverage

The source-order regression also exposed a classic wide-stride pointer selector
that evaluated an index before loading its base and used repeated additions.
It now uses the existing captured-base/constant-scale fallback. This is a shared
address-selection repair, not a variant-specific backend path.

Regression coverage lives in `tests/variant_storage_contract.rs` and
`tools/vm-runtime-tests/tests/variants.rs`: identical/disjoint/adjacent ranges,
both overlap directions, page-crossing extents, source-order address effects,
nested invalid tags, unchanged destination bytes on failure, target-width NIR
and unchanged plain-record/union copy semantics.

Storage-contract baseline acceptance: all 2,962 compiler tests and 195 pinned VM tests passed, together with
NIR snapshots, the 44-file NIR and 167-file MIR6502 sweeps, and
`cargo check --all-targets`. That change did not alter existing IR fixtures.
The subsequent constructor-initialization refinement updates the generic,
nested-pattern, guarded-CASE and variant-match NIR snapshots intentionally:
redundant full-value clearing and its pointer/counter locals disappear. Focused
coverage in both `tests/variant_initialization.rs` suites checks native padding,
complete active field extents, poisoned temporary bytes, page-crossing gaps,
single writes and tag-last ordering.
