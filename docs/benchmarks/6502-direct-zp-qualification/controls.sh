# Run from the repository root with W set to a fresh absolute output directory.
set -eu
side=$1
rev=$2
mkdir "$W/$side-gates"
git archive "$rev" | tar -xf - -C "$W/$side-gates"
cd "$W/$side-gates"
python3 - <<'PY'
from pathlib import Path

p = Path('src/mir6502/passes.rs')
s = p.read_text().replace('\r\n', '\n')
switch = 'std::env::var("CHECK_GATE").as_deref()'
for field, value in {
    'pointer_loop_retention': 'false',
    'pointer_call_retention': f'matches!({switch}, Ok("off" | "call"))',
    'bounded_call_pointer_retention': f'matches!({switch}, Ok("off" | "call"))',
    'pointer_promotion': f'matches!({switch}, Ok("off" | "promote"))',
    'peepholes': f'{switch} != Ok("plain")',
}.items():
    old = f'enable_{field}: true,'
    assert s.count(old) == 1
    s = s.replace(old, f'enable_{field}: {value},')
p.write_text(s)
PY
export CARGO_TARGET_DIR="$W/gates-target" CARGO_INCREMENTAL=0
cargo build --locked --release --bin actionc --bin actionc-emit
for switch in off call promote plain; do
  CHECK_GATE=$switch python3 docs/benchmarks/6502-address-outlining/plain.py \
    "$CARGO_TARGET_DIR/release/actionc" "$W/$side-$switch"
done
