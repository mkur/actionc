use actionc::{
    ast::{ExprKind, Item, Program, Stmt},
    lexer::tokenize,
    nir::{self, NirPromotionPolicy},
    parser::parse,
    semantic::{self, SemanticOptions},
    target::TargetId,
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
    let disabled = SemanticOptions {
        typed_error_propagation: false,
        ..SemanticOptions::modern()
    };
    for options in [
        SemanticOptions::default(),
        SemanticOptions::modern().with_target(TargetId::Wdc65816Native),
        SemanticOptions::modern().with_target(TargetId::Wdc65816Small),
        disabled.with_target(TargetId::Motorola68000),
        disabled.with_target(TargetId::Atari6502),
    ] {
        for (source, token) in [
            ("PROC Main() ON BYTE(status) RETURN RETURN", "ON"),
            ("PROC Main() BYTE item item? RETURN", "?"),
        ] {
            let errors = semantic::analyze_with_options(&program(source), options).unwrap_err();
            assert!(
                errors.iter().any(|e| e
                    .message
                    .contains("requires modern Atari MIR6502 or Motorola 68000")
                    && e.span.start == source.find(token).unwrap()),
                "{options:?}: {errors:?}"
            );
        }
    }
}

const TARGETS: [TargetId; 2] = [TargetId::Atari6502, TargetId::Motorola68000];

fn rejected(source: &str, message: &str) {
    let p = program(source);
    for target in TARGETS {
        let errors =
            semantic::analyze_with_options(&p, SemanticOptions::modern().with_target(target))
                .unwrap_err();
        assert!(
            errors.iter().any(|e| e.message.contains(message)),
            "{target:?} {source}: {errors:?}"
        );
    }
}

fn verified(source: &str) {
    let p = program(source);
    for target in TARGETS {
        let model =
            semantic::analyze_with_options(&p, SemanticOptions::modern().with_target(target))
                .unwrap_or_else(|e| panic!("{target:?} {source}: {e:?}"));
        let sem = semantic::ir::lower_program(&p, &model);
        let raw = nir::lower_program(&sem);
        nir::verify_program(&raw).unwrap();
        let policy = if target == TargetId::Motorola68000 {
            NirPromotionPolicy::NativeLoops
        } else {
            NirPromotionPolicy::Conservative
        };
        let opt = nir::optimize_program_with_promotion(&raw, policy).unwrap();
        nir::verify_program(&opt).unwrap();
    }
}

#[test]
fn reversed_and_generic_shapes_preserve_exact_error_identity() {
    verified(
        "TYPE R<T>=VARIANT [ok [T n] Error [BYTE e]] TYPE Status=VARIANT [ERROR [BYTE why] OK] Status FUNC Skip() RETURN(Status.OK) R<CARD> FUNC Run() Skip()? LET n=R<BYTE>.ok(5)? RETURN(R<CARD>.OK(n)) PROC Main() RETURN",
    );
    rejected(
        "TYPE E=VARIANT [A B] TYPE Other=VARIANT [A B] TYPE R<T>=VARIANT [OK FAILED [T why]] R<E> result R<Other> FUNC Convert() result? RETURN(R<Other>.OK) PROC Main() RETURN",
        "cannot forward",
    );
    for shape in [
        "OK ERROR",
        "OK ERROR [BYTE x,y]",
        "OK ERROR [BYTE code] FAILED [BYTE e]",
        "NONE SOME [BYTE value] EXTRA",
        "NONE [BYTE reason] SOME [BYTE value]",
        "NONE SOME",
        "OK [BYTE x,y] FAILED [BYTE e]",
        "OK FAILED",
        "OK FAILED [BYTE code] END_OF_FILE",
        "SUCCESS FAILED [BYTE e]",
    ] {
        rejected(
            &format!("TYPE R=VARIANT [{shape}] R result PROC Main() result? RETURN"),
            "? requires exactly",
        );
    }
    rejected(
        "TYPE R=VARIANT [OK FAILED [BYTE e]] R r1 PROC Main() LET n=r1? RETURN",
        "OK carries no value",
    );
    rejected(
        "TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]] R r1 PROC Main() r1? RETURN",
        "OK carries a value",
    );
    rejected(
        "TYPE R=VARIANT [OK ERROR [BYTE e]] TYPE S=VARIANT [OK FAILED [CARD e]] R r1 S FUNC F() r1? RETURN(S.OK) PROC Main() RETURN",
        "cannot forward",
    );
    rejected(
        "TYPE A=VARIANT [X Y] TYPE B=VARIANT [X Y] TYPE R=VARIANT [OK ERROR [A why]] TYPE S=VARIANT [OK ERROR [B why]] R r1 S FUNC F() r1? RETURN(S.OK) PROC Main() RETURN",
        "cannot forward",
    );
    rejected(
        "TYPE R=VARIANT [OK FAILED [BYTE e]] R r1 R FUNC F() r1? PROC Main() RETURN",
        "may exit without RETURN",
    );
}

