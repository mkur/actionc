use std::path::Path;

use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};

#[test]
fn modern_comparison_values_preserve_widths_effects_and_destinations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let compiled = compile_file(
                root.join("fixtures/runtime/comparison_values.act"),
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|error| panic!("compile {mode:?}/{runtime:?}: {error}"));
            for (case, (s, t, u, v, a, b)) in [
                (-32768i16, 32767i16, 0u16, 65535u16, 0u8, 255u8),
                (32767, -32768, 65535, 0, 255, 0),
                (-1, 0, 32768, 32767, 127, 128),
                (0, -1, 32767, 32768, 128, 127),
                (-129, -128, 255, 256, 1, 1),
                (256, 256, 32768, 32768, 255, 255),
            ]
            .into_iter()
            .enumerate()
            {
                let index = [0u16, 1, 127, 128, 255, 256][case];
                let mut vm = CompilerVm::default();
                let profile = match runtime {
                    Runtime::Standalone => ExecutionProfile::StandaloneObject,
                    Runtime::ActionCart => {
                        for (kind, name, base) in [
                            (ImageKind::Cartridge, "action.rom", DEFAULT_CART_BASE),
                            (ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE),
                        ] {
                            vm.load_image_bytes(
                                kind,
                                name,
                                base,
                                std::fs::read(root.join("roms").join(name)).unwrap(),
                            )
                            .unwrap();
                        }
                        ExecutionProfile::CartridgeObject
                    }
                };
                let loaded = vm
                    .load_atari_object_for_execution(profile, compiled.object_bytes())
                    .unwrap();
                let mut page = vec![0xCC; 256];
                for (offset, word) in [
                    (0xE0, s as u16),
                    (0xE2, t as u16),
                    (0xE4, u),
                    (0xE6, v),
                    (0xE8, index),
                    (0xEA, 0x5801),
                    (0xEC, 0x5C03),
                ] {
                    page[offset..offset + 2].copy_from_slice(&word.to_le_bytes());
                }
                page[0xEE] = a;
                page[0xEF] = b;
                let mut buffers = vec![0xCC; 0x1000];
                buffers[0x101] = 0x3B;
                buffers[0x102] = 0xC7;
                buffers[0x901] = a;
                buffers[0x902] = b;
                for (start, bytes) in [(0x0600u16, &page), (0x4F00, &buffers)] {
                    assert!(
                        loaded
                            .segments
                            .iter()
                            .all(|segment| usize::from(start) + bytes.len()
                                <= usize::from(segment.start)
                                || start > segment.end)
                    );
                    for (offset, byte) in bytes.iter().enumerate() {
                        vm.bus_mut().ram_mut().write(start + offset as u16, *byte);
                    }
                }
                for (group, (x, y)) in [
                    (i32::from(a), i32::from(b)),
                    (i32::from(u), i32::from(v)),
                    (i32::from(s), i32::from(t)),
                ]
                .into_iter()
                .enumerate()
                {
                    for (op, truth) in [x < y, x <= y, x >= y, x > y, x == y, x != y]
                        .into_iter()
                        .enumerate()
                    {
                        page[group * 6 + op] = u8::from(truth);
                    }
                }
                let (ab, uv, st) = (u8::from(a < b), u8::from(u < v), u8::from(s < t));
                page[18..32].copy_from_slice(&[
                    st,
                    ab + uv,
                    st & uv,
                    st | 2,
                    st ^ 1,
                    u8::from(ab == uv),
                    ab,
                    st,
                    ab & st,
                    ab,
                    ab,
                    if st == 0 { 0x3B } else { 0xC7 },
                    st + 5,
                    if a == 0 { uv } else { st },
                ]);
                page[0x40..0x42].copy_from_slice(&u16::from(st).to_le_bytes());
                page[0xF0] = 12;
                page[0xF1] = (0..6).fold(0u8, |order, _| order.wrapping_mul(100).wrapping_add(12));
                page[0xFF] = 0xA5;
                buffers[0x101 + usize::from(index)] = uv;
                let word_offset = 0x503 + usize::from(index) * 2;
                buffers[word_offset..word_offset + 2].copy_from_slice(&u16::from(st).to_le_bytes());
                buffers[0x901 + usize::from(index)] = ab;
                let outcome = VmRunner::new(vm).run(RunRequest {
                    max_steps: 40_000,
                    history_len: 8,
                    ..RunRequest::default()
                });
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps: 40_000 }
                );
                for (start, expected) in [(0x0600u16, page), (0x4F00, buffers)] {
                    let actual: Vec<_> = (0..expected.len())
                        .map(|offset| outcome.memory().read(start + offset as u16))
                        .collect();
                    assert_eq!(
                        actual, expected,
                        "{mode:?}/{runtime:?}/case {case}, region ${start:04X}"
                    );
                }
            }
        }
    }
}

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

#[derive(Default)]
struct Reads(Vec<u16>);

