"""Run from the root of the repository with original Mr. Robot assets ready."""
from pathlib import Path
import json
import os
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-decision-order"))
import qualify as old

# Use the same CLI options, image checks and VM test loader. Redirect all
# results before invoking any method of the historical driver.
old.HERE = HERE
old.ROOT = Path(os.environ.get("CALLEE_WORK", "build/callee/matched")).resolve()
old.BUILDS.clear()
REV = "5fa9ced2"
old.BUILDS.update(base=REV, order=REV, named="3b3428a8", candidate=REV)


def build(name):
    if name in ("base", "order"):
        old.build({name: REV})
        return
    dest = old.ROOT / name
    dest.mkdir(parents=True, exist_ok=True)
    env = dict(old.ENV, ACTIONC_MIR6502_SELECTION="callee-first")
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        src = Path(tmp) / "src"
        sp.run(["git", "worktree", "add", "-q", "--detach", src, old.BUILDS[name]], check=True)
        try:
            sp.run(["cargo", "build", "--release", "--lib", "--locked", "--bin", "actionc",
                    "--bin", "actionc-emit", "--target-dir", dest / "target"],
                   env=env, cwd=src, check=True)
        finally:
            sp.run(["git", "worktree", "remove", src], check=True)
    for file in ("libactionc.rlib", "deps", "actionc", "actionc-emit"):
        link = dest / file
        if link.is_symlink():
            link.unlink()
        link.symlink_to(dest / "target/release" / file)
    vm_tests(name, ("mr_robot", "tn_dispatch"))


def vm_tests(name, suites):
    dest = old.ROOT / name
    tests = Path("tools/vm-runtime-tests").resolve()
    cargo = sp.check_output(["cargo", "build", "--locked", "--manifest-path", tests / "Cargo.toml",
                             "--message-format=json", "-p", "actionc-vm"], env=old.ENV)
    vm, = [Path(f) for record in map(json.loads, cargo.splitlines())
           if record.get("target", {}).get("name") == "actionc_vm"
           for f in record.get("filenames", []) if f.endswith(".rlib")]
    for suite in suites:
        sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                "-L", f"dependency={vm.parent}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
                "--extern", f"actionc_vm={vm}", "--test", tests / "tests" / (suite + ".rs"),
                "-o", dest / suite], check=True, env=dict(old.ENV, CARGO_MANIFEST_DIR=str(tests)))


def focused():
    rows = []
    for name in ("base", "order", "candidate"):
        dest = old.ROOT / name
        vm_tests(name, ("inline_scalar", "scalar_captures", "parameter_pointer_homes"))
        sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                "--extern", f"actionc={dest}/libactionc.rlib", "--test",
                "tests/mir6502_loop_layout.rs", "-o", dest / "loop"], env=old.ENV, check=True)
        for suite in ("inline_scalar", "scalar_captures", "loop", "parameter_pointer_homes"):
            run = sp.run([dest / suite, "standalone"], env=old.ENV, capture_output=True)
            log = run.stdout.decode()
            (dest / (suite + ".log")).write_text(log + run.stderr.decode())
            outcomes = [line.split() for line in log.splitlines() if line.startswith("test ") and " ... " in line]
            assert len(outcomes) == {"inline_scalar": 2, "scalar_captures": 4, "loop": 1, "parameter_pointer_homes": 2}[suite]
            for _, test, _, status in outcomes:
                print(name, test, status, flush=True)
                rows.append(dict(build=name, test=test, status=status))
    old.save("focused", sorted(rows, key=lambda row: (row["build"], row["test"])))
    # Report the measured quality misses. An unexpected failure, including
    # any execution or access-order difference, must fail the study.
    documented = {
        ("base", "direct_two_captures_keep_argument_order_across_distant_edges_standalone"),
        ("order", "reverse_pointer_copy_placement_standalone"),
        ("candidate", "reverse_pointer_copy_placement_standalone"),
    }
    assert {(r["build"], r["test"]) for r in rows if r["status"] != "ok"} <= documented


def timed():
    results = []
    for case in old.CASES:
        for name in old.BUILDS:
            old.launch(name, case, "O2")
        for control in ("base", "order"):
            for index in range(6):
                pair = [control, "candidate"][::1 if index % 2 == 0 else -1]
                row = dict(case=case, control=control, pair=index + 1, first=pair[0])
                for name in pair:
                    sample, _ = old.launch(name, case, "O2")
                    key = "candidate" if name == "candidate" else "control"
                    row.update({key + "_" + k: v for k, v in sample.items()})
                row["saved_us"] = row["control_wall_us"] - row["candidate_wall_us"]
                print(row, flush=True)
                results.append(row)
    old.save("pairs", results)


