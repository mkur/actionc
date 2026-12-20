//! Run one audit case with a fixed pair of placement and publication policies.
//! Usage: placement_trials DIRECTORY A|B|C|D INPUT cart|standalone [time]
// Use the same entry-reachable link as the modern compiler, without
// exposing the internal linker as compiler API for this tool.
use actionc::{includes, semantic};
#[allow(dead_code)]
#[path = "../../src/linker.rs"]
mod linker;

use actionc::{
    compiler::Runtime,
    mir6502::{
        self, Mir6502Config,
        trace::{Mir6502Trace, TraceOptions},
    },
};
use serde_json::{Value, json};
use std::{env, fs, path::Path, time::Instant};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [directory, policy, case, target, rest @ ..] = args.as_slice() else {
        panic!("expected directory, policy, case and runtime");
    };
    assert!(rest.is_empty() || rest == ["time"]);
    let (combine, delay) = match policy.as_str() {
        "A" => (false, false),
        "B" => (true, false),
        "C" => (false, true),
        "D" => (true, true),
        _ => panic!("unknown policy"),
    };
    let runtime = match target.as_str() {
        "cart" => Runtime::ActionCart,
        "standalone" => Runtime::Standalone,
        _ => panic!("unknown runtime"),
    };
    let audit: Value = serde_json::from_str(include_str!(
        "../../docs/benchmarks/6502-zp-allocation-audit/measurements.json"
    ))
    .unwrap();
    let input = &audit["programs"][case];
    // Match the source origins and loader contracts of the recorded audit inputs.
    let origin = match case.as_str() {
        "TN" | "DBG" => 0x2c00,
        "Kal" => 0x5000,
        "Suite" => 0x2000,
        _ => 0x3000,
    };
    let config = Mir6502Config {
        initial_error_handler_exits: true,
        default_error_vector: case == "Kal",
        enable_placement_consolidation: combine,
        enable_delayed_callee_analysis: delay,
        ..Mir6502Config::optimized()
    };
    let start = Instant::now();
    let loaded =
        includes::load_compilation(input["source"].as_str().unwrap(), &Default::default()).unwrap();
    let model =
        semantic::analyze_compilation_with_options(&loaded, semantic::SemanticOptions::modern())
            .unwrap();
    let sem = semantic::ir::lower_compilation(&loaded, &model);
    let sem = linker::select_semir(&sem, linker::SemLinkPolicy::EntryReachable).unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    let output =
        mir6502::generate_output_with_config_and_runtime(&nir, origin, &config, runtime).unwrap();
    let bytes = actionc::codegen::format_load_file(&output);
    let seconds = start.elapsed().as_secs_f64();
    let directory = Path::new(directory).join(policy);
    let base = directory.join(format!("{case}-{target}"));
    if !rest.is_empty() {
        assert_eq!(bytes, fs::read(base.with_extension("xex")).unwrap());
        println!("{seconds:.6}");
        return;
    }
    let mut trace = Mir6502Trace::new(TraceOptions {
        routines: vec![input["trace_routine"].as_str().unwrap().to_owned()],
        max_bytes: 120_000_000,
        ..Default::default()
    });
    let traced =
        mir6502::generate_output_with_trace(&nir, origin, &config, runtime, &mut trace).unwrap();
    assert_eq!(trace.manifest()["status"], "complete");
    assert_eq!(traced, output, "tracing changed the executable");
    let decisions: Vec<_> = trace
        .events()
        .into_iter()
        .filter(|e| {
            matches!(
                e.kind,
                "placement-consolidation"
                    | "core-callee-first-publication"
                    | "core-callee-contract-declined"
            ) || (e.kind == "stage" && e.data["stage"] == "parameter-homes")
                || e.kind.ends_with("-result") && e.data.get("before_bytes").is_some()
        })
        .collect();
    let report = json!({
        "input": case, "runtime": target, "origin": origin, "policy": policy,
        "consolidation": combine, "delayed": delay, "bytes": bytes.len(),
        "work": trace.manifest()["work"], "decisions": decisions,
    });
    fs::create_dir_all(directory).unwrap();
    fs::write(base.with_extension("xex"), &bytes).unwrap();
    fs::write(base.with_extension("json"), report.to_string()).unwrap();
    println!(
        "{case} {target} {policy}: {} bytes, {seconds:.3}s",
        bytes.len()
    );
}
