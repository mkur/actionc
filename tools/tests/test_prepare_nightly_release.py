#!/usr/bin/env python3

import hashlib
import re
import runpy
import struct
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

REPO_ROOT = Path(__file__).resolve().parents[2]
PACKAGER = REPO_ROOT / "tools/package-nightly.py"
PREPARER = REPO_ROOT / "tools/prepare-nightly-release.py"
ACTION_SOURCE = REPO_ROOT / "roms/source/action-3.6-source-0b8bcedb.tar.gz"
COMMIT = "0123456789abcdef0123456789abcdef01234567"
TARGETS = (
    "x86_64-unknown-linux-musl",
    "x86_64-pc-windows-msvc",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
)
PACKAGE_NAMES = {
    "actionc-nightly-x86_64-unknown-linux-musl.tar.gz",
    "actionc-nightly-x86_64-pc-windows-msvc.zip",
    "actionc-nightly-aarch64-apple-darwin.tar.gz",
    "actionc-nightly-x86_64-apple-darwin.tar.gz",
}
ACTION_SOURCE_NAME = "action-3.6-source-0b8bcedb.tar.gz"
with patch.object(sys, "path", [str(REPO_ROOT / "tools"), *sys.path]):
    BUILDER = runpy.run_path(str(REPO_ROOT / "tools/build-demos.py"))


