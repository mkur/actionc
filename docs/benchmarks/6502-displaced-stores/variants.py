"""Measure corrected source loops in disposable copies of both TN programs."""

import os
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

work = Path(sys.argv[1]).resolve()
source = Path("samples/tn/modern")
old = """FOR i = 3 to j DO
                 s(i-2) = fname(i)
              OD"""
variants = {
    "named": """FOR i = 1 TO nameLen DO
                 s(i) = fname(i+2)
              OD""",
    "namedmove": """IF nameLen THEN
                 MovePage(s+1, fname+3, nameLen)
              FI""",
    "compact": """IF j THEN
                 MovePage(s+1, fname+3, j)
              FI""",
    "count": """FOR i = 1 TO j DO
                 s(i) = fname(i+2)
              OD""",
    "bound": old.replace("to j", "TO j-1"),
    "direct": """FOR i = 1 TO j-3 DO
                 s(i) = fname(i+2)
              OD""",
    "length": """FOR i = 1 TO s(0) DO
                 s(i) = fname(i+2)
              OD""",
    "move": """IF j>3 THEN
                 MovePage(s+1, fname+3, j-3)
              FI""",
}


def edit(raw, mode, replacement):
    text = raw.decode().replace("\r\n", "\n")
    assert text.count(old) == 1
    if mode in ("count", "compact", "named", "namedmove"):
        var = "nameLen" if mode.startswith("named") else "j"
        changes = [
            ("j = Instr( fname, '. )", var + " = Instr( fname, '. ) - 3"),
            ("s(0) = j - 3", "s(0) = " + var),
        ]
        if var == "nameLen":
            changes.append(
                (
                    " CommandKind command\n BYTE d\n",
                    " CommandKind command\n BYTE d, nameLen\n",
                )
            )
        for before, after in changes:
            assert text.count(before) == 1
            text = text.replace(before, after)
    return text.replace(old, replacement)


def compile_one(job):
    mode, name, runtime = job
    folder = work / mode
    stem = folder / (name.lower() + "-" + runtime)
    env = dict(os.environ)
    if mode in ("count", "bound"):
        env["BRANCH_INVENTORY"] = str(stem.with_suffix(".json"))
    subprocess.run(
        [
            work / "cargo/release/actionc",
            "--mode",
            "mir6502",
            "--runtime",
            runtime,
            "--origin",
            "0x2C00",
            "-Os",
            "--listing",
            stem.with_suffix(".asm"),
            "-o",
            stem.with_suffix(".xex"),
            folder / (name + ".ACT"),
        ],
        env=env,
        check=True,
    )
    print(mode, stem.name, stem.with_suffix(".xex").stat().st_size, flush=True)


jobs = []
for mode, replacement in variants.items():
    if sys.argv[2:] and mode not in sys.argv[2:]:
        continue
    folder = work / mode
    folder.mkdir(exist_ok=True)
    shutil.copyfile(source / "LIB.ACT", folder / "LIB.ACT")
    for name in ("TN", "TNDBG"):
        file = name + ".ACT"
        raw = (source / file).read_bytes().replace(b"\r\n", b"\n")
        text = edit(raw, mode, replacement)
        assert text == edit(raw.replace(b"\n", b"\r\n"), mode, replacement)
        (folder / file).write_text(text)
        jobs.extend((mode, name, rt) for rt in ("cart", "standalone"))
with ThreadPoolExecutor(4) as pool:
    list(pool.map(compile_one, jobs))
