"""Reassemble the SORT register experiments from stock listings at the audited revision."""
import csv
import hashlib
import os
from pathlib import Path
import subprocess
import sys


def rewrite(listing, trial, runtime):
    """Edit only the dispatch and comparison routines. The result is a measurement control."""
    output = []
    owner = ""
    edits = {}
    for line in listing.splitlines():
        if line.startswith("; ===== PROC "):
            owner = line.split()[3]
            edits[owner] = 0
        if line.startswith("; ===== END PROC "):
            owner = ""
        op = line.split(";", 1)[0].strip()
        new = op
        if trial in ("xy", "regs", "regs4") and owner in ("Compare", "Swap"):
            if op in ("STX.Z $E1", "LDX.Z $E1", f"STY.Z param_{owner}_j", f"LDY.Z param_{owner}_j"):
                new = None
            if trial == "regs4" and runtime == "standalone" and owner == "Swap":
                if op in ("LDA.Z $A3", "STA.Z $E3", "LDA.Z $E3", "STA.Z $A3"):
                    new = None
        if trial in ("leaf", "regs", "regs4"):
            if owner in ("BAscend", "BDescend"):
                # The two later STA instructions deliver the result in $A0.
                if op == f"STA.Z param_{owner}_i" and edits[owner] == 0:
                    new = None
                if op in ("STX.Z $A1", f"STY.Z param_{owner}_j", f"LDA.Z param_{owner}_i"):
                    new = None
                if op == "LDA.Z $A1":
                    new = "TXA"
                if op == f"LDA.Z param_{owner}_j":
                    new = "TYA"
            if owner in ("SAscend", "SDescend"):
                if op in (f"STA.Z param_{owner}_i", "STX.Z $E1", "LDA.Z $A3",
                          "STA.Z $E3", f"LDA.Z param_{owner}_i"):
                    new = None
                if op == "LDA.Z $E1":
                    new = "TXA"
                if op == "LDA.Z $E3":
                    new = "LDA.Z $A3"
        if new == op:
            output.append(line)
        else:
            edits[owner] += 1
            if new:
                output.append("        " + new)

    expected = {}
    if trial in ("xy", "regs", "regs4"):
        extra = trial == "regs4" and runtime == "standalone"
        expected.update(Compare=18, Swap=16 if extra else 8)
    if trial in ("leaf", "regs", "regs4"):
        expected.update(BAscend=6, BDescend=6, SAscend=7, SDescend=7)
    if {n: count for n, count in edits.items() if count} != expected:
        raise ValueError(f"Unexpected listing for {trial} {runtime}")
    return "\n".join(output) + "\n"


def reproduce(compiler, dest):
    with Path(__file__).with_name("matrix.csv").open(newline="") as stream:
        hashes = {(r["demo"], r["runtime"], r["trial"]): r["sha256"]
                  for r in csv.DictReader(stream)}
    dest.mkdir()
    mads = os.environ.get("ACTIONC_MADS", "mads")
    for demo, key, symbol in [("DM1", "Sort", "PROC_SORTB"), ("DM2", "Sort2", "PROC_SORTS")]:
        for runtime in ["cart", "standalone"]:
            case = f"{key}-{runtime}"
            listing = dest / (case + ".asm")
            image = listing.with_suffix(".xex")
            subprocess.run([compiler, "--mode", "mir6502", "--origin", "0x3000",
                            "--runtime", runtime, "--listing", listing, "-o", image,
                            "samples/toolkit/modern/SORT." + demo], check=True)
            data = image.read_bytes()
            if hashlib.sha256(data).hexdigest() != hashes[demo, runtime, "base"]:
                raise ValueError(f"Different baseline for {case}")
            lf = listing.read_text()
            for trial in ["base", "xy", "leaf", "regs", "regs4"]:
                folder = dest / trial
                folder.mkdir(exist_ok=True)
                asm = folder / listing.name
                text = rewrite(lf, trial, runtime)
                if text != rewrite(lf.replace("\n", "\r\n"), trial, runtime):
                    raise ValueError(f"Line endings changed the edit for {case}")
                asm.write_text(text)
                lab = asm.with_suffix(".lab")
                obj = asm.with_suffix(".xex")
                subprocess.run([mads, asm, "-t:" + str(lab), "-o:" + str(obj), "-s"], check=True)
                if hashlib.sha256(obj.read_bytes()).hexdigest() != hashes[demo, runtime, trial]:
                    raise ValueError(f"Different assembly result for {case} {trial}")
                entry, = [int(line.split()[1], 16) for line in lab.read_text().splitlines()
                          if line.split()[-1:] == [symbol]]
                asm.with_suffix(".entry").write_text(str(entry))
                print(case, trial, obj.stat().st_size)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("Pass a release actionc executable and a fresh output directory")
    os.environ.pop("ACTIONC_MIR6502_PEEPHOLES", None)
    reproduce(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
