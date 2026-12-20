"""Time several prebuilt drivers against one set of reference images."""
from pathlib import Path
import argparse
import json
import runpy
import statistics
import sys


run = runpy.run_path(str(Path(__file__).resolve().parents[1] / "6502-analysis-reuse/pairs.py"))["run"]


def measure(images, binaries, case):
    drivers = {p.name: str(p.resolve()) for p in binaries}
    if len(drivers) != len(binaries) or len(drivers) < 2:
        raise ValueError("Provide at least two binaries with distinct names")
    order = list(drivers)
    for binary in drivers.values():
        run(binary, images, case)
    samples = []
    for names in [order, order[::-1]] * 2:
        row = {name: run(drivers[name], images, case) for name in names}
        print(case, row, file=sys.stderr, flush=True)
        samples.append(row)
    medians = {k: round(statistics.median(r[k]["seconds"] for r in samples), 6) for k in order}
    pairs = list(zip(order, order[1:]))
    if len(order) > 2:
        pairs.append((order[0], order[-1]))
    saved = {
        f"{a}-{b}": [round(r[a]["seconds"] - r[b]["seconds"], 6) for r in samples]
        for a, b in pairs
    }
    return dict(samples=samples, median_seconds=medians, saved_seconds=saved)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("images", help="Reference directory containing D/*.xex")
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--cases", nargs="+", default=["TN", "Sort", "Dijk"])
    args = parser.parse_args()
    print(json.dumps({c: measure(args.images, args.binaries, c) for c in args.cases}, indent=2))
