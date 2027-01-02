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
    demo_licenses,
    load_manifest,
    mydos_image,
    validate_xex,
)

DOWNLOAD = f"{REPO_URL}/releases/download/nightly"


def replace_section(text: str, section: str, lines: list[str]) -> str:
    start, end = f"<!-- {section}:start -->", f"<!-- {section}:end -->"
    if text.count(start) != 1 or text.count(end) != 1 or text.index(start) > text.index(end):
        raise ValueError(f"README.md needs exactly one ordered pair of {section} markers")
    head, _, tail = text.partition(start)
    newline = "\r\n" if tail.startswith("\r\n") else "\n"
    body = newline.join([start, "", *lines, "", end])
    return head + body + tail.partition(end)[2]


def demo_link(demo: Demo, prefix: str = "") -> str:
    return f"[{prefix}{demo.name}](samples/{quote(demo.guide or demo.source)})"


def download_links(demo: Demo) -> str:
    return " · ".join(
        f"[{Path(name).suffix[1:].upper()}]({DOWNLOAD}/{name})" for name in demo.downloads
    )


def showcase_rows(gallery: list[Demo]) -> list[str]:
    lines = []
    for start in range(0, len(gallery), 3):
        cells = []
        for item in gallery[start : start + 3]:
            image = f"![{item.alt}](docs/images/{item.screenshot})"
            link = demo_link(item, f"{image}<br>")
            caption = f"{link} · {download_links(item)}"
            cells.append(f"**{caption}**" if start else caption)
        cells.extend([""] * (3 - len(cells)))
        lines.append("| " + " | ".join(cells) + " |")
        if not start:
            lines.append("|:---:|:---:|:---:|")
    return lines


def render_readme(text: str, demos: list[Demo]) -> str:
    groups: dict[str, list[Demo]] = {}
    for demo in demos:
        if demo.screenshot:
            groups.setdefault(demo.hardware, []).append(demo)
    gallery = [demo for group in groups.values() for demo in group]
    text = replace_section(text, "showcase", showcase_rows(gallery))
    lines = [f"[Download all demos (ZIP)]({DOWNLOAD}/{ARCHIVE})"]
    for hardware, group in groups.items():
        lines.extend([
            "", f"### {hardware}", "",
            "| Demo | What you’ll see | Download |", "|---|---|---|",
        ])
        for demo in group:
            lines.append(f"| {demo_link(demo)} | {demo.description} | {download_links(demo)} |")
    return replace_section(text, "demos", lines)


def build(demos: list[Demo], compiler: Path, output: Path, commit: str) -> None:
    output.mkdir(parents=True, exist_ok=True)
    # A failed compile must never pick up an XEX from a previous build.
    with tempfile.TemporaryDirectory(dir=output) as temp:
        stage = Path(temp)
        with zipfile.ZipFile(stage / ARCHIVE, "w") as archive:
            members = {
                "README.txt": archive_readme(demos, commit),
                **demo_licenses(demos),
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
                if demo.prepare == "mr-robot":
                    # Match the default sample launcher, using only this build's modules.
                    modules = stage / "mr-robot"
                    for script in ("pack.py", "graphics.py"):
                        generator = ROOT / "tools/mr-robot" / script
                        subprocess.run([sys.executable, generator, "-o", modules], check=True)
                    command.extend(["--module-path", modules])
                if demo.module_path:
                    command.extend(["--module-path", SAMPLES / demo.module_path])
                subprocess.run([*command, "-o", path, SAMPLES / demo.source], check=True)
                data = path.read_bytes()
                validate_xex(demo.output, data)
                members[demo.output] = data
                print(f"{demo.output} ({len(data):,} bytes)")
                if demo.atr:
                    if demo.startup:
                        helper = stage / demo.startup_member
                        helper.parent.mkdir(parents=True, exist_ok=True)
                        subprocess.run(
                            [compiler, "--mode", "mir6502", "--runtime", "standalone",
                             "-Os", "-o", helper, SAMPLES / demo.startup],
                            check=True,
                        )
                        members[demo.startup_member] = helper.read_bytes()
                    image = mydos_image(demo, members)
                    (stage / demo.atr).write_bytes(image)
                    members[demo.atr] = image
                    print(f"{demo.atr} ({len(image):,} bytes)")
            for name, data in members.items():
                # Use fixed timestamps for identical inputs.
                archive.writestr(zipfile.ZipInfo(name), data, zipfile.ZIP_DEFLATED)
        for demo in demos:
            for name in demo.downloads:
                (stage / name).replace(output / name)
        (stage / ARCHIVE).replace(output / ARCHIVE)
    print(output / ARCHIVE)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    executable = "actionc.exe" if os.name == "nt" else "actionc"
    parser.add_argument("--compiler", type=Path, default=ROOT / "target/release" / executable)
    parser.add_argument("--output-dir", type=Path, default=ROOT / "build/demos")
    parser.add_argument("--commit", help="source revision for the demo ZIP (default: Git HEAD)")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check-readme", action="store_true", help="check the gallery and download tables")
    mode.add_argument(
        "--update-readme", action="store_true", help="regenerate the gallery and download tables"
    )
    args = parser.parse_args()
    try:
        demos = load_manifest()
        if args.check_readme or args.update_readme:
            readme = ROOT / "README.md"
            original = readme.read_bytes().decode("utf-8")
            updated = render_readme(original, demos)
            if args.update_readme:
                readme.write_bytes(updated.encode("utf-8"))
            elif original != updated:
                raise ValueError(
                    "stale gallery or demo links, run python3 tools/build-demos.py --update-readme"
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
