"""Diagnose inlining on standalone -O2 in a disposable compiler checkout."""
import csv
import json
import re
from hashlib import sha256
from pathlib import Path
import subprocess as sp
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-standalone-profile"))
from measure import audit, build

REV = "4bf936051008510da986ace67acb1ded8189149a"
DEST = Path("build/leaf-eligibility").resolve()


def patch(path, edits):
    def instrument(text):
        for anchor, replacement in edits:
            if text.count(anchor) != 1:
                raise ValueError((path, anchor))
            text = text.replace(anchor, replacement)
        return text
    build.patch(path, instrument)


def instrument(mir):
    # The second classification only observes the next blocker. It never
    # supplies a candidate and still checks the original call sites.
    patch(mir / "analysis/leaf_routines.rs", [
        ("let candidate = (|| {", "let assess = |limit: bool| {"),
        ("classify_leaf(routine)?", "classify_leaf(routine, limit)?"),
        ("fn classify_leaf(routine: &MirRoutine)", "fn classify_leaf(routine: &MirRoutine, limit: bool)"),
        ("if requested {\n        (MAX_REQUESTED_BLOCKS, MAX_REQUESTED_OPS)",
         "if !limit { (usize::MAX, usize::MAX) } else if requested {\n"
         "        (MAX_REQUESTED_BLOCKS, MAX_REQUESTED_OPS)"),
        ("})();\n        match candidate {", '''};
        let candidate = assess(true);
        let reason = |r: &Result<LeafRoutine, &'static str>| r.as_ref().err().copied().unwrap_or("eligible");
        eprintln!("LEAF,{},{},{},{},{},{},{},{},{}", routine.id.0, routine.name,
            calls[&routine.id].len(), routine.blocks.len(),
            routine.blocks.iter().map(|b| b.ops.len()).sum::<usize>(),
            routine.blocks.iter().flat_map(|b| &b.ops).filter(|op| matches!(op, MirOp::Call { .. })).count(),
            routine.inline.requested(), reason(&candidate), reason(&assess(false)));
        match candidate {'''),
        ('return Err("operation-or-effects");', '''eprintln!("OP {} {:?}",routine.id.0,op);
                return Err("operation-or-effects");'''),
    ])
    patch(mir / "materialize/inlining.rs", [
        ("let mut trials = [0; 2];", "let mut skips = 0; let mut trials = [0; 2];"),
        ("if skip {", """if skip { skips += 1; }
            let experiment = std::env::var("LEAF_TRY_ESTIMATES").unwrap_or_default();
            if skip && experiment != "all" && experiment != skips.to_string() {"""),
    ])
    patch(mir / "selection/region.rs", [
        ("old.contracts_preserved_by(&output, &new).ok()?;", '''
        if let Err(change) = old.contracts_preserved_by(&output, &new) {
            eprintln!("LOSS {family:?} {ids:?}: {change:?}");
            if let Some(id) = change.routine {
                eprintln!("OLD {:?} NEW {:?}",old.get(id),new.get(id));
                if let Some(r) = output.routines.iter().find(|r| r.id == id) {
                    eprintln!("SLOTS {} {:?}",id.0,r.frame.zero_page_allocations);
                    for block in &r.blocks {
                        eprintln!("TRIAL {} {} {:?}",id.0,block.id.0,block.ops);
                    }
                }
            }
            return None;
        }'''),
    ])
    # Keep the failing comparisons in the local log so a pessimistic
    # timing bound can be traced back to the two instruction streams.
    patch(mir / "materialize/inlining_pairs.rs", [
        ("if x.params != y.params", '''eprintln!("BLOCKS {} {} {} {:?} {:?}",self.old.id.0,id.0,a.0,x.ops,y.ops);
            if x.params != y.params'''),
        ("if old.window(pc + 1..next)? != new.window(other + 1..following)? {",
         """if old.window(pc + 1..next)? != new.window(other + 1..following)? {
                        eprintln!("OPERAND {} {} {} {:?} {:?}", self.old.id.0,id.0,name,
                            old.window(pc + 1..next),new.window(other + 1..following));"""),
    ])
    # Identify the other trials from the timing audit in the same control.
    patch(mir / "materialize/scalar_captures.rs", [
        ("let attempted = affected.clone();", """let attempted = affected.clone();
        eprintln!("SCALAR {:?} forwarded {:?}, removed {:?}, kept {:?}",
            attempted,selection.forwarded,selection.removed,selection.kept);"""),
    ])
    method = "pub(super) fn does_not_grow(&self, old: &Self, id: RoutineId) -> bool {"
    patch(mir / "materialize/address_values.rs", [
        (method, method + """
        eprintln!("COST {id:?}: program {} -> {} routine {:?} -> {:?} homes {:?} -> {:?}",
            old.bytes,self.bytes,old.routine_bytes.get(&id),self.routine_bytes.get(&id),
            old.homes.get(&id),self.homes.get(&id));"""),
    ])
    patch(mir / "materialize.rs", [
        ("callee_scope::run(", """for r in &program.routines {
            if r.id.0 == 40 { eprintln!("BEFORE_SCOPE {} {:?}",r.id.0,r); }
        }
        callee_scope::run("""),
    ])


