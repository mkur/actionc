# Reproduce the indirect store measurements

Use a Unix shell from the checkout containing this report. The recorded
run used macOS arm64, rustc 1.99.0, MADS 2.1.8 and py65 1.2.0. Keep Python
assertions enabled. The tools write to a disposable directory. Only the
control archive gets instrumented and the probe builds separately.

## Release images

```sh
set -eu
D="$PWD/docs/benchmarks/6502-displaced-stores/release"
B="$PWD/docs/benchmarks/6502-branch-destinations"
W=$(mktemp -d)
W=$(cd "$W" && pwd -P)
export CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
mkdir "$W/tree" "$W/final"
git archive b53f8856 | tar -xf - -C "$W/tree"
git archive d95bd0c7 | tar -xf - -C "$W/final"
python3 -m venv "$W/py"
"$W/py/bin/python" -m pip install py65==1.2.0
cd "$W/tree"
cargo build --release --locked --target-dir "$W/old" --bin actionc --bin actionc-emit
python3 "$B/release/build.py" "$W" "$W/old/release" controls
python3 "$D/controls.py" "$W/controls"
ln -s controls "$W/base"
python3 "$D/capture.py" "$W"
cd "$W/final"
cargo build --release --locked --target-dir "$W/next" --bin actionc --bin actionc-emit
python3 "$B/release/build.py" "$W" "$W/next/release" final-images
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$W/vm" -p actionc-vm
python3 "$B/workload.py" "$W"
```

[Controls](controls.py) replaces just the four historical TN hashes with
the corrected `count` builds. [Capture](capture.py) uses the earlier
[inventory probe](../../6502-loop-ends-and-offsets/capture.py) with this
reference. Its output must reconstruct the control bytes. The two
[release builds](../../6502-branch-destinations/release/build.py) collect
untraced XEXs and listings alongside traced maps and work counts.

## Linked checks and controls

Continue in the implementation archive with the same variables.

```sh
"$W/py/bin/python" "$D/verify.py" "$W"
"$W/py/bin/python" "$D/shifted.py" "$W" "$W/next/release"
for name in production work cpu pages sieve path workloads shifted
do
    diff -u "$D/$name.csv" "$W/$name.csv"
done
python3 "$D/compare.py" "$W" goals
for stage in old next
do
    deps="$W/$stage/release/deps"
    set -- "$deps"/libactionc-*.rlib
    test "$#" -eq 1
    rustc --edition 2024 "$D/gates.rs" -L "dependency=$deps" --extern "actionc=$1" -o "$W/$stage/gates"
    "$W/$stage/gates" > "$W/$stage/gates.log"
done
cmp "$W/old/gates.log" "$W/next/gates.log"
```

[Verification](verify.py) reconstructs the fixed control and the trial
at both origins using the [relocator](../../6502-loop-ends-and-offsets/trial.py).
It applies the two full-suite layout permutations to the trial, compares
all XEX bytes, adjusts map addresses and checks MADS with LF and CRLF.
The [linked CPU tests](linked.py) check all byte indices and execute the
REAL, QR_1D and reordered sieve paths. The [directory oracle](../path.py) checks both
panels. [Shifted builds](shifted.py) compile TN again at `$2E00` and
compare with the relocated listings before running the [VM workload](../../6502-branch-destinations/workload.py).
The [API checks](gates.rs) compare disabled-peephole outputs and diagnostics,
then test full, filtered and truncated traces against untraced output
with peepholes enabled.

## Backend and timings

Run the [MIR6502 qualification commands](../../6502-outline-stack/QUALIFICATION.md#backend-checks)
in `$W/final`. Use `CARGO_TARGET_DIR="$W/next"` for compiler checks and
`CARGO_TARGET_DIR="$W/vm"` for the VM workspace. Include the artifact and
opt-in listing tests.

```sh
cargo test --release --locked --target-dir "$W/next" --lib compiler::artifacts::
cargo test --release --locked --target-dir "$W/next" --test 'mads*' -- --ignored
```

Once other CPU-intensive tasks have stopped, measure untraced builds.

```sh
python3 "$D/compare.py" "$W" time
cat "$W/compile.csv"
```

[Comparison](compare.py) alternates compiler order over three pairs per
changed image. It checks the output of each invocation against that
compiler's reference XEX. Times vary across runs.
