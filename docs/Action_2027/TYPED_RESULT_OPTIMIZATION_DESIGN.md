# Faster checked results on Atari MIR6502

[Completed specialization plan](TYPED_RESULT_OPTIMIZATION_IMPLEMENTATION_PLAN.md)
· [Completed variant validity plan](../VARIANT_VALIDITY_IMPLEMENTATION_PLAN.md)

**Bounded specialization is implemented for optimized standalone MIR6502.**
See the [measurements and limits](TYPED_RESULT_OPTIMIZATION_RESULTS.md).
[Validity reuse](#reuse-validity-across-checked-operations) is implemented.
Its [measurements](../VARIANT_VALIDITY_RESULTS.md) use the completed
specialization work as the baseline. The original specialization baseline
was `4ae12ac0`. The [language feature](TYPED_ERROR_PROPAGATION_DESIGN.md)
and [CIO adapters](../../embedded/modules/atari/cio.act) are already available.
This design changes how the compiler optimizes their use. It keeps the
language, public calling convention and shipped Koala reader unchanged.

**Decision.** Combine bounded inlining with elimination of a private
aggregate result when the caller immediately tests it and consumes one
field. Judge the cost of the simplified code as a unit. The first target
is a byte already in a reader's buffer. It should reach the caller through
a load and a cursor update, with ordinary checked calls available for
refills and errors.

## Where the cycles go

The [matched viewer builds](TYPED_ERROR_PROPAGATION_RESULTS.md#matched-standalone-builds)
separate the header, run decoder and extended lengths. On `ISLAND.PIC`,
`ReadRun` processes 916 packets. It reads 916 control bytes and 482 repeat
values. All 1,398 reads hit the buffer. The program refills it twice, outside
those reads. No packet uses the extended-length helper.

The standalone `-O2` profile attributes cycles to the routine containing
the executing instruction. A called routine's body is counted separately.
The original and typed builds both spend 265,650 cycles in `ReadByte`.

| Source of additional work | Cycles | How measured |
| --- | ---: | --- |
| Header and skip | 746 | Checked Header minus Flags |
| `NextByte` | 190,128 | 1,398 executions at 136 cycles each, excluding `ReadByte` |
| `ReadRun` | 60,644 | Own instructions rise from 227,408 to 288,052 cycles |
| **Total** | **251,518** | **1,389,498 minus 1,137,980** |

On the success path, 93 of the 136 cycles in `NextByte` go from loading
the byte returned through its local to the final `RTS`. The generated code
constructs a three-byte result, fills the unused byte for the whole-object
transfer, stages its bytes and writes through the hidden result pointer.
The caller then loads and tests the same success tag twice. The first test
belongs to validation because the error payload contains another variant.
The second chooses between success and failure.

Removing the second load, compare and taken branch alone would save about
12,582 cycles at the observed nine cycles per read, before layout changes.
That leaves most of the cost in place. Marking `NextByte` as `INLINE` alone
produced identical sizes and timings in the checked Length experiment.

## What the compiler should aim for

The source can keep the expression `control=CIO.NextByte(@input)?`.
A temporary source experiment split the buffer hit from the refill at
the two read sites in [`ReadRun`](../../samples/graphics/koala/koala.act).
The following sketch shows the behavior for the control byte.

```text
if the cursor equals the limit
    run the original checked read
otherwise
    save the byte at the cursor
    advance the cursor once
    deliver the saved byte to the success continuation
```

These are measured source alternatives on standalone MIR6502. The typed
rows use the **Run** stage, retaining the original two-byte block read
for extended lengths. The flag rows use the original header and skip.
The figures set a performance target for a compiler experiment.

| Reader on ISLAND.PIC | -O2 bytes | -O2 cycles | -Os bytes | -Os cycles |
| --- | ---: | ---: | ---: | ---: |
| Flags | 6,337 | 1,137,980 | 6,010 | 1,182,981 |
| Checked Run | 7,274 | 1,389,498 | 6,864 | 1,422,861 |
| Checked Run with direct control byte | 7,333 | 1,078,996 | 6,937 | 1,099,816 |
| Checked Run with both reads direct on a hit | 7,389 | 913,164 | 7,003 | 922,953 |
| Flags with both reads direct on a hit | 6,428 | 904,984 | 6,125 | 915,651 |

With both sites changed, the checked version saves 34.3% at `-O2` and
35.1% at `-Os` relative to Checked Run. The two fast versions differ by
only 8,180 cycles at `-O2`. The larger improvement comes from exposing
the inner byte read too. Eliminating the returned variant alone cannot
account for it.

To reproduce the comparison, use the [viewer harness](../../tools/vm-runtime-tests/tests/support/typed_koala.rs)
and its unmodified screen, CIO and stop conditions. Apply the sketch to
`control`, then also to `value`, leaving each original read and its failure
handling on the empty-buffer branch. Compare all screen bytes, colors,
guards and requests. Place a control byte and a repeat value at the start
of a second refill in separate inputs. Truncate each just before that byte
to force the failure branch. The source experiments passed these comparisons.
The two-site change adds 115 bytes at `-O2` and 139 bytes at `-Os`.
The larger `-Os` image would fail the size policy below. The experiment
does not establish that both sites fit the balanced growth budget either.

## Where to make the decision

[Current lowering](../../src/semantic/ir/aggregate/propagation.rs) already
captures the operand once and resolves the caller's handler or forwarding
path. Logical NIR still has a direct call, a whole result place, typed
stores at the producer's returns and ordinary control flow at the consumer.
[ABI expansion](../../src/backend/aggregate_abi.rs) turns this relationship
into pointer traffic. The [MIR scalar leaf inliner](../../src/mir6502/analysis/leaf_routines.rs)
operates later and requires a scalar signature and a restricted frame.
`NextByte` calls another function and takes the address of a local.
Increasing the scalar inliner's size limit would leave these obstacles.

| Owner | Responsibility |
| --- | --- |
| SemIR | Resolve constructor and field identities, establish validity before exposing active payloads, bind errors and place required checks at their evaluation points. |
| Verified logical NIR | Use typed values, storage identities, effects and control flow to prove which checks and transfers are redundant. Expand bounded direct calls and connect the surviving edges. |
| MIR6502 | Set the site budget and optimization goal, then lower surviving calls through the usual ABI, register and zero-page machinery. |
| Emission | Write the selected program and report the resulting size and layout. |

The [linked compiler path](../../src/compiler/linked.rs) supplies the same
verified, optimized logical NIR for every goal. The [MIR6502 pipeline](../../src/mir6502/mod.rs)
can request a bounded rewrite of its own lowering input before
[aggregate expansion](../../src/mir6502/lower.rs). NIR supplies the legality
analysis and graph rewrite. MIR6502 prices and selects candidates. Verify
the selected graph again and use it consistently for lowering, inspection
and emission. Keep unoptimized builds and other targets out of this selector.

The rewrite needs no executable `?`, handler name, constructor spelling
or new aggregate temporary type. An equivalent explicit `CASE` is eligible
under the same proof. The public NIR dump remains the input to target
selection. A target trace should show the chosen edges and eliminated
transfers so that the two stages can be inspected independently.

## One dispatch per checked value

For a captured result of uncertain validity, SemIR combines the outer
validity check and dispatch. Test the resolved success and failure tags
once. Enter the matching arm, establish validity of the active fields
there, then expose the payload. The unmatched edge still terminates with
`InvalidVariantTag`. A returning Atari error vector cannot reach either
the handler or the success continuation.

The current change covers checked dispatch with exactly one arm per
constructor and no user guard before validation. Keep the existing
[general CASE rules](../VARIANT_CASE_VALIDATION.md) for guarded matches,
wildcards and user fallbacks. For `CIO.Value<Option<BYTE>>`, the active
success value needs its own tag validation when validity is uncertain,
even if the caller ignores part of it. The failure payload is a one-byte
`CIO.IOError` enum with no nested tag.

This simplification applies regardless of inlining. It intentionally
changes the raw and optimized [nested check fixture](../../fixtures/nir/typed_checked_payload.act).
The fixture must still show validation before any active payload is used.

## Reuse validity across checked operations

Apply the [shared validity rule](../VARIANT_STORAGE_CONTRACT.md#variant-validity)
even when the producer stays out of line. For a proved valid two-way
result with an unknown alternative, one comparison selects success or
failure. With a known valid constructor, go straight to its continuation.
If validity is uncertain, treating every non-success tag as failure would
let corrupt storage enter `ON`. Retain the checked dispatch in that case.

Two examples show where the baseline compiler lost information.

- **A copied result.** At `35c13bdf`, a two-alternative function returning
  freshly constructed values followed by `LET a=Next(mode)`, `LET b=a`
  and exhaustive `CASE b` emits two range checks and a final unmatched
  fault on standalone `-O2`. The optimizer removes the storage for `b`
  but keeps its check. Establish validity once at the first required use
  and carry it through the unchanged copy. If the callee already guarantees
  a valid result, only the choice of arm remains.
- **A nested match.** In the [checked Run build](TYPED_RESULT_OPTIMIZATION_RESULTS.md#matched-standalone-builds)
  of Koala at `35c13bdf`, `Decode` first validates the outer tag of `Run` and then loads
  it again to select an arm. The preliminary comparisons and load account
  for 10,172 of 948,152 cycles on `ISLAND.PIC` at `-O2`, including branches.
  This measures executed instructions, not a predicted net saving.
  [Dispatch once](../VARIANT_CASE_VALIDATION.md#dispatch-for-nested-variants)
  and check an uncertain nested tag only on the `READ_FAILED` path.

Prefer the local proof first. Reuse an existing check only where its
success dominates the use or every incoming path independently establishes
validity. Never move a check past a possible effect or fault. For a direct
callee, require evidence for every normal return before omitting the
caller's check. An opaque return keeps its check. A valid return alone
cannot justify inlining, bypassing a call, changing its result home or
removing a copy. Measure those decisions separately.

## Eliminate the result at the call site

Start with a defined direct function, a private whole-result capture and
an immediate consumer that selects a scalar field or simply continues.
The [aggregate ABI contract](../NIR_TARGET_SHAPE.md#aggregate-call-boundaries)
applies to every surviving call. Keep the following rewrite local to the
caller's graph.

1. **Find a closed use.** Match by routine, signature, block, local and
   temporary IDs, exact nominal type, byte offsets and extents. Inventory
   the result's reads, writes, address uses, copies, effects and terminators.
   Account for every path through validation, dispatch and extraction.
   Decline on an escaping address, whole-value observer, ambiguous definition
   or later reuse that could see missing bytes.
2. **Preserve evaluation.** Retain the original destination computation,
   earlier operands and argument captures, in order. Bind actuals once.
   Clone only a bounded acyclic region with fresh IDs and remapped places,
   effects, branches and source locations. Preserve by-value parameter
   independence. An inlined callee return selects a caller continuation.
   Only the caller's existing failure code may return from the caller.
3. **Follow each producer exit.** For a private returned image, find the
   reaching stores for the exact bytes tested and consumed. Substitute
   proven values into the caller's existing comparisons. Fold a branch
   only when its condition is established. A known outer tag says nothing
   about an unvalidated inner tag. Keep all required nested checks and
   fault edges.
4. **Pass the scalar on the successful edge.** Use the saved scalar of
   the exact NIR type, with an ordinary block parameter if the fast and
   ordinary paths meet. Keep the pending store or enclosing call at the
   original continuation. A nullary success needs no block argument.
   Failure and fault edges supply no placeholder. A copied error may still
   require a complete private aggregate.
5. **Remove only dead storage.** Once no observer needs the complete image,
   remove the corresponding private stores, gap fill and copy. Recognize
   bounded internal address calculations used solely for gap stores.
   Retain all observable reads, calls and possible faults. A surviving
   whole-object copy still needs every byte backed, and a materialized
   constructor still writes its tag last. Follow the
   [variant storage contract](../VARIANT_STORAGE_CONTRACT.md).

For example, consider a producer whose success exit stores a byte `b`
at the caller's projected offset and a known tag at the tested offset.
Once the comparison folds, that exit can branch to the success block
with `b`. A second exit that copies an error record can still construct
the whole result and enter the original validation block. Both branches
retain their original effects. Neither enters the other's continuation.

The original call and its private result may remain on a slow edge.
Such a home can disappear from the fast path while still occupying RAM.
Measure dynamic transfers and allocated bytes separately.

## Reach the buffered byte without replaying effects

The first useful region can span **two direct calls**. In the current
[`NextByte` and `ReadByte`](../../embedded/modules/atari/cio.act) pair,
`NextByte` passes `@value` to `ReadByte`. A blanket rejection of every
address-taken local would miss the motivating case.

Trace that specific kind of use through the known callee. Require a
bounded write through the parameter with no escape, comparison, pointer
publication, aliasing observer or read of the previous byte. On success
the write must dominate the wrapper's load. Replace the private write
and load with the byte read from the buffer. Preserve its order relative
to the cursor update. If the proof fails, leave the call intact.

Prefer a short guard and a direct success path. On a miss, the original
call can run with the captured arguments **only** when the prefix is safe
to repeat. Allow pure computations and proven stable, nonvolatile reads
of ordinary storage. Require the same addresses and values on re-entry
to the call. Decline for a hardware read, volatile access, possible fault,
unknown pointer source, callback or visible write before the split.
Once any observable operation has executed, execution must continue
from that point. Never restart a read, refill or device operation.

Keep `Refill` and its CIO calls behind the existing empty-buffer test.
Do not clone an I/O subtree. Never assume a buffer hit from the sample's
frequency. The same rules should handle a checked lookup in a table or
a parser reading an in-memory stream without identifying any library,
field name or benchmark.

## Safety and profitability

- Treat Atari routine-static storage as persistent. Prove overwritten
  inputs and private scratch independent of other invocations and skipped
  writes. Reject re-entry, observable addresses, retained local state,
  unmodeled calls, machine blocks and unresolved aliases in the expanded
  region. An aggregate capture's purpose alone proves no such property.
  Reuse [storage analysis](../../src/nir/analysis/storage.rs) and the
  [bounded forwarding rules](../PRIVATE_AGGREGATE_BOUNDED_FORWARDING.md).
- Start with direct, nonrecursive calls, scalar or pointer inputs and a
  single immediate result consumer. Keep indirect, external and opaque
  entries on the existing path. Preserve the original callable body
  wherever it remains reachable, including a residual miss call. Credit
  a removed body only after linked reachability actually removes it.
- Screen sites once, outside the [storage optimization loop](../../src/nir.rs).
  Inspect at most the wrapper and one direct helper. Bound inspected
  operations, cloned blocks and total caller growth. Score the simplified
  region including checks, argument preparation, live temporaries, slow
  edges and branch costs. Charge retained bodies and duplicated handlers.
  `INLINE` expresses a preference. It cannot waive safety or growth limits.
- Follow the [MIR6502 goal policy](../MIR6502_OPTIMIZATION_GOALS_DESIGN.md#choosing-between-legal-candidates).
  At `-O2`, require a demonstrated saving on the shortened path within
  the existing growth budget and account separately for miss cost.
  At `-Os`, require evidence that linked bytes and occupied extent do
  not grow. A size tie requires a proved speedup. Charge the original
  routine in full while the miss path can call it. Decline when the
  evidence is insufficient. Avoid any new whole-program emission or
  allocation trial per site.
- Apply accepted edits as a batch of non-overlapping sites. Rebuild
  affected storage and use-def facts, simplify, then verify the resulting
  NIR before ABI expansion. Fail verification loudly. A second optimization
  must not keep expanding the residual call on the same slow edge.

## Implemented scope

[Logical NIR](../../src/nir/checked_results.rs) screens up to 64 direct
aggregate sites in program order. It requires a private capture, an
immediate byte tag comparison, an exclusive first arm and either no
projection or a single integer projection. A known constructor must
account for every byte of an image of at most eight bytes. The other
arm retains all original validation, handler and fault paths. Each
[producer](../../src/nir/checked_results/producer.rs) and optional helper
is bounded to 16 blocks and 64 operations. A separate direct-call
reachability check conservatively stops after 64 routines.

The [helper proof](../../src/nir/checked_results/producer/helper.rs)
requires a direct ordinary record object and a private scalar output.
A guard can reread a field of that object. The indirect data read
executes only on the hit. Every helper exit that could expose the
routine-static output must reach its unique store. A constant global
address used exclusively by the original call and its write-only
preparation slot can be formed on the miss, dropping the private slot.
Other argument evaluation stays before the guard.

[Target selection](../../src/mir6502/checked_results.rs) uses the
automatic scalar inlining limits with a separate ledger for these
logical expansions. Each call exposed consumes one site allowance,
so a two-call expansion has a 64-byte estimate limit at `-O2`. The
caller and program limits remain 128 and 256 bytes. Estimates give
no size credit for a removed body. The selector counts the bypassed
call pairs and result transfer against join costs, and separately
reports the cost of repeating the guard. Growth limits apply to these
estimates. Exact final sizes still depend on layout and placement.
The `-Os` selector declines all current expansions. The one-dispatch
change applies independently of target selection.

## Evidence required before enabling

1. Use a small non-CIO producer and consumer first. Check both constructor
   orders, nullary and scalar success, a nested error, explicit `CASE`,
   automatic forwarding and a converting `ON`. Inspect raw and optimized
   NIR and the emitted success path. Show which copies, calls and tag tests
   disappeared and why every remaining payload load is valid.
2. Exercise an address-taken output byte, mutation through an alias, a
   volatile read, a handler-only call, a failed later argument and a
   pending indexed store. Verify read counts, stack balance, caller
   continuation and unchanged destinations. Corrupt outer and active
   nested tags must still reach `Error(105)` with a returning vector.
3. Use the existing [standalone comparisons](TYPED_ERROR_PROPAGATION_RESULTS.md#reproducing-the-checks)
   at `-O2` and `-Os`. Report Flags, explicit matches and checked calls
   separately. Compare the same read strategies and include refill-heavy
   and failing inputs. Record XEX bytes, occupied storage, VM cycles,
   compiler time, candidate counts and rejection reasons.
4. Treat the direct source experiment as a reference. Report separately
   the savings from one dispatch, removing result construction and
   exposing the inner read. Keep each transformation disabled where
   it loses under the selected goal.

A register or carry-based return convention remains a separate option
for frequent calls that survive this work. Revisit it only if profiles
still attribute substantial time to those boundaries. The first experiment
requires no change to function pointers, external entry points or runtime
helpers.
