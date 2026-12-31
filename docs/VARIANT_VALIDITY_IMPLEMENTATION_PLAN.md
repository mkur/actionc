# Reusing variant validity

**Implemented and measured.** See the [standalone results and limits](VARIANT_VALIDITY_RESULTS.md).
The baseline is `35c13bdf`. The six slices below apply the
[validity rule](VARIANT_STORAGE_CONTRACT.md#variant-validity) to
[ordinary matches](VARIANT_CASE_VALIDATION.md#dispatch-for-nested-variants)
and [checked results](Action_2027/TYPED_RESULT_OPTIMIZATION_DESIGN.md#reuse-validity-across-checked-operations).
Commit each slice after its focused checks.

**First target.** Dispatch once on a nested variant. Then remove repeated
checks of the same value. Leave cross-routine reasoning until the local
cases work and have been measured. Keep the language, ABI, object layout,
return storage and shipped readers unchanged.

## What should disappear

Use the same small two-alternative result throughout. Follow
`LET a=Next(mode)` with `LET b=a` and an exhaustive, unguarded `CASE b`.
Keep both outcomes reachable. Test one producer with two valid constructor
returns and one result source whose validity cannot be established.

| Stage | Required checks on that path | Required dispatch |
| --- | --- | --- |
| Baseline standalone `-O2` | Two range checks and a final unmatched fault | Select the arm |
| After local reuse | Check the uncertain result once before publishing `a` | One comparison distinguishes the two valid alternatives |
| After proving both returns | No runtime validity check | Keep the comparison unless the alternative is known |
| After a possible corrupting write | Check the affected value again at its next checked use | Never route a bad tag to an ordinary arm |

Count executed comparisons and inspect the optimized CFG. Counting fault
labels alone can mistake shared fault code for elimination of a check.

## 1. Dispatch once for simple nested CASE

In [shared SemIR lowering](../src/semantic/ir/aggregate.rs), extend
`lower_variant_dispatch` for exactly one unguarded arm per constructor,
with only binders or ignored fields. Use resolved constructor identities.
Keep the existing selector capture and unmatched fault. Prepend recursive
checks for the selected constructor's active fields to the arm's
initialization, before any binding. Reuse the same field walk for
[checked propagation](../src/semantic/ir/aggregate/propagation.rs).

Cover statements and [value expressions](../src/semantic/ir/selection.rs).
Leave guarded arms, repeated constructors, payload tests, wildcard arms and
`ELSE` on their existing paths. Keep the existing guarded regression.
Add a simple match with an ignored nested field, a record containing an
inline array and an effectful selector. Confirm one evaluation, one outer
dispatch, no nested check on scalar arms and a terminal fault for a bad
active tag. Compare raw and optimized NIR.

Measure Koala `Decode` now. Its preliminary validation cost 10,172 cycles
on the checked Run baseline. Record the actual change separately from
any newly enabled call specialization.

## 2. Preserve identity through a fresh binding

The baseline copied-result example saves the address of `a` in a
pointer home and reloads it after the call. The [region analysis](../src/nir/analysis/aggregate_regions.rs)
correctly declines to identify an arbitrary reloaded pointer.

In [fresh initialization](../src/semantic/ir/fresh.rs), keep the direct
symbol as the final destination for an ordinary, fixed, compiler-owned
binding. Keep the call's separate result capture, ordered evaluation and
validation before publication. Emit the existing whole-value copy to
that symbol. Do not pass the routine-static binding to the callee.
Leave replacements, indirect destinations and uncertain backing alone.

Verify that both ends of this copy have exact regions. Exercise a
returning Error vector, re-entry and a failed initializer. No partial
value may become visible. This slice must work with all checks retained.

## 3. Reuse local checks and constructor facts

Start with flat tags in eligible private captures. Reuse the bounded
[byte analysis](../src/nir/subregion_constants.rs), its copy mappings
and barriers. Track an unsigned byte interval for relevant comparisons
using the existing [range](../src/nir/analysis/ranges/mod.rs) and
[edge transfer](../src/nir/analysis/dataflow.rs) machinery. SemIR already
emits the legal bounds. NIR needs no source constructor names, layout
lookup or runtime validity flag.

- A literal store gives a singleton. On a successful bounds check,
  narrow the tested value. Apply the result to storage only if the
  same byte is unchanged since the load. Preserve independent snapshots.
- Map facts across exact, nonvolatile typed copies. Join incoming
  intervals conservatively. Tags 1 and 2 give the range 1 through 2.
  An unknown predecessor loses the guarantee. Include loop entry and
  backedges. Never seed validity from zero-initialized storage.
- Fold only comparisons proved true or false. A range can discharge a
  bounds check. On the false edge of `tag == 1`, the interval 1 through
  2 narrows to 2. Only a singleton can replace a load with a constant.
  Let existing CFG cleanup remove unreachable faults. A known invalid
  tag still faults at the original use, after earlier effects.

Run on verified NIR and verify the result. Reuse the existing optimizer
schedule and budgets. Skip routines without candidates. Do not add a
whole-program fixed point or an emission trial. Test the copied-result
example before enabling return summaries, including a copy whose source
is later mutated, conflicting predecessors, loops and raw writes.

## 4. Carry validity through active fields

Keep the outer tag and each active nested field distinct. After the
constructor branch selects a field, reuse checks on that field for
its exact snapshot, pattern binding, `?` value, `ON` binding or forwarded
error. Use the existing nominal type, storage identity, byte offset and
extent. Forwarding to a different result type constructs its own tag.

Start within one selected arm. At a join retain only facts true on
every incoming path. A byte shared by different alternatives cannot
prove validity of an inactive field. Keep recursive checks for any
unproved field, including ignored fields. Preserve guards, their order
and expression joins. Exercise reversed tags, both nested alternatives,
mutating guards and a corrupt active error that must never enter `ON`.

## 5. Prove direct results across a call

Follow the [normal-return summary model](../src/nir/analysis/ranges/summaries.rs).
Start with defined, nonrecursive direct callees returning flat variants.
Combine facts for the same typed result region across every reachable
normal return. A faulting exit supplies no value. A missing proof on
one normal exit makes that fact unknown. Apply call effects first, then
install the proven facts on the caller's exact result capture.

Keep indirect, external, opaque and possible re-entry cases conservative.
Summarize each eligible callee once per immutable verified program.
Do not treat a valid result as evidence of purity. Extend to nested
results only where the active-field proof survives each return. Otherwise
retain the selected arm's inner check. Keep an unproved producer in the
tests so local reuse remains covered independently.

Confirm the two valid returns remove the first range check while
preserving the call, both outcomes and handler effects. Check the
[MIR6502 selector](../src/nir/checked_results.rs) against the simplified
CFG. A removed fault edge must not disable the existing buffered reads.

## 6. Qualify and record the result

Compare against the [standalone baseline](Action_2027/TYPED_RESULT_OPTIMIZATION_RESULTS.md#matched-standalone-builds)
at `-O2` and `-Os`. Use the unchanged flag, explicit `CASE` and checked
readers in the [Koala harness](../tools/vm-runtime-tests/tests/support/typed_koala.rs).
Record XEX size, occupied extent, VM cycles, call counts and median compile
time over three release runs. The checked Run starts at 7,310 bytes and
948,152 cycles at `-O2`, with zero `NextByte` calls on `ISLAND.PIC`.
At `-Os` it starts at 6,796 bytes and 1,410,261 cycles. Investigate size
growth or lost specialization before enabling a change. Check refills,
truncation, device errors, screen contents and cleanup.

### Checks for each slice

- Choose relevant compiler tests from `variant_case_validation`,
  `if_case_expressions`, `case_guards`, `nested_patterns`,
  `aggregate_fresh_initialization`, `nir_subregion_constants`,
  `variant_storage_contract` and `typed_error_propagation`. Keep shared
  layout coverage. Explain intentional raw lowering changes separately
  from optimized-only simplifications. Verify idempotence.
- For shared compiler changes run `cargo test nir_fixtures_match_snapshots`
  and `cargo run --bin actionc-nir-sweep -- fixtures/nir`. Keep the full
  `cargo test` gate in CI. Check affected test builds locally.
- Keep local VM execution on standalone MIR6502. Use explicit standalone
  cases where existing helpers run both runtimes. Exercise zero and
  out-of-range tags, volatile access counts, pointer writes, machine
  effects and static re-entry. Preserve `Error(105)` before user effects
  and `Error(106)` before source validation on partial overlap, even
  when the Error vector returns. Self-copy still checks uncertain input.
