"""Generate the comparison census on the reference tree, outside the checkout."""
from pathlib import Path
import runpy
import sys


def edit(path, marker, replacement):
    body = path.read_text()
    if body.count(marker) != 1:
        raise ValueError((path, marker))
    path.write_text(body.replace(marker, replacement))


def generate(dest):
    root = Path(__file__).resolve().parents[1]
    runpy.run_path(str(root / "6502-tn-reprofile/instrument.py"))["instrument"](dest)
    src = dest / "instrumented/src/mir6502"
    pilots = src / "rewrite/pilots.rs"
    marker = "    plans\n}\n\npub(in crate::mir6502) fn discover_prehome_pilots("
    edit(pilots, marker, """
    if !plans.is_empty() {
        let alternatives = discover_dual_indirect_compares(routine, context);
        for p in &plans {
            let competing = alternatives.iter().any(|a| a.block == p.block
                && a.range.len() == 5 && a.range.end == p.range.end
                && matches!(a.replacement.last(), Some(MirOp::CompareIndirectBytes { .. })));
            eprintln!("{}", serde_json::json!({"site": routine.name, "block": p.block.0,
                "end": p.range.end, "competing": competing}));
        }
    }
""" + marker)
    materialize = src / "materialize.rs"
    marker = "    run_analyzed_dual_indirect_compares(routine, layout, peephole_stats)?;"
    edit(materialize, marker, marker + """
    for b in &routine.blocks {
        if matches!(b.ops.last(), Some(MirOp::CompareIndirectBytes { .. })) {
            eprintln!("{}", serde_json::json!({"dual":routine.name, "block": b.id.0}));
        }
    }""")
    cost = src / "materialize/address_values.rs"
    for field in ["routine_bytes", "homes"]:
        key = "    " + field + ": BTreeMap<RoutineId, usize>,"
        edit(cost, key, key.replace("    ", "    pub(super) "))
    selector = src / "materialize/captured_comparisons.rs"
    marker = '            trace.run("source-materialization",'
    edit(selector, marker, """            eprintln!("{}", serde_json::json!({"core": true, "report": report}));
""" + marker)
    marker = '        let baseline = '
    edit(selector, marker, """
        let measure = |label: &str, program: &MirProgram| {
            let cost = address_values::Cost::measure_traced(program, origin, trace);
            if let Some(c) = &cost {
                let mut sizes = std::collections::BTreeMap::new();
                for r in &program.routines {
                    if candidates.contains(&r.id) {
                        sizes.insert(&r.name, (c.routine_bytes.get(&r.id), c.homes.get(&r.id)));
                    }
                }
                eprintln!("{}", serde_json::json!({"trial":label,"code_and_homes":sizes,
                    "bytes":c.bytes,"zp":occupied_zero_page(program)}));
            }
            cost
        };
""" + marker)
    for var, name in (("&baseline", "baseline"), ("p", "proposal"), ("program", "final")):
        key = f"address_values::Cost::measure_traced({var}, origin, trace)"
        if var == "program":
            key = ".zip(" + key + ")"
            change = '.zip(measure("final", program))'
        else:
            change = f'measure("{name}", {var})'
        edit(selector, key, change)
    marker = '        trace.decision("captured_comparisons",'
    edit(selector, marker, """        for r in &original.routines {
            if candidates.contains(&r.id) {
                eprintln!("{}", serde_json::json!({"decision":r.name, "accepted":accepted.contains(&r.id)}));
            }
        }
""" + marker)
    driver = dest / "driver.rs"
    marker = '    let input = &audit["programs"][case];'
    edit(driver, marker, """    let override_input = json!({"source":case});
    let input = audit["programs"].get(case).unwrap_or(&override_input);""")
    edit(driver, "        ..Mir6502Config::optimized()", """
        enable_captured_byte_comparisons: env::var_os("CAPTURE_OFF").is_none(),
        ..Mir6502Config::optimized()""")
    edit(driver, 'assert_eq!(bytes, fs::read(base.with_extension("xex")).unwrap());',
         'eprintln!("{}", json!({"xex":bytes.len()}));')


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
