"""Reassemble the release matrix and check relocations of the selected layout."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
from types import SimpleNamespace

from freeze import HERE, REVISION
from matrix import BENCH, GOALS, cases


def instrument(source, hook):
    code = source.replace("\r\n", "\n")
    needle = "    Ok(selected.output)"
    assert code.count(needle) == 1
    return code.replace(needle, "    audit_branches(&selected);\n" + needle) + "\n" + hook


def observer(work):
    # Use the existing read-only branch inventory hook in a second disposable
    # archive. Keep the clean compiler and its entire source tree unchanged.
    target = work / "listing-build"
    with tempfile.TemporaryDirectory(dir=work) as directory:
        with tempfile.TemporaryFile(dir=work) as archive:
            subprocess.run(["git", "-C", HERE.parents[2], "archive", REVISION], stdout=archive, check=True)
            archive.seek(0)
            subprocess.run(["tar", "-xf", "-", "-C", directory], stdin=archive, check=True)
        source = Path(directory) / "src/mir6502/mod.rs"
        hook = (BENCH / "6502-branch-destinations/probe.rs").read_text()
        lf = source.read_text()
        modified = instrument(lf, hook)
        assert modified == instrument(lf.replace("\n", "\r\n"), hook)
        source.write_text(modified)
        subprocess.run(["cargo", "build", "--release", "--locked", "--bin", "actionc",
                        "--target-dir", target], cwd=directory, check=True)
    return target / "release/actionc"


def check(job):
    work, binary, row, goal = job
    case = row["case"]
    source = work / goal / case
    xex = source.with_suffix(".xex").read_bytes()
    text = source.with_suffix(".asm").read_text()
    with tempfile.TemporaryDirectory(dir=work) as directory:
        tmp = Path(directory)
        args = shlex.split(row[goal])
        args[args.index("-o") + 1] = tmp / "control.xex"
        args[args.index("--listing") + 1] = tmp / "control.asm"
        info = tmp / "layout.json"
        subprocess.run([binary, *args], env={**os.environ, "BRANCH_INVENTORY": str(info)},
                       check=True, stderr=subprocess.PIPE)
        assert (tmp / "control.xex").read_bytes() == xex, source
        assert (tmp / "control.asm").read_text() == text, source
        data = json.loads(info.read_bytes())
        origin = int(row["origin"], 0)
        assert origin == data["origin"] and bytes(data["bytes"]) == xex[6:-6], source
        fix = {a: (t, d, k) for a, _, t, d, k in data["fixups"]}
        assert len(fix) == len(data["fixups"])
        image = SimpleNamespace(xex=xex, code=xex[6:-6], origin=origin, fix=fix)
        definition = f"ACTIONC_ORIGIN = ${origin:04X}"
        assert text.count(definition) == 1
        for delta in (0, 0x20, 0x200):
            listing = text.replace(definition, f"ACTIONC_ORIGIN = ${origin+delta:04X}")
            expected = relocated(image, {}, origin + delta)
            if delta == 0:
                assert expected == xex
            for newline in ("\n", "\r\n"):
                actual, _ = assemble(tmp / "check", listing, newline)
                assert actual == expected, (case, goal, delta, newline)
        print(goal, case, len(fix), flush=True)


if __name__ == "__main__":
    work = Path(sys.argv[1]).resolve()
    inputs = cases(work)
    sys.path.insert(0, str(BENCH / "6502-branch-destinations"))
    from link import assemble, relocated

    compiler = observer(work)
    jobs = [(work, compiler, row, goal) for row in inputs for goal in GOALS]
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(check, jobs))
