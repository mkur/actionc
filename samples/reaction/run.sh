#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "Usage: $0 [boing|lander|both]"
  echo "By default, close Boing's emulator window to start Lander."
}

if (( $# > 1 )); then
  usage >&2
  exit 2
fi
case "${1-both}" in
  boing|lander) samples=("$1") ;;
  both) samples=(boing lander) ;;
  -h|--help) usage; exit 0 ;;
  *) usage >&2; exit 2 ;;
esac

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
for sample in "${samples[@]}"; do
  echo "Starting $sample"
  cargo run --release --locked --bin actionc-run -- \
    --mode mir6502 --runtime standalone "samples/reaction/$sample.act"
done
