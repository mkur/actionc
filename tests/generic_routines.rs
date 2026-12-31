use actionc::{
    lexer::tokenize,
    parser::parse,
    semantic::{SemanticModel, SemanticOptions, analyze_with_options},
};
fn analyze(source: &str) -> Result<SemanticModel, String> {
    let ast = parse(&tokenize(source).unwrap()).map_err(|e| format!("{e:?}"))?;
    analyze_with_options(&ast, SemanticOptions::modern()).map_err(|e| format!("{e:?}"))
}

fn reject(source: &str, expected: &str) {
    let error = analyze(source).unwrap_err();
    assert!(error.contains(expected), "{source}: {error}");
}

#[atari_test::case]
fn unused_templates_leave_entry_unchanged() {
    let source = "PROC Main() RETURN T FUNC Twice<T>(T value) RETURN(value+value) PROC Never<CONST BYTE N>() OWN BYTE x=[0] RETURN";
    let ast = parse(&tokenize(source).unwrap()).unwrap();
    let model = analyze(source).unwrap();
    let program = actionc::semantic::ir::lower_program(&ast, &model);
    let entry = program.entry_routine.unwrap();
    assert_eq!(model.symbols.symbols[entry.0].name, "Main");
    assert_eq!(model.routine_scopes.len(), 1);
    let source = "PROC Never<T>() RETURN";
    let ast = parse(&tokenize(source).unwrap()).unwrap();
    assert!(
        actionc::semantic::ir::lower_program(&ast, &analyze(source).unwrap())
            .entry_routine
            .is_none()
    );
}

#[atari_test::case]
fn check_unused_signatures() {
    for (source, expected) in [
        ("PROC Bad<T,T>() RETURN", "duplicate generic"),
        ("PROC Bad<T>(BYTE T) RETURN", "duplicate name"),
        ("Missing FUNC Bad<T>() RETURN(1)", "Missing"),
        (
            "TYPE Box<T>=[T x] PROC Bad<T>(Box<T,T> b) RETURN",
            "wrong number",
        ),
        ("PROC Bad<T>=$1234() RETURN", "Action! body"),
        ("PROC Bad<T>() [ $60 ]", "Action! body"),
        (
            "PROC Bad<T>() RETURN PROC Main() Bad() RETURN",
            "specialization",
        ),
    ] {
        reject(source, expected);
    }
}

#[atari_test::case]
fn concrete_callees() {
    let source = include_str!("../fixtures/nir/generic_routines.act").replace("\r\n", "\n");
    for source in [source.clone(), source.replace('\n', "\r\n")] {
        let model = analyze(&source).unwrap();
        let routines = &model.generics.routines;
        assert_eq!(routines.len(), 2);
        assert_ne!(routines[0].symbol, routines[1].symbol);
        let ast = parse(&tokenize(&source).unwrap()).unwrap();
        let program = actionc::semantic::ir::lower_program(&ast, &model);
        assert_eq!(
            model.symbols.symbols[program.entry_routine.unwrap().0].name,
            "Main"
        );
    }
    reject(
        "PROC F<T>(T a) RETURN PROC Main() F::<BYTE>() RETURN",
        "requires all",
    );
    reject(
        "PROC F<T,U>() RETURN PROC Main() F::<BYTE>() RETURN",
        "expects 2",
    );
    reject(
        "PROC F() RETURN PROC Main() F::<BYTE>() RETURN",
        "generic routine",
    );
    analyze("PROC F<T>(T a) RETURN PROC Main() F :: < BYTE > (1) RETURN").unwrap();
}

#[atari_test::case]
fn dependent_requests() {
    let recursive = "PROC F<CONST BYTE N>() F::<N>() RETURN PROC Main() F::<1>() RETURN";
    assert_eq!(analyze(recursive).unwrap().generics.checked_bodies, 1);
    reject(
        &recursive.replace("F::<N>", "F::<(N+1)>"),
        "changes generic arguments",
    );
    reject(
        &recursive
            .replace("F::<N>", "F::<2>")
            .replace("F::<1>()", "F::<1>() F::<2>()"),
        "changes generic arguments",
    );
    let e = analyze(
        "PROC F<CONST BYTE N>() IF 0 THEN N=1 FI RETURN PROC Main() F::<1>() F::<1>() RETURN",
    )
    .unwrap_err();
    assert_eq!(e.matches("requested by").count(), 1, "{e}");
    reject(
        "PROC F<CONST BYTE N>() BYTE POINTER p p=@N RETURN PROC Main() F::<0>() RETURN",
        "requested by",
    );
}

#[atari_test::case]
fn finite_routine_expansion() {
    let mut source = String::from("PROC Leaf<CONST CARD N>() RETURN PROC Main() ");
    for i in 0..1024 {
        source.push_str(&format!("Leaf::<{i}>() "));
    }
    let facts = analyze(&(source.clone() + "RETURN")).unwrap().generics;
    assert_eq!(facts.checked_bodies, 1024);
    reject(&(source + "Leaf::<1024>() RETURN"), "budget exceeded");
    let mut chain = String::from("PROC F0<T>() RETURN ");
    for i in 1..=64 {
        chain.push_str(&format!("PROC F{i}<T>() F{}::<T>() RETURN ", i - 1));
        let program = format!("{chain} PROC Main() F{i}::<BYTE>() RETURN");
        if i == 63 {
            assert_eq!(analyze(&program).unwrap().generics.checked_bodies, 64);
        }
        if i == 64 {
            reject(&program, "depth exceeds 64");
        }
    }
}
