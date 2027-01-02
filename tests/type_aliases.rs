use actionc::{
    includes::{ModuleLoadOptions, load_compilation_from_provider},
    semantic::{self, SemanticModel, SemanticOptions},
    source::{InMemorySourceProvider, SourceOrigin},
};

fn check(app: &str, library: &str) -> Result<SemanticModel, String> {
    let root = SourceOrigin::host("project/main.act");
    let provider = InMemorySourceProvider::default()
        .with_source(root.clone(), app.as_bytes().to_vec())
        .with_source(
            SourceOrigin::host("project/lib.act"),
            library.as_bytes().to_vec(),
        );
    let loaded = load_compilation_from_provider(root, &provider, &ModuleLoadOptions::default())
        .map_err(|d| format!("{d:?}"))?;
    let model = semantic::analyze_compilation_with_options(&loaded, SemanticOptions::modern())
        .map_err(|d| format!("{d:?}"))?;
    let ir = semantic::ir::lower_compilation(&loaded, &model);
    let nir = actionc::nir::lower_program(&ir);
    actionc::nir::verify_program(&nir).unwrap();
    actionc::nir::optimize_program(&nir).unwrap();
    Ok(model)
}

#[atari_test::case]
fn concrete_aliases_share_identities_across_modules() {
    let lib = "MODULE Lib
PUBLIC TYPE Maybe=Option<Id>
PUBLIC TYPE Id=BYTE
PUBLIC TYPE Option<T>=VARIANT [NONE SOME [T value]]
PUBLIC TYPE Mask=BYTE POINTER
PUBLIC TYPE RunState=ENUM [Idle Running]
ENDMODULE";
    let app = "MODULE App USE Lib AS L USE Maybe FROM Lib
TYPE Key=Maybe
TYPE Mode=L.RunState
Mode state
BYTE answer
L.Mask addr
Key FUNC Make(L.Id n) RETURN(Key.SOME(n))
PROC Main()
  TYPE Local=Key
  state=Mode.Idle
  addr=@answer
  LET L.Option<BYTE> k=Make(7)
  CASE k OF
    WHEN Local.SOME(n) THEN addr^=n
    WHEN L.Maybe.NONE THEN answer=0
  ESAC
RETURN ENDMODULE";
    assert_eq!(check(app, lib).unwrap().generics.instances.len(), 1);
    let private = lib.replace("PUBLIC TYPE Maybe", "TYPE Maybe");
    assert!(check(app, &private).unwrap_err().contains("no public type"));
}

#[atari_test::case]
fn alias_cycles_and_distinct_nominal_types_fail() {
    for (body, needle) in [
        (
            "TYPE Left=Right TYPE Right=Left PROC Main() RETURN",
            "cyclic type alias",
        ),
        (
            "TYPE X=BYTE POINTER TYPE Y=X POINTER PROC Main() RETURN",
            "cannot itself be a pointer",
        ),
        ("TYPE X=Missing PROC Main() RETURN", "unknown type"),
        (
            "TYPE A=[BYTE n] TYPE B=[BYTE n] TYPE Other=B A first Other second PROC Main() first=second RETURN",
            "assign",
        ),
    ] {
        let errors = check(&format!("MODULE App {body} ENDMODULE"), "").unwrap_err();
        assert!(errors.contains(needle), "{errors}");
    }
}

#[atari_test::case]
fn generic_aliases_expand_in_the_defining_scope_and_infer_at_the_call() {
    let lib = "MODULE Lib
PUBLIC TYPE Pair<A,B>=[A first B second]
PUBLIC TYPE Swapped<X,Y>=Pair<Y,X>
PUBLIC TYPE Stack<T,CONST BYTE N>=[T ARRAY items(N)]
PUBLIC TYPE ByteStack<CONST BYTE N>=Stack<BYTE,N>
ENDMODULE";
    let app = "MODULE App USE Lib AS L
TYPE Pair=[BYTE item]
TYPE Id<T>=T
TYPE Small=Id<Id<BYTE>>
TYPE Local<T>=L.Swapped<BYTE,T>
TYPE DataStack=L.ByteStack<16>
T FUNC Head<T>(Local<T> p) RETURN(p.first)
BYTE FUNC Count<CONST BYTE Size>(L.ByteStack<Size> s) RETURN(Size)
PROC Main()
  L.Pair<CARD,BYTE> p
  Local<CARD> other
  DataStack stack
  L.Stack<Small,16> same
  LET a=Head(p)
  LET b=Head(other)
  LET c=Count(stack)
  LET d=Count(same)
RETURN ENDMODULE";
    let model = check(app, lib).unwrap();
    assert_eq!(model.generics.instances.len(), 2);
    assert_eq!(model.generics.checked_bodies, 2);
    for arg in ["BYTE", "256", "1,2"] {
        assert!(
            check(
                &app.replace("ByteStack<16>", &format!("ByteStack<{arg}>")),
                lib
            )
            .is_err()
        );
    }
}

