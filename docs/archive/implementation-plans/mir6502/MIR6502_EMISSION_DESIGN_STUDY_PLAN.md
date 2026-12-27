# MIR6502 design study plan for reducing whole-program emission

22 December 2026 · Completed · [Design recommendation](../../../MIR6502_EMISSION_MEASUREMENT_DESIGN.md)
· [Study data](../../../benchmarks/6502-emission-study/README.md)
· [Reference measurements](../../../benchmarks/6502-emission-reuse/README.md)

**Which optimizer decisions actually require the bytes of a complete
program?** For each remaining decision, find the least expensive evidence
that preserves its result. Determine whether optimized Mr. Robot and TN can
each reach **fewer than ten full emissions** with a meaningful reduction
in compile time. Treat single digits as a hypothesis. Account for the cost
of any work that replaces emission.

The study should deliver a design recommendation, supporting measurements
and a list of decisions that still require full emission. Use disposable
experiments. Production implementation, policy changes and rollout belong
in a subsequent plan.

## Starting evidence

The [Mr. Robot](../../../benchmarks/6502-emission-reuse/robot.csv) and
[TN](../../../benchmarks/6502-emission-reuse/tn.csv) logs in `d9af837a` record
successful requests on the [measured workspace](../../../benchmarks/6502-emission-reuse/identity.json)
based on `d911d3a9`. The two programs exercise different parts of the pipeline.

| Optimized build | Late pipeline runs | Requests in late selectors | Other requests | Total | Inner emission probes |
|---|---:|---:|---:|---:|---:|
| Mr. Robot practice, standalone $3000 | 4 | 90 | 11 | 101 | 808 |
| TN, cartridge $2C00 | 2 | 72 | 8 | 80 | 480 |

Mr. Robot evaluates the baseline, parameter placement, cross-call placement
and widened byte products. TN combines placement proposals but runs more
selectors per image. Identify the cost of each extra image separately from
the number of times a selector measures that image.

Use [word-load sharing](../../../../src/mir6502/materialize/word_load_sharing.rs)
as the first worked example. One batch can request two physical maps,
three routine cost measurements and two packaged sizes. A proposal with
some routines restored is a new candidate. An unchanged proposal may
already have supplied everything its final cost check needs.

| Question to test, in order | Mr. Robot | TN |
|---|---:|---:|
| How many requests remain after removing repeated plain measurements within each selector? | 83 | 56 |
| How many remain if one measurement also serves the physical map and costs for the same candidate in that selector? | 51 | 38 |

These are projections from the request logs. The second row keeps all
11 and 8 requests outside the selectors. It assumes at most one required
reference set per candidate within each selector, as observed here. Check
that assumption on other inputs. Reaching single digits would require a
different way to answer many of the remaining questions.

## 1. Account for the decisions

