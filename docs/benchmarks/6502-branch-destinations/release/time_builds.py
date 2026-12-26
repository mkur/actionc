"""Interleave untraced compiles. Time one process at a time after the other checks finish."""
from pathlib import Path
from statistics import median
import csv
import subprocess
import sys
import time

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import matrix, work, options

rows = [r for r in matrix if r["case"].startswith(("tn-", "robot-", "lander-"))]
binary = {"base": Path(sys.argv[2]).resolve(), "final-images": Path(sys.argv[3]).resolve()}
dest = work / "timed.xex"
with (work / "compile.csv").open("w", newline="") as stream:
    writer = csv.writer(stream, lineterminator="\n")
    writer.writerow("case compiler run1_s run2_s run3_s median_s".split())
    for row in sorted(rows, key=lambda r: r["case"]):
        results = {key: [] for key in binary}
        for i in range(3):
            for key in list(binary)[::1 if i % 2 == 0 else -1]:
                start = time.monotonic()
                subprocess.run([binary[key], "--mode", "mir6502", *options(row, "Os"),
                                "-o", dest, row["source"]], check=True, stderr=subprocess.PIPE)
                results[key].append(round(time.monotonic() - start, 3))
                assert dest.read_bytes() == (work / key / (row["case"]+".xex")).read_bytes()
        for key, times in results.items():
            writer.writerow([row["case"], key, *times, median(times)])
            stream.flush()
