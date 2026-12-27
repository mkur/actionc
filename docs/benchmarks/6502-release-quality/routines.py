"""Extract and byte-check the inspected instruction ranges from the linked listings."""
from hashlib import sha256
import json
from pathlib import Path
import re
import sys

from matrix import HERE, cases, read, write

# Each interval is half open and tied to the image hashes below.
SELECTION = """
Os tn-cart 3ED1 3EDB row-read
O2 tn-cart 3F91 3FA2 row-read
Os tn-cart 4E4F 4E5A row-pointer
Os tn-cart 40C1 40C4 panel-pointer
Os tn-cart 4176 418C column-scale
Os tn-cart 4747 475D copy-capacity
Os tn-cart 4DF3 4E00 buffer-copy
O2 tn-cart 48E0 48E7 column-call
Os tn-cart 4732 4735 shared-column-call
Os tn-cart 4DD4 4DDB shared-column-tail
Os tn-cart 3334 333C read-tail
Os tn-cart 3341 3349 write-tail
Os tndbg-cart 4176 4180 row-read
Os tndbg-cart 58A1 58AC row-pointer
Os tndbg-cart 41F7 4201 panel-counter
Os tndbg-cart 502B 5041 copy-capacity
O2 robot-standalone 3721 3738 unpack-offset
O2 robot-standalone 3D17 3D21 actor-scale
O2 robot-standalone 4813 4840 walk-argument
O2 robot-standalone 4465 4479 support-above
O2 robot-standalone 4ED2 4EEA row-address
O2 robot-standalone 4EFA 4F09 pixel-test
O2 robot-standalone 57E6 57EB bounce-test
O2 sort-dm1-cart 333D 334E left-scan
O2 sort-dm1-cart 317F 318B swap-capture
O2 sort-dm1-cart 3126 313D swap-rebuild
O2 sort-dm2-cart 3399 33A4 compare-entry
O2 sort-dm2-cart 33E3 33E8 string-tail
O2 allocate-cart 301A 302E head-load
O2 allocate-cart 303F 304C size-test
O2 allocate-standalone 3073 3088 size-test
O2 allocate-cart 3054 3067 next-link
O2 allocate-cart 3122 3136 free-head
O2 boing-cart 44BD 44C6 copy-loop
O2 lander-cart 33FD 340A xor-loop
O2 lander-standalone 3454 3461 xor-loop
O2 plasma-cart 30C6 30F0 page-pointers
O2 plasma-cart 3281 3291 list-write
O2 bobs-standalone 8628 863E shift-mask
Os bobs-standalone 8639 864D shift-mask
Os bobs-standalone 901E 9029 target-index
Os bobs-standalone 9029 9034 carry-shift
O2 bobs-standalone 8A7A 8A81 stamp-call
O2 bobs-standalone 8A27 8A37 variant
O2 bobs-standalone 89B8 89CA composite-loop
O2 circle-dm1-cart 3039 303E colour
O2 circle-dm1-cart 303E 305E double-y
O2 circle-dm1-cart 309E 30B5 first-point
O2 circle-dm2-cart 314A 314D plot-call
O2 circle-dm2-standalone 3193 3196 plot-call
O2 circle-dm2-standalone 351E 3529 plot-runtime
O2 kalscope-cart 55BD 55CB row-table
O2 kalscope-cart 55DE 55E6 set-bit
O2 kalscope-cart 560C 5614 clear-bit
O2 bench-cart 2FD4 2FD9 sort-latch
O2 bench-cart 2ECE 2EDD mark-address
O2 bench-cart 2F70 2F7F mark-address
"""


def workloads(case):
    if case == "robot-standalone":
        return ["practice-false", "practice-true"]
    if case.startswith(("boing-", "lander-")):
        name, rt = case.split("-")
        return [f"{name}.act-{rt}-{p}" for p in ("first", "updates")]
    if case.startswith("sort-dm"):
        return ["Sort-cart-0", "Sort-cart-1"] if "dm1" in case else ["Sort2-cart-0"]
    return []


def extract(stem, lo, hi, digest):
    data = stem.with_suffix(".xex").read_bytes()
    assert sha256(data).hexdigest() == digest
    base = int.from_bytes(data[2:4], "little")
    listing = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    code, ops = bytearray(), []
    for line in listing.splitlines():
        m = re.match(r"^        (.+?) +; \$(\w{4}): ((?:[0-9A-F]{2} ?)+)", line)
        if m and lo <= int(m[2], 16) < hi:
            assert int(m[2], 16) == lo + len(code)
            code.extend(bytes.fromhex(m[3]))
            ops.append(m[1])
    assert len(code) == hi - lo and code == data[6 + lo - base:6 + hi - base], stem
    return code.hex(" ").upper(), " / ".join(ops)


def main(work):
    cases(work)
    visits = json.loads((work / "visits.json").read_text())
    hashes = {(r["case"], r["goal"]): r["sha256"] for r in read(HERE / "images.csv")}
    for r in read(work / "builds.csv"):
        if r["goal"] != "default":
            assert hashes[r["case"], r["goal"]] == r["sha256"]
    procs = read(HERE / "procedures.csv")
    results = []
    for line in SELECTION.strip().splitlines():
        goal, case, a, b, label = line.split()
        lo, hi = int(a, 16), int(b, 16)
        p, = [r for r in procs if r["case"] == case and r[goal + "_start"]
              and (start := int(r[goal + "_start"][1:], 16)) <= lo < hi <= start + int(r[goal + "_bytes"])]
        raw, ops = extract(work / goal / case, lo, hi, hashes[case, goal])
        if label in ("copy-loop", "xor-loop", "composite-loop"):
            code = bytes.fromhex(raw)
            assert code[-2] in (0x90, 0xd0)
            assert hi + int.from_bytes(code[-1:], "little", signed=True) == lo
        row = dict(case=case, goal=goal, procedure=p["procedure"], procedure_start=p[goal + "_start"],
                   procedure_bytes=p[goal + "_bytes"], sequence=label,
                   start="$" + a, end_excl="$" + b, bytes=hi - lo)
        for i in (1, 2):
            row[f"workload_{i}"] = row[f"visits_{i}"] = ""
        for i, key in enumerate(workloads(case), 1):
            assert goal == "O2"
            row[f"workload_{i}"] = key
            row[f"visits_{i}"] = visits[key].get(a, 0)
        results.append(dict(row, hex=raw, instructions=ops))
    write(work / "routines.csv", results)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
