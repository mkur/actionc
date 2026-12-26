# Reproducing the release measurements

Run from the root of a checkout containing this report. Use macOS or
a Unix shell with Rust, MADS and Python on the path. Measurements used
macOS arm64, rustc 1.99.0, MADS 2.1.8 and py65 1.2.0. Use a fresh
directory and leave Python assertions enabled. Keep the two production
compilers separate from the instrumented control.

## Build and capture

```sh
set -eu
D="$PWD/docs/benchmarks/6502-loop-ends-and-offsets/release"
B="$PWD/docs/benchmarks/6502-branch-destinations"
W=$(mktemp -d)
W=$(cd "$W" && pwd -P)
export CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
mkdir "$W/tree" "$W/final"
git archive c8144470 | tar -xf - -C "$W/tree"
git archive 94477114 | tar -xf - -C "$W/final"
cd "$W/tree"
python3 -m venv "$W/py"
"$W/py/bin/python" -m pip install py65==1.2.0
cargo build --release --locked --target-dir "$W/old" --bin actionc --bin actionc-emit
python3 "$B/release/build.py" "$W" "$W/old/release" control-images
ln -s control-images "$W/base"
python3 "$D/../capture.py" "$W"
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$W/vm" -p actionc-vm
python3 "$B/workload.py" "$W"
cd "$W/final"
cargo build --release --locked --target-dir "$W/next" --bin actionc --bin actionc-emit
python3 "$B/release/build.py" "$W" "$W/next/release" final-images
```

The [capture script](../capture.py) instruments a disposable control
archive, restores the files and checks every XEX hash against the
[previous production matrix](../../6502-branch-destinations/release/production.csv).
The production [builder](../../6502-branch-destinations/release/build.py)
compiles each image without tracing and runs a separate bounded trace
for the map and work counters.

## Verify and measure

```sh
"$W/py/bin/python" "$D/verify.py" "$W" "$W/next/release"
python3 "$D/shifted.py" "$W" "$W/next/release"
python3 "$B/release/controls.py" "$W" "$W/old/release/actionc" "$W/next/release/actionc"
for stage in old next
do
    deps="$W/$stage/release/deps"
    set -- "$deps"/libactionc-*.rlib
    test "$#" -eq 1
    rustc --edition 2024 "$D/gates.rs" -L "dependency=$deps" --extern "actionc=$1" -o "$W/$stage/gates"
    "$W/$stage/gates" > "$W/$stage/gates.log"
done
cmp "$W/old/gates.log" "$W/next/gates.log"
for name in production work workloads shifted cpu
do
    diff -u "$D/$name.csv" "$W/$name.csv"
done
python3 "$B/release/time_builds.py" "$W" "$W/old/release/actionc" "$W/next/release/actionc"
cat "$W/compile.csv"
```

[Verification](verify.py) uses the [audit inventory](../inventory.py),
[relocation projection](../trial.py) and [CPU checker](../check.py).
The script passes production text directly to MADS after changing only
`ACTIONC_ORIGIN` for the second origin. The [shifted workload](shifted.py)
also compiles TN at the new origin for fresh VM hook addresses. The
load bytes must match the reassembled listing. Both scripts use the
[maintained workload oracles](../../6502-branch-destinations/workload.py).

The [goal controls](../../6502-branch-destinations/release/controls.py)
cover TN and Lander in both runtimes. The [API controls](gates.rs)
compare complete outputs and diagnostics for all three candidate shapes
with peepholes disabled. Run the [timing script](../../6502-branch-destinations/release/time_builds.py)
with other CPU-intensive work stopped. It alternates untraced compilers
and checks every XEX against that compiler's reference.

## Backend checks

Run the [MIR6502 qualification commands](../../6502-outline-stack/QUALIFICATION.md#backend-checks)
in the implementation archive. Include the following listing checks.

```sh
cargo test --release --locked --lib compiler::artifacts::
cargo test --release --locked --test 'mads*' -- --ignored
```
