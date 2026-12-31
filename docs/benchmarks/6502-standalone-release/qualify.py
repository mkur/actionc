"""Reproduce the standalone comparison on macOS from the repository root."""
import csv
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
from concurrent.futures import ThreadPoolExecutor

HERE = Path(__file__).resolve().parent
if len(sys.argv) < 2:
    raise SystemExit(f"usage: {sys.argv[0]} WORKDIR [stages...]")
ROOT = Path(sys.argv[1]).resolve()
ENV = {k: v for k, v in os.environ.items() if not k.startswith("ACTIONC_") and k != "MallocNanoZone"}
BASE = "a33860a244b265bf7f140f3d000771ed88980b24"
BRANCH = "494b677859b73924a6451e21195d3cf4d4b4e1c5"
BUILDS = dict(main=BASE, default=BRANCH, scheduled=BRANCH)
GOALS = ("O2", "Os")
APPS = ("tn-standalone", "robot-full", "robot-standalone")
with (HERE / "cases.csv").open(newline="") as stream:
    CASES = {r["case"]: r for r in csv.DictReader(stream)}
assert len(CASES) == 32


def options(case, goal):
    row = CASES[case]
    args = ["--mode", "mir6502", "--runtime", "standalone", "--origin", row["origin"], "-" + goal]
    for path in row["module_paths"].split():
        args.extend(["--module-path", path])
    source = Path(row["source"])
    if source.parent == Path("generated"):
        source = ROOT / source.name
    return args + [str(source)]