#[atari_test::case]
fn aliases_preserve_handler_and_locally_opened_constructor_identity() {
    check(
        "MODULE App
        TYPE Problem=VARIANT [BadInput]
        TYPE Reason=Problem
        TYPE Status=VARIANT [OK ERROR [Problem reason]]
        TYPE Option<T>=VARIANT [NONE SOME [T value]]
        TYPE Maybe=Option<BYTE>
        Status FUNC Read() RETURN(.ERROR(.BadInput))
        PROC Main()
          USE ALL FROM Maybe
          ON Reason(why) RETURN
          LET item=SOME(3)
          CASE item OF WHEN .SOME(x) THEN Read()? WHEN NONE THEN RETURN ESAC
        RETURN ENDMODULE",
        "",
    )
    .unwrap();
}

#[atari_test::case]
fn expanding_alias_cycles_are_diagnosed_even_when_unused() {
    for decl in [
        "TYPE Loop<T>=Loop<T>",
        "TYPE Box<T>=[T n] TYPE Loop<T>=Loop<Box<T>>",
        "TYPE Loop<T>=B<T> TYPE B<T>=Loop<T>",
    ] {
        let error = check(
            &format!("MODULE App {decl} PROC Main() RETURN ENDMODULE"),
            "",
        )
        .unwrap_err();
        assert!(
            error.contains("type alias") && error.contains("Loop"),
            "{error}"
        );
    }
}

const MEMBERS: &str = "MODULE App
TYPE Mode=ENUM [Idle Running]
TYPE State=ENUM [Running Idle]
TYPE Option<T>=VARIANT [NONE SOME [T value]]
TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E reason]]
TYPE Checked<T>=Result<T,BYTE>
TYPE Outcome=Checked<Option<Mode>>
Mode current
State other
Outcome FUNC Read() RETURN(.OK(.SOME(.Idle)))
PROC Take(Outcome outcome) RETURN
PROC Main()
  Outcome result
  current=.Idle other=.Idle
  LET Outcome saved=.OK(.NONE)
  result=.ERROR(8)
  Take(.OK(.SOME(.Running)))
  IF current=Mode.Running THEN Error(6) FI
RETURN ENDMODULE";

#[atari_test::case]
fn dotted_values_require_precise_context_at_every_level() {
    check(MEMBERS, "").unwrap();
    for (from, to, needle) in [
        ("LET Outcome saved", "LET saved", "annotate"),
        (".SOME(.Running)", ".SOME(.Bad)", "Bad"),
        (".SOME(.Running)", ".SOME(State.Idle)", "exact enum"),
        (".SOME(.Running)", ".SOME()", "payload"),
        (".ERROR(8)", ".ERROR(.Idle)", "concrete"),
        ("current=.Idle", "current=.Idle()", "concrete"),
    ] {
        let errors = check(&MEMBERS.replace(from, to), "").unwrap_err();
        assert!(errors.contains(needle), "{errors}");
    }
}

#[atari_test::case]
fn dotted_patterns_keep_binders_guards_and_enum_coverage() {
    let source = MEMBERS
        .replace(
            "  Outcome result",
            "  TYPE Counter=[BYTE field]\n  Counter When\n  Outcome result",
        )
        .replace(
            "  Take(.OK(.SOME(.Running)))",
            "  CASE current OF
    WHEN .Idle, Mode.Running THEN When.field=1
    ELSE When.field=0
  ESAC
  CASE Read() OF
    WHEN .OK(.SOME(.Idle)) THEN When.field=2
    WHEN .OK(.SOME(n)) IF When.field>0 THEN current=n
    WHEN .OK(.NONE) THEN When.field=3
    WHEN .OK(item) THEN
      CASE item OF WHEN .SOME(x) THEN current=x WHEN .NONE THEN When.field=4 ESAC
    WHEN .ERROR(_) THEN When.field=5
  ESAC
  LET output=CASE saved OF
    WHEN .OK(.NONE) THEN 1
    WHEN .OK(_) THEN 2
    WHEN .ERROR(code) THEN code
  ESAC",
        );
    check(&source, "").unwrap();
    for (from, to, needle) in [
        ("Mode.Running", "Mode.Idle", "duplicate"),
        ("Mode.Running", "State.Running", "exact selector enum"),
        (".OK(.NONE) THEN", ".OK(.NNOE) THEN", "NNOE"),
        (
            "WHEN .OK(item) THEN",
            "WHEN .OK(item) THEN item=.NONE",
            "immutable",
        ),
        ("WHEN .OK(_) THEN 2", "", "non-exhaustive"),
    ] {
        let errors = check(&source.replace(from, to), "").unwrap_err();
        assert!(errors.contains(needle), "{errors}");
    }
}