def compile_probe():
    DEST.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=DEST) as temp:
        src = Path(temp) / "tree"
        sp.run(["git", "worktree", "add", "-q", "--detach", src, REV], check=True)
        try:
            instrument(src / "src/mir6502")
            sp.run(["cargo", "build", "--release", "--locked", "--bin", "actionc", "--bin", "actionc-emit", "--lib",
                    "--target-dir", DEST / "target"], cwd=src, env=audit.ENV, check=True)
        finally:
            sp.run(["git", "worktree", "remove", "--force", src], check=True)


def run():
    case = "robot-full"
    rows = []
    for label in ("control", "1", "2", "all"):
        env = dict(audit.ENV, ACTIONC_MIR6502_PEEPHOLES="sites")
        env.pop("LEAF_TRY_ESTIMATES", None)
        if label != "control":
            env["LEAF_TRY_ESTIMATES"] = label
        image = DEST / (label + ".xex")
        proc = sp.run([DEST / "target/release/actionc", *audit.args(case), "--listing",
                       DEST / (label + ".asm"), "-o", image], capture_output=True, check=True, env=env)
        (DEST / (label + ".log")).write_bytes(proc.stderr)
        digest = sha256(image.read_bytes()).hexdigest()
        print(label, digest, digest == audit.expected_hash(case))
        if label == "control":
            assert digest == audit.expected_hash(case)
            with (DEST / "census.csv").open("w", newline="") as f:
                writer = csv.writer(f, lineterminator="\n")
                writer.writerow("id,routine,sites,blocks,ops,calls,requested,first,without_size_cap".split(","))
                for line in proc.stderr.decode().splitlines():
                    if line.startswith("LEAF,"):
                        writer.writerow(line.split(",")[1:])
        rows.append(check(case, label, env, image, digest))
    with (DEST / "outcomes.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def build_vm():
    root = Path("tools/vm-runtime-tests").resolve()
    cargo = sp.check_output(["cargo", "build", "--locked", "--manifest-path", root / "Cargo.toml",
                             "--message-format=json", "-p", "actionc-vm"], env=audit.ENV)
    vm, = [Path(f) for record in map(json.loads, cargo.splitlines())
           if record.get("target", {}).get("name") == "actionc_vm"
           for f in record.get("filenames", []) if f.endswith(".rlib")]
    release = DEST / "target/release"
    sp.run(["rustc", "--edition=2024", "-O", "-L", f"dependency={release}/deps",
            "-L", f"dependency={vm.parent}/deps", "--extern", f"actionc={release}/libactionc.rlib",
            "--extern", f"actionc_vm={vm}", "--test", root / "tests/mr_robot.rs",
            "-o", DEST / "mr_robot"], env=dict(audit.ENV, CARGO_MANIFEST_DIR=str(root)), check=True)


def check(case, label, env, image, digest):
    out = DEST / label / "O2" / case
    out.mkdir(parents=True, exist_ok=True)
    (out / "xex").write_bytes(image.read_bytes())
    with TemporaryDirectory(dir=out) as tmp:
        trace = Path(tmp) / "trace"
        command = [DEST / "target/release/actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *audit.args(case)[2:], "--trace-mir6502", trace, "--trace-routine", "r0",
                   "--trace-max-bytes", str(512 << 20), "--emit-load"]
        result = sp.run(command, env=env, check=True, capture_output=True)
        assert result.stdout == image.read_bytes()
        manifest = json.loads((trace / "manifest.json").read_text())
        assert manifest["status"] == "complete"
        counts = manifest["work"]
        with (trace / "events.jsonl").open() as events:
            selected = [e for e in map(json.loads, events) if e["kind"] in (
                "zp-fallback", "inline-selection", "inline-layout", "procedure-call-prediction",
                "inline-growth-estimate", "inline-expansion", "procedure-inline-replay",
                "inline-timing-blocked", "inline-path-cost", "inline-path-balance",
                "inline-balance-unavailable")]
        (out / "events.json").write_text(json.dumps(selected, indent=2))
    test = sp.run([DEST / "mr_robot", "--ignored", "--exact", "standalone_selected_full_frame",
                   "--nocapture"], env=dict(env, ACTIONC_SELECTION_IMAGE=str(out)),
                  stdout=sp.PIPE, stderr=sp.STDOUT)
    (out / "vm.log").write_bytes(test.stdout)
    assert test.returncode == 0 and b"test result: ok. 1 passed" in test.stdout
    frame = re.search(r"full play=(\d+) draw=(\d+) state=(.*)", test.stdout.decode())
    listing = (DEST / (label + ".asm")).read_text()
    calls = re.findall(r"\bJSR\.A proc_PLAY_Ladder\s+; \$([0-9A-F]+)", listing)
    row = dict(try_estimates=label, xex=image.stat().st_size, calls=len(calls),
               fallback=counts.get("zp_fallbacks", 0), play=frame[1], draw=frame[2],
               state=frame[3], sha256=digest)
    print(row, flush=True)
    return row


if __name__ == "__main__":
    compile_probe()
    build_vm()
    run()
