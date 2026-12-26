use actionc::{
    compiler::{OptimizationGoal, Runtime},
    mir6502::{self, Mir6502Config},
};

#[path = "pointer_zp_read.rs"]
mod inputs;

pub fn image(
    runtime: Runtime,
    origin: u16,
    zp: bool,
    writes: bool,
    config: &Mir6502Config,
) -> Vec<u8> {
    let source = inputs::source(zp, writes);
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    let output = mir6502::generate_output_with_config_and_runtime(
        &nir,
        origin,
        &Mir6502Config {
            optimization_goal: OptimizationGoal::Size,
            ..config.clone()
        },
        runtime,
    )
    .unwrap();
    actionc::codegen::format_load_file(&output)
}
