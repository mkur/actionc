# Smaller FOR loops with single evaluation

1 January 2027 · Implemented for unsigned bytes · Baseline `0e0e0b7b` · Standalone MIR6502 `-O2`
· [Qualification results](benchmarks/6502-scheduled-spills/FOR_OPTIMIZATION.md)
· [TN size audit](benchmarks/6502-scheduled-spills/TN_FOR_GROWTH.md)
· [TN placement audit](benchmarks/6502-scheduled-spills/TN_FOR_LIMIT.md)

Separate commits cover guard removal, stable scalar storage and positive
counts. The long-integer sample saved nine bytes. TN stayed at
9,334 bytes. The field and fixed-address extensions remain deferred
because the existing facts cannot prove those reads safe to repeat.

Keep the Action! source and the [FOR contract](SEMANTIC_INVARIANTS.md#control-flow-scope)
unchanged. Answer two independent questions for each loop.

1. Can the counter wrap on the next step? Remove the guard when the
   counter's range at that point makes wrapping impossible.
2. Can the original storage supply the captured limit at every test?
   Avoid a separate spill when every read is safe and gives the same byte.

Start with unsigned bytes. Commit each slice separately after focused
checks. Keep the existing code whenever a fact is missing. Add no
per-loop compilation trials, public switches or changes to TN.

## What the measurements mean

At `$2C00`, the same TN source grew from 9,193 to 9,334 bytes when
`ce41a550` introduced single evaluation. The 15 dynamic limits account
for 124 extra instruction bytes, 13 storage bytes and four bytes from
the lost placement of `PopUp.d`. **Wrap guards already existed.**

Recompiling 11 loops in nine routines with the earlier compiler
(`488e8e3c`) separates the costs.

| TN source with the old compiler | XEX bytes |
|---|---:|
| Original `FOR` | 9,193 |
| `WHILE` with the same tests and explicit wrap guards | 9,198 |
| Same tests without the guards | 9,122 |
| Also simplify four loop tests | 9,107 |

Eight routines with explicit guards produced the original instruction
sequences. `FindNext` duplicated a five-byte return. Compared with the
original `FOR`, removing the guards saved 65 instruction bytes directly.
`Copy` lost a jump and `SetWin` lost a reload, saving six more bytes.
Simplifying the tests saved another 15. Each of the three guards in
[Window](../samples/tn/modern/LIB.ACT#L731-L752) occupies six bytes
and costs seven cycles per ordinary iteration.

The handwritten changes rely on application assumptions. The compiler
must establish those facts independently. Use the unchanged 9,334-byte
image as the baseline for both optimizations.

## 1. Identify safe cases before changing code generation

Add focused examples covering all four combinations below. Inspect
verified, optimized NIR and MIR6502 before storage assignment. Keep
the examples dynamic so constant folding cannot answer the question
under test. Use storage IDs, byte offsets and actual use sites.

| Example for an ascending unit step | Wrap guard | Separate limit |
|---|---|---|
| Ordinary stable byte, known at most 254 | Remove | Avoid |
| Ordinary stable byte, possibly 255 | Keep | Avoid |
| Limit known at most 254 on entry, overwritten in the body | Remove if the counter stays in range | Keep |
| Unknown volatile limit | Keep | Keep |

Use the [standalone applications](benchmarks/6502-standalone-release/cases.csv)
to count candidates, successes and first blockers in a test or existing
trace. Record actual guards, stores, cells and procedure sizes separately.
Three successive loops in `Window` share one cell.

| TN limit producer in the current MIR | Sites | First question |
|---|---:|---|
| `Window` × 3, `Range`, `Draw`, `Handle` | 6 | Can fixed-address reads be repeated, and can a store or call change that byte? |
| `Path`, `TagAll`, `SetWin` | 3 | Can any call write the selected field of `active`? |
| `Sort`, `FindNext`, `Copy` | 3 | Is the captured count positive before subtracting one? |
| `Print`, `PrintFname`, `Instr` | 3 | Keep the single indirect length read. |

Count a proof failure separately from an unsupported loop shape. Locate
at least one real benefit for each rule before expanding its analysis.
No TN limit is a simple, ordinary local byte loaded directly without
arithmetic. Expect the initial storage rule to help other programs first.
If neither rule reaches TN, report that early. The [two experiments](benchmarks/6502-scheduled-spills/TN_FOR_GROWTH.md#two-experiments-that-keep-the-saved-value)
on string reads and comparison order saved 36 bytes with all captures
retained. Track those savings separately.

## 2. Remove provably unnecessary guards in NIR

Keep [lowering](../src/nir/lowerer.rs#L2216-L2278) and its constant-bound
shortcut intact. Use the existing [unsigned range analysis](../src/nir/analysis/ranges/mod.rs)
on verified NIR. Query `prove_before` for the actual counter operand
immediately before the guard comparison, after the body. For a known
positive step magnitude `s`, use the following thresholds in widened arithmetic.

| Direction | Guard exits when | Safe to take the step unconditionally |
|---|---|---|
| Ascending | `counter > 255 - s` | `max(counter) <= 255 - s` |
| Descending | `counter < s` | `min(counter) >= s` |

Use typed comparisons and CFG edges to find a guard whose continuing
edge leads to the matching step and back to the loop test. Replace the
branch with a jump to that edge only when the exit is unreachable.
Preserve the edge's arguments. Run existing branch and dead-temp
cleanup on affected routines, retain observable operations and verify
the result. Leave the loop entry test, step and final counter intact.
No new NIR operation or source annotation is needed.

A safe limit alone is insufficient if the body can change the counter.
Check alternate paths, counter stores, calls, aliases and re-entry.
Test steps 1 and 2 at 253, 254, 255 and the corresponding lower limits
2, 1, 0. Check zero trips, early exit, nested loops, a body that sets
the counter to 255 and the value visible after termination. Leave signed
and wider counters, zero steps and unknown or out-of-range steps unchanged.

Filter for candidate comparisons before analysis. Batch queries on one
immutable snapshot outside [optimizer fixed points](../src/nir.rs#L96-L150).
Discard facts after edits. Measure the cost of the range solver and
its existing evaluation limits. If a second whole-program traversal is
expensive, restrict analysis to candidate routines and required callees
before enabling the rule. Exhaustion leaves the branch in place.

## 3. Reuse stable limit storage in MIR6502

Preserve the [NIR capture](NIR_TARGET_SHAPE.md#L113-L119).
In optimized MIR6502, before spill and home assignment, match a direct
byte load in the unique entry block preceding a loop. Require a single
definition dominating the header and a single use in its comparison.
Start with ordinary unexposed scalar locals and parameters in loops
without calls. Reuse [natural loop discovery](../src/mir6502/analysis/loop_motion.rs)
and the [rewrite context](../src/mir6502/rewrite/context.rs).

* Check the entire path from the capture through the first comparison
  and every path back to it. Reject overlapping writes, aliases, escaped
  addresses, uncertain pointer stores, machine blocks and opaque effects.
  Include stores after the capture in the entry block and inner loops.
* Require nonvolatile, unobservable reads. Exclude indirect, indexed,
  absolute, fixed zero-page and hardware-backed loads in this slice.
  A read that can be reordered may still be unsafe to repeat.
* Supply the original byte directly to the header comparison. Remove
  the private capture only when all its uses are accounted for. Preserve
  the first test on zero trips. Keep observable limit evaluation after
  the start assignment and once per entry, including calls and volatile
  reads. Never reconstruct the source expression.
* Recompute affected uses and lifetimes before allocation. Verify MIR,
  inspect final placement and check that later motion does not recreate
  the spill. Preserve the counter in A when the body benefits from it.

Check a stable full-range limit of 255 with the guard still present.
Pair it with direct, aliased and conditional writes, changes on a later
iteration, a second use of the captured value and a nested loop whose
limit changes between entries. Assert both emitted storage and VM state.

## 4. Extend only where the measurements justify it

Take each supported extension as a separate commit. Use the first
blockers from slice 1 to choose the order.

* **Record fields and calls.** Admit an ordinary byte at a known offset
  when [memory effects](../src/mir6502/materialize/memory.rs) exclude
  every overlapping write, including wider stores, transitive callees
  and ABI transfers. Test a disjoint field against a whole-record write.
  Keep unknown calls conservative.
* **Counts minus one.** In NIR, when the captured unsigned byte `n` is
  provably positive, `i <= n-1` can use `i < n`. Preserve the value of `n` if
  its storage can change. At zero the subtraction wraps to 255, so keep
  the original test. Check 0, 1 and 255 and the actual arithmetic width.
  Apply the guard proof separately. Never infer positivity from a name
  or directory capacity.
* **Fixed addresses.** Revisit only when existing target facts establish
  both repeatable reads and stability. `Window` writes through a pointer,
  `Range` writes through `c`, and their counters also have fixed addresses.
  Screen dimensions and even key-table lengths in current callers do
  not establish general bounds. Record unresolved cases and stop there.

Keep the [scratch reservation issue](benchmarks/6502-scheduled-spills/TN_FOR_LIMIT.md#recommended-fix)
separate. Retain the `PopUp.d` placement assertion and a case that
actually needs a cross-block capture. Report the existing failure if it
persists. A disappearing limit spill alone cannot validate scratch accounting.

## 5. Qualify the two changes independently and together

Compare baseline, guard removal alone, storage reuse alone and both
together using the same inputs and compiler settings. Start with TN at
`$2C00`, TNDBG and Mr. Robot practice. Check Kalscope and full Mr. Robot
when its generated inputs are available. Measure standalone `-O2` first,
then check `-Os` and `-O3` for regressions.

* For shared NIR changes run `cargo test nir_fixtures_match_snapshots`,
  `cargo run --bin actionc-nir-sweep -- fixtures/nir` and `cargo test`.
  Cover the affected [65816](../tools/native65816-runtime-tests/tests/for_limits.rs)
  and [68k](../tools/vm68k-runtime-tests/tests/for_limits.rs) consumers.
  Keep raw NIR fixtures stable and explain any optimized output changes.
* For MIR6502 use focused rewrite and emission tests and standalone VM
  checks for [limit evaluation](../tools/vm-runtime-tests/tests/for_limits.rs),
  [ascending and descending steps](../tools/vm-runtime-tests/src/lib.rs#L813-L866)
  and [TN dispatch](../tools/vm-runtime-tests/tests/tn_dispatch.rs).
  Check ordered reads, keyboard, menus, panel state and copies. Use the
  standalone test feature and filters for local Atari runs.
* Record XEX bytes, guards, captures, spill cells, zero-page placement
  and VM cycles. Repeat timing outliers at a second origin to identify
  page crossings. Compare warmed, alternating compiler timings and
  materialization counts. Require matching observable behavior, a real
  code or cycle win per enabled rule, no extra compilation trials and
  no unexplained regressions. Publish results beside the TN audits.
