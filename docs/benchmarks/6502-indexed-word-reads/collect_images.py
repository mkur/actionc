"""Rebuild the 32 release images and the 30 extra -Os cases from the ZP audit."""
import csv
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import subprocess
import sys

suite = Path("docs/benchmarks/6502-address-across-calls")
sys.path.insert(0, str(suite))
from collect import matrix, extras, options, work
from focused import cases

previous = {r["case"]: r["read_sha256"] for r in csv.DictReader(
    (suite / "images.csv").open()) if r["goal"] == "Os"}
images = work / "images"
images.mkdir(exist_ok=True)


def build(row):
    name = row["case"]
    path = images / name
    subprocess.run([work / "cargo/release/actionc", "--mode", "mir6502", *options(row, "Os"),
                    "--listing", path.with_suffix(".asm"), "-o", path.with_suffix(".xex"),
                    row["source"]], check=True)
    data = path.with_suffix(".xex").read_bytes()
    if not name.startswith(("tn-", "tndbg-")):
        assert sha256(data).hexdigest() == previous[name], name
    print(name, len(data), flush=True)


if __name__ == "__main__":
    rows = list(reversed(matrix)) + extras + list(cases())
    assert len(rows) == len(previous) == 62 and {r["case"] for r in rows} == previous.keys()
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(build, rows))
