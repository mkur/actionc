"""Measure standalone MIR6502 verification at each committed handoff on macOS."""
import csv
from hashlib import sha256
import json
from pathlib import Path
from statistics import median
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
PREVIOUS = HERE.parent / "6502-local-reaching-definitions"
sys.path.insert(0, str(PREVIOUS))
from compare import allocation_probe, artifacts, cli, profile

WORK = cli.WORK = Path("build/verification").resolve()
STEPS = {"control": "656eaa12", "cleanup": "2f704a82", "final": "9093d9c0", "binding": "59ae2deb"}
CASES = cli.CASES
cli.POLICIES = ("control", "binding")


def previous(filename):
    with (PREVIOUS / filename).open(newline="") as stream:
        return {r["case"]: r for r in csv.DictReader(stream) if r["policy"] == "local"}


def export(revision, dest):
    with tempfile.TemporaryFile() as tar:
        sp.run(["git", "archive", revision], stdout=tar, check=True)
        tar.seek(0)
        sp.run(["tar", "-xf", "-", "-C", dest], stdin=tar, check=True)


def build():
    for step, revision in STEPS.items():
        dest = cli.release(step)
        dest.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=dest.parent.parent) as tree:
            export(revision, tree)
            sp.run(["cargo", "build", "--locked", "--release", "--lib", "--bin", "actionc",
                    "--bin", "actionc-emit", "--target-dir", dest.parent], env=cli.ENV,
                   cwd=tree, check=True)
        allocation_probe(dest)


def count():
    # The first commit adds the test counter without changing release code.
    for step, rev in STEPS.items():
        revision = "2ecf8f22" if step == "control" else rev
        with tempfile.TemporaryDirectory(dir=WORK) as tree:
            export(revision, tree)
            result = sp.check_output(["cargo", "test", "--locked", "--lib", "--no-run",
                                      "--message-format=json", "--target-dir", WORK / step / "target"],
                                     env=cli.ENV, cwd=tree)
            test, = [r["executable"] for r in map(json.loads, result.splitlines())
                     if r.get("executable") and r["profile"]["test"]]
            with (WORK / f"{step}-counts.log").open("w") as log:
                sp.run([test, "standalone_count_verification_handoffs", "--ignored", "--nocapture"],
                       env=dict(cli.ENV, RUST_MIN_STACK="33554432"), check=True, stdout=log)
    counts()


def counts():
    rows = []
    images = previous("work.csv")
    for number, (step, rev) in enumerate(STEPS.items()):
        with (WORK / f"{step}-counts.log").open() as stream:
            observed = [row for row in csv.reader(stream) if row and row[0] in CASES]
        if [row[0] for row in observed] != list(CASES):
            raise ValueError(f"{step}: missing workload")
        for (case, size, calls), original in zip(observed, (15, 16)):
            if int(calls) != original - number or size != images[case]["xex"]:
                raise ValueError(f"{step} {case}: {calls} verifications, {size} bytes")
            rows.append(dict(case=case, step=step, revision=rev, verifications=calls, xex=size))
    cli.save("counts.csv", rows)


def timed():
    rows = []
    baseline = previous("work.csv")
    for case in CASES:
        for step in STEPS:
            cli.run(case, step, warm=True)
        reference = artifacts("control", case)
        if sha256(reference[0]).hexdigest() != baseline[case]["sha256"]:
            raise ValueError(f"{case}: different control XEX")
        if any(artifacts(step, case) != reference for step in STEPS):
            raise ValueError(f"{case}: different bytes or diagnostics")
        for pair in range(6):
            order = list(STEPS)
            if pair % 2:
                order.reverse()
            for step in [*order, "repeat"]:
                result = cli.run(case, "control" if step == "repeat" else step)
                rows.append(dict(case=case, pair=pair, first=order[0], step=step, **result))
            cli.save("samples.csv", rows)
            print(case, pair, order[0], [r["wall_us"] for r in rows[-5:]], flush=True)
    report()


