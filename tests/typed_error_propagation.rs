use actionc::{
    ast::{ExprKind, Item, Program, Stmt},
    lexer::tokenize,
    parser::parse,
    semantic::{self, SemanticOptions},
};

fn program(source: &str) -> Program {
    parse(&tokenize(source).unwrap()).unwrap_or_else(|errors| panic!("{source}: {errors:?}"))
}

#[test]
fn parses_checks_after_postfix_operations_and_one_handler_statement() {
    let source = "PROC Main()\nBYTE x\nUSE ALL FROM Answer\nON IO.Problem(e)\nBEGIN\nReport(e) RETURN\nEND\nON BYTE(code) RETURN\nSkip()? x=Next()?+1\nx=(items(0).v^)?\nRETURN";
    for input in [source.to_owned(), source.replace('\n', "\r\n")] {
        let p = program(&input);
        let Item::Routine(r) = &p.modules[0].items[0] else {
            panic!()
        };
        assert_eq!(r.body.len(), 7, "{:?}", r.body);
        assert!(
            matches!(&r.body[1],Stmt::Handler{body,..} if matches!(**body,Stmt::LexicalBlock{..}))
        );
        assert!(matches!(&r.body[2],Stmt::Handler{body,..} if matches!(**body,Stmt::Return{..})));
        assert!(matches!(r.body[3], Stmt::Check { .. }));
        let Stmt::Assign { value, .. } = &r.body[4] else {
            panic!()
        };
        let ExprKind::Binary { left, .. } = &value.kind else {
            panic!("{value:?}")
        };
        let ExprKind::Check { operator, .. } = left.kind else {
            panic!()
        };
        assert_eq!(&input[operator.start..operator.end], "?");
        let Stmt::Assign { value, .. } = &r.body[5] else {
            panic!()
        };
        assert!(matches!(value.kind, ExprKind::Check { .. }));
    }
}

#[test]
fn contextual_on_and_quoted_question_mark_are_unchanged() {
    let p = program(
        "TYPE Switch=ENUM [OFF ON] Switch s PROC On(BYTE x) RETURN PROC Main() BYTE on on=1 s=Switch.ON RETURN PROC Run() On(1) Print(\"?\") RETURN",
    );
    let Item::Routine(r) = &p.modules[0].items[4] else {
        panic!()
    };
    assert!(matches!(r.body[0], Stmt::Call { .. }));
}

#[test]
fn invalid_headers_and_unsupported_profiles_are_diagnosed() {
    for s in [
        "PROC Main() ON BYTE() RETURN",
        "PROC Main() ON BYTE(e)",
        "PROC Main() PrintE() ON BYTE(e) RETURN RETURN",
    ] {
        assert!(parse(&tokenize(s).unwrap()).is_err(), "{s}");
    }
    let p = program("PROC Main() ON BYTE(status) RETURN RETURN");
    for options in [
        SemanticOptions::default(),
        SemanticOptions::modern().with_target(actionc::target::TargetId::Wdc65816Native),
    ] {
        let errors = semantic::analyze_with_options(&p, options).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("requires modern Atari MIR6502")),
            "{errors:?}"
        );
    }
}
