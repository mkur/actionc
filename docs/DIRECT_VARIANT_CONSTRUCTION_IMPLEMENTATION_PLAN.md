# Direct variant construction

Implementation plan · 29 December 2026 · [Revised design](DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_DESIGN.md#direct-variant-construction) · [Storage contract](VARIANT_STORAGE_CONTRACT.md) · [Semantic invariants](SEMANTIC_INVARIANTS.md#variant-values-and-concrete-generic-types)

[Implementation and qualification results](benchmarks/6502-direct-variants/README.md)
cover the six slices below.

**Let SemIR construct a variant in its destination when it can prove the
assignment safe.** Initialize the active fields and write the tag last.
Omit clears of inactive payload bytes and variant padding. Keep a private
snapshot when evaluation, validation or aliasing requires one.

Work in six slices. Commit each with its tests and any affected fixtures.
Slices 1 and 2 protect existing behavior and backend coverage. Slice 3
changes fresh construction. Slice 4 covers all eight Mr. Robot assignments.
Slice 5 extends the same rule to multiple and nested payloads. Slice 6
qualifies the result. The [earlier plan](DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_IMPLEMENTATION_PLAN.md)
covers MIR6502 optimizations for explicit fills and complete copies that remain.
Keep existing typed IR operations, ABI layouts and verification rules.
The decision belongs to shared semantic lowering across optimization goals.
No backend should infer a constructor from field names or byte patterns.

## 1. Capture the baseline and separate value checks from byte checks

Save release builds of `actionc` and `actionc-emit`, a source manifest and
measurements for the current checkout, including local compiler and sample
changes. Use the same inputs,
target, origin and options for each later comparison. Preserve the historical
[bounded-selection measurements](benchmarks/6502-bounded-selection/README.md).

Separate three assertions in the [shared initialization tests](../tests/variant_initialization.rs)
and [VM tests](../tools/vm-runtime-tests/tests/variant_initialization.rs).

| What the test observes | What to require |
|---|---|
| A constructed value | An exact tag and exact active fields, recursively. Check adjacent guards. Seed unused bytes with distinct nonzero values without expecting any particular result in them. |
| A construction sequence | Watch the object being constructed. Check field offsets, widths, evaluation order and the final tag write. Distinguish a direct destination from a private capture followed by a copy. |
| A copy of an existing value | Seed known bytes after construction, including padding and inactive storage. Compare the entire source and destination image. Keep the existing overlap, validation and transfer order checks. |

Use explicit expected ranges from small known layouts, independent of the
lowerer's gap calculation. Cover a nullary alternative, a short payload
replacing a long one, repeated construction of the same alternative, native
alignment holes and a 257-byte inactive payload. In [variants](../tools/vm-runtime-tests/tests/variants.rs)
pair a deliberately invalid inactive nested tag with a failing active one.
Preserve the checks for zero at declaration and for invalid tag zero.

Update the [game VM assertions](../tools/vm-runtime-tests/tests/mr_robot.rs)
and [replay checks](../tools/mr-robot/replay.py) to compare every motion tag
and only the active `Jumping` phase or `Teleporting` countdown. At frame 116
require `Walking` regardless of the previous countdown. Keep the raw reader,
all earlier frame checks and the [PAL checks](../tools/mr-robot/pal.py).
Leave game sources unchanged.

**Exit** — Pass with the current compiler. Demonstrate that stale inactive
bytes pass while a wrong tag, active byte, copied byte or guard fails.
Record the current stores and copy counts separately from the language tests.

## 2. Preserve backend tests when the source stops generating copies

The [direct aggregate tests](../src/mir6502/materialize/direct_aggregate.rs)
currently use `Choice.Empty` and `Choice.Found(amount-1)` to create saved
addresses, capture stores and a final copy. Both assignments will bypass
that sequence in slice 4.
Split the cases that need those exact operations from source-level tests.

- Use verified typed fixtures for a genuine staged transfer, an explicit
  constant fill and a complete capture. Where source lowering cannot
  reliably produce the shape, build it in test code at the NIR or MIR
  boundary under test. Verify it before selection. Add no production
  switch to force the old lowering.
- Keep positive and rejection cases for [tiny fills](../src/mir6502/materialize/tiny_fills.rs),
  [copy forwarding](../src/mir6502/materialize/copy_values.rs) and
  [constructor storage](../src/mir6502/materialize/constructor_storage.rs).
  Retain missing-byte, volatile, bounds, alias, relocation, physical
  observation, cost rejection and reporting checks. A lane with no proven
  reaching value must prevent whole-copy forwarding.
- In the unrelated `Sum` parameter placement test, retain the ZP assertion
  for the ordinary variant source. Exercise the accepted `copy_values`
  decision separately on an input that actually needs a copy. Preserve the
  [bounded selection](../src/mir6502/selection.rs) work-count tests.

**Exit** — Both the normal source and staged fixtures pass before changing
lowering. Confirm the staged cases reach the intended selectors with
peepholes enabled and retain the original behavior with them disabled.

## 3. Emit only active fields for fresh constructors

In [aggregate lowering](../src/semantic/ir/aggregate.rs), separate the
stores required to construct a value from any initialization needed for a
later full-width transfer. Reuse resolved constructor IDs, canonical field
places, the existing target layout and expected-type conversions. Keep the
layout checks for field ownership, extent and disjoint active fields even
when no gap list is needed.

Start with the existing [fresh binding path](../src/semantic/ir/fresh.rs).
For eligible constructors omit `constructor_zero_ranges` and
`zero_byte_range` work, including one-byte pointer setup and counted loops.
Apply the rule recursively. Preserve complete copies of aggregate arguments,
including record padding and unused union storage. Keep the tag last at
each level. Preserve declaration initialization and ABI padding.

Audit other users of `initialize_aggregate_value_with_validation`, including
CASE, ordered arguments, returns and staged assignments. Keep a safe backing
image wherever a later full-width operation requires initialized storage.
Retain the existing private fill there until its omission is proved safe.
Do not shorten `RecordCopy` or `CopyBytes`, manufacture a zero for an
absent store, or remove range helpers still used by nested validation.

**Exit** — [Fresh LET tests](../tests/aggregate_fresh_initialization.rs)
and [execution tests](../tools/vm-runtime-tests/tests/aggregate_fresh_initialization.rs)
show a single tag write for an eligible empty constructor, even across a
page, and no direct gap writes for aligned payloads. Exercise a later copy,
call and return. Confirm skipped branches, repeated entries and shadowed
bindings retain their existing lifetimes.

## 4. Construct simple replacements at the final address

Decide eligibility at the start of `lower_checked_aggregate_assignment`,
before allocating the destination pointer or aggregate capture. Separate
the proof from emission so a declined attempt leaves no generated locals,
duplicate evaluations or unused statements.

1. Require a resolved constructor of the destination's nominal type.
   Combine `direct_aggregate_object` with declaration backing, mutability,
   volatility and extent checks. Admit ordinary named objects and fixed
   inline fields. Leave pointer, indexed, alias-backed or unknown destinations
   on the existing destination-first path. Check these facts independently
   of the proof for an unpublished LET binding.
2. Admit a nullary constructor or one inert scalar payload. Share the
   expression checks from `inert_fresh_initializer`. Evaluate the scalar
   once with its resolved conversion and width before any destination
   write. Leave calls, REAL operations, volatile or indirect reads and
   possible faults staged.
3. Emit the active store if present, then the tag. Use ordinary typed
   SemIR assignments. Preserve the checked value-to-value path, self-copy
   validation, overlap faults and aggregate-call result buffers.

Replace the unconditional “replacement remains staged” expectation in
[fresh initialization](../tests/aggregate_fresh_initialization.rs) with
paired positive and negative cases. Test locals, globals, inline fields
with neighbors, generic instantiations and opened constructors. Include
a parameter, subtraction, a word and a constant payload. Verify destination
evaluation occurs once before a side-effecting right-hand side on fallback.

**Exit** — For an isolated eligible assignment, require no saved pointer,
aggregate capture, gap clear or final copy in SemIR and raw NIR. Inspect
optimized NIR and the emitted stores. In the [phase trace](MIR6502_PHASE_TRACING.md),
require `direct_aggregate_trials`, `aggregate_control_core_runs` and
`aggregate_proposal_core_runs` to be absent or zero for this input.
Check disabled peepholes, all three goals and both Atari
runtimes. Report each of the eight [motion sites](../samples/mr-robot/play.act)
and repeat the practice timing before extending the proof.

## 5. Preserve evaluation order across multiple and nested fields

Extend the same eligibility check over the entire constructor tree before
emitting any replacement stores. Keep two ordered groups of ordinary
statements, preparation and destination writes.

- Prepare arguments once in source order. Constants can feed stores
  directly. Use existing typed scalar temporaries for runtime values that
  would otherwise be evaluated too late or read again. Use the declared
  field width. An inert expression can still read the old destination.
- For a nested constructor, prepare its inputs in argument order, then
  write its active fields and its tag before the enclosing tag. For an
  existing aggregate payload preserve its full image. Require a stable,
  disjoint source through its copy or capture the value before any
  conflicting store. Retain the staged path when that proof is missing.
- If an argument can observe a partial update, reenter the routine, fault
  or require validation that cannot finish before the first store, stage
  the whole replacement.
  Keep the original calls, checks and fault order. Effects already performed
  by the source program remain visible on failure.

**Exit** — Cover multiple scalar inputs, nested empty and populated
alternatives, and a record or union payload. Pair a safe case with a later
argument that observes the old object, a later fault and an invalid active
nested tag. Watch for early destination writes, including when a handler
returns. Keep argument snapshots, CASE captures, error codes 105 and 106,
and both directions of the overlap tests. Verify the simple cases from
slice 4 still avoid temporaries and extra linked comparisons.

## 6. Qualify the compiler and publish results

Run focused checks with each slice. Review each changed raw and optimized
[NIR fixture](../fixtures/nir) in the slice that changes it. Look first at
`variant_match`, `generic_types`, `nested_patterns`, `case_guards` and
`known_constructor_tags`. Explain removed gap writes, captures and copies
as intentional changes to lowering. Preserve verifier and feature coverage.
For shared semantic or NIR changes run the repository's required checks.

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
```

Verify raw and optimized NIR on Atari 6502, MC68000 and both 65816 layouts.
Lower through their supported backends. Retain the existing 65816 large
automatic-object limitation in the page-crossing test. Exercise classic
and MIR6502 execution with both runtimes. Run the affected tests in the
[separate VM crate](../tools/vm-runtime-tests/Cargo.toml), including
`variants`, `variant_initialization`, `variant_case_validation`,
`aggregate_fresh_initialization`, `aggregate_values`, `aggregate_calls`,
`aggregate_indirect`, `tiny_fills`, `copy_values`, `constructor_storage`,
`placement_trials`, `home_admission` and `mr_robot`. Verify LF and CRLF
through any changed newline-sensitive fixture path. Keep binary comparisons
byte-exact. Broaden backend checks if emission or ABI behavior changes.

Use paired release builds and [the existing timing method](benchmarks/6502-bounded-selection/measure.py).
Rotate build order after a warm-up, report medians of three serial runs,
and collect listings and counters separately. Compare the control, slice 4
and final compiler under `-Os`, `-O2` and `-O3`. Use practice and full
Mr. Robot at `$3000` and TN at `$2C00` as a control. Report emitted bytes, ZP and
inline homes, affected routine cycles, emission requests, layout probes,
materializations, wall time and lines per second. Explain any image or
work change in TN.

The previous practice `-O2` run used 83 emission requests. The prototype
still cleared gaps and used 41. Treat these as diagnostic references.
Require the eight assignments to stop triggering a second linked build.
Attribute any remaining trials to their actual inputs. Report the gap to
250–500 lines/s separately from this decision. Inspect the four empty
states for a tag store alone and the four populated states for the active
payload followed by the tag. Check `Jump`, `Teleport` and `Fall` for changes
in register reuse.

Run the [practice VM, route checks and both 22-room PAL progressions](../samples/mr-robot/README.md#build-and-test).
Compare each artwork mode against its own control. Preserve outcomes,
scores, reserves, redraws, sound, transport timing and both fuse updates
on arrival. Require zero missed gameplay deadlines and no overlap with
the work font at `$9800`. Publish the paired results and remaining fallback
cases. Update the design and storage contract status after qualification.
