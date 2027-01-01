use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc::nir::{self, NirDataFragment, NirGlobalInit};
use actionc::semantic::{self, SemanticOptions, ir};
use actionc::target::{Endian, TargetId};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

fn compile(source: &str, options: &CompileOptions) -> Vec<u8> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "actionc-generator-{}-{}.act",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, source).unwrap();
    let result = compile_file(&path, options);
    fs::remove_file(path).unwrap();
    result
        .unwrap_or_else(|e| panic!("{e}"))
        .object_bytes()
        .to_vec()
}

fn lower(source: &str, target: TargetId) -> nir::NirProgram {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model = semantic::analyze_with_options(&ast, SemanticOptions::modern().with_target(target))
        .unwrap();
    let program = nir::lower_program(&ir::lower_program(&ast, &model));
    nir::verify_program(&program).unwrap();
    program
}

fn image(program: &nir::NirProgram, name: &str) -> (nir::NirDataImage, u32) {
    let global = program
        .globals
        .iter()
        .find(|g| g.name.eq_ignore_ascii_case(name))
        .unwrap();
    match global.init.as_ref().unwrap() {
        NirGlobalInit::Descriptor { backing, .. } => {
            (backing.image.clone(), backing.zero_fill.get())
        }
        NirGlobalInit::Bytes {
            image, zero_fill, ..
        } => (image.clone(), zero_fill.get()),
        other => panic!("{other:?}"),
    }
}

fn literal_list() -> String {
    format!(
        "BYTE ARRAY displayList(294)=[112 112 112 {}65 <displayList >displayList]\nBYTE index=$600, result=$601\nPROC Main() result=displayList(index) RETURN",
        "77 0 84 ".repeat(96)
    )
}

fn check_list(object: &[u8]) {
    assert_eq!(object[..2], [255, 255]);
    let origin = u16::from_le_bytes([object[2], object[3]]);
    let end = u16::from_le_bytes([object[4], object[5]]);
    assert_eq!(object.len(), 12 + usize::from(end - origin) + 1);
    let payload = &object[6..object.len() - 6];
    let mut list = vec![0x70; 3];
    for _ in 0..96 {
        list.extend([0x4d, 0, 0x54]);
    }
    list.push(0x41);
    let offset = payload.windows(list.len()).position(|w| w == list).unwrap();
    let backing = origin + offset as u16;
    assert_eq!(&payload[offset + 292..offset + 294], &backing.to_le_bytes());
    assert_eq!(
        &object[object.len() - 6..object.len() - 2],
        &[0xe2, 2, 0xe3, 2]
    );
}

#[atari_test::case]
fn literal_baselines() {
    let source = "BYTE ARRAY padded(4)=[1 2], view(3)=$5000 CARD ARRAY words(2)=[$1234 $ABCD] PROC Main() RETURN";
    let p = lower(source, TargetId::Atari6502);
    let (padded, fill) = image(&p, "padded");
    assert_eq!(padded.project_constants(Endian::Little).unwrap(), [1, 2]);
    assert_eq!(fill, 2);
    assert_eq!(
        image(&p, "words")
            .0
            .project_constants(Endian::Little)
            .unwrap(),
        [0x34, 0x12, 0xcd, 0xab]
    );
    assert!(matches!(
        p.globals
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case("view"))
            .unwrap()
            .backing,
        nir::NirGlobalBacking::Absolute(_)
    ));
    let list = literal_list();
    let (data, _) = image(&lower(&list, TargetId::Atari6502), "displayList");
    let patches: Vec<_> = data
        .fragments
        .iter()
        .filter_map(|f| match f {
            NirDataFragment::Address { offset, target, .. } => Some((offset.get(), target)),
            _ => None,
        })
        .collect();
    assert_eq!(patches.len(), 2);
    assert_eq!((patches[0].0, patches[1].0), (292, 293));
    assert_eq!(patches[0].1, patches[1].1);
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for wait in [false, true] {
            let options = CompileOptions::for_mode(mode)
                .with_runtime(Runtime::Standalone)
                .with_wait_for_key(wait);
            let bytes = compile(&list, &options);
            check_list(&bytes);
            // Single-payload sizes from the pre-generator compiler.
            assert_eq!(bytes.len(), if wait { 333 } else { 316 });
        }
    }
}

