"""Qualify standalone late pointer validation from the repository root."""
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import sha256
from statistics import median
import subprocess as sp
import sys

from measure import HERE, WORK, cli, profile

CASES = cli.CASES
POLICIES = cli.POLICIES = ("immediate", "defer")
BUILDS = (*POLICIES, "retry")


def build(policy):
    target = cli.release(policy)
    target.parent.mkdir(parents=True, exist_ok=True)
    env = dict(cli.ENV, ACTIONC_LATE_POINTER=policy)
    with (WORK / policy / "build.log").open("w") as log:
        sp.run(["cargo", "build", "--release", "--locked", "--jobs", "4", "--lib",
                "--bin", "actionc", "--bin", "actionc-emit", "--target-dir", target.parent],
               env=env, check=True, stdout=log, stderr=sp.STDOUT)
    sp.run(["rustc", "--edition=2024", "-O", HERE.parent / "6502-compiler-performance/alloc.rs",
            "-L", f"dependency={target}/deps", "--extern", f"actionc={target}/libactionc.rlib",
            "-o", target / "alloc"], env=env, check=True)
    print("built", policy, flush=True)


def builds():
    WORK.mkdir(parents=True, exist_ok=True)
    (WORK / "revision").write_bytes(sp.check_output(["git", "rev-parse", "HEAD"]))
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(build, BUILDS))


def artifacts(policy, case):
    path = cli.folder(policy, case)
    return (path / "xex").read_bytes(), (path / "diagnostics").read_bytes()


def timed():
    rows = []
    with (HERE / "baseline.csv").open(newline="") as stream:
        hashes = {r["case"]: r["sha256"] for r in csv.DictReader(stream)}
    for case in CASES:
        for policy in BUILDS:
            cli.run(case, policy, warm=True)
        reference = artifacts("immediate", case)
        if any(artifacts(p, case) != reference for p in BUILDS):
            raise ValueError(f"{case}: different bytes or diagnostics")
        if sha256(reference[0]).hexdigest() != hashes[case]:
            raise ValueError(f"{case}: different from audited XEX")
        for pair in range(6):
            order = POLICIES[::-1] if pair % 2 else POLICIES
            for label in (*order, "repeat", "retry"):
                result = cli.run(case, "immediate" if label == "repeat" else label)
                rows.append(dict(case=case, pair=pair, first=order[0], label=label, **result))
            cli.save("samples.csv", rows)
            print(case, pair, order[0], [r["wall_us"] for r in rows[-4:]], flush=True)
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
                old, new, repeated, retry = map(values, (*POLICIES, "repeat", "retry"))
                if not all(len(v) == (6 if first == "both" else 3) for v in (old, new, repeated, retry)):
                    raise ValueError("incomplete sample series")
                delta = [x - y for x, y in zip(old, new)]
                noise = [abs(x - y) for x, y in zip(old, repeated)]
                rows.append(dict(case=case, first=first, metric=metric, immediate=median(old),
                                 defer=median(new), repeat=median(repeated), saved=median(delta),
                                 retry=median(retry), penalty=median([x - y for x, y in zip(retry, old)]),
                                 noise=median(noise), max_noise=max(noise), wins=sum(v > 0 for v in delta)))
    cli.save("timing.csv", rows)


def audit():
    rows, checks = [], []
    with (HERE / "baseline.csv").open(newline="") as stream:
        baseline = {r["case"]: r for r in csv.DictReader(stream)}
    keys = ("zp_decisions zp_verified_images zp_fallbacks late_materialization_entries late_cleanup_entries "
            "plan_layout_solves byte_encodings regional_relinks pointer_deferred_checks pointer_cleanup_checks "
            "pointer_retained_checks pointer_group_retries").split()
    for case in CASES:
        for policy in BUILDS:
            info, events, counts = profile(case, policy)
            ref = baseline[case]
            if any(info[k] != ref[k] for k in ("sha256", "decisions")):
                raise ValueError(f"{policy} {case}: different output or decisions")
            work = {k: counts.get(k, 0) for k in keys}
            if policy == "retry":
                if work["pointer_group_retries"] != 1:
                    raise ValueError(f"{case}: forced retry did not take place")
            else:
                target = (int(ref["pointer"]), int(ref["replays"])) if policy == "immediate" else (
                    1, int(ref["replays"]) - int(ref["pointer"]) + 1)
                if (info["pointer"], info["replays"]) != target:
                    raise ValueError(f"{case}: missed replay target")
                if work["pointer_group_retries"] or work["zp_fallbacks"] or any(
                        work[k] != 1 for k in ("zp_decisions", "zp_verified_images", "late_materialization_entries",
                                              "late_cleanup_entries", "plan_layout_solves", "byte_encodings")):
                    raise ValueError(f"{case}: unexpected work {work}")
            if policy == "immediate":
                control = events
            else:
                # The forced retry pays for the provisional work as well.
                expected = [dict(e, policy=policy) for e in control]
                if policy == "defer":
                    for e in expected:
                        if e["earlier"] == "PointerRetention" and e["edit"] != "Cleanup":
                            e["check"] = "deferred"
                if expected != [e for e in events if e["outcome"] != "discarded"]:
                    raise ValueError(f"{case}: different preservation checks")
            allocations = cli.run(case, policy, probe="alloc")
            rows.append(dict(**info, allocations=allocations, **work))
            checks.extend(events)
            print(case, policy, info["pointer"], info["replays"], work, flush=True)
            cli.save("work.csv", rows)
            cli.save("checks.csv", checks)


def vm():
    cli.vm()
    with (WORK / "vm.csv").open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    for case in cli.CASES:
        keys = ("panels", "swap", "copy") if case == "tn-standalone" else ("play", "draw")
        values = [tuple(row[k] for k in keys) for row in rows if row["case"] == case]
        if len(values) != 2 or not all(values[0]) or values[0] != values[1]:
            raise ValueError(f"{case}: unexpected guest cycles {values}")


def verify(expected):
    sp.run(["cargo", "build", "--release", "--locked", "--bin", "actionc", "--bin", "actionc-emit"],
           env=cli.ENV, check=True)
    for case in CASES:
        cli.run(case, "default", warm=True)
        if artifacts("default", case) != artifacts(expected, case):
            raise ValueError(f"{case}: default does not reproduce the experiment")
        info, _, counts = profile(case, "default")
        ref, _, reference = profile(case, expected)
        if any(info[k] != ref[k] for k in ("decisions", "replays", "pointer")) or counts != reference:
            raise ValueError(f"{case}: different default work or decisions")
        print("verified default", case, flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["verify"]:
        verify(sys.argv[2] if len(sys.argv) > 2 else "defer")
    else:
        for phase in sys.argv[1:] or ["build", "timed", "audit", "vm"]:
            {"build": builds, "timed": timed, "audit": audit, "report": report, "vm": vm}[phase]()
