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
