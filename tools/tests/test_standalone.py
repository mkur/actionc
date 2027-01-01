"""Check the local runner's command lines without invoking Cargo."""

import contextlib
import io
from pathlib import Path
import runpy
import subprocess
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
VM = ROOT / "tools/vm-runtime-tests"
runner = runpy.run_path(str(ROOT / "tools/test-standalone.py"))
main = runner["main"]


class StandaloneRunnerTests(unittest.TestCase):
    @patch("subprocess.run")
    def test_requires_explicit_scope(self, run):
        for args in ([], ["--a"], ["--vm"], ["--all", "--vm"], ["--all", "--case", "x"],
                     ["--all", "--lib"], ["--lib", "--test", "x"]):
            with self.subTest(args=args), self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
                main(args)
        run.assert_not_called()

    def test_reviewed_targets_exist_and_are_unique(self):
        for root, names in runner["TESTS"].items():
            self.assertEqual(len(names), len(set(names)))
            for name in names:
                self.assertTrue((root / "tests" / f"{name}.rs").is_file(), name)
        for name in runner["BINS"]:
            self.assertTrue((ROOT / "src/bin" / f"{name}.rs").is_file(), name)

    @patch("subprocess.run")
    def test_full_request_includes_corpus_and_keeps_mixed_targets_filtered(self, run):
        def cargo(command, cwd, **kwargs):
            module = "nir" if cwd == ROOT else "sys_coverage"
            listing = (f"{module}::check: test\nother::{module}::not_reviewed: test\n"
                       f"{module}::standalone_suite_already_run: test\n")
            return subprocess.CompletedProcess(command, int("nir_corpus" in command), listing)

        run.side_effect = cargo
        self.assertEqual(main(["--all"]), 1)
        for root, module in [(ROOT, "nir"), (VM, "sys_coverage")]:
            commands = [call.args[0] for call in run.call_args_list if call.kwargs["cwd"] == root]
            registered, ordinary, discovery, library = commands
            for command in commands:
                self.assertEqual(command[:6], [
                    "cargo", "test", "--locked", "--features", "atari-test/standalone",
                    "--no-fail-fast",
                ])
            self.assertEqual(registered[6:], ["--tests", "--", "standalone_suite_"])
            self.assertEqual(ordinary[-3:], ["--", "--skip", "standalone_suite_"])
            self.assertNotIn("--tests", ordinary)
            self.assertNotIn("tn_dispatch", ordinary)
            self.assertNotIn("mir6502_materialization_gap", ordinary)
            self.assertEqual(discovery[6:], ["--lib", "--", "--list"])
            self.assertEqual(library[6:], ["--lib", "--", "--exact", f"{module}::check"])
            if root == ROOT:
                for target in ("nir_corpus", "nir_fixtures", "semir_fixtures", "mir6502_fixtures"):
                    self.assertIn(target, ordinary)
            else:
                self.assertNotIn("nir_corpus", ordinary)

    @patch("subprocess.run")
    def test_focused_corpus_runs_ordinary_tests_only_in_reviewed_crate(self, run):
        name = "broad_fixture_corpus_verifies_lowered_and_optimized_nir"
        run.return_value = subprocess.CompletedProcess([], 0, f"{name}: test\n")
        self.assertEqual(main(["--test", "nir_corpus"]), 0)
        self.assertEqual(run.call_args.args[0][6:], ["--test", "nir_corpus", "--", "--exact", name])
        run.reset_mock()
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(main(["--test", "nir_corpus", "--vm"]), 1)
        run.assert_called_once()
        self.assertEqual(run.call_args.args[0][-1], "--list")

    @patch("subprocess.run")
    def test_lib_case_matches_reviewed_modules_and_registered_names(self, run):
        for newline in ("\n", "\r\n"):
            with self.subTest(newline=newline):
                listing = newline.join([
                    "nir::tests::fold_constants: test",
                    "nir::tests::unfold_constants: test",
                    "codegen::tests::fold_cart: test",
                    "mir6502::tests::standalone_suite_fold_loop: test",
                    "4 tests, 0 benchmarks",
                ])
                run.return_value = subprocess.CompletedProcess([], 0, listing)
                args = ["--lib", "--case", "fold"]
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    self.assertEqual(main([*args, "--list"]), 0)
                run.assert_called_once()
                expected = ["nir::tests::fold_constants", "mir6502::tests::standalone_suite_fold_loop"]
                self.assertEqual(output.getvalue().splitlines()[1:], [f"{n}: test" for n in expected])
                self.assertEqual(main(args), 0)
                self.assertEqual(run.call_args.args[0][6:], ["--lib", "--", "--exact", *expected])
                run.reset_mock()

    @patch("subprocess.run")
    def test_empty_or_failed_discovery_never_runs_unfiltered_tests(self, run):
        for code in (0, 1):
            run.return_value = subprocess.CompletedProcess([], code, "codegen::cart: test\n")
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(main(["--lib"]), 1)
            run.assert_called_once()
            self.assertEqual(run.call_args.args[0][-1], "--list")
            run.reset_mock()

    @patch("subprocess.run")
    def test_focused_request_is_limited_to_one_target(self, run):
        run.return_value = subprocess.CompletedProcess([], 0, (
            "standalone_suite_generated_mode_d: test\n"
            "standalone_suite_other: test\n"
            "generated_mode_d_cart: test\n"
        ))
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(main(["--vm", "--test", "kefrens", "--case", "generated_mode_d", "--list"]), 0)
        run.assert_called_once()
        self.assertEqual(run.call_args.kwargs["cwd"], VM)
        self.assertEqual(run.call_args.args[0][6:], ["--test", "kefrens", "--", "--list"])
        self.assertEqual(output.getvalue().splitlines()[1:], ["standalone_suite_generated_mode_d: test"])
