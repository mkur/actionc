"""Install a temporary diagnostic only in a disposable compiler tree and check its images."""
import os
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess

from collect_images import matrix, extras, cases, work, options, images

assert Path.cwd().resolve() == work / "tree" and not Path(".git").exists()
source = Path("src/mir6502/outline.rs")
needle = "    if control.outline_proof.is_none() {"
original = source.read_bytes()
code = original.decode().replace("\r\n", "\n")
assert code.count(needle) == 1 and "audit_words" not in code
probe = Path(__file__).with_suffix(".rs").read_text()
try:
    source.write_text(code.replace(needle, "    audit_words(&control, nir);\n" + needle) + "\n" + probe)
    subprocess.run(["cargo", "build", "--release", "--locked", "--bin", "actionc"], check=True,
                   env={**os.environ, "CARGO_TARGET_DIR": str(work / "probe-build")})
finally:
    source.write_bytes(original)


def run(row):
    name = row["case"]
    path = work / "probe" / name
    with path.with_suffix(".log").open("wb") as stream:
        subprocess.run([work / "probe-build/release/actionc", "--mode", "mir6502", *options(row, "Os"),
                        "-o", path.with_suffix(".xex"), row["source"]], stderr=stream, check=True)
    assert path.with_suffix(".xex").read_bytes() == (images / (name + ".xex")).read_bytes(), name


(work / "probe").mkdir(exist_ok=True)
with ThreadPoolExecutor(4) as pool:
    list(pool.map(run, list(reversed(matrix)) + extras + list(cases())))
