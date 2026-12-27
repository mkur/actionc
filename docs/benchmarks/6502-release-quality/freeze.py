"""Reconstruct the 62 release inputs from a fresh archive of the pinned tree."""
import csv
import hashlib
import os
from pathlib import Path
import shlex
import subprocess
import sys

HERE = Path(__file__).resolve().parent
REVISION = "23dd30d5819f7750715d958834e9a7a0a872b934"
TREE = "100f1d5a78aae352c37b23d209ffc256a012481a"
GOALS = ("Os", "O2", "O3")


def check_inventory(files):
    """Local observations never supply inputs for the frozen tree."""
    tracked = set()
    with (HERE / "inventory.csv").open(newline="") as stream:
        for row in csv.DictReader(stream):
            path = row["path"]
            if row["git"] != "tracked":
                continue
            for name in row["members"].split("|"):
                item = path + name
                assert item in files and item not in tracked, item
                tracked.add(item)
    prefix = "docs/benchmarks/6502-"
    required = {p for p in files if p.startswith(prefix) or
                p.startswith(("docs/MIR6502_", "docs/6502_", "docs/TN_6502_"))}
    assert required <= tracked, sorted(required - tracked)
    families = {p.split("/")[2] for p in tracked if p.startswith(prefix)}
    assert len(families) == 121
    print(f"Verified {len(tracked)} tracked inventory files across {len(families)} benchmark folders and related docs")


def check_tree():
    # Check the whole archive, including included modules, ROMs and generated
    # fixture inputs. The build directory is the only permitted extra tree.
    records = subprocess.check_output(
        ["git", "-C", HERE, "ls-tree", "--full-tree", "-r", TREE], text=True
    ).splitlines()
    blobs = {}
    for record in records:
        info, path = record.split("\t", 1)
        mode, kind, oid = info.split()
        assert kind == "blob" and mode in ("100644", "100755")
        blobs[path] = oid
    files = set()
    for directory, dirs, names in os.walk("."):
        if directory == "." and "target" in dirs:
            dirs.remove("target")
        for name in dirs + names:
            path = Path(directory, name)
            assert not path.is_symlink(), path
        files.update(str(Path(directory, name)) for name in names)
    assert files == blobs.keys(), sorted(files ^ blobs.keys())[:10]
    actual = subprocess.check_output(
        ["git", "hash-object", "--no-filters", "--stdin-paths"],
        input="\n".join(blobs) + "\n", text=True
    ).splitlines()
    assert len(actual) == len(blobs)
    for path, oid in zip(blobs, actual):
        assert blobs[path] == oid, f"changed frozen input: {path}"
    check_inventory(files)


def freeze(work):
    # The original collectors read argv[1], resolve paths against cwd and
    # generate the four synthetic sources in the parent of the compiler tree.
    root = Path.cwd()
    if not __debug__ or root != work / "tree" or (root / ".git").exists():
        raise SystemExit("Use the disposable WORK/tree archive with Python assertions enabled")
    check_tree()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(root / "docs/benchmarks/6502-address-across-calls"))
    from collect import matrix, extras, options
    from focused import cases

    rows = sorted(matrix + extras + list(cases()), key=lambda r: r["case"])
    with open("docs/benchmarks/6502-size-only/images.csv", newline="") as stream:
        controls = {r["case"] for r in csv.DictReader(stream)}
    assert len(rows) == len(controls) == 62 and controls == {r["case"] for r in rows}
    for r in rows:
        case = r["case"]
        path = Path(r["source"])
        if path.is_absolute():
            assert path.parent == work and path.stem in {"write", "writezp", "different", "differentzp"}
            path = Path("..") / path.name
            recipe = "focused.cases"
        else:
            recipe = "tree"
        record = dict(case=case, runtime=case.rsplit("-", 1)[1], origin=r["origin"],
                      source=path.as_posix(), recipe=recipe,
                      sha256=hashlib.sha256(path.read_bytes()).hexdigest())
        for goal in GOALS:
            args = ["--mode", "mir6502", *options(r, goal), "--listing", f"../{goal}/{case}.asm",
                    "-o", f"../{goal}/{case}.xex", path.as_posix()]
            record[goal] = shlex.join(args)
        yield record


def check_circle(work, rows):
    # Exercise the original replay path without recreating obsolete variants.
    with open("docs/benchmarks/6502-size-only/images.csv", newline="") as stream:
        controls = {r["case"]: r["O2_sha256"] for r in csv.DictReader(stream)}
    (work / "O2").mkdir(exist_ok=True)
    (work / "control").mkdir(exist_ok=True)
    count = 0
    for row in rows:
        name = row["case"]
        if name.startswith("circle-"):
            subprocess.run(["target/release/actionc", *shlex.split(row["O2"])], check=True)
            image = work / "O2" / (name + ".xex")
            assert hashlib.sha256(image.read_bytes()).hexdigest() == controls[name], name
            for ext in (".asm", ".xex"):
                dest = work / "control" / (name + ext)
                dest.write_bytes((work / "O2" / dest.name).read_bytes())
            count += 1
    assert count == 4
    replay = HERE.parent / "6502-word-results/replay.py"
    subprocess.run([sys.executable, replay, work, "--circle-only"], check=True)
    print((work / "control/circle.log").read_text(), end="")


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3) or sys.argv[2:] not in ([], ["--circle"]):
        raise SystemExit("usage: freeze.py WORK [--circle]")
    work = Path(sys.argv[1]).resolve()
    tree = subprocess.check_output(["git", "-C", HERE, "rev-parse", REVISION + "^{tree}"], text=True)
    assert tree.strip() == TREE
    entries = list(freeze(work))
    with (work / "cases.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=entries[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(entries)
    with (HERE / "cases.csv").open(newline="") as stream:
        assert list(csv.DictReader(stream)) == entries, "input, option or case drift"
    print(f"Verified {len(entries)} cases and {len(entries) * len(GOALS)} compiler argument lists")
    if sys.argv[2:]:
        check_circle(work, entries)
