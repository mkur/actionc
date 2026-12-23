# Reproducing the [row and multiplier audit](README.md)

Use one POSIX shell from the checkout containing this report, with Git,
Rust, MADS 2.1.8 on PATH and Python 3.10+ with py65 1.2.0. Keep assertions
enabled. Use a fresh directory so the VM driver sees exactly one release
library for each dependency. The scripts match the listing and allocation
at `1015da56`. A changed listing requires inspecting the replacement windows.

## Linked experiments

```sh
set -eu
unset CARGO_TARGET_DIR ACTIONC_MIR6502_PEEPHOLES
out=$(mktemp -d)
report=docs/benchmarks/6502-row-products
mkdir "$out/base" "$out/instrument"
git archive 1015da56 | tar -xf - -C "$out/base"
git archive 1015da56 | tar -xf - -C "$out/instrument"
cp -R "$report" "$out/base/docs/benchmarks/"
cd "$out/base"
cargo build --locked --release --bin actionc --bin actionc-emit
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml --test mr_robot
for origin in 3000 41C7; do
    d=pages/$origin/base
    mkdir -p "$d"
    for rt in cart standalone; do
        target/release/actionc --mode mir6502 --origin "0x$origin" --runtime "$rt" \
            --module-path samples/mr-robot/practice --listing "$d/robot-$rt.asm" \
            -o "$d/robot-$rt.xex" samples/mr-robot/main.act
    done
done
python3 -B "$report/measure.py" pages/3000 pages/41C7
python3 -B "$report/arithmetic.py" pages/3000 pages/41C7
python3 -B "$report/check.py" pages/3000 pages/41C7
cmp "$report/rows.csv" pages/rows.csv
cmp "$report/crosscheck.csv" pages/crosscheck.csv
```

[measure.py](measure.py) uses the [listing assembler](../6502-codegen-refresh/trials.py)
to relocate labels and deferred storage, the [practice harness](../6502-codegen-refresh/practice.py)
for the VM trace, and the [factor probe](../6502-multiplication-specializations/probe.py)
for the existing shared body. Use the original listing for control PCs and
the generated label files for changed images. Original instruction address
comments in changed listings are stale.

| CSV name | Meaning |
|---|---|
| `take`, `support` | Inline shift/add in just one routine |
| `index`, `byte` | Original calls with column in Y, or narrow Support alone |
| `shift`, `table` | Replace both hot products and add the column explicitly |
| `-y` | Leave the column in Y for the final load |
| `-three`, `-five` | Also replace the first or all three MoveEnemy loads |
| `shared`, `exact` | Specialize all remaining generated MultB calls, optionally preserving exit bytes |

Use the [image runner](../6502-codegen-refresh/images.py) to repeat the
corpus screen. Inspect both preceding instructions because the constant
can be in A or X. Count timed calls by joining the original JSR PCs to
the VM instruction visits. The two visit columns are zero and four enemies.

```sh
python3 -B docs/benchmarks/6502-codegen-refresh/images.py corpus
grep -B 2 'JSR.A proc_actionc_MultB ' corpus/mir6502/*.asm
python3 -B - <<'PY'
import csv, re
from pathlib import Path
p = Path("pages/3000/control")
counts = []
for actors in ["false", "true"]:
    with (p / f"visits-{actors}.csv").open() as f:
        counts.append({int(pc): int(n) for pc, n, _ in csv.reader(f)})
asm = Path("pages/3000/base/robot-standalone.asm").read_text()
for name, body in re.findall(r"^; ===== PROC (\S+).*?\n(.*?)^; ===== END PROC ", asm, re.M | re.S):
    for helper, pc in re.findall(r"JSR.A proc_(actionc_MultB|syslib_MultI) +; \$([0-9A-F]{4}):", body):
        print(name, helper, pc, *[c.get(int(pc, 16), 0) for c in counts])
PY
```

## Privacy and compiler work

Apply the diagnostic patch only in the second disposable tree. It replaces
short-circuiting with a count of the same predicates and resumes one
otherwise rejected candidate for inspection. It never selects that candidate.
Compare `work` in the two manifests for each runtime.

```sh
cd "$out/instrument"
git apply "$out/base/$report/census.patch"
cargo build --locked --release --bin actionc-emit
for build in base instrument; do
    cd "$out/$build"
    for rt in cart standalone; do
        target/release/actionc-emit --profile modern --backend mir6502 --runtime "$rt" \
            --module-path samples/mr-robot/practice --origin 0x3000 \
            --trace-mir6502 "trace-$rt" --trace-routine r0 --trace-max-bytes 0 \
            --emit-load samples/mr-robot/main.act >"audit-$rt.xex" 2>"census-$rt"
        cmp "audit-$rt.xex" "$out/base/pages/3000/base/robot-$rt.xex"
        cat "census-$rt"
        grep -E 'materializations|emission_invocations|inner_emission_probes|home_trials' \
            "trace-$rt/manifest.json"
    done
done
```

For the newline check, copy just the original $3000 image directory
(`pages/3000/base`) and VM tests to a third tree. Link the VM target
directory to the release build. Convert both input listings and
`tools/vm-runtime-tests/tests/mr_robot.rs` to CRLF. From that tree run
the same measure and check scripts with just `pages/3000`. Compare every
XEX byte for byte and both CSVs to the $3000 rows from the LF run.
