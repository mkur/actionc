# Batch captured byte comparisons

30 December 2026 · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0
· [Implementation plan](../../MIR6502_CAPTURED_COMPARISON_BATCHING_IMPLEMENTATION_PLAN.md)
· [Time audit](../6502-standalone-time-audit/README.md)

**Enable one combined trial on the standalone modern `-O2` path that
uses initial zero-page placement.** Batching saved 9.6% on TN and 5.5%
on full Mr. Robot. Each application compiled faster in all six pairs
and produced the same XEX, diagnostics and measured VM cycles.
The workload with a rejected group took 1.2 ms longer.

## Compile time

| Median wall time (ms) | Ordered | Batch | Paired saving | Control noise |
|---|---:|---:|---:|---:|
| TN | 1,461.5 | 1,321.0 | 140.3 | 7.4 |
| Full Mr. Robot | 2,743.4 | 2,601.3 | 150.8 | 10.6 |
| Mixed decisions | 17.0 | 18.2 | −1.2 | 0.5 |

The median paired savings with the ordered compiler first and second
were 137 and 144 ms on TN, 145 and 156 ms on the game. Even the smallest
individual savings (121 and 117 ms) exceeded the largest differences
between repeated controls (20 and 28 ms). Percentages divide the paired
saving by the ordered median. They cover these programs on this machine.

## What changed

The [selector](../../../src/mir6502/materialize/captured_comparisons.rs)
still checks every comparison locally. With at least two participating
routines and a complete schedule, it patches their current bodies into
one program and measures it once. TN keeps all three edits and the
game keeps both. The compiler runs the whole-program processing after
local lowering once for the group. Three unrelated game trials remain.

| Input | Core trial passes | Regional relinks | Allocation requests | XEX bytes |
|---|---:|---:|---:|---:|
| TN | 3 → 1 | 11 → 9 | 16,557,093 → 15,118,742 | 9,193 |
| Full Mr. Robot | 5 → 4 | 9 → 8 | 30,333,620 → 28,756,174 | 25,200 |
| Mixed decisions | 3 → 4 | 3 → 3 | 157,840 → 171,601 | 114 |

All six traced builds made one zero-page decision, verified one final
placement, ran one late optimization and cleanup, solved one full
layout and encoded one image. Neither application needed a retry.

**Cost of rejection.** A failed group adds a pass before the ordered
trials. The mixed case paid that cost in every pair. The compiler
retained the earlier inline choice, declined one comparison and kept
the other. This case measures the extra work of one failed group.
It gives no estimate of the rejection rate in other programs.

The check on total bytes compares the group to the entering program.
Intermediate layouts can differ from the ordered search. The selector
checks code and storage separately for every participant and requires
the occupied zero-page set to stay within the entering set. The tested
programs made identical decisions. Other inputs can make different
profitability choices.

## Controls and checks

Both release builds come from `d6cbb08d`. The [driver](compare.py) sets
`ACTIONC_CAPTURE_BATCH=0` for the ordered control and `1` for the batch.
It reuses the [standalone release harness](../6502-zero-page-allocation/study.py)
for modern TN at `$2C00`, full Mr. Robot at `$3000` and the VM tests.
The [mixed case](../../../fixtures/runtime/captured_comparison_batch.act)
runs at `$3000`. It includes an earlier inline edit, a comparison that
cannot be patched and another that saves six bytes.

Each build runs once to warm up on each input. Six serial rounds follow.
The first two launches in a round alternate between ordered then batch
and batch then ordered. The third repeats the ordered build. Every
[sample](samples.csv) times a fresh CLI process through XEX writing and
exit. Outside the timer the driver checks the bytes and diagnostics
against the warm-up. Both application hashes must also match the
[standalone audit](../6502-standalone-time-audit/summary.csv).

The [timing data](timing.csv) use microseconds. Savings are the median
of paired differences. Noise is the median absolute difference between
the two ordered runs in each round. The `first` column separates the
two launch orders. CPU times cover the child process.

Separate runs count [allocation requests and compiler work](work.csv)
and compare [routine decisions](decisions.csv) in visit order. The
before and after columns sum code bytes and storage for display.
Acceptance checks them independently. A blank after value means there
was no measured candidate. The [VM checks](vm.csv) recompile and
compare all XEX bytes before execution. Cycle counts are guest cycles.

## Reproduce

From the repository root, prepare the [original game modules](../../../samples/mr-robot/README.md#build-and-test).
Use the measured revision with this study directory present.

```sh
python3 docs/benchmarks/6502-captured-comparison-batching/compare.py build timed audit vm
```

The driver writes to `build/capbatch`. It leaves the published CSVs
untouched.

After enabling the default, keep the same results directory and run
the following check from the updated checkout.

```sh
python3 docs/benchmarks/6502-captured-comparison-batching/compare.py verify
```

The default release build reproduced the batched XEX files, diagnostics,
comparison decisions and recorded work counters on all three inputs.
