"""Replay the frozen VM tests with exact object comparisons before executing."""
import os
from pathlib import Path
import subprocess
import sys

from matrix import BENCH, cases, read, write

TESTS = Path("tools/vm-runtime-tests/tests").resolve()
TESTS_TO_RUN = {
    "tn_dispatch": ["--ignored", "optimization_goal_directory_panel_and_copy_cycles"],
    "mr_robot": ["practice_frame_cost"],
    "reaction": ["matches_reaction"],
    "kalscope": ["kalscope_matches_the_row_tables"],
    "home_admission": ["plasma_keeps_startup_homes"],
}


def compile_vm(work, source, out, *flags):
    deps = work / "vm/release/deps"
    args = ["rustc", "--edition", "2024", "-O", "-Awarnings", "-L", f"dependency={deps}"]
    for lib in ("actionc", "actionc_vm"):
        path, = deps.glob(f"lib{lib}-*.rlib")
        args.extend(["--extern", f"{lib}={path}"])
    subprocess.run([*args, *flags, source, "-o", out], check=True,
                   env=dict(os.environ, CARGO_MANIFEST_DIR=str(TESTS.parent)))


def instrument(name, source):
    source = source.replace("\r\n", "\n").replace('#[path = "support/', f'#[path = "{TESTS}/support/')
    if name == "tn_dispatch":
        marker = 'eprintln!("{source} {runtime:?} {goal:?} {} bytes", compiled.object_bytes().len());'
        probe = '''
        let name = if debug { "tndbg" } else { "tn" };
        let rt = if runtime == Runtime::ActionCart { "cart" } else { "standalone" };
        let opt = if goal == Balanced { "O2" } else { "Os" };
        verify(compiled.object_bytes(), &format!("{opt}/{name}-{rt}"));
        '''
    elif name == "reaction":
        marker = 'let image = compile_file(&source, &options).unwrap();'
        probe = '''
        if mode == CompileMode::Mir6502 {
            let name = sample.strip_suffix(".act").unwrap();
            let rt = if runtime == Runtime::ActionCart { "cart" } else { "standalone" };
            verify(image.object_bytes(), &format!("O2/{name}-{rt}"));
        }
        '''
    elif name == "kalscope":
        # Exercise the original options and both measured layouts with the same checks.
        original = "CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime)"
        assert source.count(original) == 1
        source = source.replace(original, '''match std::env::var("LANE").unwrap().as_str() {
            "original" => OPTIONS,
            "O2" => OPTIONS.with_origin(0x5000),
            "Os" => OPTIONS.with_origin(0x5000).with_optimization_goal(actionc::compiler::OptimizationGoal::Size),
            _ => unreachable!(),
        }'''.replace("OPTIONS", original))
        marker = "let listing = compiled.source_listing();"
        probe = '''
        let lane = std::env::var("LANE").unwrap();
        let rt = if runtime == Runtime::ActionCart { "cart" } else { "standalone" };
        if lane != "original" {
            verify(compiled.object_bytes(), &format!("{lane}/kalscope-{rt}"));
        }
        '''
    elif name == "home_admission":
        source = source.replace('#[path = "home_admission/', f'#[path = "{TESTS}/home_admission/')
        source = source.replace('include_str!("../../../', f'include_str!("{TESTS}/../../../')
        marker = '''let startup = [("BUILDHUES", 3), ("FILLPAGE", 5), ("BUILDDLIST", 5)];'''
        assert source.count(marker) == 1
        marker = marker + source.split(marker)[1].split(".unwrap();")[0] + ".unwrap();"
        probe = '''
        if runtime == Runtime::ActionCart {
            verify(&actionc::codegen::format_load_file(&out), "O2/plasma-cart");
        }
        '''
    else:
        marker = 'let image = Game::compile("samples/mr-robot/main.act");'
        probe = 'verify(image.object_bytes(), "O2/robot-standalone");'
    assert source.count(marker) == 1
    return source.replace(marker, marker + "\n" + probe) + '''
fn verify(actual: &[u8], name: &str) {
    let path = std::path::Path::new(&std::env::var("AUDIT").unwrap()).join(format!("{name}.xex"));
    assert!(actual == std::fs::read(path).unwrap(), "{name}");
    eprintln!("Verified {name}");
}
'''


def replay(work, name):
    source = (TESTS / (name + ".rs")).read_text()
    edited = instrument(name, source)
    assert edited == instrument(name, source.replace("\n", "\r\n"))
    rust = work / (name + ".rs")
    rust.write_text(edited)
    compile_vm(work, rust, work / name, "--test")
    with (work / (name + ".log")).open("w") as log:
        for lane in (["original", "O2", "Os"] if name == "kalscope" else ["original"]):
            subprocess.run([work / name, "--nocapture", "--test-threads", "1", *TESTS_TO_RUN[name]],
                           stdout=log, stderr=subprocess.STDOUT, check=True,
                           env=dict(os.environ, AUDIT=str(work), LANE=lane, ACTIONC_TN_HOME_CYCLES="1"))
    output = (work / (name + ".log")).read_text()
    assert output.count("Verified ") == {"tn_dispatch": 8, "mr_robot": 1, "reaction": 4,
                                         "kalscope": 4, "home_admission": 1}[name]
    print(name, "passed", flush=True)


def ordered_writes(work):
    exe = work / "measure"
    compile_vm(work, BENCH / "6502-loop-layout/measure.rs", exe)
    inputs, checks = [], []
    for row in read(work / "cycles.csv"):
        proc = row["procedure"]
        if proc not in ("BENCH.BSORT.Run", "BENCH.SIEVE1028.Run", "BENCH.SIEVE1899.Run"):
            continue
        case, goal = row["case"], row["goal"]
        lo = int(row["start"][1:], 16)
        hi = lo + int(row["procedure_bytes"])
        obj = work / goal / (case + ".xex")
        tag = case.split("-")[-1]
        inputs.append(f"{tag}\t{proc.split('.')[1]}\t{obj}\t{lo:X}\t{hi:X}\n")
        checks.append(row)
    result = subprocess.check_output([exe], input="".join(inputs), text=True)
    records = result.splitlines()
    assert len(records) == len(checks) == 54
    rows = []
    for r, record in zip(checks, records):
        rt, kernel, lo, size, total, local, penalty, model, _, writes, _, _ = record.split(",")
        assert r["case"].endswith("-" + rt) and kernel == r["procedure"].split(".")[1]
        assert ("$" + lo, size, penalty, model) == (r["start"], r["procedure_bytes"],
                                                   r["branch_page_cycles"], r["cycles"]), record
        rows.append(dict(case=r["case"], goal=r["goal"], procedure=r["procedure"],
                         vm_total=total, vm_local=local, branch_page_cycles=penalty,
                         corrected_local=model, ordered_writes=writes))
    write(work / "ordered-writes.csv", rows)
    print("54 ordered write checks passed", flush=True)


if __name__ == "__main__":
    work = Path(sys.argv[1]).resolve()
    cases(work)
    for name in sys.argv[2:] or [*TESTS_TO_RUN, "ordered"]:
        if name == "ordered":
            ordered_writes(work)
        else:
            replay(work, name)