#[test]
fn handlers_are_local_typed_and_must_return() {
    let pre = "TYPE R=VARIANT [OK FAILED [BYTE e]] R result ";
    verified(&format!(
        "{pre} TYPE W=VARIANT [OK FAILED [CARD e]] W other PROC Main() ON BYTE(status) RETURN ON CARD(status) RETURN result? other? RETURN"
    ));
    verified(&format!(
        "{pre} BYTE FUNC Test() ON BYTE(e) RETURN(e) result? RETURN(0) PROC Main() RETURN"
    ));
    verified(
        "TYPE E=VARIANT [A B] TYPE R=VARIANT [OK FAILED [E e]] R r1 PROC Main() ON E(err) CASE err OF WHEN E.A THEN RETURN WHEN E.B THEN RETURN ESAC r1? r1? RETURN",
    );
    for (body, message) in [
        ("result? RETURN", "cannot forward Byte"),
        ("ON BYTE(e) RETURN ON BYTE(f) RETURN RETURN", "duplicate ON"),
        ("ON BYTE(e) PrintBE(e) RETURN", "every ON"),
        ("ON BYTE(e) result? RETURN", "inside an ON"),
        ("ON BYTE(e)\nBEGIN\ne=1 RETURN\nEND\nRETURN", "immutable"),
        ("ON BYTE(e) RETURN PrintBE(e) RETURN", "undefined symbol"),
        (
            "ON BYTE(e)\nBEGIN\nPrintBE(x) RETURN\nEND\nLET x=1 RETURN",
            "undefined symbol",
        ),
    ] {
        rejected(&format!("{pre} PROC Main() {body}"), message);
    }
}

#[test]
fn handlers_require_initialization_at_each_check() {
    let pre = "TYPE R=VARIANT [OK FAILED [BYTE e]] R result BYTE FUNC F(BYTE cond) BYTE x ON BYTE(e) RETURN(x) ";
    let tail = " RETURN(0) PROC Main() RETURN";
    for body in [
        "x=1 result?",
        "IF cond THEN x=1 ELSE x=2 FI result?",
        "IF cond THEN RETURN(2) ELSE x=1 FI result?",
    ] {
        verified(&format!("{pre}{body}{tail}"));
    }
    for body in [
        "result? x=1 result?",
        "IF cond THEN x=1 FI result?",
        "WHILE cond DO x=1 OD result?",
    ] {
        rejected(&format!("{pre}{body}{tail}"), "uninitialized local");
    }
}

#[test]
fn checks_are_evaluated_values_only() {
    let pre = "TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]] R item BYTE ARRAY data(16) BYTE FUNC F() BYTE x ON BYTE(e) RETURN(x) ";
    let tail = " RETURN(0) PROC Main() RETURN";
    rejected(&format!("{pre}x=item?{tail}"), "uninitialized local");
    rejected(
        &format!("{pre}x=0 x=SIZEOF(data(item?)){tail}"),
        "evaluated expression",
    );
    rejected(
        &format!("{pre}x=0 x=IF 1 THEN 1 ELSE x? FI{tail}"),
        "? requires exactly",
    );
    verified(&format!("{pre}x=0 x=data(item?)+item?{tail}"));
    for body in ["x=0 x=@item?", "x=0 item?=3"] {
        let source = format!("{pre}{body}{tail}");
        if let Ok(p) = parse(&tokenize(&source).unwrap()) {
            for target in TARGETS {
                assert!(
                    semantic::analyze_with_options(
                        &p,
                        SemanticOptions::modern().with_target(target)
                    )
                    .is_err(),
                    "{target:?} {source}"
                );
            }
        }
    }
}

#[test]
fn a_handler_can_leave_its_own_loop_but_cannot_escape_the_routine() {
    let pre = "TYPE R=VARIANT [OK FAILED [BYTE status]] R item PROC Main() ON BYTE(e)\nBEGIN\n";
    let tail = "\nRETURN\nEND\nitem? RETURN";
    verified(&format!("{pre}DO EXIT OD{tail}"));
    rejected(&format!("{pre}EXIT{tail}"), "EXIT outside loop");
    rejected(
        "TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]] R item R FUNC F() BYTE x=item? RETURN(item) PROC Main() RETURN",
        "? and selection expressions require a runtime value",
    );
    rejected(
        "TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]] R item CONST BYTE n=item? PROC Main() RETURN",
        "evaluated expression",
    );
}

#[test]
fn returning_every_arm_after_a_check_has_no_implicit_aggregate_fallthrough() {
    verified(
        "TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]]
         R input
         R FUNC Wrap()
           LET n=input?
           CASE input OF
           WHEN R.OK(v) THEN
             IF v=1 THEN RETURN(R.OK(n)) ELSE RETURN(R.OK(n+v)) FI
           WHEN R.FAILED(e) THEN RETURN(R.FAILED(e))
           ESAC
         PROC Main() ON BYTE(e) RETURN input=R.OK(21) LET answer=Wrap()? RETURN",
    );
}

#[atari_test::case]
fn option_checks_return_the_destination_none_without_an_error_payload() {
    let types = "TYPE Item=VARIANT [none some [BYTE value]] TYPE Score=VARIANT [SOME [CARD points] NONE] TYPE R=VARIANT [OK [BYTE n] ERROR [BYTE reason]]";
    verified(&format!(
        "{types} Score FUNC Points(Item input) LET n=input? RETURN(.SOME(CARD(n)*100)) PROC Main() LET v=Points(.NONE) RETURN"
    ));
    rejected(
        &format!("{types} PROC Main() Item input input? RETURN"),
        "SOME carries a value",
    );
    rejected(
        &format!("{types} R FUNC Test(Item input) LET n=input? RETURN(.OK(n)) PROC Main() RETURN"),
        "option-returning function",
    );
    rejected(
        &format!(
            "{types} Score FUNC Test(R input) LET n=input? RETURN(.SOME(n)) PROC Main() RETURN"
        ),
        "cannot forward",
    );
}
