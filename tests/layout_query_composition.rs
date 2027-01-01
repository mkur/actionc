use std::fs;
use std::path::PathBuf;

use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};

struct TestDir(PathBuf);

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[atari_test::case]
fn composed_layout_queries_match_literals_without_folding_runtime_calls() {
    let temp = TestDir(std::env::temp_dir().join(format!(
        "actionc-layout-query-composition-{}",
        std::process::id()
    )));
    fs::create_dir(&temp.0).unwrap();
    let declarations = "TYPE Pair=[BYTE tag CARD word] TYPE Single=[BYTE tag] \
        BYTE ARRAY values(7) CARD a,b,c,d,e,f,g \
        CARD FUNC Live(CARD value) RETURN(value+2)";
    let queries = temp.0.join("queries.act");
    let literals = temp.0.join("literals.act");
    fs::write(
        &queries,
        format!(
            "{declarations} PROC Main() \
         CONST Width=SIZEOF(Pair)+SIZEOF(Single) \
         CONST Shape=SIZEOF(Pair)+OFFSETOF(Pair,word)+ALIGNOF(Pair) \
         CONST Entries=ELEMENTS(values)+SIZEOF(Pair) \
         a=Width b=SIZEOF(Pair)+Live(5) c=Live(5)+SIZEOF(Pair) \
         d=SIZEOF(Pair)+SIZEOF(Single) e=Shape f=Entries \
         g=BYTE(SIZEOF(Pair))+BYTE(SIZEOF(Single)) RETURN"
        ),
    )
    .unwrap();
    fs::write(
        &literals,
        format!(
            "{declarations} PROC Main() a=4 b=3+Live(5) c=Live(5)+3 \
         d=3+1 e=5 f=10 g=BYTE(3)+BYTE(1) RETURN"
        ),
    )
    .unwrap();
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            let options = CompileOptions::for_mode(mode).with_runtime(runtime);
            let actual = compile_file(&queries, &options)
                .unwrap_or_else(|error| panic!("{mode:?}/{runtime:?}: {error}"));
            let expected = compile_file(&literals, &options).unwrap();
            assert_eq!(
                actual.object_bytes(),
                expected.object_bytes(),
                "{mode:?}/{runtime:?}"
            );
        }
    }
}

#[atari_test::case]
fn literal_counts_fold_without_resizing_unsized_descriptors() {
    use actionc::target::TargetId;
    use actionc::{lexer, nir, parser, semantic};

    let src = format!(
        "BYTE ARRAY colors=[2 4 6], full=[{}], longer=[{}], padded(4)=[1 2]
         CARD ARRAY goals=[250 600 900]
         CONST Count=ELEMENTS(goals), Extent=SIZEOF(goals), Slots=ELEMENTS(padded)
         CONST AtPage=ELEMENTS(full), PastPage=SIZEOF(longer)
         PROC Main() colors=padded full=padded longer=padded RETURN",
        "1 ".repeat(256),
        "2 ".repeat(257),
    );
    let ast = parser::parse(&lexer::tokenize(&src).unwrap()).unwrap();
    for target in [
        TargetId::Atari6502,
        TargetId::Wdc65816Small,
        TargetId::Wdc65816Native,
        TargetId::Motorola68000,
    ] {
        let options = semantic::SemanticOptions::modern().with_target(target);
        let model = semantic::analyze_with_options(&ast, options).unwrap();
        for (name, expected) in [
            ("Count", 3),
            ("Extent", 6),
            ("Slots", 4),
            ("AtPage", 256),
            ("PastPage", 257),
        ] {
            let id = model
                .symbols
                .lookup(model.symbols.global_scope(), name)
                .unwrap();
            assert_eq!(model.constants[&id].bits, expected, "{name}");
        }
        let program = nir::lower_program(&semantic::ir::lower_program(&ast, &model));
        nir::verify_program(&program).unwrap();
        for name in ["goals", "colors", "full", "longer"] {
            let global = program.globals.iter().find(|g| g.name == name).unwrap();
            let Some(nir::NirGlobalInit::Descriptor {
                descriptor_size,
                size_word,
                ..
            }) = &global.init
            else {
                panic!("expected pointer cell for {name}");
            };
            assert_eq!(
                *descriptor_size,
                model.target_layout.data_pointer.size_bytes
            );
            assert_eq!(*size_word, None);
        }
    }
}

#[test]
fn compatibility_keeps_literal_lists_unsized() {
    let source = "BYTE ARRAY data=[1 2] CARD n PROC Main() n=ELEMENTS(data) RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let errors = actionc::semantic::analyze(&ast).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("unsized or pointer-backed"))
    );
}
