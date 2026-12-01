use super::*;

fn program(text: &str) -> MirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    from_ast(&ast)
}

fn from_ast(ast: &crate::ast::Program) -> MirProgram {
    let model =
        crate::semantic::analyze_with_options(ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::mir6502::lower_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(ast, &model),
    ))
    .unwrap()
}

fn tn() -> MirProgram {
    let ast = crate::includes::load_program_with_includes(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/tn/modern/TN.ACT"),
    )
    .unwrap();
    from_ast(&ast)
}

#[test]
fn conditional_store_and_read_modify_write_need_incoming_byte() {
    for (body, needed) in [
        ("v=3 result=v", false),
        ("IF result THEN v=3 FI result=v", true),
        ("v==+1 result=v", true),
        ("result=v v=3", true),
    ] {
        let p = program(&format!("BYTE result PROC Main() BYTE v=$A1 {body} RETURN"));
        let flow = Flow::new(&Projection {
            program: &p,
            layout: None,
        })
        .unwrap();
        assert_eq!(
            flow.live_in()[flow.entries[&p.routines[0].id]] & 2 != 0,
            needed,
            "{body}"
        );
    }
}

#[test]
fn range_length_survives_keyboard_and_index_is_reinitialized() {
    let p = tn();
    let range = p.routines.iter().find(|r| r.name == "Range").unwrap();
    let key = p.routines.iter().find(|r| r.name == "Getchar").unwrap().id;
    let flow = Flow::new(&Projection {
        program: &p,
        layout: None,
    })
    .unwrap();
    let live = flow.live_in();
    let site = flow.sites.iter().find(|s| s.routine == range.id && {
        let MirSite::Op { block, op_index } = s.at else { return false; };
        let b = range.blocks.iter().find(|b| b.id == block).unwrap();
        matches!(b.ops[op_index], MirOp::Call { target: MirCallTarget::Routine(id), .. } if id == key)
    }).unwrap();
    assert_eq!(live[site.next[0]] & 3, 2);
}
