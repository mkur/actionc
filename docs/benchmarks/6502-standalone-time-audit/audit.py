"""Audit standard standalone -O2 from the repository root on macOS."""
from collections import Counter
import csv
import json
from hashlib import sha256
from pathlib import Path
import re
import resource
from statistics import median
import subprocess as sp
import sys
from tempfile import TemporaryDirectory
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-zero-page-allocation"))
from study import CASES, ENV, args

WORK = Path("build/zp/audit").resolve()
BASE = Path("target/release").resolve()
PROBE = WORK / "target/release"


def save(name, rows):
    with (WORK / name).open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def run(case, binary, sample=None, warm=False):
    out = WORK / case
    out.mkdir(parents=True, exist_ok=True)
    path = out / "trial.xex"
    path.unlink(missing_ok=True)
    cmd = [binary, *args(case), "-o", path]

    def cpu():
        usage = resource.getrusage(resource.RUSAGE_CHILDREN)
        return usage.ru_stime + usage.ru_utime

    start = cpu()
    then = time.perf_counter_ns()
    with sp.Popen(cmd, env=ENV, stdout=sp.PIPE, stderr=sp.PIPE) as child:
        if sample is not None:
            sp.run(["sample", str(child.pid), "30", "1", "-file", out / f"{sample}.txt"],
                   stdout=sp.DEVNULL, stderr=sp.DEVNULL, check=True)
        data, err = child.communicate()
        wall_us = (time.perf_counter_ns() - then) // 1000
        cpu_us = round((cpu() - start) * 1e6)
        if child.returncode:
            raise RuntimeError(err.decode())
    if warm:
        (out / "diagnostics").write_bytes(err)
    if err != (out / "diagnostics").read_bytes() or sha256(path.read_bytes()).hexdigest() != expected_hash(case):
        raise ValueError(f"{case} changed diagnostics or image in {binary}")
    return data, dict(wall_us=wall_us, cpu_us=cpu_us)


def expected_hash(case):
    with (HERE.parent / "6502-zero-page-allocation/work.csv").open(newline="") as f:
        return next(r["sha256"] for r in csv.DictReader(f) if r["case"] == case and r["policy"] == "pool")


def sample():
    sp.run(["cargo", "build", "--release", "--locked", "--lib", "--bin", "actionc", "--bin", "actionc-emit"],
           env=ENV, check=True)
    for case in CASES:
        run(case, BASE / "actionc", warm=True)
    for n in range(3):
        for case in CASES:
            run(case, BASE / "actionc", n)
            print("sampled", case, n, flush=True)


def symbols(binary):
    def names(*flags):
        lines = sp.check_output(["nm", "-nU", *flags, binary], text=True)
        for line in lines.splitlines():
            address, kind, name = line.split(None, 2)
            if kind in ("t", "T"):
                yield address, name

    raw, pretty = list(names()), list(names("--demangle"))
    if [a for a, _ in raw] != [a for a, _ in pretty]:
        raise ValueError("symbol tables differ")
    return {r.removeprefix("_"): p.split("::<")[0] for (_, r), (_, p) in zip(raw, pretty)}


def measure():
    rows = []
    for case in CASES:
        run(case, BASE / "actionc", warm=True)
        for label in ("alloc", "actionc"):
            raw, _ = run(case, PROBE / label)
            if not raw.startswith(b"-1,cli.run_compiler,"):
                raise ValueError(f"{case} missing root event")
            (WORK / case / f"{label}.csv").write_bytes(raw)
        for n in range(6):
            pair = [("stock", BASE), ("meter", PROBE)]
            for label, root in pair if n % 2 == 0 else pair[::-1]:
                data, times = run(case, root / "actionc")
                if label == "meter":
                    (WORK / case / f"timed{n}.csv").write_bytes(data)
                rows.append(dict(case=case, pair=n, build=label, **times))
                print(case, n, label, times["wall_us"], flush=True)
                save("samples.csv", rows)


