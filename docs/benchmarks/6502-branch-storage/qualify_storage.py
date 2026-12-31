"""Standalone storage qualification. Run from the repository root on macOS."""
import csv
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-sargs-placement"))
from measure import driver, study, ranges

driver.HERE = HERE
ROOT = Path(os.environ.get("STORAGE_WORK", "build/early-storage/qualification")).resolve()
driver.ROOT = ROOT
driver.BUILDS.update(capture="55ed70d6", candidate="646af162")
BUILDS = ("base", "control", "capture", "candidate")
SCHEDULED = BUILDS[1:]


def build():
    driver.build({"base": driver.BUILDS["base"]})
    for name in SCHEDULED:
        study.build(name)
    # The observation revision traces eligible pairs without changing placement.
    driver.BUILDS["observe"] = "dfb0dda6"
    study.build("observe")
    del driver.BUILDS["observe"]
    driver.ROOT = ROOT / "repeat"
    try:
        driver.build({"base": "2afb1ec7"})
    finally:
        driver.ROOT = ROOT


def images():
    previous = HERE.parent / "6502-sargs-placement/images.csv"
    with previous.open(newline="") as stream:
        hashes = {(r["case"], r["mode"], r["build"]): r["sha256"]
                  for r in csv.DictReader(stream)}
    rows = []
    for mode in ("O2", "O3", "Os"):
        for case in driver.CASES:
            for name in (*BUILDS, "repeat/base"):
                driver.launch(name, case, mode, first=True)
                dest = ROOT / name / mode / case
                image = (dest / "xex").read_bytes()
                assert (dest / "diagnostics").read_bytes() == (ROOT / "base" / mode / case / "diagnostics").read_bytes()
                digest = sha256(image).hexdigest()
                if mode != "O2" or name != "candidate":
                    baseline = {"capture": "candidate", "repeat/base": "base"}.get(name, name)
                    assert digest == hashes[case, mode, baseline], (case, mode, name)
                assert int.from_bytes(image[2:4], "little") == (0x2c00 if case == "tn-standalone" else 0x3000)
                end = int.from_bytes(image[4:6], "little")
                assert end < 0x9800
                rows.append(dict(case=case, mode=mode, build=name, bytes=len(image), end=hex(end), sha256=digest))
                print(case, mode, name, len(image), flush=True)
    driver.save("images", rows)


def procedures():
    rows = []
    for case in driver.CASES:
        tables = {name: ranges(name, case) for name in BUILDS}
        for label in sorted(set().union(*tables.values())):
            lengths = {name: table.get(label, 0) for name, table in tables.items()}
            if len(set(lengths.values())) > 1 or label in ("PLAY.Covered", "ROOM.Change"):
                rows.append(dict(case=case, section=label, **lengths))
    driver.save("ranges", rows)


def vm():
    driver.replay(("O2",), BUILDS)
    profiles = {}
    for name in BUILDS:
        counts = {}
        for line in (ROOT / name / "O2/robot-standalone/vm.log").read_text().splitlines():
            if line.startswith("mr-robot,"):
                _, enemies, routine, _, cycles = line.split(",")
                counts[enemies, routine] = int(cycles)
        assert ("true", "PLAY.TakeItem") in counts
        profiles[name] = counts
    rows = []
    for enemies, routine in sorted(set().union(*profiles.values())):
        costs = {name: table.get((enemies, routine), 0) for name, table in profiles.items()}
        if len(set(costs.values())) > 1 or routine in ("PLAY.Covered", "ROOM.Change"):
            rows.append(dict(enemies=4 if enemies == "true" else 0, routine=routine, **costs))
    driver.save("practice", rows)


