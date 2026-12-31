//! Model the concrete routines proposed in GENERIC_ROUTINES_DESIGN.md.
//! Recover the element types from real generic instances, then supply ordinary
//! Action! routines to the unchanged compiler. Only the test reads .act.in.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc::{
    ast::FundType,
    lexer::tokenize,
    parser::parse,
    semantic::{self, SemanticOptions, SymbolClass, ValueType},
};
use actionc_vm::{CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind};
use std::path::Path;

const CALCULATOR: &str = include_str!("../fixtures/stack-calculator.act.in");

// With two stacks of the same type the pointer form shares one pair of routines.
// Save the old position, undo a move, then redo it. Popping the empty stack
// must leave the restored position intact.
const EDITOR: &str = r#"
Stack<INT> undo,redo
INT answer=$0640
BYTE success=$0642

BYTE FUNC RoundTrip()
  INT cursorX
  undo.used=0
  redo.used=0
  cursorX=-300
  IF Push(@undo,cursorX)=0 THEN RETURN(0) FI
  cursorX=700
  IF Push(@redo,cursorX)=0 THEN RETURN(0) FI
  IF Pop(@undo,@cursorX)=0 THEN RETURN(0) FI
  IF cursorX#-300 THEN RETURN(0) FI
  IF Push(@undo,cursorX)=0 THEN RETURN(0) FI
  IF Pop(@redo,@answer)=0 THEN RETURN(0) FI
  IF Pop(@redo,@answer)<>0 THEN RETURN(0) FI
RETURN(1)

PROC Main()
  success=RoundTrip()
  DO OD
RETURN
"#;

#[derive(Clone, Copy, Debug)]
enum Form {
    Global,
    Pointer,
    Inline,
}

// Both fixtures use only @global as the first argument of Push and Pop.
// Analyze the declarations before expanding these two known signatures.
fn specialize(form: Form, editor: bool) -> String {
    let source = CALCULATOR.replace("\r\n", "\n");
    let start = source.find("BYTE FUNC Push<T>").unwrap();
    let end = source.find("BYTE FUNC Apply()").unwrap();
    let (mut program, mut caller) = if editor {
        let boundary = EDITOR.find("BYTE FUNC RoundTrip").unwrap();
        let types = &source
            [source.find("TYPE Stack").unwrap()..source.find("Stack<BYTE> operators").unwrap()];
        (
            format!("{types}{}", &EDITOR[..boundary]),
            EDITOR[boundary..].to_owned(),
        )
    } else {
        (source[..start].to_owned(), source[end..].to_owned())
    };
    let ast = parse(&tokenize(&program).unwrap()).unwrap();
    let model = semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
    let scope = model.symbols.global_scope();
    let definition = model.symbols.lookup_exact(scope, "Stack").unwrap();
    let mut emitted = std::collections::HashSet::new();
    for symbol in model.symbols.symbols_in_scope(scope) {
        if symbol.class != SymbolClass::Var {
            continue;
        }
        let Some(record) = symbol
            .ty
            .as_ref()
            .and_then(ValueType::as_aggregate_identity)
        else {
            continue;
        };
        let stack = symbol.name.as_str();
        let owner = record.symbol.unwrap();
        let instance = model
            .generics
            .instances
            .iter()
            .find(|i| i.owner == owner)
            .unwrap();
        assert_eq!(instance.definition, definition);
        let ty = match instance.arguments.as_slice() {
            [t] if *t == ValueType::fund(FundType::Byte) => "BYTE",
            [t] if *t == ValueType::fund(FundType::Int) => "INT",
            args => panic!("unexpected fixture arguments {args:?}"),
        };
        let (suffix, formal, actual, base) = match form {
            Form::Global => (stack, String::new(), String::new(), stack),
            _ => (
                ty,
                format!("Stack<{ty}> POINTER stk "),
                format!("@{stack},"),
                "stk",
            ),
        };
        for name in ["Push", "Pop"] {
            caller = caller.replace(
                &format!("{name}(@{stack},"),
                &format!("{name}{suffix}({actual}"),
            );
        }
        if matches!(form, Form::Global) || emitted.insert(owner) {
            let mut routines = source[start..end]
                .replace("Stack<T> POINTER stk ", &formal)
                .replace("T item", &format!("{ty} item"))
                .replace("T POINTER dest", &format!("{ty} POINTER dest"))
                .replace("stk.", &format!("{base}."))
                .replace("<T>", suffix);
            if matches!(form, Form::Inline) {
                routines = routines.replace("BYTE FUNC", "INLINE BYTE FUNC");
            }
            program.push_str(&routines);
        }
    }
    let program = program + &caller;
    let expected_pairs = if editor && !matches!(form, Form::Global) {
        1
    } else {
        2
    };
    for name in ["Push", "Pop"] {
        assert_eq!(
            program.matches(&format!("BYTE FUNC {name}")).count(),
            expected_pairs
        );
    }
    program
}

