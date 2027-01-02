# Variant CASE and validity

**Design rule.** Use the [validity of the captured value](VARIANT_STORAGE_CONTRACT.md#variant-validity)
to decide which checks remain. Use the pattern to decide which arm runs.
A valid value can still select any of several arms. An exhaustive list
of arms says nothing about whether an unchecked tag is valid.

## Dispatch for nested variants

Shared lowering recognizes an unguarded, exhaustive match with one arm
per constructor and no payload tests. Statements and expressions use the
same rule. Capture the selector once and dispatch on the outer tag.
Establish the validity of the selected payload before binding or entering
the arm. Keep an unmatched fault edge whenever the tag could be invalid.

In [Koala](../samples/graphics/koala/koala.act), `Decode` matches the
`Run` returned by `ReadRun`. Only `READ_FAILED` contains an inline
variant. For a result of uncertain validity the branches have these
obligations.

| Selected tag | Before executing user code |
| --- | --- |
| `LITERAL` or `REPEAT` | Bind the scalar fields. Neither arm needs another tag check. |
| `INVALID_LENGTH` | Enter the nullary arm. This is a valid constructor. |
| `READ_FAILED` | Establish validity of the active `CIO.ReadError` before binding it, even if the pattern ignores it. |
| Zero or undeclared | Terminate with `InvalidVariantTag` before any user action. |

If every normal return of `ReadRun` is proved valid, only the choice of
arm remains. If the alternative is also known, resolve that choice
directly. A proof about the outer byte alone cannot remove the
`ReadError` check.

For guards, repeated constructors, payload tests, wildcards and `ELSE`,
retain early validation wherever the ordering proof is missing. In
particular, a guard must never run on a malformed selector. A false
guard continues matching the same snapshot, even if the guard mutated
the original object. An ignored active field still needs to be valid.

## Current lowering

For a variant with no inline nested variants in any constructor payload, shared
SemIR lowering now combines outer-tag validation with ordinary CASE dispatch.
Each constructor arm already compares the tag against a valid constructor ID.
A final compiler-generated unmatched arm faults with InvalidVariantTag. There is
no separate preliminary validity-range CASE.

This contract also applies to CASE expressions with integer/enum results.
Statements and values share the same pattern checker and resolved dispatch
lowering. SemIR value arms carry ordered binder preparation and a typed yield,
or a terminal fault. Required selector snapshots and deep validation remain
inside the expression's evaluation boundary. Guards and selected results may
mutate source storage without changing the captured selector or payloads.
Invalid tags never supply an argument to the NIR value join and cannot be
caught by an expression's user ELSE. All normal arms supply exactly one typed
value; exhaustive unguarded patterns permit omission of source ELSE.

Before constant propagation, a flat match on a freshly constructed
`SOME(42)` has the following conceptual dispatch.

```text
item.value = 42
item.tag = SOME
tag = item.tag
if tag == NONE:
    PrintE("No value")
else if tag == SOME:
    PrintBE(item.value)
else:
    Error(105)
    halt
```

When validity is unknown, the final fault catches zero and out-of-range
tags. Verified NIR can replace a tag load when stores prove its exact U8 byte
in private aggregate capture storage. For `LET item=MaybeByte.SOME(42)`, the
optimized computation keeps the construction stores and calls `PrintBE(42)`;
the unreachable NONE and invalid-tag arms disappear.

This proof uses stable storage IDs and byte offsets, independently of constructor
names. Joins keep the enclosing interval of the incoming ranges when
every path supplies a fact. Exact nonvolatile copies transfer those facts
to independent snapshots. Calls, opaque effects, volatile access and
unresolved memory clear earlier facts. A direct call may then establish
new facts for the returned capture on its normal continuation. A selector
already captured in SSA keeps its value across a later guard call. Each
nested tag needs its own proof.

The [implementation plan and measurements](NIR_KNOWN_CONSTRUCTOR_TAG_PROPAGATION_PLAN.md)
record the bounded scope and regression matrix. No new executable NIR/MIR form
or ABI assumption is introduced. MIR6502 reaches PrintBE in 23 cycles with
45-byte cartridge / 281-byte standalone images, versus 34 cycles and 80/363
bytes before propagation; printing is excluded.

## Known callbacks

After resolving a callback in a linked modern MIR6502 routine that
returns an aggregate, NIR recomputes return bounds once in callee-first
order. A direct edge alone establishes no byte values. Every normal
return must supply a bound for the same relative byte of the complete
result. The call still clears earlier memory facts.

The return analysis can follow a record pointer cast to a byte pointer
of the same width and address space. The address must have an exact
origin and every use must remain internal and in bounds. This covers
stores to unused bytes during construction. A stored pointer, unknown
index or out-of-range use prevents this proof. Snapshot forwarding
retains its existing address restrictions. The [callback audit](Action_2027/KNOWN_CALLBACK_AUDIT.md)
describes the affected calls and transfers.

## Checked results

Postfix `?` has one unguarded arm for each resolved constructor. Its
dispatch validates the outer tag even when the success or error field
contains another variant. Each arm validates its active field recursively
before the first binding, forwarding store or handler statement. The
unmatched arm faults. An invalid inner tag never reaches a user handler.
Simple nested `CASE` dispatch shares this active-field check.
Ordinary guarded and wildcard matches keep their current ordering.
The raw and optimized [nested check](../fixtures/nir/typed_checked_payload.act)
fixtures record this change in control flow.

## Current ordering and safety

- Selector preparation and any required aggregate snapshot still happen once,
  before dispatch. Calls, arguments, address evaluation and their effects retain
  their previous order. The internal initialization policy defers only the
  final validation of this CASE selector, not checks within its preparation.
- SemIR identifies inline variants recursively, including those embedded
  in records and inline arrays. Scalar and pointer payloads need no
  recursive validation.
- Explicit constructor tags dominate payload tests, binder initialization and
  user guards. An invalid tag therefore cannot expose a payload or run a guard.
- Source ELSE and guarded wildcard arms are restricted to the canonical valid
  tag interval, 1 through the constructor count. They remain fallbacks for valid
  unmatched values, not handlers for malformed storage. A false wildcard guard
  proceeds to later source arms in order. The final compiler fault remains
  distinct from user ELSE.
- Simple exhaustive `CASE` checks nested values on the selected arm,
  including ignored fields. More complex matches check them before
  pattern tests, aggregate binders or guard effects. Inactive alternatives
  are skipped and pointers are never followed.
- `LET`, assignment, argument and return boundaries require validity.
  Reusing an established fact must preserve
  unconstructed storage faults, overlap rules, failure before publication
  and terminal Error handling.

Validation/dispatch fusion happens in shared semantic lowering, so both
classic and MIR6502 benefit. [Byte interval propagation](VARIANT_VALIDITY_RESULTS.md)
runs on verified NIR before copy forwarding. It uses ordinary comparisons,
branches, captures and the existing nonreturning fault. Removing the
snapshot requires a separate proof that its source is stable.

## Acceptance criteria for validity reuse

- Join two valid constructors and retain only the necessary dispatch.
  Add an incoming path from unchecked storage and require validation.
- Copy a checked value, mutate the original, then match the copy. A
  second match on the changed original must use its current contents.
- With a valid outer tag and corrupt active nested tag, fault before a
  binder, guard, `ELSE`, handler or expression result, including when
  the Atari Error vector returns. A corrupt inactive payload is ignored.
- Check the lowered control flow as well as behavior. A simple nested
  match should have one outer dispatch and no nested checks on arms
  containing only scalars.

## Measurements and coverage

Historical validation/dispatch fusion, compared with `1016b9e`, at origin $3000 for
`tests/support/fresh_maybe_byte.act`:

| Backend | Cartridge XEX bytes | Standalone XEX bytes | Cycles to PrintBE |
| --- | --- | --- | --- |
| Modern classic | 187 → 148 | 457 → 418 | 187 → 163 |
| Optimized MIR6502 | 94 → 80 | 377 → 363 | 46 → 34 |

Printing itself is not executed. The direct construction region remains
10 bytes / 12 cycles. Subsequent verified-NIR byte propagation lowers the MIR
row to 45/281 image bytes and 23 cycles, with 21 bytes of Main code; current cost
assertions pin those limits. Classic retains the table's final measurements.
Prior aggregate-forwarding CSVs remain historical.

`tests/variant_case_validation.rs` checks all four target layouts, single
dispatch/no preliminary range comparisons, final faults, constrained wildcard
and ELSE arms, selected and early nested validation, and exactly-once call
selectors.
The matching VM test covers tags 0, 1, 2, 3 and 255, skipped guard/ELSE effects,
unexposed payloads, active nested invalidity, inactive payloads and a returning
Error handler across classic/raw/optimized NIR lanes and both Atari runtimes.
Existing maximum-tag, guard mutation, nested-pattern and snapshot tests remain
part of regression coverage.

`case_variant_value` and `case_variant_dynamic` raw/optimized NIR fixtures cover
known-SOME folding and live expression dispatch with mutating guards and typed
joins. They add expression-lowering contracts without changing existing
statement snapshots. The compiler and VM `if_case_expressions` tests cover
generic/nested patterns, opened constructors, arm-local snapshots, guard
coverage, volatile reads, unused results, wide/enum yields and terminal faults
from both invalid tags and selected computations. Expression preparation also
participates in classic copy-scratch allocation and dependency retention.

The validation-fusion change updated raw and optimized `variant_match`,
`generic_types` and `case_guards` snapshots: preliminary validation is removed and
wildcards/ELSE are gated before a final fault. This is an executable lowering
improvement, not a printer-only update. Nested-pattern snapshots are unchanged.

`tests/nir_subregion_constants.rs` covers exact byte identity, joins, loops,
copies, overlap, escaped addresses, data relocations, aliasing, effect barriers,
known-invalid bytes and unknown nested tags. The dedicated
`tools/vm-runtime-tests/tests/known_constructor_tags.rs` covers fresh/nested
constructors, mutating guards, repeated initialization, volatile bus order and
terminal faults. The new `known_constructor_tags.optimized.nir` fixture
intentionally folds tag dispatch; existing lowering snapshots remain stable.
Four-target checks establish NIR/layout correctness. Atari VM execution does
not imply native runtime Error-adapter support.

```sh
cargo test --test variant_case_validation --test nir_subregion_constants
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo run --bin actionc-mir6502-sweep -- fixtures/mir6502
cargo test
cargo check --all-targets
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --locked
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --locked --test aggregate_fresh_initialization -- --nocapture
```
