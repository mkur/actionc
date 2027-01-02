# Direct aggregate construction and assignment

Revised 29 December 2026 · Shared variant semantics · MIR6502 selection
· [Direct variant construction plan](DIRECT_VARIANT_CONSTRUCTION_IMPLEMENTATION_PLAN.md)
· [Mr. Robot size audit](benchmarks/6502-mr-robot-motion/README.md)
· [Variant storage contract](VARIANT_STORAGE_CONTRACT.md)
· [Existing aggregate forwarding](PRIVATE_AGGREGATE_FORWARDING_ACCEPTANCE.md)

**Construct variants directly whenever safe.** Compute the new value
before changing the destination. Initialize every active field and write
the tag last. Leave unused payload bytes and variant padding unspecified.
The [language contract](VARIANT_STORAGE_CONTRACT.md#what-a-constructor-defines)
applies across targets, runtimes and optimization goals.

SemIR now emits active field stores for eligible fresh bindings and
replacements. The [qualification results](benchmarks/6502-direct-variants/README.md)
show how this avoids a second linked build for all eight motion assignments.
MIR6502 still handles explicit fills and full copies in staged transfers.
The [earlier implementation plan](DIRECT_AGGREGATE_CONSTRUCTION_AND_ASSIGNMENT_IMPLEMENTATION_PLAN.md)
describes the MIR6502 work under the former zeroing requirement.

## Direct variant construction

| Expression | Required work at the destination |
|---|---|
| `robot.state=Motion.Walking` | Store tag 1. The previous phase or countdown can remain in memory. |
| `robot.state=Motion.Jumping(LaunchPhase)` | Store phase 31, then tag 2. |
| `robot.state=Motion.Teleporting(ticksLeft)` | Read the countdown once, store it, then store tag 6. |
| `robot.state=Motion.Jumping(phase-1)` | Compute the new phase once at its resolved width, store it, then store tag 2. |

These are examples from the [motion variant](../samples/mr-robot/play.act).
Use resolved constructor IDs and target layout for all types, including
generic instantiations and inline fields. On the measured Atari layout
`Walking` needs only `LDA #1` and `STA robot+9`. Omitting the independent
clear at `robot+10` saves five bytes and six cycles in `StartWalking`.
The actor stays 11 bytes. Other sites can reuse registers differently.

### When direct stores are safe

The [assignment lowerer](../src/semantic/ir/aggregate.rs) knows the
constructor and destination before allocating a saved pointer or private
aggregate. Choose the direct path there when the following facts hold.

1. The destination is known, writable and stable for the whole evaluation.
   The initial proof covers ordinary named objects and their fixed inline
   fields. Evaluate the destination once before any arguments.
2. The payloads are evaluated once, left to right. Complete every
   required read of the old value, check and potentially failing operation
   before the first replacement store. A nullary constructor has no
   payload evaluation. With one scalar argument, the
   [existing initializer proof](../src/semantic/ir/fresh.rs) can establish
   that evaluating it has no effects or faults. With several arguments,
   keep the evaluated results available until the stores. If this cannot
   be proved, stage the value.
3. Use the resolved offsets and types for the active fields. Apply the
   same construction rule recursively to nested constructors. An active
   field supplied by an existing aggregate retains its complete copy
   semantics. Publish the outer tag last.

Keep the staged path for uncertain aliasing, pointer or indexed targets
without an address proof, volatile or unknown reads, calls, possible
faults and nested validation without the required ordering proof. A
callee or error handler must see no partial replacement. Preserve any
effects it performs itself. Even a pure expression can read the old
destination. For example, a later argument may read the same storage
that an earlier field will overwrite. Capture that read before storing.

### Construction versus copying

Apply the [shared validity rule](VARIANT_STORAGE_CONTRACT.md#variant-validity)
to both direct and staged construction. Once the active fields are valid
and the final tag is written, the new value is valid. An exact typed copy
can carry that fact to the destination. For a replacement, establish the
validity of any uncertain input before the first destination store. A
failed check must leave the previous destination observable.

Validity and the safety of writing directly are independent. For example,
a function may always return a valid variant while a callback can still
observe the caller's old destination. Reusing the result's validity can
remove a check. Writing into the destination during the call still needs
a separate lifetime, alias and ordering proof.

SemIR can omit writes to constructor gaps because it knows which fields
are active. A captured constant or scalar result is sufficient for a
direct store. Do not allocate a contiguous snapshot just to rediscover
these facts in MIR6502. A proven direct constructor enters the ordinary
pipeline once, with no staged control image or linked profitability trial.
This holds with peepholes disabled as well as under `-Os`, `-O2` and `-O3`.

A staged constructor writes its tag last in the private object. An actual
whole-value transfer still copies the full extent in the established
order. A missing store gives the backend no byte value to forward.
Keep the complete-coverage, physical observation and layout checks for
all surviving copies. An unrelated candidate can still justify a linked
comparison. No selector may infer a variant from a tag-shaped byte store.

## Why this matters

The [bounded-selection measurements](benchmarks/6502-bounded-selection/work.csv)
show 83 emission requests for the Mr. Robot practice build at `-O2`.
Tracing the eight assignments revealed one full linked comparison. The
staged image accounted for 42 requests and the direct image for 41. The
direct image won by 397 bytes. Both images had already been built.

An isolated prototype at `fd574ee7` with local edits lowered all eight
assignments directly **while still clearing gaps**. In single instrumented
runs, `-O2` went from 83 to 41 requests and 22.28 to 10.97 seconds.
The XEX grew from 15,768 to 15,769 bytes. `Jump` shrank by four bytes,
`Travel` (now `Teleport`) grew by three and `Fall` by two as store order
changed register reuse. With the inactive clears omitted, the [paired release measurements](benchmarks/6502-direct-variants/README.md)
show a 15,749-byte image and the same 41 emission requests.

### Original size audit with mandatory clearing

The [motion variant](../samples/mr-robot/play.act) gives a jump its phase
and a trip its remaining time. It keeps the actor at 11 bytes and removes
one global byte. The 22-room standalone Atari XEX at `-O3` nevertheless
grew from 24,885 to 25,601 bytes. The eight assignments alone occupy
448 bytes of instructions and 32 bytes of inline temporaries in the audited
build. Four representative sites illustrate the difference.

| Assignment | Bytes under the former rule | Audited code | Original direct store estimate |
|---|---|---:|---:|
| `robot.state=Motion.Walking` | Tag 1, unused byte 0 | 73 | 10 |
| `robot.state=Motion.Jumping(LaunchPhase)` | Tag 2, phase 31 | 37 | 10 |
| `robot.state=Motion.Teleporting(ticksLeft)` | Tag 6, captured countdown | 40 | 11 |
| `robot.state=Motion.Jumping(phase-1)` | Tag 2, computed phase | 42 | 13 |

Code sizes are in bytes and exclude returns. The constants
come from the measured layout. Selection works for any proven layout.

The [explicit-zero control](benchmarks/6502-mr-robot-motion/README.md#why-an-empty-state-is-expensive)
saved **164 linked bytes** by making the same zero visible to existing copy
forwarding. The broader estimate of **364 code bytes and up to 32 data
bytes** includes that opportunity. It assumes available registers and
removable homes. Neither figure is a required saving. The remaining growth
includes input record copies, control flow, audio and tag checks.

## Meaning and ownership

[Fresh initialization](PRIVATE_AGGREGATE_FRESH_INITIALIZATION.md) can write
straight into an unpublished object. Replacement has an old value that a
payload expression, a callee or a fault handler can observe. Keep the two
cases distinct.

| Layer | Responsibility |
|---|---|
| SemIR | Resolve the active fields and tag. Choose direct construction or staging. Preserve destination and payload evaluation, validation, overlap checks and fault order. |
| NIR | Represent those operations by verified storage IDs, byte offsets, typed loads, stores, temporary values, effects, control flow and `CopyBytes`. Preserve capture provenance. Shared forwarding keeps its current snapshot and ABI contracts. |
| MIR6502 | Prove local byte coverage, fixed addressing and safe removal of temporary writes and storage. Select register use, addressing modes and physical placement. Verify the selected and expanded forms. |
| Emission | Produce the selected instructions and provide actual ranges, addresses and sizes for verification and costing. |

Use the existing typed operations. The classic backend and NIR consumers
share the SemIR decision. No new syntax, NIR operation, aggregate layout,
calling convention or backend lookup into SemIR is needed. Retain required
checks on uncertain self-copies, invalid-tag and partial-overlap faults, and snapshot
semantics for overlapping ordinary copies. Neither construction nor
copying promises atomicity or interrupt isolation.

## Recognizing a single constant byte

[Tiny constant fills](../src/mir6502/materialize/tiny_fills.rs) can
replace a bounded counted loop. A range of length one skips the loop.
When an actual fill uses a saved pointer and constant index, the computed
store can prevent [copy forwarding](../src/mir6502/materialize/copy_values.rs)
from finding all the direct writes. Never synthesize a fill to make a
partially defined capture eligible.

Extend the same pre-home selection with a straight-line case. Trace the
store's actual address operand through unique word definitions and moves
to the address of one ordinary local. Prove a constant BYTE value, unit
scale and a single in-bounds byte after adding the base offset, index and
displacement with checked arithmetic. Reject wrapping and uncertain
widths. Accept a nonzero constant on the same evidence.

Replace the computed store with a direct store to that local byte at the
same point. Preserve every other write, including the later tag. Require
the address computation and any saved pointer removed with it to have
only the enumerated uses. The saved pointer can be written without ever
being reloaded. Prove that write unobservable before deleting it.

Use the same recognition in copy costing and ordinary materialization,
including when copy forwarding is disabled. A second visit must make no
change. Keep the existing loop rule and its cost bound separate. The
lower bound for a counted loop says nothing about a single store.

## Direct transfer of a complete value

Start with a straight-line region in one basic block of verified
pre-materialization MIR. Limit the search to 64 operations preceding
the copy and use the existing small-copy limit of one through eight bytes.
Allow an ordinary writable global or a constant-offset inline field of
one, with a proved extent in compiler-allocated storage. The global may
be observable. The optimization must preserve its writes.

| Required evidence | Consequence |
|---|---|
| One destination address derived from a stable global ID and checked offset, optionally saved and reloaded through one word cell proved unchanged through its last use | The final transfer can address the same bytes directly. Keep the address as a relocatable storage reference. |
| One nonvolatile, whole `CopyBytes` from an ordinary local `AggregateCapture` at offset zero | The copy provides the exact extent and the point at which the destination may change. |
| Every source byte has a reaching constant or uniquely defined virtual temporary lane available at that copy | The selector can supply each final byte without reading a mutable location again. |
| No alternative entry, intervening aliasing write, call, helper, fault, machine block, volatile access or unknown effect in the matched computation | The captured address and bytes remain valid throughout the region. |

Use [captured byte selection](../src/mir6502/materialize/copy_values.rs)
and the [direct copy endpoint](../src/mir6502/materialize/copies.rs).
Allow inert scalar evaluation, including the captured subtraction in
`Jumping(phase-1)`. Preserve its width and evaluation point. Track both
lanes of a word. A live register, mutable pointer cell or repeated source
read cannot stand in for a captured lane.

The proof applies to records, unions and variants whenever the same
complete image exists. A write to one union member alone cannot define
the rest of the union. Keep dynamic indices, pointer destinations,
absolute or externally placed objects, volatile memory, aggregate calls
and hidden return buffers on their existing paths. A statically known
hardware address is still a hardware access.

### Forwarding, store removal and storage removal

These are separate permissions. Retain the strongest verified fallback
when a later permission is missing.

1. **Forward the values.** Preserve input evaluations and original
   temporary stores. At the copy, write the captured lanes to the proven
   destination. The existing indirect endpoint remains available if
   direct addressing fails.
2. **Remove unobservable writes.** Prove the capture and each pointer
   cell separately. Account for all definitions, reads, address uses,
   terminators, aliases, data and machine relocations, entry paths and
   routine-static lifetime across invocations. A surviving observer
   requires the corresponding write. Keep producers with other uses.
3. **Remove unused homes.** A dead write does not prove a dead allocation.
   Remove a slot only when no surviving reference, initializer, alias,
   ABI role or physical observation needs it. Recompute the layout.

Use the [shared ownership rules](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#three-independent-facts).
`AggregateCapture` supplies provenance alone. Scalar pointer cells may be
ordinary storage. Neither a generated spelling nor the lack of a later
read in one block proves privacy. Account explicitly for the internal
address uses being removed. An unaccounted escape rejects removal.

This is a distinct destination proof from [terminal constructor returns](MIR6502_PSEUDO_MACHINE_CONTRACT.md#unobserved-constructor-stores).
Keep their caller census, result-buffer and physical alias rules intact.
Do not treat an incoming result pointer as a fixed global field.

## Placement and selection

The following comparisons concern MIR6502 changes to existing copies,
fills and storage. Safe direct construction in SemIR creates no temporary
object for MIR6502 to remove or relocate.

**A local saving must leave the rest of the program eligible for zero-page
placement.** In the original regression, forwarding a small copy discarded
the placement checkpoint for the entire image. The [current guard](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#selection-boundary-and-lifetime-rules)
keeps forwarding resumable and prevents replay after an untracked physical
proof. Preserve that guard.

Use the following distinction for both opportunities.

- A proof based entirely on the selected logical operations and storage
  identities can travel with that exact [prepared input](../src/mir6502/preparation.rs).
  Retain the normal checkpoint if one exists. A changed input needs a new
  proof. Never recreate a checkpoint discarded by an earlier selection.
- If removal depends on physical separation, keep the verified control
  image and attach the outstanding checks to the candidate. Identify the
  affected ranges by routine, object, offset and extent. Check observed
  bytes of removed objects in the control layout. Check surviving and
  relocated objects in their respective layouts. Include fixed addresses,
  symbolic and numeric observations, scratch, ABI traffic and live ZP
  bindings. Missing identity or layout evidence fails the proof.
- Recheck those obligations whenever placement or late layout changes.
  Resolve each range against its owning image. An address or spill ID from
  one materialization cannot identify a cell in another. A failed trial
  keeps the previous verified image and matching input. If the pipeline
  cannot carry a required check through replay, decline that removal and
  keep placement available on the fallback.

Keep the checks local to the selected candidate. No global proof cache,
new allocator or general alias analysis is required. Reporting and tracing
must produce the same selection and binary as an ordinary build.

### Cost policy

Offer verified size and speed wins in the [common pipeline](MIR6502_OPTIMIZATION_GOALS_DESIGN.md)
under `-Os`, `-O2` and `-O3`. Preserve the existing peephole and feature-off
paths. A size-only result follows the selected goal's timing rules. Unknown
timing cannot justify a speed-mode win.

Use the current best legal strategy as control, including existing fills,
copy forwarding and placement. Price the complete direct form even when
forwarding alone would save nothing. Intermediate rewrites need not win
separately. Group independent sites in one bounded proposal and reuse
[selector measurements](MIR6502_EMISSION_MEASUREMENT_DESIGN.md). Avoid a
whole-program search per assignment.

For initial acceptance require a smaller final load image, no growth in
affected procedure code or inline homes and no additional occupied ZP
bytes. Compare both candidates after the same opportunity for placement
and final layout. Check execution cost on the changed paths, including
spills, register saves and page effects. Keep the control on a tie, missing
measurement, verification failure or failed proof. Programs without a
candidate should incur no extra materialization or emission.

## Acceptance evidence

Check the [shared initialization tests](../tests/variant_initialization.rs)
on all target layouts, including aligned native fields. Exercise classic
and MIR6502 execution on both Atari runtimes. Separate the language checks
from instruction and storage checks. A zero in an unused byte is allowed
even when the direct path emitted no store to that byte.

| Question | Evidence |
|---|---|
| Does direct construction avoid staging? | Inspect SemIR and verified NIR for nullary, constant and computed payloads. Require no saved pointer, aggregate capture or final copy for eligible fixed destinations. In an isolated case require no linked aggregate trial. |
| Are only defined bytes required? | Preload unused bytes with nonzero values. Check the tag, every active field and neighboring guards after repeated replacements. Exercise inactive invalid nested tags and alignment gaps. Check that the direct path emits no gap clear. |
| Does a real copy remain intact? | Seed the source with known bytes, including padding and unused union storage. Compare the full copied extent. Require a missing source lane to block whole-copy forwarding. |
| Does an explicit fill still work? | Compare zero and nonzero constants, one byte, two bytes and the eight-byte boundary. Check the last legal offset, out-of-bounds and wrapping cases with forwarding enabled and disabled. |
| Can the original semantics still be observed? | Test aliasing, repeated entry, an escaped pointer cell, a later payload that calls or faults, volatile and absolute storage, machine relocations, invalid nested tags, checked self-copy and both overlap directions. Compare ordered writes, fault identity and destination bytes on failure. |
| Does placement survive? | Exercise an unrelated routine with profitable ZP parameters. Force an alias in only the old or the proposed layout, including an observation after relocation. Test a rejected trial, a retained home, a removed home and report replay. Check the selected image, bindings and diagnostics. |
| Is the improvement general? | Run small record, union and variant cases on both runtimes and all three goals. Verify pre-materialization, expanded MIR and final emission. Compare XEX bytes, affected routine cycles, inline storage, ZP usage, compilation time and emission counts against paired controls. |

Use the existing [tiny fill](../tools/vm-runtime-tests/tests/tiny_fills.rs),
[copy](../tools/vm-runtime-tests/tests/copy_values.rs),
[constructor](../tools/vm-runtime-tests/tests/constructor_storage.rs) and
[variant](../tools/vm-runtime-tests/tests/variants.rs) VM cases. Keep
negative cases that prove the original path runs when evidence is missing.

**Mr. Robot is the primary application check.** Use the unmodified variant
source. Compare the eight sites from the [audit](benchmarks/6502-mr-robot-motion/README.md)
and check for a tag store alone in empty states and two direct stores for
a constant byte payload. Compare the payload only for `Jumping` and
`Teleporting` in the [VM](../tools/vm-runtime-tests/tests/mr_robot.rs) and
[replay](../tools/mr-robot/replay.py) checks. Report emission requests,
compile time and constructor savings separately from any change in
`Walk`, audio, validation, inlining or placement.

Run the [practice VM tests](../tools/vm-runtime-tests/tests/mr_robot.rs)
and [both 22-room PAL progressions](../samples/mr-robot/README.md#build-and-test)
at `$3000`. Preserve room outcomes, scores, reserves, redraws, sound and
the two fuse updates on arrival. Require zero missed gameplay deadlines
and no overlap with the work font at `$9800`. The audited Datamost build
left 675 bytes and about four scanlines at peak. Rebuild the control with
the same compiler and flags for every comparison.
