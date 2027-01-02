"""Publish the Action! manual from Markdown. Run from any working directory."""

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import subprocess
import sys
from urllib.parse import quote, unquote, urlsplit

try:
    import pypandoc
    import typst
    import yaml
except ImportError as error:
    sys.exit(f"{error}. Install the manual tools with python -m pip install -r manual/requirements.txt")

MANUAL = Path(__file__).resolve().parent
ROOT = MANUAL.parent
OUTPUT = ROOT / "build" / "manual"
MAC_FONTS = Path("/System/Library/Fonts/Supplemental")
REPOSITORY = "https://github.com/mkur/actionc"


def revision():
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True, stderr=subprocess.DEVNULL
        ).strip()
    except (FileNotFoundError, subprocess.CalledProcessError):
        return "main"  # Source archive without Git metadata.


def nodes(value):
    """Walk Pandoc elements, including links inside lists and table cells."""
    if isinstance(value, dict):
        yield value
        yield from nodes(value.get("c"))
    elif isinstance(value, list):
        for item in value:
            yield from nodes(item)


def read_source(source, used_ids):
    # Text mode accepts both LF and CRLF checkouts.
    markdown = source.read_text(encoding="utf-8")
    doc = json.loads(pypandoc.convert_text(markdown, "json", format="gfm"))
    blocks = doc["blocks"]
    if not blocks or blocks[0]["t"] != "Header" or blocks[0]["c"][0] != 1:
        raise ValueError(f"{source.name} must start with a level-one heading")
    anchors = {}
    for node in nodes(blocks):
        if node.get("t") == "Header":
            attr = node["c"][1]
            # Chapters can reuse headings such as "Try it".
            original = attr[0]
            attr[0] = f"{source.stem}-{original}"
            if attr[0] in used_ids:
                raise ValueError(f"{source.name}: duplicate heading ID {attr[0]}")
            used_ids.add(attr[0])
            anchors[original] = attr[0]
    return doc, anchors


def resolve_links(manual, commit, documents, anchors):
    """Keep book navigation internal and point other files at the matching Git revision."""
    for source, blocks in documents.items():
        for node in nodes(blocks):
            if node.get("t") not in ("Link", "Image"):
                continue
            target = node["c"][2]
            url = urlsplit(target[0])
            if url.scheme in ("https", "http", "mailto") and node["t"] == "Link":
                continue
            path = (source.parent / unquote(url.path)).resolve() if url.path else source
            if (not target[0] or url.scheme or url.netloc or not path.is_relative_to(manual.parent)
                    or not path.is_file()):
                raise ValueError(f"{source.name}: invalid local reference {target[0]}")
            if node["t"] == "Image":
                target[0] = path.relative_to(manual).as_posix()
            elif path in documents:
                ids = anchors[path]
                anchor = unquote(url.fragment) or next(iter(ids))
                if anchor not in ids:
                    raise ValueError(f"{source.name}: missing heading {target[0]}")
                target[0] = "#" + ids[anchor]
            else:
                filename = quote(path.relative_to(manual.parent).as_posix())
                target[0] = f"{REPOSITORY}/blob/{commit}/{filename}"
                if url.fragment:
                    target[0] += "#" + url.fragment


def assemble(manual, commit):
    book = yaml.safe_load((manual / "book.yaml").read_text(encoding="utf-8"))
    if not isinstance(book, dict) or not isinstance(book.get("sources"), list) or not book["sources"]:
        raise ValueError("book.yaml must list at least one source")
    documents = {}
    anchors = {}
    used_ids = set()
    for name in book["sources"]:
        source = (manual / name).resolve()
        if source in documents or not source.is_relative_to(manual):
            raise ValueError(f"duplicate or invalid source: {name}")
        doc, anchors[source] = read_source(source, used_ids)
        documents[source] = doc["blocks"]
    resolve_links(manual, commit, documents, anchors)

    date = datetime.now(timezone.utc)
    if "SOURCE_DATE_EPOCH" in os.environ:
        date = datetime.fromtimestamp(int(os.environ["SOURCE_DATE_EPOCH"]), timezone.utc)
    metadata = {key: book[key] for key in ("title", "subtitle", "edition")}
    if "tagline" in book:
        metadata["tagline"] = book["tagline"]
    metadata.update(revision=commit[:12], date=date.date().isoformat())
    return json.dumps({
        "pandoc-api-version": doc["pandoc-api-version"],
        "meta": {key: {"t": "MetaString", "c": value} for key, value in metadata.items()},
        "blocks": [block for blocks in documents.values() for block in blocks],
    })


def render(document, edition):
    html = edition == "html"
    template = "reader.html" if html else "print.typ"
    args = [f"--template=templates/{template}", "--no-highlight", "--wrap=none", "--fail-if-warnings"]
    if html:
        args += ["--section-divs", "--toc", "--toc-depth=1", "--embed-resources"]
        # The standalone reader carries complete copies of the font files.
        args += ["--include-after-body=fonts/jost/OFL.txt", "--include-after-body=fonts/arvo/OFL.txt"]
    result = pypandoc.convert_text(
        document, "html5" if html else "typst", format="json",
        extra_args=args, cworkdir=str(MANUAL)
    )
    if html:
        return result.encode("utf-8")
    return typeset(result.encode("utf-8"))


def typeset(source, **options):
    font_paths = [str(MANUAL / "fonts")]
    families = {"sans": "Jost*", "serif": "Arvo"}
    if sys.platform == "darwin" and MAC_FONTS.is_dir():
        # Limit the search to Apple's fonts so user installations cannot override them.
        font_paths.append(str(MAC_FONTS))
        if (MAC_FONTS / "Futura.ttc").is_file():
            families["sans"] = "Futura"
        if (MAC_FONTS / "Rockwell.ttc").is_file():
            families["serif"] = "Rockwell"
    data, warnings = typst.compile_with_warnings(
        source, root=str(MANUAL), **options,
        font_paths=font_paths, ignore_system_fonts=True, sys_inputs=families,
    )
    if warnings:
        raise ValueError("\n".join(str(warning) for warning in warnings))
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["check", "html", "pdf", "all", "banner"])
    command = parser.parse_args().command
    if command in ("banner", "check"):
        data = typeset((MANUAL / "templates/banner.typ").read_bytes(), format="png", ppi=144)
        if command == "banner":
            OUTPUT.mkdir(parents=True, exist_ok=True)
            path = OUTPUT / "modern-action.png"
            path.write_bytes(data)
            print(path)
            return
    document = assemble(MANUAL, revision())
    for edition in ("html", "pdf") if command in ("check", "all") else (command,):
        data = render(document, edition)
        if command == "check":
            print(f"{edition.upper()} rendered successfully")
        else:
            OUTPUT.mkdir(parents=True, exist_ok=True)
            path = OUTPUT / f"actionc-manual.{edition}"
            path.write_bytes(data)
            print(path)


if __name__ == "__main__":
    try:
        main()
    except (KeyError, OSError, ValueError, RuntimeError, yaml.YAMLError, typst.TypstError) as error:
        sys.exit(f"manual: {error}")
