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

fn proves(p: &NirProgram) -> bool {
    let Some(index) = Index::new(p, &BTreeSet::new()) else {
        return false;
    };
    index
        .constants
        .keys()
        .any(|id| index.prove(*id, &mut 10_000).is_some())
}

#[test]
fn establish_before_use_and_join_every_caller() {
    assert!(proves(&specimen("mode=1 Pick() Pick()")));
    for body in [
        "Pick() mode=1",
        "IF out THEN mode=1 FI Pick()",
        "Pick() mode=1 Pick()",
        "mode=1 PrintE(\"x\") Pick()",
    ] {
        assert!(!proves(&specimen(body)), "{body}");
    }
    assert!(proves(&specimen("PrintE(\"x\") mode=1 Pick()")));
    let p = specimen("mode=1 Pick()");
    let entry = p.routines.iter().find(|r| r.name == "Pick").unwrap().id;
    let index = Index::new(&p, &BTreeSet::from([entry])).unwrap();
    let id = *index.constants.keys().next().unwrap();
    assert!(index.prove(id, &mut 1000).is_none());
    assert!(
        Index::new(&p, &BTreeSet::new())
            .unwrap()
            .prove(id, &mut 1)
            .is_none()
    );
}

#[test]
fn nested_returns_and_late_loss_of_a_loop_fact() {
    for (after, ok) in [("", true), ("PrintE(\"x\")", false)] {
        let p = program(&format!(
            "BYTE mode,out PROC Pick() IF mode=1 THEN out=2 ELSE PrintE(\"y\") FI RETURN
            PROC Inner() Pick() RETURN PROC Run() DO Inner() {after} UNTIL out=2 OD RETURN
            PROC First() mode=1 Run() RETURN PROC Second() mode=1 Run() RETURN
            PROC Start() Second() First() RETURN"
        ));
        assert_eq!(proves(&p), ok);
    }
}

#[test]
fn joins_are_independent_of_caller_order_and_nonreturning_paths() {
    for calls in ["First() Second()", "Second() First()"] {
        let p=program(&format!("BYTE mode,out PROC Pick() IF mode=1 THEN out=3 FI RETURN
            PROC First() mode=1 Pick() RETURN PROC Second() mode=1 Pick() RETURN PROC Start() {calls} RETURN"));
        assert!(proves(&p));
    }
    let mut p = program(
        "BYTE mode,out PROC Pick() IF mode=1 THEN out=3 FI RETURN PROC Stop() RETURN
        PROC Start() IF out THEN mode=1 ELSE Stop() FI Pick() RETURN",
    );
    assert!(!proves(&p));
    let stop = p.routines.iter_mut().find(|r| r.name == "Stop").unwrap();
    stop.blocks[0].terminator = NirTerminator::Exit;
    verify_program(&p).unwrap();
    assert!(proves(&p));
}
