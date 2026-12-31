"""Reproduce the standalone direct capture comparison on macOS."""
import os
import re
from pathlib import Path
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-helper-storage"))
import qualify_helpers as previous

driver, storage = previous.driver, previous.storage
ROOT = Path(os.environ.get("CAPTURE_WORK", "build/direct-capture")).resolve()
previous.ROOT = storage.ROOT = driver.ROOT = ROOT
previous.PREVIOUS = previous.HERE  # Compare hashes with the helper study.
driver.HERE = HERE
driver.BUILDS.clear()
driver.BUILDS.update(base="a33860a2", control="28c3f18e", candidate="357e95d8")
previous.VERSIONS = storage.BUILDS = tuple(driver.BUILDS)


STAGES = dict(store="3ed4f9c4", forward="17cd4e87")


def build():
    previous.build()
    driver.BUILDS.update(STAGES)
    for name in STAGES:
        storage.study.build(name)


def images():
    rows = previous.images((*storage.BUILDS, "default", *STAGES))
    rows += previous.images(("base", "candidate", "default"), ("O3", "Os"))
    driver.save("images", rows)
    storage.procedures()


def capture(case, routine, param, binding):
    if match := re.fullmatch(r"ZeroPage\(MirFixedZpSlot\((\d+)\)\)", binding):
        decision, location = "released", f"${int(match[1]):02X}"
    else:
        match = re.fullmatch(r"Some\(\[MirParamBinding \{ param: ParamId\(0\), home: Registers\(\[(A(?:, X)?)\]\) \}\]\)", binding)
        assert match and param == 0, binding
        decision, location = "forwarded", match[1].replace(", ", "/")
    return dict(case=case, routine=routine, param=param, decision=decision, location=location)


def work():
    rows, captures = [], []
    once = "zp_program_scans zp_decisions zp_verified_images form_selection_passes materializations plan_layout_solves byte_encodings".split()
    absent = "procedure_binding_trials procedure_binding_replays procedure_tail_replays regional_core_measurements regional_expansions selection_batches zp_fallbacks".split()
    other = "routines_lowered callee_first_visits callee_first_publications callee_analysis_visits regional_relinks zp_cross_call_spills ordered_unused_spill_lanes scheduled_sargs_entries scheduled_direct_elisions".split()
    for case in driver.CASES:
        for name in storage.BUILDS:
            counts, events = storage.trace(name, case)
            if name != "base":
                previous.scheduled(counts)
                assert all(counts[k] == 1 for k in once)
                assert not any(counts.get(k) for k in absent)
            rows.append(dict(case=case, build=name, **{k: counts.get(k, 0) for k in once + absent + other}))
            if name == "candidate":
                removed = [e["data"] for e in events if e["kind"] == "direct-capture-elided"]
                assert len(removed) == counts["scheduled_direct_elisions"]
                for r in removed:
                    captures.append(capture(case, r["routine"], r["param"], r["home"]))
                for e in events:
                    if e["kind"] == "cross-call-candidate" and "Registers(" in e["data"].get("bindings", ""):
                        r = e["data"]
                        captures.append(capture(case, r["routine"], 0, r["bindings"]))
    driver.save("work", rows)
    driver.save("captures", captures)


def focused():
    suites = dict(inline_scalar=2, scalar_captures=4, parameter_pointer_homes=2, cross_call_homes=5)
    storage.study.vm_tests("candidate", suites)
    dest = ROOT / "candidate"
    serde, = (dest / "deps").glob("libserde_json-*.rlib")
    for suite, count in (("mir6502_argument_x_forwarding", 1), ("mir6502_late_cleanup", 2),
                         ("mir6502_loop_layout", 1)):
        sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={dest}/deps",
                "--extern", f"serde_json={serde}", "--extern", f"actionc={dest}/libactionc.rlib",
                "--test", f"tests/{suite}.rs", "-o", dest / suite], check=True,
               env=dict(driver.ENV, CARGO_MANIFEST_DIR=str(Path.cwd())))
        suites[suite] = count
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


if __name__ == "__main__":
    steps = dict(build=build, images=images, work=work, vm=previous.replay,
                 focused=focused, timing=previous.timing)
    for step in sys.argv[1:] or steps:
        steps[step]()
