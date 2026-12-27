"""Build the three release controls and single-selector experiments in a disposable archive."""

import csv
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import extras, matrix, options, work
from focused import cases

if not __debug__ or Path.cwd() != work / "tree" or Path(".git").exists():
    raise RuntimeError("Run from the disposable archive with assertions enabled")
rows = list(reversed(matrix)) + extras + list(cases())
assert len(rows) == len({r["case"] for r in rows}) == 62


def reference(name):
    with (Path("docs/benchmarks") / name).open() as f:
        return {r["case"]: r["sha256"] for r in csv.DictReader(f)}


refs = {
    "Os": reference("6502-displaced-stores/release/production.csv"),
    "O3": reference("6502-loop-alignment/images.csv"),
}


def build(job):
    mode, goal, row = job
    name = row["case"]
    dest = work / mode / goal / name
    dest.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, SIZE_AUDIT=mode)
    prog = "stock-bin" if mode == "stock" else "probe-bin"
    with dest.with_suffix(".log").open("w") as f:
        subprocess.run(
            [
                work / prog,
                "--mode",
                "mir6502",
                *options(row, goal),
                "--listing",
                dest.with_suffix(".asm"),
                "-o",
                dest.with_suffix(".xex"),
                row["source"],
            ],
            env=env,
            stderr=f,
            check=True,
        )
    data = dest.with_suffix(".xex").read_bytes()
    if mode == "stock" and goal in refs:
        assert sha256(data).hexdigest() == refs[goal][name], name
    if mode == "base":
        assert data == (work / "stock" / goal / (name + ".xex")).read_bytes(), name
    print(mode, goal, name, len(data), flush=True)


modes = {
    "stock": "Os O2 O3",
    "base": "Os O2 O3",
    "no-compare": "Os",
    "no-outline": "Os",
    "no-share": "Os",
    "no-carry": "Os",
    "compare": "O2 O3",
    "same-page": "O2 O3",
    "second": "O2 O3",
    "plain": "Os",
    "strict-inline": "Os",
}
if __name__ == "__main__":
    with ThreadPoolExecutor(4) as pool:
        list(
            pool.map(
                build, [(m, g, r) for m in sys.argv[2:] for g in modes[m].split() for r in rows]
            )
        )
