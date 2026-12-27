"""Measure current compatibility kernels, native peers and the three placement controls."""
from hashlib import sha256
from itertools import islice
from multiprocessing import Pool
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys

from matrix import BENCH, COMPILER, GOALS, HERE, cases, read, write
from vm import compile_vm

LOOPS = BENCH / "6502-loop-layout"
sys.path.insert(0, str(LOOPS))
from audit import entries, kernels
from check_cycles import check


def build_peers(out):
    root = Path(os.environ.get("MP_ROOT", Path.home() / "atari/Mad-Pascal")).resolve()
    for goal in ("Os", "O3"):
        obj = out / goal / "loops.xex"
        obj.parent.mkdir(exist_ok=True)
        subprocess.run([os.environ.get("OSCAR64", "oscar64"), "-n", "-tm=atari", "-" + goal,
                        "-g", f"-o={obj}", LOOPS / "loops.c"], check=True)
    mp = out / "mp"
    mp.mkdir(exist_ok=True)
    shutil.copyfile(LOOPS / "loops.pas", mp / "loops.pas")
    subprocess.run(["mp", "loops.pas", f"-ipath:{root}/lib", f"-ipath:{root}/blibs"], cwd=mp, check=True)
    subprocess.run(["mads", "loops.a65", "-x", f"-i:{root}/base", "-l:loops.lst",
                    "-t:loops.lab", "-o:loops.xex"], cwd=mp, check=True)
    # Only the six native entries precede audit.py's historical Action! experiments.
    for line in islice(entries(out), 6):
        tag, kernel, path, lo, hi = line.strip().split("\t")
        assert tag in ("mp", "oscar")
        yield tag, kernel, Path(path), int(lo, 16), int(hi, 16)


def linked(stem, kernel, runtime):
    listing = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    (lo, hi), = re.findall(rf"^; ===== PROC BENCH\.{kernel}\.Run \$(\w+)\.\.\$(\w+)", listing, re.M)
    return runtime, kernel, stem.with_suffix(".xex"), int(lo, 16), int(hi, 16)


def shifted(out, case, goal, origin):
    stem = out / f'{case["case"]}-{goal}-{origin}'
    args = shlex.split(case[goal])
    for flag, value in (("--origin", "0x" + origin), ("--listing", stem.with_suffix(".asm")),
                        ("-o", stem.with_suffix(".xex"))):
        args[args.index(flag) + 1] = value
    subprocess.run([COMPILER, *args], check=True)
    return stem


def measure(work, out, jobs):
    # The runner takes one direct entry per line and creates a fresh VM for each.
    exe = out / "measure"
    compile_vm(work, LOOPS / "measure.rs", exe)
    lines = [f"{tag}\t{k}\t{obj}\t{lo:04X}\t{hi:04X}" for tag, k, obj, lo, hi in jobs]
    raw = subprocess.check_output([exe], input="\n".join(lines) + "\n", text=True)
    rows = []
    for job, result in zip(jobs, raw.splitlines(), strict=True):
        tag, k, obj, lo, hi = job
        fields = result.split(",")
        assert fields[:4] == [tag, k, f"{lo:04X}", str(hi - lo)]
        data = obj.read_bytes()
        origin = int.from_bytes(data[2:4], "little")
        assert origin <= lo < hi <= origin + len(data) - 12
        total, local, page, corrected, peak, writes, empty = map(int, fields[4:11])
        assert local + page == corrected and total >= local
        rows.append(dict(build=tag, kernel=k, origin=f"${origin:04X}", start=f"${lo:04X}",
                         bytes=hi - lo, vm_total=total, vm_local=local, helper_vm_cycles=total - local,
                         branch_page_cycles=page, local_model=corrected, max_jmp_hits=peak,
                         array_writes=writes, empty_mark_entries=empty, sha256=sha256(data).hexdigest()))
    with Pool(3) as pool:
        pool.map(check, zip(lines, rows), chunksize=1)
    return rows


