"""Generate the post-scheduling profile outside the compiler checkout."""
from pathlib import Path
import re
import runpy
import sys


def eager_fields(pre, edit):
    edit(pre, "    source: &'a MirRoutine,",
         "    measured: [crate::tn_time::Field; 6],\n    source: &'a MirRoutine,")
    edit(pre, "        Ok(Self {", """
        let mut measured: [crate::tn_time::Field; 6] = Default::default();
        Ok(Self {""")
    edit(pre, "            routine: routine_snapshot,", "            routine: routine_snapshot, measured,")
    for i, name in enumerate(["use_def", "reaching_definitions", "temp_liveness", "home_liveness",
                              "dominance", "param_availability"]):
        prefix = "            " + name + ": "
        line, = [s for s in pre.read_text().splitlines() if s.startswith(prefix)]
        expr = line[len(prefix):-1]
        edit(pre, line, prefix + f'measured[{i}].measure("{name}", || {expr}),')
        marker = "        &self." + name + "\n"
        edit(pre, marker, f"        self.measured[{i}].read();\n" + marker)


def generate(dest, measure_fields=eager_fields):
    here = Path(__file__).resolve().parent
    original = here.parent / "6502-tn-reprofile/instrument.py"
    runpy.run_path(str(original))["instrument"](dest)
    src = dest / "instrumented/src"
    mir = src / "mir6502"

    def edit(path, old, new):
        text = path.read_text()
        if text.count(old) != 1:
            raise ValueError((path, old))
        path.write_text(text.replace(old, new))

    def scope(module, name, label, extra=""):
        path = mir / (module + ".rs")
        body = path.read_text()
        match = re.search(r"\bfn " + name + r"(?:<[^\n{]*>)?\(", body)
        pos = body.index("{", match.end()) + 1
        hook = f'\nlet _scope = crate::tn_time::enter("{label}");{extra}\n'
        path.write_text(body[:pos] + hook + body[pos:])

    timer = src / "tn_time.rs"
    edit(timer, "calls: Vec<(String, usize, String)>,", """
    calls: Vec<(String, Option<usize>, Vec<usize>, String, u128, u128)>,
    active: Vec<usize>,
    fields: BTreeMap<&'static str, [u128; 4]>,""")
    old = timer.read_text()
    edit(timer, old[old.index("pub fn observe"):old.index("pub fn finish")],
         (here / "observations.rs").read_text())
    edit(timer, "assert!(s.stack.is_empty());",
         "assert!(s.stack.is_empty() && s.active.is_empty());")
    edit(timer, '"calls": s.calls', '"calls": s.calls, "fields": s.fields')
    for module, refs in [("emit", "references"), ("verify", "&[]"),
                         ("analysis/known_callees", "&[]")]:
        path = mir / (module + ".rs")
        line, = [s for s in path.read_text().splitlines() if "tn_time::observe(" in s]
        edit(path, line, "    let _observation = " + line.strip()[:-2] + ", " + refs + ");")

    measure_fields(mir / "analysis/prehome.rs", edit)
    scope("analysis/prehome", "new", "pre_snapshot")
    for name, label in [("run_fixed_point_by_key", "pre_driver"),
                        ("run_fixed_point_with_maps", "post_driver")]:
        scope("rewrite/driver", name, label,
              "let _family=crate::tn_time::enter(self.trace_family);")
    scope("analysis/machine_values", "analyze_with_known_callees_and_memory_map", "value_flow")
    for name in ["analyze_register_preservation", "summarize_routine_reads", "summarize_routine_writes"]:
        scope("analysis/known_callees", name, name)
    for name in ["read_observations", "apply_traced", "callee_contracts_preserved"]:
        scope("late_cleanup/mod", name, name)
    scope("late_cleanup/pruning", "select", "pruning")
    scope("late_cleanup/register_reuse", "apply", "register_reuse")
    edit(mir / "late_cleanup/preservation.rs", "        for d in &self.decisions {", """
        for d in &self.decisions {
            let _replay = crate::tn_time::enter(Box::leak(format!("replay_{:?}", d.family).into_boxed_str()));""")
    edit(mir / "verify.rs", "Err(verifier.diagnostics)",
         'crate::tn_time::count("failed_checks",1); Err(verifier.diagnostics)')


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
