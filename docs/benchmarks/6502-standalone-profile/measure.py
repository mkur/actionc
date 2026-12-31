"""Measure standalone actionc on macOS, using the existing disposable phase probe."""
from collections import Counter
import csv
from pathlib import Path
from statistics import median
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-standalone-time-audit"))
import audit

REV = "d8780f5ee169deeaf269c65dd817d1b8427448d3"
WORK = audit.WORK = Path("build/standalone-profile").resolve()
audit.PROBE = WORK / "target/release"
import build

audit.STAGE.update({"preparation.finish_late": "late", "mod.begin_materialization": "late",
                    "mod.finish_late_selectors": "late", "mod.finalize_owned_image": "final_image",
                    "preparation.encode": "encode"})
build.REV = REV
hooks = build.HOOKS
hooks["mir6502/mod"] += " begin_materialization finish_late_selectors finalize_owned_image"
hooks["mir6502/emit"] = "populate_physical_memory"
hooks["mir6502/analysis/known_callees"] += " initialize_exit_facts solve_exit_facts analyze_register_preservation"
hooks["analysis/dominance"] = "from_graph"
hooks["mir6502/preparation"] = "finish_late encode"
hooks["mir6502/late_cleanup/mod"] = "select_for_emission measure collect_reads apply_traced"
hooks["mir6502/late_cleanup/preservation"] = "select_with_history check_scope replay"
hooks["mir6502/analysis/reaching_defs"] = "analyze"
hooks["mir6502/analysis/home_liveness"] = "with_entry_reads analyze_transfers"
hooks["mir6502/analysis/private_reads"] = "undefined_private_reads"
hooks["mir6502/analysis/cfg"] = "from_routine"
hooks["mir6502/materialize"] += (" run_prehome_canonicalization_group run_prehome_selection_group"
                                  " run_pre_home_cleanup_fixed_point")
hooks["mir6502/materialize/procedure"] += " compile"
hooks["nir/analysis/aggregate_regions"] = "analyze_aggregate_regions"
hooks["nir/analysis/storage"] = "analyze_program_storage"
hooks["nir/optimizer"] += " optimize_routine eliminate_dominated_pure_redundancy optimize_values_in_routine"


def compile_probe():
    def prepare(src):
        build.patch(src / "meter.rs", lambda s: s.replace("65_536", "262_144"))
    build.build(prepare)


def trace():
    audit.trace(("capture_batch_attempts", "capture_batch_wins", "capture_batch_fallbacks",
                 "pointer_deferred_checks", "pointer_cleanup_checks", "pointer_retained_checks",
                 "pointer_group_retries", "plan_form_passes", "sargs_trials",
                 "source_storage_inventory_builds", "materializations"))


def profile(case, symbols):
    groups = {"dataflow": "actionc::analysis::dataflow::solve_dataflow",
              "effects": "actionc::mir6502::analysis::effects::classify_op",
              "map_build": "actionc::mir6502::emit::populate_physical_memory",
              "address": "MirPhysicalMemory>::address",
              "ordinary": "MirPhysicalMemory>::ordinary",
              "cfg": "MirCfg>::from_routine",
              "machine": "MirMachineValueAvailability>::analyze_with_known_callees_and_memory_map"}
    for i in range(3):
        data = (WORK / case / f"{i}.txt").read_text()
        weights = audit.stacks(data, symbols)
        if not weights or weights != audit.stacks(data.replace("\n", "\r\n"), symbols):
            raise ValueError("inconsistent sample report")
        counts = Counter()
        for stack, n in weights.items():
            for name, marker in groups.items():
                if any(marker in frame for frame in stack):
                    counts[name] += n
            if any(frame.startswith(("_mi_", "__mi_")) for frame in stack):
                counts["mi"] += n
        yield dict(case=case, run=i, samples=sum(weights.values()),
                   **{key: counts[key] for key in [*groups, "mi"]})


def report():
    def read(name):
        with (WORK / name).open(newline="") as stream:
            return list(csv.DictReader(stream))

    checks = {"final_image_entries": "mod.finalize_owned_image", "byte_encodings": "preparation.encode",
              "late_materialization_entries": "mod.begin_materialization",
              "late_cleanup_entries": "mod.finish_emission_preparation",
              "procedure_tail_replays": "materialize.revise_procedures",
              "procedure_binding_replays": "materialize.rebind_procedures",
              "late_cleanup_preservation_replays": "all_replays",
              "regional_relinks": "emit/plan/linked/regional.revise",
              "source_storage_inventory_builds": "emit.populate_physical_memory"}
    names = audit.symbols(audit.BASE / "actionc")
    rows = {k: [] for k in ("summary", "phases", "scopes", "breakdown", "profile")}
    for work in read("work.csv"):
        case = work["case"]
        phases, scopes, cross = audit.timed_case(case)
        calls = {r["scope"]: r["calls"] for r in scopes}
        for field, scope in checks.items():
            if int(work[field]) != calls[scope]:
                raise ValueError((case, field, work[field], calls[scope]))
        runs = {(r["build"], int(r["pair"])): r for r in read("samples.csv") if r["case"] == case}
        stock = [int(runs["stock", i]["wall_us"]) for i in range(6)]
        cpu = [int(runs["stock", i]["cpu_us"]) for i in range(6)]
        delta = [int(runs["meter", i]["wall_us"]) - s for i, s in enumerate(stock)]
        root = next(r for r in scopes if r["scope"] == "cli.run_compiler")
        rows["summary"].append(dict(case=case, stock_ms=median(stock)/1000, cpu_ms=median(cpu)/1000,
                                    min_ms=min(stock)/1000, max_ms=max(stock)/1000,
                                    paired_overhead_ms=median(delta)/1000, worker_ms=root["ms"],
                                    requests=root["requests"], sha256=audit.expected_hash(case)))
        rows["phases"].extend(phases)
        rows["scopes"].extend(scopes)
        rows["breakdown"].extend(cross)
        rows["profile"].extend(profile(case, names))
    for name, data in rows.items():
        audit.save(name + ".csv", data)


if __name__ == "__main__":
    commands = {"build": compile_probe, "sample": audit.sample, "measure": audit.measure,
                "trace": trace, "report": report}
    for task in sys.argv[1:] or commands:
        commands[task]()
