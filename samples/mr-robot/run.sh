#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
pack=samples/mr-robot/practice
if (( $# > 1 )); then
  echo "Usage: $0 [micro-dos-image]" >&2
  exit 2
fi
if (( $# )); then
  "${PYTHON:-python3}" "$root/tools/mr-robot/pack.py" "$1"
  pack=build/mr-robot/original
fi
cd "$root"
exec cargo run --release --locked --bin actionc-run -- \
  --mode mir6502 --runtime standalone --module-path "$pack" samples/mr-robot/main.act
