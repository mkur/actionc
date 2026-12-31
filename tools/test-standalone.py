#!/usr/bin/env python3
"""Run the requested standalone Atari tests with Cargo."""

import argparse
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
VM = ROOT / "tools/vm-runtime-tests"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    targets = parser.add_mutually_exclusive_group(required=True)
    targets.add_argument("--all", action="store_true", help="run both complete standalone suites")
    targets.add_argument("--lib", action="store_true", help="select library tests")
    targets.add_argument("--test", metavar="TARGET", help="select one integration test target")
    parser.add_argument("--vm", action="store_true", help="select a target from the Atari VM crate")
    parser.add_argument("--case", help="restrict a single target to a test name prefix")
    parser.add_argument("--list", action="store_true", help="list selected tests without running them")
    args = parser.parse_args(argv)
    if args.all and (args.vm or args.case):
        parser.error("--vm and --case require --lib or --test")

    command = ["cargo", "test", "--locked", "--features", "atari-test/standalone", "--no-fail-fast"]
    if args.all:
        roots = [ROOT, VM]
        command.append("--tests")
    else:
        roots = [VM if args.vm else ROOT]
        command.extend(["--lib"] if args.lib else ["--test", args.test])
    command.extend(["--", "standalone_suite_" + (args.case or "")])
    if args.list:
        command.append("--list")

    env = os.environ.copy()
    if args.all:
        # Keep the many test executables small, as in the hosted CI jobs.
        env.setdefault("CARGO_PROFILE_DEV_DEBUG", "0")
        env.setdefault("CARGO_PROFILE_TEST_DEBUG", "0")
        env.setdefault("CARGO_PROFILE_TEST_OPT_LEVEL", "1")
        env.setdefault("CARGO_INCREMENTAL", "0")
        env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target"))

    failed = False
    for root in roots:
        print(f"Running in {root}", flush=True)
        if subprocess.run(command, cwd=root, env=env).returncode:
            failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
