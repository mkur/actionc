//! Compare complete output or diagnostics with peepholes disabled.
use actionc::{
    compiler::{OptimizationGoal, Runtime},
    mir6502::{self, Mir6502Config},
};

fn main() {
    for body in [
        "result=tab(i+1)",
        "IF i<1 THEN result=7 ELSE result=3 FI",
        "FOR i=1 TO result DO tab(i)=i OD",
    ] {
        let source =
            format!("BYTE i=$600, result=$601 BYTE ARRAY tab=$70FF PROC Main() {body} RETURN");
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
        let model = actionc::semantic::analyze_with_options(
            &ast,
            actionc::semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let sem = actionc::semantic::ir::lower_program(&ast, &model);
        let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
        let cfg = Mir6502Config {
            enable_peepholes: false,
            optimization_goal: OptimizationGoal::Size,
            ..Mir6502Config::optimized()
        };
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let out = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &cfg, runtime);
            println!("{runtime:?} {body} {out:?}");
        }
    }
}
