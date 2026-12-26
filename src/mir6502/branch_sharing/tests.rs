use super::*;
use crate::{
    mir6502::{Mir6502Config, select_image, trace::Trace},
    runtime::Runtime,
};

fn nir(text: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}

fn sample() -> crate::nir::NirProgram {
    nir(&format!(
        "BYTE k=$600, a=$601
    PROC Main()
      IF k#1 AND k#2 THEN {} FI
      a==+3
    RETURN",
        "a==+1 ".repeat(56)
    ))
}

fn control() -> Executable {
    select_image(
        &sample(),
        0x3000,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

#[test]
fn identify_actual_branch_skips_and_jump_operands() {
    let image = control();
    let inventory = Inventory::discover(&image, None).unwrap();
    assert_eq!(inventory.sources.len(), 2, "{:?}", image.output.bytes);
    let s = inventory.sources[0];
    assert_eq!(s.form, Form::Single);
    assert!(!s.jump.unconditional);
    assert_eq!(s.opcode, image.output.bytes[s.pc]);
    let jumps = &inventory.jumps[&(s.jump.edge.owner.0, s.jump.edge.to)];
    assert_eq!(jumps.len(), 2);
    assert_ne!(jumps[0].edge, jumps[1].edge);
    assert_eq!(jumps[0].dest, jumps[1].dest);
    let mut broken = image.clone();
    let fix = broken
        .output
        .relocations
        .iter_mut()
        .find(|f| f.value_offset as usize == s.jump.pc + 1)
        .unwrap();
    fix.addend = 1;
    let duplicate = *fix;
    assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
    broken.output.relocations.push(duplicate);
    assert!(Inventory::discover(&broken, None).is_none());
    for at in [s.pc + 1, s.jump.pc, s.jump.pc + 1, s.jump.pc + 2] {
        let mut broken = image.clone();
        broken.output.run_address = image.output.origin + at as u16;
        assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
    }
}

#[test]
fn separate_jump_block_and_unsupported_conditions_are_excluded() {
    let image = control();
    let s = Inventory::discover(&image, None).unwrap().sources[0];
    let mut broken = control();
    let layout = std::sync::Arc::get_mut(broken.layout.as_mut().unwrap()).unwrap();
    let ((_, _, span), _) = layout
        .blocks
        .iter_mut()
        .zip(&layout.terminators)
        .find(|(_, t)| **t == Some(s.pc))
        .unwrap();
    span.end = s.pc + 2;
    assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
    let mut broken = image.clone();
    let b = broken
        .program
        .routines
        .iter_mut()
        .find(|r| r.id == s.jump.edge.owner.0)
        .unwrap()
        .blocks
        .iter_mut()
        .find(|b| b.id == s.jump.edge.owner.1)
        .unwrap();
    let MirTerminator::Branch { cond, .. } = &mut b.terminator else {
        panic!()
    };
    *cond = MirCond::AnyFlagTest([MirFlagTest::ZSet, MirFlagTest::CSet]);
    assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
}
