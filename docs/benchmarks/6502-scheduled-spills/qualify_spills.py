"""Reproduce the standalone scheduled pointer and spill comparison on macOS."""
import os
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
os.environ.setdefault("CAPTURE_WORK", "build/scheduled-spills")
sys.path.insert(0, str(HERE.parent / "6502-direct-capture"))
import qualify_captures as captures

driver, storage, previous = captures.driver, captures.storage, captures.previous
ROOT = captures.ROOT
driver.HERE = ROOT
previous.PREVIOUS = captures.HERE
driver.BUILDS.update(control="357e95d8", candidate="1cba9a24")
previous.VERSIONS = storage.BUILDS = tuple(driver.BUILDS)


def menus():
    costs = {}
    for build in storage.BUILDS:
        tn = ROOT / build / "O2" / "tn-standalone"
        rows = {}
        for line in (tn / "vm.log").read_text().splitlines():
            match = re.fullmatch(r"TN PopUp (\w+) (\d+) \[(.+)\] (\d+) cycles", line)
            if match:
                rows[match[1], match[2], match[3].replace(",", "")] = int(match[4])
        assert len(rows) == 12, build
        costs[build] = rows
    assert costs["base"] == costs["candidate"]
    assert sum(costs["candidate"].values()) == 60101
    driver.save("menus", [dict(menu=case[0], initial=case[1], keys_hex=case[2],
                               **{k: v[case] for k, v in costs.items()})
                           for case in costs["base"]])


def placement():
    tn = ROOT / "candidate" / "O2" / "tn-standalone"
    assert len((tn / "xex").read_bytes()) == 9193
    lines = (tn / "ranges.asm").read_text().splitlines()
    assert "local_PopUp_d = $00EF" in lines
    assert [line.split()[0] for line in lines if " local_PopUp_d " in line] == [
        "STA.Z", "CMP.Z", "LDY.Z"]
    for line in lines:
        match = re.fullmatch(r"; ===== PROC PopUp \$([0-9A-F]+)\.\.\$([0-9A-F]+) =====", line)
        if match:
            assert int(match[2], 16) - int(match[1], 16) == 245
            return
    raise AssertionError("PopUp missing from listing")


def measure():
    rows = previous.images(storage.BUILDS)
    rows += previous.images(("base", "candidate"), ("O3", "Os"))
    rows += previous.images(("default",), ("O2", "O3", "Os"))
    driver.save("images", rows)
    storage.procedures()
    placement()
    captures.work()
    storage.vm()
    menus()
    captures.focused()


if __name__ == "__main__":
    previous.build()
    measure()
