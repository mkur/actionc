"""Measure standalone helper storage. Run from the repository root."""
import csv
from hashlib import sha256
import os
import subprocess as sp
import json
from pathlib import Path
import sys
import tempfile

HERE = Path(__file__).resolve().parent
PREVIOUS = HERE.parent / "6502-branch-storage"
sys.path.insert(0, str(PREVIOUS))
import probe_helpers as probes
import qualify_storage as storage

driver = storage.driver
ROOT = Path(os.environ.get("HELPER_WORK", "build/helper-storage")).resolve()
storage.ROOT = driver.ROOT = ROOT
driver.HERE = HERE


def table(name):
    with (PREVIOUS / (name + ".csv")).open(newline="") as stream:
        return list(csv.DictReader(stream))


def scheduled(work):
    assert work["callee_first_visits"] == work["callee_first_bindings"] == work["routines_lowered"] > 0
    assert not work.get("zp_fallbacks", 0)
    assert work["materializations"] == work["plan_layout_solves"] == work["byte_encodings"] == 1


def probe(statement, name, newline):
    with tempfile.TemporaryDirectory() as work:
        source = Path(work) / "probe.act"
        source.write_bytes(probes.SOURCE.format(statement=statement).replace("\n", newline).encode())
        facts, sizes, cells = probes.compile_probe(name, source, ROOT)
    if name != "base":
        scheduled(facts["work"])
    i = facts["keys"]["HOLD"]
    ops = facts["final"][i]
    calls = probes.helpers(ops)
    slot = next((s.split(" -> ")[1] for s in ops if s.startswith("param p0 ")), None)
    inline = cells["param_Hold_keep"]
    return dict(statement=statement, build=name, helper=" ".join(calls) or "none",
                admission=facts["admission"][i] or "accepted",
                keep=slot or ("inline" if inline else "elided"),
                code=sizes["Hold"], storage=inline, xex=sum(sizes.values()) + sum(cells.values()) + 12)


def compare(names, newline="\n"):
    rows = []
    for case in table("helper-probes"):
        group = [probe(case["statement"], name, newline) for name in names]
        assert all(r["helper"] == case["helper"] for r in group), group
        for row in group:
            row["delta"] = row["xex"] - group[0]["xex"]
            assert row["delta"] == sum(row[k] - group[0][k] for k in ("code", "storage")), group
            if row["build"] == "control":
                assert row["admission"] == case["admission"] and row["delta"] == int(case["net"])
        rows.extend(group)
    return rows


def images(names, modes=("O2",)):
    hashes = {(r["build"], r["case"], r["mode"]): r["sha256"] for r in table("images")}
    rows = []
    for name in names:
        for mode in modes:
            for case in driver.CASES:
                driver.launch(name, case, mode, first=True)
                output = ROOT / name / mode / case
                image = (output / "xex").read_bytes()
                digest = sha256(image).hexdigest()
                if mode != "O2" or name in ("base", "default", "control", "before"):
                    ref = "candidate" if name in ("control", "before") else "base"
                    assert digest == hashes[ref, case, mode], (name, case, mode, digest)
                assert (output / "diagnostics").read_bytes() == (ROOT / "base" / mode / case / "diagnostics").read_bytes()
                print(name, mode, case, len(image), flush=True)
                rows.append(dict(build=name, case=case, mode=mode, bytes=len(image), sha256=digest))
    return rows


VERSIONS = ("base", "control", "local", "callers", "combined", "candidate")
storage.BUILDS = VERSIONS
driver.BUILDS.clear()
driver.BUILDS.update(base="a33860a2", control="646af162", local="d9864008",
                     callers="1fab1b71", combined="f7262876", candidate="28c3f18e")


def build():
    driver.build({"base": driver.BUILDS["base"]})
    # The historical driver selects "order" for every key except base.
    driver.ROOT = ROOT / "unset"
    try:
        driver.build({"base": driver.BUILDS["candidate"]})
    finally:
        driver.ROOT = ROOT
    (ROOT / "default").symlink_to(ROOT / "unset/base", target_is_directory=True)
    for name in VERSIONS[1:]:
        storage.study.build(name)


