"""Generate the temporary TN profiling build from the repository root.

The destination must be a scratch directory outside the checkout. The script
copies Rust sources and links read-only build inputs from the measured tree.
"""

from pathlib import Path
import re
import shutil
import sys


def instrument(dest):
    root = Path.cwd()
    if dest == root or root in dest.parents:
        raise ValueError("use a temporary directory outside the checkout")
    tree = dest / "instrumented"
    tree.mkdir()
    src = tree / "src"
    shutil.copytree("src", src)
    inputs = ("Cargo.toml Cargo.lock build.rs build_support crates embedded corpora "
              "roms fixtures runtime samples tools docs")
    for item in inputs.split():
        (tree / item).symlink_to(root / item, target_is_directory=Path(item).is_dir())
    shutil.copyfile(Path(__file__).with_name("timer.rs"), src / "tn_time.rs")
    with (src / "lib.rs").open("a") as f:
        f.write("\npub mod tn_time;\n")

    def file(module):
        return src / "mir6502" / (module + ".rs")

    def edit(module, before, after):
        path = file(module)
        text = path.read_text()
        if text.count(before) != 1:
            raise ValueError((module, before))
        path.write_text(text.replace(before, after))

    def enter(module, fn, label=None, extra=""):
        path = file(module)
        text = path.read_text()
        match = re.search(r"\bfn " + fn + r"(?:<[^\n{]*)?\(", text)
        pos = text.index("{", match.end()) + 1
        name = label or f'"{fn}"'
        hook = f"\n    let _timer=crate::tn_time::enter({name});{extra}\n"
        path.write_text(text[:pos] + hook + text[pos:])

    scopes = {
        "mod": ("generate_output_impl lower_program prepare_emission_input "
                "finish_materialization finish_emission_preparation"),
        "emit": "emitted_size_for_layout_traced emission_probe_for_layout_traced",
        "parameter_homes": "select_output select_placements propose_with_layout",
        "parameter_homes/physical": "verify_relocation check_entering_homes",
        "parameter_homes/cross_call": "propose_configured",
        "parameter_homes/consolidation": "propose",
        "parameter_homes/spills": "place_at",
        "preparation": "resume_output",
        "late_cleanup/mod": "select measure apply_with_observations",
        "late_cleanup/preservation": "validate",
        "materialize": ("materialize_core finish_core_callee_tail "
                        "run_posthome_structural_group run_posthome_cleanup_group"),
        "analysis/posthome": "new_with_known_callees_and_memory_map",
        "analysis/known_callees": "solve_exit_facts",
    }
    for module, names in scopes.items():
        for fn in names.split():
            enter(module, fn)
    enter("mod", "finalize_image", '"finalize_output"')
    enter("trace", "run", "stage")
    enter("trace", "count", '"counter"', "crate::tn_time::count(counter,n);")
    enter("late_cleanup/preservation", "select",
          'Box::leak(format!("family_{family:?}").into_boxed_str())')
    enter("parameter_homes", "try_proposal", "stage")
    enter("parameter_homes/physical", "verify", '"physical_verify"')
    enter("emit", "emit_input", '"emit_program_with_reference_programs_traced"', extra="""
    let (mir, origin) = (input.program(), input.origin());
    crate::tn_time::observe(format!("emit/{origin}/{physical_memory}/refs{}",references.len()),mir);""")
    enter("verify", "verify_with_binding_phase", extra="""
    crate::tn_time::observe(format!("verify/{phase:?}/{bindings_ready}/{origin}"),program);""")
    callees = "analysis/known_callees"
    enter(callees, "analyze_exit_facts", extra="""
    let _policy=crate::tn_time::enter(if mutable_return_flags {"flags"} else if source_home_origin.is_some() {"source-homes"} else if normal.is_some() {"residence"} else {"rewrite"});
    crate::tn_time::observe(format!("analysis/{mutable_return_flags}/{}/{source_home_origin:?}",normal.is_some()),program);""")
    line = "        for _ in 0..=program.routines.len() {"
    edit(callees, line, line + '\n            crate::tn_time::count("solve_rounds",1);')
    line = "let mut summary = summarize_mir_routine(view,"
    edit(callees, line, 'crate::tn_time::count("summarized_routines",1); ' + line)

    post = "analysis/posthome"
    for field in ("home_definitions", "home_liveness", "machine_liveness",
                  "machine_values", "param_availability"):
        body = file(post).read_text()
        eager = re.search(r"            " + field + r": (Mir[^;]+?\)),\n", body)
        if eager:
            expr = eager[1]
        else:
            start = body.index(".get_or_init(||", body.index(" fn " + field + "(&self)"))
            start += len(".get_or_init(||")
            depth = 1
            for end in range(start, len(body)):
                depth += (body[end] == "(") - (body[end] == ")")
                if not depth:
                    break
            expr = body[start:end]
        wrapped = '{let _part=crate::tn_time::enter("' + field + '");' + expr + '}'
        edit(post, expr, wrapped)

    comparisons = "materialize/captured_comparisons"
    for call, label in [
        ("fallback(original.clone(), false)?", "comparison_baseline"),
        ("fallback(selected.clone(), false).ok()", "comparison_proposal"),
    ]:
        text = file(comparisons).read_text()
        count = text.count(call)
        if count != (2 if "selected" in call else 1):
            raise ValueError(call)
        parts = text.split(call)
        result = parts[0]
        for index, suffix in enumerate(parts[1:]):
            scope = "comparison_recheck" if index else label
            result += '{let _cmp=crate::tn_time::enter("' + scope + '"); ' + call + '}' + suffix
        file(comparisons).write_text(result)
    line = '        trace.decision("captured_comparisons",'
    edit(comparisons, line, '''        crate::tn_time::count("comparison_candidates",candidates.len());
        crate::tn_time::count("comparison_accepted",accepted.len());
''' + line)

    driver = Path("tools/compare6502/placement_trials.rs").read_text()
    driver = driver.replace('"../../', '"' + root.as_posix() + '/')
    driver = driver.replace('let start = Instant::now();',
                            'let start = Instant::now(); let total = actionc::tn_time::enter("total");')
    driver = driver.replace('let seconds = start.elapsed().as_secs_f64();',
                            'drop(total); let seconds = start.elapsed().as_secs_f64();')
    driver = driver.replace('println!("{seconds:.6}");', 'actionc::tn_time::finish();')
    (dest / "driver.rs").write_text(driver)


if __name__ == "__main__":
    instrument(Path(sys.argv[1]).resolve())
