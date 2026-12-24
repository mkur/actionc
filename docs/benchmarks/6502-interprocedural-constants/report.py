"""Run from the detached checkout after the probes and VM tests."""
import csv
from hashlib import sha256
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def previous(name):
    with (Path("docs/benchmarks/6502-caller-aware-captures") / name).open(newline="") as src:
        return list(csv.DictReader(src))


def check_listing(stem, data):
    text = stem.with_suffix(".lst").read_text()
    with tempfile.TemporaryDirectory() as work:
        path = Path(work) / "trial.asm"
        obj = path.with_suffix(".xex")
        for ending in ("\n", "\r\n"):
            path.write_bytes(text.replace("\n", ending).encode())
            obj.unlink(missing_ok=True)
            subprocess.run([os.environ.get("ACTIONC_MADS", "mads"), path, "-s",
                            "-o:" + str(obj)], check=True)
            if obj.read_bytes() != data:
                raise ValueError(f"{stem} failed reassembly")


def report(root):
    images = {r["case"]: r["sha256"] for r in previous("production.csv")}
    clocks = {(r["case"], r["order"]): int(r["cycles"])
              for r in previous("cycles.csv") if r["trial"] == "both"}
    result = []
    for trial in ["base", "fold", "prune", "direct"]:
        folder = root / trial
        log = (folder / "timing.log").read_text()
        matches = re.findall(r"(Sort2?-(?:cart|standalone)) ([01]) (\d+)", log)
        if len(matches) != len(clocks) or {(c, o) for c, o, _ in matches} != clocks.keys():
            raise ValueError(f"{trial} incomplete VM clocks")
        for case in sorted({c for c, _ in clocks}):
            stem = folder / case
            data = stem.with_suffix(".xex").read_bytes()
            digest = sha256(data).hexdigest()
            check_listing(stem, data)
            ranges = stem.with_suffix(".routines").read_text().splitlines()
            elapsed = {o: int(n) for c, o, n in matches if c == case}
            saved = sum(clocks[case, o] - n for o, n in elapsed.items())
            if trial == "base" and (digest != images[case] or any(
                    clocks[case, o] != n for o, n in elapsed.items())):
                raise ValueError(f"{case} baseline mismatch")
            result.append([trial, case, len(data), len(ranges), elapsed["0"],
                           elapsed.get("1", ""), sum(elapsed.values()), saved, digest])
    with (root / "images.csv").open("w", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow("trial case xex_bytes routines ascending descending total_cycles saved_cycles sha256".split())
        writer.writerows(result)


if __name__ == "__main__":
    report(Path(sys.argv[1]))