#[atari_test::case]
fn pair_matches_handwritten_data() {
    let literal = "BYTE ARRAY table(7)=[1 10 11 20 21 <table >table] BYTE index=$600, result=$601 PROC Main() result=table(index) table(index)=99 RETURN";
    let generated =
        include_str!("../fixtures/nir/compile_time_generators.act").replace("\r\n", "\n");
    let empty = generated
        .replace("BYTE ARRAY", "BYTE GENERATOR Skip() RETURN BYTE ARRAY")
        .replace("Pair(10) Pair(20)", "Pair(BYTE((5+5))), Skip(), Pair(20)");
    for source in [generated.clone(), generated.replace('\n', "\r\n"), empty] {
        let p = lower(&source, TargetId::Atari6502);
        assert_eq!(p.routines.len(), 1);
        assert_eq!(
            nir::format_program(&p),
            nir::format_program(&lower(literal, TargetId::Atari6502))
        );
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let options = CompileOptions::for_mode(mode).with_runtime(runtime);
                assert_eq!(compile(&source, &options), compile(literal, &options));
            }
        }
    }
}

#[atari_test::case]
fn omitted_bounds_use_the_expanded_count_including_self_addresses() {
    let explicit = "BYTE GENERATOR Pair(BYTE n) YIELD(n) YIELD(n+1) RETURN
        BYTE GENERATOR Skip() RETURN
        BYTE ARRAY table(7)=[1 Pair(10) Skip() Pair(20) <table >table]
        CONST CARD ARRAY words(2)=[250 600]
        BYTE index=$600, result=$601
        PROC Main()
          result=table(index)+BYTE(words(index))+BYTE(ELEMENTS(table)+SIZEOF(words))
        RETURN";
    // Keep spans equal so the symbolic relocation fragments compare directly.
    let inferred = explicit.replace("(7)=", "   =").replace("(2)=", "   =");
    let a = lower(explicit, TargetId::Atari6502);
    let b = lower(&inferred, TargetId::Atari6502);
    for (a, b) in [
        (
            nir::optimize_program(&a).unwrap(),
            nir::optimize_program(&b).unwrap(),
        ),
        (a, b),
    ] {
        for name in ["table", "words"] {
            let x = a.globals.iter().find(|g| g.name == name).unwrap();
            let y = b.globals.iter().find(|g| g.name == name).unwrap();
            assert_eq!(x.array, y.array);
            assert_eq!(x.storage_size, y.storage_size);
            assert_eq!(x.init, y.init);
        }
    }
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        let options = CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone);
        assert_eq!(compile(&inferred, &options), compile(explicit, &options));
    }
}

#[atari_test::case]
fn inferred_images_stop_at_the_last_whole_element() {
    for (ty, count) in [("BYTE", 65535), ("CARD", 32767)] {
        let source = |extra| {
            format!(
                "{ty} GENERATOR Fill() CARD i FOR i=1 TO {count} DO YIELD(1) OD RETURN
             {ty} ARRAY values=[Fill() {extra}] PROC Main() RETURN"
            )
        };
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source("")).unwrap()).unwrap();
        let model = semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
        let id = model
            .symbols
            .lookup(model.symbols.global_scope(), "values")
            .unwrap();
        assert_eq!(model.array_lengths[&id], count);
        rejected(&source("1"), "exceeds 65535 bytes");
    }
}

