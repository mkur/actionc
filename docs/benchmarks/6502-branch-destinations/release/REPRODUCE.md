# Reproducing the local branch sharing qualification

Run from the root of a checkout containing this report. Use the pinned
Rust toolchain, MADS, Python with assertions enabled and py65. Measurements
used macOS arm64, MADS 2.1.8 and py65 1.2.0. Use a fresh temporary directory
to keep the control compiler, observation build and release build separate.

```sh
set -eu
D="$PWD/docs/benchmarks/6502-branch-destinations/release"
W=$(mktemp -d)
W=$(cd "$W" && pwd -P)
export CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
mkdir "$W/tree" "$W/final"
git archive 70bc9fdb | tar -xf - -C "$W/tree"
git archive c769fd6e | tar -xf - -C "$W/final"
cd "$W/tree"
cargo build --release --locked --target-dir "$W/cargo" --bin actionc --bin actionc-emit
python3 "$D/build.py" "$W" "$W/cargo/release" base
ln -s base "$W/images"
python3 "$D/../probe.py" "$W"
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$W/vm" -p actionc-vm
python3 "$D/../workload.py" "$W"
cd "$W/final"
cargo build --release --locked --target-dir "$W/candidate" --bin actionc --bin actionc-emit
python3 "$D/build.py" "$W" "$W/candidate/release" final-images
python3 "$D/verify.py" "$W" "$W/candidate/release"
python3 "$D/controls.py" "$W" "$W/cargo/release/actionc" "$W/candidate/release/actionc"
diff -u "$D/production.csv" "$W/production.csv"
diff -u "$D/workloads.csv" "$W/workloads.csv"
```

[build.py](build.py) compiles each case with listing output, then runs
`actionc-emit` separately to collect counters with a bounded journal.
The [control observation](../probe.py) temporarily instruments only
the disposable source tree and verifies identical output.
[verify.py](verify.py) reconstructs the audit plan from these observations,
checks link results and runs the [transfer checks](../check.py) on the
actual production XEX files. It writes temporary inputs for that checker
under `$W`. Keep the working directory separate from the audit reproduction.
The [goal controls](controls.py) compare TN and Lander on both runtimes.

To inspect the two loop differences, use a larger trace on the
compatibility suite. Compare `loop-layout-price`, `loop-layout-refusal`
and `loop-layout-group`. The cart case involves routine 30 and the
standalone case involves routine 31.

```sh
for runtime in cart standalone
do
    for compiler in cargo candidate
    do
        trace="$W/compat-$runtime-$compiler"
        "$W/$compiler/release/actionc-emit" --profile modern --backend mir6502 \
            --runtime "$runtime" --origin 0x2000 -Os --emit-map \
            --trace-mir6502 "$trace" --trace-max-bytes 134217728 \
            samples/benchmarks/suite-compat.act >/dev/null
        grep '"kind":"loop-layout-' "$trace/events.jsonl"
    done
done
```

Run the [backend checks](../../6502-outline-stack/QUALIFICATION.md#backend-checks)
on the final tree, plus `cargo test --release --locked --lib compiler::artifacts::`.
The standard VM suite includes [the shared jump test](../../../../tools/vm-runtime-tests/tests/branch_sharing.rs).
For timing, wait until the builds and tests have finished. The
[timing script](time_builds.py) alternates compilers and checks each
image after the timed command.

```sh
python3 "$D/time_builds.py" "$W" "$W/cargo/release/actionc" "$W/candidate/release/actionc"
cat "$W/compile.csv"
```
