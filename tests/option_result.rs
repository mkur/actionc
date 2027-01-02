use actionc::{
    includes::{ModuleLoadOptions, load_compilation},
    semantic::{SemanticOptions, analyze_compilation_with_options},
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn checked_bodies(source: &str) -> Result<usize, String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let project = std::env::temp_dir().join(format!(
        "actionc-option-result-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&project).unwrap();
    let main = project.join("main.act");
    std::fs::write(&main, source).unwrap();
    let options = ModuleLoadOptions {
        module_paths: vec!["samples/generic-routines".into()],
        ..Default::default()
    };
    let loaded = load_compilation(main, &options);
    std::fs::remove_dir_all(&project).unwrap();
    let loaded = loaded.map_err(|e| format!("{e:?}"))?;
    let model = analyze_compilation_with_options(&loaded, SemanticOptions::modern())
        .map_err(|e| format!("{e:?}"))?;
    Ok(model.generics.checked_bodies)
}

fn reject(source: &str, message: &str) {
    let errors = checked_bodies(source).unwrap_err();
    assert!(errors.contains(message), "{errors}");
}

#[atari_test::case]
fn option_callbacks_and_checked_operands_are_typed() {
    let client = |expr: &str| {
        format!(
            "MODULE CLIENT\nUSE OPTIONS AS O
        BYTE FUNC Wrong(CARD n) RETURN(BYTE(n))
        CARD FUNC Score(BYTE n) RETURN(CARD(n)+256)
        PROC Main()
          LET key=O.Option<BYTE>.SOME(1)
          LET x={expr}
        RETURN
        ENDMODULE"
        )
    };
    for newline in ["\n", "\r\n"] {
        let src = client("O.Map(key,@Score) LET y=O.Map::<BYTE,CARD>(key,@Score)");
        assert_eq!(checked_bodies(&src.replace('\n', newline)).unwrap(), 1);
    }
    reject(&client("O.Map(key,@Wrong)"), "conflicting evidence");
    reject(&client("key?"), "option-returning function");
}

#[atari_test::case]
fn result_alias_and_type_only_module_share_one_specialization() {
    let source = "MODULE CLIENT
USE RESULTS AS R
USE RESULTS.TYPES AS RT
PROC Main()
  LET RT.Result<BYTE,CARD> a=.OK(7)
  LET R.Result<BYTE,CARD> b=.ERROR(300)
  LET first=R.IsOk(a)
  LET second=R.IsOk(b)
RETURN ENDMODULE";
    assert_eq!(checked_bodies(source).unwrap(), 1);
}

#[atari_test::case]
fn result_errors_require_explicit_conversion() {
    let client = |expr: &str| {
        format!(
            "MODULE CLIENT
        USE RESULTS AS R
        TYPE First=VARIANT [MISSING IO [BYTE code]]
        TYPE Second=VARIANT [MISSING IO [BYTE code]]
        Second FUNC Translate(First reason)
          CASE reason OF
            WHEN First.MISSING THEN RETURN(Second.MISSING)
            WHEN First.IO(code) THEN RETURN(Second.IO(code))
          ESAC
        R.Result<BYTE,Second> FUNC Convert(R.Result<BYTE,First> input)
          LET n={expr}?
        RETURN(R.Result<BYTE,Second>.OK(n))
        PROC Main()
          LET result=Convert(R.Result<BYTE,First>.ERROR(First.MISSING))
        RETURN
        ENDMODULE"
        )
    };
    reject(&client("input"), "cannot forward");
    assert_eq!(
        checked_bodies(&client("R.MapError(input,@Translate)")).unwrap(),
        1
    );
}

#[atari_test::case]
fn aliases_share_an_option_but_stacks_owns_a_distinct_type() {
    let source = |other: &str| {
        format!(
            "MODULE CLIENT
        USE OPTIONS AS O
        USE {other} AS S
        PROC Main()
          LET v=O.IsNone::<BYTE>(S.Option<BYTE>.NONE)
        RETURN
        ENDMODULE"
        )
    };
    assert_eq!(checked_bodies(&source("OPTIONS")).unwrap(), 2);
    reject(&source("STACKS"), "argument 1 expects");
}

fn score_client(expr: &str) -> String {
    format!(
        "MODULE TEST
USE OPTIONS AS O
USE RESULTS AS R
CARD FUNC Points(BYTE n) RETURN(CARD(n)*100)
CARD FUNC Wrong(CARD n) RETURN(n)
R.Result<CARD,BYTE> FUNC Score(R.Result<BYTE,BYTE> input)
RETURN({expr})
PROC Main() RETURN
ENDMODULE"
    )
}

#[atari_test::case]
fn aggregate_call_diagnostics_are_reported_before_lowering() {
    assert_eq!(
        checked_bodies(&score_client("R.Map::<BYTE,BYTE,CARD>(input,Points)")).unwrap(),
        1
    );
    reject(&score_client("R.Map(input,@Wrong)"), "conflicting evidence");
    reject(&score_client("R.Map(input,Wrong)"), "conflicting evidence");
    reject(
        &score_client("R.Map::<BYTE,BYTE,CARD>(input,Wrong)"),
        "argument 2 expects",
    );
    assert_eq!(
        checked_bodies(&score_client("R.Map(input,Points)")).unwrap(),
        1
    );
    let callbacks = score_client("R.Map(input,Points)").replace(
        "RETURN(R.Map",
        "LET another=R.Map(input,@Points) RETURN(R.Map",
    );
    assert_eq!(checked_bodies(&callbacks).unwrap(), 1);
    let generic = score_client("R.Map(input,Widen::<BYTE>)").replace(
        "CARD FUNC Wrong(CARD n) RETURN(n)",
        "CARD FUNC Widen<T>(T n) RETURN(CARD(n))",
    );
    assert_eq!(checked_bodies(&generic).unwrap(), 2);
    reject(&generic.replace("Widen::<BYTE>", "Widen"), "specialization");
    checked_bodies(&score_client(".OK(1)")).unwrap();
    reject(
        &score_client(".OK(Points)"),
        "expected a value for the payload",
    );
    reject(&score_client(".MISSING(1)"), "unknown constructor");
    reject(&score_client("R.Map(.OK(1),Points)"), "cannot infer E");
    assert_eq!(
        checked_bodies(&score_client("R.Map::<BYTE,BYTE,CARD>(.OK(1),Points)")).unwrap(),
        1
    );
}

#[atari_test::case]
fn ordinary_calls_check_bare_and_specialized_callback_signatures() {
    let source = "MODULE TEST
T FUNC Id<T>(T n) RETURN(n)
CARD FUNC Wrong(CARD n) RETURN(n)
PROC Apply(BYTE FUNC POINTER f(BYTE x))
  LET a=f(1)
RETURN
PROC Main() Apply(Id::<BYTE>) RETURN ENDMODULE";
    assert_eq!(checked_bodies(source).unwrap(), 1);
    for other in ["Wrong", "@Wrong", "Id::<CARD>"] {
        reject(&source.replace("Id::<BYTE>", other), "argument 1 expects");
    }
}

#[atari_test::case]
fn local_module_opening_tracks_public_identity_and_visibility() {
    let source = |body: &str| {
        format!(
            "MODULE APP USE OPTIONS AS O USE RESULTS AS R
PROC Main()
{body}
RETURN ENDMODULE"
        )
    };
    reject(
        &source("USE ALL FROM O\nUSE ALL FROM R"),
        "collision for `Map`",
    );
    let body = "BEGIN\nUSE ALL FROM O\nLET a=IsSome(Option<BYTE>.SOME(1))\nEND";
    checked_bodies(&source(body)).unwrap();
    reject(
        &source(&format!("{body}\nLET b=IsSome(O.Option<BYTE>.NONE)")),
        "IsSome",
    );
}

#[atari_test::case]
fn pipelines_call_the_named_stage_and_require_unambiguous_checks() {
    for expr in [
        "input |> R.Map(Points)",
        "input |> R.Map::<BYTE,BYTE,CARD>(Points)",
    ] {
        assert_eq!(checked_bodies(&score_client(expr)).unwrap(), 1);
    }
    reject(&score_client("input |> R.Map"), "named call");
    reject(&score_client("input |> R.Map(Points)?"), "check its result");
    let source = "BYTE FUNC Id(BYTE n) RETURN(n) PROC Main() IF 1+2 |> Id() THEN RETURN FI RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    assert!(
        actionc::semantic::analyze(&ast)
            .unwrap_err()
            .iter()
            .any(|d| d.message.contains("modern profile"))
    );
    actionc::semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
}

#[atari_test::case]
fn selective_import_preserves_public_type_identity_only() {
    let source = "MODULE CLIENT
USE RESULTS AS R
USE Result FROM RESULTS
USE IOError FROM ATARI.CIO
USE ATARI.CIO
PROC Main()
  LET reason=CIO.IOError.END_OF_FILE
  LET Result<BYTE,IOError> v=R.Result<BYTE,CIO.IOError>.ERROR(reason)
  LET x=R.IsOk(v)
RETURN ENDMODULE";
    checked_bodies(source).unwrap();
    reject(&source.replace("R.IsOk", "IsOk"), "IsOk");
    reject(
        &source.replace("USE Result FROM", "USE Map FROM"),
        "not a type",
    );
    reject(
        &source.replace(
            "USE IOError FROM ATARI.CIO",
            "USE IOError FROM ATARI.CIO USE Refill FROM ATARI.CIO.BUFFER",
        ),
        "no public type",
    );
    reject(
        &source.replace(
            "USE RESULTS AS R",
            "USE RESULTS AS R USE Option FROM OPTIONS USE Option FROM STACKS",
        ),
        "collision",
    );
}

#[atari_test::case]
fn cio_character_results_share_callbacks_with_results() {
    let source = "MODULE CLIENT
USE ATARI.CIO
USE RESULTS AS R
CARD FUNC Code(CHAR ch) RETURN(CARD(ch))
R.Result<CARD,CIO.IOError> FUNC Convert(CHAR ch) RETURN(.OK(CARD(ch)))
PROC Main()
  LET a=CIO.GetD(2)
  LET R.Result<CHAR,CIO.IOError> b=a
  LET first=R.Map(a,Code)
  LET second=R.Map(b,Code)
  LET CIO.Value<CARD> third=R.AndThen(a,Convert)
  LET fourth=R.AndThen(b,Convert)
RETURN ENDMODULE";
    assert_eq!(checked_bodies(source).unwrap(), 2);
    reject(
        &source.replace("Code(CHAR", "Code(BYTE"),
        "conflicting evidence",
    );
    reject(
        &source.replace("CARD,CIO.IOError", "CARD,BYTE"),
        "conflicting evidence",
    );
}
