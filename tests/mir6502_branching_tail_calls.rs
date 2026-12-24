use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config, trace::Mir6502Trace},
};

fn compile(
    source: &str,
    rt: Runtime,
    cfg: &Mir6502Config,
) -> (actionc::codegen::CodegenOutput, String) {
    let program = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let n = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&program, &model),
    ))
    .unwrap();
    let mut trace = Mir6502Trace::default();
    let out = mir6502::generate_output_with_trace(&n, 0x3000, cfg, rt, &mut trace).unwrap();
    assert_eq!(
        out,
        mir6502::generate_output_with_config_and_runtime(&n, 0x3000, cfg, rt).unwrap()
    );
    let selected = trace.manifest()["final_snapshot"].as_u64().unwrap();
    let event = trace
        .events()
        .into_iter()
        .find(|e| e.id == selected)
        .unwrap();
    assert_eq!(event.data["stage"], "pre-emission");
    (out, event.data["mir"].as_str().unwrap().to_string())
}

#[test]
fn optimized_dispatch_has_five_direct_tails_with_two_return_shapes() {
    let lf = include_str!("../fixtures/runtime/branching_tail_calls.act").replace("\r\n", "\n");
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let cfg = Mir6502Config::optimized();
        let (output, mir) = compile(&lf, runtime, &cfg);
        let (crlf, other) = compile(&lf.replace('\n', "\r\n"), runtime, &cfg);
        assert_eq!(output.bytes, crlf.bytes);
        assert_eq!(mir, other);
        for (name, calls, returns) in [("Evaluate", 3, 3), ("Arrange", 2, 1)] {
            let arm = mir
                .split_once(&format!(" {name}\n"))
                .unwrap()
                .1
                .split("\nroutine ")
                .next()
                .unwrap();
            assert_eq!(arm.matches("  call r").count(), calls);
            assert_eq!(arm.matches("  return").count(), returns);
            for reg in ["x", "y"] {
                assert_eq!(
                    arm.matches(&format!("  {reg} =.b load fixed_zp")).count(),
                    calls
                );
            }
        }
    }
}
