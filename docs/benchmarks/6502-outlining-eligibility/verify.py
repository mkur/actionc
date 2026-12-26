"""Reassemble shortlist listings at their origin and after a $200 move."""
from concurrent.futures import ThreadPoolExecutor
import csv
import os
from pathlib import Path
import subprocess
import sys
import tempfile

out, compiler, baseline = (Path(s).resolve() for s in sys.argv[1:4])
folder = out / "shortlist" / "final-Os"
with Path("docs/benchmarks/6502-constant-scaling/images.csv").open(newline="") as stream:
    cases = {r["case"]: r for r in csv.DictReader(stream)}
for runtime in ("cart", "standalone"):
    cases[f"tndbg-{runtime}"] = dict(source="samples/tn/modern/TNDBG.ACT", origin="0x2C00")


def check(case):
    src = cases[case]
    old = int(src["origin"], 16)
    new = old + 512
    actual = (folder / (case + ".xex")).read_bytes()
    assert actual == (out / case / "shortlist.xex").read_bytes()
    if actual == (out / case / "release.xex").read_bytes():
        return
    with tempfile.TemporaryDirectory() as work:
        asm, built, other, listing = (Path(work) / p for p in ("in.asm", "out.xex", "other.xex", "other.asm"))

        def compile_at_new(binary):
            extra = ["--module-path", "samples/mr-robot/practice"] if case.startswith("robot-") else []
            env = dict(os.environ, OUTLINE_FORCE="shortlist")
            env.pop("OUTLINE_STUDY", None)
            subprocess.run([binary, "--mode", "mir6502", "-Os", "--runtime", case.rsplit("-", 1)[1],
                            "--origin", hex(new), *extra, "--listing", listing, "-o", other, src["source"]],
                           check=True, env=env)
            return other.read_bytes()

        def assemble(path, origin, target, expected):
            normalized = path.read_bytes().decode().replace("\r\n", "\n")
            statuses = []
            for eol in ("\n", "\r\n"):
                text = normalized.replace("\n", eol).replace("\r\n", "\n")
                marker = f"ACTIONC_ORIGIN = ${origin:04X}\n"
                assert text.count(marker) == 1
                moved = text.replace(marker, f"ACTIONC_ORIGIN = ${target:04X}\n")
                asm.write_bytes(moved.replace("\n", eol).encode())
                built.unlink(missing_ok=True)
                mads = subprocess.run(["mads", asm, "-s", "-o:" + str(built)], capture_output=True)
                if mads.returncode:
                    assert b"Branch out of range" in mads.stdout + mads.stderr, (case, mads)
                    statuses.append("branch range error")
                else:
                    statuses.append("match" if built.read_bytes() == expected else "mismatch")
            assert statuses[0] == statuses[1], case
            return statuses[0]

        src_listing = folder / (case + ".asm")
        assert assemble(src_listing, old, old, actual) == "match", case
        relocated = compile_at_new(compiler)
        assert assemble(listing, new, new, relocated) == "match", case
        result = assemble(src_listing, old, new, relocated)
        if result != "match":
            control = compile_at_new(baseline)
            assert assemble(out / case / "control.asm", old, new, control) == result, case
        print(case, "both fresh listings match, moved listing", result, flush=True)
        return case, result


with ThreadPoolExecutor(4) as pool:
    checked = dict(x for x in pool.map(check, cases) if x)
print(len(checked), "changed images,", {k: v for k, v in checked.items() if v != "match"})
