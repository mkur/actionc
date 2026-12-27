"""Recompile the three rotation losses at origins that restore the old procedure entry."""

import os
import subprocess
from concurrent.futures import ThreadPoolExecutor

from compile_images import options, rows, work
from report import rotations, write
from timing import procedures, run


def read(stem, proc):
    text = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    [(lo, hi)] = [(lo, hi) for lo, hi, name in procedures(text) if name == proc]
    return lo, hi, stem.with_suffix(".xex").read_bytes(), text


def pair(sample):
    g, case, name = sample
    proc = "BENCH." + name + ".Run"
    [row] = [r for r in rows if r["case"] == case]
    old = read(work / "base" / g / case, proc)[0]
    new = read(work / "compare" / g / case, proc)[0]
    origin = int(row["origin"], 16)
    shifted = origin + old - new
    [lost] = rotations("base", g, case) - rotations("compare", g, case)
    out = []
    for mode in ("base", "compare"):
        path = "shift-" + mode
        dest = work / path / g / case
        dest.parent.mkdir(parents=True, exist_ok=True)
        args = options(dict(row, origin=hex(shifted)), g)
        with dest.with_suffix(".log").open("w") as stream:
            subprocess.run(
                [
                    work / "probe-bin",
                    "--mode",
                    "mir6502",
                    *args,
                    "--listing",
                    dest.with_suffix(".asm"),
                    "-o",
                    dest.with_suffix(".xex"),
                    row["source"],
                ],
                check=True,
                stderr=stream,
                env=dict(os.environ, SIZE_AUDIT=mode),
            )
        for code, stem in ((mode, work / mode / g / case), (path, dest)):
            lo, hi, xex, text = read(stem, proc)
            rotated = lost in rotations(code, g, case)
            if code == "shift-compare":
                assert lo == old and rotated
            cycles, _ = run(xex, proc, lo, hi, text)
            out.append(
                [
                    g,
                    case,
                    proc,
                    mode,
                    f"{int.from_bytes(xex[2:4], 'little'):04X}",
                    f"{lo:04X}",
                    int(rotated),
                    cycles,
                ]
            )
    return out


if __name__ == "__main__":
    samples = [
        ("O3", "full-cart", "SIEVE1028"),
        ("O3", "nongraphics-standalone", "BSORT"),
        ("O2", "full-standalone", "SIEVE1899"),
    ]
    with ThreadPoolExecutor(3) as pool:
        write(
            "origins.csv",
            "goal case proc mode origin entry rotated cycles",
            [r for group in pool.map(pair, samples) for r in group],
        )
