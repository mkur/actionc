"""Reassemble SORT capture trials from the cf55f112 direct-parameter measurements."""
import csv
import hashlib
import os
from pathlib import Path
import subprocess
import sys

NUMERIC = [kind + direction for kind in "BCI" for direction in ("Ascend", "Descend")]
TRIALS = {"base": (0, 0), "y4": (0, 4), "x6": (6, 0), "both": (6, 4), "y6": (0, 6)}


def rewrite(text, trial):
    x, y = TRIALS[trial]
    expected = {(n, "STX.Z $A1") for n in NUMERIC[:x]}
    expected.update((n, f"STY.Z param_{n}_j") for n in NUMERIC[:y])
    out, owner, deleted = [], None, []
    for line in text.splitlines():
        if line.startswith("; ===== PROC "):
            owner = line.split()[3]
        elif line.startswith("; ===== END PROC "):
            owner = None
        op = line.split(";", 1)[0].strip()
        if (owner, op) in expected:
            deleted.append((owner, op))
        else:
            out.append(line)
    if sorted(deleted) != sorted(expected):
        raise ValueError(f"{trial} unexpected stores {deleted}")
    return "\n".join(out) + "\n"


def assemble(path, text, entry):
    obj, lab = path.with_suffix(".xex"), path.with_suffix(".lab")
    path.write_bytes(text.encode())
    subprocess.run([os.environ.get("ACTIONC_MADS", "mads"), path, "-s",
                    "-t:" + str(lab), "-o:" + str(obj)], check=True)
    addr, = [int(line.split()[1], 16) for line in lab.read_text().splitlines()
             if line.split()[-1:] == [entry]]
    path.with_suffix(".entry").write_text(str(addr))
    return obj.read_bytes(), addr


def run(base, out):
    ref = Path("docs/benchmarks/6502-capture-observation/matrix.csv")
    with ref.open(newline="") as f:
        hashes = {r["case"]: r["xex_sha256"] for r in csv.DictReader(f)}
    out.mkdir()
    with (out / "images.csv").open("w", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow("case trial stores bytes sha256".split())
        for demo, key, entry in [("dm1", "Sort", "PROC_SORTB"), ("dm2", "Sort2", "PROC_SORTS")]:
            for rt in ("cart", "standalone"):
                case = f"{key}-{rt}"
                src = base / (case + ".asm")
                stock = src.with_suffix(".xex").read_bytes()
                if hashlib.sha256(stock).hexdigest() != hashes[f"sort-{demo}-{rt}"]:
                    raise ValueError(f"{case} baseline mismatch")
                original = src.read_text()
                for trial, counts in TRIALS.items():
                    path = out / trial / src.name
                    path.parent.mkdir(exist_ok=True)
                    lf = rewrite(original, trial)
                    crlf = rewrite(original.replace("\n", "\r\n"), trial)
                    if lf != crlf:
                        raise ValueError(f"{case} {trial} different listing edits")
                    data, addr = assemble(path, lf, entry)
                    if (data, addr) != assemble(path, crlf.replace("\n", "\r\n"), entry):
                        raise ValueError(f"{case} {trial} different assembly")
                    if (trial == "base" and data != stock) or len(stock) - len(data) != 2 * sum(counts):
                        raise ValueError(f"{case} {trial} unexpected image")
                    w.writerow([case, trial, sum(counts), len(data), hashlib.sha256(data).hexdigest()])


if __name__ == "__main__":
    run(*map(Path, sys.argv[1:]))