def report():
    with (WORK / "samples.csv").open(newline="") as stream:
        samples = list(csv.DictReader(stream))
    rows = []
    for case in CASES:
        for first in ("control", "binding", "both"):
            data = [r for r in samples if r["case"] == case and first in ("both", r["first"])]
            for metric in ("wall_us", "cpu_us"):
                values = {step: [int(r[metric]) for r in data if r["step"] == step]
                          for step in (*STEPS, "repeat")}
                if any(len(v) != (6 if first == "both" else 3) for v in values.values()):
                    raise ValueError("incomplete timing series")

                def differences(a, b):
                    return [x - y for x, y in zip(values[a], values[b])]

                total = differences("control", "binding")
                noise = [abs(v) for v in differences("control", "repeat")]
                rows.append(dict(case=case, first=first, metric=metric,
                                 **{step: median(v) for step, v in values.items()},
                                 enter=median(differences("control", "cleanup")),
                                 leave=median(differences("cleanup", "final")),
                                 bind=median(differences("final", "binding")),
                                 saved=median(total), noise=median(noise), max_noise=max(noise),
                                 wins=sum(v > 0 for v in total)))
    cli.save("timing.csv", rows)


def audit():
    rows = []
    baseline = previous("work.csv")
    for case in CASES:
        ref = baseline[case]
        # These captures each avoid one source-home solve per removed check.
        # The four counters include that solve's fixed-point work.
        rounds, visits = {"tn-standalone": (7, 219), "robot-full": (6, 212)}[case]
        delta = dict(callee_analysis_requests=1, callee_analysis_builds=1,
                     callee_analysis_rounds=rounds, callee_analysis_visits=visits)
        previous_work = None
        for step in STEPS:
            info, _, work = profile(case, step)
            if previous_work is not None:
                expected = previous_work.copy()
                for key, change in delta.items():
                    expected[key] -= change
                if work != expected:
                    changed = [k for k in work.keys() | expected.keys() if work.get(k) != expected.get(k)]
                    raise ValueError(f"{case} {step}: unexpected trace work {changed}")
            previous_work = work
            for key, value in ref.items():
                if key not in ("policy", "allocations") and str(info.get(key, work.get(key, 0))) != value:
                    raise ValueError(f"{case} {step}: different {key}")
            allocations = cli.run(case, step, probe="alloc")
            rows.append(dict(**info, allocations=allocations, **{k: work[k] for k in delta}))
            print(case, step, allocations, flush=True)
    cli.save("work.csv", rows)


def vm():
    cli.vm()
    baseline = previous("vm.csv")
    with (WORK / "vm.csv").open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    if len(rows) != len(CASES) * len(cli.POLICIES):
        raise ValueError("incomplete VM results")
    for row in rows:
        if any(v != baseline[row["case"]][k] for k, v in row.items() if k != "policy"):
            raise ValueError(f"different VM result {row}")


def verify():
    sp.run(["cargo", "build", "--release", "--locked", "--bin", "actionc", "--bin", "actionc-emit"],
           env=cli.ENV, check=True)
    for case in CASES:
        cli.run(case, "default", warm=True)
        if artifacts("default", case) != artifacts("binding", case):
            raise ValueError(f"{case}: different default output or diagnostics")
        current, _, counts = profile(case, "default")
        original, _, reference = profile(case, "binding")
        if current["decisions"] != original["decisions"] or counts != reference:
            raise ValueError(f"{case}: different default decisions or trace work")
        print("verified default", case, flush=True)


if __name__ == "__main__":
    WORK.mkdir(parents=True, exist_ok=True)
    phases = dict(build=build, count=count, counts=counts, timed=timed, report=report,
                  audit=audit, vm=vm, verify=verify)
    for phase in sys.argv[1:] or ["build", "count", "timed", "audit", "vm", "verify"]:
        phases[phase]()
