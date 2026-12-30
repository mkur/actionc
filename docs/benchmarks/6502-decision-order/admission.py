"""Isolate estimates from structural and placement changes on the new route."""
import csv
from hashlib import sha256
from pathlib import Path
import re
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-leaf-eligibility"))
import probe

from qualify import ROOT, BUILDS

DEST = probe.DEST = ROOT / "admission"
probe.REV = BUILDS["order"]


def instrument(mir):
    probe.patch(mir / "materialize/inlining_plan.rs", [
        ("if let Err(reason) = budget.admit(id, !automatic, sites, cost) {",
         """let force = std::env::var("STUDY_CALLERS").unwrap_or_default();
        let admit = target == RoutineId(29) &&
            force.split(',').any(|s| s.parse().ok() == Some(id.0));
        if let Err(reason) = budget.admit(id, !automatic, sites, cost) && !admit {"""),
    ])
    probe.patch(mir / "selection/ordered.rs", [
        ("if !family.enabled(config) {",
         """if std::env::var("STUDY_OMIT").ok() == Some(format!("{family:?}")) ||
            !family.enabled(config) {"""),
    ])


def run():
    case = "robot-full"
    rows = []
    for label, ids, omit in [("normal", "", ""), ("jump", "34", ""), ("walk", "37", ""),
                             ("both", "34,37", ""), ("skip-motion", "", "Motion"),
                             ("skip-compares", "", "Captured")]:
        env = dict(probe.audit.ENV, STUDY_CALLERS=ids, STUDY_OMIT=omit)
        image = DEST / (label + ".xex")
        sp.run([DEST / "target/release/actionc", *probe.audit.args(case), "--listing",
                DEST / (label + ".asm"), "-o", image], check=True, env=env)
        if label == "normal":
            assert image.read_bytes() == (DEST.parent / "order/O2" / case / "xex").read_bytes()
        row = probe.check(case, label, env, image, sha256(image.read_bytes()).hexdigest())
        out = DEST / label / "O2" / case
        log = sp.check_output([DEST / "mr_robot", "--ignored", "--exact",
                               "standalone_selected_ladder_paths", "--nocapture"],
                              env=dict(env, ACTIONC_SELECTION_IMAGE=str(out)))
        (out / "paths.log").write_bytes(log)
        cycles = re.findall(r"cycles=(\d+)", log.decode())
        assert len(cycles) == 6 and b"1 passed" in log
        row["path_cycles"] = "/".join(cycles)
        rows.append(row)
    with (HERE / "admission.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def tn_compares():
    # Size-only omission control. VM results cover the unmodified build.
    rows = []
    for omit in ["", "Captured"]:
        case = "tn-standalone"
        image = DEST / ("tn-" + (omit or "normal") + ".xex")
        sp.run([DEST / "target/release/actionc", *probe.audit.args(case), "-o", image],
               check=True, env=dict(probe.audit.ENV, STUDY_OMIT=omit, STUDY_CALLERS=""))
        if not omit:
            assert image.read_bytes() == (ROOT / "order/O2" / case / "xex").read_bytes()
        rows.append(dict(omit=omit or "none", xex=image.stat().st_size,
                         sha256=sha256(image.read_bytes()).hexdigest()))
    with (HERE / "tn-compares.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    probe.instrument = instrument
    probe.audit.ENV["ACTIONC_MIR6502_SELECTION"] = "order"
    probe.compile_probe()
    probe.build_vm()
    run()
    tn_compares()