def code():
    rows = images(VERSIONS + ("default",))
    rows += images(("base", "candidate", "default"), ("O3", "Os"))
    driver.save("images", rows)
    storage.procedures()
    import re
    from audit_gap import listing
    homes = []
    for case in driver.CASES:
        tables = {}
        for name in VERSIONS:
            folder = ROOT / name / "O2" / case
            contents = (folder / "ranges.asm").read_text().splitlines()
            sizes, data = listing(folder, (folder / "xex").read_bytes())
            assert sizes and data
            helpers = [line.split()[3] for line in contents if line.startswith("; Runtime binding:")]
            if name == "base":
                expected = helpers
            assert sorted(helpers) == sorted(expected), (case, name, helpers, expected)
            tables[name] = {label: f"{size}B" for label, size in data.items() if label}
            for line in contents:
                slot = re.fullmatch(r"((?:param|local)_\w+) = \$00([\dA-F]{2})", line)
                if slot:
                    tables[name][slot[1]] = "$" + slot[2]
        for label in sorted(set().union(*tables.values())):
            cells = {name: t.get(label, "") for name, t in tables.items()}
            if len(set(cells.values())) > 1:
                homes.append(dict(case=case, label=label, **cells))
    driver.save("homes", homes)


def sites():
    import audit_gap
    audit_gap.ROOT = ROOT
    with (HERE / "images.csv").open(newline="") as stream:
        hashes = {(r["build"], r["case"]): r["sha256"]
                  for r in csv.DictReader(stream) if r["mode"] == "O2"}
    rows = []
    for case in driver.CASES:
        for name in ("control", "candidate"):
            _, _, facts = audit_gap.measure(case, name, hashes[name, case])
            if name == "control":
                control = facts
                continue
            assert facts["initial"] == control["initial"], case
            assert facts["names"] == control["names"]
            assert facts["final"].keys() == control["final"].keys()
            for i in sorted(facts["final"]):
                routine = facts["names"].get(i, f"linked r{i}")
                calls = probes.helpers(facts["final"][i])
                assert calls == probes.helpers(control["final"][i]), (case, routine)
                if calls:
                    rows.append(dict(case=case, routine=routine, calls=" ".join(calls),
                                     control=control["admission"].get(i) or "",
                                     candidate=facts["admission"].get(i) or ""))
            print(case, "calls and input match", flush=True)
    driver.save("sites", rows)


def probes_check():
    lf = compare(VERSIONS)
    assert lf == compare(VERSIONS, "\r\n")
    for row in lf:
        if row["build"] not in ("base", "control"):
            assert row["admission"] == "accepted" and row["delta"] == 0
            assert row["keep"].startswith("ZeroPage") and row["storage"] == 0
    driver.save("probes", lf)


def work():
    once = ("zp_program_scans zp_decisions zp_verified_images form_selection_passes "
            "plan_layout_solves byte_encodings materializations").split()
    absent = ("procedure_binding_trials procedure_binding_replays procedure_tail_replays "
              "regional_core_measurements regional_expansions selection_batches zp_fallbacks").split()
    structural = ("planned_inline_groups planned_inline_sites planned_structural_routines "
                  "planned_ordinary_products planned_ordinary_aggregates").split()
    other = ("routines_lowered callee_first_bindings callee_first_visits callee_first_publications "
             "callee_analysis_visits core_callee_summary_builds zp_cross_call_spills regional_relinks "
             "callee_first_late_checks callee_first_late_rejections ordered_unused_spill_lanes").split()
    decisions = ("scheduled_arithmetic_sites scheduled_arithmetic_calls scheduled_unmatched_calls "
                 "scheduled_sargs_entries").split()
    rows = []
    for case in driver.CASES:
        for name in VERSIONS:
            counters, events = storage.trace(name, case)
            row = dict(case=case, build=name)
            row.update({k: counters.get(k, 0) for k in once + absent + structural + other})
            if name == "candidate":
                row.update({k: counters.get(k, 0) for k in decisions})
            else:
                row.update({k: "" for k in decisions})
            if name != "base":
                scheduled(counters)
                assert all(row[k] == 1 for k in once), row
                assert not any(row[k] for k in absent), row
                if name == "control":
                    original = [row[k] for k in structural]
                assert original == [row[k] for k in structural]
            row["proposed"] = len(driver.footprint(events))
            rows.append(row)
            print(case, name, row["proposed"], flush=True)
    driver.save("work", rows)