impl actionc_vm::VmRunHooks for Reads {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let pc = vm.cpu().registers().pc;
        let ram = vm.bus().ram();
        // Direct absolute byte reads of the two observable inputs.
        if matches!(ram.read(pc), 0xAD | 0xAE | 0xAC | 0xCD | 0xCC | 0xEC) {
            let address = ram.read_word(pc.wrapping_add(1));
            if matches!(address, 0x7100 | 0x7101) {
                self.0.push(address);
            }
        }
        Ok(())
    }
}

const RETURNS: &str = r#"
TYPE Tile=ENUM [Low=22 High]
BYTE first=$7100,second=$7101,calls=$7102,sequence=$7103,changed=$7104
BYTE input=$7105,output=$7106
BYTE cell,leftResult=$7110,rightResult=$7111,mixed=$7112,after=$7113
BYTE masked=$7114,ones=$7115
PROC Bindings(BYTE x)
  LET direction=x & 12
  cell=x
  LET ladder=cell=22 OR cell=23
  LET walking=direction=4 OR direction=8
  mixed=(x>=127 AND x<=128) OR (x<1 OR x>254)
  cell=cell#1 AND cell#2
  leftResult=ladder rightResult=walking after=cell
  masked=x AND (x=2 OR x=255)
  ones=x OR (x=2 OR x=255)
RETURN

BYTE FUNC Pair(Tile x)
RETURN(x=Tile.Low OR x=Tile.High)
BYTE FUNC Caller(Tile x)
  IF Pair(x)=0 THEN RETURN(9) FI
