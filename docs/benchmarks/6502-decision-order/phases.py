"""Measure standalone stages in disposable builds, after qualify.py images."""
from hashlib import sha256
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-standalone-profile"))
from measure import audit, build, compile_probe

from qualify import ROOT, BUILDS


def instrument(name):
    audit.WORK = build.WORK = ROOT / name / "phases"
    audit.PROBE = build.PROBE = audit.WORK / "target/release"
    build.ENV = audit.ENV.copy()
    build.REV = BUILDS[name]
    if name == "order":
        build.ENV["ACTIONC_MIR6502_SELECTION"] = "order"
        build.HOOKS["mir6502/parameter_homes/initial/ordered"] = "assign"
        build.HOOKS["mir6502/selection/ordered"] = "prepare"
        build.HOOKS["mir6502/materialize/inlining_plan"] = "apply"
        audit.STAGE.update({"parameter_homes/initial/ordered.assign": "choose_homes",
                            "selection/ordered.prepare": "structural",
                            "materialize/inlining_plan.apply": "inline"})
    compile_probe()


def measure(name):
    audit.WORK = ROOT / name / "phases"
    audit.PROBE = audit.WORK / "target/release"
    audit.STAGE.update({"parameter_homes/initial/ordered.assign": "choose_homes",
                        "selection/ordered.prepare": "structural",
                        "materialize/inlining_plan.apply": "inline"})
    audit.expected_hash = lambda case: sha256((ROOT / name / "O2" / case / "xex").read_bytes()).hexdigest()
    rows = []
    for case in audit.CASES:
        audit.run(case, audit.PROBE / "actionc", warm=True)
        for label in ["alloc", *[f"timed{n}" for n in range(6)]]:
            raw, _ = audit.run(case, audit.PROBE / ("alloc" if label == "alloc" else "actionc"))
            (audit.WORK / case / f"{label}.csv").write_bytes(raw)
        for row in audit.timed_case(case)[0]:
            rows.append(dict(build=name, **row))
    return rows


if __name__ == "__main__":
    if sys.argv[1] == "build":
        instrument(sys.argv[2])
    else:
        audit.save(HERE / "phases.csv", measure("base") + measure("order"))
