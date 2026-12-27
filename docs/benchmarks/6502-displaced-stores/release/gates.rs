//! Compare complete output or diagnostics with peepholes disabled.
use actionc::{
    compiler::{OptimizationGoal, Runtime},
    mir6502::{
        self, Mir6502Config,
        trace::{Mir6502Trace, TraceOptions},
    },
};

fn main() {
    for body in [
        "BYTE POINTER p p=$60FF WHILE result DO p(i)=tab(i+2) result==-1 OD",
        "BYTE POINTER p p=$60FF WHILE result DO p(i)=result&$7F result==-1 OD",
        "BYTE POINTER p p=$60FF p(i)=result",
        "BYTE POINTER p p=$60FF p(i)=tab(i)",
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
            let enabled = Mir6502Config {
                enable_peepholes: true,
                ..cfg.clone()
            };
            let plain =
                mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &enabled, runtime)
                    .unwrap();
            for options in [
                TraceOptions::default(),
                TraceOptions {
                    max_bytes: 1,
                    ..Default::default()
                },
                TraceOptions {
                    routines: vec!["Main".into()],
                    ..Default::default()
                },
            ] {
                let mut trace = Mir6502Trace::new(options);
                let actual = mir6502::generate_output_with_trace(
                    &nir, 0x3000, &enabled, runtime, &mut trace,
                )
                .unwrap();
                assert_eq!(plain, actual);
            }
        }
    }
}