# Each event inherits a stage except at these boundaries. In particular,
# bind_initial calls the rest of the backend before it returns.
STAGE = {
    "cli.run_compiler": "frontend_and_cli",
    "compiler/linked.prepare": "linked_nir",
    "mod.generate_output_impl": "backend_other",
    "mod.prepare_emission_core": "core_setup",
    "selection.fixed": "initial_core",
    "emit/plan/linked.freeze": "initial_plan",
    "materialize/inlining.materialize_traced": "core_trials",
    "parameter_homes/initial.discover": "choose_homes",
    "preparation/leaf.bind_initial": "bind",
    "mod.finish_materialization": "late",
    "mod.finish_emission_preparation": "cleanup",
    "mod.finalize_image": "final_image",
    "parameter_homes/initial.validate": "check_homes",
}


def tree(file):
    events = []
    with file.open(newline="") as stream:
        for parent, label, nanos, requests in csv.reader(stream):
            p = int(parent)
            if (not events and (p != -1 or label != "cli.run_compiler")) or (events and not 0 <= p < len(events)):
                raise ValueError(f"{file}: bad parent {parent} for {label}")
            events.append((p, label, int(nanos), int(requests)))
    if not events:
        raise ValueError(f"{file}: empty profile")
    return events


def account(events):
    # Split the event tree at stage boundaries. Count scopes inclusively
    # within each stage. For unions, attribute each self cost only once.
    stages, scopes, cross = Counter(), Counter(), Counter()
    calls = Counter()
    stages_for_row, parents = [], []
    own = [value for _, _, value in events]
    for p, _, value in events[1:]:
        own[p] -= value

    def record(key, value):
        scopes[key] += value
        calls[key] += 1

    for i, (p, label, value) in enumerate(events):
        if own[i] < 0:
            raise ValueError(f"children exceed parent at {label}")
        stage = STAGE.get(label, stages_for_row[p] if p >= 0 else None)
        if label.startswith("core."):
            stage = "core_trials"
        stages_for_row.append(stage)
        names = parents[p] if p >= 0 else ()
        parents.append(names + (label,))
        stages[stage] += own[i]
        record(label, value)
        # These measurements have no nested stage boundaries.
        if label.startswith(("nir/verifier.", "analysis/", "verify.", "materialize.", "materialize/procedure.",
                             "emit/plan/linked/regional.", "late_cleanup/preservation.")):
            cross[stage, label] += value
            calls[stage, label] += 1
        if label.startswith("analysis/") and not any(s.startswith("analysis/") for s in names):
            record("selected_analyses", value)
            cross[stage, "selected_analyses"] += value
        if label.startswith(("analysis/", "verify.")) and not any(
                s.startswith(("analysis/", "verify.")) for s in names):
            record("selected_analyses_or_mir_verify", value)
            cross[stage, "selected_analyses_or_mir_verify"] += value
        if label.startswith("replay."):
            record("all_replays", value)
        if label == "analysis/known_callees.analyze_exit_facts" and "verify.verify_with_binding_phase" in names:
            record("exit_facts_in_verify", value)
        if label == "materialize.run_posthome_structural_group" and stage == "core_trials":
            if "materialize/procedure.lower" in names:
                record("trial_structural_in_lower", value)
            elif "materialize.finish_core_callee_tail" in names:
                record("trial_structural_in_tail", value)
            else:
                raise ValueError("unrecognized structural pass")
        if label == "nir/verifier.verify_program" and "nir.optimize_storage_values" in names:
            record("storage_loop_verify", value)
    if sum(stages.values()) != events[0][2]:
        raise ValueError("unaccounted time or allocations")
    return stages, scopes, cross, calls


