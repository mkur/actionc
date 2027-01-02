"""Reproduce the two placement policies with identical pre-placement edits."""
import csv
from hashlib import sha256
from pathlib import Path
import re
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-leaf-eligibility"))
import probe

DEST = probe.DEST = Path("build/order/placement").resolve()
probe.REV = "b544a62f981cefa09e7af8dac95d562de5cb2d48"
# Study-only controls in the disposable tree. Identify the two call groups
# by typed caller and callee IDs in the audited MIR, never by visit order.
def instrument(mir):
    probe.patch(mir / "materialize/inlining.rs", [
        ("if skip {", """let admit = std::env::var("STUDY_CALLERS").unwrap_or_default();
            if skip && !(callee_id == RoutineId(29) &&
                admit.split(',').any(|s| s.parse().ok() == Some(caller_id.0))) {"""),
    ])
    probe.patch(mir / "trace.rs", [
        ('Some("timing") => true,', 'Some("timing") => std::env::var_os("STUDY_TIMING").is_none(),'),
    ])


def run():
    case = "robot-full"
    rows = []
    for mode in ("control", "independent"):
        for caller, ids in (("normal", ""), ("jump", "34"), ("walk", "37"), ("both", "34,37")):
            label = mode + "-" + caller
            env = dict(probe.audit.ENV, STUDY_CALLERS=ids)
            env.pop("STUDY_TIMING", None)
            if mode == "control":
                env["STUDY_TIMING"] = "1"
            image = DEST / (label + ".xex")
            sp.run([DEST / "target/release/actionc", *probe.audit.args(case), "--listing",
                    DEST / (label + ".asm"), "-o", image], check=True, env=env)
            digest = sha256(image.read_bytes()).hexdigest()
            if mode == "control":
                with (HERE.parent / "6502-leaf-eligibility/outcomes.csv").open() as f:
                    assert digest == list(csv.DictReader(f))[len(rows)]["sha256"]
            row = probe.check(case, label, env, image, digest)
            out = DEST / label / "O2" / case
            log = sp.check_output([DEST / "mr_robot", "--ignored", "--exact",
                                   "standalone_selected_ladder_paths", "--nocapture"],
                                  env=dict(env, ACTIONC_SELECTION_IMAGE=str(out)))
            (out / "paths.log").write_bytes(log)
            cycles = re.findall(r"cycles=(\d+)", log.decode())
            assert len(cycles) == 6 and b"1 passed" in log
            row["path_cycles"] = "/".join(cycles)
            rows.append(row)
            with (DEST / "results.csv").open("w", newline="") as f:
                writer = csv.DictWriter(f, fieldnames=row, lineterminator="\n")
                writer.writeheader()
                writer.writerows(rows)


if __name__ == "__main__":
    probe.instrument = instrument
    probe.audit.ENV["ACTIONC_MIR6502_SELECTION"] = "timing"
    probe.compile_probe()
    probe.build_vm()
    run()
