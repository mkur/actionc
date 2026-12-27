"""Count visits to instruction addresses in the frozen, checked application workloads."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from matrix import HERE, cases, read
from vm import TESTS, TESTS_TO_RUN, compile_vm, instrument

DUMP = '''
fn dump(label: String, visits: &[u64]) {
    for (pc, n) in visits.iter().enumerate() {
        if *n > 0 { println!("visit {label} {pc:04X} {n}"); }
    }
}
'''


def once(text, key, new):
    assert text.count(key) == 1, key
    return text.replace(key, new)


def driver(name, text, count):
    text = text.replace("\r\n", "\n")
    if name == "placement_trials":
        text = text.replace('#[path = "support/', f'#[path = "{TESTS}/support/')
    else:
        text = instrument(name, text)
    if not count:
        return text
    if name == "mr_robot":
        key = "let mut charge = |pc: u16, cost| cycles[usize::from(pc)] += cost;"
        text = once(text, key, '''
        let mut visits = vec![0u64; 65536];
        let mut charge = |pc: u16, cost| {
            visits[pc as usize] += 1;
            cycles[pc as usize] += cost;
        };''')
        key = "let costs = routine_costs(&lf, &cycles);"
        text = once(text, key, 'dump(format!("practice-{actors}"), &visits);\n' + key)
    elif name == "reaction":
        key = "let mut frames = 0;"
        text = once(text, key, key + " let mut visits = [vec![0u64; 65536], vec![0u64; 65536]];")
        key = "vm.step_cpu().unwrap();"
        text = once(text, key, "visits[usize::from(frames != 0)][pc as usize] += 1; " + key)
        key = 'let lane = format!("{sample} {mode:?} {runtime:?}");'
        text = once(text, key, key + '''
            if mode == CompileMode::Mir6502 {
                let rt = if runtime == Runtime::ActionCart { "cart" } else { "standalone" };
                for (i, phase) in ["first", "updates"].iter().enumerate() {
                    dump(format!("{sample}-{rt}-{phase}"), &visits[i]);
                }
            }''')
    else:
        text = once(text, "struct SortClock {", "struct SortClock { visits: Vec<u64>,")
        text = once(text, "let mut clock = SortClock {", "let mut clock = SortClock { visits: vec![0;65536],")
        key = "if pc == self.entry && self.start.is_none() {"
        text = once(text, key, "self.visits[pc as usize] += 1; " + key)
        key = 'println!("{demo}-{name} {order} {}", clock.cycles.unwrap());'
        text = once(text, key, key + ' dump(format!("{demo}-{name}-{order}"), &clock.visits);')
    return text + DUMP


def run(work, name, count):
    src = (TESTS / (name + ".rs")).read_text()
    edited = driver(name, src, count)
    assert edited == driver(name, src.replace("\n", "\r\n"), count)
    exe = work / (name + ("_visits" if count else "_control"))
    exe.with_suffix(".rs").write_text(edited)
    compile_vm(work, exe.with_suffix(".rs"), exe, "--test")
    args = TESTS_TO_RUN.get(name, ["--ignored", "measured_sort_entries_preserve_data_and_stack"])
    result = subprocess.run([exe, "--nocapture", "--test-threads", "1", *args], text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            env=dict(os.environ, AUDIT=str(work), ACTIONC_PLACEMENT_IMAGES=str(work)))
    exe.with_suffix(".log").write_text(result.stdout)
    assert result.returncode == 0 and "test result: ok." in result.stdout, exe
    return result.stdout


def main(work):
    cases(work)
    ranges = read(HERE / "procedures.csv")
    for number, label, proc in ((1, "Sort", "SortB"), (2, "Sort2", "SortS")):
        for rt in ("cart", "standalone"):
            case = f"sort-dm{number}-{rt}"
            r, = [r for r in ranges if r["case"] == case and r["procedure"] == proc]
            stem = work / f"{label}-{rt}"
            shutil.copyfile(work / "O2" / (case + ".xex"), stem.with_suffix(".xex"))
            stem.with_suffix(".entry").write_text(str(int(r["O2_start"][1:], 16)))
    visits = {}
    for name in ("placement_trials", "mr_robot", "reaction"):
        ref = run(work, name, False)
        measured = run(work, name, True)
        pattern = r"actors=.*|mr-robot,.*|(?:boing|lander).act Mir6502 .*|Sort2?-\w+ \d \d+"
        counters = re.findall(pattern, ref)
        assert counters and counters == re.findall(pattern, measured)
        for label, pc, n in re.findall(r"visit (\S+) ([A-F0-9]{4}) (\d+)", measured):
            visits.setdefault(label, {})[pc] = int(n)
        print(name, "matches the original VM counters", flush=True)
    assert len(visits) == 16
    (work / "visits.json").write_text(json.dumps(visits))


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
