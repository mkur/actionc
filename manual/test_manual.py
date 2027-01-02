"""Exercise the manual publisher with the same Pandoc reader used for the book."""

import base64
from html.parser import HTMLParser
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch
from urllib.parse import unquote, urlsplit

import pypandoc

import build


class ManualTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.manual = self.root / "manual"
        self.manual.mkdir()

    def write_book(self, eol, link="other.md#try-it"):
        files = {
            "manual/book.yaml": (
                "title: Test\nsubtitle: Reader\nedition: Preview\n"
                "sources: [start.md, other.md]\n"
            ),
            "manual/start.md": (
                "# Start\n\n## Try it\n\n"
                f"[Here](#try-it), [chapter](other.md), [section]({link}).\n"
            ),
            "manual/other.md": (
                "# More\n\n## Try it\n\n"
                "| Example |\n| --- |\n| [A file](../demo.act) |\n\n"
                "```action\na=$FFFF b=1\nwide=LONGCARD(a)+b\n```\n"
            ),
            "demo.act": "PROC Main()\nRETURN\n",
        }
        for name, source in files.items():
            (self.root / name).write_bytes(source.replace("\n", eol).encode())

    def test_landing_page_links_and_images(self):
        # Check the rendered markup so reference links and the HTML cover count too.
        links = []

        class Reader(HTMLParser):
            def handle_starttag(self, tag, attrs):
                if tag in ("a", "img"):
                    links.append(dict(attrs)["href" if tag == "a" else "src"])

        source = build.ROOT / "README.md"
        page = Reader()
        page.feed(pypandoc.convert_file(
            str(source), "html", format="gfm", extra_args=["--no-highlight"]
        ))
        page.close()
        self.assertIn("docs/images/modern-action.png", links)
        headings = {}
        for link in links:
            url = urlsplit(link)
            if url.scheme:
                continue
            with self.subTest(link=link):
                target = build.ROOT / unquote(url.path) if url.path else source
                self.assertTrue(target.is_file(), link)
                if url.fragment:
                    if target not in headings:
                        _, headings[target] = build.read_source(target, set())
                    self.assertIn(unquote(url.fragment), headings[target])

    def test_links_and_listings_survive_both_host_line_endings(self):
        for eol in ("\n", "\r\n"):
            with self.subTest(eol=eol):
                self.write_book(eol)
                document = build.assemble(self.manual, "abc123")
                html = build.render(document, "html").decode()
                for name in ("start-try-it", "other-more", "other-try-it"):
                    self.assertIn(f'href="#{name}"', html)
                    self.assertEqual(html.count(f'id="{name}"'), 1)
                self.assertIn("/blob/abc123/demo.act", html)
                self.assertIn("a=$FFFF b=1\nwide=LONGCARD(a)+b", html)
                self.assertTrue(build.render(document, "pdf").startswith(b"%PDF-"))

    def test_rejects_broken_links(self):
        for link in ("other.md#missing", "../missing.act"):
            with self.subTest(link=link):
                self.write_book("\n", link)
                with self.assertRaisesRegex(ValueError, "start.md: .*missing"):
                    build.assemble(self.manual, "abc123")

    def test_reader_embeds_fonts_notices_and_illustrations(self):
        document = build.assemble(build.MANUAL, "abc123")
        html = build.render(document, "html")
        self.assertIn(b"Futura, Jost, sans-serif", html)
        self.assertIn(b"Rockwell, Arvo, serif", html)
        for font in (build.MANUAL / "fonts").glob("*/*"):
            if font.suffix in (".otf", ".ttf"):
                with self.subTest(font=font.name):
                    self.assertIn(base64.b64encode(font.read_bytes()), html)
        self.assertIn(b"The Jost Project Authors", html)
        self.assertIn(b"Anton Koovit", html)
        self.assertGreaterEqual(html.count(b"data:image/svg+xml;base64,"), 2)
        self.assertNotIn(b'src="images/', html)

    def test_pdf_prefers_bundled_mac_fonts_with_independent_fallbacks(self):
        document = build.assemble(build.MANUAL, "abc123")
        # Render with each available combination and check the actual PDF faces.
        for families in ((), ("Futura",), ("Rockwell",), ("Futura", "Rockwell")):
            sources = [build.MAC_FONTS / f"{name}.ttc" for name in families]
            if sources and (sys.platform != "darwin" or not all(p.is_file() for p in sources)):
                continue
            with self.subTest(families=families):
                fonts = self.root / ("-".join(families) or "fallback")
                fonts.mkdir()
                for source in sources:
                    (fonts / source.name).symlink_to(source)
                with patch.object(build, "MAC_FONTS", fonts):
                    pdf = build.render(document, "pdf")
                self.assertIn(b"+Futura-Bold" if "Futura" in families else b"+Jost-Black", pdf)
                self.assertIn(b"+Rockwell-Regular" if "Rockwell" in families else b"+Arvo", pdf)

    def test_integer_calculation_matches_maintained_sample(self):
        chapter = build.MANUAL / "chapters/06-expressions.md"
        sample = build.ROOT / "samples/long-integers/long-integers.act"
        doc, _ = build.read_source(chapter, set())
        listing = next(node for node in doc["blocks"] if node["t"] == "CodeBlock")
        lines = listing["c"][1].splitlines()
        first = lines.index("  a=$FFFF b=1")
        last = lines.index("  wide=LONGCARD(a)+b", first)
        program = sample.read_text(encoding="utf-8").splitlines()
        start = program.index(lines[first])
        for offset, line in enumerate(lines[first:last + 1]):
            statement = program[start + offset].partition(";")[0].rstrip(" ")
            self.assertEqual(statement, line)


if __name__ == "__main__":
    unittest.main()
