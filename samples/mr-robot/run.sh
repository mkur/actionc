#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
usage() {
  echo "Usage: $0 [--original-graphics] [micro-dos-image]"
  echo "No arguments launch the practice room. An image selects its 22 rooms."
  echo "--original-graphics uses the Datamost artwork and defaults to the corpus image."
}
original=0
if [[ ${1:-} == --original-graphics ]]; then
  original=1
  shift
fi
if [[ ${1:-} == --help ]]; then
  usage
  exit 0
fi
if (( $# > 1 )) || [[ ${1:-} == -* ]]; then
  usage >&2
  exit 2
fi
options=()
if (( $# || original )); then
  python=python3
  if [[ -x "$root/build/mr-robot/.venv/bin/python" ]]; then
    python="$root/build/mr-robot/.venv/bin/python"
  fi
  python=${PYTHON:-$python}
  "$python" "$root/tools/mr-robot/pack.py" "$@"
  options+=(--module-path build/mr-robot/original)
fi
if (( original )); then
  "$python" "$root/tools/mr-robot/graphics.py" "$@"
  options+=(-O3 --module-path tools/mr-robot/atari --module-path build/mr-robot/graphics)
else
  options+=(--module-path samples/mr-robot/practice)
fi
cd "$root"
exec cargo run --release --locked --bin actionc-run -- \
  --mode mir6502 --runtime standalone "${options[@]}" samples/mr-robot/main.act
