"""Static leads in the constant-scaling matrix. These tests do not establish loop legality."""
import csv
import hashlib
from pathlib import Path
import re
import sys


def procedures(text):
    for proc in text.split("; ===== PROC ")[1:]:
        ins = {}
        for op, pc, raw in re.findall(r"^        (\S+.*?)\s+; \$([\dA-F]{4}): ([A-F\d ]+)",
                                      proc.split("; ===== END PROC")[0], re.M):
            ins[int(pc, 16)] = (op, bytes.fromhex(raw))
        yield proc.split()[0], ins


def scan(text):
    backward = zero = reload = 0
    sites = []
    for name, ins in procedures(text):
        ops = [op for op, raw in ins.values()]
        positions = {pc: n for n, pc in enumerate(ins)}
        for i, (pc, (op, raw)) in enumerate(ins.items()):
            if op.startswith("JMP.A loc_"):
                to = int.from_bytes(raw[1:], "little")
                if to >= pc or to not in ins:
                    continue
                backward += 1
                j = positions[to]
                if pc + 3 - to <= 127 and re.match(
                    r"^(?:LD[AXY]\S* \S+\n)?(?:CMP|CPX|CPY)\S* \S+\nB(?:CC|CS|NE|EQ) ",
                    "\n".join(ops[j:j+3]),
                ):
                    sites.append(f"{name}@{pc:04X}")
            if i >= 3:
                a, b, c, d = ops[i-3:i+1]
                if a == c == "LDA #$00" and b == "STA.Z $AC" and d == "STA ($AC),Y":
                    zero += 1
                if (a == d and a.startswith("LDA.A ") and a.endswith((",X", ",Y"))
                        and b.startswith("CMP.A ") and c.startswith(("BCC ", "BCS "))):
                    reload += 1
    return backward, len(sites), zero, reload, " ".join(sites)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O")
    matrix = Path(__file__).resolve().parent.parent / "6502-constant-scaling/images.csv"
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow("case,backward,short_compare,repeat_zero,compare_reload,sites".split(","))
    with matrix.open(newline="") as f:
        for row in csv.DictReader(f):
            stem = Path(sys.argv[1]) / row["case"]
            assert hashlib.sha256(stem.with_suffix(".xex").read_bytes()).hexdigest() == row["final_sha256"]
            output.writerow((row["case"], *scan(stem.with_suffix(".asm").read_text())))