def timed_case(case):
    root = WORK / case
    counts = tree(root / "alloc.csv")

    def collect(data, column):
        if [(p, name) for p, name, *_ in data] != [(p, name) for p, name, *_ in counts]:
            raise ValueError(f"{case}: different event trees")
        return account([(row[0], row[1], row[column]) for row in data])

    requests = collect(counts, 3)
    times = [collect(tree(root / f"timed{n}.csv"), 2) for n in range(6)]
    total = median(t[1]["cli.run_compiler"] for t in times)
    rows = [[], [], []]
    for kind in range(3):
        for key, count in requests[kind].items():
            values = [t[kind][key] for t in times]
            ns = median(values)
            row = dict(case=case)
            if kind == 0:
                row.update(stage=key)
            elif kind == 1:
                row.update(scope=key, calls=requests[3][key])
            else:
                row.update(stage=key[0], scope=key[1], calls=requests[3].get(key, ""))
            row.update(ms=round(ns / 1e6, 3), pct=round(100 * ns / total, 2), requests=count)
            if kind == 0:
                row.update(min_ms=round(min(values) / 1e6, 3), max_ms=round(max(values) / 1e6, 3))
            rows[kind].append(row)
    return rows


def trace(extra_fields=()):
    fields = ("zp_decisions zp_verified_images zp_fallbacks byte_encodings plan_layout_solves "
              "late_materialization_entries late_cleanup_entries final_image_entries "
              "procedure_planned_routines procedure_body_changes procedure_tail_replays "
              "procedure_binding_replays procedure_binding_invalidations procedure_lowering_hits "
              "procedure_local_compilations procedure_repeat_expansions regional_relinks "
              "late_cleanup_preservation_replays callee_analysis_visits").split()
    fields.extend(extra_fields)
    rows = []
    for case in CASES:
        with TemporaryDirectory(dir=WORK) as tmp:
            dest = Path(tmp) / "trace"
            command = [BASE / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                       *args(case)[2:], "--trace-mir6502", dest, "--trace-routine", "r0",
                       "--trace-max-bytes", str(512 << 20), "--emit-load"]
            result = sp.run(command, env=ENV, check=True, capture_output=True)
            data = json.loads((dest / "manifest.json").read_text())
            if data["status"] != "complete" or sha256(result.stdout).hexdigest() != expected_hash(case):
                raise ValueError(f"{case}: incomplete trace or different XEX")
            counts = data["work"]
            rows.append(dict(case=case, **{k: counts.get(k, 0) for k in fields}))
    save("work.csv", rows)


def stacks(report, names):
    # sample reports inclusive counts on an indented tree. Remove children
    # to recover each stack's weight, including samples within a parent.
    report = report.replace("\r\n", "\n")
    header = re.search(r"^ +(\d+) Thread_\d+: actionc\n", report, re.M)
    if not header:
        raise ValueError("actionc worker missing")
    graph = report[header.end():].split("Total number in stack", 1)[0]
    pattern = r"^([ +!|:]*)(\d+) (\S+)(?:  \(in ([^)]+)\)|$)"
    weights, stack = Counter(), []
    for prefix, samples, symbol, lib in re.findall(pattern, graph, re.M):
        depth, odd = divmod(len(prefix) - 6, 2)
        if odd or not 0 <= depth <= len(stack):
            raise ValueError("bad sample indentation")
        del stack[depth:]
        if stack:
            weights[tuple(stack)] -= int(samples)
        stack.append(names.get(symbol, symbol) if lib == "actionc" else lib or "?")
        weights[tuple(stack)] += int(samples)
    if min(weights.values()) < 0 or sum(weights.values()) != int(header[1]):
        raise ValueError("inconsistent sample weights")
    return {path: n for path, n in weights.items() if n and "actionc::cli::run_compiler" in path}