def save(table, rows):
    with (ROOT / (table + ".csv")).open("w", newline="") as out:
        writer = csv.DictWriter(out, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def build():
    for name, revision in BUILDS.items():
        dest = ROOT / name
        dest.mkdir(exist_ok=True, parents=True)
        env = dict(ENV)
        if name == "scheduled":
            env["ACTIONC_MIR6502_SELECTION"] = "callee-first"
        with tempfile.TemporaryDirectory(dir=dest) as tmp:
            src = Path(tmp) / "src"
            sp.run(["git", "worktree", "add", "-q", "--detach", src, revision], check=True)
            try:
                sp.run(["cargo", "build", "--release", "--lib", "--locked", "--bin", "actionc",
                        "--bin", "actionc-emit", "--target-dir", dest / "target"],
                       env=env, cwd=src, check=True)
            finally:
                sp.run(["git", "worktree", "remove", src], check=True)
        for file in ("libactionc.rlib", "deps", "actionc", "actionc-emit"):
            (dest / file).symlink_to(dest / "target/release" / file)
        sp.run(["rustc", "--edition=2024", "-O", HERE.parent / "6502-compiler-performance/alloc.rs",
                "-L", f"dependency={dest}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
                "-o", dest / "alloc"], env=ENV, check=True)
        print("Built", name, revision, flush=True)


def inputs():
    # The historical generator takes its work directory from argv[1].
    sys.path.insert(0, str(HERE.parent / "6502-address-across-calls"))
    from focused import cases
    generated = {c["case"]: c["source"] for c in cases() if c["case"].endswith("-standalone")}
    for case in CASES:
        path = Path(options(case, "Os")[-1])
        assert path.is_file(), path
        if case in generated:
            assert path == Path(generated[case])
    for case in APPS:
        for folder in CASES[case]["module_paths"].split():
            assert Path(folder).is_dir(), folder


FIELDS = """materializations routines_lowered plan_layout_solves byte_encodings
            zp_fallbacks pointer_group_retries zp_verified_images zp_program_scans zp_decisions
            callee_first_visits callee_first_publications callee_analysis_visits
            procedure_binding_trials regional_relinks late_cleanup_preservation_replays
            outline_trials branch_sharing_trials loop_layout_trials pipeline_attempts
            regional_rejections inline_trials parameter_home_trials cross_call_home_trials
            plan_shortening_trials widened_byte_product_trials""".split()


def capture(job):
    name, goal, case = job
    dest = ROOT / name
    out = dest / goal / case
    out.mkdir(exist_ok=True, parents=True)
    args = options(case, goal)
    run = sp.run([dest / "actionc", *args, "-o", out / "xex"], env=ENV, capture_output=True)
    (out / "diagnostics").write_bytes(run.stderr)
    if run.returncode:
        raise ValueError(job, run.stderr[:1000])
    image = (out / "xex").read_bytes()
    trace = out / "trace"
    tracked = sp.run([dest / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                      *args[2:], "--trace-mir6502", trace, "--trace-routine", "r0",
                      "--trace-max-bytes", str(512 << 20), "--emit-load"],
                     env=ENV, capture_output=True)
    if tracked.returncode or tracked.stdout != image:
        raise ValueError(job, "trace mismatch", tracked.stderr[:1000])
    m = json.loads((trace / "manifest.json").read_text())
    assert m["status"] == "complete", job
    work = m["work"]
    row = dict(case=case, goal=goal, build=name, policy=m["selection_policy"],
               xex=len(image), sha256=sha256(image).hexdigest(),
               diagnostics=sha256(run.stderr).hexdigest(), source=m["source_identity"])
    print(*job, row["policy"], len(image), work["materializations"], work.get("zp_fallbacks", 0), flush=True)
    return row


def matrix(name):
    inputs()
    jobs = [(name, goal, case) for goal in GOALS for case in CASES]
    with ThreadPoolExecutor(3) as pool:
        rows = list(pool.map(capture, jobs))
    save(name, rows)


def compare():
    def read(name):
        with (ROOT / (name + ".csv")).open(newline="") as src:
            return {(r["case"], r["goal"]): r for r in csv.DictReader(src)}
    data = {n: read(n) for n in BUILDS}
    rows, counts = [], []
    for case in CASES:
        for goal in GOALS:
            table = {n: data[n][case, goal] for n in BUILDS}
            for name, row in table.items():
                trace = ROOT / name / goal / case / "trace"
                with (trace / "events.jsonl").open() as events:
                    config = json.loads(events.readline())["data"]
                assert config["runtime"] == "Standalone"
                assert config["origin"] == int(CASES[case]["origin"], 16)
                work = json.loads((trace / "manifest.json").read_text())["work"]
                row.update({field: work.get(field, 0) for field in FIELDS})
                row["nir"] = config["nir_identity"]
                expected = "InitialZeroPage" if goal == "O2" else "Established"
                assert row["policy"] == ("CalleeFirst" if name == "scheduled" else expected)
            assert len({r["nir"] for r in table.values()}) == 1, (case, goal)
            assert len({r["source"] for r in table.values()}) == 1, (case, goal)
            assert all(r["build"] == n for n, r in table.items())
            assert all(table["main"][key] == table["default"][key] for key in FIELDS)
            scheduled = table["scheduled"]
            assert all(scheduled[key] == 1 for key in (
                "materializations", "zp_program_scans", "zp_decisions", "zp_verified_images"))
            assert scheduled["zp_fallbacks"] == scheduled["pointer_group_retries"] == 0
            assert (scheduled["routines_lowered"] == scheduled["callee_first_visits"]
                    == scheduled["callee_first_publications"])
            sizes = {k: int(r["xex"]) for k, r in table.items()}
            rows.append(dict(case=case, goal=goal, **sizes,
                             delta=sizes["scheduled"] - sizes["main"],
                             default_same=table["default"]["sha256"] == table["main"]["sha256"],
                             scheduled_same=table["scheduled"]["sha256"] == table["main"]["sha256"],
                             diagnostics_same=len({r["diagnostics"] for r in table.values()}) == 1))
            counts.extend(table.values())
    save("images", rows)
    save("work", counts)


def vm_compiler(name, src, suites):
    tests = Path("tools/vm-runtime-tests").resolve()
    cargo = sp.check_output(["cargo", "build", "--locked", "--manifest-path", tests / "Cargo.toml",
                             "--message-format=json", "-p", "actionc-vm"], env=ENV)
    vm, = [Path(f) for record in map(json.loads, cargo.splitlines())
           if record.get("target", {}).get("name") == "actionc_vm"
           for f in record.get("filenames", []) if f.endswith(".rlib")]
    dest = ROOT / name
    for suite in suites:
        sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                "-L", f"dependency={vm.parent}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
                "--extern", f"actionc_vm={vm}", "--test", src / (suite + ".rs"),
                "-o", dest / suite], check=True, env=dict(ENV, CARGO_MANIFEST_DIR=str(tests)))


