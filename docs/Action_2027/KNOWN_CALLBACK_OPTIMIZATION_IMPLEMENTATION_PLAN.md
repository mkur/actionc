# Direct calls for known callbacks

**Implemented for linked modern MIR6502 programs.** See the [callback
audit](KNOWN_CALLBACK_AUDIT.md) and [standalone results](KNOWN_CALLBACK_RESULTS.md).
The existing forwarding pass already shares the result capture between
Filter and Map. The physical parameter copy remains part of the ABI.

Start with `R.MapError(item,@Convert)`. In the [standalone measurements](OPTION_RESULT_LIBRARY_RESULTS.md)
it matches the handwritten function-pointer routine in every column.
It gives us a small test for improving both generic and ordinary routines
before tackling the extra work in `Filter` followed by `Map`.

Scope the first implementation to linked modern Atari MIR6502 programs.
Measure standalone at `-O2` and `-Os`. Commit each slice after its checks
pass. Keep [generic instance identity](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_DESIGN.md#a-callback-remains-an-ordinary-value)
unchanged. Two callback values of the same type share the same body and
`OWN` state. Avoid cloning routines, adding optimization trials or
recognizing library names.

## 1. Audit the existing decisions

Use `b4f9387e` as the baseline. These are whole-program measurements.
The differences include argument preparation, storage and control flow.

| Driver and measured path | Goal | Direct XEX / cycles | Pointer XEX / cycles | Library XEX / cycles | Library indirect jumps |
| --- | --- | ---: | ---: | ---: | ---: |
| Translate error 134 | -O2 | 452 / 360 | 560 / 594 | 560 / 594 | 1 |
| Translate error 134 | -Os | 437 / 360 | 548 / 594 | 548 / 594 | 1 |
| Filter and score 7 | -O2 | 416 / 389 | 580 / 720 | 811 / 1020 | 2 |
| Two successful calls | -O2 | 514 / 317 | 606 / 521 | 627 / 651 | 1 |

The current [translation driver](../../fixtures/runtime/option-result/translate.act)
passes a temporary in raw NIR. In optimized NIR the caller supplies
`RoutineAddr(Convert)` directly. Inside `MapError` the compiler loads
the parameter, saves it in an `ArgumentCapture`, reloads it and calls
indirectly. The [stack example](../../samples/option-result/stack.act)
shows the same split for `@Score`.

* Trace each live callback in the [four drivers](../../fixtures/runtime/option-result)
  from raw and optimized NIR through MIR6502 to the listing. Include
  handwritten pointer controls, wrappers and both callback widths.
  Record the actual target set, target capture, argument setup, entry
  stores, indirect jump, result transfers and surviving tag checks.
* Check the order in the [NIR optimizer](../../src/nir/optimizer.rs).
  [Static argument propagation](../../src/nir/static_arguments.rs) looks for
  data addresses before local cleanup exposes these routine addresses.
  Its whole-routine physical write check also treats indirect calls as
  possible writers. Record which restrictions matter at each site.
* Check [leaf inlining](../../src/mir6502/analysis/leaf_routines.rs) and
  [checked result expansion](../../src/nir/checked_results.rs) separately.
  The leaf census considers direct edges and excludes escaped routines.
  Capture the actual reason each opportunity stops, including any
  remaining address use that would prevent inlining after conversion.

**Exit** with a per-site audit and a regression pair. Add a separate VM
case where two callbacks of one signature return different values and
update different counters. The [reuse driver](../../fixtures/runtime/option-result/reuse.act)
deliberately returns the same byte from both. Keep its benchmark intact.
If an existing transformation can already recover the direct edge by
changing its scheduling, test that first and omit duplicate machinery.

## 2. Resolve a single scalar callback target

Start with `MapError` and its handwritten equivalent. Use the existing
[linked preparation path](../../src/compiler/linked.rs) after local
optimization, origin checks and link refinement. Run once even when
global folding found nothing. Pass retained entry facts into verified
NIR. Leave raw NIR and callers lacking that entry evidence unchanged.

1. For each receiving routine and callable parameter, collect all
   retained direct calls by routine and parameter ID. Require at least
   one call and the same typed `RoutineAddr` at every site. A missing,
   computed or different actual disqualifies that parameter. Skip the
   analysis early when there are no indirect calls.
2. Reuse link roots, independent entries and `exposed_entries`. Exclude
   receivers with public entry obligations, fixed placement, machine
   references, address escape or a possible indirect caller. Apply this
   test to the **receiver**. Passing `@Convert` necessarily takes the
   callback's address. Keep the callback reachable and preserve its ABI.
3. Use typed [use-def facts](../../src/nir/analysis/use_def.rs) and
   storage facts to follow a parameter load to the indirect target,
   allowing a single private, uniquely written capture in the same block.
   Prove the parameter still has its incoming value on every path from
   entry to that load. Start with acyclic paths containing simple reads,
   branches and disjoint local writes. Reject mutation, exposed storage,
   ambiguous definitions, reentry, calls, machine blocks and possible
   overlapping writes before use. Keep the existing whole-routine
   physical write rule for data propagation.
4. Require the exact target signature and calling convention. Replace
   only the callee with `NirCallee::User` using the target ID and its
   display name. Preserve operands, evaluation order, result, effects
   and fault edges. Keep the retained routine set and verify the result
   with the [NIR verifier](../../src/nir/verifier.rs).

**Exit** when the library and handwritten pointer versions both have
zero indirect jumps for translation at both goals. Error 134 becomes
390 with one call to `Convert`. Success 7 skips it. Check `Filter`,
`Map`, the stack example and repeated uses of one callback.
A mixed-target instance stays indirect
while an independent word-returning instance can still improve. Cover
unknown inputs, exposed receivers and an argument that changes a stored
callback after its target was captured.

## 3. Cover callbacks returning aggregates

Extend the same proof to `AndThen` in the [two-step driver](../../fixtures/runtime/option-result/steps.act).
Preserve the complete aggregate signature, input images and original
result destination through ABI expansion. Check disjoint buffers and
retain the original validity checks. Inspect the resulting direct call
before considering any transfer or validation changes.

**Exit** when `AndThen` calls `Second` directly. Error 41 skips `Second`,
the second error returns 42 and success returns 263. Verify the callback
count, both result bytes and invalid-tag behavior. In the handwritten
pointer control, `First` runs before the callback parameter is read.
Expect that call through the parameter to stay indirect under slice 2's
barrier rule. Keep the dynamic aggregate-call tests indirect.

## 4. Measure and remove leftover callback handling

Compare slices 2 and 3 with the baseline before changing the ABI path.
Count the target capture, caller-side pointer setup and callee entry
stores separately. A direct call can leave all three behind.

* Use existing dead temporary and private storage cleanup on affected
  routines. Recheck [unused parameter capture](../../src/mir6502/parameter_homes/unused.rs)
  and leaf eligibility. Preserve observably evaluated arguments, later
  argument positions and address-taken entry points.
* If pointer setup still dominates, document the exact ABI blocker and
  costs before proposing a change to parameter passing. Keep signature
  changes and multi-target specialization out of this slice.

**Exit** with before and after listings and measurements for each change.
Keep a change only when it improves the intended goal. Investigate size
growth at `-Os`, slower paths at `-O2` or extra emission attempts before
proceeding.

## 5. Revisit copies and validation only where costs remain

Make each justified improvement a separate commit and measure again.

1. Compare `Filter` followed by `Map` with the newly compiled single
   match. Identify the exact bytes still copied. Apply the existing
   [aggregate forwarding rules](../PRIVATE_AGGREGATE_CALL_FORWARDING.md)
   to a stable, private, single-use result. Preserve distinct mutable
   inputs, disjoint results and snapshots across intervening effects.
2. Compare `AndThen` with sequential `?`. Separate dispatch from
   validation. Use the [variant validity contract](../VARIANT_CASE_VALIDATION.md)
   to remove a repeated check only when the same value is known valid
   on every path. A known target alone gives no such guarantee. Test
   corruption through aliases and opaque calls. Uncertain invalid tags
   must still raise `Error(105)` before any dependent callback runs.

## 6. Qualify and report

* Repeat the [standalone comparison](OPTION_RESULT_LIBRARY_RESULTS.md#reproduce)
  for all 32 rows. Keep the original baseline and report changes in XEX
  bytes, routine bytes, private storage, indirect jumps and cycles on
  every path. Compare each form against itself as well as against the
  new direct and pointer controls. Both controls can change.
* Compare warmed release builds on the same host, alternating baseline
  and candidate runs. Report median compile time, spread and emission
  attempts for the drivers, Mr Robot and TN. Investigate repeatable
  slowdowns, especially in programs without eligible callbacks.
* Run focused compiler and standalone VM cases for `option_result`,
  `generic_routines` and `aggregate_indirect`. Include forwarding,
  `typed_error_propagation` and `variant_case_validation` when affected.
  Verify LF and CRLF through any changed fixture instrumentation.
* For shared NIR changes run the [required contract checks](../../AGENTS.md#shared-compiler-contract-checks).
  Explain changed snapshots and record any remaining indirect sites,
  including the reason each was kept. Use the results to decide whether
  another optimization is worthwhile.
