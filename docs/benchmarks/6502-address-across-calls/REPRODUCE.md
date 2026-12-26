# Reproduce the destination address audit

[Audit](README.md) · Compiler `0338ccab` · 26 December 2026

Run from the repository root with this directory present. The measurements
used Darwin arm64, rustc and Cargo 1.99.0, Python 3.15.3, MADS 2.1.8 on
PATH and the locked VM test dependency. The scripts use an isolated
archive so the [instrumentation](instrument.py) never edits the working
compiler. Run Python with assertions enabled.

```sh
set -eu
D="$PWD/docs/benchmarks/6502-address-across-calls"
W=$(mktemp -d)
W=$(cd "$W" && pwd)
export CARGO_TARGET_DIR="$W/target" CARGO_INCREMENTAL=1 PYTHONDONTWRITEBYTECODE=1
unset AUDIT_PROC AUDIT_MOVE AUDIT_TRACE AUDIT_READ
mkdir "$W/tree" "$W/base" "$W/read"
git archive 0338ccab | tar -xf - -C "$W/tree"
cd "$W/tree"
cargo build --release --locked --bin actionc --bin actionc-emit
cp "$W/target/release/actionc" "$W/target/release/actionc-emit" "$W/base/"
python3 "$D/screen.py" "$W"
python3 "$D/nir.py" "$W"
python3 "$D/collect.py" "$W"
python3 "$D/focused.py" "$W"

python3 "$D/instrument.py"
cargo build --release --locked --bin actionc --bin actionc-emit
cp "$W/target/release/actionc" "$W/target/release/actionc-emit" "$W/read/"
python3 "$D/trial.py" "$W" check reload both read
python3 "$D/results.py" "$W"
python3 "$D/work.py" "$W"
cp "$D/fixture.rs" tools/vm-runtime-tests/tests/audit_pair.rs
sh "$D/vm.sh" "$W"
python3 "$D/execution.py" "$W"
for name in nir windows images work facts timings
do
    cmp "$W/$name.csv" "$D/$name.csv"
done
```

* [Source collection](screen.py) covers `.act`, `.dm1`, `.dm2` and
  `.dem` entry files in `samples` and `fixtures/runtime` except Amiga
  and action-runtime paths. [NIR results](nir.csv) use the
  [same-block dataflow screen](nir.py). An entry can include other
  sources. Count the implementations separately from the occurrences.
* [Collection](collect.py) takes the [release inventory](../6502-constant-scaling/images.csv)
  plus TNDBG and checks all 32 `-Os` hashes against the [released
  compiler](../6502-outlining-eligibility-release/images.csv).
  It adds 16 size images. The [focused cases](focused.py) add six
  unchanged fixture builds and eight temporary variants. The
  [MIR screen](results.py) records zero-based operation indices and
  the number of direct low-lane stores between call and store in
  [windows.csv](windows.csv). Check legality separately for each candidate.
* [Trials](trial.py) use `check` to verify the instrumented build with
  changes disabled. `reload` and `both` force the two inspected edits in
  block 10 for measurement only. `read` enables the tracking experiment
  across every program without forced changes. `AUDIT_PROC` selects
  diagnostic output or the inspected procedure in the forced trials.
  `AUDIT_TRACE` logs facts after local pointer retention. `AUDIT_READ`
  operates independently of procedure names and tracing.
* [Comparison](results.py) checks the three TN variants for binary
  equality and reassembles each changed pair with both line endings.
  [Images](images.csv) include XEX sizes, SHA-256, `FormatDirectoryRow`
  length and copy buffer addresses in hex where applicable.
  [Work](work.py) reads [counters](work.csv) from full emission and
  writes separate materialized MIR dumps under `$W/read-Os`.
* [VM runs](vm.sh) exercise the existing goal workload and the [independent
  fixture](fixture.rs). [Extraction](execution.py) records [cycle counts](timings.csv)
  and the first two block-10 call observations from each cart build in
  [facts.csv](facts.csv). The balanced VM setting corresponds to `-O2`.
  The neutral test counts cycles for 256 calls including its wrapper.
  Other rows report one invocation per field. Timings are emulated
  CPU cycles, independent of host compilation speed.
