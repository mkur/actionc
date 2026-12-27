# MIR6502 multiplication specialization implementation plan

23 December 2026 · Implemented · [Design](../../../MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md)
· [Priorities 1 and 2](../../snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#current-order)
· [Compiler experiments](../../../benchmarks/6502-codegen-refresh/README.md)

The [qualification report](../../../benchmarks/6502-multiplication-specializations/README.md)
records the linked results, checks, replay counts and limits of the
whole-image scratch proof. The optimized compiler enables all three
changes. The steps below retain the original acceptance criteria.

**Deliver the faster general multiplier and the missing widening case
first.** Both fit the existing grouped widening trial. Then evaluate
one shared helper for constants with two set bits. Enable it only after
demonstrating a benefit in linked programs. Commit each numbered slice
separately.

Keep the work in MIR6502. Preserve Action! arithmetic, NIR, the public
ABI, runtime provider policy and zero-page allocation policy. Leave
square helpers, true word-by-byte multiplication and bounded row plus
column calculations for separate decisions.

## Controls

Before editing, record the compiler and sample revisions, release binaries,
origins and runtimes. Use the [28-image driver](../../../benchmarks/6502-codegen-refresh/images.py)
in separate build trees. Compare the clean tree with the audited
`b6a2cf4b` inputs. Compare any pending compiler or sample edits with
their own baseline. Retain XEX, listing, trace and timing results.

| Build | Suite cart bytes | Suite standalone bytes | MONTECARLO standalone cycles |
|---|---:|---:|---:|
| Original | 5,085 | 5,884 | 8,587,153 |
| Slice 1, helper only | 5,081 | 5,873 | 8,587,153 |
| Operand change only | 5,049 | 5,841 | 7,337,517 |
| Through slice 3 | 5,038 | 5,830 | 5,108,882 |

Use the [audit reference results](../../../benchmarks/6502-codegen-refresh/changes.csv)
for comparison. Keep tests independent of the exact benchmark layout.
Build the operand-only control in a disposable copy with the original
helper body. The [audit probes](../../../benchmarks/6502-codegen-refresh/probes.py)
patch specific old source. Use them only on the matching revision.
Compare the constant family with the **combined** winner.

## 1. Replace the generated MultB body

* In [runtime.rs](../../../../src/mir6502/runtime.rs), extend the helper interpreter
  for accumulator and zero-page ROR. Exercise the original body first,
  then install the tested 31-byte body. Keep one RTS from the routine
  terminator, the existing `MulByte` identity and deferred binding on
  both runtimes. Preserve explicit targets, SYSLIB MultB, MultI and Mul32.
* Test all 65,536 pairs in binary mode with carry both ways and nonzero
  scratch seeds. Require A/X to equal the full product, Y to finish at
  zero and `$82–$87` to finish as zero, original A, zero, original
  `$85`, low result, high result. Check adjacent guards. Use the
  [linked check](../../../benchmarks/6502-codegen-refresh/check_helper.py) for
  the real return stack and timing. Extend its standalone coverage
  with the cartridge image and a branch
  crossing a page.
* Review [private effects](../../../../src/mir6502/runtime_contracts/signatures.rs)
  and every inferred flag fact across this call. The audit saw V change
  for 19,299 pairs. Add a caller regression for stale flag reuse. Preserve
  the existing scratch reservation and clobbers.

**Exit check.** Reproduce the 43 → 32 byte change and the 290 → 171
cycle average at the audit layout. Check the cartridge suite's switch
to the smaller helper and TN's retained ROM call. Explain any differences
from the eight smaller and twenty byte-identical images.

## 2. Share a single product query

In [products.rs](../../../../src/mir6502/materialize/runtime/products.rs), give
`might_benefit` and `expose` one query over a multiply site, its block,
widths and [use/def index](../../../../src/mir6502/analysis/use_def.rs). Return
ordered captured operands, proof of zero high bytes, any typed literal,
result width and the unique extension sites safe to remove. Keep the
current accepted patterns in this slice.

* Use a cheap structural filter and build indexes once per routine
  version on demand. Require a word result with no carry input and
  ignored carry output.
  Check both lanes of each extension, earlier definitions in this block
  and all consumers, including edges and terminators. An occurrence
  count alone does not establish a reaching definition.
* Query the original block before removing any definitions. Preserve
  captures and byte-width computation. In [binary lowering](../../../../src/mir6502/materialize/runtime.rs)
  avoid passing stale site indices to subsequent division and remainder
  analysis after removals. Recompute affected facts when needed.
* Keep [arithmetic home planning](../../../../src/mir6502/materialize/arithmetic_homes.rs)
  on the same exposure path. Exercise ordinary expansion, the
  [store consumer](../../../../src/mir6502/materialize/store_consumers.rs) and
  [rewrite validation](../../../../src/mir6502/rewrite/driver.rs) against the
  same operand and result lanes. Decline a reconstructed home proof
  when the selected helper sequence disagrees.

**Exit check.** Cover adjacent and double extensions, repeated use at
one multiply, an external lane use and multiple products in one block.
Require unchanged helper decisions, trial counts and images versus slice 1.

## 3. Recognize the intervening second byte load

Extend the structural filter and query together. Allow one ordinary byte
load between the unsigned extension and multiply only when its destination
is the other captured input. Keep the existing load feeding a second
extension. Preserve both reads in order even when their addresses match.
Remove only the proven dead extensions.

| Exercise | Check |
|---|---|
| `CARD(a)*b`, swapped operands, distinct and repeated reads, `CARD(a+1)*b` | Discovery agrees with exposure. Wrap before widening and keep both result lanes through stores, arguments, comparisons and sums. |
| Wrong load, extra use, ambiguous lane, signed extension, live carry, true word, mutable pointer cell | No substitution. Cover unrelated operations, volatile accesses, calls, stores, machine blocks and block boundaries. |
| Hardware input captured upstream | Keep each device read at its original site. Compare MONTECARLO with the redundant-cast control and independent input oracle. |
| Folded constants, powers of two, low-only results, reduced loops, disabled optimizations | Preserve earlier reductions and existing gates. Start no redundant trial. |

Keep the [grouped comparison](../../../../src/mir6502/byte_products.rs) and its
guarded fallback. Charge the shorter helper to both alternatives. Require
more generated byte calls and a strictly smaller complete XEX. Test a
single cartridge site, several shared sites and a surviving MultI user.

**Exit check.** Run the four controls above. Check 20,000 simulated
POKEY reads, 7,793 hits and the estimate 31,172. Confirm one widening
alternative at most, no repeated placement search on resume and identical
reported and ordinary output. This is the first independently releasable
result after the qualification checks below.

## 4. Establish whether the constant family pays

Add a reproducible experiment beside the benchmark results. Classify
`k = (1 + 2^p) × 2^q` with checked wider arithmetic. Exhaust all byte
literals, all 256 multiplicands for each of the 28 qualifying factors,
and both incoming carry states. Include `p = 1`, `p = 7`, `q = 0`,
`q = 6`, guard bytes, stack and page-crossing branches. Report body
bytes including RTS and cycles with the same timing boundaries as the
[design probe](../../../MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md#first-additional-family-to-evaluate).

Use the [listing experiment workflow](../../../benchmarks/6502-codegen-refresh/reproduce.md)
on the combined practice builds. Verify an unchanged MADS round trip,
then substitute one shared `q = 3` body and change the immediate X setup
at all seven ×40 and one ×24 sites to 2 and 1 respectively. Reassemble
and relocate, compare actual XEX sizes and run the two practice traces.
Record setup sizes, branch changes, caller cycles and output checks.
The predicted saving is just two body bytes. Include a mixed dynamic
caller as a rejection control.

For each trial call, identify the first possible observations of the
changed scratch bytes. Use [physical storage and call effects](../../../../src/mir6502/analysis/known_callees.rs)
to distinguish definite overwrites from possible reads. Include a small
caller with provably private scratch as a positive control. Report any
practice sites where the compiler cannot establish safety.

**Decision.** Proceed to production integration if a linked workload
shrinks and runs faster and the changed scratch state can be proved
unobservable. If either condition fails, publish the blocker and keep
the slice 3 compiler. A listing substitution supplies performance
evidence only. Production eligibility always comes from typed MIR.

## 5. Implement a checked helper behind an internal policy

* Add a distinct [helper key](../../../../src/mir6502/ir.rs) parameterized by
  `q`. Carry the original factor and `p` in an optional typed field on
  `MirOp::RuntimeHelper`. Keep these per-call values out of the declaration key
  so that different counts share one generated body. Reject evidence on
  other helpers. Update the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#runtime-helpers),
  [printer](../../../../src/mir6502/printer.rs), binding names, listings and trace.
* Select only from an already eligible full-word MulByte operation.
  Derive the arguments once for ordinary and direct-store lowering.
  Stage the captured byte in A and the immediate count in X. Preserve
  source evaluation before any swap. Check the original literal against
  the replacement in the rewrite driver. Keep this policy off by default.
* In [verification](../../../../src/mir6502/verify.rs) check `1 ≤ p`,
  `0 ≤ q`, `p + q ≤ 7` before shifts, exact reconstruction of `k` and
  the reaching immediate in X at the call. Start with a same-block
  immediate setup. Reject missing or clobbered setup after late rewrites.
  Include the per-call evidence in reconstructed home comparisons.
* Bind the shift/add body through the existing generated-helper route.
  Check the selected implementation, [invocation](../../../../src/mir6502/runtime_contracts/invocation.rs),
  input and output lanes, balanced stack, clobbers and conservative
  scratch effects on both providers. Require a separate observation
  proof for changed exit bytes `$82–$84` and `$86–$87`. Check physical
  aliases and reads through successors, callees and returns until a
  definite overwrite. An unknown observation blocks the group. A possible
  write or a private home liveness result alone cannot prove this.

**Exit check.** Repeat the exhaustive probe on the generated routines.
Mutate the key, body, binding, literal, count, X setup, argument order,
result lanes and effects independently. Test observed scratch through
direct and indirect accesses. Keep default images unchanged.

## 6. Compare one constant group against the winning program

1. In [byte_products.rs](../../../../src/mir6502/byte_products.rs) retain the
   generic winner, its widening decision and its matching continuation.
   Include standalone direct byte products even when widening had no
   candidates or lost. In particular, handle the early return on an
   empty widening candidate set without forcing a placement search.
   Preserve the existing feature-off path. Inspect
   surviving generated calls for one common `q ≤ 3`, nonempty full
   coverage and no larger setup. Skip mixed, unknown or overridden
   calls. Use immediate A or X setup in the winning MIR as a conservative
   filter only. Derive the actual transformation from typed operands.
2. Make [product_input](../../../../src/mir6502/preparation.rs) replay the
   winning product policy explicitly. It currently forces both widening
   settings on. Preserve the checkpoint's other settings, staging context
   and accepted object homes. Rediscover typed sites on replay. Rebind
   helpers, recompute summaries, rediscover spill homes and repeat
   verification, observation and relocation checks. Keep MIR sites and
   layout evidence local to each version. Skip the optional
   trial without a safe continuation. Keep the independent reconstruction
   fallback for widening alone.
3. Use both [selection entry points](../../../../src/mir6502/mod.rs). Measure
   materialized MIR before placement and the executable by final XEX
   length. Check replacement of the complete intended group, removal of
   generated MultB, one shared body and strictly smaller output. Compare
   the ordered per-block factors with the winning calls to detect a missed
   site even when totals agree. Require an increase in the number of
   MulByte calls only for the widening trial. Return the
   previous winner unchanged on a tie, growth, missing cost or failure.
4. Trace eligibility, attempts, resumes, rejection reasons and winner.
   Replay diagnostics from the same input with the same decisions.
   Count reporting separately. Never search sites, literals or subsets.

**Exit check.** Test widening won, lost, skipped and rebuilt. Cover
direct-only standalone, common and mixed shifts, a dynamic product,
retained MultI, missing checkpoints, changed spill numbering, partial
replacement and failed verification. Require zero or one extra core replay
and zero extra parameter searches for constants. Compare output with
tracing off, complete and truncated, and with peephole reporting.

## 7. Qualify and enable

Run focused tests during each slice. At slice 3 and for the final candidate
run the following checks on the actual proposed defaults.

* Cover MIR6502 library and integration targets, including
  [materialization](../../../../tests/mir6502_materialization_gap.rs),
  [store consumers](../../../../tests/mir6502_store_consumer.rs), ABI, flags,
  placement, [trace](../../../../tests/mir6502_phase_trace.rs) and MADS targets.
  Reassemble and relocate at a second origin. Check LF and CRLF through
  any changed fixture or instrumentation path.
* Extend [modern arithmetic](../../../../tools/vm-runtime-tests/tests/modern_arithmetic.rs)
  and run the 6502 VM crate on both runtimes. Check LIPSUM graphics,
  Lander pixel output, [TN panels and copies](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs),
  MONTECARLO and [practice runs](../../../../tools/vm-runtime-tests/tests/mr_robot.rs)
  with zero and four enemies.
  Check [PAL frame deadlines](../../../../samples/mr-robot/README.md#build-and-test)
  separately from CPU cycles. Record any unavailable original-room checks.
* Publish per-image bytes, helper inventory, hashes, caller cycles and
  trace work under `docs/benchmarks/6502-multiplication-specializations/`.
  Time warmed release compiles serially in alternating order. Separate
  compiler CPU and wall time from target cycles. Report materializations,
  emissions, layout probes and placement searches, including TN as a
  no-trial control. Explain every unexpected change.

Require no image growth across the 28 controls, correct results and
repeatable workload gains. Enable the constant policy only in optimized
helper selection if it also beats slice 3 on linked size and execution
and stays within the replay budget. Otherwise retain the qualified
general path and document the limiting evidence.
