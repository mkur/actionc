"""Check b53f8856 controls, replacing only the four pre-correction TN builds."""

import csv
import hashlib
import sys
from pathlib import Path


def controls(root):
    audit = Path(__file__).resolve().parents[1]
    with (audit / "images.csv").open(newline="") as stream:
        rows = {r["case"]: r for r in csv.DictReader(stream)}
    with (audit / "tn.csv").open(newline="") as stream:
        count = {r["case"]: r for r in csv.DictReader(stream) if r["mode"] == "count"}
    assert len(rows) == 62 and len(count) == 4 and count.keys() <= rows.keys()
    rows.update(count)
    for name, row in rows.items():
        data = (root / f"{name}.xex").read_bytes()
        assert len(data) == int(row["bytes"]), name
        assert hashlib.sha256(data).hexdigest() == row["sha256"], name
    return rows


if __name__ == "__main__":
    print(len(controls(Path(sys.argv[1]))), "control images verified")
