"""Shared inventory for the Atari demo builder and nightly publisher."""

import re
import struct
import tomllib
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SAMPLES = ROOT / "samples"
ARCHIVE = "actionc-demos.zip"
REPO_URL = "https://github.com/mkur/actionc"


@dataclass(frozen=True)
class Demo:
    name: str
    source: str
    output: str
    hardware: str = "Atari XL/XE"
    optimization: str = "-O2"
    module_path: str | None = None
    prepare: str | None = None
    description: str = ""
    screenshot: str = ""
    alt: str = ""
    guide: str | None = None


def load_manifest(manifest: Path = SAMPLES / "demos.toml") -> list[Demo]:
    with manifest.open("rb") as stream:
        data = tomllib.load(stream)
    base = manifest.parent.resolve()
    if set(data) != {"demo"} or not isinstance(data["demo"], list) or not data["demo"]:
        raise ValueError(f"{manifest} must contain [[demo]] entries")
    demos = []
    names = set()
    outputs = set()
    for row in data["demo"]:
        if not isinstance(row, dict) or not {"name", "source"} <= row.keys():
            raise ValueError(f"each demo needs a name and source in {manifest}")
        if any(
            not isinstance(v, str) or not v.strip() or re.search(r"[\r\n|]", v)
            for v in row.values()
        ):
            raise ValueError(f"invalid demo fields in {manifest}: {row}")
        row.setdefault("output", Path(row["source"]).with_suffix(".xex").name)
        try:
            demo = Demo(**row)
        except TypeError as error:
            raise ValueError(f"invalid demo in {manifest}: {error}") from error
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]*\.xex", demo.output):
            raise ValueError(f"invalid demo filename: {demo.output}")
        if demo.output.casefold() in outputs:
            raise ValueError(f"duplicate demo filename: {demo.output}")
        outputs.add(demo.output.casefold())
        if demo.optimization not in {"-Os", "-O2", "-O3"}:
            raise ValueError(f"invalid optimization for {demo.name}: {demo.optimization}")
        if demo.prepare not in {None, "mr-robot"}:
            raise ValueError(f"unknown demo preparation: {demo.prepare}")
        for value in (demo.source, demo.module_path, demo.guide):
            if value and (
                Path(value).is_absolute() or not (base / value).resolve().is_relative_to(base)
            ):
                raise ValueError(f"demo path outside samples: {value}")
        if not (base / demo.source).is_file():
            raise ValueError(f"missing demo source: {demo.source}")
        if demo.guide and not (base / demo.guide).is_file():
            raise ValueError(f"missing demo guide: {demo.guide}")
        if demo.module_path and not (base / demo.module_path).is_dir():
            raise ValueError(f"missing demo module path: {demo.module_path}")
        if demo.name in names:
            raise ValueError(f"duplicate demo name: {demo.name}")
        names.add(demo.name)
        if bool(demo.screenshot) != bool(demo.alt):
            raise ValueError(f"{demo.name} needs both a screenshot and alt text")
        if demo.screenshot:
            if not re.fullmatch(r"[a-zA-Z0-9._-]+\.png", demo.screenshot):
                raise ValueError(f"invalid showcase screenshot: {demo.screenshot}")
            image = base.parent / "docs" / "images" / demo.screenshot
            if not image.is_file():
                raise ValueError(f"missing showcase screenshot: {image}")
        demos.append(demo)
    return demos


def archive_readme(demos: list[Demo], commit: str) -> bytes:
    lines = [
        "actionc demos for Atari 8-bit computers",
        "",
        "Load an XEX on an Atari or in an emulator with BASIC disabled.",
        "The demos use standalone MIR6502 builds. No Action! cartridge is required.",
        "",
    ]
    for demo in demos:
        lines.append(f"{demo.output}  {demo.name} ({demo.hardware}, {demo.optimization})")
        if demo.description:
            lines.append(f"  {demo.description}")
        lines.append(f"  samples/{demo.source}")
    lines += [
        "",
        "Source code, build instructions and runtime sources",
        f"{REPO_URL}/tree/{commit}",
        "See samples/demos.toml, tools/build-demos.py and corpora/action-runtime/.",
        "See LICENSE for the GNU General Public License, version 3.",
    ]
    return ("\n".join(lines) + "\n").encode("utf-8")


def validate_xex(name: str, data: bytes) -> None:
    """Check all load records, including disjoint placed arrays and the entry vector."""
    if not data.startswith(b"\xff\xff"):
        raise ValueError(f"invalid XEX header: {name}")
    offset = 2
    while offset + 4 <= len(data):
        start, end = struct.unpack_from("<HH", data, offset)
        if end < start:
            raise ValueError(f"reversed XEX range: {name}")
        offset += 4 + end - start + 1
        if offset == len(data) and (start, end) in {(0x02E0, 0x02E1), (0x02E2, 0x02E3)}:
            return
    raise ValueError(f"incomplete XEX or missing entry vector: {name}")
