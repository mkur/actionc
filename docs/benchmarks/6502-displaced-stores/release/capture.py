"""Use the existing inventory probe only in the disposable control archive."""

import csv
import subprocess
import sys
from pathlib import Path

from controls import controls

work = Path(sys.argv[1]).resolve()
assert Path.cwd() == work / "tree" and not Path(".git").exists()
rows = controls(work / "controls")
with (work / "reference.csv").open("w", newline="") as stream:
    writer = csv.writer(stream, lineterminator="\n")
    writer.writerow(["case", "sha256"])
    writer.writerows((k, row["sha256"]) for k, row in rows.items())
driver = Path("docs/benchmarks/6502-loop-ends-and-offsets/capture.py")
target = 'old / "release/production.csv"'
source = driver.read_text()
assert source.count(target) == 1
script = work / "inventory_probe.py"
script.write_text(source.replace(target, 'work / "reference.csv"'))
subprocess.run([sys.executable, script, work], check=True)
