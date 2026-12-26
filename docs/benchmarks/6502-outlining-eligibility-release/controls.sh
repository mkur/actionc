#!/bin/sh
# Run from the repository root with a disposable absolute working directory.
set -eu
W=$1
side=$2
ref=$3
tree="$W/$side-control"
mkdir -p "$tree"
git archive "$ref" | tar -xf - -C "$tree"
cd "$tree"
python3 - "$side" <<'PY'
from pathlib import Path
import sys
p=Path("src/mir6502/passes.rs")
s=p.read_text()
needle='enable_address_outlining: true,'
assert s.count(needle)==1
p.write_text(s.replace(needle, '''enable_address_outlining: std::env::var_os("CHECK_NO_OUTLINE").is_none(),
            enable_peepholes: std::env::var_os("CHECK_NO_PEEPHOLES").is_none(),'''))
if sys.argv[1]=='final':
    # Restore the original single-block callee gate to measure the scalar family alone.
    p=Path('src/mir6502/outline/sharing.rs')
    s=p.read_text()
    needle='if !returning(index, *id)'
    assert s.count(needle)==1
    p.write_text(s.replace(needle, '''if (std::env::var_os("CHECK_SCALAR_ONLY").is_some()
        && !index.image.program.routines.iter().any(|r| r.id==*id && r.blocks.iter().all(|b| b.ops.iter().all(sequence::simple))))
        || !returning(index, *id)'''))
PY
export CARGO_TARGET_DIR="$tree/target" CARGO_INCREMENTAL=0
cargo build --release --locked --bin actionc --bin actionc-emit
compiler="$CARGO_TARGET_DIR/release/actionc"
measure=docs/benchmarks/6502-optimization-goals/measure.py
unset CHECK_NO_OUTLINE CHECK_NO_PEEPHOLES CHECK_SCALAR_ONLY
CHECK_NO_OUTLINE=1 python3 "$measure" "$compiler" "$W/$side-off" -Os
CHECK_NO_PEEPHOLES=1 python3 docs/benchmarks/6502-address-outlining/plain.py "$compiler" "$W/$side-plain"
if [ "$side" = final ]; then
    CHECK_SCALAR_ONLY=1 python3 "$measure" "$compiler" "$W/scalar-Os" -Os
fi