def main(work):
    matrix = {c["case"]: c for c in cases(work)}
    images = {(r["case"], r["goal"]): r["sha256"] for r in read(HERE / "images.csv")}
    cycles = {(r["case"], r["goal"], r["procedure"]): r for r in read(HERE / "cycles.csv")}
    out = work / "native"
    out.mkdir(exist_ok=True)
    jobs = list(build_peers(out))
    assert len(jobs) == 6
    keys = [("loops", "Os=O3" if tag == "oscar" else "default") for tag, *_ in jobs]
    for rt in ("cart", "standalone"):
        name = "bench-" + rt
        for g in GOALS:
            for k in kernels:
                jobs.append(linked(work / g / name, k, rt))
                keys.append((name, g))
    n = len(keys)
    history = read(BENCH / "6502-size-only/origins.csv")
    controls = [r for r in history if r["mode"] == "compare" and r["origin"] != "2000"]
    assert len(controls) == 3
    for old in controls:
        name, k = old["case"], old["proc"].split(".")[1]
        for g in ("O2", "O3"):
            for stem in (work / g / name, shifted(out, matrix[name], g, old["origin"])):
                jobs.append(linked(stem, k, matrix[name]["runtime"]))
                keys.append((name, g))
    results = measure(work, out, jobs)
    published = {(r["build"], r["kernel"]): r for r in read(LOOPS / "results.csv")}
    rows = []
    for (name, g), result in zip(keys, results, strict=True):
        row = dict(case=name, goal=g, **result)
        k = row["kernel"]
        if name == "loops":
            prior = published[row["build"], k]
            assert row["start"] == "$" + prior["start"]
            for field in ("bytes", "vm_total", "vm_local", "branch_page_cycles", "local_model",
                          "max_jmp_hits", "array_writes", "empty_mark_entries"):
                assert str(row[field]) == prior[field], (k, field)
        elif row["origin"] == "$2000":
            prior = cycles[name, g, f"BENCH.{k}.Run"]
            assert row["sha256"] == images[name, g]
            assert (row["local_model"], row["branch_page_cycles"]) == (
                int(prior["cycles"]), int(prior["branch_page_cycles"]))
        rows.append(row)
    for r, (_, _, obj, lo, hi) in zip(rows[n:], jobs[n:], strict=True):
        # Inspect the inner test itself. A rotated sieve may still jump 81,920
        # times in the outer scan. The hottest JMP need not be the marking loop.
        start = 6 + lo - int(r["origin"][1:], 16)
        code = obj.read_bytes()[start:start + hi - lo]
        if r["kernel"] == "BSORT":
            test, = re.finditer(rb"\xe0\xfe[\xb0\x90](.)", code, re.S)
            body = code.index(b"\xbd\x01\x80")
        else:
            # Last high-byte bound in these listings is the marking test.
            test = list(re.finditer(rb"\xa9\x1f\xc5.\xb0(.)", code, re.S))[-1]
            body = code.index(b"\x91\xac")
        delta = int.from_bytes(test[1], "little", signed=True)
        r["test_pc"] = f"${lo + test.end() - 2:04X}"
        r["target"] = f"${lo + test.end() + delta:04X}"
        assert (delta < 0) == (test.start() > body)
        r["rotated"] = int(delta < 0)
        peak = r["max_jmp_hits"]
        trips = 64516 if r["kernel"] == "BSORT" else r["array_writes"]
        assert peak < trips if r["rotated"] else peak == trips
        matches = [h for h in history if h["mode"] == "compare" and h["case"] == r["case"]
                   and h["goal"] == r["goal"] and "$" + h["origin"] == r["origin"]]
        if matches:
            h, = matches
            assert (r["start"], r["rotated"], r["local_model"]) == (
                "$" + h["entry"], int(h["rotated"]), int(h["cycles"]))
    assert n == 24 and len(rows) == 36
    write(work / "peers.csv", rows[:n])
    write(work / "rotations.csv", rows[n:])


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
