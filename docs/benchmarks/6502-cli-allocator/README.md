# Allocator choice for the Action! compiler

30 December 2026 · Compiler `525526e7` · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0

**Mimalloc reduced compilation time by 16.6% on TN and 18.5% on full
Mr. Robot.** It was faster in all six paired rounds on each application.

| Standalone MIR6502 `-O2` | TN | Full Mr. Robot |
|---|---:|---:|
| Historical control, system with `MallocNanoZone=0` | 955.0 ms | 2,311.8 ms |
| System allocator with the variable unset | 729.4 ms | 1,780.7 ms |
| Default compiler with mimalloc | **607.9 ms** | **1,451.9 ms** |
| Paired saving over the system allocator | 121.2 ms | 329.6 ms |
| Peak resident memory, system → mimalloc | 100.1 → 77.6 MiB | 200.8 → 135.1 MiB |

Both builds with the variable unset beat the [standalone time targets](../6502-standalone-cost/README.md)
of 800 ms and 3,000 ms. Use the default CLI as the baseline for
future compiler work. Defer the proposed reuse of post-home routines.
Its earlier estimates include the allocator override and exclude
the cost of retaining, checking and restoring results. If a larger
workload misses its target, measure the time and code quality impact
of each optimization family on that workload before adding state.

## What changed

The [compiler executables](../../../src/cli_allocator.rs) select
mimalloc for Rust allocations through the default
[`cli-mimalloc` feature](../../../Cargo.toml). The four entry points are
`actionc`, `actionc-emit`, `actionc-run` and `actionc-65816`.
The allocator runs on the host during compilation. The generated
program and its Atari runtime use the same code as before.

The library leaves allocator selection to its caller. The in-tree
VM tests and record probe opt out of the native dependency with
`default-features = false`. Use `--no-default-features` on a CLI build
to use the system allocator. Both builds use the same compiler options.

## How to read the comparison

The [shared benchmark driver](../6502-zero-page-allocation/study.py)
clears `MallocNanoZone` when preparing its child environment. The
[previous audit](../6502-core-tail-audit/README.md) inherited
`MallocNanoZone=0`, which made the system allocator slower here.
Only the historical control in this comparison explicitly sets that
variable. Comparing mimalloc with the unmodified system allocator
isolates the effect of the compiler change.

The [driver](measure.py) builds both versions from the same checkout.
Both use standalone MIR6502 `-O2`, modern TN at `$2C00` and full
Mr. Robot at `$3000`. After one warmup per configuration and application,
six serial rounds run the three configurations in all six orders.
[Individual samples](samples.csv) include process startup, compilation
and writing the XEX. Each child has its own wall time, CPU time and
maximum resident set size. The [summary](timing.csv) reports medians.
Savings use the median within-round difference divided by the median
system time. A negative saving means the build took longer.

## Output checks

The [image and selection digests](work.csv) agree with the
[pre-change compiler](../6502-core-tail-audit/work.csv). Both releases
produced the same diagnostics, decisions and trace work counters.
Every timed launch reproduced the reference XEX and diagnostics.
TN produced 9,193 bytes and Mr. Robot 25,200 bytes.

The [VM runs](vm.csv) reproduced the
[previous cycle counts](../6502-private-initialization/vm.csv).
TN took 639,458 cycles for panel initialization, 874 for each swap
and 35,791 and 234,339 for the copies. Mr. Robot took 3,669 cycles
for play and 9,206 for drawing.

A separate [counting allocator](../6502-compiler-performance/alloc.rs)
linked against the default library and reproduced both images.
`caller_requests` counts Rust allocation requests in that caller.
These runs and the traces are separate from the timing samples.

One [standalone CLI assertion](../../../tests/actionc_cli.rs#L1010)
failed on the five-argument fixture. It expects no `SArgs` runtime
binding. The pre-change release and both allocator builds emitted
the same map with the binding at `$3020`. A subsequent
[regional linker change](../../MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#one-linked-decision)
restored direct capture and reduced this standalone XEX from 89 to 54 bytes.

## Reproduce

Prepare the [Mr. Robot assets](../../../samples/mr-robot/README.md#build-and-test).
Run from the repository root on macOS with the referenced compiler
sources. Results go under `build/allocator`.

```sh
python3 docs/benchmarks/6502-cli-allocator/measure.py
```
