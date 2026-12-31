"""Time the verifier query in a disposable standalone release build."""
import csv
from hashlib import sha256
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
PREVIOUS = HERE.parent / "6502-verification-handoffs"
sys.path.insert(0, str(PREVIOUS))
from qualify import cli, export

WORK = cli.WORK = Path("build/private-reads").resolve()
FULL = "MirHomeDefinitions::analyze(routine, &cfg).undefined_private_reads()"
PRIVATE = "super::analysis::private_reads::undefined_private_reads(routine, &cfg)"


def images():
    with (PREVIOUS / "work.csv").open(newline="") as stream:
        return {r["case"]: r["sha256"] for r in csv.DictReader(stream) if r["policy"] == "binding"}


def instrument(tree, expression):
    source = Path(tree) / "src/mir6502/verify.rs"
    text = source.read_text()
    if expression == PRIVATE:
        # Time the candidate call directly in the disposable export.
        start = text.index('let missing = if matches!(option_env!("ACTIONC_PRIVATE_READS")')
        loop = "for (site, home) in missing {"
        site = text[start:text.index(loop, start) + len(loop)]
        text = text.replace("use super::analysis::home_definitions::MirHomeDefinitions;", "")
    else:
        site = f"for (site, home) in {expression} {{"
    if text.count(site) != 1:
        raise ValueError(f"verifier query moved in {source}")
    source.write_text(text.replace(site, f"""let start = std::time::Instant::now();
        let missing = {expression};
        let nanos = start.elapsed().as_nanos();
        eprintln!("private-reads,{{}},{{}}", nanos, missing.len());
        for (site, home) in missing {{"""))


def build(name, revision, expression):
    target = WORK / name / "target"
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as tree:
        export(revision, tree)
        instrument(tree, expression)
        sp.run(["cargo", "build", "--release", "--locked", "--bin", "actionc", "--target-dir", target],
               cwd=tree, env=cli.ENV, check=True)


def run(name, case):
    path = cli.folder(name, case) / "image.xex"
    path.unlink(missing_ok=True)
    out = sp.run([cli.release(name) / "actionc", *cli.args(case), "-o", path],
                 env=cli.ENV, capture_output=True, check=True, text=True)
    if sha256(path.read_bytes()).hexdigest() != images()[case]:
        raise ValueError(f"{name} {case}: unexpected XEX")
    times = []
    issues = 0
    diagnostics = []
    for line in out.stderr.splitlines(keepends=True):
        if not line.startswith("private-reads,"):
            diagnostics.append(line)
            continue
        _, ns, count = line.split(",")
        times.append(int(ns))
        issues += int(count)
    (path.parent / "diagnostics").write_text("".join(diagnostics))
    if not times:
        raise ValueError("no measurements")
    return dict(case=case, calls=len(times), reads=issues, scope_us=round(sum(times) / 1000))


def measure(name):
    rows = []
    for case in cli.CASES:
        run(name, case)
        for sample in range(3):
            rows.append(dict(sample=sample, **run(name, case)))
            print(name, rows[-1], flush=True)
    cli.save(f"{name}.csv", rows)


if __name__ == "__main__":
    for name in sys.argv[1:] or ["baseline", "candidate"]:
        revision, query = {"baseline": ("b16240c2", FULL), "candidate": ("a49f8192", PRIVATE)}[name]
        build(name, revision, query)
        measure(name)
