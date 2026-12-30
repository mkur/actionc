"""Measure standalone MIR6502 core-tail work from the repository root."""
from pathlib import Path
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-verification-handoffs"))
from qualify import cli, profile, artifacts, allocation_probe

sys.path.insert(0, str(HERE.parent / "6502-standalone-time-audit"))
import audit

REV = "08f3df974976e3aba8b1297e25c91d97084aaa0b"
WORK = audit.WORK = cli.WORK = Path("build/core-tail").resolve()
PROBE = audit.PROBE = cli.release("probe")
import build

# Inclusive line ranges in the pinned source. Keep all existing Rust scopes
# so layouts, remaps, and facts survive to their original consumers.
TAIL = [
    (1810, 1810, "global.assign_zp"),
    (1813, 1821, "read.home_facts"),
    (1822, 1823, "read.home_layout"),
    (1825, 1847, "group.pre_remap"),
    (1825, 1832, "early.addresses"),
    (1833, 1839, "early.structural"),
    (1840, 1847, "early.cleanup"),
    (1853, 1853, "early.parameter_homes"),
    (1857, 1857, "early.dead_arithmetic"),
    (1861, 1861, "global.memory_shifts"),
    (1863, 1872, "global.spill_remap"),
    (1873, 1873, "global.reassign_zp"),
    (1876, 1880, "global.leaf_loops"),
    (1881, 1887, "read.zp_facts"),
    (1888, 1905, "global.call_result_reuse"),
    (1906, 1912, "read.final_layout"),
    (1917, 1923, "read.final_facts"),
    (1929, 1934, "late.word_results"),
    (1936, 1942, "late.ssa_bytes"),
    (1943, 1945, "late.zn_compares"),
    (1947, 1953, "late.shift_diamonds"),
    (1959, 1959, "late.inc_dec"),
    (1960, 1960, "late.loop_registers"),
    (1961, 1963, "late.block_order"),
    (1964, 2032, "late.latches"),
    (2034, 2034, "global.pointer_cells"),
    (2044, 2061, "late.shift_stores"),
    (2069, 2074, "late.dead_registers"),
    (2075, 2075, "late.dead_stores"),
    (2076, 2076, "late.prune"),
    (2078, 2078, "read.verify"),
    (2082, 2082, "global.resolve_addresses"),
    (2084, 2088, "read.output_facts"),
]
INNER = [
    (3192, 3198, "structural.word_relations"),
    (3201, 3201, "structural.saved_indexes"),
    (3205, 3211, "structural.shift_diamonds"),
    (3213, 3213, "structural.param_reloads"),
    (3214, 3214, "structural.spill_forwards"),
    (3215, 3215, "structural.inc_dec"),
    (3216, 3221, "structural.word_forwards"),
    (3222, 3222, "structural.indirect_constants"),
    (3223, 3223, "structural.word_arrays"),
    (3224, 3224, "structural.word_projections"),
    (3225, 3225, "structural.indirect_stores"),
    (3226, 3226, "structural.helper_indexes"),
    (3227, 3231, "structural.block_folds"),
    (3232, 3232, "structural.static_stores"),
    (3233, 3233, "structural.indexed_binaries"),
    (3234, 3234, "structural.rhs_reloads"),
    (3236, 3241, "structural.word_results"),
    (3243, 3248, "structural.index_carriers"),
    (3249, 3249, "structural.ssa_bytes"),
    (3250, 3250, "structural.dead_stores"),
    (3251, 3251, "structural.txa_stores"),
    (3252, 3252, "structural.dead_registers"),
    (3253, 3256, "structural.machine_folds"),
    (3257, 3257, "structural.pointer_staging"),
    (3258, 3258, "structural.scaled_reads"),
    (3259, 3259, "structural.scaled_stores"),
    (3341, 3345, "cleanup.terminators"),
    (3347, 3352, "cleanup.indexed_addresses"),
    (3353, 3353, "cleanup.ssa_bytes"),
    (3354, 3354, "cleanup.result_y"),
    (3355, 3355, "cleanup.dead_registers"),
    (3356, 3356, "cleanup.dead_spills"),
    (3357, 3364, "cleanup.block_colors"),
    (3365, 3375, "cleanup.routine_colors"),
    (3376, 3378, "cleanup.prune_reserve"),
]


def insert(code, spans, tail=False):
    lines = code.splitlines(keepends=True)
    if tail:
        assert "finish_core_callee_tail" in lines[1795] and "Ok(true)" in lines[2088]
        lines[3258] = lines[3258].rstrip() + "?;\n"
        for line, name, layout, facts in [(1823, "first", "layout", "known_callees"),
                                           (1923, "last", "final_layout", "final_known_callees")]:
            lines[line - 1] += (f'census::context(clock1806.0,"{name}",program,config,'
                                f'&{layout},&{facts});\n')
        lines[1822] += 'census::homes(clock1806.0,"before",home_fates);\n'
        lines[1823] += 'let baseline_stats = census::start(peephole_stats);\n'
        lines[1846] += 'census::finish(clock1806.0,routine.id,baseline_stats,peephole_stats);\n'
        lines[1847] += 'census::homes(clock1806.0,"after",home_fates);\n'
        lines[3259] = "Ok(())\n" + lines[3259]
        lines.append("\nmod census;\n")
    for start, end, label in reversed(spans):
        clock = f"clock{start}_{end}" if start != 1806 else "clock1806"
        entry = f'let {clock} = crate::meter::enter("{label}");\n'
        exit_ = f'drop({clock});\n'
        if not label.startswith("read."):
            arg = ("&program.routines" if label.startswith("global.") or label == "tail"
                   else "std::slice::from_ref(routine)")
            entry += f"census::observe({clock}.0, 'i', {arg});\n"
            exit_ = f"census::observe({clock}.0, 'o', {arg});\n" + exit_
        lines[start - 1] = entry + lines[start - 1]
        lines[end - 1] += exit_
    return "".join(lines)


