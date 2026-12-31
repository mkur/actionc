"""Reprofile the standalone compiler with the original phase and stack accounting."""
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-standalone-time-audit"))
import audit

WORK = audit.WORK = Path("build/zp/reaudit").resolve()
audit.PROBE = WORK / "target/release"
import build

REV = "49c23ffb248b39d3db1e6b4922f070c2101241a6"
audit.STAGE.update({"preparation.finish_late": "late", "mod.begin_materialization": "late",
                    "mod.finish_late_selectors": "late"})

# Extra hooks retain equality witnesses only during a separate census.
OBSERVE = {
    "verify.verify_with_binding_phase": (
        'program(N, program, format_args!("{phase:?}/{bindings_ready}/{origin}/{}", homes.is_some()))'),
    "analysis/known_callees.analyze_exit_facts": (
        'program(N, program, format_args!("{}-{:?}", if mutable_return_flags { "immutable" } '
        'else if source_home_origin.is_some() { "source-homes" } else if normal.is_some() '
        '{ "residence" } else { "rewrite" }, source_home_origin))'),
    "materialize.finish_core_callee_tail": 'program(N, program, format_args!("tail/{object_origin}"))',
    "analysis/home_definitions.analyze": "routine(N, routine, cfg, None)",
    "analysis/reaching_defs.analyze": "routine(N, routine, cfg, None)",
    "analysis/machine_values.analyze_with_known_callees_and_memory_map":
        "routine(N, routine, cfg, Some((known_callees, memory_map)))",
}


def prepare(src):
    # Reuse the event index to join the census to every timed and allocation tree.
    build.patch(src / "meter.rs", lambda s: s.replace("Guard(usize,", "Guard(pub usize,")
                .replace("65_536", "131_072"))
    module = src / "mir6502"
    build.patch(module / "mod.rs", lambda s: s + "\nmod audit_inputs;\n")
    (module / "audit_inputs.rs").write_bytes((HERE / "inputs.rs").read_bytes())
    for label, probe in OBSERVE.items():
        name, fn = label.split(".")

        def insert(code):
            marker = f'let _phase_clock = crate::meter::enter("{label}");'
            assert code.count(marker) == 1
            if name != "analysis/known_callees":
                pos = code.rindex("fn " + fn + "(", 0, code.index(marker))
                line = code.rindex("\n", 0, pos) + 1
                code = code[:line] + "#[track_caller]\n" + code[line:]
            call = probe.replace("(N,", "(_phase_clock.0,")
            return code.replace(marker, marker + "\n    crate::mir6502::audit_inputs::" + call + ";")

        build.patch(module / (name + ".rs"), insert)


def compile_probe():
    build.REV = REV
    hooks = build.HOOKS
    hooks["mir6502/mod"] += " begin_materialization finish_late_selectors"
    hooks["mir6502/preparation"] = "finish_late"
    hooks["mir6502/late_cleanup/mod"] = "select_for_emission measure"
    hooks["mir6502/late_cleanup/preservation"] = "select_with_history check_scope replay"
    hooks["mir6502/analysis/reaching_defs"] = "analyze"
    build.build(prepare)


def census():
    for case in audit.CASES:
        root = WORK / case
        audit.run(case, audit.BASE / "actionc", warm=True)
        audit.ENV["ACTIONC_AUDIT_INPUTS"] = str(root / "inputs.csv")
        try:
            data, _ = audit.run(case, audit.PROBE / "actionc")
            (root / "census.csv").write_bytes(data)
        finally:
            del audit.ENV["ACTIONC_AUDIT_INPUTS"]
        print("compared inputs", case, flush=True)


def trace():
    audit.trace(("capture_batch_attempts", "capture_batch_wins", "capture_batch_fallbacks",
                 "pointer_deferred_checks", "pointer_cleanup_checks", "pointer_retained_checks",
                 "pointer_group_retries"))


def report():
    audit.report("mod.begin_materialization")
    from repeated import summarize
    summarize()


if __name__ == "__main__":
    commands = {"build": compile_probe, "sample": audit.sample, "census": census,
                "measure": audit.measure, "trace": trace, "report": report}
    for task in sys.argv[1:] or commands:
        commands[task]()
