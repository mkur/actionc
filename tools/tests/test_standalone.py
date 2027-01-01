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
main = runpy.run_path(str(ROOT / "tools/test-standalone.py"))["main"]


class StandaloneRunnerTests(unittest.TestCase):
    @patch("subprocess.run")
    def test_requires_explicit_scope(self, run):
        for args in ([], ["--a"], ["--vm"], ["--all", "--vm"], ["--all", "--case", "x"],
                     ["--all", "--lib"], ["--lib", "--test", "x"]):
            with self.subTest(args=args), self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
                main(args)
        run.assert_not_called()

    @patch("subprocess.run")
    def test_full_request_filters_both_crates_and_preserves_failure(self, run):
        run.side_effect = [subprocess.CompletedProcess([], code) for code in (1, 0)]
        self.assertEqual(main(["--all"]), 1)
        self.assertEqual([call.kwargs["cwd"] for call in run.call_args_list], [ROOT, VM])
        for call in run.call_args_list:
            self.assertEqual(call.args[0], [
                "cargo", "test", "--locked", "--features", "atari-test/standalone",
                "--no-fail-fast", "--tests", "--", "standalone_suite_",
            ])

    @patch("subprocess.run")
    def test_focused_request_is_limited_to_one_target(self, run):
        run.return_value = subprocess.CompletedProcess([], 0)
        self.assertEqual(main(["--vm", "--test", "kefrens", "--case", "generated_mode_d", "--list"]), 0)
        run.assert_called_once()
        self.assertEqual(run.call_args.kwargs["cwd"], VM)
        self.assertEqual(run.call_args.args[0][-5:], [
            "--test", "kefrens", "--", "standalone_suite_generated_mode_d", "--list",
        ])