def prepare(src):
    # The shared meter writes the tree once, after timing the CLI. Keep
    # stdout reserved for the XEX in separate actionc-emit trace runs.
    build.patch(src / "meter.rs", lambda s: s.replace("Guard(usize,", "Guard(pub usize,")
                .replace("if current.is_none() {", 'if current.is_none() && std::env::var_os("ACTIONC_TAIL_QUIET").is_none() {'))
    mir = src / "mir6502"
    root = mir / "materialize"
    (root / "census.rs").write_bytes((HERE / "census.rs").read_bytes())
    # Compare each invocation's additive counts and ordered site records.
    build.patch(root / "stats.rs", lambda s: s.replace(
        "#[cfg(test)]\n    pub(super) fn same_records", "pub(super) fn same_records") + """
impl MirPeepholeStats {
    pub(super) fn delta(&self, before: &Self) -> Self {
        let mut delta = Self::default();
        for (key, count) in &self.counts {
            let n = count - before.counts.get(key).copied().unwrap_or_default();
            if n > 0 { delta.counts.insert(key.clone(), n); }
        }
        delta.sites = self.sites[before.sites.len()..].to_vec();
        delta
    }
}
""")
    build.patch(mir / "materialize.rs", lambda s: insert(s, [
        (1729, 1731, "read.lower"), (1743, 1746, "read.scope"), (1806, 2088, "tail"),
        *TAIL, *INNER], tail=True))
    build.patch(root / "procedure.rs", lambda s: insert(s, [
        (15, 107, "local.compile"), (99, 99, "local.structural"), (100, 107, "local.cleanup")]))
    build.patch(root / "machine_value_census.rs", lambda s: insert(
        "use super::census; " + s, [(75, 178, "late.reloads")]))


def compile_probe():
    build.REV = REV
    build.HOOKS = {"mir6502/materialize/inlining": "materialize_traced", "cli": "run_compiler", "mir6502/selection": "bounded fixed",
                   "mir6502/preparation/leaf": "bind_initial"}
    build.build(prepare)
    sp.run(["rustc", "--edition=2024", "-O", "src/bin/actionc-emit.rs",
            "-L", f"dependency={PROBE}/deps", "--extern", f"actionc={PROBE}/libactionc.rlib",
            "-o", PROBE / "actionc-emit"], env=cli.ENV, check=True)


def census():
    for case in cli.CASES:
        root = WORK / case
        audit.run(case, audit.BASE / "actionc", warm=True)
        audit.ENV["ACTIONC_TAIL_CENSUS"] = str(root / "versions.csv")
        try:
            data, _ = audit.run(case, PROBE / "actionc")
            (root / "census.csv").write_bytes(data)
        finally:
            del audit.ENV["ACTIONC_TAIL_CENSUS"]
        print("compared MIR", case, flush=True)


def control():
    sp.run(["cargo", "build", "--release", "--locked", "--lib", "--bin", "actionc",
            "--bin", "actionc-emit"], env=cli.ENV, check=True)
    allocation_probe(audit.BASE)


def check():
    import csv

    with (HERE.parent / "6502-private-initialization/work.csv").open(newline="") as stream:
        old = {r["case"]: r for r in csv.DictReader(stream) if r["policy"] == "private"}
    rows = []
    for case in cli.CASES:
        cli.run(case, "default", warm=True)
        requests = [cli.run(case, "default", probe="alloc") for _ in range(3)]
        data, _ = audit.run(case, PROBE / "alloc")
        repeated = WORK / case / "repeated.csv"
        repeated.write_bytes(data)
        def tail_counts(path):
            return [(i, n) for i, (_, label, _, n) in enumerate(audit.tree(path)) if label == "tail"]
        if tail_counts(repeated) != tail_counts(WORK / case / "alloc.csv"):
            raise ValueError(f"{case} tail requests changed")

        stock, _, counters = profile(case, "default")
        cli.ENV["ACTIONC_TAIL_QUIET"] = "1"
        try:
            cli.run(case, "probe", warm=True)
            test, _, measured = profile(case, "probe")
        finally:
            del cli.ENV["ACTIONC_TAIL_QUIET"]
        image, diagnostics = artifacts("default", case)
        if ((image, diagnostics) != artifacts("probe", case)
                or diagnostics != (WORK / case / "diagnostics").read_bytes()):
            raise ValueError(f"{case} output or diagnostic mismatch")
        if test != dict(stock, policy="probe") or counters != measured:
            raise ValueError(f"{case} trace mismatch {test} {stock} {counters.items() ^ measured.items()}")
        for key, value in stock.items():
            if key != "policy" and str(value) != old[case][key]:
                raise ValueError(f"{case} {key} {value} differs from {old[case][key]}")
        rows.append(dict(case=case, xex=len(image), sha256=stock["sha256"],
                         decisions=stock["decisions"], min_requests=min(requests), max_requests=max(requests),
                         tail_replays=counters["procedure_tail_replays"],
                         binding_replays=counters["procedure_binding_replays"],
                         retries=counters.get("core_callee_scope_fallbacks", 0)))
        print("verified", case, rows[-1], flush=True)
    cli.save("work.csv", rows)


if __name__ == "__main__":
    commands = {"control": control, "build": compile_probe, "census": census,
                "measure": audit.measure, "check": check}
    for task in sys.argv[1:] or commands:
        commands[task]()
