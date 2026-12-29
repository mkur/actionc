//! Produce the ordinary-call control from the same NIR as the CLI probes.
use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let source = std::fs::read_to_string(&args[1])
        .unwrap()
        .replace("\r\n", "\n");
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let raw = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(&ast, &model));
    let nir = actionc::nir::optimize_program(&raw).unwrap();
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    let runtime = match args[2].as_str() {
        "cart" => Runtime::ActionCart,
        "standalone" => Runtime::Standalone,
        _ => unreachable!(),
    };
    let out =
        mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime).unwrap();
    std::fs::write(&args[3], actionc::codegen::format_load_file(&out)).unwrap();
    println!("{}", out.run_address);
}
