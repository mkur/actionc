"""Measure untraced release CLI pairs. Keep all traces outside the timed interval."""
import argparse
import resource
from pathlib import Path
from statistics import median
import subprocess as sp
from time import perf_counter_ns

from collect import inputs, write


def cpu_ms():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return (usage.ru_utime + usage.ru_stime) * 1000


def run(before, after, out, cases, goals, rounds):
    out.mkdir(exist_ok=True, parents=True)
    records = []
    summary = []
    sources = dict(inputs("audit"))
    for goal in goals:
        for name in cases:
            flags = sources[name]
            pairs = []
            reference = None
            for i in range(-2, rounds):
                pair = {}
                builds = [("base", before), ("trial", after)]
                for label, bins in builds[::1 if i % 2 == 0 else -1]:
                    path = out / (label + ".xex")
                    cmd = [bins / "actionc", "--runtime", "standalone", "-" + goal,
                           "-o", path, *flags]
                    cpu = cpu_ms()
                    start = perf_counter_ns()
                    result = sp.run(cmd, check=True, capture_output=True)
                    pair[label] = (perf_counter_ns() - start) / 1e6
                    pair[label + "_cpu"] = round(cpu_ms() - cpu, 6)
                    output = (path.read_bytes(), result.stdout, result.stderr)
                    if reference is None:
                        reference = output
                    assert output == reference, (name, label, i)
                if i >= 0:
                    pairs.append(pair)
                    records.append(dict(case=name, goal=goal, pair=i, **pair))
            delta = [p["base"] - p["trial"] for p in pairs]
            cpu_delta = [p["base_cpu"] - p["trial_cpu"] for p in pairs]
            row = dict(case=name, goal=goal, size=len(reference[0]),
                       base=median(p["base"] for p in pairs),
                       trial=median(p["trial"] for p in pairs),
                       saved=median(delta), low=min(delta), high=max(delta),
                       faster=sum(x > 0 for x in delta), cpu_saved=median(cpu_delta))
            row = {k: round(v, 3) if isinstance(v, float) else v for k, v in row.items()}
            summary.append(row)
            print(row, flush=True)
            write(out / "pairs.csv", records)
            write(out / "timing.csv", summary)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("before", type=Path)
    p.add_argument("after", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--cases", nargs="+", default=[
        "filter", "one", "filter-Indirect", "filter-Wrapped", "filter-Direct",
        "steps", "translate", "reuse", "robot-standalone", "tn-standalone",
    ])
    p.add_argument("--goals", nargs="+", default=["Os"])
    p.add_argument("--rounds", default=10, type=int)
    args = p.parse_args()
    run(args.before, args.after, args.output, args.cases, args.goals, args.rounds)