def focused():
    suites = dict(parameter_pointer_homes=2, cross_call_homes=5)
    storage.study.vm_tests("candidate", suites)
    rows = []
    for suite, count in suites.items():
        run = sp.run([ROOT / "candidate" / suite, "standalone"], env=driver.ENV,
                     stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
        (ROOT / (suite + ".log")).write_text(run.stdout)
        run.check_returncode()
        passed = sorted(line.split()[1] for line in run.stdout.splitlines()
                        if line.startswith("test ") and line.endswith(" ... ok"))
        assert len(passed) == count
        rows.extend(dict(suite=suite, test=t, status="ok") for t in passed)
    driver.save("focused", rows)


def arithmetic():
    """Run standalone copies of the mixed-runtime suites with the candidate library."""
    tests = Path("tools/vm-runtime-tests").resolve()
    cargo = sp.check_output(["cargo", "build", "--locked", "--manifest-path", tests / "Cargo.toml",
                             "--message-format=json", "-p", "actionc-vm"], env=driver.ENV)
    vm, = [Path(f) for record in map(json.loads, cargo.splitlines())
           if record.get("target", {}).get("name") == "actionc_vm"
           for f in record.get("filenames", []) if f.endswith(".rlib")]
    dest = ROOT / "candidate"
    rows = []
    for suite in ("integer_shifts", "modern_arithmetic", "wide_integers"):
        path = dest / (suite + ".rs")
        body = (tests / "tests" / path.name).read_text()
        for pair in ("[Runtime::ActionCart, Runtime::Standalone]", "[Runtime::Standalone, Runtime::ActionCart]"):
            body = body.replace(pair, "[Runtime::Standalone]")
        if suite == "modern_arithmetic":
            # The balanced preset also uses MultI on the pinned controls.
            # Exercise the original MultB assertion under the speed preset.
            a = body.index("fn a_second_byte_load_preserves_word_results_across_consumers()")
            b = body.index("#[test]", a)
            options = "CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime)"
            assert body[a:b].count(options) == 1
            speed = options + ".with_optimization_goal(actionc::compiler::OptimizationGoal::Speed)"
            body = body[:a] + body[a:b].replace(options, speed) + body[b:]
        path.write_text(body.replace('"support/', '"' + str(tests / "tests" / "support") + "/"))
        sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                "-L", f"dependency={vm.parent}/deps", "--extern", f"actionc={dest}/libactionc.rlib",
                "--extern", f"actionc_vm={vm}", "--test", path, "-o", dest / suite],
               check=True, env=dict(driver.ENV, CARGO_MANIFEST_DIR=str(tests)))
        result = sp.run([dest / suite, "--skip", "division_fault_uses_the_unmodified_cartridge_error_handler"],
                        env=driver.ENV, stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
        (dest / (suite + ".log")).write_text(result.stdout)
        result.check_returncode()
        passed = sorted(line.split()[1] for line in result.stdout.splitlines()
                        if line.startswith("test ") and line.endswith(" ... ok"))
        assert len(passed) == {"integer_shifts": 3, "modern_arithmetic": 13, "wide_integers": 25}[suite]
        rows.extend(dict(suite=suite, test=t, status="ok", goal="speed" if t.startswith("a_second_byte_load") else "fixture")
                    for t in passed)
    driver.save("arithmetic", rows)


def replay():
    storage.vm()
    for name in VERSIONS:
        log = ROOT / name / "O2" / "robot-standalone" / "vm.log"
        assert any(line.startswith("mr-robot,true,PLAY.TakeItem,") and line.endswith(",36608")
                   for line in log.read_text().splitlines())


def timing():
    samples = []
    for case in driver.CASES:
        for name in VERSIONS:
            driver.launch(name, case, "O2")
        for reference in ("control", "base"):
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


if __name__ == "__main__":
    steps = dict(build=build, code=code, sites=sites, probes=probes_check, work=work,
                 vm=replay, focused=focused, arithmetic=arithmetic, timing=timing)
    for step in sys.argv[1:] or steps:
        steps[step]()
