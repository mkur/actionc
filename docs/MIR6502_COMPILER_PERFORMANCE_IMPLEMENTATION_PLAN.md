# MIR6502 compiler performance implementation plan

29 December 2026 · Standalone · [Refactor note and M4 Pro profiles](MIR6502_COMPILER_PERFORMANCE_REFACTOR.md)

The [standalone report](benchmarks/6502-compiler-performance/README.md)
records the outcome of each slice against the reference at `9d66a132`.
The links below point to the current implementation. The plan describes
the starting point and the alternatives considered.

**Keep every optimization decision and produce the same XEX.** First
remove duplicate instruction classification in entry-flag analysis. Change storage
only after measuring how many entries each field holds. Extend the lifetime
of a computed fact only when two consumers demonstrably need it.

Work in the order below. Each numbered slice ends in a separate commit
with its focused tests and measurements. Where a slice lists independent
experiments, measure and commit each separately. Record a losing experiment
in the benchmark report and drop the production change. Use the last
accepted build for the next comparison.

| Slice | First deliverable | Evidence to advance |
|---|---|---|
| 1 | Repeatable standalone benchmark | Two builds of the same source agree on outputs and work |
| 2 | One classification per entry-flag transfer | One fewer classification per affected transfer |
| 3 | Inline storage for frequent short lists | Fewer requests with overflow, copying and memory costs measured |
| 4 | Shared inputs to post-home analyses | One construction per requesting snapshot, with equal answers |
| 5 | Less repeated work in callee analysis | Fewer allocations or replayed operations per solve |
| 6 | Less repeated work in placement trials | Measured benefit with identical trial outcomes and rollback |

Keep the changes inside MIR6502 and the benchmark tools. Preserve the
current search order, budgets, target ABI, verifier boundaries and final
layout checks. Keep calls, opaque machine blocks, pointer stores and
observable memory accesses conservative. Changes to the shared solver,
other backends, compiler flags or optimization policy would need separate
design and validation.

## 1. Capture the reference and make measurement repeatable

Add a small driver, allocation probe and report under
`docs/benchmarks/6502-compiler-performance/`. Keep compiler copies, traces,
listings, generated modules and executables under an ignored work directory.
Use a fresh release build of the pre-change tree as the fixed reference
throughout. Record the revision, any source differences, Rust version,
host, allocator environment, command arguments and input hashes.

