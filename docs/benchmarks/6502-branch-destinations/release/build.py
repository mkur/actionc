"""Build the audit cases with unmodified release tools, collect independent work counts."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import csv
import json
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import matrix, extras, options, work
from focused import cases

tools = Path(sys.argv[2]).resolve()
out = work / sys.argv[3]
out.mkdir(parents=True, exist_ok=True)
base = {r["case"]: r["sha256"] for r in csv.DictReader(
    Path("docs/benchmarks/6502-indexed-word-reads/images.csv").open())}


def build(row):
    name = row["case"]
    dest = out / name
    opts = options(row, "Os")
    subprocess.run([tools / "actionc", "--mode", "mir6502", *opts, "--listing", dest.with_suffix(".asm"),
                    "-o", dest.with_suffix(".xex"), row["source"]], check=True)
    data = dest.with_suffix(".xex").read_bytes()
    if out.name == "base":
        assert sha256(data).hexdigest() == base[name], name
    with dest.with_suffix(".map").open("wb") as stream:
        subprocess.run([tools / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                        *opts, "--emit-map", "--trace-mir6502", dest, "--trace-max-bytes",
                        "65536", row["source"]], check=True, stdout=stream)
    counts = json.loads((dest / "manifest.json").read_text())["work"]
    print(name, len(data), counts.get("branch_sharing_trials", 0), flush=True)


rows = list(reversed(matrix)) + extras + list(cases())
assert len(rows) == len(base) == 62 and {r["case"] for r in rows} == base.keys()
with ThreadPoolExecutor(4) as pool:
    list(pool.map(build, rows))
