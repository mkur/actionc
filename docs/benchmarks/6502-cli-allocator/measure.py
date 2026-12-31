"""Compare the CLI allocators on macOS, using only standalone MIR6502."""
import csv
from hashlib import sha256
from itertools import permutations
import os
from pathlib import Path
from statistics import median
import subprocess as sp
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-verification-handoffs"))
from qualify import allocation_probe, artifacts, cli, profile

WORK = cli.WORK = Path("build/allocator").resolve()
cli.POLICIES = ("system", "default")
# The override is a historical control. Only this one child receives it.
LABELS = ("nano_off", "system", "mimalloc")


def build():
    for policy in cli.POLICIES:
        args = ["cargo", "build", "--release", "--locked", "--lib"]
        for binary in ("actionc", "actionc-emit", "actionc-run", "actionc-65816"):
            args.extend(["--bin", binary])
        if policy == "system":
            args.append("--no-default-features")
        sp.run([*args, "--target-dir", cli.release(policy).parent], env=cli.ENV, check=True)


def reference(case):
    for policy in cli.POLICIES:
        cli.run(case, policy, warm=True)
    ref = artifacts("system", case)
    if ref != artifacts("default", case):
        raise ValueError(f"{case} XEX or diagnostics changed")
    with (HERE.parent / "6502-core-tail-audit/work.csv").open(newline="") as stream:
        old = next(r for r in csv.DictReader(stream) if r["case"] == case)
    if sha256(ref[0]).hexdigest() != old["sha256"]:
        raise ValueError(f"{case} output differs from the pre-allocator release")
    return ref, old


def run(case, label, expected):
    policy = "default" if label == "mimalloc" else "system"
    env = dict(cli.ENV)
    if label == "nano_off":
        env["MallocNanoZone"] = "0"
    path = WORK / "trial.xex"
    path.unlink(missing_ok=True)
    cmd = [cli.release(policy) / "actionc", *cli.args(case), "-o", path]
    with tempfile.TemporaryFile() as logs:
        start = time.perf_counter_ns()
        with sp.Popen(cmd, env=env, stdout=sp.DEVNULL, stderr=logs) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        wall_us = (time.perf_counter_ns() - start) // 1000
        logs.seek(0)
        diagnostics = logs.read()
    if child.returncode or (path.read_bytes(), diagnostics) != expected:
        raise ValueError(f"{case} {label} failed or changed output {diagnostics!r}")
    return dict(allocator=label, MallocNanoZone=env.get("MallocNanoZone", "unset"),
                wall_us=wall_us, cpu_us=round(1e6 * (usage.ru_utime + usage.ru_stime)),
                peak_rss_bytes=usage.ru_maxrss)


def timed():
    if sys.platform != "darwin" or "MallocNanoZone" in cli.ENV:
        raise ValueError("This comparison needs macOS and a clean benchmark environment")
    samples = []
    for case in cli.CASES:
        ref, _ = reference(case)
        run(case, "nano_off", ref)
        for n, order in enumerate(permutations(LABELS)):
            for position, label in enumerate(order):
                row = run(case, label, ref)
                samples.append(dict(case=case, round=n, position=position, **row))
                print(case, n, label, row["wall_us"], flush=True)
    cli.save("samples.csv", samples)
    report()


def report():
    with (WORK / "samples.csv").open(newline="") as stream:
        samples = list(csv.DictReader(stream))
    rows = []
    for case in cli.CASES:
        batch = [r for r in samples if r["case"] == case]
        expected = [(str(i), str(j), label) for i, order in enumerate(permutations(LABELS))
                    for j, label in enumerate(order)]
        if [(r["round"], r["position"], r["allocator"]) for r in batch] != expected:
            raise ValueError(f"{case} missing or reordered samples")

        def values(label, key="wall_us"):
            return [int(r[key]) for r in batch if r["allocator"] == label]

        system = values("system")
        for label in LABELS:
            wall = values(label)
            delta = [a - b for a, b in zip(system, wall)]
            rows.append(dict(case=case, allocator=label, wall_us=median(wall),
                             min_us=min(wall), max_us=max(wall), cpu_us=median(values(label, "cpu_us")),
                             rss_mib=round(median(values(label, "peak_rss_bytes")) / 2**20, 1),
                             paired_saving_us=median(delta), wins=sum(d > 0 for d in delta),
                             saving_pct=round(100 * median(delta) / median(system), 1)))
    cli.save("timing.csv", rows)
    for row in rows:
        print(row, flush=True)


def check():
    # A caller with its own global allocator must still link the default library.
    allocation_probe(cli.release("default"))
    rows = []
    for case in cli.CASES:
        _, old = reference(case)
        requests = cli.run(case, "default", probe="alloc")
        stock, _, counters = profile(case, "system")
        current, _, measured = profile(case, "default")
        if (current != dict(stock, policy="default") or counters != measured
                or current["decisions"] != old["decisions"]):
            raise ValueError(f"{case} changed selection decisions or trace work")
        rows.append(dict(case=case, xex=current["xex"], sha256=current["sha256"],
                         decisions=current["decisions"], caller_requests=requests))
        print("checked", case, flush=True)
    cli.save("work.csv", rows)


def vm():
    cli.vm()
    with (HERE.parent / "6502-private-initialization/vm.csv").open(newline="") as stream:
        old = {r["case"]: r for r in csv.DictReader(stream) if r["policy"] == "private"}
    with (WORK / "vm.csv").open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    expected = [dict(old[case], policy=p) for case in cli.CASES for p in cli.POLICIES]
    if rows != expected:
        raise ValueError("standalone VM results changed")


if __name__ == "__main__":
    WORK.mkdir(parents=True, exist_ok=True)
    steps = dict(build=build, timed=timed, check=check, vm=vm)
    for name in sys.argv[1:] or steps:
        steps[name]()
