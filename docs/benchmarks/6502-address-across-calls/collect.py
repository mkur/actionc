"""Run from an archived tree with release actionc and actionc-emit under WORK/base."""
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import sha256
from pathlib import Path
import subprocess
import sys

work = Path(sys.argv[1]).resolve()
bench = Path("docs/benchmarks")
matrix = list(csv.DictReader((bench / "6502-constant-scaling/images.csv").open()))
for rt in ("cart", "standalone"):
    matrix.append(dict(case="tndbg-" + rt, source="samples/tn/modern/TNDBG.ACT", origin="0x2C00"))
published = {r["case"]: r for r in csv.DictReader(
    (bench / "6502-outlining-eligibility-release/images.csv").open())}
assert set(published) == {r["case"] for r in matrix}
extras = [dict(case=name+"-"+rt, source=source, origin=origin)
          for name, source, origin in [
              ("full", "samples/benchmarks/suite.act", "0x2000"),
              ("nongraphics", "samples/benchmarks/suite-nongraphics.act", "0x2000"),
              ("printf", "samples/toolkit/modern/PRINTF.DM1", "0x3000"),
              ("real", "samples/toolkit/modern/REAL.DM1", "0x3000"),
              ("homes", "fixtures/runtime/parameter_homes.act", "0x3000"),
              ("scalars", "fixtures/runtime/parameter_scalars.act", "0x3000"),
              ("single", "fixtures/runtime/pointer_retention.act", "0x3000"),
              ("transfers", "fixtures/runtime/dual_pointer_word_transfers.act", "0x3000")]
          for rt in ("cart", "standalone")]


def options(row, goal):
    name = row["case"]
    path = ["--module-path", "samples/mr-robot/practice"] if name.startswith("robot-") else []
    return ["--runtime", name.rsplit("-", 1)[1], "--origin", row["origin"], "-"+goal, *path]


def collect(job):
    row, goal = job
    name = row["case"]
    dest = work / ("base-" + goal)
    dest.mkdir(exist_ok=True)
    s = dest / name
    opts = options(row, goal)
    if goal == "Os":
        with s.with_suffix(".mir").open("wb") as stream:
            subprocess.run([work / "base/actionc-emit", "--profile", "modern", "--backend", "mir6502",
                            *opts, "--emit-materialized-mir6502", row["source"]], check=True, stdout=stream)
    subprocess.run([work / "base/actionc", "--mode", "mir6502", *opts, "--listing", s.with_suffix(".asm"),
                    "-o", s.with_suffix(".xex"), row["source"]], check=True)
    if name in published and goal == "Os":
        assert sha256(s.with_suffix(".xex").read_bytes()).hexdigest() == published[name]["final_sha256"]
    print(name, goal, flush=True)


if __name__ == "__main__":
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(collect, [(r, g) for g in ("Os", "O2", "O3")
                                for r in (list(reversed(matrix)) + extras if g == "Os" else matrix)]))
