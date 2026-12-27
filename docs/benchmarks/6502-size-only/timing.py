"""Price the same bounded workloads as the alignment audit on stock and trial images."""

import csv
import json
import sys
from hashlib import sha256
from multiprocessing import Pool
from pathlib import Path

sys.path.insert(0, "docs/benchmarks/6502-loop-alignment")
from measure import jobs, procedures, run, work


def task(data):
    stem, proc, start, end, key = data
    text = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    xex = stem.with_suffix(".xex").read_bytes()
    origin = int.from_bytes(xex[2:4], "little")
    cycles, taken = run(xex, proc, start, end, text)
    paid = sum(
        n
        for pc, n in taken.items()
        if ((pc + 2) >> 8)
        != (
            (pc + 2 + int.from_bytes(xex[pc - origin + 7 : pc - origin + 8], "little", signed=True))
            >> 8
        )
    )
    print(stem.parent.parent.name, stem.parent.name, stem.name, proc, cycles, paid, flush=True)
    (work / "cpu" / key).write_text(json.dumps([cycles, paid]))


def key_for(stem, proc):
    text = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    [(start, end)] = [(a, b) for a, b, n in procedures(text) if n == proc]
    xex = stem.with_suffix(".xex").read_bytes()
    code = xex + text.encode()
    key = sha256(f"{proc} {start} {end} ".encode() + code).hexdigest()
    return (stem, proc, start, end, key)


if __name__ == "__main__":
    assert __debug__
    (work / "cpu").mkdir(exist_ok=True)
    batch = {}
    output = []
    names = sys.argv[2:]
    for goal in ("O2", "O3"):
        for case, proc in jobs():
            keys = []
            for mode in names:
                stem = work / mode / goal / case
                job = key_for(stem, proc)
                key = job[-1]
                if not (work / "cpu" / key).exists():
                    batch.setdefault(key, job)
                keys.append(key)
            output.append((goal, case, proc, keys))
    print("New jobs", len(batch), flush=True)
    with Pool(3) as pool:
        pool.map(task, batch.values(), chunksize=1)
    prev = Path("docs/benchmarks/6502-loop-alignment/profiles.csv")
    with prev.open() as f:
        baseline = {(row["case"], row["proc"]): row for row in csv.DictReader(f)}
    with (work / "timings.csv").open("w", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(
            ["goal", "case", "proc"] + [m + s for m in names for s in ["", "_branch_penalty"]]
        )
        for goal, case, proc, keys in output:
            results = [json.loads((work / "cpu" / k).read_text()) for k in keys]
            if goal == "O3":
                old = baseline[case, proc]
                assert results[0] == [
                    int(old["cycles"]),
                    int(old["forward_cycles"]) + int(old["backward_cycles"]),
                ], (case, proc, results[0])
            w.writerow([goal, case, proc] + [v for pair in results for v in pair])
