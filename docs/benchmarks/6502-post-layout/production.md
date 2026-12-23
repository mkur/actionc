# MIR6502 flag reuse in machine-value analysis

23 December 2026 · [Compile-time audit](README.md) · [Paired timings](production.csv)

[`apply_op`](../../../src/mir6502/analysis/machine_values.rs#L402)
now classifies each reachable operation once and passes its guaranteed
flag writes to both Z/N helpers. Possible clobbers still invalidate
old values. Known calls can still establish a Z/N value independently
of A. The compiler retains no additional state between transfers.

| Workload | Previous release | With flag reuse | Median paired saving |
|---|---:|---:|---:|
| Mr. Robot practice, standalone | 5.404 s | 4.598 s | 812 ms (15.0%) |
| TN, cartridge | 2.999 s | 2.624 s | 363 ms (12.1%) |

Both programs compiled faster in all four rounds. The two time columns
give medians across the rounds. The savings and percentages are medians
of within-round comparisons. Savings ranged from 804 to 819 ms for
Mr. Robot and from 357 to 395 ms for TN. Median CPU savings were within
1 ms of the elapsed savings on both workloads.

**Leave source-home analysis unchanged.** After flag reuse, the one-entry
experiment saved another 221 ms (4.82%) on Mr. Robot and 129 ms (4.85%)
on TN compared with the same probe disabled. It matched 14 and 7 requests
respectively, just as in the original audit. Both figures are near the
proposed 5% threshold. Four rounds give little reason to introduce
longer-lived program copies and new invalidation rules for this gain.

## Work removed

| Workload | Previous classifications | Current classifications | Removed |
|---|---:|---:|---:|
| Mr. Robot practice, standalone at `$3000` | 12,954,311 | 8,551,069 | 34.0% |
| TN, cartridge at `$2C00` | 6,630,544 | 4,307,196 | 35.0% |

A separate [instrumented run](instrument.py) compared the new compiler
with the [original census](profile.csv). Every machine-value dataflow
and query scope made one third as many classification calls. All other
scopes had unchanged counts. Scope paths, invocation counts and ordered
requests including typed input identities matched on both programs.

## Correctness checks

The MIR6502 library passed 1,778 enabled tests. The new call case
establishes Z/N from the callee's accumulator even when the call itself
has no guaranteed flag writes. Two additional assertions check that a
self-move preserves the prior source and that a callee returning different
accumulator and Z/N values cannot attribute those flags to A.

Eight integration targets passed 28 checks covering the call ABI,
entry flags, comparisons, home invalidation, late register reuse, pointer
retention, register copies and phase tracing. All three opt-in MADS
checks in those targets passed, including relocation with LF and CRLF
listings. Ten VM targets passed 49 enabled checks across both runtimes,
including Mr. Robot and TN. Fifteen opt-in library checks and two opt-in
TN VM checks were outside this run.

## Controls and reproduction

The two builds used the same workspace as the audit, with only
`src/mir6502/analysis/machine_values.rs` changed. The new
[Rust source fingerprint](measure.py) is
`40edcb907b484d83bf594c17cf2fd52479c9ce92b55a6c32dc98ac5b4399e085`.
The [28 program and runtime combinations](../6502-layout-transfer/qualification.csv)
produced byte-identical XEX files, assembly listings and diagnostics
in both builds. The earlier reference XEX and listing hashes also matched.

The [runner](production.py) uses a fresh release CLI process for each
measurement and checks the XEX after the process exits. Each build runs
once in each position after warming up in round zero. The source-home
experiment uses the [same disposable probe](experiments.py) with its switch
off and on. Its separate checked run independently recomputes every reused
summary and checks the listing and diagnostics. All compiler builds and
tests finish before the serial timing run.

Run from the updated source root on a POSIX host with Python 3.10 or later.
The following recreates the control using the pre-change file from the
audit commit, so local edits in other source files apply to both builds.

```sh
set -eu
bench="$PWD/docs/benchmarks/6502-post-layout"
out="$(mktemp -d)"
export CARGO_INCREMENTAL=0
PYTHONPATH="$bench" python3 -B -c \
    'import sys, pathlib, instrument; instrument.scratch(pathlib.Path(sys.argv[1]))' \
    "$out/baseline"
file=src/mir6502/analysis/machine_values.rs
git show "0e4429df:$file" > "$out/baseline/$file"
python3 -B "$bench/experiments.py" "$out/trial"
mkdir "$out/current"
for v in baseline current trial; do
    manifest="$out/$v/Cargo.toml"
    if test "$v" = current; then manifest="$PWD/Cargo.toml"; fi
    CARGO_TARGET_DIR="$out/$v/target" cargo build --locked --release \
        --manifest-path "$manifest" --bin actionc
    cp "$out/$v/target/release/actionc" "$out/$v/"
done
python3 -B "$bench/../6502-emission-study/run.py" "$out/cases" \
    "$out/baseline" "$out/current" release:ref,base:ref --cases all
python3 -B "$bench/production.py" "$out"
```

To print the published medians directly, run
`python3 -B "$bench/production.py" "$bench/production.csv"`.
