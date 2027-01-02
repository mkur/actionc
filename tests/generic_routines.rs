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
    let Err(error) = analyze(source) else {
        panic!("expected {expected} for {source}")
    };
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

fn modules(main: &str, lib: &str) -> Result<SemanticModel, String> {
    use actionc::includes::{ModuleLoadOptions, load_compilation};
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "actionc-routines-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("main.act"), main).unwrap();
    fs::write(path.join("stacks.act"), lib).unwrap();
    let loaded = load_compilation(path.join("main.act"), &ModuleLoadOptions::default());
    fs::remove_dir_all(path).unwrap();
    let loaded = loaded.map_err(|e| format!("{e:?}"))?;
    let model =
        actionc::semantic::analyze_compilation_with_options(&loaded, SemanticOptions::modern())
            .map_err(|e| format!("{e:?}"))?;
    let semir = actionc::semantic::ir::lower_compilation(&loaded, &model);
    let nir = actionc::nir::lower_program(&semir);
    actionc::nir::verify_program(&nir).unwrap();
    actionc::nir::optimize_program(&nir).unwrap();
    Ok(model)
}

#[atari_test::case]
fn module_instances() {
    let stacks = include_str!("../samples/generic-routines/stacks.act").replace("\r\n", "\n");
    let explicit = include_str!("../fixtures/runtime/generics/explicit.act").replace("\r\n", "\n");
    for sep in ["\n", "\r\n"] {
        let model = modules(&explicit.replace('\n', sep), &stacks.replace('\n', sep)).unwrap();
        assert_eq!(model.generics.checked_bodies, 5);
    }
    assert!(
        modules(
            &explicit.replace("Clear::<BYTE,16>", "Clear::<CARD,8>"),
            &stacks
        )
        .is_err()
    );
    let library = "MODULE STACKS BYTE FUNC Local(BYTE x) RETURN(x) PUBLIC BYTE FUNC Get<T>(BYTE x) RETURN(Local(x)) PROC Uncalled() Get::<CARD>(3) RETURN ENDMODULE";
    let main = "MODULE App USE STACKS AS A USE STACKS AS B PROC Local() RETURN PROC Main() A.Get::<BYTE>(1) B.Get::<BYTE>(2) RETURN ENDMODULE";
    assert_eq!(modules(main, library).unwrap().generics.checked_bodies, 2);
    let mutual = "MODULE STACKS PUBLIC PROC F<CONST BYTE N>() G::<N>() RETURN PROC G<CONST BYTE N>() F::<(N+1)>() RETURN ENDMODULE";
    let e = modules(
        "MODULE App USE STACKS AS S PROC Main() S.F::<1>() RETURN ENDMODULE",
        mutual,
    )
    .unwrap_err();
    assert!(e.contains("changes generic arguments"), "{e}");
}

#[atari_test::case]
fn inference() {
    let prefix =
        "T FUNC Identity<T>(T x) RETURN(x) PROC Pair<T>(T a T b) RETURN BYTE b CARD c PROC Main() ";
    for call in [
        "c=Identity(c) c=Identity::<CARD>(1) c=Identity(CARD(0))",
        "Pair(1,c) Pair(c,1) Pair::<CARD>(b,c)",
    ] {
        let model = analyze(&format!("{prefix}{call} RETURN")).unwrap();
        assert_eq!(model.generics.checked_bodies, 1);
    }
    for (call, msg) in [
        ("c=Identity(0)", "cannot infer T"),
        ("Pair(c,b)", "conflicting"),
        ("Pair(c)", "requires all"),
    ] {
        reject(&format!("{prefix}{call} RETURN"), msg);
    }
    analyze("PROC Test<T>(T POINTER p T POINTER q) RETURN CARD c PROC Main() Test(NULL,@c) RETURN")
        .unwrap();
    let prefix = "TYPE Buf<T,CONST BYTE N>=[T ARRAY data(N)] Buf<CARD,4> a Buf<CARD,3> b ";
    reject(
        &format!(
            "{prefix} PROC Check<T,CONST BYTE N>(Buf<T,(N+1)> x) RETURN PROC Main() Check(a) RETURN"
        ),
        "cannot infer N",
    );
    let with_evidence = format!(
        "{prefix} PROC Check<T,CONST BYTE N>(Buf<T,(N+1)> x Buf<T,N> y) RETURN PROC Main() Check(a,b) RETURN"
    );
    analyze(&with_evidence).unwrap();
    reject(
        &with_evidence.replace("Check(a,b)", "Check(a,a)"),
        "argument 1",
    );
    let stacks = include_str!("../samples/generic-routines/stacks.act").replace("\r\n", "\n");
    let game = include_str!("../samples/generic-routines/game.act").replace("\r\n", "\n");
    let game = game
        .replace("S.Clear(@keys)", "S.Clear(@keys) S.Clear::<BYTE,16>(@keys)")
        .replace("$4000", "1");
    assert_eq!(modules(&game, &stacks).unwrap().generics.checked_bodies, 5);
}

