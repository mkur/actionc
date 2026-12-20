"""Generate the shared placement driver with both Toolkit SORT demos."""
from pathlib import Path
import runpy
import sys

source = runpy.run_path("docs/benchmarks/6502-analysis-reuse/driver.py")["driver"]()
original = 'let input = &audit["programs"][case];'
assert source.count(original) == 1
source = source.replace(original, '''let input = if case == "Sort2" {
        json!({"source": "samples/toolkit/modern/SORT.DM2", "trace_routine": "Partition"})
    } else {
        audit["programs"][case].clone()
    };''')
point = 'let report = json!({'
assert source.count(point) == 1
source = source.replace(point, '''if matches!(case.as_str(), "Sort" | "Sort2") {
        let name = if case == "Sort" { "SortB" } else { "SortS" };
        let entry = output.routine_addresses.iter().find(|r| r.name == name).unwrap();
        fs::create_dir_all(&directory).unwrap();
        fs::write(base.with_extension("entry"), entry.address.to_string()).unwrap();
    }
    let routine = match case.as_str() {
        "Sort" | "Sort2" => "Partition",
        "TN" => "Copy",
        "Kal" => "GetParam",
        _ => panic!("unexpected case"),
    };
    let scope = actionc::codegen::CodegenSymbolScope::Routine(routine.into());
    let homes: Vec<_> = output.map.storage_symbols.iter()
        .filter(|s| s.scope == scope && s.size <= 2)
        .map(|s| json!({"object": s.name, "address": s.address, "bytes": s.size}))
        .collect();
    let report = json!({
        "routine": routine, "homes": homes,''')
Path(sys.argv[1]).write_text(source)
