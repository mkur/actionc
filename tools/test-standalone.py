#!/usr/bin/env python3
"""Run standalone Atari and runtime-independent tests with Cargo."""

import argparse
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
VM = ROOT / "tools/vm-runtime-tests"
PREFIX = "standalone_suite_"
CARGO = ["cargo", "test", "--locked", "--features", "atari-test/standalone", "--no-fail-fast"]

# All ordinary tests in these targets have been reviewed, including helpers.
# An unlisted target can still opt individual tests in with #[atari_test::case].
# Keep the lists separate: identically named targets can use different runtimes.
TESTS = {
    ROOT: """
        actionc_65816_cli actionc_65816_o65_cli adpcm_dec adpcm_enc
        aggregate_call_forwarding aggregate_calls aggregate_cfg_forwarding
        aggregate_forwarding aggregate_forwarding_baseline aggregate_fresh_initialization
        aggregate_identity aggregate_indirect aggregate_regions aggregate_values
        case_guards case_statements cli_emit_modes compile_time_generators
        const_expressions cstring embedded_record_array_places enum_routines
        enum_storage enum_types fixed_array_backing fixed_q4_12 fixed_q8_8
        if_case_expressions inline integer_shifts jfdctint layout_query_composition
        let_bindings mir6502_fixtures mir6502_rewrite_inventory
        mir65816_abi mir65816_address_selection mir65816_arithmetic mir65816_contract
        mir65816_copy_inventory mir65816_emission mir65816_logical_analysis
        mir65816_movement_inventory mir65816_o65 mir65816_register_inventory
        mir65816_scalar_dp_inventory mir65816_state_boundary mir68k_contract
        modern_integer_arithmetic multidimensional_arrays multidimensional_nir
        multidimensional_public named_pointer_casts native_execution_gaps
        native_integer_integration nir_absolute_arrays nir_cli nir_corpus nir_fixtures
        nir_integer_returns nir_native_promotion nir_optimizer_contracts
        nir_pointer_fields nir_return_forwarding nir_signed_binary_inputs
        nir_storage_analysis nir_subregion_constants nir_verifier_matrix
        null_values samples semir_fixtures tn_checked_arena_controls
        typed_error_propagation unions_acceptance unions_access unions_generics
        unions_layout unions_public unions_storage unions_values variant_case_validation
        variant_initialization variant_storage_contract variants version_cli volatile
    """.split(),
    VM: ["mr_robot", "unions_access", "unions_values"],
}
BINS = [
    "action-symbol-dump", "actionc-listing-quality", "actionc-map-query",
    "actionc-mir6502-sweep", "actionc-nir-sweep", "actionc-semir-sweep",
]
LIB_MODULES = {
    ROOT: set("""
        analysis asm6502 atari_real atari_runtime_error backend build_info embedded_vfs
        includes lexer mir65816 mir68k nir parser semantic source target
    """.split()),
    VM: {"atari_fpp_oracle", "sys_coverage"},
}


def selected_names(listing, root, args):
    """Match top-level modules and case prefixes, unlike libtest substring filters."""
    for line in listing.splitlines():
        if not line.endswith(": test"):
            continue
        name = line.removesuffix(": test")
        case = name.rsplit("::", 1)[-1]
        if case.startswith(PREFIX):
            if args.all:  # Already covered by the registered suite.
                continue
            case = case.removeprefix(PREFIX)
        elif args.test:
            if args.test not in TESTS[root]:
                continue
        elif name.partition("::")[0] not in LIB_MODULES[root]:
            continue
        if case.startswith(args.case or ""):
            yield name


def run_selected(root, args, env):
    target = ["--test", args.test] if args.test else ["--lib"]
    command = CARGO + target + ["--"]
    listing = subprocess.run(
        command + ["--list"], cwd=root, env=env, stdout=subprocess.PIPE, encoding="utf-8"
    )
    if listing.returncode:
        return listing.returncode
    selected = list(selected_names(listing.stdout, root, args))
    if not selected:
        print(f"No eligible tests in {' '.join(target)}", file=sys.stderr)
        return 1
    if args.list:
        for name in selected:
            print(f"{name}: test")
        return 0
    # Keep the exact-name arguments below the Windows command line limit.
    failed = False
    for start in range(0, len(selected), 128):
        batch = selected[start:start + 128]
        if subprocess.run(command + ["--exact", *batch], cwd=root, env=env).returncode:
            failed = True
    return int(failed)


def run_ordinary(root, args, env):
    """Run reviewed targets without repeating registered standalone cases."""
    ordinary = CARGO.copy()
    for name in TESTS[root]:
        ordinary.extend(["--test", name])
    if root == ROOT:
        for name in BINS:
            ordinary.extend(["--bin", name])
    ordinary.extend(["--", "--skip", PREFIX])
    if args.list:
        ordinary.append("--list")
    targets = subprocess.run(ordinary, cwd=root, env=env)
    library = run_selected(root, args, env)
    return targets.returncode or library


def run_crate(root, args, env):
    print(f"Running in {root}", flush=True)
    if not args.all:
        return run_selected(root, args, env)
    registered = CARGO + ["--tests", "--", PREFIX]
    if args.list:
        registered.append("--list")
    result = subprocess.run(registered, cwd=root, env=env)
    ordinary = run_ordinary(root, args, env)
    return result.returncode or ordinary


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    targets = parser.add_mutually_exclusive_group(required=True)
    targets.add_argument("--all", action="store_true", help="run both complete local suites")
    targets.add_argument("--lib", action="store_true", help="select library tests")
    targets.add_argument("--test", metavar="TARGET", help="select one integration test target")
    parser.add_argument("--vm", action="store_true", help="select a target from the Atari VM crate")
    parser.add_argument("--case", help="restrict a single target to a test name prefix")
    parser.add_argument("--list", action="store_true", help="list selected tests without running them")
    args = parser.parse_args(argv)
    if args.all and (args.vm or args.case):
        parser.error("--vm and --case require --lib or --test")

    env = os.environ.copy()
    if args.all:
        # Keep the many test executables small, as in the hosted CI jobs.
        env.setdefault("CARGO_PROFILE_DEV_DEBUG", "0")
        env.setdefault("CARGO_PROFILE_TEST_DEBUG", "0")
        env.setdefault("CARGO_PROFILE_TEST_OPT_LEVEL", "1")
        env.setdefault("CARGO_INCREMENTAL", "0")
        env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target"))

    roots = [ROOT, VM] if args.all else [VM if args.vm else ROOT]
    results = [run_crate(root, args, env) for root in roots]
    return int(any(results))


if __name__ == "__main__":
    sys.exit(main())
