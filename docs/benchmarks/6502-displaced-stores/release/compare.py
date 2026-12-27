"""Compare release goals over the full matrix or time the changed cases."""

import csv
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from statistics import median

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import extras, matrix, options, work
from focused import cases

tools = {
    "controls": work / "old/release/actionc",
    "final-images": work / "next/release/actionc",
}


def compile_one(row, goal, compiler):
    path = work / (row["case"] + "-goal.xex")
    flags = options(row, goal)
    if goal == "default":
        flags.remove("-default")
    cmd = [tools[compiler], "--mode", "mir6502", *flags, "-o", path, row["source"]]
    start = time.monotonic()
    subprocess.run(cmd, check=True)
    elapsed = time.monotonic() - start
    return path.read_bytes(), round(elapsed, 3)


def compare(row):
    outputs = {}
    for goal in ("default", "O2", "O3"):
        for compiler in tools:
            data, _ = compile_one(row, goal, compiler)
            assert outputs.setdefault(goal, data) == data, (row["case"], goal)
    assert outputs["default"] == outputs["O2"]
    print(row["case"], "default, -O2 and -O3 unchanged", flush=True)


def timings(rows):
    with (work / "compile.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["case", "compiler", "run1_s", "run2_s", "run3_s", "median_s"])
        for row in rows:
            name = row["case"]
            data = {k: (work / k / (name + ".xex")).read_bytes() for k in tools}
            if len(set(data.values())) == 1:
                continue
            results = {k: [] for k in tools}
            for i in range(3):
                for key in list(tools)[:: 1 if i % 2 == 0 else -1]:
                    image, elapsed = compile_one(row, "Os", key)
                    assert image == data[key]
                    results[key].append(elapsed)
            for key, times in results.items():
                writer.writerow([name, key, *times, median(times)])
            stream.flush()


rows = sorted([*matrix, *extras, *cases()], key=lambda r: r["case"])
assert len(rows) == len({row["case"] for row in rows}) == 62
if sys.argv[2] == "time":
    timings(rows)
else:
    assert sys.argv[2] == "goals"
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(compare, rows))