VM_CASES = {"tn-standalone": ("tn_dispatch", ["directory_panels_and_copy"]),
            "robot-full": ("mr_robot", ["full_frame", "ladder_paths"]),
            "robot-standalone": ("mr_robot", ["practice_frames"])}


def vm_run(name):
    for case, (suite, filters) in VM_CASES.items():
        for goal in GOALS:
            out = ROOT / name / goal / case
            log = ""
            for test in filters:
                run = sp.run([ROOT / name / suite, "--ignored", "--exact", "standalone_selected_" + test,
                              "--nocapture"], stdout=sp.PIPE, stderr=sp.STDOUT, text=True,
                             env=dict(ENV, ACTIONC_SELECTION_IMAGE=str(out), ACTIONC_TN_HOME_CYCLES="1"))
                log += run.stdout
                (out / "vm.log").write_text(log)
                passed = run.returncode == 0 and "test result: ok. 1 passed" in run.stdout
                print(name, goal, test, passed, flush=True)
                if not passed:
                    raise ValueError(out / "vm.log")


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_stime + usage.ru_utime


def launch(name, goal, case, probe="actionc"):
    out = ROOT / name / goal / case
    target = ROOT / "measured.xex"
    target.unlink(missing_ok=True)
    cmd = [ROOT / name / ("actionc" if probe == "rss" else probe), *options(case, goal), "-o", target]
    if probe == "rss":
        cmd = ["/usr/bin/time", "-l", *cmd]
    prior = cpu()
    start = time.perf_counter_ns()
    run = sp.run(cmd, env=ENV, check=True, capture_output=True)
    wall = (time.perf_counter_ns() - start) // 1000
    elapsed = round((cpu() - prior) * 1e6)
    assert target.read_bytes() == (out / "xex").read_bytes(), (name, goal, case, probe)
    if probe == "rss":
        return int(re.search(rb"(\d+)\s+maximum resident set size", run.stderr)[1])
    assert run.stderr == (out / "diagnostics").read_bytes(), (name, goal, case, probe)
    if probe == "alloc":
        return json.loads(run.stdout)
    return dict(wall_us=wall, cpu_us=elapsed)


def allocations():
    rows = []
    for case in APPS:
        for goal in GOALS:
            for name in BUILDS:
                counts = launch(name, goal, case, "alloc")
                rss = launch(name, goal, case, "rss")
                row = dict(case=case, goal=goal, build=name, requests=counts["requests"],
                           bytes=counts["bytes"], resizes=counts["resizes"],
                           peak_live=counts["peak"], peak_rss=rss)
                rows.append(row)
                print(row, flush=True)
                save("allocations", rows)


# Alternate main and scheduled within each round. Each build runs twice
# in each position and precedes each of the others three times.
ORDERS = ("mds", "sdm", "dms", "smd", "msd", "dsm")


def timing():
    inputs()
    builds = {n[0]: n for n in BUILDS}
    rows = []
    for case in [*APPS, *(c for c in CASES if c not in APPS)]:
        for goal in GOALS:
            for name in BUILDS:
                launch(name, goal, case)
            for i, order in enumerate(ORDERS, 1):
                for position, label in enumerate(order, 1):
                    name = builds[label]
                    rows.append(dict(case=case, goal=goal, round=i, position=position, build=name,
                                     **launch(name, goal, case)))
            print(case, goal, len(rows), flush=True)
            save("timing", rows)