#[atari_test::case]
fn named_mode_d_fixture_preserves_both_self_relocations() {
    use actionc::includes::{ModuleLoadOptions, load_compilation};
    use nir::{NirDataAddressEncoding, NirDataAddressTarget, NirStorageId};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/runtime/compile_time_generators.act");
    let loaded = load_compilation(&path, &ModuleLoadOptions::default()).unwrap();
    let model =
        semantic::analyze_compilation_with_options(&loaded, SemanticOptions::modern()).unwrap();
    let program = nir::lower_program(&ir::lower_compilation(&loaded, &model));
    nir::verify_program(&program).unwrap();
    for p in [&program, &nir::optimize_program(&program).unwrap()] {
        let list = p
            .globals
            .iter()
            .find(|g| g.array.as_ref().is_some_and(|a| a.length == Some(294)))
            .unwrap();
        let (data, fill) = image(p, &list.name);
        assert_eq!((data.bytes.len(), fill), (294, 0));
        let patches: Vec<_> = data
            .fragments
            .iter()
            .filter_map(|f| match f {
                NirDataFragment::Address {
                    offset,
                    encoding,
                    target,
                    addend,
                    ..
                } => {
                    assert_eq!(
                        *target,
                        NirDataAddressTarget::Storage(NirStorageId::Global(list.id))
                    );
                    assert_eq!(*addend, 0);
                    Some((offset.get(), *encoding))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            patches,
            [0, 1].map(|byte_index| (
                292 + u32::from(byte_index),
                NirDataAddressEncoding::TargetByte {
                    target: TargetId::Atari6502,
                    byte_index
                }
            ))
        );
    }
}

#[atari_test::case]
fn mode_d_relocates() {
    let source =
        include_str!("../fixtures/runtime/compile_time_generators.act").replace("\r\n", "\n");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for origin in [0x3000, 0x4234] {
            let options = CompileOptions::for_mode(mode)
                .with_runtime(Runtime::Standalone)
                .with_origin(origin);
            check_list(&compile(&source, &options));
        }
    }
}

fn bytes(body: &str, list: &str, expected: &[u8]) {
    let source = format!(
        "{body}\nBYTE ARRAY output({})=[{list}] PROC Main() RETURN",
        expected.len()
    );
    let p = lower(&source, TargetId::Atari6502);
    let (data, fill) = image(&p, "output");
    assert_eq!(fill, 0);
    assert_eq!(data.project_constants(Endian::Little).unwrap(), expected);
}

#[atari_test::case]
fn fresh_frames_loops_and_conversions() {
    bytes(
        "BYTE GENERATOR Rows(BYTE count)
             BYTE i,j
             FOR i=1 TO count DO
                count=0 j=0
                WHILE j<5 DO
                  j==+1
                  IF j>2 THEN EXIT FI
                  YIELD(10*i+j)
                OD
             OD
           RETURN",
        "Rows(2) Rows(0) Rows(1)",
        &[11, 12, 21, 22, 11, 12],
    );
    bytes(
        "BYTE GENERATOR Phases(BYTE stride)
              BYTE p
              p=0
              DO
                YIELD(p)
                p==+stride
              UNTIL p=0 OD
           RETURN",
        "Phases(64), Phases(0)",
        &[0, 64, 128, 192, 0],
    );
    bytes(
        "BYTE GENERATOR First(BYTE value)
             DO
                IF value#0 THEN YIELD(value) RETURN ELSE EXIT FI
             OD
             YIELD(9)
           RETURN",
        "First(257) First(0) 7",
        &[1, 9, 7],
    );
    bytes(
        "BYTE GENERATOR Guard(BYTE divisor)
             IF divisor#0 AND 12/divisor>1 THEN YIELD(1) ELSE YIELD(0) FI
           RETURN",
        "Guard(0) Guard(2)",
        &[0, 1],
    );
}

#[atari_test::case]
fn for_limits_and_wrap_guards() {
    bytes(
        "BYTE GENERATOR Edges()
             BYTE i
             INT j
             CARD k
             FOR i=253 TO i+2 DO YIELD(i) OD
             FOR i=2 TO 0 STEP -2 DO YIELD(i) OD
             FOR i=1 TO 2 STEP -1 DO YIELD(9) OD
             FOR j=-32767 TO -32768 STEP -1 DO YIELD(j) OD
             FOR j=32766 TO 32767 DO YIELD(j) OD
             FOR k=$FFFE TO $FFFF DO YIELD(k) OD
           RETURN",
        "Edges()",
        &[253, 254, 255, 2, 0, 1, 0, 254, 255, 254, 255],
    );
}

#[test]
fn native_integer_storage_and_byte_order() {
    for target in [
        TargetId::Atari6502,
        TargetId::Wdc65816Small,
        TargetId::Wdc65816Native,
        TargetId::Motorola68000,
    ] {
        let p=lower("INT GENERATOR Signed(INT n) YIELD(n) YIELD(n/3) RETURN
            CARD GENERATOR WordValue(CARD n) YIELD(n) RETURN
            CHAR GENERATOR Letters(CHAR ch) YIELD(ch) RETURN
            INT ARRAY signedValues=[Signed(-7)]
            CARD ARRAY words=[WordValue($1234) $ABCD]
            CHAR ARRAY chars=[Letters(65)]
            BYTE index, result PROC Main() result=chars(index) words(index)=signedValues(index) RETURN",target);
        let big = target == TargetId::Motorola68000;
        let endian = if big { Endian::Big } else { Endian::Little };
        assert_eq!(
            image(&p, "words").0.project_constants(endian).unwrap(),
            if big {
                [0x12, 0x34, 0xab, 0xcd]
            } else {
                [0x34, 0x12, 0xcd, 0xab]
            }
        );
        assert_eq!(
            image(&p, "signedValues")
                .0
                .project_constants(endian)
                .unwrap(),
            if big {
                [255, 249, 255, 254]
            } else {
                [249, 255, 254, 255]
            }
        );
        assert_eq!(
            image(&p, "chars").0.project_constants(endian).unwrap(),
            [65]
        );
        let optimized = nir::optimize_program(&p).unwrap();
        if big {
            actionc::mir68k::lower_program(&optimized).unwrap();
        } else if target != TargetId::Atari6502 {
            actionc::mir65816::lower_program(&optimized).unwrap();
        }
    }
}

fn rejected(source: &str, expected: &str) {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let errors = semantic::analyze_with_options(&ast, SemanticOptions::modern()).expect_err(source);
    assert!(
        errors.iter().any(|e| e.message.contains(expected)),
        "{source} => {errors:?} expected {expected}"
    );
}

#[atari_test::case]
fn inferred_counts_feed_later_generator_arguments() {
    let program = lower(
        "BYTE GENERATOR Fill(BYTE n) YIELD(n) RETURN
         CARD ARRAY goals=[250 600 900]
         CONST Count=ELEMENTS(goals)
         BYTE ARRAY a=[Fill(Count) Fill(SIZEOF(goals))], b=[Fill(ELEMENTS(a))]
         PROC Main() RETURN",
        TargetId::Atari6502,
    );
    assert_eq!(image(&program, "a").0.bytes, [3, 6]);
    assert_eq!(image(&program, "b").0.bytes, [2]);
    rejected(
        "BYTE GENERATOR Fill(BYTE n) YIELD(n) RETURN
         BYTE ARRAY a=[Fill(ELEMENTS(a))]",
        "cyclic array length dependency: a -> a",
    );
}

#[atari_test::case]
fn static_errors_and_illegal_effects() {
    let pair = "BYTE GENERATOR Pair(BYTE x) YIELD(x) YIELD(x+1) RETURN";
    for (tail, error) in [
        ("BYTE ARRAY a(1)=[Pair(3)]", "a[1]"),
        ("BYTE ARRAY a(3)=[Pair(3)]", "produced 2 elements"),
        ("BYTE ARRAY a(2)=[Pair(3) <a]", "a[2]"),
        ("BYTE ARRAY a(2)=[Pair()]", "expects 1"),
        ("BYTE ARRAY a(2)=[Pair(1,2)]", "expects 1"),
        (
            "BYTE ARRAY a(2)=[Pair(3)] PROC Test() BYTE ARRAY b(2)=[Pair(1)] RETURN",
            "module ARRAY",
        ),
        ("BYTE ARRAY a(1,2)=[Pair(3)]", "one-dimensional"),
        ("BYTE n BYTE ARRAY a(n)=[Pair(3)]", "constant array size"),
        (
            "BYTE GENERATOR Skip() RETURN BYTE ARRAY a=[Skip()]",
            "produced no elements",
        ),
        ("CARD ARRAY a(2)=[Pair(3)]", "must match"),
        ("BYTE x BYTE ARRAY a(2)=[Pair(x)]", "compile-time"),
        ("BYTE ARRAY a(2)=Pair(3)", "bracketed"),
        ("BYTE x PROC Main() x=Pair(3) RETURN", "bracketed"),
        ("BYTE ARRAY a(2)=[Pair(Pair(3))]", "bracketed"),
        ("BYTE ARRAY a(2)=[<Pair >Pair]", "no runtime address"),
        ("PROC Main() Pair(3) RETURN", "bracketed"),
    ] {
        rejected(&format!("{pair} {tail}"), error);
    }
    for source in [
        "BYTE FUNC F() RETURN(1) BYTE ARRAY a(1)=[F()]",
        "BYTE ARRAY t(2) BYTE ARRAY a(1)=[t(0)]",
    ] {
        rejected(source, "must name a GENERATOR");
    }
    for (body, error) in [
        ("YIELD(global)", "integer constants"),
        ("YIELD(device)", "integer constants"),
        ("YIELD(t(0))", "integer constants"),
        ("YIELD(p^)", "integer constants"),
        ("YIELD(@x)", "integer constants"),
        ("YIELD(Other())", "integer constants"),
        ("YIELD(F(x))", "bracketed"),
        ("global=x", "only write"),
        ("Other()", "unsupported statement"),
        ("[96]", "unsupported statement"),
        ("RETURN(1)", "bare RETURN"),
        ("EXIT", "requires a loop"),
        ("YIELD()", "exactly one"),
        ("FOR i=0 TO 1 STEP x DO OD", "nonzero STEP"),
        ("FOR i=0 TO 1 STEP 0 DO OD", "nonzero STEP"),
    ] {
        rejected(
            &format!(
                "BYTE global VOLATILE BYTE device BYTE ARRAY t(2) BYTE POINTER p
            BYTE FUNC Other() RETURN(1)
            BYTE GENERATOR F(BYTE x) BYTE i IF 0 THEN {body} FI RETURN"
            ),
            error,
        );
    }
    rejected(
        "BYTE GENERATOR F() BYTE i YIELD(i) RETURN BYTE ARRAY a(1)=[F()]",
        "uninitialized",
    );
    rejected(
        "BYTE GENERATOR F(BYTE d) YIELD(1/d) RETURN BYTE ARRAY a(1)=[F(0)]",
        "division by zero",
    );
    rejected(
        "BYTE GENERATOR F() DO OD RETURN BYTE ARRAY a=[F()]",
        "work limit",
    );
}

#[test]
fn compatibility_and_contextual_identifiers() {
    let ast =
        actionc::parser::parse(&actionc::lexer::tokenize("BYTE GENERATOR Empty() RETURN").unwrap())
            .unwrap();
    assert!(
        semantic::analyze(&ast)
            .unwrap_err()
            .iter()
            .any(|e| e.message.contains("modern profile"))
    );
    assert!(actionc::codegen::generate(&ast).is_err());
    let source =
        "BYTE generator, at PROC Yield(BYTE v) generator=v RETURN PROC Main() Yield(at) RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    semantic::analyze(&ast).unwrap();
    semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
}

#[atari_test::case]
fn existing_local_named_generator_can_precede_a_call() {
    for argument in ["", "1", "BYTE(1)", "generator"] {
        let parameter = if argument.is_empty() { "" } else { "BYTE x" };
        let source = format!(
            "PROC Touch({parameter}) RETURN PROC Main() BYTE generator Touch({argument}) generator=1 RETURN"
        );
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
        semantic::analyze(&ast).unwrap();
        semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
    }
}

#[test]
fn diagnostics_point_to_producer_and_call_or_closing_bracket() {
    let overflow = "BYTE GENERATOR Pair() YIELD(1) YIELD(2) RETURN BYTE ARRAY table(1)=[Pair()]";
    let short = "BYTE GENERATOR Empty() RETURN BYTE ARRAY table(1)=[Empty()]";
    let uninitialized = "BYTE GENERATOR F(BYTE x) BYTE y IF x THEN y=1 FI YIELD(y) RETURN BYTE ARRAY table(2)=[F(1) F(0)]";
    for (source, expected) in [
        (overflow, vec!["YIELD(2)", "Pair()"]),
        (short, vec!["]"]),
        (uninitialized, vec!["y", "F(0)"]),
    ] {
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
        let errors = semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap_err();
        let spans = errors
            .iter()
            .map(|e| &source[e.span.start..e.span.end])
            .collect::<Vec<_>>();
        assert_eq!(spans, expected);
        if errors.len() == 2 {
            assert!(errors[1].message.contains("table[1]"));
        }
    }
    rejected("PROC Main() YIELD(1) RETURN", "GENERATOR body");
    rejected(
        "BYTE GENERATOR G() YIELD(1) RETURN BYTE ARRAY a(1)=[G(]",
        "unsupported initializer",
    );
    rejected(
        "CARD GENERATOR G() RETURN CARD ARRAY a(32768)=[G()]",
        "extent",
    );
    rejected(
        "BYTE GENERATOR G() RETURN PROC Main() [G] RETURN",
        "no runtime address",
    );
    let source = "BYTE ARRAY a(1)=[Missing()] PROC Main() RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let errors = actionc::codegen::generate(&ast).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("unexpanded initializer"))
    );
}

const WAVES: &str = include_str!("../fixtures/runtime/generated_sine.act");

#[atari_test::case]
fn sine_tables_match_manual_and_plasma_without_runtime_code() {
    fn listing<'a>(source: &'a str, declaration: &str) -> &'a str {
        source
            .split_once(declaration)
            .unwrap()
            .1
            .split_once(']')
            .unwrap()
            .0
    }
    let manual = include_str!("../manual/chapters/09-arrays.md").replace("\r\n", "\n");
    let plasma = include_str!("../samples/demoscene/plasma.act").replace("\r\n", "\n");
    let height = listing(&manual, "BYTE ARRAY height(32)=[");
    let sine64 = listing(&plasma, "BYTE ARRAY sine64(SINE_PERIOD)=[");
    let generated = WAVES.replace("\r\n", "\n");
    let literal = format!(
        "BYTE ARRAY height(32)=[{height}]
         BYTE ARRAY sine64(64)=[{sine64}]
         BYTE index,result
         PROC Main() result=height(index)+sine64(index) RETURN"
    );
    for target in [
        TargetId::Atari6502,
        TargetId::Wdc65816Small,
        TargetId::Wdc65816Native,
        TargetId::Motorola68000,
    ] {
        let p = lower(&generated, target);
        let reference = lower(&literal.replace('\n', "\r\n"), target);
        assert_eq!(p.routines.len(), 1);
        assert_eq!(nir::format_program(&p), nir::format_program(&reference));
        for name in ["height", "sine64"] {
            assert_eq!(image(&p, name), image(&reference, name));
        }
    }
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            let options = CompileOptions::for_mode(mode).with_runtime(runtime);
            let expected = compile(&literal, &options);
            assert_eq!(compile(&generated, &options), expected);
            assert_eq!(
                compile(&generated.replace('\n', "\r\n"), &options),
                expected
            );
        }
    }
}

