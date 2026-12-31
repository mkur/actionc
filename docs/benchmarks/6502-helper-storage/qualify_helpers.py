"""Measure standalone helper storage. Run from the repository root."""
import csv
from hashlib import sha256
import os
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
