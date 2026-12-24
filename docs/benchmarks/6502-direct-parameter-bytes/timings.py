"""Time both compiler orders on the selected images after the rest of the checks."""
import csv
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

BENCH = Path(__file__).resolve().parents[1]
matrix = runpy.run_path(str(BENCH / "6502-sargs-joint/measure.py"))


def time_image(root, key, spec):
    args = matrix["command"](root, spec)
    start = time.monotonic()
    data = subprocess.check_output(args)
    elapsed = time.monotonic() - start
    if data != (root / "mir6502" / (key + ".xex")).read_bytes():
        raise ValueError(f"{key} differs from {root}")
    return f"{elapsed:.3f}"


if __name__ == "__main__":
    before, after = map(Path, sys.argv[1:])
    os.environ.pop("ACTIONC_MIR6502_PEEPHOLES", None)
    roots = {"before": before, "after": after}
    specs = {s["program"] + "-" + s["runtime"]: s
             for s in matrix["rows"](BENCH / "6502-byte-products/images.csv")
             if s["tree"] == "clean" and s["program"] in ("robot", "tn", "sort-dm1", "sort-dm2")}
    specs["robot-cart"] = dict(specs["robot-standalone"], runtime="cart")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["case", "pair", "first", "before_seconds", "after_seconds"])
    for key, spec in sorted(specs.items()):
        for pair, order in enumerate([("before", "after"), ("after", "before")], 1):
            times = {build: time_image(roots[build], key, spec) for build in order}
            writer.writerow([key, pair, order[0], times["before"], times["after"]])
