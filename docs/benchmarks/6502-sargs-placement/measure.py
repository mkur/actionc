"""Reproduce the standalone SArgs comparison from the repository root on macOS."""
import csv
import os
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
PREVIOUS = HERE.parent / "6502-callee-first"
sys.path.insert(0, str(PREVIOUS))
import qualify_callees as study
from ranges import ranges

# Keep the earlier study's inputs, VM loader and CLI invocation. Redirect all
# results before calling the driver, including its default build dictionary.
driver = study.old
driver.HERE = HERE
driver.ROOT = Path(os.environ.get("SARGS_WORK", "build/early-storage/matched")).resolve()
driver.BUILDS.clear()
driver.BUILDS.update(base="a33860a2", control="a33860a2", candidate="55ed70d6")


def build():
    driver.build({"base": driver.BUILDS["base"]})
    for name in ("control", "candidate"):
        study.build(name)


def rows(name):
    with (HERE / (name + ".csv")).open(newline="") as stream:
        return list(csv.DictReader(stream))


def images():
    driver.images()
    with (PREVIOUS / "images.csv").open(newline="") as stream:
        previous = {(r["case"], r["mode"], r["build"]): r["sha256"]
                    for r in csv.DictReader(stream)}
    for r in rows("images"):
        if r["build"] != "candidate" or r["mode"] != "O2":
            original = "base" if r["build"] == "base" else "candidate"
            assert r["sha256"] == previous[r["case"], r["mode"], original]


def work():
    study.work()
    for case in driver.CASES:
        control, candidate = [r for r in rows("work") if r["case"] == case and r["build"] != "base"]
        for key in control:
            if key.startswith("planned_") or key in ("routines_lowered", "callee_first_visits",
                                                     "callee_first_bindings", "zp_fallbacks"):
                assert control[key] == candidate[key], (case, key)


def listings():
    results = []
    for case, routine in [("tn-standalone", "Range"), ("robot-standalone", "ARTWORK.Letter"),
                          ("robot-full", None)]:
        sizes = {name: ranges(name, case) for name in driver.BUILDS}
        before, after = sizes["control"], sizes["candidate"]
        assert before.keys() == after.keys()
        changed = {label for label in before if before[label] != after[label]}
        if routine is None:
            assert not changed
            continue
        assert changed == {routine, "outside procedures"}
        for name, sections in sizes.items():
            path = driver.ROOT / name / "O2" / case / "ranges.asm"
            body = path.read_text().split(f"; ===== PROC {routine} $", 1)[1]
            body = body.split(f"; ===== END PROC {routine} =====", 1)[0]
            assert body.count("JSR.A proc_actionc_SArgs") == 1
            assert "copy 5 parameter bytes" in body
            descriptor = re.search(r": ([0-9A-F]{2} [0-9A-F]{2}) \| parameter frame address", body)
            frame = int.from_bytes(bytes.fromhex(descriptor[1]), "little")
            # An out-of-range conditional uses an inverted branch over JMP.
            ops = [line.split(";")[0].strip() for line in body.splitlines() if line.startswith("        ")]
            long = sum(a.startswith("B") and b.startswith("JMP.A") for a, b in zip(ops, ops[1:]))
            absolute = sum(bool(re.match(r"\w+\.A (param|local)_", op)) for op in ops)
            copies = ops.count("STA.Z $AC")
            assert copies == ops.count("STA.Z $AD")
            results.append(dict(case=case, build=name, procedure=routine, frame=hex(frame),
                                code=sections[routine], outside=sections["outside procedures"],
                                copies=copies, absolute=absolute, long_branches=long))
    driver.save("listings", results)


def timing():
    samples = []
    for case in driver.CASES:
        for name in driver.BUILDS:
            driver.launch(name, case, "O2")
        for reference in ("control", "base"):
            for index in range(6):
                pair = [reference, "candidate"]
                if index % 2:
                    pair.reverse()
                row = dict(case=case, reference=reference, pair=index+1, first=pair[0])
                for name in pair:
                    sample, _ = driver.launch(name, case, "O2")
                    key = "candidate" if name == "candidate" else "reference"
                    row.update({key + "_" + k: v for k, v in sample.items()})
                samples.append(row)
                print(row, flush=True)
    driver.save("timing", samples)


if __name__ == "__main__":
    for task in sys.argv[1:]:
        {"build": build, "images": images, "vm": lambda: driver.replay(("O2",)),
         "work": work, "listings": listings, "timing": timing}[task]()