def focused():
    # Keep both the placement assertions and independent execution oracles.
    suites = dict(inline_scalar=2, scalar_captures=4, parameter_pointer_homes=2, cross_call_homes=5)
    results = []
    for name in ("capture", "candidate"):
        dest = ROOT / name
        study.vm_tests(name, suites)
        sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                "--extern", f"actionc={dest}/libactionc.rlib", "--test",
                "tests/mir6502_loop_layout.rs", "-o", dest / "loop"], env=driver.ENV, check=True)
        for suite, count in dict(suites, loop=1).items():
            run = sp.run([dest / suite, "standalone"], env=driver.ENV,
                         stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
            (dest / (suite + ".log")).write_text(run.stdout)
            run.check_returncode()
            passed = [line.split()[1] for line in run.stdout.splitlines()
                      if line.startswith("test ") and line.endswith(" ... ok")]
            assert len(passed) == count, (name, suite, len(passed))
            results.extend(dict(build=name, test=t, status="ok") for t in sorted(passed))
    driver.save("focused", results)


def timing():
    samples = []
    for case in driver.CASES:
        for name in BUILDS:
            driver.launch(name, case, "O2")
        for reference in ("capture", "control", "base"):
            for index in range(6):
                pair = [reference, "candidate"]
                if index % 2:
                    pair.reverse()
                row = dict(case=case, reference=reference, pair=index + 1, first=pair[0])
                for name in pair:
                    sample, _ = driver.launch(name, case, "O2")
                    key = "candidate" if name == "candidate" else "reference"
                    row.update({key + "_" + k: v for k, v in sample.items()})
                samples.append(row)
                print(row, flush=True)
    driver.save("timing", samples)


def placements():
    log = ROOT / "placements.log"
    with log.open("w") as stream:
        sp.run(["cargo", "test", "--lib", "--", "--ignored",
                "standalone_callee_first_compare_placements", "--nocapture"],
               env=dict(driver.ENV, ACTIONC_STORAGE_IMAGES=str(ROOT)),
               stdout=stream, stderr=sp.STDOUT, check=True)


def trace(name, case):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "trace"
        cmd = [ROOT / name / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
               *driver.options(case, "O2")[2:], "--trace-mir6502", path, "--trace-routine", "r0",
               "--trace-max-bytes", str(512 << 20), "--emit-load"]
        result = sp.run(cmd, check=True, capture_output=True, env=driver.ENV)
        expected = "capture" if name == "observe" else name
        assert result.stdout == (ROOT / expected / "O2" / case / "xex").read_bytes()
        manifest = json.loads((path / "manifest.json").read_text())
        assert manifest["status"] == "complete"
        events = [json.loads(line) for line in (path / "events.jsonl").read_text().splitlines()]
        return manifest["work"], events


def work():
    # Match the first blocker by routine ID and operation in its own snapshot.
    # A site in a newly bound routine need not retain the old operation index.
    bodies, homes = {}, {}
    log = (ROOT / "placements.log").read_text()
    assert "test result: ok. 1 passed" in log
    for line in log.splitlines():
        if line.startswith("blocking "):
            r = json.loads(line[9:])
            site = f"Op {{ block: MirBlockId({r['block']}), op_index: {r['index']} }}"
            bodies[r["case"], r["id"], site] = r["operation"]
        elif line.startswith("storage "):
            r = json.loads(line[8:])
            row = homes.setdefault((r["case"], r["id"]), dict(case=r["case"], id=r["id"], name=r["name"]))
            assert row["name"] == r["name"]
            row[r["mode"]] = " / ".join(r["homes"])
            row[r["mode"] + "_spills"] = r["spills"]
    changes = []
    for _, row in sorted(homes.items()):
        if any(len({row[name + suffix] for name in SCHEDULED}) > 1 for suffix in ("", "_spills")):
            changes.append(row)
    driver.save("placements", changes)

    once = ("zp_program_scans zp_decisions zp_verified_images form_selection_passes "
            "plan_layout_solves byte_encodings materializations").split()
    absent = ("procedure_binding_replays procedure_tail_replays regional_core_measurements "
              "regional_expansions selection_batches zp_fallbacks").split()
    structural = ("planned_inline_groups planned_inline_sites planned_structural_routines "
                  "planned_ordinary_products planned_ordinary_aggregates").split()
    other = ("routines_lowered callee_first_bindings callee_first_visits callee_first_publications "
             "callee_analysis_visits core_callee_summary_builds zp_cross_call_spills regional_relinks "
             "callee_first_late_checks callee_first_late_rejections ordered_unused_spill_lanes").split()
    work_rows, queries = [], []
    for case in driver.CASES:
        def producers(events):
            return {(e["data"]["routine"], e["data"]["site"]) for e in events
                    if e["kind"] == "scheduled-branch-flags"}

        _, observed = trace("observe", case)
        before = producers(observed)
        for name in BUILDS:
            counters, events = trace(name, case)
            row = dict(case=case, build=name)
            row.update({k: counters.get(k, 0) for k in once + absent + structural + other})
            failures = [e["data"] for e in events if e["kind"] == "cross-call-dependency"
                        and e["data"]["reason"] == "unbounded normal-return effects"]
            row.update(unknown=len(failures), proposed=len(driver.footprint(events)),
                       producers="", eligible_queries="")
            if name in SCHEDULED:
                for key in once:
                    assert row[key] == 1, (name, case, key)
                for key in absent:
                    assert row[key] == 0, (name, case, key)
                assert row["callee_first_bindings"] == row["callee_first_visits"] == row["routines_lowered"] > 0
                choices = [row[k] for k in structural]
                if name == "control":
                    original = choices
                assert choices == original
            if name in ("capture", "candidate"):
                sites = before if name == "capture" else producers(events)
                row.update(producers=len(sites), eligible_queries=0)
                for failure in failures:
                    blocker = failure["summary_blocker"]
                    key = (blocker["routine_id"], blocker["site"])
                    eligible = key in sites
                    row["eligible_queries"] += int(eligible)
                    operation = bodies[(f"{name}/{case}", *key)]
                    queries.append(dict(case=case, build=name, caller=failure["routine"],
                                        callee=failure["callee"], blocker=blocker["routine"],
                                        site=blocker["site"], eligible=eligible, operation=operation))
            work_rows.append(row)
            print(case, name, row["unknown"], row["eligible_queries"], flush=True)
    driver.save("work", work_rows)
    driver.save("queries", queries)


if __name__ == "__main__":
    for task in sys.argv[1:]:
        {"build": build, "images": images, "procedures": procedures, "vm": vm,
         "focused": focused, "timing": timing, "work": work, "placements": placements}[task]()