#[atari_test::case]
fn sine_periods_restart_and_narrow_explicitly() {
    let source = WAVES.replace("\r\n", "\n");
    let (wave, _) = source.split_once("BYTE ARRAY height").unwrap();
    bytes(
        wave,
        "SineWave(0,255) SineWave(64,255)",
        &[255, 255, 254, 255, 0],
    );
    let program = lower(
        &format!(
            "{wave} BYTE ARRAY table(512)=[SineWave(13,22) SineWave(13,22)] PROC Main() RETURN"
        ),
        TargetId::Atari6502,
    );
    let (table, fill) = image(&program, "table");
    assert_eq!(fill, 0);
    let values = table.project_constants(Endian::Little).unwrap();
    assert_eq!(values.len(), 512);
    let (first, second) = values.split_at(256);
    assert_eq!(first, second);
    // 13 * 20 = 260, so the phase has wrapped to 4.
    assert_eq!(
        [first[0], first[20], first[64], first[128], first[192]],
        [22, 24, 44, 22, 0]
    );
}

#[atari_test::case]
fn signed_trigonometry_folds_through_constants_and_generator_locals() {
    let source = "CONST low=sin256(192,255)
        INT GENERATOR Axes(BYTE a)
          BYTE p
          p=0
          DO
            YIELD(SIN256(p,a))
            YIELD(COS256(p,a))
            p==+64
          UNTIL p=0 OD
          YIELD(low)
          YIELD(COS256(255,a))
        RETURN
        INT ARRAY axesTable(10)=[Axes(BYTE(COS256(0,255)))]
        INT result PROC Main() result=cos256(128,255) RETURN";
    let p = lower(source, TargetId::Atari6502);
    let expected = [0i16, 255, 255, 0, 0, -255, -255, 0, -255, 255];
    assert_eq!(
        image(&p, "axesTable")
            .0
            .project_constants(Endian::Little)
            .unwrap(),
        expected
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect::<Vec<_>>()
    );
    let literal = source.replace("cos256(128,255)", "low");
    assert_eq!(
        nir::format_program(&p),
        nir::format_program(&lower(&literal, TargetId::Atari6502))
    );
}

