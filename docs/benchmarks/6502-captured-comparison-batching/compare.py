"""Standalone captured comparison experiment. Run from the repository root."""
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import sha256
import json
from pathlib import Path
from statistics import median
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-zero-page-allocation"))
import study as zp

# Use the original release harness, allocator, VM loader and application inputs.
WORK = zp.WORK = Path("build/capbatch").resolve()
POLICIES = zp.POLICIES = ("ordered", "batch")
CASES = (*zp.CASES, "mixed")
application_args = zp.args


def args(case):
    if case == "mixed":
        return ["--mode", "mir6502", "--runtime", "standalone", "--origin", "0x3000",
                "-O2", "fixtures/runtime/captured_comparison_batch.act"]
    return application_args(case)


zp.args = args


def build(policy):
    target = zp.release(policy)
    target.parent.mkdir(parents=True, exist_ok=True)
    env = dict(zp.ENV, ACTIONC_CAPTURE_BATCH="1" if policy == "batch" else "0")
    with (WORK / policy / "build.log").open("w") as log:
        sp.run(["cargo", "build", "--release", "--locked", "--jobs", "5", "--lib",
                "--bin", "actionc", "--bin", "actionc-emit", "--target-dir", target.parent],
               env=env, check=True, stdout=log, stderr=sp.STDOUT)
    sp.run(["rustc", "--edition=2024", "-O", HERE.parent / "6502-compiler-performance/alloc.rs",
            "-L", f"dependency={target}/deps", "--extern", f"actionc={target}/libactionc.rlib",
            "-o", target / "alloc"], env=env, check=True)
    print("built", policy, flush=True)


def builds():
    WORK.mkdir(parents=True, exist_ok=True)
    (WORK / "revision").write_bytes(sp.check_output(["git", "rev-parse", "HEAD"]))
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(build, POLICIES))


def artifacts(policy, case):
    path = zp.folder(policy, case)
    return (path / "xex").read_bytes(), (path / "diagnostics").read_bytes()


def timed():
    rows = []
    with (HERE.parent / "6502-standalone-time-audit/summary.csv").open(newline="") as stream:
        hashes = {r["case"]: r["sha256"] for r in csv.DictReader(stream)}
    for case in CASES:
        for policy in POLICIES:
            zp.run(case, policy, warm=True)
        reference = artifacts("ordered", case)
        if artifacts("batch", case) != reference:
            raise ValueError(f"{case}: different bytes or diagnostics")
        if case in hashes and sha256(reference[0]).hexdigest() != hashes[case]:
            raise ValueError(f"{case}: different from audited XEX")
        for pair in range(6):
            order = POLICIES[::-1] if pair % 2 else POLICIES
            for label in (*order, "repeat"):
                result = zp.run(case, "ordered" if label == "repeat" else label)
                rows.append(dict(case=case, pair=pair, first=order[0], label=label, **result))
            zp.save("samples.csv", rows)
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
                rows.append(dict(case=case, first=first, metric=metric, ordered=median(old),
                                 batch=median(new), repeat=median(repeated), saved=median(delta),
                                 noise=median(noise), max_noise=max(noise), wins=sum(v > 0 for v in delta)))
    zp.save("timing.csv", rows)


def trace(case, policy):
    with tempfile.TemporaryDirectory(dir=WORK) as tmp:
        path = Path(tmp) / "trace"
        command = [zp.release(policy) / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *args(case)[2:], "--trace-mir6502", path, "--trace-routine", "r0",
                   "--trace-max-bytes", str(512 << 20), "--emit-load"]
        result = sp.run(command, env=zp.ENV, check=True, capture_output=True)
        manifest = json.loads((path / "manifest.json").read_text())
        if manifest["status"] != "complete" or result.stdout != artifacts(policy, case)[0]:
            raise ValueError(f"{policy} {case}: incomplete trace or different XEX")
        with (path / "events.jsonl").open() as stream:
            choices = [e["data"] for e in map(json.loads, stream) if e["kind"] == "procedure-capture"]
    fields = ("capture_batch_attempts capture_batch_wins capture_batch_fallbacks capture_batch_patch "
              "procedure_tail_replays procedure_body_changes regional_relinks procedure_binding_replays "
              "zp_decisions zp_verified_images zp_fallbacks late_materialization_entries late_cleanup_entries "
              "plan_layout_solves byte_encodings").split()
    return choices, {key: manifest["work"].get(key, 0) for key in fields}


def audit():
    rows, events = [], []
    for case in CASES:
        for policy in POLICIES:
            image, _ = artifacts(policy, case)
            counts = zp.run(case, policy, probe="alloc")
            choices, work = trace(case, policy)
            if policy == "ordered":
                baseline = choices
            elif choices != baseline:
                raise ValueError(f"{case}: different comparison decisions")
            rows.append(dict(case=case, policy=policy, xex=len(image), sha256=sha256(image).hexdigest(),
                             allocations=counts, **work))
            events.extend(dict(case=case, policy=policy, **decision) for decision in choices)
            print(case, policy, counts, work["procedure_tail_replays"], choices, flush=True)
    zp.save("work.csv", rows)
    zp.save("decisions.csv", events)


def vm():
    zp.vm()
    with (WORK / "vm.csv").open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    for case in zp.CASES:
        keys = ("panels", "swap", "copy") if case == "tn-standalone" else ("play", "draw")
        values = [tuple(row[k] for k in keys) for row in rows if row["case"] == case]
        if len(values) != 2 or not all(values[0]) or values[0] != values[1]:
            raise ValueError(f"{case}: unexpected guest cycles {values}")


def verify():
    sp.run(["cargo", "build", "--release", "--locked", "--bin", "actionc", "--bin", "actionc-emit"],
           env=zp.ENV, check=True)
    for case in CASES:
        zp.run(case, "default", warm=True)
        if artifacts("default", case) != artifacts("batch", case) or trace(case, "default") != trace(case, "batch"):
            raise ValueError(f"{case}: default does not reproduce the experiment")
        print("verified default", case, flush=True)


if __name__ == "__main__":
    for phase in sys.argv[1:] or ["build", "timed", "audit", "vm"]:
        {"build": builds, "timed": timed, "audit": audit, "report": report, "vm": vm, "verify": verify}[phase]()
