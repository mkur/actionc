# MIR6502 compiler performance refactor

29 December 2026 · Standalone · [Implementation plan](MIR6502_COMPILER_PERFORMANCE_IMPLEMENTATION_PLAN.md) · [Routine reuse design](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#ownership-and-memory)

The [standalone measurements](benchmarks/6502-compiler-performance/README.md)
show that the first six slices reduced full-game compile time by 10.7%
and TN compile time by 10.1% at `-O2`. Allocation requests fell by 31.2%
and 29.4%. The estimates below describe the original profile.

The next proposal, [selection and layout before emission](MIR6502_SELECTION_AND_LAYOUT_DESIGN.md),
addresses the number of complete builds and instruction walks. It separates
output-preserving changes from changes to the optimization policy.

**Start by reducing the cost of describing what one 6502 instruction
reads and writes.** Two helpers that grow short vectors account for an
estimated 35.1 million allocation requests in Mr. Robot and 9.8 million in
TN, about 31% of each total. Then measure how often the compiler rebuilds
the same facts during optimization trials.

The goal is to compile the same program faster. Keep the optimizer's
choices, diagnostics, verification and emitted bytes unchanged. The earlier
[compile-time audit](benchmarks/6502-mr-robot-compile-time/README.md#recommended-priorities)
proposed revisiting allocation after bounding the search. This note covers
that work inside MIR6502.

## Standalone baseline

Apple M4 Pro, macOS 15.8.5, Rust 1.99, release compiler `88adfa71`
([build C](benchmarks/6502-inline-profitability/README.md#controls)).
Use `-O2 --runtime standalone` with the full 22-room game at `$3000`
and TN at `$2C00`. The [input hashes](benchmarks/6502-inline-profitability/inputs.csv)
include the [generated game modules](../samples/mr-robot/README.md#build-and-test).

| Program | Source lines | `MallocNanoZone=0` | Variable unset | Lines/s with variable unset |
|---|---:|---:|---:|---:|
| Mr. Robot | 2,323 | 8.011 s | 5.974 s | 389 |
| TN | 2,356 | 2.226 s | 1.663 s | 1,417 |

Each time is the median of three serial CLI runs, alternating which
environment ran first. Timing includes startup, input and XEX writing.
All 12 outputs matched the [reference images](benchmarks/6502-inline-profitability/images.csv)
byte for byte. Removing the inherited allocator override cut wall time by
about 25% on this host. Use the unset column for future comparisons and
record the environment with each run. This gain required no compiler change.

### Where the compiler allocates

A temporary Rust global allocator wrapper counted allocations, zeroed
allocations and reallocations in separate runs from timing. Cumulative
bytes count the full new size of each request. Peak live bytes count
outstanding Rust allocations in a separate tracing run and exclude
allocator overhead and other process memory.

| Measurement | Mr. Robot | TN |
|---|---:|---:|
| Allocation requests | 112,838,055 | 32,058,685 |
| Of which reallocations | 1,294,242 | 280,814 |
| Requests up to 256 bytes | 94,489,632 | 24,784,045 |
| Cumulative requested bytes | 15.68 GB | 5.18 GB |
| Peak live bytes | 109.7 MiB | 61.0 MiB |
| Sampled request stacks | 110,318 | 31,338 |

The tracer hashed each request number to sample approximately one request
in 1,024. Each sample counted toward the nearest compiler function on
the stack after skipping allocator and library frames. The two helpers
are included in the first row.

| Allocation site | Mr. Robot | TN |
|---|---:|---:|
| [Instruction effects](../src/mir6502/analysis/effects.rs) | 52.0% | 42.2% |
| ↳ `push_unique_mem` | 18.7% | 19.0% |
| ↳ `push_unique_range` | 12.4% | 11.6% |
| [Control-flow graphs](../src/mir6502/analysis/cfg.rs) | 7.2% | 8.9% |
| [Shared dataflow solver](../src/analysis/dataflow.rs) | 6.0% | 9.5% |

All sampled requests from the [two helpers](../src/mir6502/analysis/effects.rs#L2037)
were initial vector allocations of 32 and 48 bytes respectively. A
[single read](../src/mir6502/analysis/effects.rs#L1595) can allocate three
vectors for the accessed range, the point read and the referenced storage.
Each answers a different query. A first allocation tells us nothing about
the final number of entries. Measure that distribution before choosing
inline capacity.

### Where the compiler spends time

macOS `sample` took 5,280 worker samples for Mr. Robot and 1,480 for TN
at 1 ms intervals with the allocator override unset. Inclusive rows
overlap. The allocator row counts only the innermost frame.

| Sampled work | Mr. Robot | TN |
|---|---:|---:|
| MIR6502 output generation | 96.1% | 99.9% |
| Parameter-placement trials and downstream work | 32.5% | 45.5% |
| Callee exit facts | 19.2% | 32.0% |
| MIR verification | 13.5% | 16.2% |
| `classify_op` and its callees | 13.1% | 12.6% |
| System allocator, including frees | 24.6% | 26.7% |

Fewer requests alone cannot predict the speedup. Mr. Robot also runs
more alternatives for a similar number of source lines. The separate
[compiler work counts](benchmarks/6502-inline-profitability/README.md#compiler-work)
show 10 materializations and 82,202 rewrite analysis snapshots for the
game against 3 and 24,232 for TN. A snapshot can build facts lazily.
Count actual computations as well as snapshots.

## Design rules

**Avoid per-instruction heap allocation in frequently executed analyses
where practical. Reuse computed facts while their inputs remain unchanged.**

- Keep one definition of instruction effects. Preserve point and range
  queries, address taking, access order, possible writes and guaranteed
  definitions. Retain conservative handling of calls, machine blocks,
  pointer writes, absolute memory and hardware registers.
- Keep reusable facts with the immutable routine that owns them. The
  [pre-home](../src/mir6502/analysis/prehome.rs) and
  [post-home](../src/mir6502/analysis/posthome.rs) snapshots already
  provide a lifetime for local analysis. A generation number alone
  cannot distinguish two candidate routines. Discard site-indexed facts
  when the snapshot ends or a rewrite changes the routine.
- Separate facts derived from an operation alone from conclusions that
  depend on callee summaries, homes, memory maps or layout. Recompute
  dependent facts whenever an input changes or equality is uncertain.
  Keep the [existing limits on reuse across trials](MIR6502_BOUNDED_SELECTION_AND_ROUTINE_REUSE_DESIGN.md#first-reusable-work).
- Reuse scratch capacity within a solve. Reset all logical contents
  between uses and release storage with its owner. Measure retained
  bytes, cloning and initialization costs alongside allocation counts.

## Implementation slices

Measure each slice against its immediate predecessor and commit it
separately. Reprofile before moving to a more expensive form of reuse.

1. **Make the baseline repeatable.** Preserve the allocation counter and
   sampling method in a benchmark harness outside the production CLI.
   Record calls to `classify_op`, final collection lengths by field,
   snapshot builds, actual solver runs and peak memory. Keep timing,
   allocation tracing and compiler counters in separate runs.
2. **Remove duplicate classification.** [Entry flag analysis](../src/mir6502/analysis/machine_liveness.rs#L490)
   classifies an operation and calls `op_transfer`, which classifies it
   again. Pass the same summary to both computations. Test incoming carry,
   unknown flag effects and preserved registers across calls.
3. **Keep common memory effects inline.** Start with the vectors used by
   the two helpers. Choose capacity from slice 1 and retain an unbounded
   fallback. Compare every field with the original classifier for empty,
   single, duplicate and overflowing collections, including word accesses
   and overlapping ranges. Measure summary size and copy cost. Evaluate
   small ordered sets separately if they still dominate allocations.
4. **Share local facts on demand.** Pilot reuse in one snapshot with two
   consumers. Borrow summaries and build only the facts requested.
   Test edits, rollback and sibling trials with matching routine IDs.
   Compare against fresh analysis and reject retention that costs more
   than recomputation.
5. **Reduce repeated solver work.** Profile [callee analysis](../src/mir6502/analysis/known_callees.rs#L437)
   and the dataflow solver again. Try reusing buffers in the MIR6502
   callers first. Measure graph construction, state clones and revisited
   callers separately.
   Exercise recursion, indirect calls and changed descendant effects.
6. **Limit repeated work in placement trials.** Use the new profile to
   identify unchanged inputs to [placement proposals](../src/mir6502/parameter_homes.rs#L376).
   Extend reuse one dependency at a time. Compare accepted and rejected
   trials with full recomputation. Preserve relocation checks, exact
   linked costs, verifier coverage and the original winner on rollback.

## Acceptance and targets

Use the [serial measurement driver](benchmarks/6502-bounded-selection/measure.py)
with explicit cases `robot-full` and `tn-standalone`. Warm both release
binaries, rotate their order for at least three measured rounds and
report medians and ranges. Disable listings, counters and profilers for
timing. Repeat noisy pairs before drawing conclusions. Check output hashes
outside the timed interval.

Run focused tests for the changed analysis and its consumers. Compare
diagnostics, optimization decisions and XEX bytes with the reference.
Investigate any difference before accepting a slice. For final standalone
qualification add `robot-standalone` (practice), cover `-O2`, `-O3` and
`-Os`, and run the affected VM checks. Report peak resident memory
separately from peak live Rust allocations.

| M4 Pro standalone `-O2` | Measured | Intermediate goal | Longer-term goal |
|---|---:|---:|---:|
| Mr. Robot, full game | 5.974 s | 3.0 s | 1.0 s |
| TN | 1.663 s | 0.8 s | 0.3 s |

These are engineering goals for the whole effort. Keep a change when
measurements show less work without a repeatable slowdown or an
unexplained memory increase on either program. Reaching the time goals
will require improvements beyond effect classification.