class DemoManifestTests(unittest.TestCase):
    def test_incomplete_load_files_are_rejected(self) -> None:
        for data in (b"", bytes.fromhex("ff ff 00 30 00 30 60"), bytes.fromhex("ff ff e2 02 e3 02 00")):
            with self.subTest(data=data), self.assertRaisesRegex(ValueError, "XEX"):
                BUILDER["validate_xex"]("incomplete.xex", data)

    def test_readme_generation_preserves_line_endings_and_surrounding_text(self) -> None:
        demos = BUILDER["load_manifest"]()
        render = BUILDER["render_readme"]
        for newline in ("\n", "\r\n"):
            original = newline.join(
                ["Intro", "<!-- showcase:start -->", "stale", "<!-- showcase:end -->",
                 "Middle", "<!-- demos:start -->", "stale", "<!-- demos:end -->", "End"]
            )
            result = render(original, demos)
            self.assertEqual(result, render(result, demos))
            self.assertTrue(result.startswith("Intro" + newline))
            self.assertTrue(result.endswith(newline + "End"))
            self.assertNotIn("stale", result)
            self.assertNotIn("\n", result.replace(newline, ""))
            self.assertIn(newline + "Middle" + newline, result)
            gallery, table = result.split("Middle")
            featured = [demo for demo in demos if demo.screenshot]
            targets = [demo.guide or demo.source for demo in featured]
            outputs = [name for demo in featured for name in demo.downloads]
            for section in (gallery, table):
                self.assertEqual(re.findall(r"\]\(samples/([^)]+)\)", section), targets)
                self.assertEqual(re.findall(r"/nightly/([^/)]+\.(?:atr|xex))\)", section), outputs)
                self.assertIn(
                    "[ATR](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.atr)"
                    " · [XEX](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.xex)",
                    section,
                )
            for item in featured:
                self.assertIn(f"![{item.alt}](docs/images/{item.screenshot})", gallery)
                self.assertIn(f"<br>{item.name}](samples/{item.guide or item.source})", gallery)
            for hardware in {demo.hardware for demo in featured}:
                heading = f"### {hardware}{newline}"
                self.assertEqual(table.count(heading), 1)
                group = table.split(heading)[1].split("### ")[0]
                for demo in featured:
                    self.assertEqual(f"/{demo.output})" in group, demo.hardware == hardware)
            self.assertEqual(table.count(f"/nightly/{BUILDER['ARCHIVE']})"), 1)

    def test_showcase_uses_matching_screenshots(self) -> None:
        featured = [demo for demo in BUILDER["load_manifest"]() if demo.screenshot]
        self.assertTrue(featured)
        for item in featured:
            with self.subTest(screenshot=item.screenshot):
                image = REPO_ROOT / "docs" / "images" / item.screenshot
                with image.open("rb") as stream:
                    header = stream.read(24)
                self.assertTrue(header.startswith(b"\x89PNG\r\n\x1a\n"))
                self.assertEqual(struct.unpack(">II", header[16:]), (336, 240))

    def test_featured_demo_requires_screenshot_and_alt_text(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            samples = Path(temp) / "samples"
            samples.mkdir()
            (samples / "first.act").touch()
            manifest = samples / "demos.toml"
            text = '[[demo]]\nname="First"\nsource="first.act"\nscreenshot="a.png"\n'
            manifest.write_text(text, encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "alt text"):
                BUILDER["load_manifest"](manifest)
            manifest.write_text(text + 'alt="First screen"\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "missing showcase screenshot"):
                BUILDER["load_manifest"](manifest)

    def test_demo_guide_must_exist_inside_samples(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            samples = Path(temp) / "samples"
            samples.mkdir()
            (samples / "first.act").touch()
            (samples.parent / "README.md").touch()
            manifest = samples / "demos.toml"
            for guide, error in (
                ("README.md", "missing demo guide"),
                ("../README.md", "outside samples"),
            ):
                with self.subTest(guide=guide):
                    manifest.write_text(
                        f'[[demo]]\nname="First"\nsource="first.act"\nguide="{guide}"\n',
                        encoding="utf-8",
                    )
                    with self.assertRaisesRegex(ValueError, error):
                        BUILDER["load_manifest"](manifest)

    def test_duplicate_download_names_are_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "file.act").touch()
            manifest = root / "demos.toml"
            manifest.write_text(
                '[[demo]]\nname="One"\nsource="file.act"\n'
                '[[demo]]\nname="Two"\nsource="file.act"\noutput="FILE.xex"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "duplicate demo filename"):
                BUILDER["load_manifest"](manifest)

    def test_unknown_disk_format_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "file.act").touch()
            manifest = root / "demos.toml"
            manifest.write_text(
                '[[demo]]\nname="One"\nsource="file.act"\ndisk="unknown"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "unknown demo disk"):
                BUILDER["load_manifest"](manifest)

    def test_startup_needs_a_disk_and_an_atari_filename(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for name in ("app.act", "setup.act", "toolongname.act"):
                (root / name).touch()
            manifest = root / "demos.toml"
            for startup, disk, error in (
                ("setup.act", "", "needs a disk"),
                ("missing.act", 'disk="mydos"', "source file"),
                ("toolongname.act", 'disk="mydos"', "invalid MyDOS autorun name"),
            ):
                with self.subTest(startup=startup):
                    manifest.write_text(
                        f'[[demo]]\nname="App"\nsource="app.act"\nstartup="{startup}"\n{disk}\n',
                        encoding="utf-8",
                    )
                    with self.assertRaisesRegex(ValueError, error):
                        BUILDER["load_manifest"](manifest)


class NightlyReleasePreparationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory(
            prefix="actionc-release-prepare-test-"
        )
        self.root = Path(self.temporary.name)
        self.input_dir = self.root / "input"
        self.output_dir = self.root / "output"
        self.input_dir.mkdir()
        self.make_packages(COMMIT)
        self.demos = BUILDER["load_manifest"]()
        self.demo_zip = self.input_dir / BUILDER["ARCHIVE"]
        self.make_demos(COMMIT)

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def make_demos(self, commit: str) -> None:
        generated = {}

        def compile_demo(command, *, check):
            self.assertTrue(check)
            if command[0] == sys.executable:
                generated[command[1].name] = command[command.index("-o") + 1]
                return
            self.assertIn("mir6502", command)
            self.assertIn("standalone", command)
            path = command[command.index("-o") + 1]
            if command[-1] == REPO_ROOT / "samples/tn/ramdisk.act":
                self.assertIn("-Os", command)
                path.write_bytes(bytes.fromhex("ff ff 00 31 00 31 60 e2 02 e3 02 00 31"))
                return
            if path.name == "mr-robot.xex":
                self.assertIn("-O3", command)
                paths = [command[i + 1] for i, arg in enumerate(command) if arg == "--module-path"]
                self.assertEqual(set(generated), {"pack.py", "graphics.py"})
                self.assertEqual(paths, [generated["pack.py"], REPO_ROOT / "samples/mr-robot/atari"])
                self.assertEqual(generated["graphics.py"], generated["pack.py"])
                self.assertTrue(paths[0].is_relative_to(path.parent))
            # One RTS at $3000 followed by the entry vector.
            path.write_bytes(bytes.fromhex("ff ff 00 30 00 30 60 e2 02 e3 02 00 30"))

        with patch.object(subprocess, "run", side_effect=compile_demo):
            BUILDER["build"](self.demos, Path("actionc"), self.root / "demos", commit)
        (self.root / "demos" / self.demo_zip.name).replace(self.demo_zip)

    def make_packages(self, commit: str) -> None:
        for target in TARGETS:
            suffix = ".exe" if target.endswith("windows-msvc") else ""
            bin_dir = self.root / f"bin-{target}"
            bin_dir.mkdir(exist_ok=True)
            for executable in ("actionc", "actionc-run", "actionc-emit", "actionc-65816"):
                (bin_dir / f"{executable}{suffix}").write_bytes(
                    f"fake {target} {executable}\n".encode()
                )
            result = subprocess.run(
                [
                    sys.executable,
                    str(PACKAGER),
                    "--target",
                    target,
                    "--bin-dir",
                    str(bin_dir),
                    "--output-dir",
                    str(self.input_dir),
                    "--commit",
                    commit,
                    "--build-date",
                    "2026-08-11T03:17:00Z",
                    "--rustc-version",
                    "rustc 1.95.0 (release preparation test)",
                ],
                check=False,
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)

    def run_preparer(
        self, *extra: str, commit: str = COMMIT
    ) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [
                sys.executable,
                str(PREPARER),
                "--input-dir",
                str(self.input_dir),
                "--output-dir",
                str(self.output_dir),
                "--action-source",
                str(ACTION_SOURCE),
                "--commit",
                commit,
                *extra,
            ],
            check=False,
            capture_output=True,
            text=True,
        )

    def test_prepares_exact_release_inventory_and_verified_checksums(self) -> None:
        result = self.run_preparer()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(Path(result.stdout.strip()), self.output_dir.resolve())

        expected = PACKAGE_NAMES | {ACTION_SOURCE_NAME, "SHA256SUMS", self.demo_zip.name}
        for name in ("actionc-manual.html", "actionc-manual.pdf"):
            expected.add(name)
            self.assertEqual(
                (self.output_dir / name).read_bytes(), (REPO_ROOT / "manual" / name).read_bytes()
            )
        expected.update(name for demo in self.demos for name in demo.downloads)
        self.assertEqual({path.name for path in self.output_dir.iterdir()}, expected)
        self.assertEqual(
            (self.output_dir / self.demo_zip.name).read_bytes(), self.demo_zip.read_bytes()
        )
        with zipfile.ZipFile(self.demo_zip) as archive:
            for demo in self.demos:
                self.assertEqual(
                    (self.output_dir / demo.output).read_bytes(), archive.read(demo.output)
                )
            disk = archive.read("toms-navigator.atr")
            self.assertEqual(disk, (self.output_dir / "toms-navigator.atr").read_bytes())
            self.assertEqual(disk, (self.root / "demos/toms-navigator.atr").read_bytes())
            extracted = self.root / "disk"
            subprocess.run(
                ["cargo", "run", "--quiet", "--offline", "--locked",
                 "--manifest-path", "crates/atrcopy-rs/Cargo.toml", "--bin", "atrcopy-rs",
                 "--", self.output_dir / "toms-navigator.atr", "extract", "--all",
                 "--raw-only", "-o", extracted],
                cwd=REPO_ROOT, check=True, stdout=subprocess.DEVNULL,
            )
            self.assertEqual(
                {p.name for p in extracted.iterdir()},
                {"DOS.SYS", "DUP.SYS", "RAMDISK.AR0", "TN.AR1"},
            )
            self.assertEqual(
                (extracted / "RAMDISK.AR0").read_bytes(),
                archive.read("atr/toms-navigator/startup.xex"),
            )
            self.assertEqual((extracted / "TN.AR1").read_bytes(), archive.read("toms-navigator.xex"))
            self.assertIn(b"toms-navigator.atr", archive.read("README.txt"))
            for name in ("atr/MYDOS-NOTICE.md", "atr/source/README.md", "atr/source/MYDOS453.ARC"):
                self.assertEqual(archive.read(name), (REPO_ROOT / name).read_bytes())
        self.assertEqual(
            (self.output_dir / ACTION_SOURCE_NAME).read_bytes(),
            ACTION_SOURCE.read_bytes(),
        )

        checksum_lines = (self.output_dir / "SHA256SUMS").read_text().splitlines()
        self.assertEqual(len(checksum_lines), len(expected) - 1)
        for line in checksum_lines:
            digest, name = line.split("  ", 1)
            self.assertEqual(
                digest,
                hashlib.sha256((self.output_dir / name).read_bytes()).hexdigest(),
            )

    def test_rejects_a_package_with_a_different_manual(self) -> None:
        path = self.input_dir / "actionc-nightly-x86_64-pc-windows-msvc.zip"
        with zipfile.ZipFile(path) as archive:
            members = {name: archive.read(name) for name in archive.namelist()}
        with zipfile.ZipFile(path, "w") as archive:
            for name, data in members.items():
                archive.writestr(name, b"stale" if name.endswith("/actionc-manual.pdf") else data)
        result = self.run_preparer()
        self.assertEqual(result.returncode, 1)
        self.assertIn("inconsistent actionc-manual.pdf", result.stderr)
        self.assertFalse(self.output_dir.exists())

    def test_rejects_unexpected_matrix_artifact(self) -> None:
        (self.input_dir / "unexpected.txt").write_text("unexpected\n")
        result = self.run_preparer()

        self.assertEqual(result.returncode, 1)
        self.assertIn("nightly input inventory mismatch", result.stderr)
        self.assertFalse(self.output_dir.exists())

    def test_rejects_archive_from_another_commit(self) -> None:
        result = self.run_preparer(
            commit="ffffffffffffffffffffffffffffffffffffffff"
        )

        self.assertEqual(result.returncode, 1)
        self.assertIn("inconsistent BUILD-INFO.txt", result.stderr)
        self.assertFalse(self.output_dir.exists())

    def test_rejects_demos_from_another_commit(self) -> None:
        self.make_demos("f" * 40)
        result = self.run_preparer()
        self.assertEqual(result.returncode, 1)
        self.assertIn("inconsistent commit", result.stderr)
        self.assertFalse(self.output_dir.exists())

    def test_rejects_unlisted_demo(self) -> None:
        with zipfile.ZipFile(self.demo_zip, "a") as archive:
            archive.writestr("extra.xex", b"unexpected")
        result = self.run_preparer()
        self.assertEqual(result.returncode, 1)
        self.assertIn("inventory mismatch", result.stderr)
        self.assertFalse(self.output_dir.exists())

    def test_rejects_mismatched_mydos_disk_and_source(self) -> None:
        with zipfile.ZipFile(self.demo_zip) as archive:
            members = {name: archive.read(name) for name in archive.namelist()}
        for name, replacement, error in (
            ("toms-navigator.atr", (REPO_ROOT / "atr/mydos.atr").read_bytes(), "does not match MyDOS"),
            ("atr/toms-navigator/startup.xex", members["toms-navigator.xex"], "does not match MyDOS"),
            # A different valid XEX must fail even though both files are well formed.
            (
                "toms-navigator.xex",
                bytes.fromhex("ff ff 00 30 01 30 ea 60 e2 02 e3 02 00 30"),
                "does not match MyDOS",
            ),
            ("atr/source/MYDOS453.ARC", b"wrong source", "inconsistent atr/source/MYDOS453.ARC"),
        ):
            with self.subTest(name=name):
                with zipfile.ZipFile(self.demo_zip, "w") as archive:
                    for filename, data in members.items():
                        archive.writestr(filename, replacement if filename == name else data)
                result = self.run_preparer()
                self.assertEqual(result.returncode, 1)
                self.assertIn(error, result.stderr)
                self.assertFalse(self.output_dir.exists())


if __name__ == "__main__":
    unittest.main()
