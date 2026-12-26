"""Install an observation hook in a disposable archive, then compare every image."""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import matrix, extras, work, options
from focused import cases

assert Path.cwd() == work / "tree" and not Path(".git").exists()
source = Path("src/mir6502/mod.rs")
old = source.read_bytes()


def instrument(data):
    code = data.decode().replace("\r\n", "\n")
    needle = "    Ok(selected.output)"
    assert code.count(needle) == 1
    return code.replace(needle, "    audit_branches(&selected);\n"+needle) + "\n" + Path(__file__).with_suffix(".rs").read_text()


modified = instrument(old)
assert modified == instrument(old.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n"))
try:
    source.write_text(modified)
    subprocess.run(["cargo", "build", "--release", "--locked", "--bin", "actionc"],
                   check=True, env={**os.environ, "CARGO_TARGET_DIR": str(work / "probe-build")})
finally:
    source.write_bytes(old)


def run(row):
    name = row["case"]
    path = work / "probe" / name
    subprocess.run([work / "probe-build/release/actionc", "--mode", "mir6502", *options(row, "Os"),
                    "-o", path.with_suffix(".xex"), row["source"]], check=True,
                   env={**os.environ, "BRANCH_INVENTORY": str(path.with_suffix(".json"))})
    assert path.with_suffix(".json").exists()
    assert path.with_suffix(".xex").read_bytes() == (work / "images" / (name+".xex")).read_bytes(), name


(work / "probe").mkdir(exist_ok=True)
with ThreadPoolExecutor(4) as pool:
    list(pool.map(run, list(reversed(matrix)) + extras + list(cases())))
