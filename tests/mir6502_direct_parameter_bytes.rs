use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config, trace::Mir6502Trace},
};

fn input(source: &str) -> actionc::nir::NirProgram {
    let program = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&program, &model),
    ))
    .unwrap()
}

fn compile(
    source: &str,
    rt: Runtime,
    cfg: &Mir6502Config,
) -> (actionc::codegen::CodegenOutput, String, Mir6502Trace) {
    let n = input(source);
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
    (out, event.data["mir"].as_str().unwrap().to_string(), trace)
}
const FIXTURE: &str = include_str!("../fixtures/runtime/direct_parameter_bytes.act");

fn body<'a>(mir: &'a str, name: &str) -> &'a str {
    mir.split_once(&format!(" {name}\n"))
        .unwrap()
        .1
        .split("\nroutine ")
        .next()
        .unwrap()
}

#[test]
fn captured_indexes_have_both_consumer_orders_and_a_later_call() {
    let source = FIXTURE.replace("\r\n", "\n");
    let config = Mir6502Config::optimized();
    for rt in [Runtime::ActionCart, Runtime::Standalone] {
        let (control, mir, _) = compile(&source, rt, &config);
        let (other, crlf, _) = compile(&source.replace('\n', "\r\n"), rt, &config);
        assert_eq!(control.bytes, other.bytes);
        assert_eq!(mir, crlf);
        for (name, scale, early_load) in [
            ("Earlier", 1, false),
            ("Lower", 2, false),
            ("Sequential", 2, true),
            ("Matching", 2, true),
        ] {
            let code = body(&mir, name);
            let uses: Vec<_> = code.split("materialize_indexed ").collect();
            assert_eq!(uses.len(), 3);
            assert_eq!(
                uses[0].matches("store.b param").count(),
                if name == "Matching" { 4 } else { 3 }
            );
            for i in [0, 1] {
                assert!(
                    uses[i + 1]
                        .lines()
                        .next()
                        .unwrap()
                        .ends_with(&format!("word(*param p{i}+0, *param p{i}+1)*{scale}"))
                );
            }
            assert_eq!(uses[1].contains("load_indirect"), early_load);
            assert_eq!(uses[0].contains("load fixed_zp $A3"), name == "Matching");
            assert_eq!(uses[2].contains("  call r"), name == "Matching");
        }
    }
}