Reproduce the [audit](../../../benchmarks/6502-emission-reuse/README.md#measurement-and-reproduction)
and join its request order to [phase traces](../../../MIR6502_PHASE_TRACING.md).
Identify the outer trial, selector, baseline, proposal, filtered proposal,
replay, fallback and winner. Include early exits and failed attempts.
Explain any divergence between traced and ordinary builds before using
trace attribution. Keep clean and workspace baselines separate.

For each caller record what it reads, when it needs it, what changes
invalidate it and what happens if measurement fails. Mark the earliest
point at which a losing trial could have been declined. Include the
cost of constructing and discarding candidates that never reach emission.

| Question | Evidence to inspect |
|---|---|
| Is a rewrite promising? | Per-operation and per-routine byte or cycle changes, static homes, helper additions and removed calls |
| Does a routine pass its local filter? | [Block lengths and home accounting](../../../../src/mir6502/materialize/address_values.rs), with the original routine IDs and acceptance rule |
| Is the rewrite legal at these addresses? | [Placement and preservation proofs](../../../MIR6502_LATE_CLEANUP_DESIGN.md#layout-and-earlier-proofs), execution ranges, removed references and callee facts |
| Does the complete image win? | [Whole-image acceptance](MIR6502_WHOLE_IMAGE_COST_IMPLEMENTATION_PLAN.md#objective), routine inventory and the exact packaged length |
| Which consumers inspect actual bytes? | [Inline path costing](../../../../src/mir6502/materialize/inlining_cost.rs), relocations, diagnostics, output and trace evidence |

For the single-digit goal, count each [`emit_input`](../../../../src/mir6502/emit.rs)
invocation that encodes a complete candidate, including discarded images.
Count equivalent work in any replacement path. Track inner probes,
whole-program instruction walks, routines visited, layout iterations,
physical maps, actual byte buffers, relocation finalizations and packaged
images separately. Keep the original counters comparable. A counting pass
that still walks the entire program eight times should be visible in the
results. Report exclusive times for verification, layout, writing, map
construction and packaging without double-counting nested work.

**Deliverable** — A caller-by-caller table with counts and time by trial,
a seven-request example and a partial rejection example. Give a lower
bound on the work required under the current selection rules, with the
assumptions behind it.

## 2. Establish the simplest exact alternative

Hold the trial schedule, proof obligations and acceptance decisions fixed.
Measure the following changes independently and together.

1. Retain the cost of an unchanged proposal through its final check.
   Recompute after restoration. Check whether the strict packaged-size
   comparison can use the existing finalized payload lengths. The current
   [XEX writer](../../../../src/codegen/output.rs) adds a fixed twelve bytes. Test
   equality with actual packaging and keep format knowledge in the writer.
   Account for the 6 repeated costs and 12 image-size calls on Mr. Robot,
   and the 8 repeated costs and 16 image-size calls on TN.
2. Follow [late cleanup's measurement](../../../../src/mir6502/late_cleanup/mod.rs)
   to derive costs, sizes and a requested physical map from one emission.
   Check the distinct definitions of routine cost, including spills, homes
   and shared storage. Preserve the baseline references used for replay.
3. Compare against the [previous verification and layout experiment](../../../benchmarks/6502-emission-reuse/README.md#end-to-end-results).
   Separate gains within an immutable borrow from gains that would require
   transferring evidence between selectors. Measure the extra work of
   building information for proposals that fail an early check.

**Deliverable** — Observed counts alongside the 83/56 and 51/38 projections,
the remaining expensive consumers and a reference for judging more complex
designs. Explain mismatches before extrapolating.

## 3. Test exact sizing and placement without writing bytes

Compare two ways to obtain the facts needed by the remaining consumers.
Use the current emitter on the same input as the reference for every result.

- **Count during existing lowering.** Try a measurement mode that uses the
  same encoding choices as [tracked emission](../../../../src/codegen/tracked_emitter.rs).
  Identify decisions that read back bytes, depend on labels or processor
  state, or can fail only during relocation. Measure the cost of repeated
  walks even when they allocate no output buffer.
- **Record instruction sizes and fixups once.** Test whether the emitter
  can retain enough information to relax branches and place deferred
  storage by updating offsets. Identify when changed addresses force new
  addressing modes, instruction selection or a fresh walk. Compare memory
  use and maintenance cost with the counting experiment.

Start with a fixed-width routine, then add a branch whose own shortening
makes it fit and a deferred object that moves after a rewrite. Compare
block ranges, branch choices, symbols, storage intervals, execution ranges,
program end, physical references and fixup failures. Include a candidate
measured against both its own references and those of a previous program.

Today [converged emission owns layout](../../../MIR6502_LATE_CLEANUP_DESIGN.md#layout-and-earlier-proofs).
Specify what would establish equivalence before another result could
authorize a physical proof. Keep target choices in MIR6502 and encoding,
layout and patching in emission. Reject designs that need a second
independently maintained 6502 encoder.

**Deliverable** — For each consumer, identify the facts that can be
computed exactly, the minimum state retained, the invalidation rule and
the cases that must fall back to emission. Quantify any remaining gap
to single digits.

## 4. Test whether whole trials can be avoided

Run predictions alongside the unchanged compiler first. Record every
prediction before the actual decision, including abstentions. Use three
comparisons to guide the experiments.

- From [vbcc's backend cost interface](https://cdn.hackaday.io/files/255831094543072/vbcc.pdf#page=149),
  test whether local instruction and register costs can rule out losing
  rewrites before a program-wide measurement.
- From [cc65's branch distance calculation](https://github.com/cc65/cc65/blob/master/src/cc65/coptjmp.c),
  test whether known instruction sizes suffice to bound changes in a
  routine without visiting unaffected routines.
- From [LLVM-MOS zero-page allocation](https://github.com/llvm-mos/llvm-mos/blob/main/llvm/lib/Target/MOS/MOSZeroPageAlloc.cpp),
  examine whether access benefit per byte can predict placement outcomes.
  Compare with the [existing consolidation test](../../../../src/mir6502/parameter_homes/consolidation.rs),
  including Mr. Robot's differing leaf bindings.

Distinguish a proven bound from a heuristic. Try conservative rejection
first. Run exact comparisons whenever a gain remains possible or a
dependency is unknown. A score cannot certify safety. For each approach,
report wins it would miss, unnecessary trials it would retain and the
time spent predicting. Check a held-out set before claiming generality.

Check whether individual late optimizations could run only after choosing
a placement. A rewrite that wins under one placement may lose under
another. Compare the ranking of all placement candidates before and
after the late pipeline. Evaluate any change to selection order or
grouping separately as a **policy change**. Identify which proofs need
replay and which baseline must be restored. Report any changed winners
or code quality independently of the exact alternatives.

**Deliverable** — A prediction table with the actual outcome of every
candidate, counterexamples and a list of safe early decisions. Distinguish
rules that are exact by construction from those that only matched the corpus.

## 5. Decide with evidence

Use the two primary builds for development. Check the other runtime on
each and reserve independent cases from the [6502 corpus](../../../benchmarks/6502-byte-products/images.csv),
including ALLOCATE, CIRCLE, SORT, PMG, KALSCOPE, Boing and Lander. Include
small programs where setup can outweigh savings. Exercise short-branch
limits in both directions, different origins, zero-page boundaries,
machine blocks, helpers, partial rollback, failed fixups and equal-size
ties. Include the [whole-image win with local growth](../../../benchmarks/6502-whole-image-cost/README.md)
and an [inline that trades bytes for cycles](../../../benchmarks/6502-inlining-cost/README.md).

For exact alternatives require agreement on intermediate decisions and
proofs, diagnostics, rollback, XEX, listing, relocations and maps. Separate
intentional work-counter changes from semantic trace differences. Check
the selected artifact with tracing disabled, enabled and truncated.
Use focused 6502 VM and ABI checks for experimental paths that select
different code. Investigate the first divergent decision before attributing
a speedup to a cheaper implementation.

Warm release builds, rotate order across at least five serial rounds and
time ordinary compiles without tracing or concurrent tests. Keep detailed
instrumentation and reference recomputation out of timed runs. Publish
paired wall and CPU times, variation, peak memory, counts and output
identities. Compare each option with both the current compiler and the
simplest exact alternative. Report code size and execution cycles for any
changed output. Avoid adding savings from overlapping experiments.

Store reproducible evidence under `docs/benchmarks/6502-emission-study/`.
Conclude with a design note that ranks alternatives by correctness,
measured time, memory and implementation complexity. State which full
emissions remain and why. Prefer the smallest design with a repeatable
advantage over its simpler control. If further reductions only move work
elsewhere or require changing optimization policy, document that limit
and identify the decision needed before implementation.
