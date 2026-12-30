"""Standalone CLI qualification. Run from the repository root on macOS."""
import csv
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import resource
from statistics import median
import subprocess as sp
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
WORK = Path("build/zp/bench").resolve()
POLICIES = ("plan", "estimated", "pool")
CASES = ("tn-standalone", "robot-full")
# Shared by the standalone timing, allocation and trace drivers. Some macOS
# launchers disable the nano allocator, which skews the system baseline.
ENV = {k: v for k, v in os.environ.items()
       if not k.startswith("ACTIONC_") and k != "MallocNanoZone"}


def release(policy):
    if policy == "default":
        return Path("target/release").resolve()
    return WORK / policy / "target/release"


def build(policy):
    dest = release(policy)
    dest.parent.mkdir(parents=True, exist_ok=True)
    env = dict(ENV, ACTIONC_MIR6502_SELECTION=policy)
    with (WORK / policy / "build.log").open("w") as log:
        sp.run(["cargo", "build", "--release", "--locked", "--jobs", "4", "--lib",
                "--bin", "actionc", "--bin", "actionc-emit", "--target-dir", dest.parent],
               env=env, check=True, stdout=log, stderr=sp.STDOUT)
    sp.run(["rustc", "--edition=2024", "-O", HERE.parent / "6502-compiler-performance/alloc.rs",
            "-L", f"dependency={dest}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
            "-o", dest / "alloc"], env=env, check=True)
    print("built", policy, flush=True)


def builds():
    WORK.mkdir(parents=True, exist_ok=True)
    (WORK / "revision").write_bytes(sp.check_output(["git", "rev-parse", "HEAD"]))
    with ThreadPoolExecutor(3) as executor:
        list(executor.map(build, POLICIES))


def args(case):
    tn = case == CASES[0]
    options = ["--mode", "mir6502", "--runtime", "standalone",
               "--origin", "0x2C00" if tn else "0x3000", "-O2"]
    if not tn:
        for directory in ("build/mr-robot/original", "samples/mr-robot/atari",
                          "build/mr-robot/graphics"):
            options.extend(["--module-path", directory])
    return [*options, "samples/tn/modern/TN.ACT" if tn else "samples/mr-robot/main.act"]


def folder(policy, case):
    path = WORK / policy / "O2" / case
    path.mkdir(parents=True, exist_ok=True)
    return path


def save(name, rows):
    with (WORK / name).open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def run(case, policy, probe="actionc", warm=False):
    out = folder(policy, case)
    image = out / "xex"
    temp = out / "trial.xex"
    temp.unlink(missing_ok=True)
    command = [release(policy) / probe, *args(case), "-o", temp]

    def cpu():
        usage = resource.getrusage(resource.RUSAGE_CHILDREN)
        return usage.ru_stime + usage.ru_utime

    start = cpu()
    then = time.perf_counter_ns()
    result = sp.run(command, env=ENV, check=True, stdout=sp.PIPE, stderr=sp.PIPE)
    wall_us = (time.perf_counter_ns() - then) // 1000
    cpu_us = round(1e6 * (cpu() - start))
    if warm:
        image.write_bytes(temp.read_bytes())
        (out / "diagnostics").write_bytes(result.stderr)
    if temp.read_bytes() != image.read_bytes() or result.stderr != (out / "diagnostics").read_bytes():
        raise ValueError(f"{policy} {case} changed output or diagnostics")
    if probe == "alloc":
        return json.loads(result.stdout)["requests"]
    return dict(wall_us=wall_us, cpu_us=cpu_us)


def timed():
    rows = []
    for case in CASES:
        for policy in POLICIES:
            run(case, policy, warm=True)
        for reverse in (False, True):
            for pair in range(3):
                order = ["plan", "estimated", "pool", "repeat"]
                if reverse:
                    order.reverse()
                for label in order:
                    policy = "estimated" if label == "repeat" else label
                    data = run(case, policy)
                    rows.append(dict(case=case, reverse=int(reverse), pair=pair, label=label, **data))
                    save("samples.csv", rows)
                    print(case, int(reverse), pair, label, data["wall_us"], flush=True)
    report()


def report():
    with (WORK / "samples.csv").open(newline="") as source:
        rows = list(csv.DictReader(source))
    results = []
    for case in CASES:
        for rev in ("0", "1", "both"):
            data = [r for r in rows if r["case"] == case and rev in ("both", r["reverse"])]
            for key in ("wall_us", "cpu_us"):
                def values(label):
                    return [int(r[key]) for r in data if r["label"] == label]
                p, e, b, control = map(values, ("pool", "estimated", "plan", "repeat"))
                if not all(len(v) == (6 if rev == "both" else 3) for v in (p, e, b, control)):
                    raise ValueError("incomplete paired batch")
                noise = [abs(x-y) for x, y in zip(e, control)]
                results.append(dict(case=case, reverse=rev, metric=key,
                    plan=median(b), estimated=median(e), pool=median(p), repeat=median(control),
                    delta_plan=median(x-y for x, y in zip(b, p)),
                    delta_estimated=median(x-y for x, y in zip(e, p)),
                    noise=median(noise), max_noise=max(noise)))
    save("timing.csv", results)


