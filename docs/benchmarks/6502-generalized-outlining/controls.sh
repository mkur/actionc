#!/bin/sh
# Apply test-only gates to disposable archives. No switch goes into actionc.
set -eu
W=$(cd "$1" && pwd)
report=docs/benchmarks/6502-address-outlining
measure=docs/benchmarks/6502-optimization-goals/measure.py
for side in base final
do
    ref=1439b743
    if [ "$side" = final ]; then ref=6215e366; fi
    tree="$W/$side-control-tree"
    mkdir "$tree"
    git archive "$ref" | tar -xf - -C "$tree"
    (
        cd "$tree"
        python3 - <<'PY'
from pathlib import Path
p = Path('src/mir6502/passes.rs')
s = p.read_text()
needle = 'enable_address_outlining: true,'
assert s.count(needle) == 1
p.write_text(s.replace(needle, '''enable_address_outlining: std::env::var_os("CHECK_NO_OUTLINE").is_none(),
            enable_peepholes: std::env::var_os("CHECK_NO_PEEPHOLES").is_none(),'''))
p = Path('src/mir6502/outline/sharing.rs')
if p.exists():
    s = p.read_text()
    needle = '        let mut result = choose(groups, reserved)?;'
    assert s.count(needle) == 1
    p.write_text(s.replace(needle, '''        if let Ok(only) = std::env::var("CHECK_ONLY") {
            groups.retain(|seq, _| only == match seq.end {
                End::Leaf => "leaf", End::Call(_) => "call", _ => "tail",
            });
        }
''' + needle))
PY
        export CARGO_TARGET_DIR="$W/$side-control-target"
        cargo build --release --locked --bin actionc --bin actionc-emit
    )
    compiler="$W/$side-control-target/release/actionc"
    unset CHECK_NO_PEEPHOLES CHECK_NO_OUTLINE CHECK_ONLY
    CHECK_NO_OUTLINE=1 python3 "$measure" "$compiler" "$W/$side-off" -Os
    CHECK_NO_PEEPHOLES=1 python3 "$report/plain.py" "$compiler" "$W/$side-plain"
done
for form in leaf call tail
do
    CHECK_ONLY="$form" python3 "$measure" "$compiler" "$W/only-$form-Os" -Os
done
