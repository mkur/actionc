#!/bin/sh
# Build isolated controls for the two existing configuration gates.
set -eu
work=$1
report=$(cd "$(dirname "$0")" && pwd)
for side in base final
do
    (
        src="$work/$side-gates"
        mkdir "$src"
        cp -R "$work/$side/." "$src/"
        cd "$src"
        python3 - <<'PY'
from pathlib import Path
p = Path('src/mir6502/passes.rs')
text = p.read_text()
needle = 'enable_address_outlining: true,'
assert text.count(needle) == 1
p.write_text(text.replace(needle, '''enable_address_outlining: std::env::var_os("CHECK_NO_OUTLINE").is_none(),
            enable_peepholes: std::env::var_os("CHECK_NO_PEEPHOLES").is_none(),'''))
PY
        export CARGO_TARGET_DIR="$work/$side-gates-target" CARGO_INCREMENTAL=0
        cargo build --release --locked --bin actionc --bin actionc-emit
        compiler="$CARGO_TARGET_DIR/release/actionc"
        driver=docs/benchmarks/6502-optimization-goals/measure.py
        unset CHECK_NO_PEEPHOLES CHECK_NO_OUTLINE
        CHECK_NO_OUTLINE=1 python3 "$driver" "$compiler" "$work/$side-off" -Os
        CHECK_NO_PEEPHOLES=1 python3 "$report/plain.py" "$compiler" "$work/$side-plain"
    )
done
