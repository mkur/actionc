"""Reproduce the direct-home audit in an archived tree patched with probe.patch."""
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

work = Path(sys.argv[1]).resolve()
tree = work / "tree"
bench = tree / "docs/benchmarks"


def rows(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def write(name, columns, data):
    with (work / name).open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(columns.split())
        writer.writerows(data)


cases = rows(bench / "6502-constant-scaling/images.csv")
for runtime in ("cart", "standalone"):
    cases.append(dict(case="tndbg-" + runtime, source="samples/tn/modern/TNDBG.ACT", origin="0x2C00"))
qualified = {r["case"]: r["sha256"] for r in rows(bench / "6502-address-outlining/qualification.csv")}
assert len(cases) == len(qualified) == 32
modes = ("base", "shapes", "scope", "block", "edge")


def output(mode, goal="-Os"):
    return work / ("trial-" + mode + goal)


def compile_image(job):
    row, mode, goal, trace = job
    case = row["case"]
    dest = work / ("trace-" + mode) if trace else output(mode, goal)
    dest.mkdir(exist_ok=True)
    args = ["--runtime", case.split("-")[-1], "--origin", row["origin"], goal]
    if case.startswith("robot-"):
        args += ["--module-path", "samples/mr-robot/practice"]
    env = dict(os.environ, ZP_MODE=mode)
    env.pop("ZP_REPORT", None)
    if trace:
        args += ["--trace-mir6502", dest / case, "--trace-max-bytes", "65536", "--emit-map"]
        with (dest / (case + ".map")).open("wb") as stream:
            subprocess.run([work / "trial/actionc-emit", "--profile", "modern", "--backend",
                            "mir6502", *args, row["source"]], cwd=tree, env=env, check=True, stdout=stream)
    else:
        if goal == "-Os":
            env["ZP_REPORT"] = "1"
        with (dest / (case + ".log")).open("wb") as log:
            subprocess.run([work / "trial/actionc", "--mode", "mir6502", *args, "--listing",
                            dest / (case + ".asm"), "-o", dest / (case + ".xex"), row["source"]],
                           cwd=tree, check=True, env=env, stderr=log)


def load(case, mode, goal="-Os"):
    path = output(mode, goal) / case
    return path.with_suffix(".xex").read_bytes(), path.with_suffix(".asm").read_text().replace("\r\n", "\n")


def changed(row):
    return load(row["case"], "base")[0] != load(row["case"], "edge")[0]


def windows(listing):
    """Enumerate physical four-instruction copies inside procedures, including ABI lanes."""
    routine = None
    recent = []
    for line in listing.splitlines():
        if line.startswith("; ===== "):
            routine = line.split()[3] if line.startswith("; ===== PROC ") else None
            recent.clear()
        if not routine:
            continue
        match = re.match(r"^ +([^;]+); \$([\dA-F]{4}): ((?:[0-9A-F]{2} ?)+)", line)
        if not match:
            continue
        recent = recent[-3:] + [(int(match[2], 16), bytes.fromhex(match[3]), match[1].strip())]
        if len(recent) < 4:
            continue
        a, b, c, d = recent
        if len(a[1]) != 2 or a[1][0] != 0xA5 or b[1] not in (b"\x85\xaa", b"\x85\xac", b"\x85\xae"):
            continue
        home, pair = a[1][1], b[1][1]
        if (home < 255 and c[1] == bytes([0xA5, home + 1]) and d[1] == bytes([0x85, pair + 1])
                and [x[0] - a[0] for x in recent] == [0, 2, 4, 6]):
            yield routine, f"{a[0]:04X}", f"{home:02X}", f"{pair:02X}", a[2].split()[-1]


def buffer(case, image, asm):
    if not case.startswith(("tn-", "tndbg-")):
        return ""
    address = int(asm.split("global_buffer:\n")[1].split("; $")[1][:4], 16)
    at = address - 0x2C00 + 6
    return f"{int.from_bytes(image[at:at+2], 'little'):04X}"


def rebuild(case, mode, image, asm):
    folder = work / "mads"
    folder.mkdir(exist_ok=True)
    path = folder / (case + ".asm")
    obj = path.with_suffix(".xex")
    for ending in ("\n", "\r\n"):
        text = asm.replace("\r\n", "\n").replace("\n", ending)
        assert list(windows(text)) == list(windows(asm))
        assert buffer(case, image, text.replace("\r\n", "\n")) == buffer(case, image, asm)
        path.write_bytes(text.encode())
        obj.unlink(missing_ok=True)
        subprocess.run([os.environ.get("ACTIONC_MADS", "mads"), path, "-s", f"-o:{obj}"], check=True)
        assert obj.read_bytes() == image, (case, mode, repr(ending))


def summarize():
    matrix, sites, counters = [], [], []
    for case in sorted(qualified):
        base, asm = load(case, "base")
        assert hashlib.sha256(base).hexdigest() == qualified[case], case
        edge, final = load(case, "edge")
        counts, sizes = [], []
        for mode in modes:
            image, text = load(case, mode)
            copies = list(windows(text))
            counts.append(len(copies))
            sizes.append(len(image))
            if mode in ("base", "edge"):
                sites.extend([case, mode, *s] for s in copies)
                if edge != base:
                    rebuild(case, mode, image, text)
            assert len(base) - len(image) >= 8 * (counts[0] - counts[-1])
        for goal in ("-O2", "-O3"):
            old, new = load(case, "base", goal)[0], load(case, "edge", goal)[0]
            assert len(old) - len(new) == len(base) - len(edge), (case, goal)
            assert (old == new) == (base == edge), (case, goal)
        matrix.append([case, *sizes, *counts, buffer(case, base, asm), buffer(case, edge, final),
                       hashlib.sha256(edge).hexdigest()])
        if edge == base:
            continue
        for mode, image in (("base", base), ("edge", edge)):
            manifest = json.loads((work / ("trace-" + mode) / case / "manifest.json").read_text())
            assert manifest["output_sizes"]["load_file_bytes"] == len(image)
            counters.append([case, mode, manifest["output_sizes"]["relocations"],
                             *(manifest["work"].get(k, 0) for k in ("materializations",
                               "emission_invocations", "inner_emission_probes", "outline_trials",
                               "loop_layout_trials"))])
    write("images.csv", "case base shapes scope block edge base_copies shapes_copies scope_copies "
          "block_copies edge_copies base_buffer edge_buffer edge_sha256", matrix)
    write("sites.csv", "case mode procedure pc home scratch source", sites)
    write("work.csv", "case mode relocations materializations emissions inner_probes outline_trials "
          "rotation_trials", counters)


if __name__ == "__main__" and "--collect" not in sys.argv:
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(compile_image, ((r, m, g, False) for r in cases for g in ("-Os", "-O2", "-O3")
                                     for m in (modes if g == "-Os" else ("base", "edge")))))
        list(pool.map(compile_image, ((r, m, "-Os", True) for r in cases if changed(r)
                                      for m in ("base", "edge"))))
if __name__ == "__main__":
    summarize()
