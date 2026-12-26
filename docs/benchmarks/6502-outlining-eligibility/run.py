"""Run from an archive of 10ed5125 with a release control or diagnostic actionc."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import csv
import os
import subprocess
import sys

binary, out = (Path(s).resolve() for s in sys.argv[1:3])
bench = Path("docs/benchmarks")
cases = {r["case"]: r for r in csv.DictReader((bench / "6502-constant-scaling/images.csv").open())}
for runtime in ("cart", "standalone"):
    cases[f"tndbg-{runtime}"] = dict(source="samples/tn/modern/TNDBG.ACT", origin="0x2C00")
baseline = {r["case"]: r for r in csv.DictReader((bench / "6502-generalized-outlining/images.csv").open())}
assert cases.keys() == baseline.keys() and len(cases) == 32


def run(case):
    row = cases[case]
    path = out / case
    mode = os.environ.get("CHECK_VARIANT")
    env = os.environ.copy()
    env.pop("OUTLINE_FORCE", None)
    if mode:
        env.pop("OUTLINE_STUDY", None)
        env["OUTLINE_FORCE"] = mode
        expected = (path / (mode + ".xex")).read_bytes()
        path = out / mode / "final-Os"
        (path.parent / "base-Os").mkdir(parents=True, exist_ok=True)
        (path.parent / "base-Os" / (case + ".xex")).write_bytes((out / case / "release.xex").read_bytes())
        name = case
    else:
        env["OUTLINE_STUDY"] = str(path)
        name = "control"
    path.mkdir(parents=True, exist_ok=True)
    options = ["--module-path", "samples/mr-robot/practice"] if case.startswith("robot-") else []
    subprocess.run([binary, "--mode", "mir6502", "-Os", "--runtime", case.rsplit("-", 1)[1],
                    "--origin", row["origin"], *options, "--listing", path / (name + ".asm"),
                    "-o", path / (name + ".xex"), row["source"]], env=env, check=True)
    data = (path / (name + ".xex")).read_bytes()
    digest = sha256(data).hexdigest()
    if mode:
        assert data == expected, case
    else:
        assert digest == baseline[case]["final_sha256"], case
    print(case, digest[:12], flush=True)


with ThreadPoolExecutor(4) as pool:
    list(pool.map(run, sys.argv[3:] or cases))
