"""Build the four selector settings in a disposable archive of slice six."""
import os
from pathlib import Path
import subprocess
import sys


def instrument(switches):
    text = switches.read_text()
    marker = "pub fn optimized() -> Self {\n        Self {"
    assert text.count(marker) == 1
    switches.write_text(text.replace(marker, marker + '''
            enable_row_address: std::env::var("ROWS").unwrap() != "release-base",
            enable_bounded_rows: matches!(std::env::var("ROWS").as_deref(), Ok("inline" | "table")),
            enable_row_tables: std::env::var("ROWS").unwrap() == "table",'''))


def main():
    out = Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=False)
    src = out / "source"
    src.mkdir()
    with subprocess.Popen(["git", "archive", "6dcba38c"], stdout=subprocess.PIPE) as archive:
        subprocess.run(["tar", "-xf", "-", "-C", src], stdin=archive.stdout, check=True)
        if archive.wait():
            raise RuntimeError("git archive failed")
    instrument(src / "src/mir6502/passes.rs")
    env = dict(os.environ, ROWS="release-base")
    env.pop("CARGO_TARGET_DIR", None)
    env.pop("ACTIONC_MIR6502_PEEPHOLES", None)

    def run(*cmd, **kwargs):
        subprocess.run(cmd, check=True, cwd=src, env=env, **kwargs)

    run("cargo", "build", "--release", "--locked", "--bin", "actionc", "--bin", "actionc-emit")
    names = ("release-base", "index", "inline", "table")
    for origin in ("3000", "41C7"):
        for name in names:
            folder = out / origin / name
            folder.mkdir(parents=True)
            env["ROWS"] = name
            for runtime in ("cart", "standalone"):
                base = folder / ("robot-" + runtime)
                args = ["--origin", "0x" + origin, "--runtime", runtime,
                        "--module-path", "samples/mr-robot/practice"]
                source = "samples/mr-robot/main.act"
                run("target/release/actionc", "--mode", "mir6502", *args, "--listing",
                    base.with_suffix(".asm"), "-o", base.with_suffix(".xex"), source)
                if runtime == "standalone" and origin == "3000":
                    with base.with_suffix(".trace").open("wb") as stream:
                        run("target/release/actionc-emit", "--profile", "modern", "--backend", "mir6502",
                            *args, "--trace-mir6502", folder / "trace", "--trace-routine", "r14",
                            "--trace-routine", "r17", "--trace-routine", "r19",
                            "--trace-max-bytes", "256000000", "--emit-load", source, stdout=stream)
                    assert base.with_suffix(".trace").read_bytes() == base.with_suffix(".xex").read_bytes()
    run("cargo", "build", "--release", "--locked", "--manifest-path",
        "tools/vm-runtime-tests/Cargo.toml", "--test", "mr_robot")
    for origin in ("3000", "41C7"):
        run(sys.executable, "-B", "docs/benchmarks/6502-codegen-refresh/practice.py", out / origin, *names)
    run(sys.executable, "-B", Path(__file__).resolve().with_name("compiled.py"), out / "3000", out / "41C7")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable assertions")
    main()
