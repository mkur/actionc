use super::*;
use crate::{
    lexer::tokenize,
    parser::parse,
    semantic::{SemanticOptions, analyze_with_options, ir},
};

fn program(text: &str) -> NirProgram {
    let ast = parse(&tokenize(text).unwrap()).unwrap();
    let model = analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
    let sem = ir::lower_program(&ast, &model);
    let linked =
        crate::linker::select_semir(&sem, crate::linker::SemLinkPolicy::EntryReachable).unwrap();
    optimize_program(&lower_program(&linked)).unwrap()
}

fn demo(file: &str) -> NirProgram {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples/toolkit/modern")
        .join(file);
    let loaded = crate::includes::load_compilation(&path, &Default::default()).unwrap();
    let model =
        crate::semantic::analyze_compilation_with_options(&loaded, SemanticOptions::modern())
            .unwrap();
    let sem = ir::lower_compilation(&loaded, &model);
    let linked =
        crate::linker::select_semir(&sem, crate::linker::SemLinkPolicy::EntryReachable).unwrap();
    optimize_program(&lower_program(&linked)).unwrap()
}

fn specimen(body: &str) -> NirProgram {
    program(&format!(
        "BYTE mode,out PROC A() out=2 RETURN PROC B() out=3 RETURN PROC Pick() IF mode=1 THEN A() ELSE B() FI RETURN PROC Start() {body} RETURN"
    ))
}

#[test]
fn candidate_is_a_question_about_a_branch() {
    for p in [
        specimen("mode=1 Pick()"),
        specimen("Pick() mode=1"),
        program(
            "CARD mode BYTE out PROC Pick() IF mode=500 THEN out=1 FI RETURN PROC Start() mode=500 Pick() RETURN",
        ),
        demo("SORT.DM1"),
        demo("SORT.DM2"),
    ] {
        let index = Index::new(&p, &BTreeSet::new()).expect("one candidate");
        assert_eq!(index.constants.len(), 1);
        assert!(index.calls.len() > 0 && !index.entries.is_empty());
        assert_eq!(index.routines.len(), index.storage.routines.len());
        assert!(index.blocks.len() >= index.routines.len());
    }
}

#[test]
fn conflicting_stores_and_exposure_disqualify_the_object() {
    for p in [
        specimen("mode=1 Pick() mode=2 Pick()"),
        specimen("mode=out Pick()"),
        program(
            "BYTE mode=[1],out PROC Pick() IF mode=1 THEN out=1 FI RETURN PROC Start() Pick() RETURN",
        ),
        program(
            "BYTE mode,out BYTE POINTER ptr PROC Pick() IF mode=1 THEN out=1 FI RETURN PROC Start() mode=1 ptr=@mode Pick() RETURN",
        ),
        program(
            "BYTE mode=$80,out PROC Pick() IF mode=1 THEN out=1 FI RETURN PROC Start() mode=1 Pick() RETURN",
        ),
    ] {
        assert!(Index::new(&p, &BTreeSet::new()).is_none());
    }
}