#[atari_test::case]
fn trig_requires_two_compile_time_bytes_and_respects_user_names() {
    for (expression, diagnostic) in [
        ("SIN256(p,3)", "compile-time only"),
        ("COS256(0,p)", "compile-time only"),
        ("SIN256(0)", "exactly two BYTE"),
        ("COS256(256,0)", "phase must be a BYTE"),
        ("SIN256(0,INT(1))", "amplitude must be a BYTE"),
    ] {
        rejected(
            &format!("BYTE p INT result PROC Main() result={expression} RETURN"),
            diagnostic,
        );
    }
    rejected("PROC Main() SIN256(1,1) RETURN", "compile-time expressions");
    rejected(
        "BYTE p INT GENERATOR Bad() YIELD(COS256(p,1)) RETURN PROC Main() RETURN",
        "GENERATOR expressions require",
    );
    rejected(
        "INT GENERATOR Bad() BYTE p YIELD(SIN256(p,1)) RETURN INT ARRAY a(1)=[Bad()] PROC Main() RETURN",
        "uninitialized GENERATOR local",
    );
    let user = "BYTE ARRAY cos256(2)=[3 5] BYTE result
               BYTE FUNC Sin256(BYTE x) RETURN(x)
               PROC Main() result=sin256(cos256(1)) RETURN";
    assert_eq!(lower(user, TargetId::Atari6502).routines.len(), 2);
    let parse = |s: &str| actionc::parser::parse(&actionc::lexer::tokenize(s).unwrap()).unwrap();
    semantic::analyze(&parse(user)).unwrap();
    let errors =
        semantic::analyze(&parse("INT result PROC Main() result=SIN256(0,1) RETURN")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("undefined symbol"))
    );
}
