"""Qualify full and private-only MIR6502 verification from the repository root."""
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import sha256
from statistics import median
import subprocess as sp
import sys
import tempfile

from probe import PREVIOUS, WORK, cli, export, images
from qualify import allocation_probe, artifacts, profile

REVISION = "a49f8192"
POLICIES = cli.POLICIES = ("full", "private")


def build(policy):
    target = cli.release(policy)
    target.parent.mkdir(parents=True, exist_ok=True)
    env = dict(cli.ENV, ACTIONC_PRIVATE_READS=policy)
    with tempfile.TemporaryDirectory(dir=target.parent.parent) as tree:
        export(REVISION, tree)
        sp.run(["cargo", "build", "--release", "--locked", "--jobs", "4", "--lib",
                "--bin", "actionc", "--bin", "actionc-emit", "--target-dir", target.parent],
               env=env, cwd=tree, check=True)
    allocation_probe(target)


def builds():
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(build, POLICIES))


def timed():
    rows = []
    for case in cli.CASES:
        for policy in POLICIES:
            cli.run(case, policy, warm=True)
        reference = artifacts("full", case)
        if artifacts("private", case) != reference or sha256(reference[0]).hexdigest() != images()[case]:
            raise ValueError(f"{case}: different bytes or diagnostics")
        for pair in range(6):
            order = POLICIES[::-1] if pair % 2 else POLICIES
            for label in (*order, "repeat"):
                result = cli.run(case, "full" if label == "repeat" else label)
                rows.append(dict(case=case, pair=pair, first=order[0], label=label, **result))
            cli.save("samples.csv", rows)
            print(case, pair, order[0], [r["wall_us"] for r in rows[-3:]], flush=True)
    report()


def report():
    with (WORK / "samples.csv").open(newline="") as stream:
        samples = list(csv.DictReader(stream))
    rows = []
    for case in cli.CASES:
        for first in (*POLICIES, "both"):
            data = [r for r in samples if r["case"] == case and first in (r["first"], "both")]
            for metric in ("wall_us", "cpu_us"):
                def values(label):
                    return [int(r[metric]) for r in data if r["label"] == label]
                old, new, repeated = map(values, (*POLICIES, "repeat"))
                if not all(len(v) == (6 if first == "both" else 3) for v in (old, new, repeated)):
                    raise ValueError("incomplete sample series")
                delta = [x - y for x, y in zip(old, new)]
                noise = [abs(x - y) for x, y in zip(old, repeated)]
                rows.append(dict(case=case, first=first, metric=metric, full=median(old),
                                 private=median(new), repeat=median(repeated), saved=median(delta),
                                 noise=median(noise), max_noise=max(noise), wins=sum(v > 0 for v in delta)))
    cli.save("timing.csv", rows)


def previous(filename):
    with (PREVIOUS / filename).open(newline="") as stream:
        return {r["case"]: r for r in csv.DictReader(stream) if r["policy"] == "binding"}


def audit():
    rows = []
    baseline = previous("work.csv")
    for case in cli.CASES:
        reference = None
        for policy in POLICIES:
            info, _, work = profile(case, policy)
            if reference is not None and work != reference:
                raise ValueError(f"{case}: different trace work")
            reference = work
            for key, value in baseline[case].items():
                if key not in ("allocations", "policy") and str(info.get(key, work.get(key, 0))) != value:
                    raise ValueError(f"{case} {policy}: different {key}")
            allocations = cli.run(case, policy, probe="alloc")
            rows.append(dict(**info, allocations=allocations))
            print(case, policy, allocations, flush=True)
    cli.save("work.csv", rows)


def vm():
    cli.vm()
    baseline = previous("vm.csv")
    with (WORK / "vm.csv").open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    if len(rows) != len(cli.CASES) * len(POLICIES):
        raise ValueError("incomplete VM results")
    for row in rows:
        if any(v != baseline[row["case"]][k] for k, v in row.items() if k != "policy"):
            raise ValueError(f"different VM result {row}")


def verify():
    sp.run(["cargo", "build", "--release", "--locked", "--lib", "--bin", "actionc", "--bin", "actionc-emit"],
           env=cli.ENV, check=True)
    allocation_probe(cli.release("default"))
    with (WORK / "work.csv").open(newline="") as stream:
        full = {r["case"]: int(r["allocations"]) for r in csv.DictReader(stream) if r["policy"] == "full"}
    for case in cli.CASES:
        cli.run(case, "default", warm=True)
        if artifacts("default", case) != artifacts("private", case):
            raise ValueError(f"{case}: different default output or diagnostics")
        current, _, counts = profile(case, "default")
        original, _, reference = profile(case, "private")
        if current["decisions"] != original["decisions"] or counts != reference:
            raise ValueError(f"{case}: different default decisions or trace work")
        requests = cli.run(case, "default", probe="alloc")
        if requests >= full[case]:
            raise ValueError(f"{case}: default lost the allocation saving")
        print("verified default", case, requests, flush=True)


if __name__ == "__main__":
    WORK.mkdir(parents=True, exist_ok=True)
    phases = dict(build=builds, timed=timed, report=report, audit=audit, vm=vm, verify=verify)
    for phase in sys.argv[1:] or ["build", "timed", "audit", "vm", "verify"]:
        phases[phase]()