RETURN(14)
BYTE FUNC Inside(BYTE x)
RETURN(x>=127 AND x<=128)
BYTE FUNC Ranges(BYTE x)
RETURN(x<3 OR (x>=34 AND x<=44) OR (x>150 AND x<171) OR x=255)
BYTE FUNC Grouped(BYTE x)
RETURN((x=1 OR x=2) AND (x#1 OR x=3))
BYTE FUNC Other(BYTE x)
RETURN(x=1 OR (x=2 AND x#1) OR x=3)
BYTE FUNC Far(BYTE x)
RETURN((x=0 OR x=3 OR x=6 OR x=9 OR x=12 OR x=15 OR x=18 OR x=21) OR
       (x=24 OR x=27 OR x=30 OR x=33 OR x=36 OR x=39 OR x=42 OR x=45) OR
       (x=48 OR x=51 OR x=54 OR x=57 OR x=60 OR x=63 OR x=66 OR x=69) OR
       (x=72 OR x=75 OR x=78 OR x=81 OR x=84 OR x=87 OR x=90 OR x=93) OR
       (x=96 OR x=99 OR x=102 OR x=105 OR x=108 OR x=111 OR x=114 OR x=117))
BYTE FUNC Mask(BYTE x)
RETURN((x<128) OR 2)

BYTE FUNC Touch(BYTE n)
  calls==+1
  sequence=BYTE(sequence*10+n)
  changed=n
RETURN(n)
BYTE FUNC Eager()
RETURN(Touch(1)=1 OR (Touch(2)=2 AND changed=2))
BYTE FUNC Mutate()
RETURN(Touch(1)=0 OR (Touch(2)=2 AND changed=2))
BYTE FUNC Observe()
RETURN(first=1 OR second=2)
BYTE FUNC Conditional()
  IF Touch(1)=1 OR Touch(2)=2 THEN RETURN(1) FI
RETURN(0)

PROC Main()
  Bindings(input)
  output=Pair(Tile.Low)
  output=Caller(Tile.Low)
  output=Far(input)
  output=Inside(input)
  output=Ranges(input)
  output=Grouped(input)
  output=Other(input)
  output=Mask(input)
  output=Eager()
  output=Mutate()
  output=Observe()
  output=Conditional()
RETURN
"#;

#[test]
fn boolean_returns_preserve_grouping_abi_and_eager_evaluation() {
    use actionc::mir6502::{self, Mir6502Config};
    let source = support::Source::new(RETURNS);
    let loaded = actionc::includes::load_program_with_expanded_source(&source.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let sem = actionc::semantic::ir::lower_program(&loaded.program, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for enabled in [false, true] {
            let config = Mir6502Config {
                enable_boolean_returns: enabled,
                ..Mir6502Config::optimized()
            };
            let image =
                mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
                    .unwrap();
            let entry = |name| {
                image
                    .routine_addresses
                    .iter()
                    .find(|r| r.name.eq_ignore_ascii_case(name))
                    .unwrap_or_else(|| panic!("missing {name}"))
                    .address
            };
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(
                profile,
                &actionc::codegen::format_load_file(&image),
            )
            .unwrap();
            let mut reads = Reads::default();
            for x in 0..=u8::MAX {
                vm = machine::call(vm, &mut reads, entry("Bindings"), &[x]);
                let flag = u8::from(x == 2) | u8::from(x == 255);
                assert_eq!(
                    machine::bytes(&vm, 0x7110, 6),
                    [
                        u8::from(x == 22) | u8::from(x == 23),
                        u8::from(x & 12 == 4) | u8::from(x & 12 == 8),
                        u8::from(matches!(x, 0 | 127 | 128 | 255)),
                        u8::from(x != 1) & u8::from(x != 2),
                        x & flag,
                        x | flag
                    ],
                    "{runtime:?} enabled={enabled} x={x}"
                );
                for (name, expected) in [
                    ("Pair", u8::from(matches!(x, 22 | 23))),
                    ("Caller", if matches!(x, 22 | 23) { 14 } else { 9 }),
                    ("Far", u8::from(x <= 117 && x % 3 == 0)),
                    ("Inside", u8::from(matches!(x, 127 | 128))),
                    (
                        "Ranges",
                        u8::from(matches!(x, 0..=2 | 34..=44 | 151..=170 | 255)),
                    ),
                    ("Grouped", u8::from(x == 2)),
                    ("Other", u8::from((1..=3).contains(&x))),
                    ("Mask", if x < 128 { 3 } else { 2 }),
                ] {
                    vm.bus_mut().ram_mut().write(0xA0, 0xCC);
                    vm = machine::call(vm, &mut reads, entry(name), &[x]);
                    assert_eq!(
                        (vm.cpu().registers().a, vm.bus().ram().read(0xA0)),
                        (expected, expected),
                        "{runtime:?} {name}({x})"
                    );
                }
            }
            for (name, effects) in [
                ("Eager", [2, 12, 2]),
                ("Mutate", [2, 12, 2]),
                ("Conditional", [1, 1, 1]),
            ] {
                vm.bus_mut().ram_mut().map(0x7102, &[0; 3]).unwrap();
                vm = machine::call(vm, &mut reads, entry(name), &[]);
                assert_eq!(
                    machine::bytes(&vm, 0x7102, 3),
                    effects,
                    "{runtime:?} {name}"
                );
                assert_eq!(vm.bus().ram().read(0xA0), 1);
            }
            assert!(reads.0.is_empty());
            vm.bus_mut().ram_mut().map(0x7100, &[1, 0]).unwrap();
            vm = machine::call(vm, &mut reads, entry("Observe"), &[]);
            assert_eq!(reads.0, [0x7100, 0x7101]);
            assert_eq!(vm.bus().ram().read(0xA0), 1);
        }
    }
}

#[test]
fn shared_values_and_distant_targets_improve_every_linked_path_at_both_origins() {
    use actionc::mir6502::{self, Mir6502Config};
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(RETURNS).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = actionc::semantic::ir::lower_program(&ast, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for origin in [0x3000, 0x41C7] {
            let measure = |enabled| {
                let config = Mir6502Config {
                    enable_boolean_returns: enabled,
                    enable_small_leaf_inlining: false,
                    ..Mir6502Config::optimized()
                };
                let image = mir6502::generate_output_with_config_and_runtime(
                    &nir, origin, &config, runtime,
                )
                .unwrap();
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(
                    profile,
                    &actionc::codegen::format_load_file(&image),
                )
                .unwrap();
                let mut reads = Reads::default();
                let mut times = Vec::new();
                for name in ["Bindings", "Far"] {
                    let entry = image
                        .routine_addresses
                        .iter()
                        .find(|r| r.name.eq_ignore_ascii_case(name))
                        .unwrap()
                        .address;
                    let mut paths = Vec::new();
                    for x in 0..=u8::MAX {
                        let start = vm.cpu().cycles();
                        vm = machine::call(vm, &mut reads, entry, &[x]);
                        let elapsed = vm.cpu().cycles() - start;
                        let result = if name == "Bindings" {
                            machine::bytes(&vm, 0x7110, 6)
                        } else {
                            vec![vm.cpu().registers().a, vm.bus().ram().read(0xA0)]
                        };
                        paths.push((elapsed, result));
                    }
                    times.push((name, paths));
                }
                (image.bytes.len(), times)
            };
            let (before, eager) = measure(false);
            let (after, shared) = measure(true);
            assert!(after < before);
            for ((name, old), (_, new)) in eager.iter().zip(&shared) {
                for (x, ((a, expected), (b, actual))) in old.iter().zip(new).enumerate() {
                    assert_eq!(expected, actual, "{runtime:?} {origin:#x} {name}({x})");
                    assert!(b < a, "{runtime:?} {origin:#x} {name}({x}) {a} -> {b}");
                }
                let span = |paths: &[(u64, Vec<u8>)]| {
                    let cycles = paths.iter().map(|p| p.0);
                    (cycles.clone().min().unwrap(), cycles.max().unwrap())
                };
                eprintln!(
                    "{runtime:?} {origin:#x} {name} {:?} -> {:?}",
                    span(old),
                    span(new)
                );
            }
        }
    }
}
