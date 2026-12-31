use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use std::path::Path;

#[atari_test::case]
fn concrete_stack_control_compiles() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(goal);
        compile_file(
            Path::new("fixtures/runtime/generics/concrete.act"),
            &options,
        )
        .unwrap();
    }
}

use actionc::{
    lexer::tokenize,
    parser::parse,
    semantic::{SemanticModel, SemanticOptions, analyze_with_options},
};

fn analyze(source: &str) -> Result<SemanticModel, String> {
    let ast = parse(&tokenize(source).unwrap()).map_err(|e| format!("{e:?}"))?;
    analyze_with_options(&ast, SemanticOptions::modern()).map_err(|e| format!("{e:?}"))
}

#[atari_test::case]
fn integral_capacities_and_checked_layout() {
    let prefix =
        "TYPE Buf<CONST BYTE N,T>=[T ARRAY data(N)] TYPE Many<CONST CARD N>=[BYTE ARRAY data(N)] ";
    let model = analyze(&format!(
        "{prefix} Buf<1,BYTE> x Buf<255,CARD> y Many<256> z PROC Main() RETURN"
    ))
    .unwrap();
    let sizes: Vec<_> = model
        .generics
        .instances
        .iter()
        .map(|i| model.layout.record_for_owner(i.owner).unwrap().size)
        .collect();
    assert_eq!(sizes, [1, 510, 256]);
    for (app, expected) in [
        ("Buf<0,BYTE>", "positive"),
        ("Buf<256,BYTE>", "0..=255"),
        ("Buf<257,CARD>", "0..=255"),
        ("Many<65536>", "0..=65535"),
        ("Buf<BYTE,1>", "constant integer"),
        ("Buf<1,1>", "type argument"),
    ] {
        let error = analyze(&format!("{prefix} {app} val PROC Main() RETURN")).unwrap_err();
        assert!(error.contains(expected), "{app}: {error}");
    }
    assert!(
        analyze("TYPE Huge<CONST CARD N>=[CARD ARRAY cells(N,N)] Huge<400> val PROC Main() RETURN")
            .is_err()
    );
}

#[atari_test::case]
fn constant_parameter_modes() {
    let path = Path::new("fixtures/runtime/generics/capacity.act");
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
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_actionc-emit"))
        .args([
            "--profile",
            "modern",
            "--backend",
            "mir6502",
            "--runtime",
            "standalone",
            "--emit-nir",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ast = parse(
        &tokenize("TYPE Buf<CONST BYTE N>=[BYTE ARRAY items(N)] Buf<1> x PROC Main() RETURN")
            .unwrap(),
    )
    .unwrap();
    for target in [
        actionc::target::TargetId::Motorola68000,
        actionc::target::TargetId::Wdc65816Native,
    ] {
        assert!(analyze_with_options(&ast, SemanticOptions::modern().with_target(target)).is_err());
    }
}

#[atari_test::case]
fn named_computed_and_forwarded_arguments() {
    let source = r#"
CONST BYTE Depth=16
TYPE Buf<T,CONST BYTE N>=[T ARRAY items(N)]
TYPE Holder<T,CONST BYTE K>=VARIANT [EMPTY FULL [Buf<T,K> data]]
TYPE View<CONST BYTE N>=UNION [Buf<BYTE,N> bytes CARD word]
Buf<BYTE,16> a
Buf<BYTE,Depth> b
Buf<BYTE,$10> c
Buf<BYTE,(8+8)> d
View<Depth> v
Holder<BYTE,Depth> h
PROC Main()
  CONST BYTE Local=8
  Buf<BYTE,(Local*2)> copy
  a=b c=d copy=a
  h=Holder<BYTE,(8+8)>.FULL(copy)
RETURN"#;
    for text in [source.to_string(), source.replace('\n', "\r\n")] {
        let model = analyze(&text).unwrap();
        assert_eq!(model.generics.instances.len(), 3);
        let ast = parse(&tokenize(&text).unwrap()).unwrap();
        let semir = actionc::semantic::ir::lower_program(&ast, &model);
        actionc::nir::verify_program(&actionc::nir::lower_program(&semir)).unwrap();
    }
}

#[atari_test::case]
fn named_constant_errors_and_comparisons() {
    for s in [
        "BYTE n Buf<n> a",
        "Buf<later> a CONST BYTE later=4",
        "Buf<(1/0)> a",
        "Buf<(2+)> a",
        "Buf<CARD> a",
        "Buf<8,2> a",
    ] {
        let source = format!("TYPE Buf<CONST BYTE N>=[BYTE ARRAY items(N)] {s} PROC Main() RETURN");
        assert!(analyze(&source).is_err(), "{s}");
    }
    analyze("TYPE Buf<CONST BYTE N>=[BYTE ARRAY items(N)] BYTE a,b,c PROC Main() a=b<c a=b>c a=b>=c RETURN").unwrap();
}

#[atari_test::case]
fn qualified_constant_belongs_to_the_caller() {
    use actionc::{
        includes::{ModuleLoadOptions, load_compilation_from_provider},
        source::{InMemorySourceProvider, SourceOrigin},
    };
    let root = SourceOrigin::host("project/main.act");
    let provider=InMemorySourceProvider::default()
        .with_source(root.clone(), b"MODULE App USE Lib AS A USE Lib AS B CONST BYTE width=3 A.Buf<A.width> x B.Buf<4> y A.Buf<width> z PROC Main() x=y RETURN ENDMODULE".to_vec())
        .with_source(SourceOrigin::host("project/lib.act"), b"MODULE Lib PUBLIC CONST BYTE width=4 PUBLIC TYPE Buf<CONST BYTE N>=[BYTE ARRAY data(N)] ENDMODULE".to_vec());
    let loaded =
        load_compilation_from_provider(root, &provider, &ModuleLoadOptions::default()).unwrap();
    let m = actionc::semantic::analyze_compilation_with_options(&loaded, SemanticOptions::modern())
        .unwrap();
    let sizes: Vec<_> = m
        .generics
        .instances
        .iter()
        .map(|i| m.layout.record_for_owner(i.owner).unwrap().size)
        .collect();
    assert_eq!(sizes, [4, 3]);
}
