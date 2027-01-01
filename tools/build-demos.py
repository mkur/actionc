#!/usr/bin/env python3
"""Build the downloadable Atari demos or refresh their landing-page links."""

import argparse
import os
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path
from urllib.parse import quote

from nightly_demos import (
    ARCHIVE,
    REPO_URL,
    ROOT,
    SAMPLES,
    Demo,
    archive_readme,
    load_demos,
    validate_xex,
)

START = "<!-- demos:start -->"
END = "<!-- demos:end -->"
DOWNLOAD = f"{REPO_URL}/releases/download/nightly"


def render_readme(text: str, demos: list[Demo]) -> str:
    if text.count(START) != 1 or text.count(END) != 1 or text.index(START) > text.index(END):
        raise ValueError("README.md needs exactly one ordered pair of demo markers")
    head, _, tail = text.partition(START)
    newline = "\r\n" if tail.startswith("\r\n") else "\n"
    lines = [
        START,
        "",
        f"[Download all demos (ZIP)]({DOWNLOAD}/{ARCHIVE})",
        "",
        "| Demo source | Hardware | Download |",
        "|---|---|---|",
    ]
    for demo in demos:
        lines.append(
            f"| [{demo.name}](samples/{quote(demo.source)}) | {demo.hardware} "
            f"| [{demo.output}]({DOWNLOAD}/{demo.output}) |"
        )
    lines.extend(["", END])
    return head + newline.join(lines) + tail.partition(END)[2]


def build(demos: list[Demo], compiler: Path, output: Path, commit: str) -> None:
    output.mkdir(parents=True, exist_ok=True)
    # A failed compile must never pick up an XEX from a previous build.
    with tempfile.TemporaryDirectory(dir=output) as temp:
        stage = Path(temp)
        with zipfile.ZipFile(stage / ARCHIVE, "w") as archive:
            members = {
                "README.txt": archive_readme(demos, commit),
                "LICENSE": (ROOT / "LICENSE").read_bytes(),
            }
            for demo in demos:
                path = stage / demo.output
                command = [
                    compiler,
                    "--mode",
                    "mir6502",
                    "--runtime",
                    "standalone",
                    demo.optimization,
                ]
                if demo.module_path:
                    command.extend(["--module-path", SAMPLES / demo.module_path])
                subprocess.run([*command, "-o", path, SAMPLES / demo.source], check=True)
                data = path.read_bytes()
                validate_xex(demo.output, data)
                members[demo.output] = data
                print(f"{demo.output} ({len(data):,} bytes)")
            for name, data in members.items():
                # Use fixed timestamps for identical inputs.
                archive.writestr(zipfile.ZipInfo(name), data, zipfile.ZIP_DEFLATED)
        for name in [*(demo.output for demo in demos), ARCHIVE]:
            (stage / name).replace(output / name)
    print(output / ARCHIVE)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    executable = "actionc.exe" if os.name == "nt" else "actionc"
    parser.add_argument("--compiler", type=Path, default=ROOT / "target/release" / executable)
    parser.add_argument("--output-dir", type=Path, default=ROOT / "build/demos")
    parser.add_argument("--commit", help="source revision for the demo ZIP (default: Git HEAD)")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check-readme", action="store_true", help="check the download table only")
    mode.add_argument(
        "--update-readme", action="store_true", help="regenerate the download table only"
    )
    args = parser.parse_args()
    try:
        demos = load_demos()
        if args.check_readme or args.update_readme:
            readme = ROOT / "README.md"
            original = readme.read_bytes().decode("utf-8")
            updated = render_readme(original, demos)
            if args.update_readme:
                readme.write_bytes(updated.encode("utf-8"))
            elif original != updated:
                raise ValueError(
                    "stale demo links, run python3 tools/build-demos.py --update-readme"
                )
        else:
            commit = (
                args.commit
                or subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
                ).strip()
            )
            build(demos, args.compiler.resolve(), args.output_dir.resolve(), commit)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"build-demos: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
