#!/bin/sh
# Run from the repository root with a release Action! compiler and the peer tools installed.
set -eu
a=docs/benchmarks/6502-loop-layout
d=${1:-build/loop-layout-audit}
oscar=${OSCAR64:-oscar64}
mp_root=${MP_ROOT:-"$HOME/atari/Mad-Pascal"}
export PYTHONDONTWRITEBYTECODE=1
mkdir -p "$d/mir" "$d/Os" "$d/O3" "$d/mp"
for rt in standalone cart; do
    target/release/actionc --mode mir6502 --runtime "$rt" --origin 0x2000 \
        --listing "$d/mir/bench-$rt.asm" -o "$d/mir/bench-$rt.xex" samples/benchmarks/suite-compat.act
done
for opt in Os O3; do
    "$oscar" -n -tm=atari "-$opt" -g "-o=$d/$opt/loops.xex" "$a/loops.c"
done
cp "$a/loops.pas" "$d/mp/"
(
    cd "$d/mp"
    mp loops.pas "-ipath:$mp_root/lib" "-ipath:$mp_root/blibs"
    mads loops.a65 -x "-i:$mp_root/base" -l:loops.lst -t:loops.lab -o:loops.xex
)
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$d/target" -p actionc-vm
rustc --edition 2024 -O -L "dependency=$d/target/release/deps" \
    --extern "actionc_vm=$d/target/release/libactionc_vm.rlib" "$a/measure.rs" -o "$d/measure"
python3 "$a/audit.py" "$d"