#[test]
fn popping_a_word_into_a_byte_is_rejected() {
    let source =
        specialize(Form::Pointer, false).replace("PopINT(@numbers,@right)", "PopINT(@numbers,@op)");
    let ast = parse(&tokenize(&source).unwrap()).unwrap();
    let errors = semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("`PopINT` argument 2 expects")),
        "{errors:?}"
    );
}

fn execute(image: &[u8], runtime: Runtime, expr: &str, answer: Option<i16>) -> u64 {
    let mut vm = CompilerVm::default();
    let profile = if runtime == Runtime::ActionCart {
        let rom = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roms/action.rom");
        vm.load_image_bytes(
            ImageKind::Cartridge,
            "action.rom",
            DEFAULT_CART_BASE,
            std::fs::read(rom).unwrap(),
        )
        .unwrap();
        ExecutionProfile::CartridgeObject
    } else {
        ExecutionProfile::StandaloneObject
    };
    let load = vm.load_atari_object_for_execution(profile, image).unwrap();
    assert!(
        load.segments
            .iter()
            .all(|s| s.end < 0x5ff || s.start > 0x643)
    );
    // Guard, 64-byte length-prefixed input, two answer bytes, flag, guard.
    // Invalid input must leave both answer bytes untouched.
    assert!(expr.len() < 64);
    let mut bytes = [0xcc; 69];
    bytes[1] = expr.len() as u8;
    bytes[2..2 + expr.len()].copy_from_slice(expr.as_bytes());
    vm.bus_mut().ram_mut().map(0x5ff, &bytes).unwrap();
    if let Some(value) = answer {
        bytes[65..67].copy_from_slice(&value.to_le_bytes());
    }
    bytes[67] = u8::from(answer.is_some());
    let start = vm.cpu().cycles();
    for _ in 0..100_000 {
        vm.step_cpu().unwrap();
        if vm.bus().ram().read(0x642) != 0xcc {
            for (addr, expected) in (0x5ff..=0x643).zip(bytes) {
                assert_eq!(
                    vm.bus().ram().read(addr),
                    expected,
                    "{expr:?} at ${addr:04x}"
                );
            }
            return vm.cpu().cycles() - start;
        }
    }
    panic!("calculator timed out on {expr:?}");
}

#[test]
fn stack_specialization_costs() {
    let calculator = [
        ("2+3*4", Some(14)),
        ("(2+3)*4", Some(20)),
        ("8-3-2", Some(3)),
        ("(2-9)*(8+4)", Some(-84)),
        ("9*9*9", Some(729)),
        ("0", Some(0)),
        ("((((((((7))))))))", Some(7)),
        ("(((((((((7)))))))))", None),
        ("", None),
        ("1+", None),
        ("()", None),
        ("2(3)", None),
        ("4/2", None),
        ("(2+3", None),
        ("1+2)", None),
    ];
    let editor = [("", Some(700))];
    eprintln!("workload,form,backend,runtime,xex_bytes,first_case_cycles");
    let path =
        std::env::temp_dir().join(format!("actionc-stack-design-{}.act", std::process::id()));
    for (workload, cases) in [
        ("calculator", calculator.as_slice()),
        ("editor", editor.as_slice()),
    ] {
        for form in [Form::Global, Form::Pointer, Form::Inline] {
            let source = specialize(form, workload == "editor");
            std::fs::write(&path, &source).unwrap();
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                for runtime in [Runtime::ActionCart, Runtime::Standalone] {
                    let compiled =
                        compile_file(&path, &CompileOptions::for_mode(mode).with_runtime(runtime))
                            .unwrap_or_else(|e| {
                                panic!("{form:?} {mode:?} {runtime:?}: {e}\n{source}")
                            });
                    let image = compiled.object_bytes();
                    for (i, &(expr, answer)) in cases.iter().enumerate() {
                        let cycles = execute(image, runtime, expr, answer);
                        if i == 0 {
                            eprintln!(
                                "{workload},{form:?},{mode:?},{runtime:?},{},{cycles}",
                                image.len()
                            );
                        }
                    }
                }
            }
        }
    }
    std::fs::remove_file(path).unwrap();
}
