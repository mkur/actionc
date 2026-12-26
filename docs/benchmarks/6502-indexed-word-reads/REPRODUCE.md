# Reproducing the indexed word read audit

Run from the repository root with Git, Rust, Cargo, Python 3, py65
and MADS on PATH or in the active environment. Keep Python assertions
enabled. The recorded versions were rustc 1.99.0, Python 3.15.3, py65
1.2.0 and MADS 2.1.8 on Apple silicon.

## Compiler and control images

Use a fresh scratch directory with an absolute path. The current and
previous TN sources come from Git. The audit scripts live outside the
two archived trees. The [matrix](../6502-address-across-calls/collect.py)
and [additional cases](../6502-address-across-calls/focused.py) supply
origins, runtime selection, module paths and generated test inputs.
Only `-Os` enables these address helpers.

```sh
set -eu
D="$PWD/docs/benchmarks/6502-indexed-word-reads"
W=$(mktemp -d)
W=$(cd "$W" && pwd)
mkdir "$W/tree" "$W/before"
git archive c74959cd | tar -xf - -C "$W/tree"
git archive 6d8fd0dc samples/tn/modern | tar -xf - -C "$W/before"
cd "$W/tree"
export CARGO_TARGET_DIR="$W/cargo" CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
cargo build --release --locked --bin actionc
python3 "$D/collect_images.py" "$W"
python3 "$D/before.py" "$W"
python3 "$D/probe.py" "$W"
python3 "$D/listings.py" "$W"
python3 "$D/inventory.py" "$W"
```

[collect_images.py](collect_images.py) checks 58 unchanged programs
and [before.py](before.py) checks the four previous TN images against
the [earlier release hashes](../6502-address-across-calls/images.csv).
[probe.py](probe.py) temporarily adds [instrumentation](probe.rs) to
the disposable tree, builds into a separate directory and restores
the file. It compares all 62 instrumented XEX files to the production
builds. It records facts at the input to final address sharing.

[listings.py](listings.py) reads final linked calls and computes a price
for each group and alternative. [inventory.py](inventory.py) reconciles
the typed and physical counts. In [mir.csv](mir.csv), `low` on a rejected
site means only that the next operation loads offset zero. For admitted
reads the script checks both loads and counts the intervening stores.
`symbol` is the MIR global ID where the current recipe matched.
The addresses in [sites.csv](sites.csv) are final production call PCs.

## Assembly and execution

Reuse the [TN workload](../6502-outline-pair/workload.rs) with the
current menu loader. Build only the VM package from its locked manifest.

```sh
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$W/vm" -p actionc-vm
sed 's/menus::check(&program);/menus::check(\&program, load_tn);/' \
    docs/benchmarks/6502-outline-pair/workload.rs | \
    sed "s|../../../tools/|$W/tree/tools/|g" > "$W/measure.rs"
rustc --edition 2024 -O -L "dependency=$W/vm/release/deps" \
    --extern "actionc_vm=$W/vm/release/libactionc_vm.rlib" \
    "$W/measure.rs" -o "$W/measure"
python3 "$D/measure.py" "$W"
python3 "$D/check.py" "$W" > "$W/windows.txt"
for table in images before mir sites groups trials leaves timings
do
    diff -u "$D/$table.csv" "$W/$table.csv"
done
diff -u "$D/windows.txt" "$W/windows.txt"
```

[measure.py](measure.py) reassembles the entire image, checks the
control, main segment, RUNAD and predicted size, and adjusts the
deferred addresses. The VM uses reassembled routine entries and the
unchanged inline data locations. MADS labels mark the start of each
call and the end of the second read. [leaves.csv](leaves.csv) lists
the new bodies by image and mode. [check.py](check.py) executes
these marked windows with py65. [windows.txt](windows.txt) includes
the two alias controls and the return-address observation.

The artifacts in the scratch directory are temporary. Only the
scripts, tables and reports are needed to repeat the measurements.
