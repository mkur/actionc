"""Price the pinned 75 workloads for each optimization goal, including taken page penalties."""
import json
from multiprocessing import Pool
from pathlib import Path
import sys

from matrix import BENCH, GOALS, cases, read, write

sys.path.insert(0, str(BENCH / "6502-size-only"))
from timing import jobs, key_for, task


def profile(job):
    try:
        task(job)
    except Exception as error:
        raise RuntimeError(f"Failed {job[:4]}") from error


def main(work):
    cases(work)
    prior = {(r["goal"], r["case"], r["proc"]): r
             for r in read(BENCH / "6502-size-only/timings.csv")}
    assert len(prior) == 150
    (work / "cpu").mkdir(exist_ok=True)
    inputs = {}
    paths = {}
    for goal in GOALS:
        for case, proc in jobs():
            job = key_for(work / goal / case, proc)
            # The frozen key covers XEX bytes, listing, name and both addresses.
            inputs[job[-1]] = job
            paths[goal, case, proc] = job[-1]
    assert len(paths) == 225
    print(len(paths), "measurements,", len(inputs), "unique CPU inputs", flush=True)
    with Pool(3) as pool:
        pool.map(profile, inputs.values(), chunksize=1)
    results = {k: json.loads((work / "cpu" / k).read_text()) for k in inputs}
    rows = []
    for key, identity in paths.items():
        goal, case, proc = key
        _, _, start, end, _ = inputs[identity]
        total, penalty = results[identity]
        if goal != "Os":
            old = prior[key]
            assert [total, penalty] == [int(old["same-page"]), int(old["same-page_branch_penalty"])], key
        rows.append(dict(case=case, goal=goal, procedure=proc, start=f"${start:04X}",
                         procedure_bytes=end - start, cycles=total, branch_page_cycles=penalty,
                         delta_vs_O2=total - results[paths["O2", case, proc]][0]))
    write(work / "cycles.csv", rows)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
