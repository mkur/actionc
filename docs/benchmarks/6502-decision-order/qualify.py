"""Run from the root of the repository on macOS, with full game assets prepared."""
import csv
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import resource
import subprocess as sp
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-zero-page-allocation"))
from study import ENV, args

ROOT = Path(os.environ.get("ORDER_WORK", "build/order")).resolve()
BUILDS = {"base": "755e5e0c", "order": "956e755e"}
CASES = {
    "tn-standalone": ("tn_dispatch", ["directory_panels_and_copy"]),
    "robot-full": ("mr_robot", ["full_frame", "ladder_paths"]),
    "robot-standalone": ("mr_robot", ["practice_frames"]),
}


def save(name, rows):
    with (HERE / (name + ".csv")).open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def build(versions=BUILDS):
    tests = Path("tools/vm-runtime-tests").resolve()
    cargo = sp.check_output(["cargo", "build", "--locked", "--manifest-path", tests / "Cargo.toml",
                             "--message-format=json", "-p", "actionc-vm"], env=ENV)
    vm, = [Path(f) for record in map(json.loads, cargo.splitlines())
           if record.get("target", {}).get("name") == "actionc_vm"
           for f in record.get("filenames", []) if f.endswith(".rlib")]
    for name, revision in versions.items():
        dest = ROOT / name
        dest.mkdir(parents=True, exist_ok=True)
        env = dict(ENV, CARGO_MANIFEST_DIR=str(tests))
        if name != "base":
            env["ACTIONC_MIR6502_SELECTION"] = "order"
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
            link = dest / file
            if link.exists() and not link.is_symlink():
                raise FileExistsError(link)
            link.unlink(missing_ok=True)
            link.symlink_to(dest / "target/release" / file)
        for suite in ("mr_robot", "tn_dispatch"):
            sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                    "-L", f"dependency={vm.parent}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
                    "--extern", f"actionc_vm={vm}", "--test", tests / "tests" / (suite + ".rs"),
                    "-o", dest / suite], check=True, env=env)


def options(case, mode):
    a = args(case)
    a[6] = "-" + mode
    if case == "robot-standalone":
        a = a[:7] + ["--module-path", "samples/mr-robot/practice", a[-1]]
    return a


def launch(name, case, mode, first=False, binary="actionc"):
    out = ROOT / name / mode / case
    out.mkdir(parents=True, exist_ok=True)
    file = out / "trial.xex"
    file.unlink(missing_ok=True)
    cmd = [ROOT / name / binary, *options(case, mode), "-o", file]

    def cpu():
        usage = resource.getrusage(resource.RUSAGE_CHILDREN)
        return usage.ru_stime + usage.ru_utime

    start = cpu()
    then = time.perf_counter_ns()
    run = sp.run(cmd, env=ENV, check=True, capture_output=True)
    wall = (time.perf_counter_ns() - then) // 1000
    elapsed = round((cpu() - start) * 1e6)
    if first:
        (out / "xex").write_bytes(file.read_bytes())
        (out / "diagnostics").write_bytes(run.stderr)
    assert file.read_bytes() == (out / "xex").read_bytes()
    assert run.stderr == (out / "diagnostics").read_bytes()
    return dict(wall_us=wall, cpu_us=elapsed), run.stdout


def images():
    rows = []
    for mode in ("O2", "O3", "Os"):
        for case in CASES:
            for name in BUILDS:
                launch(name, case, mode, first=True)
                out = ROOT / name / mode / case
                image = (out / "xex").read_bytes()
                if mode != "O2":
                    assert image == (ROOT / "base" / mode / case / "xex").read_bytes()
                assert (out / "diagnostics").read_bytes() == (ROOT / "base" / mode / case / "diagnostics").read_bytes()
                # These standalone XEX files have one code/data segment and a RUNAD vector.
                start = int.from_bytes(image[2:4], "little")
                end = int.from_bytes(image[4:6], "little")
                assert start == (0x2c00 if case == "tn-standalone" else 0x3000)
                assert end < 0x9800
                rows.append(dict(case=case, mode=mode, build=name, bytes=len(image),
                                 end=hex(end), sha256=sha256(image).hexdigest()))
                print(case, mode, name, len(image), flush=True)
    save("images", rows)


def intermediate():
    if not (ROOT / "structural/actionc").exists():
        build({"structural": "1bb03f31"})
    for case in CASES:
        launch("structural", case, "O2", first=True)
    replay(("O2",), ["structural"], "structural")


def replay(modes=("O2", "O3", "Os"), versions=BUILDS, table="vm"):
    rows = []
    for mode in modes:
        for case, (suite, tests) in CASES.items():
            for name in versions:
                dest = ROOT / name
                out = dest / mode / case
                env = dict(ENV, ACTIONC_SELECTION_IMAGE=str(out), ACTIONC_TN_HOME_CYCLES="1")
                passed = True
                log = ""
                for test in tests:
                    run = sp.run([dest / suite, "--ignored", "--exact", "standalone_selected_" + test,
                                  "--nocapture"], env=env, stdout=sp.PIPE, stderr=sp.STDOUT)
                    text = run.stdout.decode()
                    passed &= run.returncode == 0 and "test result: ok. 1 passed" in text
                    log += text
                (out / "vm.log").write_text(log)

                def cycles(pattern):
                    return "/".join(re.findall(pattern, log))

                row = dict(case=case, mode=mode, build=name, passed=passed,
                           panels=cycles(r"InitPanels 64 files (\d+) cycles"), swap=cycles(r"SwapWin (\d+)"),
                           copy=cycles(r"Copy (\d+)"), play=cycles(r"play=(\d+)"), draw=cycles(r"draw=(\d+)"),
                           peak=cycles(r"peak=(\d+)"), ladder=cycles(r"tile=\d+ cycles=(\d+)"))
                print(row, flush=True)
                if name == "structural":
                    image = (out / "xex").read_bytes()
                    row.update(xex=len(image), sha256=sha256(image).hexdigest())
                elif name == "base":
                    reference = cycles(r"state=(.*)")
                else:
                    assert reference == cycles(r"state=(.*)"), "changed game state"
                rows.append(row)
    save(table, rows)
    if not all(row["passed"] for row in rows):
        raise ValueError("VM qualification failed, inspect the saved logs")


