//! Execute the shared Action! examples without Atari-specific instrumentation.
mod common;
use actionc::{
    compiler::native::{NativeCompileOptions, amiga, compile_file},
    lexer::tokenize,
    mir68k::hunk::Executable,
    parser::parse,
    semantic::{self, SemanticOptions},
    target::TargetId,
};
use actionc_vm68k_tests::{Machine, amiga::Os, hunk::File};
use std::{
    fs,
    path::{Path, PathBuf},
};

const BASES: [u32; 3] = [0x10000, 0x40000, 0x60000];

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(name)
}

fn build(path: &Path, optimize: bool) -> Executable {
    amiga::compile_file(
        path,
        &amiga::Options {
            optimize,
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("{} optimize={optimize}: {e}", path.display()))
    .executable
}

fn run(exe: &Executable, bases: &[u32], expected: &[u8], name: &str) -> Machine {
    // The guest receives only the emitted bytes. Object symbols are for
    // locating test observations after the independent loader has run.
    let mut vm = File::parse(&exe.bytes).unwrap().load(bases).unwrap();
    let mut os = Os::default();
    os.install(&mut vm).unwrap();
    let result = os.run(&mut vm, 100_000);
    result.assert_completed();
    assert_eq!(result.registers[0], 0, "{name}");
    assert_eq!((os.open_count, os.close_count), (1, 1), "{name}");
    assert_eq!(os.output, expected, "{name}");
    vm
}

#[test]
fn modern_console_samples_match_exact_amiga_output() {
    for (name, expected) in [
        ("algebraic-types.act", "65\n0\n9\n10\n7\n5\n"),
        ("generic-types.act", "7\n1000\n12\n"),
        ("enum-case.act", "0\n1\n2\n3\n0\n"),
        ("let-bindings.act", "1\n3\n2\n3\n4\n"),
        ("if-case-expressions.act", "17\n3\n42\n0\n1\n"),
        // Updating byte zero of $1234 produces $7834 on the big-endian target.
        ("union-views.act", "30772\n52\n165\n0\n"),
    ] {
        for optimize in [false, true] {
            let exe = build(&sample(name), optimize);
            run(&exe, &BASES, expected.as_bytes(), name);
        }
    }
}

fn readme_output(text: &str) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\n");
    let (_, block) = normalized
        .split_once("```text\n")
        .expect("expected output block");
    let (output, _) = block.split_once("```").expect("closing fence");
    output.as_bytes().to_vec()
}

#[test]
fn numeric_samples_match_documented_output_for_both_host_line_endings() {
    for name in ["fixed-point/q8_8.act", "long-integers/long-integers.act"] {
        let path = sample(name);
        let text = fs::read_to_string(path.with_file_name("README.md")).unwrap();
        let expected = readme_output(&text);
        let source = fs::read_to_string(&path).unwrap();
        // Keep the checked-out source intact and exercise the opposite
        // convention through the same parser and README extraction.
        let alternate = |text: &str| {
            let lf = text.replace("\r\n", "\n");
            if lf == text {
                lf.replace('\n', "\r\n")
            } else {
                lf
            }
        };
        let other = common::Source::new(&alternate(&source));
        assert_eq!(readme_output(&alternate(&text)), expected);
        for optimize in [false, true] {
            let exe = build(&path, optimize);
            run(&exe, &BASES, &expected, name);
            assert_eq!(
                build(&other.0, optimize).bytes,
                exe.bytes,
                "{name}/{optimize}"
            );
        }
    }
}

#[test]
fn variant_tree_preserves_arena_guards_and_rejects_ninth_insert_after_relocation() {
    let path = sample("variant-tree.act");
    let source = fs::read_to_string(&path).unwrap();
    let ast = parse(&tokenize(&source).unwrap()).unwrap();
    let model = semantic::analyze_with_options(
        &ast,
        SemanticOptions::modern().with_target(TargetId::Motorola68000),
    )
    .unwrap();
    let arena = model.layout.record_for_name("TreeArena").unwrap();
    let offset = |name| arena.fields.iter().find(|f| f.name == name).unwrap().offset;
    for optimize in [false, true] {
        let exe = build(&path, optimize);
        for bases in [BASES, [0x70000, 0x50000, 0x20000]] {
            let vm = run(&exe, &bases, b"1\n2\n3\n5\n6\n7\n8\n9\n", "variant-tree");
            let address = |name| {
                exe.object
                    .symbols
                    .iter()
                    .find(|s| s.name == name)
                    .unwrap()
                    .location
                    .resolve(&bases)
                    .unwrap()
            };
            let byte = |at| vm.cpu.mem.bytes(at, 1).unwrap()[0];
            assert_eq!(byte(address("used")), 8);
            assert_eq!(byte(address("count")), 8);
            assert_eq!(byte(address("overflow")), 0);
            assert_eq!(byte(address("arena") + offset("before")), 41);
            assert_eq!(byte(address("arena") + offset("after")), 42);
        }
    }
}

#[test]
fn lexical_blocks_preserve_shadowed_values_and_escaped_address() {
    for optimize in [false, true] {
        let image = compile_file(
            sample("lexical-blocks.act"),
            &NativeCompileOptions {
                optimize,
                ..Default::default()
            },
        )
        .unwrap()
        .image;
        let mut vm = Machine::from_image(&image).unwrap();
        vm.run(10_000).assert_completed();
        for (name, expected) in [
            ("outerResult", 1),
            ("recordResult", 52),
            ("nestedResult", 3),
            ("branchResult", 5),
            ("escapedResult", 4),
        ] {
            assert_eq!(
                vm.read_scalar(image.symbol(name).unwrap()).unwrap(),
                expected,
                "{name}/{optimize}"
            );
        }
    }
}
