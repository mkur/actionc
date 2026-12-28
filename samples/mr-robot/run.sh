#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
usage() {
  echo "Usage: $0 [--original-graphics|--sample-graphics] [micro-dos-image]"
  echo "       $0 --practice"
  echo "By default, play the 22 corpus rooms with Datamost artwork and DLI colors."
  echo "--sample-graphics uses the sample artwork for the 22 rooms."
  echo "--practice runs the sample room without Python or a disk image."
}
mode=original
case ${1:-} in
  --original-graphics) shift ;;
  --sample-graphics) mode=sample; shift ;;
  --practice) mode=practice; shift ;;
  --help) usage; exit 0 ;;
esac
if (( $# > 1 )) || [[ ${1:-} == -* ]] || [[ $mode == practice && $# != 0 ]]; then
  usage >&2
  exit 2
fi
options=()
if [[ $mode != practice ]]; then
  python=python3
  if [[ -x "$root/build/mr-robot/.venv/bin/python" ]]; then
    python="$root/build/mr-robot/.venv/bin/python"
  fi
  python=${PYTHON:-$python}
  if ! "$python" -c 'from itertools import pairwise; import py65' 2>/dev/null; then
    echo "The 22 rooms need Python 3.10+ and py65. See samples/mr-robot/README.md for setup or use --practice." >&2
    exit 1
  fi
  "$python" "$root/tools/mr-robot/pack.py" "$@"
  options+=(--module-path build/mr-robot/original)
fi
if [[ $mode == original ]]; then
  "$python" "$root/tools/mr-robot/graphics.py" "$@"
  options+=(-O3 --module-path samples/mr-robot/atari --module-path build/mr-robot/graphics)
else
  options+=(--module-path samples/mr-robot/practice)
fi
cd "$root"
exec cargo run --release --locked --bin actionc-run -- \
  --mode mir6502 --runtime standalone "${options[@]}" samples/mr-robot/main.act
