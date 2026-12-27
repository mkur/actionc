"""Build the frozen release matrix and check each image against its own control."""
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import sha256
from pathlib import Path
import shlex
import subprocess
import sys
import time

from freeze import GOALS, HERE

BENCH = Path("docs/benchmarks")
COMPILER = Path("target/release/actionc")


def read(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def write(path, rows):
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def cases(work):
    if not __debug__ or Path.cwd() != work / "tree" or Path(".git").exists():
        raise SystemExit("Run in WORK/tree after freeze.py with assertions enabled")
    rows = read(work / "cases.csv")
    assert rows == read(HERE / "cases.csv") and len(rows) == 62
    for row in rows:
        assert sha256(Path(row["source"]).read_bytes()).hexdigest() == row["sha256"]
    return rows


def controls():
    audit = BENCH / "6502-size-only"
    initial = read(audit / "images.csv")
    refs = {(r["case"], g): (int(r[g]), r[g + "_sha256"]) for r in initial for g in GOALS}
    assert len(refs) == 186
    for mode in ("compare", "same-page"):
        for r in read(audit / "trials.csv"):
            if r["mode"] == mode:
                key = r["case"], r["goal"]
                assert refs[key][0] == int(r["before"]), key
                refs[key] = int(r["after"]), r["sha256"]
    size = read(BENCH / "6502-displaced-stores/release/production.csv")
    assert len(size) == 62
    for r in size:
        assert refs[r["case"], "Os"] == (int(r["final"]), r["sha256"])
    return refs


def build(job):
    row, goal, work, reference = job
    name = row["case"]
    args = shlex.split(row["O2" if goal == "default" else goal])
    if goal == "default":
        args.remove("-O2")
        for flag in ("-o", "--listing"):
            i = args.index(flag) + 1
            args[i] = args[i].replace("../O2/", "../default/")
    stem = work / goal / name
    start = time.monotonic()
    with stem.with_suffix(".log").open("wb") as log:
        subprocess.run([COMPILER, *args], stderr=log, check=True)
    elapsed = time.monotonic() - start
    data = stem.with_suffix(".xex").read_bytes()
    digest = sha256(data).hexdigest()
    assert (len(data), digest) == reference, (name, goal, len(data), digest, reference)
    assert stem.with_suffix(".asm").stat().st_size
    print(goal, name, len(data), flush=True)
    return dict(case=name, goal=goal, xex_bytes=len(data), sha256=digest, wall_s=f"{elapsed:.6f}")


def main(work):
    rows = cases(work)
    refs = controls()
    jobs = []
    for goal in (*GOALS, "default"):
        (work / goal).mkdir(exist_ok=True)
        for row in rows:
            key = row["case"], "O2" if goal == "default" else goal
            jobs.append((row, goal, work, refs[key]))
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(build, jobs))
    for row in rows:
        for ext in (".xex", ".asm"):
            name = row["case"] + ext
            assert (work / "O2" / name).read_bytes() == (work / "default" / name).read_bytes(), name
    write(work / "builds.csv", results)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
