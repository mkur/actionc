"""One excluded warm-up, then three rotated, serial XEX-only runs per case and goal."""
from hashlib import sha256
from pathlib import Path
import resource
import shlex
from statistics import median
import subprocess
import sys
import time

from matrix import COMPILER, GOALS, cases, controls, write


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def compile_once(work, row, goal, expected):
    args = shlex.split(row[goal])
    index = args.index("--listing")
    del args[index:index + 2]
    output = work / "single.xex"
    output.unlink(missing_ok=True)
    args[args.index("-o") + 1] = output
    before, start = cpu(), time.monotonic()
    subprocess.run([COMPILER, *args], check=True)
    wall, cost = time.monotonic() - start, cpu() - before
    obj = output.read_bytes()
    assert (len(obj), sha256(obj).hexdigest()) == expected
    return wall, cost


def main(work):
    refs = controls()
    results = []
    for row in cases(work):
        case = row["case"]
        if not case.startswith(("tn-", "robot-")):
            continue
        samples = {g: [] for g in GOALS}
        for run in (0, 1, 2, 3):
            offset = max(run - 1, 0)
            for goal in GOALS[offset:] + GOALS[:offset]:
                wall, cost = compile_once(work, row, goal, refs[case, goal])
                print(case, goal, run, wall, cost, flush=True)
                samples[goal].append((wall, cost))
        for goal, timings in samples.items():
            record = dict(case=case, goal=goal)
            for key, values in zip(("wall", "cpu"), zip(*timings)):
                for label, value in zip(("warmup", "1", "2", "3"), values):
                    record[f"{key}_{label}_s"] = f"{value:.6f}"
                for fn in (median, min, max):
                    record[f"{key}_{fn.__name__}_s"] = f"{fn(values[1:]):.6f}"
            results.append(record)
    assert len(results) == 12
    write(work / "compiler-time.csv", results)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