Use the [application jobs](benchmarks/6502-bounded-selection/matrix.py)
and [reference input hashes](benchmarks/6502-inline-profitability/inputs.csv).
Prepare the [full game modules](../samples/mr-robot/README.md#build-and-test)
and use only the [`cases()` generator](benchmarks/6502-address-across-calls/focused.py)
to write the four small manifest inputs. Save `matrix.inputs(work)` as
`inputs.csv` in the work directory. The default matrix includes cartridge
jobs. Select the named cases below and require `--runtime standalone`
before launching any compiler. Use the first two rows during development.

| Case | Origin | Source lines | Reference XEX bytes at `-O2` | Materializations | Rewrite snapshots |
|---|---|---:|---:|---:|---:|
| `robot-full` | `$3000` | 2,323 | 25,170 | 10 | 82,202 |
| `tn-standalone` | `$2C00` | 2,356 | 9,182 | 3 | 24,232 |
| `robot-standalone` (practice) | `$3000` | 1,897 | 15,738 | 10 | 79,959 |

These are [build C controls](benchmarks/6502-inline-profitability/images.csv)
at `88adfa71`. Check the fresh reference against them when the inputs match.
Explain any divergence before attributing a change to the refactor.

### Separate the measurements

1. **Time normal binaries.** Build `actionc` and `actionc-emit` in release
   mode with the lockfile. Give the [serial driver](benchmarks/6502-bounded-selection/measure.py)
   single-letter directories A and B for the preceding and candidate
   binaries. Set `--control` to the fixed reference directory containing
   `<goal>/<case>.xex`. Pass `--builds AB`, `--cases robot-full tn-standalone`,
   `--goals O2`, `--rounds 3` and a fresh `--output` path for each pair.
   Leave `MallocNanoZone` unset on macOS
   for both builds. Exclude warm-ups and record each wall time, CPU time,
   peak RSS and output hash. Keep reports and tracing off during timing.
2. **Count requests.** Link a separate executable to the same release
   library and call the [ordinary CLI entry](../src/cli.rs#L55). Wrap the
   system allocator. Count successful allocations, zeroed allocations and
   reallocations once each. Charge the full requested size to cumulative
   bytes and the size difference to live bytes on reallocation. Track
   peak live bytes and size bins. Check the accounting on a known sequence
   of allocations, growth, shrinkage and frees.
3. **Attribute costs.** In a separate run, sample approximately one in
   1,024 requests using a deterministic hash of the request number.
   Capture frames without allocating inside the hook and symbolize offline.
   Report sample counts, unresolved frames and the nearest compiler
   function. Keep CPU sampling separate. Repeat the macOS 1 ms worker
   profile after slices 3 and 5 to choose the next target.
4. **Count analysis work.** Follow the [instrumentation example](benchmarks/6502-tn-reprofile/instrument.py)
   in a disposable copy.
   Count base and post-home classification calls separately, including
   nested calls. Record final lengths per collection field and view,
   entry-flag transfers, snapshot requests by consumer, CFG builds,
   solver invocations, block evaluations and placement resumes. Keep
   counters out of timed binaries. Collect existing [phase traces](MIR6502_PHASE_TRACING.md)
   separately for work totals and ordered decisions. Use `--counts` for
   totals. Capture complete decision events in a separate trace and check
   for truncation before comparing proposals. Exclude host timings from
   event comparisons.

**Exit check.** Run the harness with identical sources in A and B. All
normal, instrumented and traced builds must match the reference XEX.
Compare ordered proposals, decisions, reasons, costs and diagnostics.
Check that the harness detects a deliberately mismatched control in a
temporary directory. Exercise LF and CRLF through any new source
instrumentation. Compare binary inputs and outputs as exact bytes.

## 2. Remove duplicate entry-flag classification

In [machine liveness](../src/mir6502/analysis/machine_liveness.rs#L449),
extract the body of `op_transfer` that consumes an already classified
operation. Pass it the operation, a borrowed `MirOpEffectSummary` and
the current callee summaries. Keep the existing ordinary entry point.

Have [`entry_flag_transfer`](../src/mir6502/analysis/machine_liveness.rs#L490)
classify once and use that helper with the same conservative callee
defaults as today. Apply the extra entry-flag observations afterwards.
Preserve the custom call transfer path, which can bypass classification.
Cover both the whole-routine solve and `flags_observed_before_tail`.

**Exit check.** Compare reads and guaranteed writes against the old
transfer in unit tests. Include carry consumption, unknown flag effects,
known X/Y preservation, incomplete clobbers and opaque machine blocks.
Use the [callee-entry fixture](../fixtures/runtime/callee_entry_flags.act)
at `$3000` and `$41C7` with standalone output. Reconcile the drop in
`classify_op` calls with the original number of entry-flag transfers.

## 3. Remove small allocations from memory effects

Start from the six lists in [`MirMemoryEffects`](../src/mir6502/analysis/effects.rs#L162).
For each, publish the frequency of lengths 0, 1, 2 and greater, peak
length, first allocations, growth and bytes copied. Count ordinary,
post-home and terminator results separately. The observed 32-byte and
48-byte requests describe initial vector capacity.

| Change | Fields | Semantics to preserve |
|---|---|---|
| 3a. Storage identities | `direct_references`, `address_references`, `reads`, `definite_writes` | Address taking, point queries, first occurrence and byte offsets |
| 3b. Ranges | `direct_reads`, `direct_writes` | Exact base and width, distinct overlapping ranges and order |

Start with a safe empty, single-element and vector representation for
fields where one element covers the common case. Compare a larger inline
capacity only if the distribution supports it. Keep a growable fallback.
Keep uniqueness in the [existing insertion helpers](../src/mir6502/analysis/effects.rs#L2037).
Preserve borrowed iteration, owned iteration, equality and cloning. Audit
consumers for accidental conversion back to a vector. Leave sparse fields
alone when larger summaries would cost more to initialize or move.

**Exit check.** Run the same classifier with the original vector storage
and the candidate representation in test builds. Compare every logical
field, including order, after both ordinary classification and
[post-home argument reads](../src/mir6502/analysis/effects.rs#L1715).
Exercise duplicate insertion before and after overflow, byte and word
reads, overlapping ranges, conditional high-byte writes, spilled values,
address-only references, volatile memory and calls with many arguments.
Report the size of `MirMemoryEffects` and `MirOpEffectSummary`, allocation
counts, peak memory and whole-build times after each change. Consider
ordered sets in a separate experiment only if the new profile warrants it.

## 4. Share local analysis inputs within one snapshot

Measure how often the same [post-home snapshot](../src/mir6502/analysis/posthome.rs#L104)
serves both home liveness and reaching definitions. In the reference,
[`MirHomeLiveness`](../src/mir6502/analysis/home_liveness.rs#L107) and
[`MirHomeDefinitions`](../src/mir6502/analysis/home_definitions.rs#L162)
each collect the set of observable storage locations and then compute
each instruction's reads and writes against that set.

1. If most requests reach only one consumer, first measure duplicate
   classification between [collecting homes](../src/mir6502/analysis/home_liveness.rs#L335)
   and [building transfers](../src/mir6502/analysis/home_liveness.rs#L452).
   Try retaining only the home and address facts needed for the second
   walk. Expand unknown accesses after the complete set of homes is known.
2. Where both consumers run, build their common inputs lazily in the
   existing snapshot. Both results currently own their transfer maps.
   Share immutable ownership or borrow from the snapshot without cloning
   the maps. Keep definitions, liveness, private aliases and explicit
   initialization proofs separate.
3. Keep callers that supply additional entry reads or specialized transfers
   on their own path. Preserve projected comparison spills, pointer pairs,
   terminator reads and return homes. Keep base effects distinct from
   post-home effects, where a call reads its prepared arguments.

**Exit check.** Extend the [lazy snapshot test](../src/mir6502/analysis/posthome.rs#L205).
Request neither analysis, each one alone and both in either order. Compare
all site queries with fresh construction. Exercise a loop, an unreachable
block, overlapping call arguments, opaque reads and possible writes that
cannot kill an earlier definition. Repeat after editing or rolling back
a routine and with different siblings that have the same ID and generation.
Drop shared inputs with their snapshot. If reuse is rare or retention costs
more than it saves, keep the direct path and publish the measurements.

## 5. Reduce work inside a callee solve

Profile [`solve_exit_facts`](../src/mir6502/analysis/known_callees.rs#L437)
again. Count routine visits, CFG constructions, register preservation
solves, state copies and operations replayed by site queries. Select
independently measurable changes from the following candidates.

- **5a. Reduce temporary storage.** [Register preservation](../src/mir6502/analysis/known_callees.rs#L752)
  copies the solver's output into another map. Try reading `out_state`
  directly for reachable returns. Measure the cost of retaining the input
  states too. If scratch vectors dominate instead, reuse their capacity
  within one solve and clear their contents between routines. Preserve
  missing-state fallbacks.
- **5b. Read return facts once.** [Routine summaries](../src/mir6502/analysis/known_callees.rs#L592)
  originally queried A and the N/Z value separately at a return. Each query
  [replayed the block](../src/mir6502/analysis/machine_values.rs#L420).
  Compare a single paired query against both original queries. For a
  reachable `Return`, test whether the solved block outputs supply both
  values directly. A site query observes state before the terminator.
  Prove preservation of [A](../src/mir6502/analysis/machine_values.rs#L1248)
  and [flags](../src/mir6502/analysis/machine_values.rs#L1267) before using
  output facts. Keep the general site query for other terminators.
- **5c. Reuse a CFG across rounds if repeated builds remain expensive.**
  Tie it to the exact immutable routine view used by this solve, including
  any capture substitution. Drop it at the end of the solve. Continue
  recomputing facts that depend on changed callees or handler context.

**Exit check.** Compare complete summaries against the unmodified solver,
including X/Y preservation, return values, reads, writes and unknowns.
Cover multiple agreeing and disagreeing returns, no reachable return,
recursion, indirect calls, a changed descendant and the second handler
solve. Preserve whole-round publication, revisit rules and conservative
fallbacks. Keep [shared dataflow](../src/analysis/dataflow.rs) unchanged.

## 6. Reduce repeated work in placement trials

First attribute work to each [proposal](../src/mir6502/parameter_homes.rs#L376)
and [resumed image](../src/mir6502/preparation.rs#L236). Separate time
spent collecting call facts, lowering routines, checking storage,
verifying MIR and measuring the final layout. Count rejected trials too.
Distinguish [routine prefix hits](../src/mir6502/materialize/prefix.rs)
from actual executions. Use these measurements to select one repeated
computation.

Start by checking whether multiple [residence analyses](../src/mir6502/parameter_homes/calls.rs)
ask for the same immutable callee facts within a single candidate at
the same stage and origin. Keep mutable entry lookups, planned writer
homes and handler observations local to their owner. If there are no
useful duplicates, record that result and choose the next measured cost.

For reuse between trials, document every input to the chosen computation
and apply the [typed equality rules](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#first-reusable-work).
Include any additional call, storage and machine dependencies. Recompute
on uncertainty. Keep only the selected input and one trial. Never carry
spill IDs across recoloring, reuse a physical proof for a new layout or
skip a verifier call. Keep the existing trial order and profitability test.

**Exit check.** In a test build, recompute each proposed hit and compare
the complete result. Change one dependency at a time to force a miss.
Exercise smaller, equal, larger and invalid proposals. Check
[relocation and selection](../src/mir6502/parameter_homes.rs#L408) and
verify that a failed or rejected proposal restores the exact input,
executable, costs and reservations used by the next trial. Include a
successful trial followed by a rejection. Count comparison, copying and
retention costs. Keep full recomputation if there is no measurable gain.

## Checks and reporting

Run the relevant checks as each change lands. Use filtered library tests
for pure analyses and explicitly standalone compiler and VM cases.

| Slice | Focused coverage |
|---|---|
| 1 | Counter accounting, mismatched controls, source manifests, run order and trace isolation |
| 2 | `machine_liveness::tests`, entry flags and the [VM observer](../tools/vm-runtime-tests/tests/callee_entry_flags.rs) |
| 3 | `effects::tests`, `machine_definitions_tests`, memory consumers and [home invalidation](../tests/mir6502_home_value_invalidation.rs) |
| 4 | `posthome::tests`, `home_liveness::tests`, `home_definitions::tests` and rewrite generation checks |
| 5 | `known_callees::tests`, `machine_values::tests` and [callee fact VM cases](../tools/vm-runtime-tests/tests/callee_facts.rs) |
| 6 | Placement acceptance and rollback, [parameter homes](../tests/mir6502_parameter_homes.rs) and [cross-call homes](../tools/vm-runtime-tests/tests/cross_call_homes.rs) |

Several linked tests loop over both runtimes internally. Extract a helper
parameterized by runtime and expose a standalone-only test where needed.
Retain the other cases for CI. Run only the standalone test by exact name.
Normalize newline-sensitive host text and exercise both LF and CRLF through
changed fixture paths. Preserve binary and ATASCII comparisons.

For each retained change, publish before and after counts and median
times with ranges for both development cases. Follow the [repeat rule](benchmarks/6502-inline-profitability/repeat.py)
for a spread above 5% of the minimum or a median slowdown above 2%.
Repeat that pair in reverse order and keep all observations. Investigate
any output, diagnostic or decision difference. Require a demonstrated
reduction in work without a repeatable slowdown or unexplained increase
in peak memory on either case.

Finish with `--cases robot-full tn-standalone robot-standalone` and
`--goals O2 O3 Os` in the measurement driver.
Compare the nine XEX files, listings, diagnostics and ordered decisions
against the fixed reference. Run the [Mr. Robot VM tests](../tools/vm-runtime-tests/tests/mr_robot.rs)
and the [standalone TN file-copy test](../tools/vm-runtime-tests/tests/tn_dispatch.rs#L515).
Report changes in wall time, requests, bytes, live memory, RSS and
compiler work against the original build and the preceding slice. Record
progress toward the [time goals](MIR6502_COMPILER_PERFORMANCE_REFACTOR.md#acceptance-and-targets)
and the largest remaining measured cost.
