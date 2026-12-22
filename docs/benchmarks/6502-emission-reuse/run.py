"""Check the audit variants, then measure fresh CLI processes in balanced order."""
import argparse
import concurrent.futures
import csv
import hashlib
import json
import os
from pathlib import Path
import resource
import subprocess
import time

CASES = {
    "robot": ("--runtime standalone --origin 0x3000 --module-path samples/mr-robot/practice",
              "samples/mr-robot/main.act"),
    "tn": ("--runtime cart --origin 0x2c00", "samples/tn/modern/TN.ACT"),
}
MODES = ("release", "profile", "verify", "images", "layout")
ORDERS = ("01423", "12034", "23140", "34201", "40312")


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def invoke(args, case, mode, run=0):
    options, source = CASES[case]
    base = args.out / f"{case}-{mode}-{run}"
    exe = args.release if mode == "release" else args.probe
    env = os.environ.copy()
    for key in ("ACTIONC_MIR6502_PEEPHOLES", "MIR_RESULT", "MIR_AUDIT"):
        env.pop(key, None)
    if mode != "release":
        env["MIR_AUDIT"] = mode
        if not run:
            env["MIR_RESULT"] = str(base.with_suffix(".result"))
    cmd = [exe, "--mode", "mir6502", *options.split(), "-o", base.with_suffix(".xex")]
    if not run:
        cmd.extend(["--listing", base.with_suffix(".asm")])
    start_cpu = cpu()
    start = time.monotonic()
    proc = subprocess.run([*cmd, source], env=env, stdout=subprocess.PIPE, check=True)
    wall = time.monotonic() - start
    used = cpu() - start_cpu
    if mode != "release":
        [line] = [line for line in proc.stdout.splitlines() if b'"borrowed":' in line]
        base.with_suffix(".json").write_bytes(line + b"\n")
    for suffix in ([".xex"] if run else [".xex", ".asm"]):
        expected = args.out / f"{case}-release-0{suffix}"
        assert base.with_suffix(suffix).read_bytes() == expected.read_bytes(), base
    if not run and mode != "release":
        expected = args.out / f"{case}-census-0.result"
        assert base.with_suffix(".result").read_bytes() == expected.read_bytes(), base
    print(base.name, round(wall, 3), flush=True)
    return f"{wall:.6f}", f"{used:.6f}"


def qualify(args, case):
    for mode in ("release", "census", "check", "verify", "images", "layout", "profile"):
        invoke(args, case, mode)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def identity(out):
    source = "".join(f"{p} {digest(p)}\n" for p in sorted(Path("src").rglob("*.rs")))
    inputs = [*sorted(Path("samples/mr-robot").rglob("*.act")),
              Path("samples/tn/modern/TN.ACT"), Path("samples/tn/modern/LIB.ACT"),
              Path("embedded/modules/sys.act")]
    artifacts = {
        case: {ext: digest(out / f"{case}-{mode}-0.{ext}")
               for ext, mode in (("xex", "release"), ("asm", "release"), ("result", "census"))}
        for case in CASES
    }
    counts = {}
    for case in CASES:
        check = json.loads((out / f"{case}-check-0.json").read_text())
        labels = ("verification", "plain", "physical", "layout")
        counts[case] = {"borrowed": check["borrowed"],
                        "local": dict(zip(labels, check["local"])),
                        "prior": dict(zip(labels, check["prior"]))}
    data = dict(rust_tree_sha256=hashlib.sha256(source.encode()).hexdigest(),
                inputs_sha256={str(p): digest(p) for p in inputs}, artifacts_sha256=artifacts,
                rechecked_matches=counts)
    (out / "identity.json").write_text(json.dumps(data, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("out", "release", "probe"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--check-only", action="store_true")
    args = parser.parse_args()
    if not __debug__:
        parser.error("output comparisons require Python assertions")
    args.out.mkdir(parents=True)
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        list(pool.map(lambda name: qualify(args, name), CASES))
    identity(args.out)
    if args.check_only:
        return
    with (args.out / "timing.csv").open("w") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(["case", "round", "position", "mode", "wall_s", "cpu_s"])
        # Each mode occupies each position once.
        for run, order in enumerate(ORDERS, 1):
            for case in CASES:
                for pos, index in enumerate(order, 1):
                    mode = MODES[int(index)]
                    wall, used = invoke(args, case, mode, run)
                    writer.writerow([case, run, pos, mode, wall, used])
                    out.flush()


if __name__ == "__main__":
    main()