def vm_metrics(name, goal, case):
    path = ROOT / name / goal / case
    log = (path / "vm.log").read_text()
    assert log.count("test result: ok. 1 passed") == len(VM_CASES[case][1])
    cycles, state = {}, {}
    if case == "tn-standalone":
        cycles["InitPanels"] = int(re.search(r"TN InitPanels 64 files (\d+) cycles", log)[1])
        state["InitPanels"] = re.search(r"TN InitPanels peak stack (\d+) bytes", log)[1]
        for op in ("SwapWin", "Copy"):
            costs = re.findall(r"TN home cycles Standalone debug=false " + op + r" (\d+)", log)
            assert len(costs) == 2
            for i, cost in enumerate(costs, 1):
                cycles[f"{op} {i}"] = int(cost)
        menus = {menu: int(cost) for menu, cost in re.findall(
            r"^TN PopUp (\w+ \d+ \[.+\]) (\d+) cycles$", log, re.M)}
        total = int(re.search(r"TN PopUp total (\d+) cycles", log)[1])
        assert len(menus) == 12 and sum(menus.values()) == total
        cycles.update(menus)
        cycles["PopUp total"] = total
    elif case == "robot-full":
        frame = re.search(r"full play=(\d+) draw=(\d+) state=(.+)", log)
        cycles.update(play=int(frame[1]), draw=int(frame[2]))
        state["play"] = frame[3]
        for label, cost, result in re.findall(r"^(PLAY\.\w+ phase=.+) cycles=(\d+) state=(.+)$", log, re.M):
            cycles[label], state[label] = int(cost), result
        assert len(cycles) == 8
    else:
        for actors, size, play, draw, peak in re.findall(
                r"actors=(\w+) xex=(\d+) play=(\d+) draw=(\d+) peak=(\d+)", log):
            assert int(size) == (path / "xex").stat().st_size
            for label, cost in zip(("play", "draw", "peak"), (play, draw, peak)):
                cycles[f"actors={actors} {label}"] = int(cost)
        assert len(cycles) == 6
    return cycles, state


def vm_report():
    rows = []
    for case in VM_CASES:
        for goal in GOALS:
            results = {name: vm_metrics(name, goal, case) for name in BUILDS}
            control, state = results["main"]
            assert all(data.keys() == control.keys() and actual == state
                       for data, actual in results.values())
            for metric, baseline in control.items():
                costs = {name: data[metric] for name, (data, _) in results.items()}
                rows.append(dict(case=case, goal=goal, metric=metric, **costs,
                                 delta=costs["scheduled"] - baseline, state=state.get(metric, "")))
    save("vm", rows)


def timing_report():
    with (ROOT / "timing.csv").open(newline="") as src:
        samples = list(csv.DictReader(src))
    values = {}
    for row in samples:
        key = (row["case"], row["goal"], row["build"], int(row["round"]))
        assert ORDERS[key[-1] - 1][int(row["position"]) - 1] == key[2][0]
        values[key] = int(row["wall_us"])
    assert len(samples) == len(values) == len(CASES) * len(GOALS) * len(BUILDS) * len(ORDERS)
    rows = []
    for case in CASES:
        for goal in GOALS:
            times = {n: [values[case, goal, n, i] for i in range(1, len(ORDERS) + 1)] for n in BUILDS}
            row = dict(case=case, goal=goal, **{n: median(t) for n, t in times.items()})
            for ref in ("main", "default"):
                gains = [a - b for a, b in zip(times[ref], times["scheduled"])]
                row.update({ref + "_saved": median(gains), ref + "_min": min(gains),
                            ref + "_max": max(gains), ref + "_wins": sum(t > 0 for t in gains)})
            rows.append(row)
    save("medians", rows)


def listings():
    # Keep assembly in the scratch directory. Check it came from the timed XEX.
    for name in BUILDS:
        for case in ("robot-full", "boing-standalone"):
            out = ROOT / name / "Os" / case
            sp.run([ROOT / name / "actionc", *options(case, "Os"), "--listing", out / "ranges.asm",
                    "-o", out / "listed.xex"], env=ENV, check=True)
            assert (out / "listed.xex").read_bytes() == (out / "xex").read_bytes()


def matrices():
    for name in BUILDS:
        matrix(name)
    compare()


def vm():
    for name in BUILDS:
        vm_compiler(name, Path("tools/vm-runtime-tests/tests"), ("mr_robot", "tn_dispatch"))
        vm_run(name)
    vm_report()


def report():
    compare()
    vm_report()
    timing_report()


if __name__ == "__main__":
    stages = {"build": build, "matrix": matrices, "vm": vm, "allocations": allocations,
              "timing": timing, "listings": listings, "report": report}
    if not sys.argv[2:] or set(sys.argv[2:]) - stages.keys():
        raise SystemExit("usage: qualify.py WORKDIR " + " ".join(stages))
    for stage in sys.argv[2:]:
        stages[stage]()
