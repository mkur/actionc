"""Qualify standalone block-local reaching definitions from the repository root."""
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import sha256
from pathlib import Path
from statistics import median
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
PREVIOUS = HERE.parent / "6502-late-pointer-validation"
sys.path.insert(0, str(PREVIOUS))
from measure import cli, profile

WORK = cli.WORK = Path("build/local-defs").resolve()

CASES = cli.CASES
POLICIES = cli.POLICIES = ("solver", "local")


def baseline(filename):
    with (PREVIOUS / filename).open(newline="") as stream:
        return {r["case"]: r for r in csv.DictReader(stream) if r["policy"] == "defer"}


def build(policy):
    target = cli.release(policy)
    target.parent.mkdir(parents=True, exist_ok=True)
    env = dict(cli.ENV, ACTIONC_LOCAL_REACHING=policy)
    with (WORK / policy / "build.log").open("w") as log:
        sp.run(["cargo", "build", "--release", "--locked", "--jobs", "4", "--lib",
                "--bin", "actionc", "--bin", "actionc-emit", "--target-dir", target.parent],
               env=env, check=True, stdout=log, stderr=sp.STDOUT)
    allocation_probe(target)
    print("built", policy, flush=True)


def allocation_probe(target):
    sp.run(["rustc", "--edition=2024", "-O", HERE.parent / "6502-compiler-performance/alloc.rs",
            "-L", f"dependency={target}/deps", "--extern", f"actionc={target}/libactionc.rlib",
            "-o", target / "alloc"], env=cli.ENV, check=True)


def builds():
    WORK.mkdir(parents=True, exist_ok=True)
    (WORK / "revision").write_bytes(sp.check_output(["git", "rev-parse", "HEAD"]))
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(build, POLICIES))


def artifacts(policy, case):
    path = cli.folder(policy, case)
    return (path / "xex").read_bytes(), (path / "diagnostics").read_bytes()


def timed():
    rows = []
    audited = baseline("work.csv")
    for case in CASES:
        for policy in POLICIES:
            cli.run(case, policy, warm=True)
        reference = artifacts("solver", case)
        if any(artifacts(p, case) != reference for p in POLICIES):
            raise ValueError(f"{case}: different bytes or diagnostics")
        if sha256(reference[0]).hexdigest() != audited[case]["sha256"]:
            raise ValueError(f"{case}: different from audited XEX")
        for pair in range(6):
            order = POLICIES[::-1] if pair % 2 else POLICIES
            for label in (*order, "repeat"):
                result = cli.run(case, "solver" if label == "repeat" else label)
                rows.append(dict(case=case, pair=pair, first=order[0], label=label, **result))
            cli.save("samples.csv", rows)
            print(case, pair, order[0], [r["wall_us"] for r in rows[-3:]], flush=True)
    report()


def report():
    with (WORK / "samples.csv").open(newline="") as stream:
        samples = list(csv.DictReader(stream))
    rows = []
    for case in CASES:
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
                rows.append(dict(case=case, first=first, metric=metric, solver=median(old),
                                 local=median(new), repeat=median(repeated), saved=median(delta),
                                 noise=median(noise), max_noise=max(noise), wins=sum(v > 0 for v in delta)))
    cli.save("timing.csv", rows)
    for row in rows:
        if row["metric"] == "wall_us" and row["first"] != "both":
            print(row["case"], row["first"], "first: paired saving", row["saved"],
                  "us, noise", row["noise"], "us", flush=True)


def audit():
    rows = []
    audited = baseline("work.csv")
    for case in CASES:
        ref = audited[case]
        reference = None
        for policy in POLICIES:
            info, _, counts = profile(case, policy)
            if reference is not None and counts != reference:
                raise ValueError(f"{case}: different trace work")
            reference = counts
            work = {k: counts.get(k, 0) for k in ref if k not in info and k != "allocations"}
            row = dict(**info, allocations=cli.run(case, policy, probe="alloc"), **work)
            for key, value in row.items():
                if key not in ("allocations", "policy") and str(value) != ref[key]:
                    raise ValueError(f"{case} {policy}: different {key}")
            rows.append(row)
            print(case, policy, row["allocations"], flush=True)
    cli.save("work.csv", rows)