def work(case, policy):
    out = folder(policy, case)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        trace = Path(tmp) / "trace"
        command = [release(policy) / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *args(case)[2:], "--trace-mir6502", trace, "--trace-routine", "r0",
                   "--trace-max-bytes", str(512 << 20), "--emit-load"]
        result = sp.run(command, env=ENV, check=True, capture_output=True)
        if result.stdout != (out / "xex").read_bytes():
            raise ValueError(f"{policy} {case} changed trace image")
        manifest = json.loads((trace / "manifest.json").read_text())
        if manifest["status"] != "complete":
            raise ValueError("incomplete trace")
        counts = manifest["work"]
        with (trace / "events.jsonl").open() as events:
            reasons = [e["data"]["reason"] for e in map(json.loads, events) if e["kind"] == "zp-fallback"]
    if len(reasons) != counts.get("zp_fallbacks", 0):
        raise ValueError("unaccounted recovery")
    if policy == "pool" and not reasons and counts.get("zp_verified_images", 0) != 1:
        raise ValueError("missing selected program")
    (out / "work.json").write_text(json.dumps(counts, indent=2, sort_keys=True))
    fields = ("zp_program_scans", "zp_declaration_scans", "zp_decisions", "zp_verified_images",
              "zp_cross_call_spills", "zp_unchanged", "zp_fallbacks", "late_materialization_entries",
              "late_cleanup_entries", "final_image_entries", "materializations", "parameter_home_trials",
              "procedure_binding_trials", "procedure_binding_replays", "plan_layout_solves",
              "byte_encodings", "regional_expansions", "regional_relinks")
    return dict(reason=" / ".join(reasons), **{k: counts.get(k, 0) for k in fields})


def audit():
    rows = []
    for case in CASES:
        for policy in POLICIES:
            image = (folder(policy, case) / "xex").read_bytes()
            row = dict(case=case, policy=policy, xex=len(image), sha256=sha256(image).hexdigest(),
                       allocations=run(case, policy, "alloc"), **work(case, policy))
            print(row, flush=True)
            rows.append(row)
            save("work.csv", rows)


def vm():
    root = Path("tools/vm-runtime-tests").resolve()
    cargo = sp.check_output(["cargo", "build", "--locked", "--manifest-path", root / "Cargo.toml",
                             "--message-format=json", "-p", "actionc-vm"], env=ENV)
    library, = [Path(f) for record in map(json.loads, cargo.splitlines())
                if record.get("target", {}).get("name") == "actionc_vm"
                for f in record.get("filenames", []) if f.endswith(".rlib")]
    env = dict(ENV, CARGO_MANIFEST_DIR=str(root), ACTIONC_TN_HOME_CYCLES="1")
    rows = []
    for case in CASES:
        tn = case == CASES[0]
        suite, test = ("tn_dispatch", "directory_panels_and_copy") if tn else ("mr_robot", "full_frame")
        for policy in POLICIES:
            out = folder(policy, case)
            dest = release(policy)
            binary = dest / suite
            sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                    "-L", f"dependency={library.parent}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
                    "--extern", f"actionc_vm={library}", "--test", root / "tests" / (suite + ".rs"),
                    "-o", binary], env=env, check=True)
            result = sp.run([binary, "--ignored", "--exact", "standalone_selected_" + test, "--nocapture"],
                            env=dict(env, ACTIONC_SELECTION_IMAGE=str(out)), stdout=sp.PIPE, stderr=sp.STDOUT)
            (out / "vm.log").write_bytes(result.stdout)
            log = result.stdout.decode()
            passed = result.returncode == 0 and "test result: ok. 1 passed" in log
            def cycles(pattern):
                return "/".join(re.findall(pattern, log))
            rows.append(dict(case=case, policy=policy, passed=passed,
                             panels=cycles(r"InitPanels 64 files (\d+) cycles"),
                             swap=cycles(r"SwapWin (\d+)"), copy=cycles(r"Copy (\d+)"),
                             play=cycles(r"full play=(\d+)"), draw=cycles(r"draw=(\d+)")))
            save("vm.csv", rows)
            print(rows[-1], flush=True)
    if not all(row["passed"] for row in rows):
        raise ValueError("VM qualification failed")


def verify_default():
    """Compare the unconfigured build with the already measured Pool compiler."""
    for case in CASES:
        def artifact(policy):
            directory = folder(policy, case)
            image, listing = directory / "check.xex", directory / "check.asm"
            result = sp.run([release(policy) / "actionc", *args(case), "--listing", listing,
                             "-o", image], check=True, env=ENV, capture_output=True)
            return image.read_bytes(), listing.read_bytes(), result.stderr
        run(case, "default", warm=True)
        reference = folder("pool", case)
        actual = artifact("default")
        if actual != artifact("pool") or actual[0] != (reference / "xex").read_bytes():
            raise ValueError(f"{case} changed output, listing or diagnostics")
        counts = work(case, "default")
        if counts != work(case, "pool") or counts["zp_verified_images"] != 1 or counts["zp_fallbacks"]:
            raise ValueError(f"{case} changed work")
        print(case, len(actual[0]), sha256(actual[0]).hexdigest(), flush=True)


if __name__ == "__main__":
    for phase in sys.argv[1:] or ["build", "timed", "audit", "vm"]:
        {"build": builds, "timed": timed, "audit": audit, "vm": vm, "report": report, "verify": verify_default}[phase]()
