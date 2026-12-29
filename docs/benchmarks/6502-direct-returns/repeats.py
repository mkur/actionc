"""Recheck practice and noisy measurements with the final compiler first."""
import json
from pathlib import Path
from statistics import median
import subprocess
import sys


def pairs(rows):
    assert len(rows) == 144
    for goal, case in dict.fromkeys((r["goal"], r["case"]) for r in rows):
        groups = [[r["wall_s"] for r in rows
                   if r["round"] and (r["case"], r["goal"], r["build"]) == (case, goal, build)]
                  for build in "ABC"]
        a, _, c = map(median, groups)
        if (case == "robot-standalone" or c > 1.02 * a
                or any(max(g) > 1.05 * min(g) for g in groups)):
            yield case, goal


if __name__ == "__main__":
    assert __debug__
    work = Path(sys.argv[1])
    measure = Path(__file__).resolve().parents[1] / "6502-bounded-selection/measure.py"
    rows = [json.loads(line) for name in ("timing-O2.jsonl", "timing-other.jsonl")
            for line in (work / name).read_text().splitlines()]
    for case, goal in pairs(rows):
        subprocess.run([sys.executable, measure, work, "--builds", "CA", "--cases", case,
                        "--goals", goal, "--rounds", "3", "--output",
                        work / f"repeat-{case}-{goal}.jsonl"], check=True)