def work():
    once = ("zp_program_scans zp_decisions zp_verified_images form_selection_passes "
            "plan_layout_solves byte_encodings materializations").split()
    absent = ("procedure_binding_replays procedure_tail_replays regional_core_measurements "
              "regional_expansions selection_batches zp_fallbacks").split()
    other = ("routines_lowered callee_first_bindings callee_first_visits callee_first_publications "
             "callee_analysis_visits core_callee_summary_builds zp_cross_call_spills regional_relinks "
             "late_cleanup_entries callee_first_late_checks callee_first_late_rejections "
             "regional_invalidations planned_inline_groups planned_inline_sites planned_structural_routines "
             "planned_ordinary_products planned_ordinary_aggregates ordered_unused_spill_lanes "
             "late_cleanup_preservation_replays regional_acceptances").split()
    rows = []
    for case in old.CASES:
        owners = {}
        for name in old.BUILDS:
            dest = old.ROOT / name
            with tempfile.TemporaryDirectory() as tmp:
                trace = Path(tmp) / "trace"
                cmd = [dest / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                       *old.options(case, "O2")[2:], "--trace-mir6502", trace, "--trace-routine", "r0",
                       "--trace-max-bytes", str(512 << 20), "--emit-load"]
                result = sp.run(cmd, env=old.ENV, check=True, capture_output=True)
                assert result.stdout == (dest / "O2" / case / "xex").read_bytes()
                manifest = json.loads((trace / "manifest.json").read_text())
                assert manifest["status"] == "complete"
                events = list(map(json.loads, (trace / "events.jsonl").read_text().splitlines()))
            if name == "candidate":
                blockers = [e["data"]["summary_blocker"] for e in events
                            if e["kind"] == "cross-call-dependency" and
                            e["data"].get("reason") == "unbounded normal-return effects"]
                (dest / "O2" / case / "blockers.json").write_text(json.dumps(blockers))
            owners[name] = old.footprint(events)
            row = dict(case=case, build=name)
            row.update({k: manifest["work"].get(k, 0) for k in once + absent + other})
            row["proposed"] = len(owners[name])
            row["lost"] = len(owners["base"] - owners[name])
            row["new"] = len(owners[name] - owners["base"])
            for key, kind, reason in [
                ("unbounded_writes", "cross-call-dependency", "unbounded normal-return effects"),
                ("extra_register", "cross-call-candidate", "extra-entry-register"),
                ("buffer_staging", "cross-call-home-ineligible", "buffer argument depends on unlowered staging"),
            ]:
                row[key] = sum(e["kind"] == kind and e["data"].get("reason") == reason for e in events)
            print(row, flush=True)
            rows.append(row)
            if name in ("named", "candidate"):
                assert row["callee_first_bindings"] == row["callee_first_visits"] == row["routines_lowered"] > 0
                for field in once:
                    assert row[field] == 1, (case, name, field)
                for field in absent:
                    assert row[field] == 0, (case, name, field)
    old.save("work", rows)


def placements():
    result = sp.run(["cargo", "test", "--lib", "standalone_callee_first_compare_placements",
                     "--", "--ignored", "--nocapture"], capture_output=True,
                    env=dict(old.ENV, ACTIONC_CALLEE_IMAGES=str(old.ROOT)))
    if result.returncode:
        sys.stderr.buffer.write(result.stderr)
        result.check_returncode()
    save_placements(result.stderr.decode())


def save_placements(log):
    changes = []
    rows = [json.loads(line[6:]) for line in log.splitlines() if line.startswith("homes ")]
    assert {r["case"] for r in rows} == set(old.CASES)
    for r in rows:
        if r["order"] != r["candidate"] or r["spills_before"] != r["spills_after"]:
            for name in ("order", "candidate"):
                r[name] = " / ".join(r[name])
            changes.append({k: r[k] for k in ("case", "id", "name", "order", "candidate",
                                               "spills_before", "spills_after")})
    old.save("placements", changes)
    reasons = []
    for case in old.CASES:
        path = old.ROOT / "candidate/O2" / case / "blockers.json"
        queries = json.loads(path.read_text())
        for line in log.splitlines():
            if not line.startswith("blocking "):
                continue
            r = json.loads(line[9:])
            if r["case"] != case:
                continue
            site = f"Op {{ block: MirBlockId({r['block']}), op_index: {r['index']} }}"
            hits = sum(q["routine_id"] == r["id"] and q["site"] == site for q in queries)
            if hits:
                reasons.append(dict(case=case, id=r["id"], name=r["name"], block=r["block"],
                                    index=r["index"], hits=hits, operation=r["operation"]))
        assert sum(r["hits"] for r in reasons if r["case"] == case) == len(queries)
    if reasons:
        old.save("blockers", reasons)


if __name__ == "__main__":
    for task in sys.argv[1:]:
        if task.startswith("build-"):
            build(task.removeprefix("build-"))
        else:
            {"placements": placements, "images": old.images, "replay": old.replay, "work": work,
             "allocations": old.allocations, "timed": timed, "focused": focused}[task]()