def footprint(events):
    # A proposal records the entire subtree. Compare owners by ID. Adding
    # their byte counts would count shared and inherited lanes many times.
    return {e["data"]["routine_id"] for e in events if e["kind"] == "cross-call-planned-subtree"}


def work():
    fields = ("materializations form_selection_passes zp_program_scans zp_decisions "
              "zp_verified_images zp_fallbacks ordered_assignments ordered_bound_routines "
              "ordered_unused_spill_lanes selection_batches procedure_tail_replays "
              "procedure_binding_replays procedure_binding_invalidations regional_core_measurements "
              "regional_expansions planned_inline_groups planned_inline_sites planned_structural_routines "
              "planned_ordinary_aggregates planned_ordinary_products regional_relinks "
              "late_materialization_entries late_cleanup_entries final_image_entries "
              "late_cleanup_preservation_replays callee_analysis_visits pointer_group_retries "
              "plan_form_passes plan_layout_solves byte_encodings").split()
    rows = []
    for case in CASES:
        for name in BUILDS:
            dest = ROOT / name
            out = dest / "O2" / case
            with tempfile.TemporaryDirectory(dir=out) as tmp:
                trace = Path(tmp) / "trace"
                cmd = [dest / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                       *options(case, "O2")[2:], "--trace-mir6502", trace, "--trace-routine", "r0",
                       "--trace-max-bytes", str(512 << 20), "--emit-load"]
                result = sp.run(cmd, env=ENV, check=True, capture_output=True)
                assert result.stdout == (out / "xex").read_bytes()
                manifest = json.loads((trace / "manifest.json").read_text())
                assert manifest["status"] == "complete"
                counts = manifest["work"]
                events = list(map(json.loads, (trace / "events.jsonl").read_text().splitlines()))
            row = {key: counts.get(key, 0) for key in fields}
            owners = footprint(events)
            if name == "base":
                original = owners
            row.update(proposed_routines=len(owners), lost=len(original - owners), new=len(owners - original))
            row["unbounded_writes"] = sum(e["kind"] == "cross-call-dependency" and
                                          e["data"].get("reason") == "unbounded normal-return effects"
                                          for e in events)
            row["extra_register"] = sum(e["kind"] == "cross-call-candidate" and
                                        e["data"].get("reason") == "extra-entry-register" for e in events)
            row["fallback_reasons"] = "/".join(e["data"]["reason"] for e in events if e["kind"] == "zp-fallback")
            rows.append(dict(case=case, build=name, **row))
            if name == "order":
                for field in ("materializations", "ordered_assignments", "form_selection_passes",
                              "zp_program_scans", "zp_decisions", "zp_verified_images", "plan_layout_solves",
                              "late_materialization_entries", "byte_encodings"):
                    assert row[field] == 1, (case, field, row[field])
                for field in ("procedure_binding_replays", "procedure_tail_replays", "regional_core_measurements",
                              "regional_expansions", "selection_batches", "zp_fallbacks"):
                    assert row[field] == 0, (case, field, row[field])
    save("work", rows)


def allocations():
    rows = []
    for name in BUILDS:
        dest = ROOT / name
        sp.run(["rustc", "--edition=2024", "-O", HERE.parent / "6502-compiler-performance/alloc.rs",
                "-L", f"dependency={dest}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
                "-o", dest / "alloc"], env=ENV, check=True)
        for case in CASES:
            out = dest / "O2" / case
            _, raw = launch(name, case, "O2", binary="alloc")
            counts = json.loads(raw)
            cmd = ["/usr/bin/time", "-l", dest / "actionc", *options(case, "O2"), "-o", out / "rss.xex"]
            result = sp.run(cmd, check=True, capture_output=True, env=ENV)
            assert (out / "rss.xex").read_bytes() == (out / "xex").read_bytes()
            rss = re.search(r"(\d+)\s+maximum resident set size", result.stderr.decode())[1]
            rows.append(dict(case=case, build=name, requests=counts["requests"], bytes=counts["bytes"],
                             resizes=counts["resizes"], peak_live=counts["peak"], peak_rss=rss))
    save("allocations", rows)


def timed():
    rows = []
    for case in CASES:
        for name in BUILDS:
            launch(name, case, "O2")
        for pair in range(6):
            row = dict(case=case, pair=pair + 1, first="base" if pair % 2 == 0 else "order")
            for name in list(BUILDS)[::1 if pair % 2 == 0 else -1]:
                times, _ = launch(name, case, "O2")
                row.update({name + "_" + key: value for key, value in times.items()})
            row["saved_us"] = row["base_wall_us"] - row["order_wall_us"]
            print(row, flush=True)
            rows.append(row)
    save("pairs", rows)


if __name__ == "__main__":
    for task in sys.argv[1:]:
        {"build": build, "intermediate": intermediate, "images": images, "replay": replay, "work": work,
         "allocations": allocations, "timed": timed}[task]()