#[atari_test::case]
fn concrete_address() {
    let prefix = "T FUNC F<T>(T a) RETURN(a) PROC Main() BYTE FUNC POINTER cb(BYTE n)";
    for tail in ["cb=@F", "cb=@F::<CARD>", "=[@F]", "=[@F::<CARD>]"] {
        assert!(
            analyze(&format!("{prefix} {tail} RETURN")).is_err(),
            "{tail}"
        );
    }
    let model = analyze(&format!("{prefix} =[@F::<BYTE>] cb=@F::<BYTE> RETURN")).unwrap();
    assert_eq!(model.generics.checked_bodies, 1);
    let stacks = include_str!("../samples/generic-routines/stacks.act");
    let source = include_str!("../fixtures/runtime/generics/callbacks.act");
    let model = modules(source, stacks).unwrap();
    assert_eq!(model.generics.checked_bodies, 5);
}

#[path = "support/generic_scale.rs"]
mod scale;
#[atari_test::case]
fn body_check_counts() {
    for (n, distinct, expected) in [(1, false, 1), (32, false, 1), (32, true, 32)] {
        let model = analyze(&scale::next_calls(n, distinct)).unwrap();
        assert_eq!(model.generics.routines.len(), expected);
        assert_eq!(model.generics.checked_bodies, expected);
    }
}

#[atari_test::case]
fn unused_body_checks() {
    reject("PROC F<T>() Missing() RETURN", "undefined symbol");
    reject(
        "PROC F<T>() Later() RETURN PROC Later() RETURN",
        "undefined symbol",
    );
    reject("PROC F<T>() IF 1 THEN [ $60 ] FI RETURN", "machine code");
    reject("PROC F<T>() F::<T,T>() RETURN", "wrong number");
    reject("PROC F<T>() F::<1>() RETURN", "wrong generic");
    reject(
        "PROC F<CONST BYTE N>() CONST BYTE N=1 RETURN",
        "duplicate name",
    );
}

#[atari_test::case]
fn dependent_types_and_expressions() {
    reject(
        "TYPE Buf<CONST BYTE N>=[BYTE ARRAY data(N)] PROC Bad<T>(Buf<T> b) RETURN",
        "wrong generic",
    );
    reject(
        "TYPE Point=[BYTE x] T FUNC Add<T>(T a) RETURN(a+a) Point p PROC Main() p=Add(p) RETURN",
        "requested by",
    );
    reject(
        "PROC Bad<T>(T POINTER p) RETURN PROC Main() Bad::<BYTE POINTER>(NULL) RETURN",
        "POINTER",
    );
    reject(
        "PROC F<T>() RETURN PROC Main() F::<BYTE() RETURN",
        "malformed",
    );
    reject(
        "PROC F<T>() RETURN PROC Main() F::<BYTE,>() RETURN",
        "expected",
    );
    reject(
        "T FUNC Make<T>() RETURN(1) BYTE x PROC Main() x=Make() RETURN",
        "cannot infer",
    );
    let source = "TYPE B<T>=[T value] PROC Leaf<T>() B<T> local RETURN ";
    let mut chain = source.to_owned();
    for i in 0..63 {
        let target = if i == 0 {
            "Leaf".into()
        } else {
            format!("R{}", i - 1)
        };
        chain.push_str(&format!("PROC R{i}<T>() {target}::<T>() RETURN "));
    }
    reject(
        &(chain + "PROC Main() R62::<BYTE>() RETURN"),
        "budget exceeded",
    );
}

#[atari_test::case]
fn profile_and_backend_selection() {
    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
    let path = std::env::temp_dir().join(format!(
        "actionc-routine-profile-{}.act",
        std::process::id()
    ));
    let source = include_str!("../fixtures/nir/generic_routines.act").replace("\r\n", "\n");
    for (backend, override_backend, ok) in [
        ("classic", None, false),
        ("mir6502", None, true),
        ("classic", Some("mir6502"), true),
        ("mir6502", Some("classic"), false),
    ] {
        std::fs::write(
            &path,
            format!(";@actionc profile modern\n;@actionc backend {backend}\n{source}"),
        )
        .unwrap();
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_actionc-emit"));
        if let Some(selected) = override_backend {
            cmd.args(["--backend", selected]);
        }
        let result = cmd
            .args(["--runtime", "standalone", "--emit-nir"])
            .arg(&path)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.success(), ok, "{err}");
        if !ok {
            assert!(
                err.contains("generic routines require modern Atari MIR6502"),
                "{err}"
            );
        }
    }
    std::fs::remove_file(path).unwrap();
    let path = std::path::Path::new("fixtures/nir/generic_routines.act");
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let result = compile_file(
            path,
            &CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone),
        );
        assert_eq!(
            result.is_ok(),
            mode == CompileMode::Mir6502,
            "{mode:?} {:?}",
            result.err()
        );
    }
    let ast = parse(&tokenize(&source).unwrap()).unwrap();
    for target in [
        actionc::target::TargetId::Motorola68000,
        actionc::target::TargetId::Wdc65816Native,
    ] {
        assert!(analyze_with_options(&ast, SemanticOptions::modern().with_target(target)).is_err());
    }
}

#[atari_test::case]
fn routine_value_requires_an_address() {
    let prefix = "T FUNC Id<T>(T a) RETURN(a) BYTE b PROC Main() ";
    reject(&format!("{prefix} b=Id::<BYTE> RETURN"), "take its address");
    reject(&format!("{prefix} b=Id(-1) RETURN"), "cannot infer T");
    reject(
        "PROC F<T>(T a) RETURN BYTE ARRAY items(10) PROC Main() F(items) RETURN",
        "cannot infer",
    );
}
