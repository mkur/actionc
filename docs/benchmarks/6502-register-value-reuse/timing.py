"""Alternate untraced release CLI runs. CPU accounting uses POSIX getrusage."""
import csv
from multiprocessing import Pool
from pathlib import Path
import resource
import subprocess
import sys
import time


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_stime + usage.ru_utime


def time_case(args):
    root, row = args
    key = row["case"]
    name, runtime = key.rsplit("-", 1)
    output = root / ("timing-" + key)
    params = ["--mode", "mir6502", "--runtime", runtime, "--origin", row["origin"]]
    if name == "robot":
        params += ["--module-path", "samples/mr-robot/practice"]
    params += ["--listing", output.with_suffix(".asm"), "-o", output.with_suffix(".xex"), row["source"]]
    results = []
    for trial in range(5):
        sides = ("base", "final") if trial % 2 else ("final", "base")
        for side in sides:
            start = cpu()
            tic = time.perf_counter()
            subprocess.run([root / side / "bin/actionc", *params], check=True, capture_output=True)
            wall = time.perf_counter() - tic
            elapsed = cpu() - start
            reference = root / side / "mir6502" / (key + ".xex")
            assert output.with_suffix(".xex").read_bytes() == reference.read_bytes()
            if trial:
                results.append(dict(case=key, trial=trial, compiler=side,
                                    wall_seconds=round(wall, 3), cpu_seconds=round(elapsed, 3)))
    return results


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable Python assertions")
    root = Path(sys.argv[1])
    path = Path(__file__).resolve().parents[1] / "6502-constant-scaling" / "images.csv"
    with path.open() as stream:
        cases = [(root, row) for row in csv.DictReader(stream)
                 if row["case"].startswith(("tn-", "robot-"))]
    with Pool(2) as pool, (root / "timing.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=["case", "trial", "compiler", "wall_seconds", "cpu_seconds"],
                                lineterminator="\n")
        writer.writeheader()
        for result in pool.imap(time_case, cases):
            writer.writerows(result)
            stream.flush()
