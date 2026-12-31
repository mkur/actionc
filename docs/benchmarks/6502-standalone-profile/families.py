"""Measure the marginal cost and output of selected standalone optimization families."""
import csv
from hashlib import sha256
from pathlib import Path
import json
import re
from statistics import median
import subprocess as sp
import sys
from tempfile import TemporaryDirectory

from measure import HERE, REV, WORK, audit, build
import study

sys.path.insert(0, str(HERE.parent / "6502-procedure-compilation"))
from replay import CASES as TESTS

ROOT = study.WORK = WORK / "families"
BIN = ROOT / "target/release"
study.release = lambda policy: BIN
BASE = dict(study.ENV)

# Extend the compiler's existing procedure study in a temporary worktree.
# This switch runs after the standard preset's initial ZP eligibility check.
def extend(source):
    anchor = '            "captured" => cfg.enable_captured_byte_comparisons = false,'
    assert source.count(anchor) == 1
    return source.replace(anchor, anchor + """
            "motion" => cfg.enable_captured_bound_motion = false,
            "scalar" => {
                cfg.enable_argument_capture_forwarding = false;
                cfg.enable_pattern_binding_forwarding = false;
            }
            "register" => cfg.enable_register_copy_forwarding = false,
            "record" => cfg.enable_record_base_reuse = false,
            "pointer" => {
                cfg.enable_pointer_call_retention = false;
                cfg.enable_pointer_loop_retention = false;
            }
            "x" => cfg.enable_argument_x_forwarding = false,
            "cleanup" => cfg.enable_late_private_store_cleanup = false,""")


def compile_study():
    ROOT.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=ROOT) as temp:
        src = Path(temp) / "source"
        sp.run(["git", "worktree", "add", "-q", "--detach", src, REV], check=True)
        try:
            build.patch(src / "src/mir6502/selection/planning.rs", extend)
            sp.run(["cargo", "build", "--release", "--locked", "--bin", "actionc", "--bin",
                    "actionc-emit", "--lib", "--target-dir", BIN.parent], cwd=src, check=True,
                   env=dict(BASE, ACTIONC_PROCEDURE_MATRIX="1"))
        finally:
            sp.run(["git", "worktree", "remove", "--force", src], check=True)


CASES = {"tn-standalone": ["full", "captured", "register", "pointer", "cleanup"],
         "robot-full": ["full", "inline", "motion", "scalar", "captured", "record", "cleanup"]}


def select(family):
    disable = {"full": "", "combined": "inline,motion,scalar"}.get(family, family)
    study.ENV = dict(BASE, ACTIONC_PROCEDURE_DISABLE=disable)


def timed():
    rows = []
    for case, variants in CASES.items():
        for family in variants:
            select(family)
            study.run(case, family, warm=True)
            out = study.folder(family, case)
            if (out / "diagnostics").read_bytes() != (WORK / case / "diagnostics").read_bytes():
                raise ValueError(f"{case} {family}: new diagnostics")
            if family == "full" and sha256((out / "xex").read_bytes()).hexdigest() != audit.expected_hash(case):
                raise ValueError("study control changed")
        for i in range(6):
            order = variants if i % 2 == 0 else variants[::-1]
            for family in order:
                select(family)
                times = study.run(case, family)
                rows.append(dict(case=case, run=i, omit=family, **times))
            study.save("runs.csv", rows)
            print(case, i, flush=True)


def check():
    rows = []
    with (ROOT / "runs.csv").open(newline="") as stream:
        samples = {(r["case"], r["omit"], int(r["run"])): int(r["wall_us"]) for r in csv.DictReader(stream)}
    for case, variants in CASES.items():
        control = (study.folder("full", case) / "xex").read_bytes()
        for family in variants:
            select(family)
            out = study.folder(family, case)
            image = (out / "xex").read_bytes()
            info = study.work(case, family)
            if info["zp_fallbacks"] or info["byte_encodings"] != 1 or info["plan_layout_solves"] != 1:
                raise ValueError((case, family, info))
            counts = json.loads((out / "work.json").read_text())
            times = [samples[case, family, i] for i in range(6)]
            delta = [samples[case, "full", i] - t for i, t in enumerate(times)]
            rows.append(dict(case=case, omit=family, ms=median(times) / 1000,
                             saved_ms=median(delta) / 1000, faster=sum(d > 0 for d in delta),
                             xex=len(image), added_bytes=len(image)-len(control), identical=image == control,
                             tails=counts.get("procedure_tail_replays", 0), relinks=counts.get("regional_relinks", 0),
                             replays=counts.get("late_cleanup_preservation_replays", 0),
                             sha256=sha256(image).hexdigest()))
            print(case, family, rows[-1]["saved_ms"], rows[-1]["added_bytes"], flush=True)
            study.save("families.csv", rows)


def replay():
    # Build the two matching test binaries once and run the controls.
    select("full")
    study.POLICIES = ["full"]
    study.vm()
    with (ROOT / "vm.csv").open(newline="") as stream:
        results = list(csv.DictReader(stream))
    for case, variants in CASES.items():
        binary, test = TESTS[case]
        for family in variants[1:]:
            select(family)
            out = study.folder(family, case)
            env = dict(study.ENV, ACTIONC_SELECTION_IMAGE=str(out), ACTIONC_TN_HOME_CYCLES="1")
            result = sp.run([BIN / binary, "--ignored", "--exact", test, "--nocapture"],
                            env=env, stdout=sp.PIPE, stderr=sp.STDOUT)
            (out / "vm.log").write_bytes(result.stdout)
            log = result.stdout.decode()
            passed = result.returncode == 0 and "test result: ok. 1 passed" in log
            def cycles(pattern):
                return "/".join(re.findall(pattern, log))
            results.append(dict(case=case, policy=family, passed=passed,
                                panels=cycles(r"InitPanels 64 files (\d+) cycles"),
                                swap=cycles(r"SwapWin (\d+)"), copy=cycles(r"Copy (\d+)"),
                                play=cycles(r"full play=(\d+)"), draw=cycles(r"draw=(\d+)")))
            print(results[-1], flush=True)
    study.save("vm.csv", results)
    if not all(str(r["passed"]) == "True" for r in results):
        raise ValueError("Check failing VM logs")


def combined():
    global ROOT, CASES
    ROOT = study.WORK = WORK / "combined"
    CASES = {c: ["full", "combined"] for c in study.CASES}
    timed()
    check()
    replay()


if __name__ == "__main__":
    commands = {"build": compile_study, "timed": timed, "check": check, "vm": replay, "combined": combined}
    for task in sys.argv[1:] or commands:
        commands[task]()
