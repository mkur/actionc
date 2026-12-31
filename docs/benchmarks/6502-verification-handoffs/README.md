# Carrying MIR6502 verification through late selection and emission

30 December 2026 · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0
· [Implementation plan](../../MIR6502_VERIFICATION_HANDOFFS_IMPLEMENTATION_PLAN.md)
· [Earlier audit](../6502-standalone-time-reaudit/README.md#three-boundaries-worth-investigating)

Each ownership transfer removed one pre-emission check on both
applications. The compiler still verifies every new proposal before
using it and keeps post-materialization and physical verification separate.

| Standalone MIR6502 `-O2` | Control median | All changes | Paired saving | Control noise |
|---|---:|---:|---:|---:|
| TN | 1,030.6 ms | 982.6 ms | 41.8 ms (4.1%) | 4.5 ms |
| Full Mr. Robot | 2,461.5 ms | 2,392.4 ms | 70.0 ms (2.8%) | 13.3 ms |

The combined change was faster in all six pairs on both programs.
With the control first and last among the four revisions, TN saved
40.6 and 43.1 ms against 4.4 and 4.6 ms of noise. Mr. Robot saved
68.0 and 73.6 ms against 13.1 and 13.6 ms. TN is about 183 ms above
its [800 ms target](../6502-standalone-cost/README.md).

| [Revision](counts.csv) | TN checks | Game checks | TN paired saving | Game paired saving |
|---|---:|---:|---:|---:|
| Control `656eaa12` | 15 | 16 | — | — |
| Enter cleanup `2f704a82` | 14 | 15 | 18.4 ms | 35.2 ms |
| Leave cleanup `9093d9c0` | 13 | 14 | 10.1 ms | 11.3 ms |
| Leave binding `59ae2deb` | 12 | 13 | 13.4 ms | 18.3 ms |

The individual timing estimates are less precise. For example, on
Mr. Robot the last slice alone took 3.3 ms longer in reverse order
while using 4.5 ms less CPU time. Both differences fall within control
noise. The check counts fell by one at every step.

## Work and output

Each avoided verification also removed one
[callee analysis for storage residence](../../../src/mir6502/verify.rs#L338).
This explains all four changed trace counters. Each slice saved one
request and one build, seven rounds and 219 routine visits on TN,
and six rounds and 212 visits on Mr. Robot. The driver requires those
exact reductions and compares every other trace counter for equality.

| Input | Allocation requests | Reduction | XEX bytes |
|---|---:|---:|---:|
| TN | 10,746,309 → 10,263,544 | 482,765 (4.5%) | 9,193 |
| Full Mr. Robot | 26,768,841 → 26,058,880 | 709,961 (2.7%) | 25,200 |

The four revisions and the ordinary release build matched the
[previous captures](../6502-local-reaching-definitions/README.md)
for XEX bytes, diagnostics and recorded decisions. The ordinary
release also matched the last revision's complete trace counters.
All four standalone VM runs passed. Panel initialization took 639,458
cycles, each swap took 874, and the two copies took 35,791 and 234,339.
Mr. Robot took 3,669 cycles for play and 9,206 for drawing. All cycle
counts were unchanged.

## What the compiler keeps

The existing [LateProgram](../../../src/mir6502/pre_emission.rs)
owns the immutable program, its load origin and the successful
pre-emission check. Three transfers preserve that ownership.

* [Cleanup](../../../src/mir6502/late_cleanup/mod.rs#L634) measures the
  entering owner's view. A proposal starts cold and must pass verification
  and all existing physical, cost and preservation checks. Rejection
  returns the entering owner. The separate frame-pruning path returns
  raw MIR and therefore starts fresh.
* [Final emission](../../../src/mir6502/mod.rs#L820) borrows the winner
  through the prepared-image check and emission. Raw, outlined and
  branch-sharing inputs arrive through the cold entry point. A pointer
  trial retry rebuilds from its original history.
* [Binding](../../../src/mir6502/preparation/leaf.rs#L122) creates the
  owner before layout revision. Post-materialization still runs separately.
  The subsequent pre-emission check carries over to late selection only
  in the same binding context. The optional borrowed home analysis
  keeps its own verdict.

The [cleanup tests](../../../src/mir6502/late_cleanup/tests.rs#L551)
cover warm and cold inputs, newly verified proposals, an unchanged
winner and different reference sets. The
[final-image test](../../../src/mir6502/preparation.rs#L657) compares
fresh and retained inputs and checks diagnostic labels for invalid
programs. The [binding test](../../../src/mir6502/pre_emission.rs#L228)
covers independent phases and private home analysis modes. Standalone
pointer rollback, placement, procedure assignment and trace tests
exercise the full path.

## Measurement

The [test counter](../../../src/mir6502/pre_emission.rs#L351) records
actual calls through `PreEmission::verify` without enabling tracing.
It excludes direct verifier calls elsewhere. Commit `2ecf8f22` added
the counter to the control. Release builds exclude the counter.

The [driver](qualify.py) builds each revision with the default settings.
The [standalone CLI harness](../6502-zero-page-allocation/study.py)
compiles modern TN at `$2C00` and full Mr. Robot at `$3000` using
MIR6502 `-O2`. Each build warms up once per input. Six serial rounds
run the four revisions in chronological and reverse order alternately,
followed by a second control run. Each launch checks XEX bytes and
diagnostics against the warmup.

[Samples](samples.csv) and [summaries](timing.csv) record elapsed and
child CPU time in microseconds. The paired saving is the median of
the control time minus the final build time within each round. Percentages
use the control median. Noise is the median absolute difference between
the two controls in each round. Each slice's paired saving compares
adjacent revisions. Their medians need not sum to the cumulative saving.

Separate runs count [allocation requests](work.csv) and compare the
[ordered selection and cleanup decisions](../6502-late-pointer-validation/measure.py)
and complete trace work counters. The [VM runs](vm.csv) use the
captured control and final images.

## Reproduce

Prepare the [original Mr. Robot assets](../../../samples/mr-robot/README.md#build-and-test).
Run from the repository root on macOS with the referenced Git commits
available. The driver exports the revisions into temporary directories
and writes the results under `build/verification`.

```sh
python3 docs/benchmarks/6502-verification-handoffs/qualify.py build count timed audit vm verify
```
