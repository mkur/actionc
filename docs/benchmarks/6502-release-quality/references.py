"""List possible consumers of MIR6502 audit files without importing audit code."""
import argparse
import csv
import posixpath
import re
import subprocess
import sys
from pathlib import Path

BENCH = "docs/benchmarks/"
PREFIX = BENCH + "6502-"
SELF = PREFIX + "release-quality/"
EXTENSIONS = {".md", ".rs", ".sh", ".py", ".yml", ".yaml", ".toml", ".json",
              ".csv", ".txt", ".ps1"}
LINK = re.compile(r"\]\(([^\s()]+)\)")
FAMILY = re.compile(r"(?<![\w-])6502-[a-z][a-z0-9-]*(?:/[\w.-]+)*")
DOCUMENT = re.compile(r"\b[A-Z][A-Z0-9_-]+\.md\b")
LOCAL = re.compile(r"(?<![\w.-])([\w-]+\.(?:csv|jsonl?|mir|patch|py|rs|sh|asm|act|pas|c|txt))\b")
IMPORT = re.compile(r"^\s*(?:from|import)\s+(\w+)", re.M)
SOURCE = re.compile(r"(?<![\w-])(?:samples|tools|fixtures|corpora|src|tests)/[\w./-]+\.[\w]+")


def references(paths, read):
    """Report concrete local targets and directory hints for computed paths."""
    paths = set(paths)
    dirs = {posixpath.dirname(p) for p in paths if p.startswith(PREFIX)}
    dirs.update(PREFIX + p[len(PREFIX):].split("/")[0] for p in paths if p.startswith(PREFIX))
    for src in sorted(paths):
        # Historical inventory paths describe the original snapshot, not live dependencies.
        if src in (SELF + "inventory.csv", SELF + "dispositions.csv"):
            continue
        if Path(src).suffix.lower() not in EXTENSIONS:
            continue
        text = read(src)
        parent = posixpath.dirname(src)
        edges = set()

        def add(kind, path):
            target, _, anchor = path.partition("#")
            target = posixpath.normpath(target)
            if target == src:
                return
            if target not in paths and target not in dirs:
                # Preserve exact links to missing inputs, including local-only files.
                if target.startswith(PREFIX) and kind in ("link", "path") and Path(target).suffix:
                    edges.add((src, "missing-" + kind, target, anchor))
                return
            if target.startswith(PREFIX) or src.startswith(PREFIX) or (
                target.startswith("docs/") and target.endswith(".md")
            ):
                edges.add((src, kind, target, anchor))

        if src.endswith(".md"):
            for link in LINK.findall(text):
                if not link.startswith(("#", "http:", "https:")):
                    add("link", posixpath.join(parent, link))
            text = LINK.sub("]", text)
        for doc in DOCUMENT.findall(text):
            add("name", "docs/" + doc)
        roots = {parent}
        for family in FAMILY.findall(text):
            path = BENCH + family.rstrip(".")
            add("path", path)
            if path in dirs:
                roots.add(path)
        if src.startswith(PREFIX) or src.startswith("docs/MIR6502"):
            for source in SOURCE.findall(text):
                add("source", source)
            for name in set(LOCAL.findall(text)):
                add("local", posixpath.join(parent, name))
        if src.endswith(".py"):
            for module in IMPORT.findall(text):
                for root in roots:
                    add("import", posixpath.join(root, module + ".py"))
        yield from sorted(edges)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--local", action="store_true", help="include non-ignored untracked files")
    args = parser.parse_args()
    if subprocess.check_output(["git", "rev-parse", "--show-prefix"], text=True).strip():
        raise SystemExit("Run from the repository root")
    cmd = ["git", "ls-files", "-z", "--cached"]
    if args.local:
        cmd.extend(["--others", "--exclude-standard"])
    files = subprocess.check_output(cmd).decode().split("\0")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["consumer", "kind", "target", "anchor"])
    for edge in references((p for p in files if p and Path(p).is_file()),
                           lambda p: Path(p).read_text(errors="replace")):
        src, _, target, _ = edge
        if src.startswith(PREFIX) or target.startswith(PREFIX) or "MIR6502" in target:
            writer.writerow(edge)
