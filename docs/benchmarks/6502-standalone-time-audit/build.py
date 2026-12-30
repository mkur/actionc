"""Instrument a disposable source checkout. No compiler hooks in the main tree."""
from pathlib import Path
import re
import shutil
import subprocess as sp
from tempfile import TemporaryDirectory
from audit import HERE, ENV, WORK, PROBE

REV = "9f0adc33ff0a84f93ba67408fbad4d1f51699d5e"
HOOKS = {
    "cli": "run_compiler",
    "compiler/mod": "compile_file_with_request_and_link_policy compile_mir6502",
    "includes": "load_compilation",
    "semantic": "analyze_compilation_with_options",
    "semantic/ir": "lower_compilation",
    "linker": "select_semir_with_plan",
    "compiler/linked": "prepare refine",
    "nir": "optimize_program_with_promotion optimize_storage_values",
    "nir/optimizer": "optimize_values",
    "nir/storage_optimizer": "propagate_program",
    "nir/subregion_constants": "propagate_program",
    "nir/aggregate_forwarding": "forward_program",
    "nir/home_elision": "elide_program",
    "nir/promotion": "promote_program",
    "nir/verifier": "verify_program",
    "mir6502/mod": ("generate_output_impl run_request linked_image prepare_emission_core "
                    "finish_materialization finish_emission_preparation finalize_image"),
    "mir6502/lower": "lower_program",
    "mir6502/selection": "bounded fixed",
    "mir6502/selection/region": "patch",
    "mir6502/materialize/inlining": "materialize_traced",
    "mir6502/materialize": ("materialize_core revise_procedures rebind_procedures expand_routines "
                            "finish_core_callee_tail run_posthome_structural_group run_posthome_cleanup_group"),
    "mir6502/materialize/procedure": "lower",
    "mir6502/parameter_homes/zero_page": "shared",
    "mir6502/parameter_homes/initial": "choose discover validate",
    "mir6502/parameter_homes/spills": "discover_with_pool",
    "mir6502/preparation/leaf": "bind_initial",
    "mir6502/late_cleanup/preservation": "select_with_history check replay",
    "mir6502/late_cleanup/mod": "select measure",
    "mir6502/verify": "verify_with_binding_phase",
    "mir6502/emit/plan/linked": "build freeze",
    "mir6502/emit/plan/linked/regional": "revise",
    "mir6502/analysis/known_callees": "analyze_exit_facts",
    "mir6502/analysis/known_callees/native_writes/observations": "native_numeric_observations_with_layout",
    "mir6502/analysis/machine_values": "analyze_with_known_callees_and_memory_map",
    "mir6502/analysis/home_definitions": "analyze",
}


def instrument(name, code):
    def family(which, variable):
        cases = re.search(r'enum Family \{([^}]+)\}', code).group(1).split(",")
        arms = [f'Family::{v.strip()} => "{which}.{v.strip()}",' for v in cases if v.strip()]
        return f'match {variable} {{' + "".join(arms) + "}"

    if name == "mir6502/selection":
        line = "trace.discovered(Edit::Core(family));"
        assert code.count(line) == 1
        code = code.replace(line, 'let _family_clock = crate::meter::enter(' +
                            family("core", "family") + ');\n            ' + line)
    for fn in HOOKS[name].split():
        found = list(re.finditer(r'\bfn ' + fn + r'(?:<[^{}]*?>)?\([^{}]*?\)[^{}]*?\{', code))
        if name.endswith("/home_definitions"):
            found = [m for m in found if "cfg: &MirCfg" in m[0]]
        if len(found) != 1:
            raise ValueError((name, fn, len(found)))
        label = f'"{name.removeprefix("mir6502/")}.{fn}"'
        if fn == "select_with_history":
            label = family("late", "family")
        if fn == "replay":
            label = family("replay", "d.family")
        i = found[0].end()
        code = code[:i] + f'\n    let _phase_clock = crate::meter::enter({label});' + code[i:]
    return code


def patch(path, transform):
    # Source text is host text. Exercise the exact transformation on both EOLs.
    def convert(raw):
        return transform(raw.replace("\r\n", "\n"))
    lf = path.read_bytes().decode().replace("\r\n", "\n")
    result = convert(lf)
    if convert(lf.replace("\n", "\r\n")) != result:
        raise ValueError(path)
    path.write_text(result)


def build(prepare=None):
    WORK.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=WORK) as tmp:
        root = Path(tmp) / "source"
        sp.run(["git", "worktree", "add", "-q", "--detach", root, REV], check=True)
        try:
            src = root / "src"
            shutil.copyfile(HERE / "meter.rs", src / "meter.rs")
            patch(src / "lib.rs", lambda s: "pub mod meter;\n" + s)
            for name in HOOKS:
                patch(src / (name + ".rs"), lambda code: instrument(name, code))
            if prepare is not None:
                prepare(src)
            sp.run(["cargo", "build", "--release", "--locked", "--bin", "actionc", "--lib",
                    "--target-dir", PROBE.parent], cwd=root, env=ENV, check=True)
        finally:
            sp.run(["git", "worktree", "remove", "--force", root], check=True)
    # Reuse the repository's allocator. Read its request count only at scope boundaries.
    wrapper = WORK / "alloc.rs"
    shutil.copyfile(HERE.parent / "6502-compiler-performance/alloc.rs", wrapper)
    def replace_main(code):
        lib, sep, _ = code.partition("fn main() {")
        if not sep:
            raise ValueError("allocator entry changed")
        return lib + """
fn main() {
    actionc::meter::ALLOCATIONS.set(|| COUNTS.bins.iter().map(|n| n.load(Relaxed)).sum()).unwrap();
    actionc::cli::actionc_main();
}
"""
    patch(wrapper, replace_main)
    sp.run(["rustc", "--edition=2024", "-O", wrapper, "-L", f"dependency={PROBE}/deps",
            "--extern", f"actionc={PROBE}/libactionc.rlib", "-o", PROBE / "alloc"], env=ENV, check=True)


if __name__ == "__main__":
    build()
