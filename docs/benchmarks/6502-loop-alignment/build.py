"""Build stock speed images and check the existing private inventory probe against them."""

import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import extras, matrix, options, work
from focused import cases

if not __debug__ or Path.cwd() != work / "tree" or Path(".git").exists():
    raise RuntimeError("Run with assertions enabled from the disposable tree")
rows = extras + matrix + list(cases())
assert len(rows) == len({row["case"] for row in rows}) == 62
images = work / "images"
images.mkdir(exist_ok=True)


def build(row):
    dest = images / row["case"]
    subprocess.run(
        [
            "target/release/actionc",
            "--mode",
            "mir6502",
            *options(row, "O3"),
            "--listing",
            dest.with_suffix(".asm"),
            "-o",
            dest.with_suffix(".xex"),
            row["source"],
        ],
        check=True,
    )


# The original hook records the final block map and all operand fixups.
# Only change the requested goal in its disposable driver.
probe = Path("docs/benchmarks/6502-branch-destinations/probe.py")
src = probe.read_text().replace("\r\n", "\n")
assert src.count('options(row, "Os")') == 1
driver = work / "probe.py"
driver.write_text(src.replace('options(row, "Os")', 'options(row, "O3")'))
driver.with_suffix(".rs").write_bytes(probe.with_suffix(".rs").read_bytes())
with ThreadPoolExecutor(4) as pool:
    list(pool.map(build, rows))
subprocess.run([sys.executable, driver, work], check=True)