def vm():
    cli.vm()
    audited = baseline("vm.csv")
    with (WORK / "vm.csv").open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    if len(rows) != len(CASES) * len(POLICIES):
        raise ValueError("incomplete VM results")
    for row in rows:
        if any(value != audited[row["case"]][key] for key, value in row.items() if key != "policy"):
            raise ValueError(f"different VM result {row}")


def verify():
    sp.run(["cargo", "build", "--release", "--locked", "--lib", "--bin", "actionc", "--bin", "actionc-emit"],
           env=cli.ENV, check=True)
    allocation_probe(cli.release("default"))
    with (WORK / "work.csv").open(newline="") as stream:
        requests = {(r["case"], r["policy"]): int(r["allocations"]) for r in csv.DictReader(stream)}
    rows = []
    for case in CASES:
        cli.run(case, "default", warm=True)
        if artifacts("default", case) != artifacts("local", case):
            raise ValueError(f"{case}: default does not reproduce the experiment")
        info, _, counts = profile(case, "default")
        ref, _, reference = profile(case, "local")
        if any(info[k] != ref[k] for k in ("decisions", "replays", "pointer")) or counts != reference:
            raise ValueError(f"{case}: different default work or decisions")
        # Request counts can vary slightly even across identical invocations.
        samples = [cli.run(case, "default", probe="alloc") for _ in range(3)]
        if max(samples) >= requests[case, "solver"]:
            raise ValueError(f"{case}: default lost the allocation saving {samples}")
        for run, count in enumerate(samples):
            rows.append(dict(case=case, run=run, allocations=count, local=requests[case, "local"]))
        print("verified default", case, samples, flush=True)
    cli.save("default.csv", rows)


def queries():
    """Use the test harness to count solver constructions outside timed builds."""
    WORK.mkdir(parents=True, exist_ok=True)
    with (HERE.parent / "6502-standalone-time-reaudit/queries.csv").open(newline="") as stream:
        audited = {r["case"]: r for r in csv.DictReader(stream) if r["stage"] == r["routine"] == "all"}
    images = baseline("work.csv")
    rows = []
    fields = "case policy xex queries hits misses solves".split()
    for policy in ("solver", "compare", "local"):
        env = dict(cli.ENV, RUST_MIN_STACK="33554432", ACTIONC_REACHING_STUDY=policy)
        output = sp.check_output(["cargo", "test", "--locked", "--lib", "standalone_reaching_workloads",
                                  "--", "--ignored", "--nocapture"], env=env, text=True)
        data = [r for r in csv.DictReader(output.splitlines(), fieldnames=fields) if r["case"] in CASES]
        if sorted(r["case"] for r in data) != sorted(CASES):
            raise ValueError(f"{policy}: incomplete captures")
        for row in data:
            ref = audited[row["case"]]
            total = int(ref["queries"])
            solves = int(ref["solves"])
            if policy == "local":
                solves -= int(ref["only_local"])
            hits = 0 if policy == "solver" else int(ref["local_answers"])
            actual = tuple(int(row[k]) for k in ("queries", "hits", "misses", "solves"))
            if row["policy"] != policy or actual != (total, hits, total - hits, solves):
                raise ValueError(f"unexpected counts {row}")
            if row["xex"] != images[row["case"]]["xex"]:
                raise ValueError(f"unexpected image length {row}")
            if policy == "solver":
                row["hits"] = row["misses"] = ""  # No local lookup in the control.
            rows.append(row)
            print(row, flush=True)
    cli.save("queries.csv", rows)


if __name__ == "__main__":
    phases = dict(build=builds, queries=queries, timed=timed, report=report, audit=audit,
                  vm=vm, verify=verify)
    for phase in sys.argv[1:] or ["build", "queries", "timed", "audit", "vm", "verify"]:
        phases[phase]()
