use super::*;
use crate::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};

const SOURCE: &str =
    include_str!("../../../../docs/benchmarks/6502-selection-and-layout/forward.act");

fn program(source: &str, forward: bool, origin: u16) -> MirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    let config = Mir6502Config {
        enable_parameter_home_selection: false,
        enable_late_private_store_cleanup: false,
        enable_argument_x_forwarding: forward,
        ..Mir6502Config::optimized()
    };
    mir6502::materialize_program_with_origin_and_runtime(
        mir6502::lower_program(&nir).unwrap(),
        &config,
        origin,
        Runtime::Standalone,
    )
    .unwrap()
}

fn fixture(forward: bool) -> MirProgram {
    program(&SOURCE.replace("\r\n", "\n"), forward, 0x3000)
}

#[test]
fn forwarding_inventory() {
    for forward in [false, true] {
        let mir = fixture(forward);
        let mut errors = Vec::new();
        let layout = MirObjectLayout::new(&mir, 0x3000, Some(0x3000), &mut errors);
        assert!(errors.is_empty());
        let blocks = select(&mir, &layout).unwrap();
        assert_eq!(blocks.len(), 3);
        let body = &blocks[1].1;
        assert!(matches!(body[0].form, Form::Store(MirReg::A, _)));
        assert!(matches!(
            body.last().unwrap().form,
            Form::Jump(Label::Routine(_))
        ));
        assert_eq!(body.iter().any(|item| item.form == Form::Tax), forward);
        assert_eq!(
            body.iter()
                .map(|item| item.form.size_and_cycles().0)
                .sum::<u8>(),
            if forward { 9 } else { 11 }
        );
        assert_eq!(blocks[0].1.last().unwrap().form, Form::Return);
        let mut other = mir.clone();
        other.routines[0].blocks[0].ops[0] = MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        };
        assert!(matches!(
            select(&other, &layout),
            Err(Unsupported::Operation(Site { op: Some(0), .. }))
        ));
    }
}