def profile(case, names):
    rows = []
    markers = dict(dataflow="actionc::analysis::dataflow::solve_dataflow",
                   classify_op="actionc::mir6502::analysis::effects::classify_op",
                   verify="actionc::mir6502::verify::verify_with_binding_phase",
                   expand="actionc::mir6502::materialize::expand_routines",
                   nir="actionc::compiler::linked::prepare")
    for n in range(3):
        raw = (WORK / case / f"{n}.txt").read_bytes().decode().replace("\r\n", "\n")
        samples = stacks(raw, names)
        if not samples or samples != stacks(raw.replace("\n", "\r\n"), names):
            raise ValueError("inconsistent sample report")
        malloc = "libsystem_malloc.dylib"
        row = dict(case=case, run=n, samples=sum(samples.values()),
                   malloc_leaf=sum(v for s, v in samples.items() if s[-1] == malloc),
                   malloc_stack=sum(v for s, v in samples.items() if malloc in s))
        for key, frame in markers.items():
            row[key] = sum(v for s, v in samples.items() if frame in s)
            row[key + "_malloc"] = sum(v for s, v in samples.items() if frame in s and malloc in s)
        # For dataflow, split by immediate caller. Use the first solve on
        # each stack, so nested calls cannot inflate the percentages.
        for key, symbol in [("reaching_defs", "MirReachingDefinitions"),
                            ("machine_values", "MirMachineValueAvailability"),
                            ("home_definitions", "MirHomeDefinitions")]:
            solve = markers["dataflow"]
            row[key] = sum(v for s, v in samples.items() if solve in s and symbol in s[s.index(solve) - 1])
        rows.append(row)
    return rows


def report(late_entry="mod.finish_materialization"):
    names = symbols(BASE / "actionc")
    profiles, summary, stages, scopes, cross = [], [], [], [], []
    with (WORK / "samples.csv").open(newline="") as stream:
        samples = list(csv.DictReader(stream))
    with (WORK / "work.csv").open(newline="") as stream:
        work = {r["case"]: r for r in csv.DictReader(stream)}
    for case in CASES:
        phases, functions, details = timed_case(case)
        calls = {r["scope"]: r["calls"] for r in functions}
        for field, scope in [
                ("procedure_tail_replays", "materialize.revise_procedures"),
                ("procedure_binding_replays", "materialize.rebind_procedures"),
                ("late_cleanup_preservation_replays", "all_replays"),
                ("regional_relinks", "emit/plan/linked/regional.revise"),
                ("late_materialization_entries", late_entry),
                ("late_cleanup_entries", "mod.finish_emission_preparation"),
                ("final_image_entries", "mod.finalize_image")]:
            if int(work[case][field]) != calls[scope]:
                raise ValueError(f"{case}: different trace and timer counts for {field}")
        stages.extend(phases)
        scopes.extend(functions)
        cross.extend(details)
        profiles.extend(profile(case, names))
        pairs = {(r["build"], int(r["pair"])): r for r in samples if r["case"] == case}
        stock = [int(pairs["stock", i]["wall_us"]) for i in range(6)]
        cpu = [int(pairs["stock", i]["cpu_us"]) for i in range(6)]
        meter = [int(pairs["meter", i]["wall_us"]) for i in range(6)]
        delta = [m - s for m, s in zip(meter, stock)]
        root = next(r for r in functions if r["scope"] == "cli.run_compiler")
        summary.append(dict(case=case, stock_ms=median(stock) / 1000, cpu_ms=median(cpu) / 1000,
                            min_ms=min(stock) / 1000, max_ms=max(stock) / 1000,
                            meter_ms=median(meter) / 1000, paired_delta_ms=median(delta) / 1000,
                            worker_ms=root["ms"], requests=root["requests"], sha256=expected_hash(case)))
    for name, rows in [("summary", summary), ("phases", stages), ("scopes", scopes),
                       ("breakdown", cross), ("profile", profiles)]:
        save(name + ".csv", rows)


if __name__ == "__main__":
    commands = {"sample": sample, "measure": measure, "trace": trace, "report": report}
    if not sys.argv[1:] or any(name not in commands for name in sys.argv[1:]):
        sys.exit("usage: audit.py sample measure trace report")
    for name in sys.argv[1:]:
        commands[name]()
