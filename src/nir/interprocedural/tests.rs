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
        assert!(!index.calls.is_empty() && !index.entries.is_empty());
        assert_eq!(index.routines.len(), index.storage.len());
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

fn folded(p: &NirProgram) -> Option<Fold> {
    fold(
        crate::backend::verify_program(p).unwrap(),
        UnexposedObjects,
        &BTreeSet::new(),
    )
    .unwrap()
}

#[test]
fn fold_changes_edges_but_keeps_bodies_stores_and_arguments() {
    let mut p = specimen("mode=1 Pick()");
    let r = p.routines.iter_mut().find(|r| r.name == "Pick").unwrap();
    let pick = r.id;
    let NirOp::Load { dest, ty, .. } = r.blocks[0].ops[0].clone() else {
        panic!()
    };
    let NirTerminator::Branch { then_edge, .. } = &mut r.blocks[0].terminator else {
        panic!()
    };
    then_edge.args.push(NirValue::Temp {
        id: dest,
        ty: ty.clone(),
    });
    let target = then_edge.target;
    r.blocks
        .iter_mut()
        .find(|b| b.id == target)
        .unwrap()
        .params
        .push(NirBlockParam {
            dest: TempId(100),
            ty,
        });
    r.temps = optimizer::collect_temps(&r.blocks);
    let result = folded(&p).unwrap();
    let id = |name| p.routines.iter().find(|r| r.name == name).unwrap().id;
    assert_eq!(result.program.routines.len(), p.routines.len());
    assert_eq!(result.lost, BTreeSet::from([(pick, id("B"))]));
    assert!(result.surviving.contains(&(pick, id("A"))));
    assert!(result.exposed.contains(&id("Start")));
    assert_eq!(p.routines.last(), result.program.routines.last());
    assert!(
        result
            .program
            .routines
            .iter()
            .find(|r| r.id == pick)
            .unwrap()
            .blocks
            .iter()
            .all(|b| !matches!(b.terminator, NirTerminator::Branch { .. }))
    );
    p.routines[0].blocks[0].terminator = NirTerminator::Open;
    assert!(crate::backend::verify_program(&p).is_err());
}

#[test]
fn one_remaining_call_keeps_the_pair() {
    let p = program(
        "BYTE mode,out PROC A() out==+1 RETURN PROC Pick() IF mode=2 THEN A() FI A() RETURN PROC Start() mode=1 Pick() RETURN",
    );
    let result = folded(&p).unwrap();
    assert!(result.lost.is_empty());
    assert_eq!(result.surviving, calls(&p));
    assert!(folded(&specimen("Pick() mode=1")).is_none());
}

#[test]
fn ordinary_addresses_must_reach_every_pointer_reload() {
    for (setup, write, ok) in [
        ("p=@data", "p^=8 p^=9", true),
        ("p=$9000", "p^=8", false),
        ("p=@data", "p^=8 p=$9000 p^=9", false),
        ("p=@data IF out THEN p=$9000 FI", "p^=8", false),
        ("p=@data", "p^=8 PrintE(\"x\") p^=9", false),
    ] {
        let p=program(&format!("BYTE mode,out,data BYTE POINTER p PROC Put() {write} RETURN
          PROC Pick() IF mode=1 THEN out=3 FI RETURN PROC Start() mode=1 {setup} Put() Pick() RETURN"));
        assert_eq!(proves(&p), ok, "{setup} {write}");
    }
}

#[test]
fn byte_dispatch_folds_and_string_provider_blocks_the_next_iteration() {
    let p = demo("SORT.DM1");
    let result = folded(&p).expect("loop preserved kind");
    assert_eq!(result.lost.len(), 8);
    assert_eq!(result.program.routines.len(), p.routines.len());
    assert!(folded(&demo("SORT.DM2")).is_none());
}

#[test]
fn data_exposure_aliases_and_independent_entries_prevent_folding() {
    for source in [
        "BYTE mode,out PROC Pick() IF mode=1 THEN out=2 FI RETURN
         CARD ARRAY refs(1)=[@mode] PROC Start() mode=1 Pick() out=refs(0) RETURN",
        "BYTE mode,out PROC Pick() IF mode=1 THEN out=2 FI RETURN
         CARD ARRAY refs(1)=[@Pick] PROC Start() mode=1 Pick() out=refs(0) RETURN",
        "BYTE mode,out PROC Pick() IF mode=1 THEN out=2 FI RETURN
         PROC POINTER hook() PROC Start() mode=1 Pick() hook() RETURN",
        "BYTE mode,out BYTE view=mode PROC Pick() IF mode=1 THEN out=2 FI RETURN
         PROC Start() mode=1 Pick() out=view RETURN",
        "VOLATILE BYTE mode BYTE out PROC Pick() IF mode=1 THEN out=2 FI RETURN
         PROC Start() mode=1 Pick() RETURN",
        "BYTE mode,out PROC Pick() IF mode=1 THEN out=2 Pick() FI RETURN
         PROC Start() mode=1 Pick() RETURN",
        "BYTE mode,out PROC Pick() IF mode=1 THEN out=2 [ $EA ] FI RETURN
         PROC Start() mode=1 Pick() RETURN",
    ] {
        assert!(folded(&program(source)).is_none(), "{source}");
    }
}
